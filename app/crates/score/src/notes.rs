//! Splits the original singer's pitch into notes.
//!
//! The method of `segment_notes` in SwiftF0 by Lars Nieradzik (MIT): choose the
//! notes and gaps with the smallest total cost, where a note costs `HOLD`, plus
//! how far each frame is from the note's pitch, unvoiced or quiet.

use crate::pitch::Frame;

/// A new pitch a semitone away becomes a note of its own after this many frames, 80 ms.
const HOLD: f32 = 5.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// Frames, the end not included.
    pub start: usize,
    pub end: usize,
    pub pitch: f32,
    pub loudness_db: f32,
}

pub fn split(frames: &[Frame]) -> Vec<Note> {
    let n = frames.len();
    let loudest = |range: std::ops::Range<usize>| {
        frames[range]
            .iter()
            .map(|f| f.loudness_db)
            .fold(f32::MIN, f32::max)
    };
    let mut pitches: Vec<i32> = frames
        .iter()
        .filter(|f| f.confidence > 0.3)
        .map(|f| (f.pitch * 20.0).round() as i32)
        .collect();
    pitches.sort_unstable();
    pitches.dedup();

    // For each pitch, the smallest cost so far of being inside a note there.
    let mut inside = vec![(f32::INFINITY, 0); pitches.len()];
    let mut best = 0.0;
    let mut back: Vec<(usize, Option<usize>)> = vec![(0, None)];
    for (t, frame) in frames.iter().enumerate() {
        let sure = frame.confidence.clamp(0.01, 0.99);
        let near = loudest(t.saturating_sub(4)..t + 1).min(loudest(t..(t + 5).min(n)));
        let quiet = (near - frame.loudness_db - 3.0).max(0.0);
        let every = quiet - (sure / (1.0 - sure)).ln();
        let open = best + HOLD;
        let mut lowest = (best, None);
        for (j, (cost, start)) in inside.iter_mut().enumerate() {
            if open < *cost {
                (*cost, *start) = (open, t);
            }
            let away = (frame.pitch - pitches[j] as f32 / 20.0).abs().min(2.0);
            *cost += every + frame.confidence * away;
            if *cost < lowest.0 {
                lowest = (*cost, Some(j));
            }
        }
        best = lowest.0;
        back.push(match lowest.1 {
            Some(j) => (inside[j].1, Some(j)),
            None => (t, None),
        });
    }

    let mut notes = Vec::new();
    let mut end = n;
    while end > 0 {
        let (start, pitch) = back[end];
        if let Some(j) = pitch {
            let loudness: f32 = frames[start..end].iter().map(|f| f.loudness_db).sum();
            notes.push(Note {
                start,
                end,
                pitch: pitches[j] as f32 / 20.0,
                loudness_db: loudness / (end - start) as f32,
            });
        }
        end = start;
    }
    notes.reverse();
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_at_changes_and_gaps_but_not_at_vibrato() {
        let mut frames = Vec::new();
        let mut sing = |pitch: f32, confidence: f32, count: usize| {
            frames.extend((0..count).map(|i| Frame {
                pitch: pitch + 0.3 * (i as f32 * 0.6).sin(),
                confidence,
                loudness_db: -20.0,
            }));
        };
        sing(60.0, 0.95, 30);
        sing(62.0, 0.95, 30);
        sing(50.0, 0.05, 10);
        sing(62.0, 0.95, 20);
        let notes = split(&frames);
        let found: Vec<_> = notes.iter().map(|n| (n.start, n.end)).collect();
        assert_eq!(found, [(0, 30), (30, 60), (70, 90)]);
        assert!((notes[0].pitch - 60.0).abs() < 0.2);
        assert!((notes[1].pitch - 62.0).abs() < 0.2);
    }
}
