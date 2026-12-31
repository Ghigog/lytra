//! Scores recordings: `score <voice> <played> <microphone>...`, all 16 kHz mono
//! 32-bit floats that start together. Feeds them as the app would.
use lytra_score::{Hint, Scorer};

fn read(path: &str) -> Vec<f32> {
    let bytes = std::fs::read(path).expect(path);
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    let (voice, played) = (read(&paths[0]), read(&paths[1]));
    for path in &paths[2..] {
        let heard = read(path);
        let start = std::time::Instant::now();
        let mut scorer = Scorer::default();
        let mut hints: Vec<Hint> = Vec::new();
        const PIECE: usize = 28_800; // as the vocal remover's
        for at in (0..voice.len()).step_by(PIECE) {
            let end = (at + PIECE).min(voice.len());
            scorer.original(at as i64, &voice[at..end], &played[at..end]);
            for from in (at..end.min(heard.len())).step_by(1600) {
                let to = (from + 1600).min(end).min(heard.len());
                hints.extend(scorer.microphone(from as i64, &heard[from..to], from as u64 / 16));
            }
        }
        let share = start.elapsed().as_secs_f64() / (voice.len() as f64 / 16_000.0);
        println!(
            "{path}\t{:?}\t{:.0}% of a core\t{hints:?}",
            scorer.rating(),
            share * 100.0
        );
    }
}
