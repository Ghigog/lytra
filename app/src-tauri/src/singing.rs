//! The "Score my singing" menu item: compares what the microphone hears with
//! the voice that vocal removal takes out, and tells the interface how it goes.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use lytra_core::{parts, LyricsState, NowPlaying, SourceEvent};
use lytra_score::{Hint, Rating, Scorer};
use lytra_vocals::{Sound, Vocals};
use serde::Serialize;
use tauri::menu::{CheckMenuItem, MenuItem};
use tauri::{App, AppHandle, Emitter, Manager, Wry};

use crate::{align, log, vocals};

const HINT: &str = "Sing along and see how well you hit the notes";
/// A song position that is this much further back than expected is a jump.
const BACK_MS: u64 = 3000;
/// A jump to the start from this close to the end is the song playing again.
const NEAR_END_MS: u64 = 15_000;
/// A rating for less of the song than this, in percent, would say little.
const LEAST_SUNG: u8 = 15;

pub struct Items {
    pub switch: CheckMenuItem<Wry>,
    pub status: MenuItem<Wry>,
}

/// Samples of the original to take in after each piece from the microphone, of
/// 100 ms. All at once would hold up the singer's line for a quarter of a second.
const PART: usize = 1600;
const PARTS: usize = 3;
/// With more than this waiting, the microphone must have stopped.
const MOST_PARTS: usize = 50;

/// The original's voice, and what is played instead.
struct Part {
    at: i64,
    voice: Vec<f32>,
    played: Vec<f32>,
}

fn split<'a>(at: i64, voice: &'a [f32], played: &'a [f32]) -> impl Iterator<Item = Part> + 'a {
    // The two are as long as each other, but may not be if something went wrong.
    let mut played = played.chunks(PART);
    (at..)
        .step_by(PART)
        .zip(voice.chunks(PART))
        .map(move |(at, voice)| Part {
            at,
            voice: voice.to_vec(),
            played: played.next().unwrap_or_default().to_vec(),
        })
}

/// The `singing` event.
#[derive(Debug, Clone, Default, Serialize)]
pub struct View {
    on: bool,
    /// The score so far, once there is enough to go by.
    score: Option<u8>,
    hint: Option<Hint>,
    /// When the song has words, as start and end in milliseconds. The melody is
    /// only shown then. `None` if that is not known.
    parts: Option<Vec<(u64, u64)>>,
}

/// The `rating` event, sent when a song ends.
#[derive(Debug, Clone, Serialize)]
struct Result {
    title: String,
    #[serde(flatten)]
    rating: Rating,
}

/// How much of the time goes into scoring, for the log.
struct Load {
    since: Instant,
    busy: Duration,
}

impl Default for Load {
    fn default() -> Self {
        Self {
            since: Instant::now(),
            busy: Duration::ZERO,
        }
    }
}

impl Load {
    fn add(&mut self, busy: Duration) {
        self.busy += busy;
        let time = self.since.elapsed();
        if time > Duration::from_secs(30) {
            let share = self.busy.as_secs_f64() / time.as_secs_f64();
            log::line(&format!("singing: busy {:.0}% of the time", share * 100.0));
            *self = Self::default();
        }
    }
}

#[derive(Default)]
struct State {
    /// Exists while scoring is on.
    scorer: Option<Scorer>,
    /// What of the original the scorer did not take in yet.
    waiting: VecDeque<Part>,
    listening: bool,
    song: Option<(NowPlaying, Instant)>,
    /// Whether the rating of this song was sent, as another one is on its way.
    ending: bool,
    load: Load,
    view: View,
}

impl State {
    fn song_ms(&self) -> u64 {
        self.song.as_ref().map_or(0, |(song, at)| {
            let since = if song.playing {
                at.elapsed().as_millis() as u64
            } else {
                0
            };
            song.position_ms + since
        })
    }

    /// Paused, or nothing is heard yet. Without a song it is not known.
    fn paused(&self) -> bool {
        self.song.as_ref().is_some_and(|(song, _)| !song.playing)
    }

    /// The player is at `event` already, which is heard later. Returns the
    /// rating if that is another song, so that it shows before that one begins.
    fn coming(&mut self, event: &SourceEvent) -> Option<Result> {
        let (SourceEvent::NowPlaying(next), Some((song, _))) = (event, &self.song) else {
            return None;
        };
        if self.ending || (&next.title, &next.artist) == (&song.title, &song.artist) {
            return None;
        }
        self.ending = true;
        self.result()
    }

    /// How it went so far.
    fn result(&self) -> Option<Result> {
        let (song, _) = self.song.as_ref()?;
        let rating = self.scorer.as_ref()?.rating();
        Some(Result {
            title: song.title.clone(),
            rating: rating.filter(|r| r.sung >= LEAST_SUNG)?,
        })
    }

    /// Takes in what is playing now. Returns the rating of a song that ended.
    fn follow(&mut self, event: &SourceEvent) -> Option<Result> {
        let before = self.song_ms();
        let old = self.song.take();
        if let SourceEvent::NowPlaying(song) = event {
            self.song = Some((song.clone(), Instant::now()));
        }
        let (old, _) = old?;
        let scorer = self.scorer.as_mut()?;
        if let Some((new, _)) = &self.song {
            if (&new.title, &new.artist) == (&old.title, &old.artist) {
                if new.position_ms + BACK_MS > before {
                    return None;
                }
                let ended = old.duration_ms > 0 && before + NEAR_END_MS > old.duration_ms;
                if !(ended && new.position_ms < NEAR_END_MS) {
                    scorer.back_to(new.position_ms);
                    return None;
                }
            }
        }
        let rating = scorer.finish();
        self.ending = false;
        self.view.score = None;
        self.view.hint = None;
        Some(Result {
            title: old.title,
            rating: rating.filter(|r| r.sung >= LEAST_SUNG)?,
        })
    }
}

#[derive(Default)]
pub struct Singing(Mutex<State>);

impl Singing {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn view(&self) -> View {
        self.lock().view.clone()
    }
}

pub fn menu_items(app: &App) -> tauri::Result<Items> {
    Ok(Items {
        switch: CheckMenuItem::with_id(
            app,
            "score",
            "Score my singing (experimental)",
            true,
            false,
            None::<&str>,
        )?,
        status: MenuItem::with_id(app, "score-status", HINT, false, None::<&str>)?,
    })
}

pub fn toggle(app: &AppHandle) {
    let on = app
        .try_state::<Items>()
        .is_some_and(|items| items.switch.is_checked().unwrap_or(false));
    if on {
        begin(app);
    } else {
        end(app);
    }
}

/// Also turns on vocal removal, where the original singer's voice comes from.
pub fn begin(app: &AppHandle) {
    let Some(vocals) = app.try_state::<Vocals>() else {
        return;
    };
    {
        let mut state = app.state::<Singing>().inner().lock();
        let mut scorer = Scorer::default();
        scorer.only(state.view.parts.clone());
        state.scorer = Some(scorer);
        state.waiting.clear();
        state.listening = false;
        state.view.on = true;
        let _ = app.emit("singing", &state.view);
    }
    show(app, true, "Getting ready…");
    vocals.set_scoring(true);
    vocals::start(app);
}

/// Call on the main thread.
pub fn end(app: &AppHandle) {
    {
        let mut state = app.state::<Singing>().inner().lock();
        if state.scorer.take().is_none() {
            return;
        }
        state.view = View {
            parts: state.view.parts.take(),
            ..View::default()
        };
        let _ = app.emit("singing", &state.view);
    }
    if let Some(vocals) = app.try_state::<Vocals>() {
        vocals.set_scoring(false);
    }
    show(app, false, HINT);
}

fn show(app: &AppHandle, on: bool, status: &str) {
    if let Some(items) = app.try_state::<Items>() {
        let _ = items.switch.set_checked(on);
        let _ = items.status.set_text(status);
    }
}

/// Follows the song, as it is heard.
pub fn follow(app: &AppHandle, event: &SourceEvent) {
    let mut state = app.state::<Singing>().inner().lock();
    if let Some(result) = state.follow(event) {
        log::line(&format!("singing: {result:?}"));
        let _ = app.emit("rating", result);
        let _ = app.emit("singing", &state.view);
    }
}

/// The song that is heard now, unless it is paused, and where it is.
pub fn playing(app: &AppHandle) -> Option<(NowPlaying, u64)> {
    let state = app.state::<Singing>().inner().lock();
    let (song, _) = state.song.as_ref().filter(|(song, _)| song.playing)?;
    Some((song.clone(), state.song_ms()))
}

/// The lyrics changed, and with them when somebody sings.
pub fn lyrics(app: &AppHandle, lyrics: &LyricsState) {
    let parts = parts::singing(lyrics);
    let mut state = app.state::<Singing>().inner().lock();
    if state.view.parts == parts {
        return;
    }
    if let Some(scorer) = &mut state.scorer {
        scorer.only(parts.clone());
    }
    state.view.parts = parts;
    if state.view.on {
        let _ = app.emit("singing", &state.view);
    }
}

/// The player went on, and it will be heard after the delay.
pub fn coming(app: &AppHandle, event: &SourceEvent) {
    if let Some(result) = app.state::<Singing>().inner().lock().coming(event) {
        let _ = app.emit("rating", result);
    }
}

/// The person stopped the song after its last words, which the page knows. The
/// song may still go on later, and the rating with it.
#[tauri::command]
pub fn rate_song(app: AppHandle) {
    let state = app.state::<Singing>().inner().lock();
    if let Some(result) = state.result() {
        let _ = app.emit("rating", result);
    }
}

/// The person skipped, so nothing is heard for a while.
pub fn skip(app: &AppHandle, silence: Duration) {
    let mut state = app.state::<Singing>().inner().lock();
    if let Some(scorer) = &mut state.scorer {
        scorer.skip_ahead(silence.as_secs_f64());
        let _ = app.emit("melody", scorer.melody());
    }
}

/// Takes in what vocal removal and the microphone hear.
pub fn hear(app: &AppHandle, sound: Sound) {
    if let Sound::Voice { ahead_ms, levels } = &sound {
        return align::hear(app, *ahead_ms, levels);
    }
    let status = {
        let mut state = app.state::<Singing>().inner().lock();
        let song_ms = state.song_ms();
        let paused = state.paused();
        let state = &mut *state;
        let began = Instant::now();
        let Some(scorer) = &mut state.scorer else {
            return;
        };
        match sound {
            Sound::Restart => {
                state.waiting.clear();
                scorer.restart();
                return;
            }
            Sound::Original { at, voice, played } => {
                state.waiting.extend(split(at, &voice, &played));
                if state.listening && state.waiting.len() < MOST_PARTS {
                    return; // bit by bit, after the microphone's
                }
                for part in state.waiting.drain(..) {
                    scorer.original(part.at, &part.voice, &part.played);
                }
                state.load.add(began.elapsed());
                let _ = app.emit("melody", scorer.melody());
                return;
            }
            Sound::Singer { at, mut sound } => {
                if paused {
                    // The time goes on, but nobody is listened to.
                    sound.fill(0.0);
                }
                state.listening = true;
                let hint = scorer.microphone(at, &sound, song_ms);
                let _ = app.emit("melody", scorer.melody());
                let count = state.waiting.len().min(PARTS);
                for part in state.waiting.drain(..count) {
                    scorer.original(part.at, &part.voice, &part.played);
                }
                state.load.add(began.elapsed());
                if let Some(hint) = hint {
                    let score = scorer.rating().map(|r| r.score);
                    log::line(&format!("singing: {hint:?}, {score:?} so far"));
                    state.view.score = score;
                    state.view.hint = Some(hint);
                    let _ = app.emit("singing", &state.view);
                }
                return;
            }
            Sound::Microphone { name } => format!("Listening with {name}"),
            Sound::NoMicrophone { message } => {
                state.listening = false;
                message
            }
            Sound::Voice { .. } => return, // see above
        }
    };
    log::line(&format!("singing: {status}"));
    let handle = app.clone();
    // Not waited for: the main thread may itself be turning this off.
    let _ = app.run_on_main_thread(move || {
        if handle.state::<Singing>().inner().lock().scorer.is_some() {
            show(&handle, true, &status);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, position_ms: u64) -> SourceEvent {
        SourceEvent::NowPlaying(NowPlaying {
            title: title.into(),
            artist: "A".into(),
            album: String::new(),
            position_ms,
            duration_ms: 200_000,
            playing: false,
        })
    }

    #[test]
    fn the_original_is_taken_in_parts() {
        let sound: Vec<f32> = (0..4000).map(|v| v as f32).collect();
        let parts: Vec<_> = split(-100, &sound, &sound).collect();
        let starts: Vec<_> = parts.iter().map(|p| p.at).collect();
        assert_eq!(starts, [-100, 1500, 3100]);
        let voice: Vec<f32> = parts.iter().flat_map(|p| p.voice.clone()).collect();
        assert_eq!(voice, sound);
        assert_eq!(parts[2].voice, parts[2].played);
        assert_eq!(split(0, &sound, &[]).count(), 3);
    }

    #[test]
    fn songs_without_singing_get_no_rating() {
        let mut state = State {
            scorer: Some(Scorer::default()),
            ..State::default()
        };
        for event in [song("a", 0), song("a", 190_000), song("a", 0), song("b", 0)] {
            assert!(state.coming(&event).is_none());
            assert!(state.follow(&event).is_none());
        }
        assert!(state.paused() && !state.ending);
        assert_eq!(state.song_ms(), 0);
        assert!(state.follow(&SourceEvent::Idle).is_none());
        assert!(state.song.is_none());
    }
}
