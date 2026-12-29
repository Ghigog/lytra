//! Turns what a player last reported into the position it is at now.

use crate::NowPlaying;

/// A reading older than this is not extrapolated from. Some players leave the
/// timestamp at a meaningless date.
const MAX_READING_AGE_MS: i64 = 24 * 60 * 60 * 1000;

/// What a player reported, before any position arithmetic.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Sample {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// 0 when unknown.
    pub duration_ms: u64,
    pub playing: bool,
    /// The position at `updated_at_ms`.
    pub position_ms: Option<u64>,
    /// Milliseconds since 1970 at which `position_ms` was true.
    pub updated_at_ms: Option<i64>,
    /// Playback speed. Anything not above zero counts as 1 while playing.
    pub rate: f64,
}

impl Sample {
    fn same_song(&self, other: &Self) -> bool {
        self.title == other.title && self.artist == other.artist && self.album == other.album
    }
}

#[derive(Debug, Default)]
pub(crate) struct Tracker {
    last: Option<Sample>,
    /// The position was `anchor_position_ms` at time `anchor_at_ms`.
    anchor_position_ms: u64,
    anchor_at_ms: i64,
    /// The timeline still belongs to the song before.
    stale: bool,
    stale_duration: bool,
}

impl Tracker {
    /// Takes the latest reading and returns the state as of `now_ms`.
    ///
    /// Players often report a pause or a resume before, or without, a new
    /// position. The old position and timestamp would then be wrong, so the
    /// position is carried over from the moment the change was seen.
    ///
    /// Windows reports a new title before its timeline. Until that arrives, the
    /// new song counts from the start and its length is unknown.
    pub fn update(&mut self, mut sample: Sample, now_ms: i64) -> NowPlaying {
        let same_timeline = self.last.as_ref().is_some_and(|last| {
            last.position_ms == sample.position_ms && last.updated_at_ms == sample.updated_at_ms
        });
        // Players may fill in the artist or album of a song that is already playing.
        let new_song = self.last.as_ref().is_none_or(|last| {
            !last.same_song(&sample) && !(same_timeline && last.title == sample.title)
        });
        if new_song || !same_timeline {
            self.stale = same_timeline && sample.updated_at_ms.is_some();
            self.stale_duration = self.stale
                && self
                    .last
                    .as_ref()
                    .is_some_and(|last| last.duration_ms == sample.duration_ms);
        }
        let reported_duration = sample.duration_ms;
        if self.stale_duration {
            sample.duration_ms = 0;
        }
        if new_song && self.stale {
            self.anchor_position_ms = 0;
            self.anchor_at_ms = now_ms;
        } else if new_song || !same_timeline {
            self.anchor_position_ms = sample.position_ms.unwrap_or(0);
            self.anchor_at_ms = sample
                .updated_at_ms
                .filter(|at| now_ms.saturating_sub(*at) <= MAX_READING_AGE_MS)
                .unwrap_or(now_ms);
        } else if let Some(last) = &self.last {
            if last.playing != sample.playing || last.rate != sample.rate {
                self.anchor_position_ms = self.position(last, now_ms);
                self.anchor_at_ms = now_ms;
            }
        }
        let now_playing = NowPlaying {
            title: sample.title.clone(),
            artist: sample.artist.clone(),
            album: sample.album.clone(),
            position_ms: self.position(&sample, now_ms),
            duration_ms: sample.duration_ms,
            playing: sample.playing,
        };
        // Kept as reported, to notice when it changes.
        sample.duration_ms = reported_duration;
        self.last = Some(sample);
        now_playing
    }

    /// Forgets the song, for when nothing is playing.
    pub fn clear(&mut self) {
        self.last = None;
    }

    fn position(&self, sample: &Sample, now_ms: i64) -> u64 {
        let mut position = self.anchor_position_ms;
        if sample.playing {
            let rate = if sample.rate.is_finite() && sample.rate > 0.0 {
                sample.rate
            } else {
                1.0
            };
            // A timestamp slightly in the future counts as no time passed.
            let elapsed = now_ms.saturating_sub(self.anchor_at_ms).max(0);
            position = position.saturating_add((elapsed as f64 * rate) as u64);
        }
        match sample.duration_ms {
            0 => position,
            duration => position.min(duration),
        }
    }
}

/// Which of several media sessions to follow. `playing` has one entry per
/// session. A session that is playing wins over the system's "current" one.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn choose_session(
    playing: &[bool],
    current: Option<usize>,
    previous: Option<usize>,
) -> Option<usize> {
    let is_playing = |index: &usize| playing.get(*index) == Some(&true);
    current
        .filter(is_playing)
        .or_else(|| previous.filter(is_playing))
        .or_else(|| playing.iter().position(|p| *p))
        .or(current)
        .or(previous.filter(|index| *index < playing.len()))
        .or_else(|| (!playing.is_empty()).then_some(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_800_000_000_000;

    fn sample(position: u64, at: i64) -> Sample {
        Sample {
            title: "Song".into(),
            artist: "Artist".into(),
            duration_ms: 200_000,
            playing: true,
            position_ms: Some(position),
            updated_at_ms: Some(at),
            rate: 1.0,
            ..Sample::default()
        }
    }

    #[test]
    fn extrapolates_with_rate() {
        let mut tracker = Tracker::default();
        let mut s = sample(10_000, T0);
        s.rate = 2.0;
        assert_eq!(tracker.update(s, T0 + 3_000).position_ms, 16_000);
    }

    #[test]
    fn pause_reported_before_the_new_position_keeps_the_position() {
        let mut tracker = Tracker::default();
        tracker.update(sample(10_000, T0), T0);
        let mut paused = sample(10_000, T0);
        paused.playing = false;
        paused.rate = 0.0;
        assert_eq!(
            tracker.update(paused.clone(), T0 + 30_000).position_ms,
            40_000
        );
        assert_eq!(
            tracker.update(paused.clone(), T0 + 90_000).position_ms,
            40_000
        );
        // Resume, still with the stale reading.
        assert_eq!(
            tracker.update(sample(10_000, T0), T0 + 100_000).position_ms,
            40_000
        );
        assert_eq!(
            tracker.update(sample(10_000, T0), T0 + 105_000).position_ms,
            45_000
        );
    }

    #[test]
    fn a_new_reading_while_paused_wins() {
        let mut tracker = Tracker::default();
        let mut paused = sample(12_345, T0);
        paused.playing = false;
        assert_eq!(tracker.update(paused, T0 + 60_000).position_ms, 12_345);
    }

    #[test]
    fn seek_backwards_and_forwards() {
        let mut tracker = Tracker::default();
        tracker.update(sample(100_000, T0), T0);
        let back = tracker.update(sample(5_000, T0 + 1_000), T0 + 1_500);
        assert_eq!(back.position_ms, 5_500);
        let forward = tracker.update(sample(150_000, T0 + 2_000), T0 + 2_000);
        assert_eq!(forward.position_ms, 150_000);
    }

    /// Chrome 159 does this on macOS.
    #[test]
    fn details_filled_in_later_keep_the_position() {
        let mut tracker = Tracker::default();
        let mut s = sample(64, T0);
        tracker.update(s.clone(), T0);
        s.album = "Album".into();
        let now = tracker.update(s.clone(), T0 + 9_000);
        assert_eq!((now.position_ms, now.album.as_str()), (9_064, "Album"));
        s.artist = "Artist - Topic".into();
        let now = tracker.update(s, T0 + 10_000);
        assert_eq!((now.position_ms, now.duration_ms), (10_064, 200_000));
    }

    #[test]
    fn position_is_clamped_to_the_duration() {
        let mut tracker = Tracker::default();
        let now = tracker.update(sample(199_000, T0), T0 + 60_000);
        assert_eq!(now.position_ms, 200_000);
    }

    #[test]
    fn a_missing_duration_does_not_clamp() {
        let mut tracker = Tracker::default();
        let mut s = sample(500_000, T0);
        s.duration_ms = 0;
        let now = tracker.update(s, T0 + 1_000);
        assert_eq!((now.position_ms, now.duration_ms), (501_000, 0));
    }

    #[test]
    fn clock_skew_and_nonsense_timestamps() {
        let mut tracker = Tracker::default();
        let future = tracker.update(sample(10_000, T0 + 5_000), T0);
        assert_eq!(future.position_ms, 10_000);
        let mut tracker = Tracker::default();
        let ancient = tracker.update(sample(10_000, 0), T0);
        assert_eq!(ancient.position_ms, 10_000);
    }

    #[test]
    fn with_no_timeline_it_counts_from_when_the_song_was_seen() {
        let mut tracker = Tracker::default();
        let mut s = sample(0, 0);
        s.position_ms = None;
        s.updated_at_ms = None;
        assert_eq!(tracker.update(s.clone(), T0).position_ms, 0);
        assert_eq!(tracker.update(s.clone(), T0 + 4_000).position_ms, 4_000);
        s.title = "Next".into();
        assert_eq!(tracker.update(s, T0 + 5_000).position_ms, 0);
    }

    #[test]
    fn a_new_title_before_its_timeline_starts_from_zero() {
        let mut tracker = Tracker::default();
        tracker.update(sample(180_000, T0), T0);
        let mut next = sample(180_000, T0);
        next.title = "Next".into();
        let now = tracker.update(next.clone(), T0 + 1_000);
        assert_eq!((now.position_ms, now.duration_ms), (0, 0));
        let now = tracker.update(next.clone(), T0 + 1_500);
        assert_eq!((now.position_ms, now.duration_ms), (500, 0));
        next.position_ms = Some(900);
        next.updated_at_ms = Some(T0 + 1_900);
        next.duration_ms = 240_000;
        let now = tracker.update(next, T0 + 2_000);
        assert_eq!((now.position_ms, now.duration_ms), (1_000, 240_000));
    }

    #[test]
    fn playing_sessions_win() {
        assert_eq!(choose_session(&[false, true], Some(0), None), Some(1));
        assert_eq!(choose_session(&[true, true], Some(1), Some(0)), Some(1));
        assert_eq!(
            choose_session(&[true, true, false], Some(2), Some(1)),
            Some(1)
        );
        assert_eq!(choose_session(&[false, false], Some(1), Some(0)), Some(1));
        assert_eq!(choose_session(&[false, false], None, Some(1)), Some(1));
        assert_eq!(choose_session(&[false], None, Some(7)), Some(0));
        assert_eq!(choose_session(&[], None, Some(0)), None);
    }
}
