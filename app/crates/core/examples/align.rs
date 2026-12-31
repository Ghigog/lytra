//! Tries how well lyrics are lined up with singing. For each `<song>.levels` in a
//! folder (decibels, one for each tenth of a second) and `<song>.lrc` (right for
//! it), the lyrics are moved, and this tells when that is noticed.
//! `model/fit.py` makes such files.

use std::fs;

use lytra_core::align::{shifted, Heard};
use lytra_core::lrc;

fn main() {
    let folder = std::env::args().nth(1).expect("a folder");
    let mut names: Vec<_> = fs::read_dir(&folder)
        .expect("a readable folder")
        .filter_map(|f| {
            f.ok()?
                .path()
                .to_str()?
                .strip_suffix(".levels")
                .map(String::from)
        })
        .collect();
    names.sort();
    for name in &names {
        let text = fs::read_to_string(format!("{name}.levels")).expect("levels");
        let levels: Vec<f32> = text.lines().filter_map(|v| v.parse().ok()).collect();
        let lines = lrc::parse(&fs::read_to_string(format!("{name}.lrc")).expect("lyrics"));
        print!("{:32.32}", name.rsplit('/').next().unwrap_or(name));
        for (from, wrong_by) in [(0, 0), (0, 23_000), (0, -30_000), (600, 0), (600, 23_000)] {
            let mut heard = Heard::default();
            let mut shown = shifted(&lines, wrong_by);
            let mut moves = Vec::new();
            for at in (from..levels.len()).step_by(54) {
                let piece = &levels[at..levels.len().min(at + 54)];
                heard.add(at as u64 * 100, piece);
                // Lines from before the song are lost, but the service has them.
                let versions = [shown.clone(), shifted(&lines, wrong_by.max(0))];
                if let Some(place) = heard.place(&versions, true) {
                    shown = shifted(&versions[place.version], place.shift_ms);
                    let last = (shown.last(), lines.last());
                    let off = last.0.map_or(0, |l| l.start_ms) as i64
                        - last.1.map_or(0, |l| l.start_ms) as i64;
                    moves.push(format!(
                        "{}s:{:+.1}",
                        (at + 54 - from) / 10,
                        off as f64 / 1000.0
                    ));
                }
            }
            print!(" | {:20}", moves.join(" "));
        }
        println!();
    }
}
