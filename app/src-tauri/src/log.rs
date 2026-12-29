//! A log for finding out what went wrong on someone's computer. Says what Lytra
//! did and which songs played, never anything about the sound itself.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use tauri::{AppHandle, Manager};

const LARGEST: u64 = 2_000_000;

static FILE: OnceLock<Mutex<File>> = OnceLock::new();

/// On the Mac: ~/Library/Logs/com.ghigog.lytra/lytra.log
pub fn path(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_log_dir().ok()?.join("lytra.log"))
}

/// Call once, first. What is logged before only goes to standard output.
pub fn open(app: &AppHandle) {
    let Some(path) = path(app) else { return };
    if let Some(folder) = path.parent() {
        let _ = fs::create_dir_all(folder);
    }
    if fs::metadata(&path).is_ok_and(|file| file.len() > LARGEST) {
        let _ = fs::rename(&path, path.with_extension("old.log"));
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = FILE.set(Mutex::new(file));
    }
    line(&format!("lytra {} starts", app.package_info().version));
}

pub fn line(text: &str) {
    println!("{text}");
    if let Some(file) = FILE.get() {
        let now = time::OffsetDateTime::now_utc();
        let mut file = file.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = writeln!(
            file,
            "{} {:02}:{:02}:{:02}.{:03} {text}",
            now.date(),
            now.hour(),
            now.minute(),
            now.second(),
            now.millisecond()
        );
    }
}
