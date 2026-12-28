//! Turns sung notes into hints and a score.

use serde::Serialize;

/// Frames that someone may be late throughout, by the way sound takes to and
/// from a headphone and their own reaction. About half a second.
pub const REACH: usize = 32;
/// Frames that a single note may be early or late on top of that.
pub const SLACK: usize = 8;

/// Semitones off that still count in full, and from which nothing counts.
const FULL: f32 = 0.5;
const NONE: f32 = 1.5;
/// A melody that has nothing to do with the song still gets about this share of
/// the points by chance, and a very good singer this.
const CHANCE: f32 = 0.2;
const BEST: f32 = 0.92;
/// Singing this share of the notes counts as the whole song. Nobody sings every
/// ad-lib, and echo cancelling swallows some notes.
const WHOLE: f32 = 0.8;
/// Seconds of singing that a score needs.
const ENOUGH: f32 = 6.0;

/// A note of the original and what was heard around it.
pub struct Sung {
    pub start: usize,
    pub end: usize,
    pub pitch: f32,
    pub song_ms: u64,
    /// Pitches from `SLACK` before the note to `REACH + SLACK` after it.
    pub heard: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Hint {
    SpotOn,
    Nice,
    Low,
    High,
    OffTune,
    /// Nobody sang.
    Quiet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rating {
    /// From 0 to 100, as are the others.
    pub score: u8,
    /// How well the sung notes matched.
    pub pitch: u8,
    /// How much of the song was sung.
    pub sung: u8,
}

/// The distance to the nearest octave of a note, from -6 to 6.
fn fold(semitones: f32) -> f32 {
    (semitones + 6.0).rem_euclid(12.0) - 6.0
}

fn median(values: &mut [f32]) -> f32 {
    values.sort_unstable_by(f32::total_cmp);
    values[values.len() / 2]
}

impl Sung {
    fn length(&self) -> usize {
        self.end - self.start
    }

    fn away(&self, from: usize) -> impl Iterator<Item = f32> + '_ {
        self.heard[from..from + self.length()]
            .iter()
            .filter(|p| !p.is_nan())
            .map(|p| fold(p - self.pitch))
    }

    /// How many semitones off, singing `late` frames late. `None` if it was not sung.
    fn off(&self, late: usize) -> Option<f32> {
        let mut best: Option<f32> = None;
        for from in (late..=late + 2 * SLACK).step_by(2) {
            let mut away: Vec<f32> = self.away(from).collect();
            if away.len() < 3.max(self.length() * 3 / 10) {
                continue;
            }
            // Turned so that the values do not lie on both ends of the octave.
            let (mut x, mut y) = (0.0, 0.0);
            for v in &away {
                let (sin, cos) = (v * std::f32::consts::PI / 6.0).sin_cos();
                (x, y) = (x + cos, y + sin);
            }
            let middle = y.atan2(x) * 6.0 / std::f32::consts::PI;
            away.iter_mut().for_each(|v| *v = fold(*v - middle));
            let off = fold(median(&mut away) + middle);
            if best.is_none_or(|b| off.abs() < b.abs()) {
                best = Some(off);
            }
        }
        best
    }
}

/// The lateness, in frames, with which most of the notes match.
fn lateness(sung: &[Sung]) -> usize {
    let matches = |late: usize| -> usize {
        sung.iter()
            .map(|s| s.away(SLACK + late).filter(|a| a.abs() < FULL).count())
            .sum()
    };
    (0..=REACH)
        .step_by(2)
        .map(|late| (matches(late), late))
        .max_by_key(|&(count, late)| (count, REACH - late))
        .map_or(0, |(_, late)| late)
}

fn points(off: f32) -> f32 {
    ((NONE - off.abs()) / (NONE - FULL)).clamp(0.0, 1.0)
}

/// Points for the notes that were sung, and the share that was, by length.
fn compare(sung: &[Sung], late: usize) -> (f32, f32) {
    let (mut all, mut tried, mut got) = (0.0, 0.0, 0.0);
    for note in sung {
        let length = note.length() as f32;
        all += length;
        if let Some(off) = note.off(late) {
            tried += length;
            got += length * points(off);
        }
    }
    (got / f32::max(tried, 1.0), tried / f32::max(all, 1.0))
}

fn percent(share: f32) -> u8 {
    (share.clamp(0.0, 1.0) * 100.0).round() as u8
}

pub fn rate(sung: &[Sung]) -> Option<Rating> {
    let (points, share) = compare(sung, lateness(sung));
    let frames: usize = sung.iter().map(Sung::length).sum();
    let seconds = share * frames as f32 * crate::pitch::HOP as f32 / crate::pitch::RATE as f32;
    if seconds < ENOUGH {
        return None;
    }
    let pitch = ((points - CHANCE) / (BEST - CHANCE)).clamp(0.0, 1.0);
    let sung = (share / WHOLE).min(1.0);
    Some(Rating {
        score: percent(pitch * sung),
        pitch: percent(pitch),
        sung: percent(sung),
    })
}

/// How the notes since `from` went.
pub fn hint(sung: &[Sung], from: usize) -> Option<Hint> {
    let late = lateness(&sung[sung.len().saturating_sub(40)..]);
    let phrase = &sung[from..];
    let (points, share) = compare(phrase, late);
    if share < 0.25 {
        return Some(Hint::Quiet);
    }
    if points >= 0.85 {
        return Some(Hint::SpotOn);
    }
    if points >= 0.6 {
        return Some(Hint::Nice);
    }
    let offs: Vec<f32> = phrase.iter().filter_map(|s| s.off(late)).collect();
    // Further away than this, higher and lower mean nothing: another octave is as near.
    let side = |test: fn(f32) -> bool| offs.iter().filter(|o| o.abs() < 4.0 && test(**o)).count();
    let (low, high) = (side(|o| o < -FULL), side(|o| o > FULL));
    Some(if low * 10 >= offs.len() * 6 {
        Hint::Low
    } else if high * 10 >= offs.len() * 6 {
        Hint::High
    } else {
        Hint::OffTune
    })
}
