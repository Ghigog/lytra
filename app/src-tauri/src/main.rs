#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod align;
mod geometry;
mod karaoke;
mod log;
#[cfg(target_os = "macos")]
mod mac_space;
mod overlay;
mod platform;
mod singing;
mod tray;
mod vocals;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use lytra_core::delay::Delayed;
use lytra_core::estimate;
use lytra_core::lrclib::LrclibClient;
use lytra_core::session::Session;
use lytra_core::{LyricsState, NowPlaying, SourceEvent};
use lytra_song_source::{SourceConfig, SourceHandle};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindowBuilder};

use overlay::{Overlay, OverlayState};

/// What the interface needs when it starts or reloads.
#[derive(Serialize)]
struct Snapshot {
    song: SourceEvent,
    lyrics: LyricsState,
    overlay: OverlayState,
    singing: singing::View,
    karaoke: karaoke::View,
    sample: bool,
}

struct Playback {
    song: Mutex<SourceEvent>,
    session: Session,
    /// Between the song source and everything else.
    delayed: Delayed,
    source: Mutex<Option<SourceHandle>>,
}

/// Whether to guess word timing for songs that only have line timing.
pub struct GuessWords(AtomicBool);

impl GuessWords {
    fn apply(&self, mut state: LyricsState) -> LyricsState {
        if let (true, LyricsState::Synced { lines }) = (self.0.load(Ordering::Relaxed), &mut state)
        {
            estimate::fill_words(lines);
        }
        state
    }
}

pub fn set_guess_words(app: &AppHandle, on: bool) {
    let guess = app.state::<GuessWords>();
    guess.0.store(on, Ordering::Relaxed);
    let lyrics = app.state::<Playback>().session.lyrics();
    let _ = app.emit("lyrics", guess.apply(lyrics));
}

/// Whether the built-in sample song is on. It shows word-by-word highlighting.
pub struct Sample(AtomicBool);

impl Sample {
    pub fn is_on(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

pub fn set_sample(app: &AppHandle, on: bool) {
    app.state::<Sample>().0.store(on, Ordering::Relaxed);
    let _ = app.emit("sample", on);
}

#[tauri::command]
fn snapshot(
    playback: State<'_, Playback>,
    overlay: State<'_, Overlay>,
    sample: State<'_, Sample>,
    guess: State<'_, GuessWords>,
    singing: State<'_, singing::Singing>,
    karaoke: State<'_, karaoke::Karaoke>,
) -> Snapshot {
    Snapshot {
        song: playback
            .song
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone(),
        lyrics: guess.apply(playback.session.lyrics()),
        overlay: overlay.state(),
        singing: singing.view(),
        karaoke: karaoke.view(),
        sample: sample.is_on(),
    }
}

/// Only what changes, as players report every second.
fn log_song(song: &NowPlaying) {
    static LAST: Mutex<Option<(String, bool)>> = Mutex::new(None);
    let now = (format!("{} by {}", song.title, song.artist), song.playing);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if last.as_ref() != Some(&now) {
        log::line(&format!(
            "song: {}, playing: {}, at {} of {} ms",
            now.0, now.1, song.position_ms, song.duration_ms
        ));
        *last = Some(now);
    }
}

fn start_playback(app: &AppHandle) {
    let lyrics_app = app.clone();
    let song_app = app.clone();
    app.manage(Playback {
        song: Mutex::new(SourceEvent::Idle),
        session: Session::new(Arc::new(LrclibClient::new()), move |state| {
            // Before any guesses at the words' times.
            singing::lyrics(&lyrics_app, &state);
            log::line(&align::describe(&state));
            let state = lyrics_app.state::<GuessWords>().apply(state);
            let _ = lyrics_app.emit("lyrics", state);
        }),
        delayed: Delayed::new(move |event| {
            singing::follow(&song_app, &event);
            let playback = song_app.state::<Playback>();
            *playback.song.lock().unwrap_or_else(PoisonError::into_inner) = event.clone();
            let _ = song_app.emit("song", &event);
            playback.session.handle_event(&event);
        }),
        source: Mutex::new(None),
    });
    let mac_adapter_dir = app.path().resource_dir().ok().map(|dir| dir.join("mac"));
    let source_app = app.clone();
    let config = SourceConfig {
        mac_adapter_dir,
        log: Some(log::line),
    };
    let handle = lytra_song_source::start(config, move |event| {
        if let SourceEvent::NowPlaying(song) = &event {
            log_song(song);
        }
        let playback = source_app.state::<Playback>();
        let skipped = playback.delayed.push(event.clone());
        if skipped.is_none() && !playback.delayed.delay().is_zero() {
            singing::coming(&source_app, &event);
            if playback.delayed.paused() {
                let _ = source_app.emit("stopping", ());
            }
            if playback.delayed.resumed() {
                let delay = playback.delayed.delay();
                let _ = source_app.emit("starting", delay.as_millis() as u64);
            }
        }
        if let Some(ago) = skipped {
            let delay = playback.delayed.delay();
            log::line(&format!("song: skipped {} ms ago", ago.as_millis()));
            vocals::skip(&source_app, ago);
            singing::skip(&source_app, delay.saturating_sub(ago));
            if plays(&event) {
                let _ = source_app.emit("starting", delay.as_millis() as u64);
            }
        }
    });
    let playback = app.state::<Playback>();
    *playback
        .source
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(handle);
}

fn plays(event: &SourceEvent) -> bool {
    matches!(event, SourceEvent::NowPlaying(song) if song.playing)
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            // Arrives on another thread, and Mac windows allow only the main one.
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(window) = handle.get_webview_window("main") {
                    overlay::place(&window);
                    let _ = platform::show(&window);
                }
            });
        }))
        .manage(Overlay::default())
        .manage(singing::Singing::default())
        .manage(karaoke::Karaoke::default())
        .manage(align::Align::default())
        .manage(GuessWords(AtomicBool::new(false)))
        .manage(Sample(AtomicBool::new(
            std::env::args().any(|arg| arg == "--sample"),
        )))
        .invoke_handler(tauri::generate_handler![
            snapshot,
            overlay::start_drag,
            overlay::move_begin,
            overlay::toggle_resizing,
            overlay::next_corner,
            overlay::resize_begin,
            overlay::resize_step,
            overlay::resize_end,
            overlay::page_size,
            singing::rate_song,
            karaoke::toggle_karaoke,
        ]);
    #[cfg(target_os = "macos")]
    let app = app.plugin(tauri_nspanel::init());
    app.setup(|app| {
        log::open(app.handle());
        // Early, because the page asks for the current song as soon as it loads.
        start_playback(app.handle());
        let config = &app.config().app.windows[0];
        let window = WebviewWindowBuilder::from_config(app.handle(), config)?.build()?;
        platform::prepare(app, &window)?;
        tray::create(app)?;
        vocals::setup(app)?;
        overlay::place(&window);
        platform::show(&window)?;
        // Again, because Linux window managers place a new window themselves.
        overlay::place(&window);
        platform::settle(&window);
        overlay::watch_cursor(app.handle().clone());
        Ok(())
    })
    .build(tauri::generate_context!())
    .expect("Lytra could not start")
    .run(|app, event| {
        if let RunEvent::Exit = event {
            vocals::stop(app);
            // Ends song detection and its helper process.
            let playback = app.state::<Playback>();
            let source = playback
                .source
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            drop(source);
        }
    });
}
