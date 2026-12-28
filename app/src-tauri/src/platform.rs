//! The parts of the floating window that differ between systems.

use tauri::{App, WebviewWindow};

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use objc2_app_kit::NSEvent;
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

    pub fn show(window: &WebviewWindow) -> tauri::Result<()> {
        match window.app_handle().get_webview_panel(window.label()) {
            Ok(panel) => {
                panel.order_front_regardless();
                Ok(())
            }
            Err(_) => window.show(),
        }
    }

    /// Reads both values in the same screen coordinates, so displays with
    /// different scales cannot disagree. Call on the main thread.
    pub fn cursor_in_window(window: &WebviewWindow) -> Option<(f64, f64)> {
        let panel = window.app_handle().get_webview_panel(window.label()).ok()?;
        let frame = panel.as_panel().frame();
        let cursor = NSEvent::mouseLocation();
        Some((
            cursor.x - frame.origin.x,
            frame.origin.y + frame.size.height - cursor.y,
        ))
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;

    pub fn prepare(_app: &mut App, _window: &WebviewWindow) -> tauri::Result<()> {
        Ok(())
    }

    pub fn show(window: &WebviewWindow) -> tauri::Result<()> {
        window.show()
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
