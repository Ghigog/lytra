//! Karaoke mode: takes the singer out of the song, and scores whoever sings
//! instead. A button in the window turns it on, where the helper program for
//! the sound is bundled: on the Mac.

use std::sync::{Mutex, MutexGuard, PoisonError};

use lytra_vocals::{Status, Vocals};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::singing;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Stage {
    #[default]
    Off,
    /// The first time only.
    Downloading,
    Preparing,
    /// No sound arrived so far. Also what a refused permission looks like.
    Waiting,
    On,
}

/// The `karaoke` event.
#[derive(Debug, Clone, Default, Serialize)]
pub struct View {
    /// Whether it can be turned on at all.
    pub available: bool,
    stage: Stage,
    percent: u8,
    /// What went wrong, for the person to read.
    message: Option<String>,
}

#[derive(Default)]
pub struct Karaoke(Mutex<View>);

impl Karaoke {
    fn lock(&self) -> MutexGuard<'_, View> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn view(&self) -> View {
        self.lock().clone()
    }

    fn change(&self, app: &AppHandle, change: impl FnOnce(&mut View)) {
        let mut view = self.lock();
        change(&mut view);
        let _ = app.emit("karaoke", &*view);
    }
}

pub fn available(app: &AppHandle) {
    app.state::<Karaoke>()
        .change(app, |view| view.available = true);
}

pub fn start(app: &AppHandle) {
    let Some(vocals) = app.try_state::<Vocals>() else {
        return;
    };
    app.state::<Karaoke>().change(app, |view| {
        view.stage = Stage::Preparing;
        view.message = None;
    });
    singing::begin(app);
    vocals.set_scoring(true);
    vocals.start();
}

pub fn stop(app: &AppHandle) {
    let Some(vocals) = app.try_state::<Vocals>() else {
        return;
    };
    vocals.set_scoring(false);
    vocals.stop();
    ended(app, None);
}

#[tauri::command]
pub fn toggle_karaoke(app: AppHandle) {
    if app.state::<Karaoke>().view().stage == Stage::Off {
        start(&app);
    } else {
        stop(&app);
    }
}

fn ended(app: &AppHandle, message: Option<String>) {
    singing::end(app);
    app.state::<Karaoke>().change(app, |view| {
        view.stage = Stage::Off;
        view.message = message;
    });
}

/// Vocal removal has news. Call on the main thread, like all the others.
pub fn follow(app: &AppHandle, status: Status) {
    let (stage, percent) = match status {
        Status::Off => return ended(app, None),
        Status::Failed { message } => return ended(app, Some(message)),
        Status::Downloading { percent } => (Stage::Downloading, percent),
        Status::Preparing => (Stage::Preparing, 0),
        Status::On { hearing, .. } if hearing => (Stage::On, 0),
        Status::On { .. } => (Stage::Waiting, 0),
    };
    let karaoke = app.state::<Karaoke>();
    if karaoke.view().stage == Stage::Off {
        return; // turned off since
    }
    karaoke.change(app, |view| (view.stage, view.percent) = (stage, percent));
}

/// Karaoke goes on, but something is missing: the microphone.
pub fn say(app: &AppHandle, message: Option<String>) {
    app.state::<Karaoke>()
        .change(app, |view| view.message = message);
}
