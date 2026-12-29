//! How much of the singing the drawn line shows: `lines <folder>...`, each with
//! recordings as for `score`: voice, played, and what a microphone hears.
//! Prints for each recording and microphone level the percentage of the time
//! that singing shows at the right pitch, and that a line shows without singing.
use std::sync::Arc;

use lytra_score::pitch::{Detector, PitchStream, HOP, RATE};
use lytra_score::Scorer;

/// Seconds of each recording to use.
const LENGTH: usize = 12;

fn read(path: String) -> Vec<f32> {
    let bytes = std::fs::read(&path).expect(&path);
    let all: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    all[..all.len().min(LENGTH * RATE)].to_vec()
}

fn main() {
    for folder in std::env::args().skip(1) {
        let (voice, played) = (
            read(format!("{folder}/voice")),
            read(format!("{folder}/played")),
        );
        let clean = read(format!("{folder}/hp_good"));
        let truth: Vec<_> = PitchStream::new(Arc::new(Detector::default()))
            .push(&clean)
            .into_iter()
            .map(|f| (f.confidence > 0.5).then_some(f.pitch))
            .collect();
        for name in [
            "original",
            "hp_good",
            "s10_good",
            "s0_good",
            "hp_silent",
            "s10_silent",
            "s0_silent",
        ] {
            let original = name == "original";
            let heard = if original {
                voice.clone()
            } else {
                read(format!("{folder}/{name}"))
            };
            print!("{folder} {name}");
            for level_db in [-10.0, -30.0] {
                let gain = 10f32.powf(level_db / 20.0);
                let mut seed = 1u32;
                let heard: Vec<f32> = heard
                    .iter()
                    .map(|v| {
                        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        // The noise of the room, about 35 dB below a voice.
                        (v + (seed as f32 / u32::MAX as f32 - 0.5) * 0.003) * gain
                    })
                    .collect();
                let mut scorer = Scorer::default();
                let mut points = Vec::new();
                const PIECE: usize = 28_800;
                for at in (0..voice.len()).step_by(PIECE) {
                    let end = (at + PIECE).min(voice.len());
                    scorer.original(at as i64, &voice[at..end], &played[at..end]);
                    for from in (at..end.min(heard.len())).step_by(1600) {
                        let to = (from + 1600).min(end).min(heard.len());
                        scorer.microphone(from as i64, &heard[from..to], 0);
                        let melody = scorer.melody();
                        points.extend(if original {
                            melody.original
                        } else {
                            melody.singer
                        });
                    }
                }
                let (mut sung, mut right, mut quiet, mut extra) = (0, 0, 0, 0);
                for point in points {
                    let frame = (point.0 * RATE as f32 / HOP as f32).round() as usize;
                    match truth.get(frame) {
                        Some(Some(pitch)) if !name.ends_with("silent") => {
                            sung += 1;
                            let off = |p: f32| (p - pitch + 6.0).rem_euclid(12.0) - 6.0;
                            right += usize::from(point.1.is_some_and(|p| off(p).abs() < 1.0));
                        }
                        Some(_) => {
                            quiet += 1;
                            extra += usize::from(point.1.is_some());
                        }
                        None => {}
                    }
                }
                let share = |part: usize, whole: usize| 100 * part / whole.max(1);
                print!(
                    "\t{level_db}: {:3} / {:3}",
                    share(right, sung),
                    share(extra, quiet)
                );
            }
            println!();
        }
    }
}
