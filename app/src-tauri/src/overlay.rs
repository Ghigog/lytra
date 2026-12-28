//! The floating window: click-through, moving, resizing and the handle.
//!
//! Neither Tauri nor the systems offer click-through for part of a window, so a
//! timer compares the cursor with the clickable areas and switches it for the
//! whole window.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewWindow};

use crate::geometry::{resized, resting_place, takes_clicks, Corner, Edge, Rect};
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
    resize: Option<(Edge, Rect)>,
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
    let busy = inner.moving_until.is_some() || inner.resize.is_some();
    let clickable = busy
        || takes_clicks(
            x,
            y,
            rect.width,
            rect.height,
            inner.shown.corner,
            inner.shown.resizing,
        );
    if inner.lets_clicks_through != Some(!clickable)
        && window.set_ignore_cursor_events(!clickable).is_ok()
    {
        inner.lets_clicks_through = Some(!clickable);
    }
    busy || (x > -NEAR && y > -NEAR && x < rect.width + NEAR && y < rect.height + NEAR)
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
    let rect = window_rect(&window);
    overlay.lock().resize = rect.map(|rect| (edge, rect));
}

#[tauri::command]
pub fn resize_by(
    window: WebviewWindow,
    overlay: State<'_, Overlay>,
    dx: f64,
    dy: f64,
) -> Result<(), String> {
    let Some((edge, start)) = overlay.lock().resize else {
        return Ok(());
    };
    let rect = resized(start, edge, dx, dy);
    window
        .set_size(LogicalSize::new(rect.width, rect.height))
        .and_then(|()| {
            // Always set: on Mac, changing the size alone moves the top edge.
            window.set_position(LogicalPosition::new(rect.x, rect.y))
        })
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn resize_end(overlay: State<'_, Overlay>) {
    overlay.lock().resize = None;
}
