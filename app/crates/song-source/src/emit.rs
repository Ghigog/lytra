//! Decides which observations are worth passing on.

use std::time::{Duration, Instant};

use crate::{NowPlaying, SourceEvent};

/// Re-send a playing song this often. The contract is at least every 2 s.
const HEARTBEAT: Duration = Duration::from_millis(1000);
/// A position this far from where it should be means the user seeked.
const SEEK_THRESHOLD_MS: u64 = 500;
/// Players briefly report nothing while changing songs.
const IDLE_DELAY: Duration = Duration::from_millis(1000);

#[derive(Debug, Default)]
pub(crate) struct Emitter {
    last: Option<(SourceEvent, Instant)>,
    idle_since: Option<Instant>,
}

impl Emitter {
    /// Returns the event if it should reach the app.
    pub fn offer(&mut self, event: SourceEvent, at: Instant) -> Option<SourceEvent> {
        if event != SourceEvent::Idle {
            self.idle_since = None;
        }
        let send = match (&self.last, &event) {
            (None, _) => true,
            (Some((SourceEvent::NowPlaying(_), _)), SourceEvent::Idle) => {
                let since = *self.idle_since.get_or_insert(at);
                at.duration_since(since) >= IDLE_DELAY
            }
            (Some((SourceEvent::NowPlaying(old), sent)), SourceEvent::NowPlaying(new)) => {
                changed(old, new, at.duration_since(*sent))
            }
            (Some((old, _)), new) => old != new,
        };
        if !send {
            return None;
        }
        self.idle_since = None;
        self.last = Some((event.clone(), at));
        Some(event)
    }
}

fn changed(old: &NowPlaying, new: &NowPlaying, since: Duration) -> bool {
    let same_but_position = NowPlaying {
        position_ms: new.position_ms,
        ..old.clone()
    } == *new;
    if !same_but_position {
        return true;
    }
    if !new.playing {
        return old.position_ms != new.position_ms;
    }
    let expected = old.position_ms.saturating_add(since.as_millis() as u64);
    since >= HEARTBEAT || expected.abs_diff(new.position_ms) > SEEK_THRESHOLD_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(position_ms: u64, playing: bool) -> SourceEvent {
        SourceEvent::NowPlaying(NowPlaying {
            title: "a".into(),
            artist: "b".into(),
            album: String::new(),
            position_ms,
            duration_ms: 0,
            playing,
        })
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn heartbeat_and_seek_while_playing() {
        let mut e = Emitter::default();
        let t = Instant::now();
        assert!(e.offer(song(0, true), t).is_some());
        assert!(e.offer(song(200, true), t + ms(200)).is_none());
        assert!(e.offer(song(1000, true), t + ms(1000)).is_some());
        assert!(e.offer(song(30_000, true), t + ms(1100)).is_some());
    }

    #[test]
    fn paused_is_sent_only_when_it_changes() {
        let mut e = Emitter::default();
        let t = Instant::now();
        assert!(e.offer(song(5, false), t).is_some());
        assert!(e.offer(song(5, false), t + ms(9000)).is_none());
        assert!(e.offer(song(9000, false), t + ms(9100)).is_some());
        assert!(e.offer(song(9000, true), t + ms(9200)).is_some());
    }

    #[test]
    fn idle_is_sent_once_and_only_if_it_lasts() {
        let mut e = Emitter::default();
        let t = Instant::now();
        e.offer(song(0, true), t);
        assert!(e.offer(SourceEvent::Idle, t + ms(100)).is_none());
        assert!(e.offer(song(400, true), t + ms(400)).is_none());
        assert!(e.offer(SourceEvent::Idle, t + ms(900)).is_none());
        assert!(e.offer(SourceEvent::Idle, t + ms(1900)).is_some());
        assert!(e.offer(SourceEvent::Idle, t + ms(9000)).is_none());
    }
}
