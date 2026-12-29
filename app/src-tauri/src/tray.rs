//! The menu bar or tray menu. The window has no Dock or taskbar entry, so this
//! is the only way to quit.

use std::path::{Path, PathBuf};
use std::process::Command;

use tauri::menu::{CheckMenuItem, MenuBuilder, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{App, AppHandle, Manager};

use crate::{log, overlay, set_guess_words, set_sample, singing, vocals, Sample};

/// The credits that the vocal model's licence asks for. Only the Mac app has them,
/// as only it can download the model.
fn credits(app: &AppHandle) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let path = app.path().resource_dir().ok()?.join("CREDITS.txt");
    path.is_file().then_some(path)
}

/// In the system's file manager.
fn show_file(path: &Path) {
    let _ = if cfg!(target_os = "macos") {
        Command::new("/usr/bin/open").arg("-R").arg(path).spawn()
    } else if cfg!(windows) {
        let mut select = std::ffi::OsString::from("/select,");
        select.push(path);
        Command::new("explorer").arg(select).spawn()
    } else {
        Command::new("xdg-open")
            .arg(path.parent().unwrap_or(path))
            .spawn()
    };
}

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
    let guess = CheckMenuItem::with_id(
        app,
        "guess",
        "Guess word timing when missing",
        true,
        false,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "Quit Lytra", true, None::<&str>)?;
    let mut menu = MenuBuilder::new(app)
        .items(&[&resize, &corner, &recenter])
        .separator();
    if let Some(items) = vocals::menu_items(app)? {
        let score = singing::menu_items(app)?;
        menu = menu
            .items(&[&items.switch, &items.status, &score.switch, &score.status])
            .separator();
        app.manage(items);
        app.manage(score);
    }
    let mut menu = menu.items(&[&guess, &sample]).separator();
    if credits(app.handle()).is_some() {
        menu = menu.text("credits", "Credits and licences");
    }
    let menu = menu.text("log", "Show log file").item(&quit).build()?;

    let mut tray = TrayIconBuilder::with_id("lytra")
        .tooltip("Lytra")
        .menu(&menu)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "sample" => set_sample(app, sample.is_checked().unwrap_or(false)),
            "guess" => set_guess_words(app, guess.is_checked().unwrap_or(false)),
            "vocals" => vocals::toggle(app),
            "score" => singing::toggle(app),
            "resize" => overlay::toggle(app),
            "corner" => overlay::move_handle(app),
            "place" => {
                if let Some(window) = app.get_webview_window("main") {
                    overlay::place(&window);
                }
            }
            "credits" => {
                if let Some(path) = credits(app) {
                    // In the text editor, whatever opens .txt files otherwise.
                    let _ = Command::new("/usr/bin/open").arg("-t").arg(path).status();
                }
            }
            "log" => {
                if let Some(path) = log::path(app) {
                    show_file(&path);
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
