//! The two pitch lines to draw.

use serde::Serialize;

use crate::pitch::{HOP, RATE};

/// When, in seconds of the timeline, and the pitch in semitones, if anyone sings then.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Point(pub f32, pub Option<f32>);

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Melody {
    /// Forget earlier points: the timeline starts again.
    pub restart: bool,
    /// What is heard now, in seconds. Known while the microphone is on.
    pub now: Option<f64>,
    /// Forget what the original sings before this: it was skipped.
    pub cut: Option<f64>,
    pub original: Vec<Point>,
    /// For each point of the original, how many semitones away the voices above
    /// and below are, once the song's key is known.
    pub harmony: Vec<Option<(f32, f32)>>,
    pub singer: Vec<Point>,
    /// The singer after that, as a first guess that the next event replaces.
    pub soon: Vec<Point>,
}

/// Turns frames into points, without the jumps that last a moment: clicks,
/// breaths, hard consonants and mistaken octaves.
pub struct Line {
    /// Each point is the middle one of this many frames on each side of it.
    side: usize,
    made: usize,
    recent: Vec<Option<f32>>,
}

impl Line {
    pub fn new(side: usize) -> Self {
        Self {
            side,
            made: 0,
            recent: Vec::new(),
        }
    }

    pub fn push(&mut self, start: i64, pitches: impl Iterator<Item = Option<f32>>) -> Vec<Point> {
        let around = 2 * self.side + 1;
        self.recent.extend(pitches);
        let mut points = Vec::new();
        for part in self.recent.windows(around) {
            let mut near: Vec<f32> = part.iter().flatten().copied().collect();
            near.sort_unstable_by(f32::total_cmp);
            let pitch = (near.len() > self.side).then(|| near[near.len() / 2]);
            let frame = self.made + self.side;
            let at = (start + (frame * HOP) as i64) as f64 / RATE as f64;
            points.push(Point(at as f32, pitch));
            self.made += 1;
        }
        self.recent.drain(..points.len());
        points
    }

    /// What will follow what `push` returned, if these are the next pitches.
    pub fn guess(&self, start: i64, pitches: impl Iterator<Item = Option<f32>>) -> Vec<Point> {
        let all: Vec<Option<f32>> = self.recent.iter().copied().chain(pitches).collect();
        (self.side..all.len())
            .map(|i| {
                let near = &all[i - self.side..(i + self.side + 1).min(all.len())];
                let mut sung: Vec<f32> = near.iter().flatten().copied().collect();
                sung.sort_unstable_by(f32::total_cmp);
                let pitch = (sung.len() * 2 > near.len()).then(|| sung[sung.len() / 2]);
                let at = (start + ((self.made + i) * HOP) as i64) as f64 / RATE as f64;
                Point(at as f32, pitch)
            })
            .collect()
    }
}
