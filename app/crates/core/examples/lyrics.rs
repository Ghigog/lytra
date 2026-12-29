//! Shows which lyrics a song gets: `cargo run --example lyrics -- <artist> <title> <seconds>`.

use lytra_core::lrclib::{LrclibClient, LyricsLookup, SongQuery};
use lytra_core::{LyricLine, LyricsState};

fn show(lines: &[LyricLine]) {
    let seconds = |line: Option<&LyricLine>| line.map_or(0.0, |l| l.start_ms as f64 / 1000.0);
    let text = lines.first().map_or("", |line| &line.text);
    let (first, last) = (seconds(lines.first()), seconds(lines.last()));
    println!(
        "{} lines, {first:.1} s {text:?} to {last:.1} s",
        lines.len()
    );
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let [artist, title, seconds] = words.as_slice() else {
        panic!("artist, title and length in seconds are needed");
    };
    let song = SongQuery {
        title: title.clone(),
        artist: artist.clone(),
        album: String::new(),
        duration_ms: seconds.parse::<u64>().expect("a number") * 1000,
    };
    let client = LrclibClient::new();
    match client.lookup(&song, &|| true) {
        LyricsState::Synced { lines } => show(&lines),
        LyricsState::Plain { .. } => println!("Only the words, without times."),
        other => println!("{other:?}"),
    }
    println!("All versions:");
    for lines in client.versions(&song) {
        show(&lines);
    }
}
