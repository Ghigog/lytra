//! Second voices that fit the song: a third above and below the melody, in the
//! song's key.

/// How often each note occurs in major and minor keys, from the first note of
/// the key on (Krumhansl and Kessler).
const MAJOR: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR: [f32; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];
const MAJOR_SCALE: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];
const MINOR_SCALE: [usize; 7] = [0, 2, 3, 5, 7, 8, 10];
/// Frames of singing that finding the key needs, about 6 seconds.
const ENOUGH: usize = 375;
/// How well the song has to fit the key, up to 1.
const SURE: f32 = 0.5;
/// Frames after which another note of the melody changes the interval.
const STEADY: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Voice {
    Above,
    Below,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    /// Which of the twelve notes belong to it.
    scale: [bool; 12],
    /// How far the song is from the usual tuning, in semitones.
    tuning: f32,
}

impl Key {
    /// Finds the key of notes given as pitch and length in frames.
    pub fn of(notes: &[(f32, usize)]) -> Option<Self> {
        if notes.iter().map(|n| n.1).sum::<usize>() < ENOUGH {
            return None;
        }
        let (mut x, mut y) = (0.0, 0.0);
        for &(pitch, length) in notes {
            let (sin, cos) = (pitch * std::f32::consts::TAU).sin_cos();
            (x, y) = (x + cos * length as f32, y + sin * length as f32);
        }
        let tuning = y.atan2(x) / std::f32::consts::TAU;
        let mut time = [0.0; 12];
        for &(pitch, length) in notes {
            time[(pitch - tuning).round().rem_euclid(12.0) as usize % 12] += length as f32;
        }
        let keys = [(MAJOR, MAJOR_SCALE), (MINOR, MINOR_SCALE)];
        let (fit, first, scale) = keys
            .iter()
            .flat_map(|(usual, scale)| (0..12).map(move |first| (usual, first, scale)))
            .map(|(usual, first, scale)| {
                let usual = std::array::from_fn(|i| usual[(i + 12 - first) % 12]);
                (likeness(&usual, &time), first, scale)
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))?;
        (fit > SURE).then(|| {
            let mut notes = [false; 12];
            scale.iter().for_each(|s| notes[(s + first) % 12] = true);
            Self {
                scale: notes,
                tuning,
            }
        })
    }

    /// How many semitones the second voice is from a note of the melody.
    pub fn interval(&self, pitch: f32, voice: Voice) -> f32 {
        let exact = pitch - self.tuning;
        let has = |note: i32| self.scale[note.rem_euclid(12) as usize];
        let mut note = exact.round() as i32;
        if !has(note) {
            // Between two notes of the key. Take the nearer one.
            let side = if exact > note as f32 { 1 } else { -1 };
            note += if has(note + side) { side } else { -side };
        }
        let step = match voice {
            Voice::Above => 1,
            Voice::Below => -1,
        };
        let mut other = note;
        for _ in 0..2 {
            other += step;
            while !has(other) {
                other += step;
            }
        }
        (other - note) as f32
    }
}

/// Correlation.
fn likeness(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let mean = |v: &[f32; 12]| v.iter().sum::<f32>() / 12.0;
    let (ma, mb) = (mean(a), mean(b));
    let sum = |f: &dyn Fn(usize) -> f32| (0..12).map(f).sum::<f32>();
    let together = sum(&|i| (a[i] - ma) * (b[i] - mb));
    let (va, vb) = (sum(&|i| (a[i] - ma).powi(2)), sum(&|i| (b[i] - mb).powi(2)));
    together / (va * vb).sqrt().max(1e-6)
}

/// Follows the melody's line with the intervals to both voices. They change with
/// the note, and not with each slide or tremble of the voice.
#[derive(Default)]
pub struct Intervals {
    now: Option<(f32, f32)>,
    next: Option<(f32, f32)>,
    since: usize,
}

impl Intervals {
    pub fn follow(&mut self, key: Option<&Key>, pitch: Option<f32>) -> Option<(f32, f32)> {
        let (Some(key), Some(pitch)) = (key, pitch) else {
            *self = Self::default();
            return None;
        };
        let wanted = Some((
            key.interval(pitch, Voice::Above),
            key.interval(pitch, Voice::Below),
        ));
        self.since = if wanted == self.next {
            self.since + 1
        } else {
            0
        };
        self.next = wanted;
        if self.now.is_none() || self.since >= STEADY {
            self.now = wanted;
        }
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_key_and_its_thirds() {
        // "Twinkle, twinkle" in D, a little sharp.
        let tune = [0, 0, 7, 7, 9, 9, 7, 5, 5, 4, 4, 2, 2, 0];
        let notes: Vec<_> = tune.iter().map(|n| (62.2 + *n as f32, 40)).collect();
        let key = Key::of(&notes).unwrap();
        assert!((key.tuning - 0.2).abs() < 0.01);
        assert_eq!(key.interval(62.2, Voice::Above), 4.0); // D to F sharp
        assert_eq!(key.interval(64.1, Voice::Above), 3.0); // E to G
        assert_eq!(key.interval(62.3, Voice::Below), -3.0); // D to B
        assert_eq!(key.interval(69.2, Voice::Below), -3.0); // A to F sharp
        assert_eq!(Key::of(&notes[..5]), None, "too little to go by");
    }

    #[test]
    fn a_slide_does_not_change_the_interval() {
        let notes: Vec<_> = MAJOR_SCALE.iter().map(|n| (60.0 + *n as f32, 80)).collect();
        let key = Key::of(&notes).unwrap();
        let mut intervals = Intervals::default();
        assert_eq!(intervals.follow(Some(&key), Some(60.0)), Some((4.0, -3.0)));
        assert_eq!(intervals.follow(Some(&key), Some(62.0)), Some((4.0, -3.0)));
        let later = (0..9).map(|_| intervals.follow(Some(&key), Some(62.0)));
        assert_eq!(later.last().unwrap(), Some((3.0, -3.0)));
        assert_eq!(intervals.follow(Some(&key), None), None);
    }
}
