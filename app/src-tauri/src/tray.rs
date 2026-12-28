//! The menu bar or tray menu. The window has no Dock or taskbar entry, so this
//! is the only way to quit.

use tauri::menu::{CheckMenuItem, MenuBuilder, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{App, Manager};

use crate::{overlay, set_sample, Sample};

pub fn create(app: &App) -> tauri::Result<()> {
    let sample_on = app.state::<Sample>().is_on();
    let sample = CheckMenuItem::with_id(
        app,
        "sample",
        "Play sample song",
        true,
        sample_on,
        None::<&str>,
    )?;
    let resize = MenuItem::with_id(app, "resize", "Resize window", true, None::<&str>)?;
    let corner = MenuItem::with_id(
        app,
        "corner",
        "Move handle to next corner",
        true,
        None::<&str>,
    )?;
    let recenter = MenuItem::with_id(app, "place", "Bring window back", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Lytra", true, None::<&str>)?;
    let menu = MenuBuilder::new(app)
        .items(&[&resize, &corner, &recenter])
        .separator()
        .item(&sample)
        .separator()
        .item(&quit)
        .build()?;

    let mut tray = TrayIconBuilder::with_id("lytra")
        .tooltip("Lytra")
        .menu(&menu)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "sample" => set_sample(app, sample.is_checked().unwrap_or(false)),
            "resize" => overlay::toggle(app),
            "corner" => overlay::move_handle(app),
            "place" => {
                if let Some(window) = app.get_webview_window("main") {
                    overlay::place(&window);
                }
            }
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}
