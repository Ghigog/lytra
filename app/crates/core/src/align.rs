//! Finds out by ear when the words of a song are sung, for recordings that the
//! lyrics were not made for: another version, or a video with a scene before
//! the music.
//!
//! What is heard is how loud the voice is that vocal removal takes out, for each
//! tenth of a second. Two small models tell from that how likely a line begins
//! at a moment, and how likely somebody sings. They were fitted to real songs
//! with known times (JamendoLyrics) after the same separation of the voice. All
//! versions of the lyrics are then tried at every shift.

use crate::parts;
use crate::types::LyricLine;

/// Milliseconds for each value.
pub const STEP_MS: u64 = 100;
/// Only this much is compared, so that a video that stopped in between can be
/// followed again.
const WINDOW: usize = 1200;
/// Less than this says little, and a few lines fit in many places.
const LEAST: usize = 200;
/// The largest shift.
const FAR: i64 = 600;
/// Shifts that are nearer to each other than this are the same.
const SAME: i64 = 10;

/// What the models look at: the loudness this many steps around the moment.
const AROUND: std::ops::RangeInclusive<i64> = -8..=10;
const INPUTS: usize = 21;
/// For each step around, then how much louder it gets, then the constant.
const BEGINS: [f32; INPUTS] = [
    0.382, -0.262, -0.010, -0.188, -0.042, -0.361, -1.489, -0.584, 2.371, -0.259, 0.462, 0.586,
    0.177, 0.669, -0.224, 0.657, 0.099, -0.227, 0.432, 0.103, 0.188,
];
const SINGS: [f32; INPUTS] = [
    1.101, 0.054, 0.132, 0.117, 0.103, 0.117, 0.168, 0.366, 0.286, 0.119, 0.089, 0.122, 0.101,
    0.073, 0.091, 0.090, 0.131, 0.084, 1.023, 0.001, 4.513,
];
/// How much each says, as neighbouring moments are alike.
const BEGINS_WEIGHT: f32 = 1.0;
const SINGS_WEIGHT: f32 = 0.1;

/// How much likelier the best place must be than any other, and than the one
/// that is shown. As logarithms.
const SURE: f32 = 12.0;
/// Near the start of a song, waiting to be that sure costs more than it helps:
/// most of the time that wrong lyrics are shown goes by. This lasts for so many
/// steps, or until the lyrics turned out to be right by this much.
const SURE_EARLY: f32 = 8.0;
const EARLY: usize = 900;
const RIGHT: f32 = 5.0;
/// The lyrics that are shown are mostly right, and otherwise not far off.
const STAY: f32 = 5.0;
const FARTHER: f32 = 0.005;
/// Early on, small shifts are likelier: another intro, or a short scene.
const FAR_EARLY: f32 = 3.0;
/// Among places that are about as likely, the earlier in the list is taken.
const ALIKE: f32 = 1.0;

/// The loudness of the voice through one song.
#[derive(Default)]
pub struct Heard {
    /// In decibels, from the start of the song. Not a number where unknown.
    levels: Vec<f32>,
    /// The latest value.
    end: usize,
    /// Whether the lyrics were found to be right where they are.
    right: bool,
    /// What the comparison before this one found.
    before: Option<Place>,
    /// The likeliest place in the last comparison, however sure. For the log.
    pub guess: Option<Place>,
}

/// A better place for the lyrics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Which of the versions.
    pub version: usize,
    pub shift_ms: i64,
    /// How much likelier than what else it could be.
    pub sure: f32,
}

/// What was heard says about each moment. From `from` on.
struct Evidence {
    from: i64,
    begins: Vec<f32>,
    /// Sums up to each moment.
    sings: Vec<f32>,
}

impl Heard {
    /// The voice from `at_ms` in the song on.
    pub fn add(&mut self, at_ms: u64, levels: &[f32]) {
        let at = (at_ms / STEP_MS) as usize;
        if at > 36_000 {
            return;
        }
        let end = at + levels.len();
        if self.levels.len() < end {
            self.levels.resize(end, f32::NAN);
        }
        self.levels[at..end].copy_from_slice(levels);
        self.end = end;
    }

    fn evidence(&self) -> Option<Evidence> {
        let from = self.end.saturating_sub(WINDOW);
        let levels = &self.levels[from..self.end];
        let mut known: Vec<f32> = levels.iter().copied().filter(|v| !v.is_nan()).collect();
        if known.len() < LEAST {
            return None;
        }
        known.sort_unstable_by(f32::total_cmp);
        let loud = known[known.len() * 92 / 100];
        let level = |i: i64| {
            let i = i.clamp(0, levels.len() as i64 - 1) as usize;
            ((levels[i] - loud) / 20.0).clamp(-1.75, 0.3)
        };
        let judge = |weights: &[f32; INPUTS], i: i64| {
            let around = AROUND.map(|k| level(i + k));
            let louder = level(i + 1) - level(i - 3);
            let inputs = around.chain([louder, 1.0]);
            let sum: f32 = weights.iter().zip(inputs).map(|(w, x)| w * x).sum();
            if sum.is_nan() {
                0.0
            } else {
                sum
            }
        };
        let count = levels.len() as i64;
        let begins: Vec<f32> = (0..count)
            .map(|i| judge(&BEGINS, i).clamp(-3.0, 3.0))
            .collect();
        // Lyrics are not exact.
        let near = |i: i64, by: i64| {
            let there = usize::try_from(i + by).ok().and_then(|i| begins.get(i));
            there.map_or(f32::MIN, |v| v - 0.25 * by.abs() as f32)
        };
        let begins: Vec<f32> = (0..count)
            .map(|i| (-3..=3).map(|by| near(i, by)).fold(f32::MIN, f32::max))
            .collect();
        let usual = begins.iter().sum::<f32>() / count as f32;
        let mut sum = 0.0;
        let mut sings = vec![0.0];
        for i in 0..count {
            sum += judge(&SINGS, i).clamp(-2.5, 2.5);
            sings.push(sum);
        }
        Some(Evidence {
            from: from as i64,
            begins: begins.iter().map(|v| v - usual).collect(),
            sings,
        })
    }

    /// Where the lyrics belong, if that is clear and not where they are now. The
    /// first version is the one that is shown if `shown` is set.
    /// Takes two comparisons in a row that agree.
    pub fn place(&mut self, versions: &[Vec<LyricLine>], shown: bool) -> Option<Place> {
        let place = self.compare(versions, shown);
        let before = std::mem::replace(&mut self.before, place);
        let agrees = |a: &Place, b: &Place| {
            a.version == b.version && a.shift_ms.abs_diff(b.shift_ms) <= STEP_MS * SAME as u64
        };
        place.filter(|new| before.is_some_and(|old| agrees(&old, new)))
    }

    fn compare(&mut self, versions: &[Vec<LyricLine>], shown: bool) -> Option<Place> {
        self.guess = None;
        let evidence = self.evidence()?;
        let known = self.levels.iter().filter(|v| !v.is_nan()).count();
        let early = !self.right && known < EARLY;
        let far = |by: i64| {
            let by = by.abs() as f32;
            FARTHER * by
                + if early {
                    FAR_EARLY * (1.0 + by / 30.0).ln()
                } else {
                    0.0
                }
        };
        let spans: Vec<Vec<(i64, i64)>> = versions.iter().map(|v| steps(v)).collect();
        // For every version, how likely each shift is.
        let likely: Vec<Vec<f32>> = spans
            .iter()
            .enumerate()
            .map(|(version, spans)| {
                let right = |by: i64| shown && version == 0 && by.abs() <= SAME;
                (-FAR..=FAR)
                    .map(|by| {
                        let bonus = if right(by) { STAY } else { 0.0 };
                        evidence.of(spans, by) + bonus - far(by)
                    })
                    .collect()
            })
            .collect();
        let peaks: Vec<(i64, f32)> = likely.iter().map(|l| peak(l, |_| true)).collect();
        let top = peaks.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        let version = peaks.iter().position(|p| p.1 >= top - ALIKE)?;
        let (shift, best) = peaks[version];

        let mut sure = f32::MAX;
        for (other, likely) in likely.iter().enumerate() {
            // Two versions may well say the same.
            let rival = peak(likely, |by| {
                if other == version {
                    (by - shift).abs() > SAME
                } else {
                    !evidence.alike(&spans[version], shift, &spans[other], by)
                }
            });
            sure = sure.min(best - rival.1);
        }
        let stays = shown
            && (version == 0 && shift.abs() <= SAME
                || evidence.alike(&spans[version], shift, &spans[0], 0));
        let place = Place {
            version,
            shift_ms: shift * STEP_MS as i64,
            sure,
        };
        self.guess = Some(place);
        self.right |= stays && sure >= RIGHT;
        let enough = if early { SURE_EARLY } else { SURE };
        (sure >= enough && !stays).then_some(place)
    }
}

fn steps(lines: &[LyricLine]) -> Vec<(i64, i64)> {
    let step = |ms: u64| ((ms + STEP_MS / 2) / STEP_MS) as i64;
    let spans = parts::spans(lines);
    spans.iter().map(|s| (step(s.0), step(s.1))).collect()
}

/// The likeliest shift.
fn peak(likely: &[f32], allowed: impl Fn(i64) -> bool) -> (i64, f32) {
    let shifts = (-FAR..=FAR).zip(likely.iter().copied());
    shifts
        .filter(|(by, _)| allowed(*by))
        .fold(
            (0, f32::MIN),
            |best, new| if new.1 > best.1 { new } else { best },
        )
}

impl Evidence {
    fn count(&self) -> i64 {
        self.begins.len() as i64
    }

    /// How likely the lines are sung at these times, `by` later.
    fn of(&self, spans: &[(i64, i64)], by: i64) -> f32 {
        let count = self.count();
        let (mut begins, mut sings) = (0.0, 0.0);
        for &(start, end) in spans {
            let (start, end) = (start + by - self.from, end + by - self.from);
            if (2..count - 3).contains(&start) {
                begins += self.begins[start as usize];
            }
            let sum = |i: i64| self.sings[i.clamp(0, count) as usize];
            sings += sum(end) - sum(start);
        }
        // Somebody singing between the lines speaks against it.
        let all = self.sings[count as usize];
        BEGINS_WEIGHT * begins + SINGS_WEIGHT * (2.0 * sings - all)
    }

    /// Whether most lines that were heard begin at the same time in both.
    fn alike(&self, a: &[(i64, i64)], a_by: i64, b: &[(i64, i64)], b_by: i64) -> bool {
        let heard = |start: i64| (0..self.count()).contains(&(start - self.from));
        let (mut all, mut same) = (0, 0);
        for start in a.iter().map(|s| s.0 + a_by).filter(|s| heard(*s)) {
            all += 1;
            let i = b.partition_point(|s| s.0 + b_by < start - SAME);
            same += usize::from(b.get(i).is_some_and(|s| s.0 + b_by <= start + SAME));
        }
        all > 0 && same * 5 >= all * 4
    }
}

/// The lines, sung this much later. Those from before the song are left out.
pub fn shifted(lines: &[LyricLine], shift_ms: i64) -> Vec<LyricLine> {
    let moved = |ms: u64| ms.saturating_add_signed(shift_ms);
    lines
        .iter()
        .filter(|line| line.start_ms as i64 + shift_ms >= 0)
        .cloned()
        .map(|mut line| {
            line.start_ms = moved(line.start_ms);
            for word in &mut line.words {
                (word.start_ms, word.end_ms) = (moved(word.start_ms), moved(word.end_ms));
            }
            line
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STARTS: [u64; 12] = [20, 24, 29, 32, 45, 48, 53, 57, 70, 76, 79, 85];

    fn lyrics(starts: &[u64]) -> Vec<LyricLine> {
        let mut lines: Vec<LyricLine> = Vec::new();
        for (i, start) in starts.iter().enumerate() {
            let mut add = |ms: u64, text: &str| {
                lines.push(LyricLine {
                    start_ms: ms,
                    text: text.into(),
                    words: Vec::new(),
                })
            };
            add(start * 1000, "paper boats");
            if starts.get(i + 1).is_none_or(|next| next - start > 8) {
                add(start * 1000 + 3000, "");
            }
        }
        lines
    }

    /// Sings each line for a little over 2 seconds, `late` seconds late.
    fn listen(
        heard: &mut Heard,
        starts: &[u64],
        late: u64,
        versions: &[Vec<LyricLine>],
    ) -> Option<Place> {
        let sings = |at: u64| {
            let line = |s: &&u64| (0..23).contains(&(at as i64 - ((*s + late) * 10) as i64));
            starts.iter().any(|s| line(&s))
        };
        let levels: Vec<f32> = (0..(late + 90) * 10)
            .map(|at| {
                if sings(at) {
                    -20.0 - (at % 3) as f32
                } else {
                    -60.0
                }
            })
            .collect();
        let mut found = None;
        for (i, piece) in levels.chunks(50).enumerate() {
            heard.add(i as u64 * 5000, piece);
            found = found.or(heard.place(versions, true));
        }
        found
    }

    #[test]
    fn right_lyrics_stay() {
        let versions = [lyrics(&STARTS)];
        assert_eq!(listen(&mut Heard::default(), &STARTS, 0, &versions), None);
        assert_eq!(listen(&mut Heard::default(), &[], 0, &versions), None);
    }

    #[test]
    fn a_scene_before_the_music_moves_them() {
        let versions = [lyrics(&STARTS)];
        let place = listen(&mut Heard::default(), &STARTS, 23, &versions).unwrap();
        assert_eq!(place.version, 0);
        assert!(place.shift_ms.abs_diff(23_000) <= 300, "{place:?}");
        let moved = shifted(&versions[0], place.shift_ms);
        assert!(moved[0].start_ms.abs_diff(43_000) <= 300);
        assert_eq!(shifted(&versions[0], -22_000)[0].start_ms, 2000);
    }

    #[test]
    fn finds_the_version_that_is_sung() {
        let other: Vec<u64> = STARTS
            .iter()
            .enumerate()
            .map(|(i, s)| s + 3 * i as u64)
            .collect();
        let versions = [lyrics(&other), lyrics(&STARTS)];
        let place = listen(&mut Heard::default(), &STARTS, 5, &versions).unwrap();
        assert_eq!(place.version, 1, "{place:?}");
        assert!(place.shift_ms.abs_diff(5000) <= 300, "{place:?}");
    }
}
