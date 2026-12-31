//! Finds the pitch of a single voice with SwiftF0 by Lars Nieradzik (MIT),
//! <https://github.com/lars76/swift-f0>. The network is small enough to
//! compute here directly, without a machine learning library.

use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

pub const RATE: usize = 16_000;
/// Samples from one frame to the next, 16 ms.
pub const HOP: usize = 256;
/// Frames whose result changes when what comes before or after them is missing.
const LEFT: usize = 11;
const RIGHT: usize = 10;
/// Frames that one run returns, and frames that it looks at. Fewer show the
/// singer's pitch sooner, more take less work.
const NEW: usize = 11;
const FRAMES: usize = LEFT + NEW + RIGHT;

const BANDS: usize = 128;
const STEPS: usize = 95;
const WINDOWS: [usize; 3] = [1024, 2048, 512];
/// The network answers at random where there is no sound at all.
const SILENCE: f32 = 1e-4;
/// The network misses quiet voices, so it gets all sound as loud as this. It
/// follows the loudest part of the last seconds, falling this much per second.
const LOUD: f32 = 0.1;
const FALL_DB: f32 = 6.0;
/// Sound that is quieter than this stays quiet: it is noise.
const NOISE: f32 = 1e-3;

/// What was sung during 16 ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// In semitones, where 69 is the A at 440 Hz.
    pub pitch: f32,
    /// From 0 to 1. A voice is there from 0.5.
    pub confidence: f32,
    pub loudness_db: f32,
}

struct Filter {
    bin: usize,
    band: usize,
    weight: f32,
}

struct Conv {
    outputs: usize,
    inputs: usize,
    /// Height is across pitch, width across time.
    height: usize,
    width: usize,
    dilation: usize,
    weights: Vec<f32>,
    bias: Vec<f32>,
}

/// `channels` maps of `height` rows of `FRAMES` values.
struct Maps {
    height: usize,
    data: Vec<f32>,
}

impl Maps {
    fn row(&self, channel: usize, y: usize) -> &[f32] {
        let at = (channel * self.height + y) * FRAMES;
        &self.data[at..at + FRAMES]
    }

    fn relu(mut self) -> Self {
        self.data.iter_mut().for_each(|v| *v = v.max(0.0));
        self
    }

    fn plus(mut self, other: &Maps) -> Self {
        self.data
            .iter_mut()
            .zip(&other.data)
            .for_each(|(a, b)| *a += b);
        self
    }
}

impl Conv {
    /// Rows outside the input count as zero. `top` of them come before it.
    fn run(&self, input: &Maps, top: usize, height: usize) -> Maps {
        let mut data = vec![0.0; self.outputs * height * FRAMES];
        for (o, plane) in data.chunks_exact_mut(height * FRAMES).enumerate() {
            plane.fill(self.bias[o]);
            for i in 0..self.inputs {
                for ky in 0..self.height {
                    let at = ((o * self.inputs + i) * self.height + ky) * self.width;
                    let kernel = &self.weights[at..at + self.width];
                    for (y, out) in plane.as_chunks_mut::<FRAMES>().0.iter_mut().enumerate() {
                        let from = y + ky * self.dilation;
                        if from < top || from - top >= input.height {
                            continue;
                        }
                        let row = input.row(i, from - top);
                        if let &[before, here, after] = kernel {
                            // Nothing is known outside the row, so its ends are done apart.
                            out[0] += here * row[0] + after * row[1];
                            for (o, v) in out[1..].iter_mut().zip(row.windows(3)) {
                                *o += before * v[0] + here * v[1] + after * v[2];
                            }
                            out[FRAMES - 1] += before * row[FRAMES - 2] + here * row[FRAMES - 1];
                        } else {
                            let weight = kernel[0];
                            out.iter_mut().zip(row).for_each(|(o, v)| *o += weight * v);
                        }
                    }
                }
            }
        }
        Maps { height, data }
    }

    fn same(&self, input: &Maps) -> Maps {
        self.run(input, (self.height - 1) * self.dilation / 2, input.height)
    }
}

struct Spectrum {
    size: usize,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    filters: Vec<Filter>,
}

/// The network. Costly to make, so share it.
pub struct Detector {
    spectra: Vec<Spectrum>,
    convs: Vec<Conv>,
    log_pitch: Vec<f32>,
}

impl Default for Detector {
    fn default() -> Self {
        let bytes = include_bytes!("../model/swift-f0.bin");
        let mut values = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b));
        let mut take = |count: usize| values.by_ref().take(count).collect::<Vec<_>>();

        let mut planner = FftPlanner::new();
        let spectra = WINDOWS
            .map(|size| {
                let count = take(1)[0] as usize;
                let places = take(count);
                let filters = places
                    .into_iter()
                    .zip(take(count))
                    .map(|(at, weight)| Filter {
                        bin: at as usize / BANDS,
                        band: at as usize % BANDS,
                        weight,
                    })
                    .collect();
                let turn = std::f32::consts::TAU / size as f32;
                Spectrum {
                    size,
                    fft: planner.plan_fft_forward(size),
                    window: (0..size)
                        .map(|i| 0.5 - 0.5 * (turn * i as f32).cos())
                        .collect(),
                    filters,
                }
            })
            .into();
        // Outputs, inputs, height, width, dilation.
        let convs = [
            [12, 3, 3, 3, 1],
            [12, 12, 7, 3, 1],
            [12, 12, 7, 3, 1],
            [12, 12, 7, 1, 17],
            [12, 12, 7, 1, 17],
            [12, 12, 5, 1, 27],
            [12, 12, 5, 1, 27],
            [12, 12, 3, 1, 40],
            [12, 12, 3, 1, 40],
            [12, 12, 3, 1, 48],
            [12, 12, 3, 1, 48],
            [12, 12, 7, 3, 2],
            [12, 12, 7, 3, 2],
            [4, 12, 3, 3, 1],
            [4, 4, 5, 1, 1],
            [1, 4, 1, 1, 1],
            [16, 5, 1, 3, 1],
            [1, 16, 1, 1, 1],
        ]
        .map(|[outputs, inputs, height, width, dilation]| Conv {
            outputs,
            inputs,
            height,
            width,
            dilation,
            weights: take(outputs * inputs * height * width),
            bias: take(outputs),
        })
        .into();
        let log_pitch = take(STEPS);
        assert!(
            log_pitch.len() == STEPS && take(1).is_empty(),
            "wrong model file"
        );
        Self {
            spectra,
            convs,
            log_pitch,
        }
    }
}

impl Detector {
    /// `audio` starts 1024 samples before the first frame and ends as long after the last.
    fn features(&self, audio: &[f32]) -> Maps {
        let mut data = vec![0.0; self.spectra.len() * BANDS * FRAMES];
        for (spectrum, plane) in self
            .spectra
            .iter()
            .zip(data.as_chunks_mut::<{ BANDS * FRAMES }>().0)
        {
            for t in 0..FRAMES {
                let start = 1024 + t * HOP - spectrum.size / 2;
                let mut bins: Vec<_> = audio[start..start + spectrum.size]
                    .iter()
                    .zip(&spectrum.window)
                    .map(|(v, w)| Complex32::new(v * w, 0.0))
                    .collect();
                spectrum.fft.process(&mut bins);
                for f in &spectrum.filters {
                    plane[f.band * FRAMES + t] += bins[f.bin].norm() * f.weight;
                }
            }
            plane.iter_mut().for_each(|v| *v = (*v + 1e-8).ln());
        }
        Maps {
            height: BANDS,
            data,
        }
    }

    /// The pitch in semitones and the confidence of each frame.
    fn run(&self, audio: &[f32]) -> [(f32, f32); FRAMES] {
        let c = &self.convs;
        let features = self.features(audio);
        let mut x = c[0].same(&features).relu();
        for [first, second] in c[1..13].as_chunks().0 {
            x = second.same(&first.same(&x).relu()).plus(&x).relu();
        }
        // The lowest 95 or so of the bands hold the pitch steps.
        x = c[13].run(&x, 1, STEPS).relu();
        let steps = c[15].same(&x);

        // Whether there is a voice, from the strongest answer and the loudness.
        let y = c[14].same(&x);
        let mut summary = Maps {
            height: 1,
            data: vec![0.0; 5 * FRAMES],
        };
        for t in 0..FRAMES {
            for channel in 0..4 {
                summary.data[channel * FRAMES + t] = (0..STEPS)
                    .map(|s| y.row(channel, s)[t])
                    .fold(f32::MIN, f32::max);
            }
            let total: f32 = features.data.iter().skip(t).step_by(FRAMES).sum();
            summary.data[4 * FRAMES + t] = total / (3 * BANDS) as f32;
        }
        let voiced = c[17].same(&c[16].same(&summary).relu());

        std::array::from_fn(|t| {
            let value = |s: usize| steps.row(0, s)[t];
            let best = (0..STEPS).fold(0, |a, b| if value(b) > value(a) { b } else { a });
            // Between the steps, by the weight of the best one and its neighbours.
            let near = best.saturating_sub(1)..(best + 2).min(STEPS);
            let (mut sum, mut total) = (0.0, 0.0);
            for s in near {
                let weight = (value(s) - value(best)).exp();
                sum += weight * self.log_pitch[s];
                total += weight;
            }
            let semitones = 69.0 + 12.0 / std::f32::consts::LN_2 * (sum / total - 440f32.ln());
            (semitones, 1.0 / (1.0 + (-voiced.row(0, 0)[t]).exp()))
        })
    }
}

/// Finds the pitch in sound that arrives in pieces. Frame `n` is about the sound
/// around sample `n * HOP`, and comes once the 176 ms after it are known.
pub struct PitchStream {
    detector: Arc<Detector>,
    /// Starts 1024 samples before frame `next - LEFT`, and `BEFORE` before that.
    waiting: Vec<f32>,
    /// How loud the loud parts lately were (their root mean square).
    loud: f32,
}

/// What `latest` needs besides, so that the newest frame is the last of a run.
const BEFORE: usize = FRAMES * HOP;
const NEEDED: usize = 2048 + (FRAMES - 1) * HOP;

impl PitchStream {
    pub fn new(detector: Arc<Detector>) -> Self {
        Self {
            detector,
            waiting: vec![0.0; BEFORE + 1024 + LEFT * HOP],
            loud: LOUD,
        }
    }

    /// The frames of one run, and how loud its loudest part is.
    fn run(&self, sound: &[f32], loud: impl Fn(f32) -> f32) -> (Vec<Frame>, f32) {
        let loudest = sound
            .chunks(HOP)
            .map(|part| part.iter().map(|v| v * v).sum::<f32>() / part.len() as f32)
            .fold(0.0, f32::max)
            .sqrt();
        let silent = sound.iter().all(|v| v.abs() < SILENCE);
        let loud = if silent { self.loud } else { loud(loudest) };
        let found = if silent {
            [(0.0, 0.0); FRAMES]
        } else {
            let even: Vec<f32> = sound.iter().map(|v| v * LOUD / loud).collect();
            self.detector.run(&even)
        };
        let frames = found.iter().enumerate().map(|(t, &(pitch, confidence))| {
            let around = &sound[1024 + t * HOP - HOP..1024 + t * HOP + HOP];
            let silent = around[HOP..].iter().all(|v| v.abs() < SILENCE);
            let power = around.iter().map(|v| v * v).sum::<f32>() / around.len() as f32;
            Frame {
                pitch,
                confidence: if silent { 0.0 } else { confidence },
                loudness_db: 10.0 * power.max(1e-14).log10(),
            }
        });
        (frames.collect(), loud)
    }

    pub fn push(&mut self, sound: &[f32]) -> Vec<Frame> {
        self.waiting.extend_from_slice(sound);
        let mut frames = Vec::new();
        while self.waiting.len() >= BEFORE + NEEDED {
            let fall = FALL_DB / 20.0 * (NEW * HOP) as f32 / RATE as f32;
            let least = (self.loud * 10f32.powf(-fall)).max(NOISE);
            let sound = &self.waiting[BEFORE..BEFORE + NEEDED];
            let (found, loud) = self.run(sound, |loudest| loudest.max(least));
            self.loud = loud;
            frames.extend(&found[LEFT..LEFT + NEW]);
            self.waiting.drain(..NEW * HOP);
        }
        frames
    }

    /// The frames after those that `push` returned, up to 64 ms ago. They are a
    /// first guess, as what comes after them is not known yet.
    pub fn latest(&self) -> Vec<Frame> {
        let known = self.waiting.len() - BEFORE;
        let count = (known.saturating_sub(2048) / HOP + 1).saturating_sub(LEFT);
        if known < 2048 || count == 0 {
            return Vec::new();
        }
        let end = BEFORE + 2048 + (LEFT + count - 1) * HOP;
        let (mut found, _) = self.run(&self.waiting[end - NEEDED..end], |loudest| {
            loudest.max(self.loud)
        });
        found.split_off(FRAMES - count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, seconds: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize)
            .map(|i| {
                let phase = std::f32::consts::TAU * hz * i as f32 / RATE as f32;
                (1..5)
                    .map(|h| 0.2 / h as f32 * (phase * h as f32).sin())
                    .sum()
            })
            .collect()
    }

    #[test]
    fn finds_the_pitch_of_a_tone() {
        for (hz, semitones) in [(110.0, 45.0), (261.63, 60.0), (880.0, 81.0)] {
            let mut stream = PitchStream::new(Arc::default());
            let frames: Vec<_> = tone(hz, 1.0)
                .chunks(1000)
                .flat_map(|piece| stream.push(piece))
                .collect();
            assert!(frames.len() > 40, "{}", frames.len());
            for frame in &frames[5..] {
                assert!((frame.pitch - semitones).abs() < 0.2, "{hz}: {frame:?}");
                assert!(frame.confidence > 0.5, "{hz}: {frame:?}");
            }
        }
    }

    #[test]
    fn the_latest_frames_follow_the_others() {
        let mut stream = PitchStream::new(Arc::default());
        let mut count = 0;
        for piece in tone(220.0, 1.0).chunks(1600) {
            count += stream.push(piece).len();
        }
        let latest = stream.latest();
        // The last frame needs the 64 ms after it.
        assert_eq!(count + latest.len(), (RATE - 1024) / HOP + 1);
        // The very last one is the least sure.
        let right = |f: &Frame| (f.pitch - 57.0).abs() < 0.3 && f.confidence > 0.5;
        assert!(latest[..latest.len() - 1].iter().all(right));
        assert!(PitchStream::new(Arc::default()).latest().is_empty());
    }

    #[test]
    fn hears_no_voice_in_silence() {
        let mut stream = PitchStream::new(Arc::default());
        let frames = stream.push(&vec![0.0; RATE]);
        assert!(frames.iter().all(|f| f.confidence == 0.0));
    }
}
