//! Finds out what is playing. All platform-specific song detection lives here.
//!
//! macOS runs the bundled `mediaremote-adapter` through `/usr/bin/perl` and
//! falls back to asking Spotify and Music directly. Windows reads the system
//! media controls in process. Other systems are not supported yet.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub use lytra_core::types::{NowPlaying, SourceEvent};

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod adapter_json;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod applescript;
mod emit;
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
mod track;

// The Mac source only needs a Unix process API, so its supervision of the
// adapter is also tested on Linux, against a stand-in script.
#[cfg(any(target_os = "macos", all(test, unix)))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod mac;
#[cfg(not(any(target_os = "macos", windows)))]
mod other;
#[cfg(windows)]
mod windows_source;

use emit::Emitter;

/// How long dropping a [`SourceHandle`] waits for detection to finish.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Default)]
pub struct SourceConfig {
    /// Folder holding `mediaremote-adapter.pl` and
    /// `MediaRemoteAdapter.framework`, as written by
    /// `scripts/build-mac-adapter.sh`. Only used on macOS. Without it, only
    /// Spotify and Music can be detected there.
    pub mac_adapter_dir: Option<PathBuf>,
    /// Gets what the player says about its position, whenever that changes. Only on macOS.
    pub log: Option<fn(&str)>,
}

/// Keeps detection running. Dropping it stops detection and ends any child
/// processes.
#[must_use = "detection stops as soon as the handle is dropped"]
pub struct SourceHandle {
    stop: Stop,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for SourceHandle {
    fn drop(&mut self) {
        self.stop.set();
        let Some(thread) = self.thread.take() else {
            return;
        };
        // Dropped from inside the sink: the worker ends once the sink returns.
        if thread.thread().id() == thread::current().id() {
            return;
        }
        // Bounded, so a stuck system call cannot hang the app on exit.
        if self.done.recv_timeout(SHUTDOWN_WAIT) != Err(RecvTimeoutError::Timeout) {
            let _ = thread.join();
        }
    }
}

/// Starts watching what is playing. `sink` is called from a background thread
/// whenever something changes and at least every 2 seconds while a song plays.
pub fn start(
    config: SourceConfig,
    sink: impl Fn(SourceEvent) + Send + Sync + 'static,
) -> SourceHandle {
    start_with(config, run, sink)
}

type Runner = fn(SourceConfig, &Stop, &mut dyn FnMut(SourceEvent));

fn start_with(
    config: SourceConfig,
    runner: Runner,
    sink: impl Fn(SourceEvent) + Send + Sync + 'static,
) -> SourceHandle {
    let stop = Stop::default();
    let worker_stop = stop.clone();
    let (done_tx, done): (Sender<()>, _) = mpsc::channel();
    let spawned = {
        let sink = Arc::new(sink);
        let worker_sink = Arc::clone(&sink);
        thread::Builder::new()
            .name("lytra-song-source".into())
            .spawn(move || {
                // Dropped when the worker ends, which wakes `SourceHandle::drop`.
                let _done = done_tx;
                let mut emitter = Emitter::default();
                let mut output = |event: SourceEvent| {
                    if worker_stop.is_set() {
                        return;
                    }
                    if let Some(event) = emitter.offer(event, Instant::now()) {
                        worker_sink(event);
                    }
                };
                runner(config, &worker_stop, &mut output);
            })
            .map_err(|_| {
                sink(SourceEvent::Unavailable {
                    message: "Lytra could not start watching for music. Try restarting it.".into(),
                });
            })
    };
    SourceHandle {
        stop,
        done,
        thread: spawned.ok(),
    }
}

#[cfg(target_os = "macos")]
fn run(config: SourceConfig, stop: &Stop, output: &mut dyn FnMut(SourceEvent)) {
    mac::run(config, stop, output);
}

#[cfg(windows)]
fn run(_config: SourceConfig, stop: &Stop, output: &mut dyn FnMut(SourceEvent)) {
    windows_source::run(stop, output);
}

#[cfg(not(any(target_os = "macos", windows)))]
fn run(_config: SourceConfig, stop: &Stop, output: &mut dyn FnMut(SourceEvent)) {
    other::run(stop, output);
}

/// A stop request that a sleeping worker notices at once.
#[derive(Clone, Default)]
struct Stop(Arc<(Mutex<bool>, Condvar)>);

impl Stop {
    fn set(&self) {
        let (flag, wake) = &*self.0;
        *flag.lock().unwrap_or_else(PoisonError::into_inner) = true;
        wake.notify_all();
    }

    fn is_set(&self) -> bool {
        *self.0 .0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sleeps for `timeout` or until stopped. Returns true when stopped.
    #[cfg_attr(not(any(target_os = "macos", windows, test)), allow(dead_code))]
    fn wait(&self, timeout: Duration) -> bool {
        let (flag, wake) = &*self.0;
        let guard = flag.lock().unwrap_or_else(PoisonError::into_inner);
        let (guard, _) = wake
            .wait_timeout_while(guard, timeout, |stopped| !*stopped)
            .unwrap_or_else(PoisonError::into_inner);
        *guard
    }
}

/// Milliseconds since 1970, the clock that players stamp their positions with.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

#[cfg(all(test, not(any(target_os = "macos", windows))))]
mod tests {
    use super::*;

    #[test]
    fn unsupported_system_reports_once_and_stops() {
        let (tx, rx) = mpsc::channel();
        let handle = start(SourceConfig::default(), move |event| {
            let _ = tx.send(event);
        });
        let event = rx.recv_timeout(Duration::from_secs(2)).expect("one event");
        assert!(matches!(event, SourceEvent::Unavailable { .. }));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        let began = Instant::now();
        drop(handle);
        assert!(began.elapsed() < Duration::from_secs(1));
    }
}
