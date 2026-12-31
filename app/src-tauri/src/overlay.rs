//! The floating window: click-through, moving, resizing and the handle.
//!
//! Neither Tauri nor the systems offer click-through for part of a window, so a
//! timer compares the cursor with the clickable areas and switches it for the
//! whole window.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, LogicalPosition, Manager, State, WebviewWindow};

use crate::geometry::{
    in_reach, resized, resting_place, takes_clicks, Corner, Edge, Rect, HANDLE_SIZE,
};
use crate::karaoke::Karaoke;
use crate::platform;

const CHECK_NEAR: Duration = Duration::from_millis(33);
const CHECK_FAR: Duration = Duration::from_millis(120);
/// How close the cursor must be, in logical pixels, for the faster check.
const NEAR: f64 = 120.0;
/// The system does not say when a window move ends, so the window counts as
/// moving until it has been still for this long.
const MOVE_GRACE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayState {
    corner: Corner,
    resizing: bool,
}

#[derive(Default)]
struct Inner {
    shown: OverlayState,
    lets_clicks_through: Option<bool>,
    moving_until: Option<Instant>,
    last_position: Option<(i32, i32)>,
    resize: Option<Resize>,
    page: Page,
    reach_checked: Option<Instant>,
    out_of_reach: bool,
}

/// A drag on an edge, or on the handle where Lytra moves its window itself.
/// Measured with the system's cursor position: the page's own numbers depend on
/// where the window is, which the drag itself changes, so each step would add to
/// the next and the window could grow without end.
struct Resize {
    /// `None` moves the window.
    edge: Option<Edge>,
    start: Rect,
    cursor: (f64, f64),
    /// The size of the display.
    largest: (f64, f64),
    applied: Option<Instant>,
}

/// About one change per frame. More only costs work that is never seen.
const RESIZE_EVERY: Duration = Duration::from_millis(16);
/// A move costs little, and a missing step is easy to see on a fast display.
const MOVE_EVERY: Duration = Duration::from_millis(7);

/// The size the page was last laid out for. The system's web view can miss a
/// change of the window's size and stretch the old picture instead.
#[derive(Default)]
struct Page {
    size: Option<(f64, f64)>,
    wrong_since: Option<Instant>,
    /// The right size, while the window is a little larger to get noticed.
    nudged: Option<Rect>,
    tries: u32,
}

const PAGE_GRACE: Duration = Duration::from_millis(250);
const PAGE_TRIES: u32 = 5;

impl Page {
    /// Returns the size to give the window, if the page has to be woken up.
    /// `shown` is the size at which the system shows the window, if known.
    fn check(&mut self, window: Rect, shown: Option<(f64, f64)>, now: Instant) -> Option<Rect> {
        if let Some(right) = self.nudged.take() {
            self.wrong_since = None;
            return Some(right);
        }
        let (width, height) = self.size?;
        if window.has_size((width, height)) && shown.is_none_or(|shown| window.has_size(shown)) {
            self.wrong_since = None;
            self.tries = 0;
            return None;
        }
        let since = *self.wrong_since.get_or_insert(now);
        if now.duration_since(since) < PAGE_GRACE || self.tries >= PAGE_TRIES {
            return None;
        }
        self.tries += 1;
        crate::log::line(&format!(
            "overlay: the page is {width}x{height} in a window of {}x{}, shown as {shown:?}, correcting",
            window.width, window.height
        ));
        self.nudged = Some(window);
        Some(Rect {
            height: window.height + 2.0,
            ..window
        })
    }
}

#[derive(Default)]
pub struct Overlay(Mutex<Inner>);

impl Overlay {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn state(&self) -> OverlayState {
        self.lock().shown
    }

    fn change(&self, app: &AppHandle, change: impl FnOnce(&mut OverlayState)) {
        let state = {
            let mut inner = self.lock();
            change(&mut inner.shown);
            inner.shown
        };
        let _ = app.emit("overlay", state);
    }
}

pub fn toggle(app: &AppHandle) {
    app.state::<Overlay>()
        .change(app, |state| state.resizing = !state.resizing);
}

pub fn move_handle(app: &AppHandle) {
    app.state::<Overlay>()
        .change(app, |state| state.corner = state.corner.next());
}

/// Starts in the lower middle of the main screen, clear of the Dock or taskbar.
/// The window may be on another display with another scale, so sizes are compared
/// in logical pixels.
pub fn place(window: &WebviewWindow) {
    let (Ok(Some(monitor)), Ok(size), Ok(scale)) = (
        window.primary_monitor(),
        window.inner_size(),
        window.scale_factor(),
    ) else {
        return;
    };
    let size = size.to_logical::<f64>(scale);
    let work = monitor.work_area();
    let origin = work.position.to_logical::<f64>(monitor.scale_factor());
    let room = work.size.to_logical::<f64>(monitor.scale_factor());
    let area = Rect {
        x: origin.x,
        y: origin.y,
        width: room.width,
        height: room.height,
    };
    let (x, y) = resting_place(area, size.width, size.height);
    let position = LogicalPosition::new(x, y);
    let _ = if cfg!(target_os = "macos") {
        window.set_position(position)
    } else {
        // Windows places by physical pixels of the screen it goes to.
        window.set_position(position.to_physical::<i32>(monitor.scale_factor()))
    };
}

/// How often to look whether the handle is still on a screen. It has to be missing
/// twice in a row, as screens come and go for a moment when they change.
const CHECK_REACH: Duration = Duration::from_secs(2);

/// Whether the window's screen was unplugged, or it was left where the handle
/// cannot be clicked.
fn is_lost(window: &WebviewWindow, inner: &mut Inner, now: Instant) -> bool {
    if inner.reach_checked.is_some_and(|at| now - at < CHECK_REACH) {
        return false;
    }
    inner.reach_checked = Some(now);
    let (Ok(position), Ok(size), Ok(scale), Ok(monitors)) = (
        window.outer_position(),
        window.inner_size(),
        window.scale_factor(),
        window.available_monitors(),
    ) else {
        return false;
    };
    // The Mac lays out its screens in logical pixels, Windows in physical ones.
    let unit = |scale: f64| {
        if cfg!(target_os = "macos") {
            scale
        } else {
            1.0
        }
    };
    let rect = |x: i32, y: i32, width: u32, height: u32, scale: f64| Rect {
        x: f64::from(x) / unit(scale),
        y: f64::from(y) / unit(scale),
        width: f64::from(width) / unit(scale),
        height: f64::from(height) / unit(scale),
    };
    let screens: Vec<Rect> = monitors
        .iter()
        .map(|m| {
            let (at, size) = (m.position(), m.size());
            rect(at.x, at.y, size.width, size.height, m.scale_factor())
        })
        .collect();
    let own = rect(position.x, position.y, size.width, size.height, scale);
    let handle = HANDLE_SIZE * scale / unit(scale);
    // No screens at all: the lid is closed.
    let lost = !screens.is_empty() && !in_reach(own, inner.shown.corner, handle, &screens);
    let twice = lost && inner.out_of_reach;
    inner.out_of_reach = lost && !twice;
    twice
}

/// Runs for the life of the app.
pub fn watch_cursor(app: AppHandle) {
    thread::Builder::new()
        .name("lytra-cursor".into())
        .spawn(move || loop {
            let (sender, receiver) = std::sync::mpsc::channel();
            let handle = app.clone();
            // One trip to the main thread per check, instead of one per value.
            let queued = app.run_on_main_thread(move || {
                let _ = sender.send(check(&handle));
            });
            if queued.is_err() {
                return;
            }
            // An error means the app is closing or the check gave up.
            let near = receiver.recv().unwrap_or(false);
            thread::sleep(if near { CHECK_NEAR } else { CHECK_FAR });
        })
        .expect("a thread for the cursor");
}

/// Returns whether the cursor is near the window.
fn check(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window("main") else {
        return false;
    };
    let overlay = app.state::<Overlay>();
    let Some((x, y)) = platform::cursor_in_window(&window) else {
        return false;
    };
    let Some(rect) = window_rect(&window) else {
        return false;
    };
    let shown = platform::shown_size(&window);
    let mut inner = overlay.lock();
    let now = Instant::now();
    if inner.moving_until.is_some() {
        let position = window.outer_position().ok().map(|p| (p.x, p.y));
        if position != inner.last_position {
            inner.last_position = position;
            inner.moving_until = Some(now + MOVE_GRACE);
        }
        if inner.moving_until.is_some_and(|until| now > until) {
            inner.moving_until = None;
            platform::moved(&window);
        }
    }
    if inner.resize.is_some() {
        // A step soon after another is skipped, so the last one may be missing.
        drop(inner);
        let _ = follow_edge(&window, &overlay, false);
        if !platform::button_down() {
            // The page may have missed it, and the window would stick to the cursor.
            end(&window, &overlay);
        }
        inner = overlay.lock();
    } else {
        if let Some(size) = inner.page.check(rect, shown, now) {
            // The window's own events may need the lock.
            let first = inner.page.nudged.is_some();
            drop(inner);
            if first {
                platform::resizing(&window, true);
            }
            let _ = platform::set_frame(&window, rect, size);
            if !first {
                platform::resizing(&window, false);
            }
            return true;
        }
    }
    let busy = inner.moving_until.is_some() || inner.resize.is_some();
    let near = x > -NEAR && y > -NEAR && x < rect.width + NEAR && y < rect.height + NEAR;
    // Not next to the cursor, where a drag may be about to begin.
    if !busy && !near && is_lost(&window, &mut inner, now) {
        drop(inner); // see above
        crate::log::line("overlay: the handle was off every screen, bringing the window back");
        place(&window);
        return true;
    }
    let clickable = busy
        || takes_clicks(
            x,
            y,
            rect.width,
            rect.height,
            inner.shown.corner,
            app.state::<Karaoke>().view().available,
            inner.shown.resizing,
        );
    if inner.lets_clicks_through != Some(!clickable)
        && window.set_ignore_cursor_events(!clickable).is_ok()
    {
        inner.lets_clicks_through = Some(!clickable);
    }
    busy || near
}

fn window_rect(window: &WebviewWindow) -> Option<Rect> {
    let scale = window.scale_factor().ok()?;
    let position = window.outer_position().ok()?.to_logical::<f64>(scale);
    let size = window.inner_size().ok()?.to_logical::<f64>(scale);
    Some(Rect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    })
}

/// For the Mac. On macOS 26, every second one of the system's own drags holds the
/// window back until the button is released, as it is in a space of its own. The
/// page goes on with `resize_step` and `resize_end`.
#[tauri::command]
pub fn move_begin(window: WebviewWindow, overlay: State<'_, Overlay>) {
    begin(&window, &overlay, None);
}

/// Everywhere else, the system moves the window.
#[tauri::command]
pub fn start_drag(window: WebviewWindow, overlay: State<'_, Overlay>) -> Result<(), String> {
    {
        let mut inner = overlay.lock();
        inner.last_position = window.outer_position().ok().map(|p| (p.x, p.y));
        inner.moving_until = Some(Instant::now() + MOVE_GRACE);
    }
    window.start_dragging().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn toggle_resizing(app: AppHandle) {
    toggle(&app);
}

#[tauri::command]
pub fn next_corner(app: AppHandle) {
    move_handle(&app);
}

#[tauri::command]
pub fn resize_begin(window: WebviewWindow, overlay: State<'_, Overlay>, edge: Edge) {
    begin(&window, &overlay, Some(edge));
}

fn begin(window: &WebviewWindow, overlay: &Overlay, edge: Option<Edge>) {
    let largest = window.current_monitor().ok().flatten().map(|monitor| {
        let size = monitor.size().to_logical::<f64>(monitor.scale_factor());
        (size.width, size.height)
    });
    platform::resizing(window, true);
    overlay.lock().resize = match (window_rect(window), platform::cursor(window), largest) {
        (Some(start), Some(cursor), Some(largest)) => Some(Resize {
            edge,
            start,
            cursor,
            largest,
            applied: None,
        }),
        _ => None,
    };
}

/// The cursor moved while dragging an edge.
#[tauri::command]
pub fn resize_step(window: WebviewWindow, overlay: State<'_, Overlay>) -> Result<(), String> {
    follow_edge(&window, &overlay, false).map_err(|error| error.to_string())
}

fn follow_edge(window: &WebviewWindow, overlay: &Overlay, last: bool) -> tauri::Result<()> {
    let next = {
        let mut inner = overlay.lock();
        let Some(resize) = inner.resize.as_mut() else {
            return Ok(());
        };
        let now = Instant::now();
        let every = if resize.edge.is_some() {
            RESIZE_EVERY
        } else {
            MOVE_EVERY
        };
        if !last
            && resize
                .applied
                .is_some_and(|at| now.duration_since(at) < every)
        {
            return Ok(());
        }
        resize.applied = Some(now);
        let Some((x, y)) = platform::cursor(window) else {
            return Ok(());
        };
        let (dx, dy) = (x - resize.cursor.0, y - resize.cursor.1);
        match resize.edge {
            Some(edge) => resized(resize.start, edge, dx, dy, resize.largest),
            None => Rect {
                x: resize.start.x + dx,
                y: resize.start.y + dy,
                ..resize.start
            },
        }
    };
    match window_rect(window) {
        Some(now) if now != next => platform::set_frame(window, now, next),
        _ => Ok(()),
    }
}

/// The page tells what size it is laid out for, whenever that changes.
#[tauri::command]
pub fn page_size(overlay: State<'_, Overlay>, width: f64, height: f64) {
    overlay.lock().page.size = Some((width, height));
}

#[tauri::command]
pub fn resize_end(window: WebviewWindow, overlay: State<'_, Overlay>) {
    end(&window, &overlay);
}

fn end(window: &WebviewWindow, overlay: &Overlay) {
    let _ = follow_edge(window, overlay, true);
    overlay.lock().resize = None;
    platform::resizing(window, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_of_the_wrong_size_is_woken_up() {
        let window = Rect {
            x: 10.0,
            y: 20.0,
            width: 800.0,
            height: 180.0,
        };
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut page = Page::default();
        assert_eq!(page.check(window, None, at(0)), None);
        page.size = Some((800.0, 180.0));
        assert_eq!(page.check(window, None, at(0)), None);
        // A page that is only a little late is left alone.
        page.size = Some((800.0, 120.0));
        assert_eq!(page.check(window, None, at(100)), None);
        let taller = page.check(window, None, at(400)).expect("a nudge");
        assert_eq!((taller.width, taller.height), (800.0, 182.0));
        assert_eq!(page.check(taller, None, at(430)), Some(window));
        // It does not go on forever if nothing helps.
        let nudges = (1..100)
            .filter(|n| page.check(window, None, at(500 + n * 300)).is_some())
            .count();
        assert!(nudges <= 2 * PAGE_TRIES as usize, "{nudges}");
        page.size = Some((800.0, 180.0));
        assert_eq!(page.check(window, None, at(90_000)), None);
        assert_eq!(page.tries, 0);
        // The same when the system goes on showing the old size.
        let shown = Some((700.0, 180.0));
        assert_eq!(page.check(window, shown, at(91_000)), None);
        assert!(page.check(window, shown, at(91_300)).is_some());
    }
}
