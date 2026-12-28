//! Follows the current song and looks its lyrics up in the background.

use std::collections::{HashSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::lrclib::{LyricsLookup, SongQuery};
use crate::types::{LyricsState, NowPlaying, SourceEvent};

/// Shortest time between two attempts for a song whose lookup failed.
pub const RETRY_AFTER: Duration = Duration::from_secs(30);
const CACHE_SIZE: usize = 16;

type Job = Box<dyn FnOnce() + Send>;
type Spawn = Box<dyn Fn(Job) -> std::io::Result<()> + Send + Sync>;
type Clock = Box<dyn Fn() -> Instant + Send + Sync>;
type OnChange = Box<dyn Fn(LyricsState) + Send + Sync>;

/// Title and artist. Album and length may arrive late and do not count.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SongKey {
    title: String,
    artist: String,
}

struct Cached {
    key: SongKey,
    result: LyricsState,
    at: Instant,
}

struct State {
    current: Option<SongKey>,
    shown: LyricsState,
    in_flight: HashSet<SongKey>,
    /// Most recently used last.
    cache: VecDeque<Cached>,
}

struct Shared {
    lookup: Arc<dyn LyricsLookup>,
    on_change: OnChange,
    clock: Clock,
    state: Mutex<State>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Called with the lock held, so changes arrive in order.
    fn show(&self, state: &mut State, next: LyricsState) {
        if state.shown != next {
            state.shown = next.clone();
            (self.on_change)(next);
        }
    }

    fn finish(&self, key: SongKey, result: LyricsState) {
        let mut state = self.lock();
        state.in_flight.remove(&key);
        state.cache.retain(|c| c.key != key);
        state.cache.push_back(Cached {
            key: key.clone(),
            result: result.clone(),
            at: (self.clock)(),
        });
        while state.cache.len() > CACHE_SIZE {
            state.cache.pop_front();
        }
        if state.current.as_ref() == Some(&key) {
            self.show(&mut state, result);
        }
    }
}

/// Owns the current song. The callback runs on the caller's thread or a lookup
/// thread, while the session is locked: it must not call back into the session.
pub struct Session {
    shared: Arc<Shared>,
    spawn: Spawn,
}

impl Session {
    pub fn new(
        lookup: Arc<dyn LyricsLookup>,
        on_change: impl Fn(LyricsState) + Send + Sync + 'static,
    ) -> Self {
        let spawn = |job: Job| {
            thread::Builder::new()
                .name("lyrics-lookup".into())
                .spawn(job)
                .map(drop)
        };
        Self::build(
            lookup,
            Box::new(on_change),
            Box::new(spawn),
            Box::new(Instant::now),
        )
    }

    fn build(
        lookup: Arc<dyn LyricsLookup>,
        on_change: OnChange,
        spawn: Spawn,
        clock: Clock,
    ) -> Self {
        let state = State {
            current: None,
            shown: LyricsState::None,
            in_flight: HashSet::new(),
            cache: VecDeque::new(),
        };
        Self {
            shared: Arc::new(Shared {
                lookup,
                on_change,
                clock,
                state: Mutex::new(state),
            }),
            spawn,
        }
    }

    /// The state last reported.
    pub fn lyrics(&self) -> LyricsState {
        self.shared.lock().shown.clone()
    }

    pub fn handle_event(&self, event: &SourceEvent) {
        match event {
            SourceEvent::NowPlaying(song) if !song.title.trim().is_empty() => self.song(song),
            _ => {
                let mut state = self.shared.lock();
                state.current = None;
                self.shared.show(&mut state, LyricsState::None);
            }
        }
    }

    fn song(&self, song: &NowPlaying) {
        let key = SongKey {
            title: song.title.clone(),
            artist: song.artist.clone(),
        };
        let mut state = self.shared.lock();
        let changed = state.current.as_ref() != Some(&key);
        state.current = Some(key.clone());

        if state.in_flight.contains(&key) {
            self.shared.show(&mut state, LyricsState::Loading);
            return;
        }
        let now = (self.shared.clock)();
        if let Some(index) = state.cache.iter().position(|c| c.key == key) {
            let entry = &state.cache[index];
            let retry = matches!(entry.result, LyricsState::Failed { .. })
                && now.saturating_duration_since(entry.at) >= RETRY_AFTER;
            if !retry {
                if changed {
                    if let Some(entry) = state.cache.remove(index) {
                        let result = entry.result.clone();
                        state.cache.push_back(entry);
                        self.shared.show(&mut state, result);
                    }
                }
                return;
            }
        } else if !changed && state.shown != LyricsState::None {
            // Already answered, but pushed out of the cache since.
            return;
        }

        state.in_flight.insert(key.clone());
        self.shared.show(&mut state, LyricsState::Loading);
        drop(state);

        let query = SongQuery {
            title: song.title.clone(),
            artist: song.artist.clone(),
            album: song.album.clone(),
            duration_ms: song.duration_ms,
        };
        let shared = Arc::clone(&self.shared);
        let job_key = key.clone();
        let job = move || {
            let result = catch_unwind(AssertUnwindSafe(|| shared.lookup.lookup(&query)))
                .unwrap_or_else(|_| failed());
            shared.finish(job_key, result);
        };
        if (self.spawn)(Box::new(job)).is_err() {
            self.shared.finish(key, failed());
        }
    }
}

fn failed() -> LyricsState {
    LyricsState::Failed {
        message: "The lyrics lookup stopped unexpectedly.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::mpsc::{channel, Receiver, Sender};

    use super::*;

    fn plain(text: &str) -> LyricsState {
        LyricsState::Plain { text: text.into() }
    }

    fn playing(title: &str, position_ms: u64) -> SourceEvent {
        SourceEvent::NowPlaying(NowPlaying {
            title: title.into(),
            artist: "Mira Vale".into(),
            album: String::new(),
            position_ms,
            duration_ms: 200_000,
            playing: true,
        })
    }

    /// Answers with the title, or fails while told to.
    #[derive(Default)]
    struct Echo {
        calls: Mutex<Vec<String>>,
        fail: Mutex<bool>,
    }

    impl LyricsLookup for Echo {
        fn lookup(&self, song: &SongQuery) -> LyricsState {
            self.calls.lock().unwrap().push(song.title.clone());
            if *self.fail.lock().unwrap() {
                LyricsState::Failed {
                    message: "offline".into(),
                }
            } else {
                plain(&song.title)
            }
        }
    }

    /// A session whose lookups run only when the test says so.
    struct Rig {
        session: Session,
        echo: Arc<Echo>,
        jobs: Receiver<Job>,
        changes: Receiver<LyricsState>,
        now: Arc<Mutex<Instant>>,
    }

    impl Rig {
        fn new() -> Self {
            let echo = Arc::new(Echo::default());
            let (job_tx, jobs) = channel::<Job>();
            let (change_tx, changes) = channel();
            let now = Arc::new(Mutex::new(Instant::now()));
            let clock = Arc::clone(&now);
            let job_tx: Mutex<Sender<Job>> = Mutex::new(job_tx);
            let change_tx = Mutex::new(change_tx);
            let session = Session::build(
                echo.clone(),
                Box::new(move |s| change_tx.lock().unwrap().send(s).unwrap()),
                Box::new(move |job| {
                    job_tx.lock().unwrap().send(job).unwrap();
                    Ok(())
                }),
                Box::new(move || *clock.lock().unwrap()),
            );
            Self {
                session,
                echo,
                jobs,
                changes,
                now,
            }
        }

        fn play(&self, title: &str) {
            self.session.handle_event(&playing(title, 0));
        }

        fn job(&self) -> Job {
            self.jobs.try_recv().expect("a lookup was started")
        }

        fn no_job(&self) -> bool {
            self.jobs.try_recv().is_err()
        }

        fn changes(&self) -> Vec<LyricsState> {
            self.changes.try_iter().collect()
        }

        fn advance(&self, seconds: u64) {
            *self.now.lock().unwrap() += Duration::from_secs(seconds);
        }
    }

    #[test]
    fn only_the_newest_song_is_emitted_in_any_completion_order() {
        for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0], [2, 0, 1]] {
            let rig = Rig::new();
            let mut jobs = HashMap::new();
            for (i, title) in ["one", "two", "three"].iter().enumerate() {
                rig.play(title);
                jobs.insert(i, rig.job());
            }
            assert_eq!(rig.changes(), vec![LyricsState::Loading]);
            for i in order {
                jobs.remove(&i).unwrap()();
            }
            assert_eq!(rig.changes(), vec![plain("three")], "{order:?}");
        }
    }

    #[test]
    fn a_new_position_does_not_look_up_again() {
        let rig = Rig::new();
        rig.play("one");
        rig.session.handle_event(&playing("one", 2000));
        rig.job()();
        rig.session.handle_event(&playing("one", 4000));
        assert!(rig.no_job());
        assert_eq!(rig.changes(), vec![LyricsState::Loading, plain("one")]);
        assert_eq!(rig.session.lyrics(), plain("one"));
    }

    #[test]
    fn idle_and_back_uses_the_cache_or_the_running_lookup() {
        let rig = Rig::new();
        rig.play("one");
        let job = rig.job();
        rig.session.handle_event(&SourceEvent::Idle);
        rig.play("one");
        assert!(rig.no_job());
        rig.session.handle_event(&SourceEvent::Idle);
        job();
        assert_eq!(rig.changes().last(), Some(&LyricsState::None));
        rig.play("one");
        assert!(rig.no_job());
        assert_eq!(rig.changes(), vec![plain("one")]);
    }

    #[test]
    fn failures_retry_at_most_every_thirty_seconds() {
        let rig = Rig::new();
        *rig.echo.fail.lock().unwrap() = true;
        rig.play("one");
        rig.job()();
        rig.advance(29);
        rig.play("one");
        rig.play("two");
        rig.job()();
        rig.play("one");
        assert!(rig.no_job());
        assert!(matches!(rig.session.lyrics(), LyricsState::Failed { .. }));

        *rig.echo.fail.lock().unwrap() = false;
        rig.advance(1);
        rig.play("one");
        rig.job()();
        assert_eq!(rig.session.lyrics(), plain("one"));
    }

    #[test]
    fn the_cache_is_bounded() {
        let rig = Rig::new();
        for i in 0..=CACHE_SIZE {
            rig.play(&i.to_string());
            rig.job()();
        }
        rig.play("0");
        rig.job()();
        assert_eq!(rig.session.shared.lock().cache.len(), CACHE_SIZE);
    }

    #[test]
    fn unavailable_and_untitled_clear_the_lyrics() {
        let rig = Rig::new();
        rig.play("one");
        rig.job()();
        rig.session.handle_event(&SourceEvent::Unavailable {
            message: "no".into(),
        });
        assert_eq!(rig.session.lyrics(), LyricsState::None);
        rig.play("  ");
        assert!(rig.no_job());
    }

    /// Real threads: the old lookup is held until the new one has been shown.
    #[test]
    fn a_slow_old_lookup_on_another_thread_is_dropped() {
        struct Gated {
            release: Mutex<Receiver<()>>,
            done: Mutex<Sender<()>>,
        }
        impl LyricsLookup for Gated {
            fn lookup(&self, song: &SongQuery) -> LyricsState {
                if song.title == "old" {
                    self.release.lock().unwrap().recv().unwrap();
                    self.done.lock().unwrap().send(()).unwrap();
                }
                plain(&song.title)
            }
        }
        let (release, release_rx) = channel();
        let (done, done_rx) = channel();
        let (change_tx, changes) = channel();
        let change_tx = Mutex::new(change_tx);
        let lookup = Gated {
            release: Mutex::new(release_rx),
            done: Mutex::new(done),
        };
        let session = Session::new(Arc::new(lookup), move |s| {
            change_tx.lock().unwrap().send(s).unwrap();
        });
        session.handle_event(&playing("old", 0));
        session.handle_event(&playing("new", 0));
        assert_eq!(changes.recv().unwrap(), LyricsState::Loading);
        assert_eq!(changes.recv().unwrap(), plain("new"));
        release.send(()).unwrap();
        done_rx.recv().unwrap();
        assert_eq!(session.lyrics(), plain("new"));
    }
}
