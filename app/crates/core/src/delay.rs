//! Holds song events back while the sound itself is heard later than the
//! player says, as with live vocal removal.
//!
//! A position is right at the moment its event is sent. Passing the event on
//! exactly as late as the sound keeps every pause, skip and song change right.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::types::SourceEvent;

/// A position that is this far from where the song should be is a jump.
const JUMP_MS: u64 = 3000;
/// A song that changes this close to its end has ended by itself.
const END_MS: u64 = 6000;

/// Whether the person went elsewhere, so that nobody wants to hear the sound that
/// is still on its way. Returns how long ago the new part began.
fn skipped(before: &SourceEvent, now: &SourceEvent) -> Option<Duration> {
    let (SourceEvent::NowPlaying(old), SourceEvent::NowPlaying(new)) = (before, now) else {
        return None;
    };
    let other = (&old.title, &old.artist) != (&new.title, &new.artist);
    if !other && old.position_ms.abs_diff(new.position_ms) < JUMP_MS {
        return None;
    }
    // Without a length it is not known, and cutting off an ending is worse than a wait.
    let ended = old.duration_ms == 0 || old.position_ms + END_MS >= old.duration_ms;
    if ended && (other || new.position_ms < JUMP_MS) {
        return None;
    }
    let ago = if new.position_ms < JUMP_MS {
        new.position_ms
    } else {
        0
    };
    Some(Duration::from_millis(ago))
}

/// `event` as it would be reported `later`.
fn moved_on(event: &SourceEvent, later: Duration) -> SourceEvent {
    let mut event = event.clone();
    if let SourceEvent::NowPlaying(song) = &mut event {
        if song.playing {
            song.position_ms += later.as_millis() as u64;
            if song.duration_ms > 0 {
                song.position_ms = song.position_ms.min(song.duration_ms);
            }
        }
    }
    event
}

/// The song standing still.
fn stopped(mut event: SourceEvent) -> SourceEvent {
    if let SourceEvent::NowPlaying(song) = &mut event {
        song.playing = false;
    }
    event
}

#[derive(Default)]
struct DelayLine {
    delay: Duration,
    waiting: VecDeque<(Instant, SourceEvent)>,
    last: Option<(Instant, SourceEvent)>,
    /// Whether the last event was a skip, and how long before it that was.
    skipped: Option<Duration>,
    /// Whether the last event went on with a paused song, or stopped one.
    resumed: bool,
    paused: bool,
}

impl DelayLine {
    /// An event arrived. Returns it if it is due at once.
    fn push(&mut self, now: Instant, event: SourceEvent) -> Option<SourceEvent> {
        let before = self.last.replace((now, event.clone()));
        self.skipped = None;
        let plays = |event: &SourceEvent| matches!(event, SourceEvent::NowPlaying(s) if s.playing);
        let played = before.as_ref().is_some_and(|(_, last)| plays(last));
        let waits = !self.delay.is_zero() && before.is_some();
        self.resumed = waits && !played && plays(&event);
        self.paused = waits && played && !plays(&event);
        if self.delay.is_zero() {
            return Some(event);
        }
        self.skipped = before.and_then(|(at, last)| {
            skipped(&moved_on(&last, now.saturating_duration_since(at)), &event)
        });
        let shown = self.skipped.map(|_| {
            self.waiting.clear();
            stopped(event.clone())
        });
        self.waiting.push_back((now + self.delay, event));
        shown
    }

    /// The delay changed. Returns what to show from now on.
    fn set_delay(&mut self, now: Instant, delay: Duration) -> Option<SourceEvent> {
        if delay == self.delay {
            return None;
        }
        self.delay = delay;
        self.waiting.clear();
        let (at, last) = self.last.as_ref()?;
        let current = moved_on(last, now.saturating_duration_since(*at));
        if delay.is_zero() {
            return Some(current);
        }
        // Nothing is heard until the delay has passed, so the song stands still.
        self.waiting.push_back((now + delay, current.clone()));
        Some(stopped(current))
    }

    fn take_due(&mut self, now: Instant) -> Option<SourceEvent> {
        let (due, _) = self.waiting.front()?;
        (*due <= now).then(|| self.waiting.pop_front().expect("just seen").1)
    }
}

struct Shared {
    line: Mutex<(DelayLine, bool)>,
    changed: Condvar,
    sink: Box<dyn Fn(SourceEvent) + Send + Sync>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, (DelayLine, bool)> {
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Passes events to `sink`, at once or after the delay, always in order.
/// `sink` must not call back into this.
pub struct Delayed {
    shared: Arc<Shared>,
}

impl Delayed {
    pub fn new(sink: impl Fn(SourceEvent) + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            line: Mutex::default(),
            changed: Condvar::new(),
            sink: Box::new(sink),
        });
        let worker = shared.clone();
        thread::spawn(move || {
            let mut guard = worker.lock();
            while !guard.1 {
                let now = Instant::now();
                if let Some(event) = guard.0.take_due(now) {
                    (worker.sink)(event);
                    continue;
                }
                let next = guard.0.waiting.front().map(|(due, _)| *due - now);
                guard = match next {
                    Some(wait) => {
                        worker
                            .changed
                            .wait_timeout(guard, wait)
                            .unwrap_or_else(PoisonError::into_inner)
                            .0
                    }
                    None => worker
                        .changed
                        .wait(guard)
                        .unwrap_or_else(PoisonError::into_inner),
                };
            }
        });
        Self { shared }
    }

    /// Returns something if the person skipped to another song or place. Then the
    /// sound that is on its way should not be heard, up to that long ago. The
    /// new song shows at once, and starts when its sound does.
    pub fn push(&self, event: SourceEvent) -> Option<Duration> {
        let mut guard = self.shared.lock();
        if let Some(event) = guard.0.push(Instant::now(), event) {
            (self.shared.sink)(event);
        }
        self.shared.changed.notify_one();
        guard.0.skipped
    }

    /// Whether the event pushed last went on with a paused song, whose sound
    /// comes back after the delay.
    pub fn resumed(&self) -> bool {
        self.shared.lock().0.resumed
    }

    /// Whether the event pushed last stopped the song, which goes on being
    /// heard for the delay.
    pub fn paused(&self) -> bool {
        self.shared.lock().0.paused
    }

    pub fn delay(&self) -> Duration {
        self.shared.lock().0.delay
    }

    pub fn set_delay(&self, delay: Duration) {
        let mut guard = self.shared.lock();
        if let Some(event) = guard.0.set_delay(Instant::now(), delay) {
            (self.shared.sink)(event);
        }
        self.shared.changed.notify_one();
    }
}

impl Drop for Delayed {
    fn drop(&mut self) {
        self.shared.lock().1 = true;
        self.shared.changed.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;
    use crate::types::NowPlaying;

    fn at(position_ms: u64, playing: bool) -> SourceEvent {
        SourceEvent::NowPlaying(NowPlaying {
            title: "Glass Harbor".into(),
            artist: "Mira Vale".into(),
            album: String::new(),
            position_ms,
            duration_ms: 200_000,
            playing,
        })
    }

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn no_delay_passes_events_straight_on() {
        let mut line = DelayLine::default();
        let now = Instant::now();
        assert_eq!(line.push(now, at(5, true)), Some(at(5, true)));
        assert_eq!(line.take_due(now + MS(9999)), None);
    }

    #[test]
    fn turning_it_on_holds_the_song_until_sound_returns() {
        let mut line = DelayLine::default();
        let t = Instant::now();
        line.push(t, at(10_000, true));
        // Half a second later the song is at 10.5 s and the sound stops.
        assert_eq!(
            line.set_delay(t + MS(500), MS(1500)),
            Some(at(10_500, false))
        );
        assert_eq!(line.take_due(t + MS(1999)), None);
        assert_eq!(line.take_due(t + MS(2000)), Some(at(10_500, true)));
    }

    #[test]
    fn a_pause_arrives_as_late_as_its_sound() {
        let mut line = DelayLine::default();
        let t = Instant::now();
        line.set_delay(t, MS(1500));
        assert_eq!(line.push(t, at(10_000, true)), None);
        assert_eq!(line.push(t + MS(700), at(10_700, false)), None);
        assert_eq!(line.take_due(t + MS(1500)), Some(at(10_000, true)));
        assert_eq!(line.take_due(t + MS(1500)), None);
        assert_eq!(line.take_due(t + MS(2200)), Some(at(10_700, false)));
        assert!(line.paused && !line.resumed);
        line.push(t + MS(5000), at(10_700, true));
        assert!(line.resumed && !line.paused);
        line.push(t + MS(6000), at(11_700, true));
        assert!(!line.resumed);
    }

    #[test]
    fn skipping_drops_what_nobody_wants_to_hear() {
        let song = |title: &str, position_ms, playing| {
            let SourceEvent::NowPlaying(song) = at(position_ms, playing) else {
                unreachable!()
            };
            SourceEvent::NowPlaying(NowPlaying {
                title: title.into(),
                ..song
            })
        };
        let mut line = DelayLine::default();
        let t = Instant::now();
        line.set_delay(t, MS(5000));
        assert_eq!(line.push(t, song("a", 10_000, true)), None);
        // To another song and straight back: only the last one counts.
        let shown = line.push(t + MS(1000), song("b", 400, true));
        assert_eq!(shown, Some(song("b", 400, false)));
        assert_eq!(line.skipped, Some(MS(400)));
        let shown = line.push(t + MS(2000), song("a", 0, true));
        assert_eq!(shown, Some(song("a", 0, false)));
        assert_eq!(line.push(t + MS(3000), song("a", 1000, true)), None);
        assert_eq!(line.skipped, None);
        assert_eq!(line.take_due(t + MS(6999)), None);
        assert_eq!(line.take_due(t + MS(7000)), Some(song("a", 0, true)));
        // A jump within the song.
        let shown = line.push(t + MS(4000), song("a", 90_000, true));
        assert_eq!(shown, Some(song("a", 90_000, false)));
        assert_eq!(line.skipped, Some(MS(0)));
        // The end of the song may be heard in full.
        assert_eq!(
            line.push(t + MS(5000), song("a", 197_000, true)),
            Some(song("a", 197_000, false))
        );
        assert_eq!(line.push(t + MS(8000), song("b", 0, true)), None);
        assert_eq!(line.skipped, None);
    }

    #[test]
    fn turning_it_off_jumps_to_the_player() {
        let mut line = DelayLine::default();
        let t = Instant::now();
        line.set_delay(t, MS(1500));
        line.push(t, at(10_000, true));
        assert_eq!(line.set_delay(t + MS(400), MS(0)), Some(at(10_400, true)));
        assert_eq!(line.take_due(t + MS(9999)), None);
    }

    #[test]
    fn the_worker_delivers_in_order_and_on_time() {
        let (tx, rx) = channel();
        let delayed = Delayed::new(move |event| tx.send((Instant::now(), event)).unwrap());
        delayed.set_delay(MS(80));
        let start = Instant::now();
        delayed.push(at(1, true));
        delayed.push(at(2, true));
        for expected in [1, 2] {
            let (when, event) = rx.recv_timeout(MS(2000)).unwrap();
            assert_eq!(event, at(expected, true));
            assert!(when - start >= MS(79));
        }
    }
}
