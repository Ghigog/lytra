//! Turns sung notes into hints and a score.

use serde::Serialize;

use crate::harmony::{Key, Voice};

/// Frames that someone may be late throughout, by the way sound takes to and
/// from a headphone and their own reaction. About half a second.
pub const REACH: usize = 32;
/// Frames that a single note may be early or late on top of that.
pub const SLACK: usize = 8;

/// Semitones off that still count in full, and from which nothing counts. Half
/// a semitone is what people begin to hear as wrong.
const FULL: f32 = 0.25;
const NONE: f32 = 1.1;
/// Up to here it is the same note.
const SAME: f32 = 0.5;
/// A melody that has nothing to do with the song still gets about this share of
/// the points by chance, and a very good singer this.
const CHANCE: f32 = 0.15;
const BEST: f32 = 0.96;
/// Singing this share of the notes counts as the whole song. Nobody sings every
/// ad-lib, and echo cancelling swallows some notes.
const WHOLE: f32 = 0.8;
/// Singing along for this share of the time gets the whole score, less gets less.
/// Low, as over loud speakers a good part of a voice is not heard.
const JOINED: f32 = 0.6;
/// Seconds of singing that a score needs.
const ENOUGH: f32 = 6.0;
/// What each phrase sung as a second voice adds to the score, and the most they add.
const BONUS: u8 = 3;
const MOST: u8 = 15;
/// A phrase is a second voice if this share of it is within `NEAR` semitones of
/// one. It needs a few different notes, as anything fits a single one.
const HELD: f32 = 0.75;
const NEAR: f32 = 0.7;
const FEWEST: usize = 4;
const DIFFERENT: usize = 3;
/// How many phrases before it a short phrase may need for that.
const PHRASES: usize = 3;

/// A note of the original and what was heard around it.
pub struct Sung {
    pub start: usize,
    pub end: usize,
    pub pitch: f32,
    /// How many semitones above that the singer's own voice goes, in a harmony.
    pub shift: f32,
    /// The first note of a phrase.
    pub first: bool,
    /// The first note of a phrase that was sung as a harmony.
    pub harmony: bool,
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
    /// A second voice, which adds to the score.
    Harmony,
    /// The same, but harmonies already added all they can.
    MoreHarmony,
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
    /// What harmonies added to the score.
    pub harmony: u8,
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
            .map(|p| fold(p - self.pitch - self.shift))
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
            .map(|s| s.away(SLACK + late).filter(|a| a.abs() < SAME).count())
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

fn bonus(sung: &[Sung]) -> u8 {
    let phrases = sung.iter().filter(|s| s.harmony).count();
    phrases.min((MOST / BONUS).into()) as u8 * BONUS
}

/// Whether the notes since `from` were sung as a second voice. If so, they are
/// compared with that from now on. Short phrases are judged with those before.
fn harmony(sung: &mut [Sung], from: usize, key: &Key) -> bool {
    let varied = |notes: &[Sung]| {
        let mut pitches: Vec<i32> = notes.iter().map(|s| s.pitch.round() as i32).collect();
        pitches.sort_unstable();
        pitches.dedup();
        notes.len() >= FEWEST && pitches.len() >= DIFFERENT
    };
    let mut start = from;
    for _ in 0..PHRASES {
        if start == 0 || varied(&sung[start..]) {
            break;
        }
        start = (0..start).rev().find(|&i| sung[i].first).unwrap_or(0);
    }
    if !varied(&sung[start..]) {
        return false;
    }
    let before: Vec<f32> = sung[start..].iter().map(|s| s.shift).collect();
    let recent = sung.len().saturating_sub(40).min(start);
    for voice in [Voice::Above, Voice::Below] {
        for note in &mut sung[start..] {
            note.shift = key.interval(note.pitch, voice);
        }
        let late = lateness(&sung[recent..]);
        let held = |notes: &[Sung]| {
            let near = |n: &&Sung| n.off(late).is_some_and(|off| off.abs() < NEAR);
            let near: usize = notes.iter().filter(near).map(Sung::length).sum();
            let all: usize = notes.iter().map(Sung::length).sum();
            near as f32 >= all as f32 * HELD
        };
        if held(&sung[start..]) && held(&sung[from..]) {
            sung[from].harmony = true;
            return true;
        }
    }
    for (note, shift) in sung[start..].iter_mut().zip(before) {
        note.shift = shift;
    }
    false
}

pub fn rate(sung_notes: &[Sung]) -> Option<Rating> {
    let (points, share) = compare(sung_notes, lateness(sung_notes));
    let frames: usize = sung_notes.iter().map(Sung::length).sum();
    let seconds = share * frames as f32 * crate::pitch::HOP as f32 / crate::pitch::RATE as f32;
    if seconds < ENOUGH {
        return None;
    }
    let pitch = ((points - CHANCE) / (BEST - CHANCE)).clamp(0.0, 1.0);
    let sung = (share / WHOLE).min(1.0);
    let harmony = bonus(sung_notes);
    Some(Rating {
        // A few good notes in a whole song are no performance. Only the time in
        // which the original sings counts, so an instrumental part costs nothing.
        score: (percent(pitch * (share / JOINED).min(1.0)) + harmony).min(100),
        pitch: percent(pitch),
        sung: percent(sung),
        harmony,
    })
}

/// What the notes of a phrase were compared with, for the log: how late they were
/// taken to be, and for each how many semitones off it was with and without
/// regard to the octave.
pub fn describe(sung: &[Sung], from: usize) -> String {
    let late = lateness(&sung[sung.len().saturating_sub(40)..]);
    let phrase = &sung[from..];
    let (points, share) = compare(phrase, late);
    let ms = late * crate::pitch::HOP * 1000 / crate::pitch::RATE;
    let mut text = format!(
        "{:.0}% of the points, {:.0}% heard, {ms} ms late, semitones off:",
        points * 100.0,
        share * 100.0
    );
    for note in phrase {
        let part = &note.heard[SLACK + late..][..note.length()];
        let mut away: Vec<f32> = part.iter().filter(|p| !p.is_nan()).copied().collect();
        text += &match note.off(late) {
            Some(off) if !away.is_empty() => {
                format!(" {off:+.1} ({:+.0})", median(&mut away) - note.pitch)
            }
            Some(off) => format!(" {off:+.1}"),
            None => " -".into(),
        };
    }
    text
}

/// How the notes since `from` went.
pub fn hint(sung: &mut [Sung], from: usize, key: Option<&Key>) -> Option<Hint> {
    sung[from].first = true;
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
    if let Some(key) = key {
        let before = bonus(sung);
        if harmony(sung, from, key) {
            let more = bonus(sung) > before;
            return Some(if more {
                Hint::Harmony
            } else {
                Hint::MoreHarmony
            });
        }
    }
    let phrase = &sung[from..];
    let offs: Vec<f32> = phrase.iter().filter_map(|s| s.off(late)).collect();
    // Further away than this, higher and lower mean nothing: another octave is as near.
    let side = |test: fn(f32) -> bool| offs.iter().filter(|o| o.abs() < 4.0 && test(**o)).count();
    let (low, high) = (side(|o| o < -SAME), side(|o| o > SAME));
    Some(if low * 10 >= offs.len() * 6 {
        Hint::Low
    } else if high * 10 >= offs.len() * 6 {
        Hint::High
    } else {
        Hint::OffTune
    })
}
