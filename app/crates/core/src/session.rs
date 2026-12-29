//! Follows the current song and looks its lyrics up in the background.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::lrclib::{LyricsLookup, SongQuery};
use crate::types::{LyricLine, LyricsState, NowPlaying, SourceEvent};

/// Shortest time between two attempts for a song whose lookup failed.
pub const RETRY_AFTER: Duration = Duration::from_secs(30);
/// Wait before asking, so skipping through songs asks only for the last one,
/// and so a player has time to report the length after the title.
const SETTLE: Duration = Duration::from_millis(300);
/// A length that changes by more than this is a different answer.
const SAME_LENGTH_MS: u64 = 2000;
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
    /// The length that was asked for.
    duration_ms: u64,
    result: LyricsState,
    at: Instant,
}

#[derive(Debug, Clone, PartialEq)]
struct Request {
    key: SongKey,
    duration_ms: u64,
    number: u64,
}

struct State {
    current: Option<SongKey>,
    shown: LyricsState,
    /// The newest lookup. Older ones stop at their next step.
    in_flight: Option<Request>,
    requests: u64,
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

    fn wants(&self, request: &Request) -> bool {
        self.lock().in_flight.as_ref() == Some(request)
    }

    fn finish(&self, request: Request, result: LyricsState) {
        let mut state = self.lock();
        if state.in_flight.as_ref() != Some(&request) {
            return;
        }
        state.in_flight = None;
        state.cache.retain(|c| c.key != request.key);
        state.cache.push_back(Cached {
            key: request.key.clone(),
            duration_ms: request.duration_ms,
            result: result.clone(),
            at: (self.clock)(),
        });
        while state.cache.len() > CACHE_SIZE {
            state.cache.pop_front();
        }
        if state.current.as_ref() == Some(&request.key) {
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
                .spawn(move || {
                    thread::sleep(SETTLE);
                    job();
                })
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
            in_flight: None,
            requests: 0,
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

    /// Every timing of this song's words there is. Asks the lyrics service, so
    /// it takes a while.
    pub fn versions(&self, song: &NowPlaying) -> Vec<Vec<LyricLine>> {
        self.shared.lookup.versions(&query(song))
    }

    /// The lines turned out to be sung at other times. Also remembers it.
    pub fn correct(&self, song: &NowPlaying, lines: Vec<LyricLine>) {
        let mut state = self.shared.lock();
        let key = key(song);
        let Some(entry) = state.cache.iter_mut().find(|c| c.key == key) else {
            return;
        };
        entry.result = LyricsState::Synced { lines };
        let result = entry.result.clone();
        if state.current.as_ref() == Some(&key) {
            self.shared.show(&mut state, result);
        }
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
        let key = key(song);
        let mut state = self.shared.lock();
        let changed = state.current.as_ref() != Some(&key);
        state.current = Some(key.clone());

        if let Some(running) = &state.in_flight {
            if running.key == key && same_length(running.duration_ms, song.duration_ms) {
                if changed {
                    self.shared.show(&mut state, LyricsState::Loading);
                }
                return;
            }
        }
        let now = (self.shared.clock)();
        let known = state.cache.iter().position(|c| c.key == key);
        if let Some(entry) = known.and_then(|index| state.cache.remove(index)) {
            let retry = matches!(entry.result, LyricsState::Failed { .. })
                && now.saturating_duration_since(entry.at) >= RETRY_AFTER;
            let done = !retry && same_length(entry.duration_ms, song.duration_ms);
            let result = entry.result.clone();
            state.cache.push_back(entry);
            if changed {
                self.shared.show(&mut state, result);
            }
            if done {
                return;
            }
            // Otherwise what is shown stays until the better answer arrives.
        } else {
            self.shared.show(&mut state, LyricsState::Loading);
        }

        state.requests += 1;
        let request = Request {
            key,
            duration_ms: song.duration_ms,
            number: state.requests,
        };
        state.in_flight = Some(request.clone());
        drop(state);

        let query = query(song);
        let shared = Arc::clone(&self.shared);
        let asked = request.clone();
        let job = move || {
            let wanted = || shared.wants(&asked);
            if !wanted() {
                return;
            }
            let result = catch_unwind(AssertUnwindSafe(|| shared.lookup.lookup(&query, &wanted)))
                .unwrap_or_else(|_| failed());
            shared.finish(asked.clone(), result);
        };
        if (self.spawn)(Box::new(job)).is_err() {
            self.shared.finish(request, failed());
        }
    }
}

fn key(song: &NowPlaying) -> SongKey {
    SongKey {
        title: song.title.clone(),
        artist: song.artist.clone(),
    }
}

fn query(song: &NowPlaying) -> SongQuery {
    SongQuery {
        title: song.title.clone(),
        artist: song.artist.clone(),
        album: song.album.clone(),
        duration_ms: song.duration_ms,
    }
}

/// Whether an answer for one length also holds for the other. A length that is
/// not known any more changes nothing.
fn same_length(asked: u64, now: u64) -> bool {
    now == 0 || (asked != 0 && asked.abs_diff(now) <= SAME_LENGTH_MS)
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
        fn lookup(&self, song: &SongQuery, _: &dyn Fn() -> bool) -> LyricsState {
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
    fn a_length_that_arrives_late_is_looked_up_again() {
        let rig = Rig::new();
        let with_length = |duration_ms| {
            let SourceEvent::NowPlaying(song) = playing("one", 0) else {
                unreachable!()
            };
            SourceEvent::NowPlaying(NowPlaying {
                duration_ms,
                ..song
            })
        };
        rig.session.handle_event(&with_length(0));
        rig.job()();
        rig.changes();
        rig.session.handle_event(&with_length(240_000));
        // The first answer stays on screen meanwhile.
        assert_eq!(rig.changes(), vec![]);
        rig.job()();
        for duration in [241_000, 0, 240_000] {
            rig.session.handle_event(&with_length(duration));
            assert!(rig.no_job(), "{duration}");
        }
    }

    #[test]
    fn corrected_times_are_shown_and_remembered() {
        let rig = Rig::new();
        let SourceEvent::NowPlaying(song) = playing("one", 0) else {
            unreachable!()
        };
        let lines = vec![LyricLine {
            start_ms: 5000,
            text: "paper boats".into(),
            words: Vec::new(),
        }];
        rig.play("one");
        rig.session.correct(&song, lines.clone());
        assert_eq!(rig.changes(), [LyricsState::Loading]);
        rig.job()();
        rig.session.correct(&song, lines.clone());
        let right = LyricsState::Synced { lines };
        assert_eq!(rig.changes(), [plain("one"), right.clone()]);
        rig.play("two");
        rig.job()();
        rig.session.correct(&song, Vec::new());
        assert_eq!(rig.session.lyrics(), plain("two"));
        rig.session.correct(
            &song,
            match right.clone() {
                LyricsState::Synced { lines } => lines,
                _ => unreachable!(),
            },
        );
        rig.play("one");
        assert_eq!(rig.session.lyrics(), right);
    }

    #[test]
    fn a_skipped_song_is_not_looked_up() {
        let rig = Rig::new();
        rig.play("one");
        let skipped = rig.job();
        rig.play("two");
        skipped();
        rig.job()();
        assert_eq!(*rig.echo.calls.lock().unwrap(), ["two"]);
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
            fn lookup(&self, song: &SongQuery, _: &dyn Fn() -> bool) -> LyricsState {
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
        thread::sleep(SETTLE * 2);
        session.handle_event(&playing("new", 0));
        assert_eq!(changes.recv().unwrap(), LyricsState::Loading);
        assert_eq!(changes.recv().unwrap(), plain("new"));
        release.send(()).unwrap();
        done_rx.recv().unwrap();
        assert_eq!(session.lyrics(), plain("new"));
    }
}
