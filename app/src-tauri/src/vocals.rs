//! The "Remove vocals" menu item, and keeping the lyrics in time with the
//! delayed sound. Shown only where the helper program is bundled: on the Mac.

use std::path::PathBuf;
use std::sync::PoisonError;
use std::time::Duration;

use lytra_vocals::{Status, Vocals};
use tauri::menu::{CheckMenuItem, MenuItem};
use tauri::{App, AppHandle, Emitter, Manager, Wry};

use crate::{log, plays, singing, Playback};

pub struct Items {
    pub switch: CheckMenuItem<Wry>,
    pub status: MenuItem<Wry>,
}

const HINT: &str = "Mutes singing in whatever is playing";

fn helper(app: &AppHandle) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let path = app.path().resource_dir().ok()?.join("mac/lytra-vocals");
    path.is_file().then_some(path)
}

pub fn menu_items(app: &App) -> tauri::Result<Option<Items>> {
    if helper(app.handle()).is_none() {
        return Ok(None);
    }
    Ok(Some(Items {
        switch: CheckMenuItem::with_id(
            app,
            "vocals",
            "Remove vocals (experimental)",
            true,
            false,
            None::<&str>,
        )?,
        status: MenuItem::with_id(app, "vocals-status", HINT, false, None::<&str>)?,
    }))
}

/// Call after the menu and the playback exist.
pub fn setup(app: &App) -> tauri::Result<()> {
    let Some(helper) = helper(app.handle()) else {
        return Ok(());
    };
    let models = app.path().app_local_data_dir()?.join("models");
    let handle = app.handle().clone();
    let sound_handle = handle.clone();
    let on_status = move |status| {
        log::line(&format!("vocals: {status:?}"));
        let delay = match status {
            Status::On { delay, .. } => delay,
            _ => Duration::ZERO,
        };
        let playback = handle.state::<Playback>();
        let changed = playback.delayed.delay() != delay;
        // Asked first, as the song then stands still until it is heard.
        let playing = plays(&playback.song.lock().unwrap_or_else(PoisonError::into_inner));
        playback.delayed.set_delay(delay);
        if changed && playing && !delay.is_zero() {
            let _ = handle.emit("starting", delay.as_millis() as u64);
        }
        let app = handle.clone();
        // Not waited for: the main thread may itself be turning this off.
        let _ = handle.run_on_main_thread(move || {
            if let Some(items) = app.try_state::<Items>() {
                let on = !matches!(status, Status::Off | Status::Failed { .. });
                let _ = items.switch.set_checked(on);
                let _ = items.status.set_text(describe(&status));
                if !on {
                    singing::end(&app);
                }
            }
        });
    };
    let on_sound = move |sound| singing::hear(&sound_handle, sound);
    app.manage(Vocals::new(helper, models, on_status, on_sound, log::line));
    if std::env::args().any(|arg| arg == "--remove-vocals") {
        app.state::<Vocals>().start();
    }
    if std::env::args().any(|arg| arg == "--score") {
        singing::begin(app.handle());
    }
    Ok(())
}

fn describe(status: &Status) -> String {
    match status {
        Status::Off => HINT.into(),
        Status::Downloading { percent } => format!(
            "Downloading, {percent}% of {} MB",
            lytra_vocals::MODEL_BYTES / 1_000_000
        ),
        Status::Preparing => "Getting ready…".into(),
        Status::On {
            delay,
            hearing: true,
        } => format!("On, {:.1} seconds behind", delay.as_secs_f64()),
        // Also what a refused permission looks like.
        Status::On { hearing: false, .. } => {
            "Waiting for sound. If a song is playing, allow System Audio Recording.".into()
        }
        Status::Failed { message } => format!("Stopped: {message}"),
    }
}

/// Turns it on if it is off.
pub fn start(app: &AppHandle) {
    let (Some(items), Some(vocals)) = (app.try_state::<Items>(), app.try_state::<Vocals>()) else {
        return;
    };
    if !items.switch.is_checked().unwrap_or(false) {
        let _ = items.switch.set_checked(true);
        vocals.start();
    }
}

pub fn toggle(app: &AppHandle) {
    let (Some(items), Some(vocals)) = (app.try_state::<Items>(), app.try_state::<Vocals>()) else {
        return;
    };
    // The system has already flipped the check mark.
    if items.switch.is_checked().unwrap_or(false) {
        vocals.start();
    } else {
        vocals.stop();
    }
}

pub fn skip(app: &AppHandle, ago: Duration) {
    if let Some(vocals) = app.try_state::<Vocals>() {
        vocals.skip(ago);
    }
}

pub fn stop(app: &AppHandle) {
    if let Some(vocals) = app.try_state::<Vocals>() {
        vocals.stop();
    }
}
