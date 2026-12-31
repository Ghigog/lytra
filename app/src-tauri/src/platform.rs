//! The parts of the floating window that differ between systems.

use tauri::{App, WebviewWindow};

use crate::geometry::Rect;

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use crate::mac_space;
    use tauri::Manager;
    use tauri_nspanel::{
        tauri_panel, CollectionBehavior, ManagerExt, PanelLevel, StyleMask, WebviewWindowExt,
    };

    tauri_panel! {
        panel!(LyricsPanel {
            config: {
                can_become_key_window: false,
                is_floating_panel: true
            }
        })
    }

    /// Only a panel in an accessory app can appear over full-screen apps.
    pub fn prepare(app: &mut App, window: &WebviewWindow) -> tauri::Result<()> {
        app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        let panel = window.to_panel::<LyricsPanel>()?;
        panel.set_level(PanelLevel::Status.value());
        if let Err(error) = panel.add_style_mask(StyleMask::empty().nonactivating_panel().into()) {
            eprintln!("lytra: clicks on the handle may take focus: {error}");
        }
        panel.set_collection_behavior(
            CollectionBehavior::new()
                .can_join_all_spaces()
                .full_screen_auxiliary()
                .stationary()
                .into(),
        );
        panel.set_hides_on_deactivate(false);
        Ok(())
    }

    /// Once the window is on screen: keeps it still while desktops change.
    pub fn settle(window: &WebviewWindow) {
        if let Ok(panel) = window.app_handle().get_webview_panel(window.label()) {
            mac_space::keep_after_switches(panel.as_panel().windowNumber());
        }
    }

    /// The window moved, perhaps to another display with its own desktops.
    pub fn moved(window: &WebviewWindow) {
        if let Ok(panel) = window.app_handle().get_webview_panel(window.label()) {
            mac_space::keep(panel.as_panel().windowNumber());
        }
    }

    /// Around a change of size.
    pub fn resizing(window: &WebviewWindow, on: bool) {
        if let Ok(panel) = window.app_handle().get_webview_panel(window.label()) {
            let number = panel.as_panel().windowNumber();
            if on {
                mac_space::leave(number);
            } else {
                mac_space::come_back(number);
            }
        }
    }

    /// The size at which the system shows the window, if it can be told apart.
    pub fn shown_size(window: &WebviewWindow) -> Option<(f64, f64)> {
        let panel = window.app_handle().get_webview_panel(window.label()).ok()?;
        mac_space::shown_size(panel.as_panel().windowNumber())
    }

    pub fn show(window: &WebviewWindow) -> tauri::Result<()> {
        match window.app_handle().get_webview_panel(window.label()) {
            Ok(panel) => {
                panel.order_front_regardless();
                mac_space::keep(panel.as_panel().windowNumber());
                Ok(())
            }
            Err(_) => window.show(),
        }
    }

    /// Moves and resizes in one step. In two, the web view can lay itself out for
    /// the first and stay that way. `now` is where the window is.
    pub fn set_frame(window: &WebviewWindow, now: Rect, next: Rect) -> tauri::Result<()> {
        if let Ok(panel) = window.app_handle().get_webview_panel(window.label()) {
            let mut frame = panel.as_panel().frame();
            // Here y counts upwards, to the bottom edge.
            let top = frame.origin.y + frame.size.height - (next.y - now.y);
            frame.origin.x += next.x - now.x;
            frame.origin.y = top - next.height;
            frame.size.width = next.width;
            frame.size.height = next.height;
            panel.as_panel().setFrame_display(frame, true);
        }
        Ok(())
    }

    /// Where the cursor is on the desktop, counted downwards. Only for measuring
    /// how far it moved.
    pub fn cursor(_window: &WebviewWindow) -> Option<(f64, f64)> {
        let cursor = objc2_app_kit::NSEvent::mouseLocation();
        Some((cursor.x, -cursor.y))
    }

    pub fn button_down() -> bool {
        objc2_app_kit::NSEvent::pressedMouseButtons() & 1 == 1
    }

    /// Reads both values in the same screen coordinates, so displays with
    /// different scales cannot disagree. Call on the main thread.
    pub fn cursor_in_window(window: &WebviewWindow) -> Option<(f64, f64)> {
        let panel = window.app_handle().get_webview_panel(window.label()).ok()?;
        let frame = panel.as_panel().frame();
        let cursor = objc2_app_kit::NSEvent::mouseLocation();
        Some((
            cursor.x - frame.origin.x,
            frame.origin.y + frame.size.height - cursor.y,
        ))
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;
    use tauri::{LogicalPosition, LogicalSize};

    pub fn prepare(_app: &mut App, _window: &WebviewWindow) -> tauri::Result<()> {
        Ok(())
    }

    pub fn settle(_window: &WebviewWindow) {}

    pub fn moved(_window: &WebviewWindow) {}

    pub fn resizing(_window: &WebviewWindow, _on: bool) {}

    /// Only the Mac can tell.
    pub fn button_down() -> bool {
        true
    }

    pub fn shown_size(_window: &WebviewWindow) -> Option<(f64, f64)> {
        None
    }

    pub fn show(window: &WebviewWindow) -> tauri::Result<()> {
        window.show()
    }

    pub fn set_frame(window: &WebviewWindow, _now: Rect, next: Rect) -> tauri::Result<()> {
        window.set_size(LogicalSize::new(next.width, next.height))?;
        window.set_position(LogicalPosition::new(next.x, next.y))
    }

    pub fn cursor(window: &WebviewWindow) -> Option<(f64, f64)> {
        let cursor = window.cursor_position().ok()?;
        let scale = window.scale_factor().ok()?;
        Some((cursor.x / scale, cursor.y / scale))
    }

    pub fn cursor_in_window(window: &WebviewWindow) -> Option<(f64, f64)> {
        let cursor = window.cursor_position().ok()?;
        let position = window.inner_position().ok()?;
        let scale = window.scale_factor().ok()?;
        Some((
            (cursor.x - f64::from(position.x)) / scale,
            (cursor.y - f64::from(position.y)) / scale,
        ))
    }
}

pub use imp::*;
