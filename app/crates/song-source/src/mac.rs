//! macOS. Apps may not read MediaRemote themselves since macOS 15.4, so the
//! bundled adapter runs inside Apple's `perl`, which may. If that stops
//! working, Spotify and Music are asked directly through `osascript`.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use crate::adapter_json::AdapterState;
use crate::applescript::{self, Player};
use crate::track::{Sample, Tracker};
use crate::{epoch_ms, SourceConfig, SourceEvent, Stop};

const PERL: &str = "/usr/bin/perl";
/// Runs the adapter and ends it on SIGTERM, or when standard input closes, which
/// also happens when Lytra crashes. The adapter alone would only notice at its
/// next line. `cat` runs in the background because a signal interrupts `wait`,
/// not a running command.
const KEEPER: &str = r#"
trap 'stop=1; kill -9 $adapter $input 2>/dev/null' TERM
exec 3<&0
"$0" "$@" </dev/null 3<&- &
adapter=$!
cat <&3 >/dev/null &
input=$!
exec >&- 3<&-
[ "$stop" ] || wait $input
{ kill -9 $adapter $input; wait; } 2>/dev/null
"#;
const SCRIPT: &str = "mediaremote-adapter.pl";
const FRAMEWORK: &str = "MediaRemoteAdapter.framework";

const TICK: Duration = Duration::from_millis(200);
/// An adapter that stays up and says nothing this long means nothing plays.
const SILENT_IS_IDLE: Duration = Duration::from_secs(3);
/// An adapter that ran this long was working, so its exit starts a new count.
const HEALTHY_RUN: Duration = Duration::from_secs(30);
/// This many short runs in a row and the fallback takes over.
const FAILURES_BEFORE_FALLBACK: u32 = 3;
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// This many unreadable lines in a row and the adapter is restarted.
const MAX_BAD_LINES: u32 = 20;
const FALLBACK_POLL: Duration = Duration::from_secs(1);
/// Generous, because the first call waits for the user to answer a prompt.
const OSASCRIPT_TIMEOUT: Duration = Duration::from_secs(30);

const NO_DETECTION: &str = "Lytra can't read what's playing on this Mac right now. \
                            Only Spotify and Apple Music can be detected: open one of them.";

/// A running adapter. Dropping it ends the process.
struct Adapter {
    child: Child,
    lines: Receiver<Vec<u8>>,
    started: Instant,
    state: AdapterState,
    has_data: bool,
    bad_lines: u32,
}

impl Adapter {
    fn spawn(dir: &Path) -> std::io::Result<Self> {
        let mut child = Command::new("/bin/sh")
            .args(["-c", KEEPER, PERL])
            .arg(dir.join(SCRIPT))
            .arg(dir.join(FRAMEWORK))
            .args([
                "stream",
                "--no-diff",
                "--no-artwork",
                "--micros",
                "--debounce=100",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let (tx, lines) = mpsc::channel();
        let stdout = child.stdout.take();
        let adapter = Self {
            child,
            lines,
            started: Instant::now(),
            state: AdapterState::default(),
            has_data: false,
            bad_lines: 0,
        };
        // Ends by itself when the process does.
        thread::Builder::new()
            .name("lytra-mac-adapter".into())
            .spawn(move || {
                let Some(stdout) = stdout else { return };
                for line in BufReader::new(stdout).split(b'\n') {
                    let Ok(line) = line else { break };
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            })?;
        Ok(adapter)
    }

    /// Reads whatever has arrived. False means the adapter is no longer usable.
    fn read(&mut self) -> bool {
        loop {
            match self.lines.try_recv() {
                Ok(line) => {
                    match self.state.apply_line(&String::from_utf8_lossy(&line)) {
                        Ok(()) => {
                            self.has_data = true;
                            self.bad_lines = 0;
                        }
                        Err(_) => self.bad_lines += 1,
                    }
                    if self.bad_lines >= MAX_BAD_LINES {
                        return false;
                    }
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        // Not left to the closed input alone: a process that another thread
        // starts at the wrong moment can hold a copy of it open.
        if let Ok(pid) = libc::pid_t::try_from(self.child.id()) {
            // SAFETY: the child has not been waited for, so the id is still its.
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

fn backoff(failures: u32) -> Duration {
    let doubled = Duration::from_millis(500).saturating_mul(1 << failures.clamp(1, 10) >> 1);
    doubled.min(MAX_BACKOFF)
}

/// The adapter folder as an absolute path, if both of its parts are there.
fn usable_dir(dir: Option<&Path>) -> Option<PathBuf> {
    let dir = dir?.canonicalize().ok()?;
    (dir.join(SCRIPT).is_file() && dir.join(FRAMEWORK).is_dir()).then_some(dir)
}

pub(crate) fn run(config: SourceConfig, stop: &Stop, output: &mut dyn FnMut(SourceEvent)) {
    let mut adapter: Option<Adapter> = None;
    let mut failures = 0;
    let mut next_start = Instant::now();
    let mut next_poll = Instant::now();
    let mut tracker = Tracker::default();
    let mut said = None;

    while !stop.is_set() {
        if adapter.is_none() && Instant::now() >= next_start {
            match usable_dir(config.mac_adapter_dir.as_deref()) {
                Some(dir) => match Adapter::spawn(&dir) {
                    Ok(started) => adapter = Some(started),
                    Err(error) => {
                        eprintln!("lytra: could not start the media adapter: {error}");
                        failures += 1;
                        next_start = Instant::now() + backoff(failures);
                    }
                },
                None => {
                    failures = FAILURES_BEFORE_FALLBACK;
                    next_start = Instant::now() + MAX_BACKOFF;
                }
            }
        }

        if adapter.as_mut().is_some_and(|running| !running.read()) {
            if let Some(ended) = adapter.take() {
                failures = if ended.started.elapsed() >= HEALTHY_RUN {
                    1
                } else {
                    failures.saturating_add(1)
                };
                next_start = Instant::now() + backoff(failures);
            }
        }

        // An adapter that has now stayed up is no longer counted as broken.
        let broken = failures >= FAILURES_BEFORE_FALLBACK
            && !adapter
                .as_ref()
                .is_some_and(|running| running.started.elapsed() >= HEALTHY_RUN);
        match &adapter {
            Some(running) if running.has_data => {
                let sample = running.state.sample();
                if let (Some(log), Some(new)) = (config.log, &sample) {
                    let place = (new.playing, new.position_ms, new.updated_at_ms);
                    if said.replace(place) != Some(place) {
                        let ago = new.updated_at_ms.map(|at| epoch_ms() - at);
                        log(&format!(
                            "player: at {:?} ms, {ago:?} ms ago, playing: {}",
                            new.position_ms, new.playing
                        ));
                    }
                }
                report(sample, &mut tracker, output);
            }
            Some(running) if !broken && running.started.elapsed() >= SILENT_IS_IDLE => {
                report(None, &mut tracker, output);
            }
            _ if broken && Instant::now() >= next_poll => {
                match poll_players(stop) {
                    Ok(sample) => report(sample, &mut tracker, output),
                    Err(message) => output(SourceEvent::Unavailable { message }),
                }
                next_poll = Instant::now() + FALLBACK_POLL;
            }
            // Starting up, or between restarts.
            _ => {}
        }

        stop.wait(TICK);
    }
}

fn report(sample: Option<Sample>, tracker: &mut Tracker, output: &mut dyn FnMut(SourceEvent)) {
    match sample {
        Some(sample) => output(SourceEvent::NowPlaying(tracker.update(sample, epoch_ms()))),
        None => {
            tracker.clear();
            output(SourceEvent::Idle);
        }
    }
}

/// The playing song of Spotify or Music, else a paused one, else `None`. An
/// error is the message for the user.
fn poll_players(stop: &Stop) -> Result<Option<Sample>, String> {
    let mut any_running = false;
    let mut paused = None;
    let mut problem = None;
    for player in Player::ALL {
        let mut pgrep = Command::new("/usr/bin/pgrep");
        pgrep.args(["-x", player.name()]);
        if !run_command(pgrep, stop, OSASCRIPT_TIMEOUT).is_some_and(|out| out.success) {
            continue;
        }
        any_running = true;
        let mut osascript = Command::new("/usr/bin/osascript");
        osascript.args(["-e", &player.script()]);
        match run_command(osascript, stop, OSASCRIPT_TIMEOUT) {
            Some(out) if out.success => match applescript::parse(player, &out.stdout, epoch_ms()) {
                Some(sample) if sample.playing => return Ok(Some(sample)),
                Some(sample) => paused = paused.or(Some(sample)),
                None => {}
            },
            // -1743: the user has not allowed Lytra to control the app.
            Some(out) if out.stderr.contains("-1743") => {
                problem = Some(format!(
                    "Lytra is not allowed to read {0}. Turn on {0} for Lytra in \
                     System Settings > Privacy & Security > Automation.",
                    player.name()
                ));
            }
            // Anything else, such as no current track, counts as no song.
            _ => {}
        }
    }
    match (paused, problem) {
        (Some(sample), _) => Ok(Some(sample)),
        (None, Some(message)) => Err(message),
        (None, None) if any_running => Ok(None),
        (None, None) => Err(NO_DETECTION.into()),
    }
}

struct CommandOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

/// Runs a short command, ending it on stop or after `timeout`.
fn run_command(mut command: Command, stop: &Stop, timeout: Duration) -> Option<CommandOutput> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < timeout && !stop.wait(Duration::from_millis(20)) => {
                continue;
            }
            _ => {}
        }
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    // The output is a few lines, well within what a pipe holds.
    let read = |pipe: Option<&mut dyn Read>| {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Some(CommandOutput {
        success: status.success(),
        stdout: read(child.stdout.as_mut().map(|p| p as &mut dyn Read)),
        stderr: read(child.stderr.as_mut().map(|p| p as &mut dyn Read)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{start_with, SourceHandle};
    use std::fs;
    use std::os::fd::AsFd;
    use std::sync::mpsc::Receiver;

    /// A folder holding a stand-in adapter script.
    struct Fake(PathBuf);

    impl Fake {
        fn new(name: &str, script: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("lytra-{name}-{}", std::process::id()));
            fs::create_dir_all(dir.join(FRAMEWORK)).expect("temp dir");
            fs::write(dir.join(SCRIPT), script).expect("script");
            Self(dir)
        }

        fn start(&self) -> (SourceHandle, Receiver<SourceEvent>) {
            let (tx, rx) = mpsc::channel();
            let config = SourceConfig {
                mac_adapter_dir: Some(self.0.clone()),
                log: None,
            };
            let handle = start_with(config, run, move |event| {
                let _ = tx.send(event);
            });
            (handle, rx)
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn next(rx: &Receiver<SourceEvent>) -> SourceEvent {
        rx.recv_timeout(Duration::from_secs(15)).expect("an event")
    }

    #[test]
    fn streams_then_kills_the_child_on_drop() {
        let fake = Fake::new(
            "stream",
            r#"$| = 1;
open(my $f, ">", "$0.pid"); print $f $$; close $f;
print qq({"type":"data","diff":false,"payload":{"title":"a::b","playing":true,"elapsedTimeMicros":1000000}}\n);
sleep 600;
"#,
        );
        let (handle, rx) = fake.start();
        let SourceEvent::NowPlaying(first) = next(&rx) else {
            panic!("expected a song");
        };
        assert_eq!(first.title, "a::b");
        // The heartbeat, with the position moving on.
        let SourceEvent::NowPlaying(second) = next(&rx) else {
            panic!("expected a song");
        };
        assert!(second.position_ms > first.position_ms);

        let pid = fs::read_to_string(fake.0.join(format!("{SCRIPT}.pid"))).expect("pid");
        let began = Instant::now();
        drop(handle);
        assert!(began.elapsed() < Duration::from_secs(1));
        assert!(!Path::new(&format!("/proc/{pid}")).exists() || !cfg!(target_os = "linux"));
    }

    #[test]
    fn ends_even_if_another_process_holds_its_input_open() {
        let fake = Fake::new("held", "$| = 1; print qq({}\\n); sleep 600;\n");
        let adapter = Adapter::spawn(&fake.0).expect("started");
        adapter
            .lines
            .recv_timeout(Duration::from_secs(15))
            .expect("running");
        let input = adapter.child.stdin.as_ref().expect("a pipe");
        let _held = input.as_fd().try_clone_to_owned().expect("a copy");
        let (done, ended) = mpsc::channel();
        thread::spawn(move || {
            drop(adapter);
            let _ = done.send(());
        });
        ended
            .recv_timeout(Duration::from_secs(5))
            .expect("the adapter ended");
    }

    #[test]
    fn a_silent_adapter_means_idle() {
        let fake = Fake::new("silent", "sleep 600;\n");
        let (_handle, rx) = fake.start();
        assert_eq!(next(&rx), SourceEvent::Idle);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_failing_adapter_falls_back() {
        let fake = Fake::new("failing", "exit 1;\n");
        let (_handle, rx) = fake.start();
        // No Spotify or Music here, so the fallback has nothing to ask.
        assert_eq!(
            next(&rx),
            SourceEvent::Unavailable {
                message: NO_DETECTION.into()
            }
        );
    }

    #[test]
    fn backoff_doubles_to_a_limit() {
        assert_eq!(backoff(1), Duration::from_millis(500));
        assert_eq!(backoff(2), Duration::from_secs(1));
        assert_eq!(backoff(3), Duration::from_secs(2));
        assert_eq!(backoff(u32::MAX), MAX_BACKOFF);
    }
}
