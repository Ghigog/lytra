//! Needs the network: `cargo test -p lytra-core -- --ignored`.

use lytra_core::lrclib::{LrclibClient, LyricsLookup, SongQuery};
use lytra_core::LyricsState;

#[test]
#[ignore = "talks to lrclib.net"]
fn lrclib_answers_a_known_song() {
    let state = LrclibClient::new().lookup(
        &SongQuery {
            title: "Sade - Like a Tattoo (Audio)".into(),
            artist: "SadeVEVO".into(),
            album: String::new(),
            duration_ms: 221_421,
        },
        &|| true,
    );
    // Report only the kind, never the lyrics.
    assert!(
        matches!(
            state,
            LyricsState::Synced { .. } | LyricsState::Plain { .. }
        ),
        "not found, or the request failed"
    );
}

#[test]
#[ignore = "talks to lrclib.net"]
fn lrclib_has_word_timing_for_a_known_song() {
    let state = LrclibClient::new().lookup(
        &SongQuery {
            title: "Digital Love".into(),
            artist: "Daft Punk".into(),
            album: "Discovery".into(),
            duration_ms: 301_000,
        },
        &|| true,
    );
    let LyricsState::Synced { lines } = state else {
        panic!("no synced lyrics");
    };
    let timed = lines.iter().filter(|line| line.words.len() > 1).count();
    assert!(timed > 10, "only {timed} lines have word timing");
}
