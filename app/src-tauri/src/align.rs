//! Lines the lyrics up with the singing. Works while vocal removal is on, as
//! that is where the singer's voice comes from.

use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Instant;

use lytra_core::align::{shifted, Heard};
use lytra_core::{LyricLine, LyricsState};
use tauri::{AppHandle, Manager};

use crate::{log, singing, Playback};

/// Pieces of sound, of about 2 seconds, before the other versions of the lyrics
/// are looked up, so that skipping through songs does not ask for them all.
const SETTLE: usize = 4;
/// It is enough to compare after every so many pieces.
const EVERY: usize = 3;

#[derive(Default)]
struct State {
    /// Title and artist.
    song: (String, String),
    heard: Heard,
    pieces: usize,
    /// Every timing of the words there is, once they arrived.
    versions: Vec<Vec<LyricLine>>,
}

#[derive(Default)]
pub struct Align(Mutex<State>);

/// The voice from `ahead_ms` from now on, in decibels for each tenth of a second.
pub fn hear(app: &AppHandle, ahead_ms: i64, levels: &[f32]) {
    let Some((song, now_ms)) = singing::playing(app) else {
        return;
    };
    let Some(at_ms) = now_ms.checked_add_signed(ahead_ms) else {
        return;
    };
    if song.duration_ms > 0 && at_ms > song.duration_ms {
        return; // this is the next song already
    }
    let align = app.state::<Align>();
    let mut state = align.0.lock().unwrap_or_else(PoisonError::into_inner);
    let name = (song.title.clone(), song.artist.clone());
    if state.song != name {
        *state = State {
            song: name,
            ..State::default()
        };
    }
    state.heard.add(at_ms, levels);
    state.pieces += 1;
    if state.pieces == SETTLE {
        let app = app.clone();
        thread::spawn(move || {
            let versions = app.state::<Playback>().session.versions(&song);
            log::line(&format!("lyrics: {} versions to compare", versions.len()));
            let align = app.state::<Align>();
            let mut state = align.0.lock().unwrap_or_else(PoisonError::into_inner);
            if state.song == (song.title, song.artist) {
                state.versions = versions;
            }
        });
        return;
    }
    if !state.pieces.is_multiple_of(EVERY) || state.versions.is_empty() {
        return;
    }

    let began = Instant::now();
    let session = &app.state::<Playback>().session;
    let shown = match session.lyrics() {
        LyricsState::Synced { lines } => Some(lines),
        LyricsState::Loading | LyricsState::None => return,
        _ => None,
    };
    let known = shown.is_some();
    let versions: Vec<_> = shown.into_iter().chain(state.versions.clone()).collect();
    let place = state.heard.place(&versions, known);
    let guess = state.heard.guess;
    drop(state);
    let took = began.elapsed();
    if let Some(guess) = guess {
        log::line(&format!(
            "lyrics: likeliest is version {} of {}, {} ms later, sure by {:.1}",
            guess.version + 1,
            versions.len(),
            guess.shift_ms,
            guess.sure
        ));
    }
    if let Some(place) = place {
        log::line(&format!(
            "lyrics: moved to version {} of {}, {} ms later, sure by {:.1}. Took {took:?}",
            place.version + 1,
            versions.len(),
            place.shift_ms,
            place.sure
        ));
        session.correct(&song, shifted(&versions[place.version], place.shift_ms));
    }
}

/// What the log says about the lyrics that are shown.
pub fn describe(lyrics: &LyricsState) -> String {
    match lyrics {
        LyricsState::Synced { lines } => {
            let at = |line: Option<&LyricLine>| line.map_or(0, |l| l.start_ms);
            let (first, last) = (at(lines.first()), at(lines.last()));
            format!("lyrics: {} lines, from {first} to {last} ms", lines.len())
        }
        LyricsState::Plain { .. } => "lyrics: only words, without times".into(),
        other => format!("lyrics: {other:?}"),
    }
}
