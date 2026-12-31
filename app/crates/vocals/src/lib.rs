//! Turns live vocal removal on and off.
//!
//! The sound itself is handled by a separate program, `lytra-vocals`, built
//! from `app/vocals`. This crate downloads its model, starts it, and passes on
//! what it reports. Only the Mac has such a program so far.

mod model;

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use base64::prelude::{Engine, BASE64_STANDARD};
use serde::Deserialize;

pub use model::MODEL_BYTES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Off,
    /// The first time only.
    Downloading {
        percent: u8,
    },
    Preparing,
    /// Everything is heard `delay` later than the player says.
    On {
        delay: Duration,
        /// False until any sound arrives. macOS sends silence without permission.
        hearing: bool,
    },
    Failed {
        message: String,
    },
}

/// What scoring needs, from [`Vocals::set_scoring`] on. Sound is mono at 16 kHz.
/// `at` counts its samples on one timeline of what is heard.
#[derive(Debug, Clone, PartialEq)]
pub enum Sound {
    /// The timeline starts again.
    Restart,
    /// The voice that was removed, and what is heard instead.
    Original {
        at: i64,
        voice: Vec<f32>,
        played: Vec<f32>,
    },
    Singer {
        at: i64,
        sound: Vec<f32>,
    },
    Microphone {
        name: String,
    },
    NoMicrophone {
        message: String,
    },
    /// How loud the removed voice is, in decibels, for every tenth of a second
    /// from `ahead_ms` from now. Comes without scoring too.
    Voice {
        ahead_ms: i64,
        levels: Vec<f32>,
    },
}

/// One line from the helper.
#[derive(Debug, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
enum Report {
    Preparing,
    #[serde(rename_all = "camelCase")]
    On {
        delay_ms: u64,
    },
    Hearing,
    Original {
        at: i64,
        voice: String,
        played: String,
    },
    Singer {
        at: i64,
        sound: String,
    },
    Microphone {
        name: String,
    },
    NoMicrophone {
        message: String,
    },
    Voice {
        ahead: i64,
        levels: Vec<f32>,
    },
    Failed {
        message: String,
    },
    #[serde(other)]
    Other,
}

/// 16-bit samples as text.
fn decode(sound: &str) -> Vec<f32> {
    let bytes = BASE64_STANDARD.decode(sound).unwrap_or_default();
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0)
        .collect()
}

type OnStatus = dyn Fn(Status) + Send + Sync;
type OnSound = dyn Fn(Sound) + Send + Sync;

struct Run {
    wanted: AtomicBool,
    /// Held while reporting, so that nothing is reported after `stop`.
    telling: Mutex<()>,
    child: Mutex<Option<(Child, Option<ChildStdin>)>>,
    scoring: Arc<AtomicBool>,
    log: fn(&str),
}

impl Run {
    fn wanted(&self) -> bool {
        self.wanted.load(Ordering::SeqCst)
    }

    fn say(&self, command: &str) {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, Some(stdin))) = &mut *child {
            // Fails only if the helper has just ended, which is noticed elsewhere.
            let _ = writeln!(stdin, "{command}");
        }
    }

    fn tell_scoring(&self) {
        let on = self.scoring.load(Ordering::SeqCst);
        self.say(if on { "score on" } else { "score off" });
    }

    fn stop(&self) {
        {
            let _quiet = self.telling.lock().unwrap_or_else(PoisonError::into_inner);
            self.wanted.store(false, Ordering::SeqCst);
        }
        let taken = self
            .child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some((mut child, stdin)) = taken {
            // The original sound returns as soon as the helper is gone.
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Vocal removal. Off until [`Vocals::start`]; dropping it turns it off.
pub struct Vocals {
    helper: PathBuf,
    models: PathBuf,
    on_status: Arc<OnStatus>,
    on_sound: Arc<OnSound>,
    scoring: Arc<AtomicBool>,
    log: fn(&str),
    run: Mutex<Option<Arc<Run>>>,
}

impl Vocals {
    /// `on_status` runs on a background thread, or inside `stop`. It must not
    /// wait for a thread that may be calling `stop`.
    pub fn new(
        helper: PathBuf,
        models: PathBuf,
        on_status: impl Fn(Status) + Send + Sync + 'static,
        on_sound: impl Fn(Sound) + Send + Sync + 'static,
        log: fn(&str),
    ) -> Self {
        Self {
            helper,
            models,
            on_status: Arc::new(on_status),
            on_sound: Arc::new(on_sound),
            scoring: Arc::default(),
            log,
            run: Mutex::new(None),
        }
    }

    pub fn start(&self) {
        self.replace(None);
        let run = Arc::new(Run {
            wanted: AtomicBool::new(true),
            telling: Mutex::new(()),
            child: Mutex::new(None),
            scoring: self.scoring.clone(),
            log: self.log,
        });
        self.replace(Some(run.clone()));
        let (helper, models) = (self.helper.clone(), self.models.clone());
        let on_status = self.on_status.clone();
        let on_sound = self.on_sound.clone();
        thread::spawn(move || {
            let tell = |status| {
                let _telling = run.telling.lock().unwrap_or_else(PoisonError::into_inner);
                if run.wanted() {
                    on_status(status);
                }
            };
            let hear = |sound| {
                if run.wanted() && run.scoring.load(Ordering::SeqCst) {
                    on_sound(sound);
                }
            };
            if let Err(message) = follow(&helper, &models, &run, &tell, &hear) {
                tell(Status::Failed { message });
                run.stop();
            }
        });
    }

    /// Whether to listen to the microphone and pass sound on. Only while vocals
    /// are being removed.
    pub fn set_scoring(&self, on: bool) {
        self.scoring.store(on, Ordering::SeqCst);
        let run = self.run.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(run) = &*run {
            run.tell_scoring();
        }
    }

    /// Keeps the sound that is still on its way from being heard, up to what was
    /// played this long ago.
    pub fn skip(&self, ago: Duration) {
        let run = self.run.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(run) = &*run {
            run.say(&format!("skip {}", ago.as_millis()));
        }
    }

    pub fn stop(&self) {
        self.replace(None);
        (self.on_status)(Status::Off);
    }

    fn replace(&self, next: Option<Arc<Run>>) {
        let old = std::mem::replace(
            &mut *self.run.lock().unwrap_or_else(PoisonError::into_inner),
            next,
        );
        if let Some(old) = old {
            old.stop();
        }
    }
}

impl Drop for Vocals {
    fn drop(&mut self) {
        self.replace(None);
    }
}

/// Runs the helper until it ends. Returns `Ok` only when it was asked to stop.
fn follow(
    helper: &PathBuf,
    models: &std::path::Path,
    run: &Run,
    tell: &dyn Fn(Status),
    hear: &dyn Fn(Sound),
) -> Result<(), String> {
    let model = model::ensure(models, &|| run.wanted(), &|percent| {
        tell(Status::Downloading { percent })
    })?;
    let Some(model) = model else {
        return Ok(());
    };
    tell(Status::Preparing);

    let mut child = Command::new(helper)
        .arg(model)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("The vocal remover could not start: {e}"))?;
    let stdin = child.stdin.take();
    let lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    {
        let mut slot = run.child.lock().unwrap_or_else(PoisonError::into_inner);
        *slot = Some((child, stdin));
    }
    // Stopped while it was starting.
    if !run.wanted() {
        run.stop();
        return Ok(());
    }
    if run.scoring.load(Ordering::SeqCst) {
        run.tell_scoring();
    }

    let mut delay = Duration::ZERO;
    for line in lines.map_while(Result::ok) {
        match serde_json::from_str(&line) {
            Ok(Report::Preparing) => tell(Status::Preparing),
            Ok(Report::On { delay_ms }) => {
                delay = Duration::from_millis(delay_ms);
                hear(Sound::Restart);
                tell(Status::On {
                    delay,
                    hearing: false,
                });
            }
            Ok(Report::Hearing) => tell(Status::On {
                delay,
                hearing: true,
            }),
            Ok(Report::Original { at, voice, played }) => hear(Sound::Original {
                at,
                voice: decode(&voice),
                played: decode(&played),
            }),
            Ok(Report::Singer { at, sound }) => hear(Sound::Singer {
                at,
                sound: decode(&sound),
            }),
            Ok(Report::Microphone { name }) => hear(Sound::Microphone { name }),
            Ok(Report::NoMicrophone { message }) => hear(Sound::NoMicrophone { message }),
            Ok(Report::Voice { ahead, levels }) => hear(Sound::Voice {
                ahead_ms: ahead,
                levels,
            }),
            Ok(Report::Failed { message }) => return Err(message),
            // Such as how it copes. Goes to the log.
            Ok(Report::Other) => (run.log)(&format!("vocals: {line}")),
            Err(_) => (run.log)(&format!("vocals: {line}")),
        }
    }
    if run.wanted() {
        return Err("The vocal remover stopped unexpectedly.".into());
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::sync::mpsc::{channel, Receiver};
    use std::time::Instant;

    use super::*;

    /// A stand-in for the helper: a shell script.
    fn vocals(name: &str, script: &str) -> (Vocals, Receiver<Status>, PathBuf) {
        let (vocals, rx, _, dir) = scored(name, script);
        (vocals, rx, dir)
    }

    fn scored(name: &str, script: &str) -> (Vocals, Receiver<Status>, Receiver<Sound>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("lytra-vocals-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        model::pretend_downloaded(&dir);
        let helper = dir.join("helper");
        // Another program writes it: a file that this one has open for writing
        // can be held open by what other tests start, and then does not run.
        let written = Command::new("/bin/sh")
            .args([
                "-c",
                r##"printf '#!/bin/sh\n%s\n' "$1" > "$0"; chmod +x "$0""##,
            ])
            .arg(&helper)
            .arg(script)
            .status();
        assert!(written.unwrap().success());
        let (tx, rx) = channel();
        let (sound_tx, sounds) = channel();
        let vocals = Vocals::new(
            helper,
            dir.clone(),
            move |s| {
                let _ = tx.send(s);
            },
            move |s| {
                let _ = sound_tx.send(s);
            },
            |_| {},
        );
        (vocals, rx, sounds, dir)
    }

    fn next(rx: &Receiver<Status>) -> Status {
        rx.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    const ON: &str = r#"echo '{"state":"measured","modelMs":3}'; echo '{"delayMs":1500,"state":"on"}'; echo '{"state":"hearing"}'"#;

    #[test]
    fn reports_and_stops() {
        let (vocals, rx, dir) = vocals("stops", &format!("{ON}; echo $$ > \"$0.pid\"; exec cat"));
        vocals.start();
        let delay = Duration::from_millis(1500);
        assert_eq!(next(&rx), Status::Preparing);
        for hearing in [false, true] {
            assert_eq!(next(&rx), Status::On { delay, hearing });
        }
        let started = Instant::now();
        vocals.stop();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(next(&rx), Status::Off);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn passes_sound_on_while_scoring() {
        // Answers "score on" with sound. AEAAwA== is 16384 and -16384.
        let script = r#"echo '{"delayMs":1500,"state":"on"}'
            while read line; do case "$line" in
                "score on") echo '{"state":"original","at":-5,"voice":"AEAAwA==","played":""}'
                            echo '{"state":"singer","at":7,"sound":"AEA="}' ;;
                *) echo '{"state":"hearing"}' ;;
            esac; done"#;
        let (vocals, rx, sounds, dir) = scored("score", script);
        vocals.set_scoring(true);
        vocals.start();
        let next_sound = || sounds.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(next_sound(), Sound::Restart);
        let voice = vec![0.5, -0.5];
        assert_eq!(
            next_sound(),
            Sound::Original {
                at: -5,
                voice,
                played: vec![]
            }
        );
        assert_eq!(
            next_sound(),
            Sound::Singer {
                at: 7,
                sound: vec![0.5]
            }
        );
        vocals.set_scoring(false);
        while !matches!(next(&rx), Status::On { hearing: true, .. }) {}
        vocals.stop();
        assert!(sounds.recv_timeout(Duration::from_millis(100)).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn says_why_it_failed() {
        for (name, script, expected) in [
            (
                "message",
                r#"echo '{"state":"failed","message":"Too slow."}'; exit 1"#,
                "Too slow.",
            ),
            (
                "silent",
                "exit 3",
                "The vocal remover stopped unexpectedly.",
            ),
        ] {
            let (vocals, rx, dir) = vocals(name, script);
            vocals.start();
            assert_eq!(next(&rx), Status::Preparing);
            assert_eq!(
                next(&rx),
                Status::Failed {
                    message: expected.into()
                }
            );
            let _ = fs::remove_dir_all(dir);
        }
    }
}
