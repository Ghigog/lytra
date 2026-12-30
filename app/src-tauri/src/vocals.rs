//! Vocal removal, and keeping the lyrics in time with the delayed sound. Only
//! where the helper program is bundled: on the Mac.

use std::path::PathBuf;
use std::sync::PoisonError;
use std::time::Duration;

use lytra_vocals::{Status, Vocals};
use tauri::{App, AppHandle, Emitter, Manager};

use crate::{karaoke, log, plays, singing, Playback};

fn helper(app: &AppHandle) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let path = app.path().resource_dir().ok()?.join("mac/lytra-vocals");
    path.is_file().then_some(path)
}

/// Call after the playback exists.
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
        let _ = handle.run_on_main_thread(move || karaoke::follow(&app, status));
    };
    let on_sound = move |sound| singing::hear(&sound_handle, sound);
    app.manage(Vocals::new(helper, models, on_status, on_sound, log::line));
    karaoke::available(app.handle());
    if std::env::args().any(|arg| arg == "--karaoke") {
        karaoke::start(app.handle());
    }
    Ok(())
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
