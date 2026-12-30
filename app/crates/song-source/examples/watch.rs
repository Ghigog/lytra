//! Prints what is playing, one JSON event per line.
//!
//! `cargo run -p lytra-song-source --example watch -- [seconds] [mac-adapter-dir]`
//!
//! Runs for 10 seconds by default. On a Mac, build the adapter first with
//! `scripts/build-mac-adapter.sh` and pass `src-tauri/resources/mac`.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use lytra_song_source::{start, SourceConfig};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let seconds = match args.next() {
        None => 10,
        Some(arg) => match arg.to_str().and_then(|s| s.parse().ok()) {
            Some(seconds) => seconds,
            None => {
                eprintln!("usage: watch [seconds] [mac-adapter-dir]");
                return ExitCode::FAILURE;
            }
        },
    };
    let config = SourceConfig {
        mac_adapter_dir: args.next().map(PathBuf::from),
        log: None,
    };
    let handle = start(config, |event| {
        if let Ok(json) = serde_json::to_string(&event) {
            // A closed pipe is not worth a panic.
            let _ = writeln!(std::io::stdout(), "{json}");
        }
    });
    thread::sleep(Duration::from_secs(seconds));
    drop(handle);
    ExitCode::SUCCESS
}
