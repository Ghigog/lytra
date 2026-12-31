//! Compares someone singing along with the original singer.
//!
//! Everything is on one timeline, counted in samples at 16 kHz: the sound as it
//! is heard after vocal removal. The voice that was removed is the melody to
//! follow. It arrives a little before the moment it would have been heard.

mod harmony;
mod melody;
mod notes;
pub mod pitch;
mod rating;
mod room;

use std::collections::VecDeque;
use std::sync::Arc;

use sonora::config::EchoCanceller;
use sonora::{AudioProcessing, Config, StreamConfig};
use sonora_aec3::config::EchoCanceller3Config;

use harmony::{Intervals, Key};
use melody::Line;
pub use melody::{Melody, Point};
use notes::Note;
use pitch::{Detector, Frame, PitchStream, HOP, RATE};
pub use rating::{Hint, Rating};
use rating::{Sung, REACH, SLACK};
use room::Room;

/// Notes shorter than this are ornaments that nobody can be expected to hit.
const SHORTEST: usize = 8;
/// The voice is split into notes once it has been quiet for this many frames, or at the latest after `LONGEST`.
const BREATH: usize = 10;
const LONGEST: usize = 500;
/// Sound that is this much quieter than the loud parts is what the vocal remover left over, or a backing voice.
const FAINT_DB: f32 = 35.0;
/// How sure it must be that somebody begins to sing, and goes on with the same note.
const BEGINS: f32 = 0.5;
const GOES_ON: f32 = 0.3;
/// Semitones from the middle of a person's own voice beyond which it is no voice:
/// an "s" can look like a note three octaves up. Known from this many of the
/// last frames, about 15 seconds of singing, once there are a few.
const OWN_RANGE: f32 = 17.0;
/// The notes that people sing at all, from C2 to D6.
const SUNG: std::ops::RangeInclusive<f32> = 36.0..=86.0;
const OWN_FRAMES: usize = 940;
const OWN_LEAST: usize = 90;
/// Echo cancelling works in steps of 10 ms.
const STEP: usize = RATE / 100;
/// How fast the sound changes between with and without the canceller, per sample.
const BLEND: f32 = 0.005;
/// The canceller only finds an echo that comes after the sound. The two devices'
/// times are not exact, so it hears what was played this many samples early.
const LEAD: i64 = 6 * STEP as i64;
/// Larger jumps in the microphone's timeline start everything again.
const JUMP: i64 = RATE as i64;

/// Sound that arrives in pieces with a position. Fills small holes and drops overlaps.
#[derive(Default)]
struct Track {
    /// Position of the first sample, and of the next one expected.
    range: Option<(i64, i64)>,
}

impl Track {
    /// What to append, or `None` if the piece does not continue this track.
    fn fit(&mut self, at: i64, sound: &[f32]) -> Option<Vec<f32>> {
        let (_, end) = self.range.get_or_insert((at, at));
        let gap = at - *end;
        if gap.abs() >= JUMP {
            return None;
        }
        // The two sound devices' clocks differ a little; that is not a gap.
        let mut piece = Vec::with_capacity(sound.len());
        if gap > STEP as i64 {
            piece.resize(gap as usize, 0.0);
            piece.extend_from_slice(sound);
        } else if gap < -(STEP as i64) {
            piece.extend(sound.iter().skip(-gap as usize));
        } else {
            piece.extend_from_slice(sound);
        }
        *end += piece.len() as i64;
        Some(piece)
    }

    fn start(&self) -> i64 {
        self.range.map_or(0, |(start, _)| start)
    }
}

/// The original singer.
struct Original {
    track: Track,
    stream: PitchStream,
    /// Not yet split into notes. The first is frame `first` of the track.
    frames: Vec<Frame>,
    first: usize,
    /// How loud recent singing was.
    loudness: VecDeque<f32>,
    line: Line,
    /// Start, pitch and length of the song's notes, for finding its key.
    notes: Vec<(usize, f32, usize)>,
    key: Option<Key>,
    intervals: Intervals,
}

/// The person at the microphone.
struct Singer {
    track: Track,
    /// Microphones are far quieter than music. This only ever goes down, when
    /// something is too loud, as the canceller has to learn each change.
    gain: f32,
    stream: PitchStream,
    canceller: AudioProcessing,
    /// How much of the microphone's sound goes around the canceller, between 0
    /// and 1. The canceller takes a voice that follows the song for an echo of
    /// it, so it is only for when the speakers can be heard next to the voice.
    clear: f32,
    /// Frames with a voice since the song began, and how many of them were clear.
    voiced: (usize, usize),
    room: Room,
    /// Less than one `STEP`.
    waiting: Vec<f32>,
    /// Pitch of each frame, not a number where nobody sings.
    frames: Vec<f32>,
    /// The last pitches, also those too far from the others.
    own: VecDeque<f32>,
    line: Line,
}

pub struct Scorer {
    detector: Arc<Detector>,
    original: Original,
    singer: Singer,
    /// What Lytra played, for removing it from the microphone's sound.
    played: Track,
    played_sound: VecDeque<f32>,
    /// Notes that nobody can have finished singing yet.
    ahead: VecDeque<Note>,
    sung: Vec<Sung>,
    /// Of `sung`, how many had their hint.
    hinted: usize,
    /// How the last phrase was judged.
    phrase: String,
    /// When the song has words, in its milliseconds, if that is known.
    parts: Option<Vec<(u64, u64)>>,
    melody: Melody,
    /// Anything the original sang before this sample is not heard.
    cut: i64,
}

/// Whether the middle of the note is in one of the parts.
fn within(parts: Option<&[(u64, u64)]>, note: &Sung) -> bool {
    let half = ((note.end - note.start) * HOP / 2 * 1000 / RATE) as u64;
    let at = note.song_ms + half;
    parts.is_none_or(|parts| parts.iter().any(|&(from, to)| (from..to).contains(&at)))
}

impl Default for Scorer {
    fn default() -> Self {
        let detector = Arc::new(Detector::default());
        Self {
            original: Original::new(&detector),
            singer: Singer::new(&detector),
            detector,
            played: Track::default(),
            played_sound: VecDeque::new(),
            ahead: VecDeque::new(),
            sung: Vec::new(),
            hinted: 0,
            phrase: String::new(),
            parts: None,
            melody: Melody::default(),
            cut: i64::MIN,
        }
    }
}

impl Original {
    fn new(detector: &Arc<Detector>) -> Self {
        Self {
            track: Track::default(),
            stream: PitchStream::new(detector.clone()),
            frames: Vec::new(),
            first: 0,
            loudness: VecDeque::new(),
            line: Line::new(4),
            notes: Vec::new(),
            key: None,
            intervals: Intervals::default(),
        }
    }

    fn push(&mut self, sound: &[f32], shown: &mut Vec<Point>) -> Vec<Note> {
        let new = self.stream.push(sound);
        for frame in new.iter().filter(|f| f.confidence > 0.5) {
            self.loudness.push_back(frame.loudness_db);
        }
        while self.loudness.len() > 2000 {
            self.loudness.pop_front();
        }
        let faint = self.loud() - FAINT_DB;
        shown.extend(
            self.line.push(
                self.track.start(),
                new.iter()
                    .map(|f| (f.confidence > 0.4 && f.loudness_db > faint).then_some(f.pitch)),
            ),
        );
        self.frames.extend(new);

        // Up to the last pause for breath, so that no note is cut in two.
        let quiet = |f: &Frame| f.confidence < 0.3;
        let mut end = 0;
        let mut pause = 0;
        for (i, frame) in self.frames.iter().enumerate() {
            pause = if quiet(frame) { pause + 1 } else { 0 };
            if pause >= BREATH {
                end = i + 1;
            }
        }
        if self.frames.len() - end > LONGEST {
            end = self.frames.len();
        }
        let part: Vec<Frame> = self.frames.drain(..end).collect();
        let first = self.first;
        self.first += end;

        let faint = self.loud() - FAINT_DB;
        let notes: Vec<Note> = notes::split(&part)
            .into_iter()
            .filter(|n| n.end - n.start >= SHORTEST && n.loudness_db > faint)
            .map(|n| Note {
                start: n.start + first,
                end: n.end + first,
                ..n
            })
            .collect();
        if !notes.is_empty() {
            let new = notes.iter().map(|n| (n.start, n.pitch, n.end - n.start));
            self.notes.extend(new);
            self.find_key();
        }
        notes
    }

    fn find_key(&mut self) {
        let notes: Vec<_> = self.notes.iter().map(|n| (n.1, n.2)).collect();
        self.key = Key::of(&notes);
    }

    /// How loud the loud parts are.
    fn loud(&self) -> f32 {
        let mut sorted: Vec<f32> = self.loudness.iter().copied().collect();
        sorted.sort_unstable_by(f32::total_cmp);
        sorted.get(sorted.len() * 9 / 10).copied().unwrap_or(0.0)
    }
}

fn canceller(settings: EchoCanceller3Config) -> AudioProcessing {
    let config = Config {
        echo_canceller: Some(EchoCanceller::default()),
        ..Default::default()
    };
    let mono = StreamConfig::new(RATE as u32, 1);
    AudioProcessing::builder()
        .echo_canceller3_config(settings)
        .config(config)
        .capture_config(mono)
        .render_config(mono)
        .build()
}

/// Made for calls, the canceller rather loses some of the voice than lets any
/// echo through. Here a little echo does no harm, as finding the pitch copes
/// with it, but a lost voice does.
fn gentle() -> EchoCanceller3Config {
    let mut gentle = EchoCanceller3Config::default();
    gentle.ep_strength.default_gain = 0.1;
    // In blocks of 4 ms. Rooms ring for longer than the default allows for.
    gentle.filter.refined.length_blocks = 30;
    gentle.filter.coarse.length_blocks = 30;
    for tuning in [
        &mut gentle.suppressor.normal_tuning,
        &mut gentle.suppressor.nearend_tuning,
    ] {
        tuning.mask_lf.enr_transparent = 10.0;
        tuning.mask_lf.enr_suppress = 20.0;
        tuning.mask_hf.enr_transparent = 2.5;
        tuning.mask_hf.enr_suppress = 5.0;
    }
    gentle
}

/// Takes what the speakers played out of what the microphone heard.
fn cancel(canceller: &mut AudioProcessing, played: &[f32], heard: &[f32]) -> [f32; STEP] {
    let mut ignored = [0.0; STEP];
    let mut voice = [0.0; STEP];
    let done = canceller
        .process_render_f32(&[played], &mut [&mut ignored])
        .and_then(|_| canceller.process_capture_f32(&[heard], &mut [&mut voice]));
    if done.is_err() {
        voice.copy_from_slice(heard);
    }
    voice
}

impl Singer {
    fn new(detector: &Arc<Detector>) -> Self {
        Self {
            track: Track::default(),
            gain: 12.0,
            stream: PitchStream::new(detector.clone()),
            canceller: canceller(gentle()),
            clear: 1.0,
            voiced: (0, 0),
            room: Room::default(),
            waiting: Vec::new(),
            frames: Vec::new(),
            own: VecDeque::new(),
            line: Line::new(2),
        }
    }

    /// The middle of the person's voice, if known.
    fn middle(&self) -> Option<f32> {
        let mut all: Vec<f32> = self.own.iter().copied().collect();
        all.sort_unstable_by(f32::total_cmp);
        (all.len() >= OWN_LEAST).then(|| all[all.len() / 2])
    }

    /// Learns the person's voice from new frames, of which the first is number `first`.
    fn learn(&mut self, first: usize, frames: &[Frame]) {
        for (n, frame) in (first..).zip(frames) {
            if frame.confidence >= BEGINS
                && SUNG.contains(&frame.pitch)
                && self.room.has_voice(n * HOP / STEP)
            {
                self.own.push_back(frame.pitch);
            }
        }
        while self.own.len() > OWN_FRAMES {
            self.own.pop_front();
        }
    }

    /// What was sung in these frames, of which the first is number `first`.
    fn pitches(&self, first: usize, frames: &[Frame]) -> Vec<Option<f32>> {
        let last = first.checked_sub(1).and_then(|n| self.frames.get(n));
        let mut before = last.copied().filter(|p| !p.is_nan());
        let middle = self.middle();
        (first..)
            .zip(frames)
            .map(|(n, f)| {
                let goes_on = before.is_some_and(|p| (p - f.pitch).abs() < 1.5);
                let least = if goes_on { GOES_ON } else { BEGINS };
                let there = f.confidence >= least
                    && SUNG.contains(&f.pitch)
                    && middle.is_none_or(|m| (f.pitch - m).abs() <= OWN_RANGE)
                    && self.room.has_voice(n * HOP / STEP);
                before = there.then_some(f.pitch);
                before
            })
            .collect()
    }

    /// The voice, with as little changed as possible.
    fn voice(&mut self, played: &[f32], heard: &[f32]) -> [f32; STEP] {
        let left = cancel(&mut self.canceller, played, heard);
        self.room.listen(played, heard, &left, self.gain);
        let wanted = f32::from(u8::from(self.room.is_clear()));
        std::array::from_fn(|i| {
            self.clear += (wanted - self.clear) * BLEND;
            left[i] + self.clear * (heard[i] - left[i])
        })
    }
}

impl Scorer {
    /// The timeline starts again, as when the sound output changes. Keeps what was sung.
    pub fn restart(&mut self) {
        self.original = Original::new(&self.detector);
        self.singer = Singer::new(&self.detector);
        self.played = Track::default();
        self.played_sound.clear();
        self.ahead.clear();
        self.cut = i64::MIN;
        self.melody = Melody {
            restart: true,
            ..Melody::default()
        };
    }

    /// The person skipped, so nothing is heard for `seconds` from now.
    pub fn skip_ahead(&mut self, seconds: f64) {
        let Some((_, now)) = self.singer.track.range else {
            return;
        };
        self.cut = now + (seconds * RATE as f64) as i64;
        let start = self.original.track.start();
        let cut = self.cut;
        self.ahead
            .retain(|note| start + (note.start * HOP) as i64 >= cut);
        let coming = self.played.range.map_or(0, |r| r.1) - now;
        let coming = usize::try_from(coming).unwrap_or(0);
        self.played_sound
            .iter_mut()
            .rev()
            .take(coming)
            .for_each(|v| *v = 0.0);
        self.melody.original.clear();
        self.melody.harmony.clear();
        self.melody.cut = Some(cut as f64 / RATE as f64);
    }

    /// Only these parts of the song count, as start and end in milliseconds. The
    /// vocal remover also takes out speech and instruments that sound like a voice.
    pub fn only(&mut self, parts: Option<Vec<(u64, u64)>>) {
        self.parts = parts;
        let parts = self.parts.as_deref();
        let counts: Vec<bool> = self.sung.iter().map(|s| within(parts, s)).collect();
        let hinted = counts[..self.hinted.min(counts.len())].iter();
        self.hinted = hinted.filter(|c| **c).count();
        let mut counts = counts.into_iter();
        self.sung.retain(|_| counts.next().unwrap_or(true));
    }

    /// What to draw that was not returned before.
    pub fn melody(&mut self) -> Melody {
        std::mem::take(&mut self.melody)
    }

    /// The removed voice, and what will be heard instead of the original.
    pub fn original(&mut self, at: i64, voice: &[f32], played: &[f32]) {
        let skipped = usize::try_from(self.cut.saturating_sub(at)).unwrap_or(0);
        let mut played = played.to_vec();
        played.iter_mut().take(skipped).for_each(|v| *v = 0.0);
        let (Some(voice), Some(played)) = (
            self.original.track.fit(at, voice),
            self.played.fit(at, &played),
        ) else {
            self.restart();
            return self.original(at, voice, &played);
        };
        let mut shown = Vec::new();
        let notes = self.original.push(&voice, &mut shown);
        let start = self.original.track.start();
        let cut = self.cut;
        self.ahead.extend(
            notes
                .into_iter()
                .filter(|n| start + (n.start * HOP) as i64 >= cut),
        );
        let heard = |p: &Point| f64::from(p.0) * RATE as f64 >= cut as f64;
        let Original { key, intervals, .. } = &mut self.original;
        for p in shown {
            let p = Point(p.0, p.1.filter(|_| heard(&p)));
            self.melody.original.push(p);
            let voices = intervals.follow(key.as_ref(), p.1);
            self.melody.harmony.push(voices);
        }

        self.played_sound.extend(played);
        while self.played_sound.len() > 30 * RATE {
            self.played_sound.pop_front();
        }
    }

    /// What the microphone heard. `song_ms` is where the song is now. Returns a
    /// hint at the end of each phrase.
    pub fn microphone(&mut self, at: i64, sound: &[f32], song_ms: u64) -> Option<Hint> {
        let Some(piece) = self.singer.track.fit(at, sound) else {
            self.singer = Singer::new(&self.detector);
            return self.microphone(at, sound, song_ms);
        };
        let mut position =
            self.singer.track.range?.1 - (piece.len() + self.singer.waiting.len()) as i64;
        let peak = piece.iter().fold(0.0f32, |peak, v| peak.max(v.abs()));
        self.singer.gain = self.singer.gain.min(0.9 / peak.max(1e-6));
        let gain = self.singer.gain;
        self.singer.waiting.extend(piece.iter().map(|v| v * gain));
        let played_from = self.played.range.map_or(0, |r| r.1) - self.played_sound.len() as i64;
        let waiting = std::mem::take(&mut self.singer.waiting);
        let (steps, rest) = waiting.as_chunks::<STEP>();
        let mut voice = Vec::with_capacity(waiting.len());
        for heard in steps {
            let played: [f32; STEP] = std::array::from_fn(|i| {
                usize::try_from(position + LEAD + i as i64 - played_from)
                    .ok()
                    .and_then(|i| self.played_sound.get(i).copied())
                    .unwrap_or(0.0)
            });
            voice.extend(self.singer.voice(&played, heard));
            position += STEP as i64;
        }
        self.singer.waiting = rest.to_vec();
        let frames = self.singer.stream.push(&voice);
        let first = self.singer.frames.len();
        self.singer.learn(first, &frames);
        let pitches = self.singer.pitches(first, &frames);
        let voiced = pitches.iter().flatten().count();
        self.singer.voiced.0 += voiced;
        self.singer.voiced.1 += if self.singer.clear > 0.5 { voiced } else { 0 };
        self.melody.singer.extend(
            self.singer
                .line
                .push(self.singer.track.start(), pitches.iter().copied()),
        );
        self.melody.now = Some(self.singer.track.range?.1 as f64 / RATE as f64);
        self.singer
            .frames
            .extend(pitches.iter().map(|p| p.unwrap_or(f32::NAN)));
        let latest = self.singer.stream.latest();
        let latest = self.singer.pitches(self.singer.frames.len(), &latest);
        self.melody.soon = self
            .singer
            .line
            .guess(self.singer.track.start(), latest.into_iter());
        self.collect(song_ms);
        self.hint()
    }

    /// Takes the notes that everyone has had the time to sing.
    fn collect(&mut self, song_ms: u64) {
        // How many frames the singer's track is ahead of the original's.
        let offset = (self.singer.track.start() - self.original.track.start()) / HOP as i64;
        let known = self.singer.frames.len() as i64;
        while let Some(note) = self.ahead.front() {
            let start = note.start as i64 - offset - SLACK as i64;
            let end = note.end as i64 - offset + (REACH + SLACK) as i64;
            if end > known {
                break;
            }
            let note = self.ahead.pop_front().expect("just seen");
            if start < 0 {
                continue; // the microphone was off
            }
            let now = self.now();
            let ago = (now - (note.start * HOP) as i64).max(0) as u64 * 1000 / RATE as u64;
            let sung = Sung {
                start: note.start,
                end: note.end,
                pitch: note.pitch,
                shift: 0.0,
                first: false,
                harmony: false,
                song_ms: song_ms.saturating_sub(ago),
                heard: self.singer.frames[start as usize..end as usize].to_vec(),
            };
            if within(self.parts.as_deref(), &sung) {
                self.sung.push(sung);
            }
        }
    }

    fn hint(&mut self) -> Option<Hint> {
        let phrase = &self.sung[self.hinted.min(self.sung.len())..];
        let (first, last) = (phrase.first()?, phrase.last()?);
        // The next note is known, as the original is always ahead.
        let pause = self
            .ahead
            .front()
            .is_none_or(|next| next.start > last.end + 30);
        if !pause && last.end.saturating_sub(first.start) < 500 {
            return None;
        }
        let hint = rating::hint(&mut self.sung, self.hinted, self.original.key.as_ref());
        self.phrase = rating::describe(&self.sung, self.hinted);
        self.hinted = self.sung.len();
        hint
    }

    /// How the phrase of the last hint was judged, for the log.
    pub fn phrase(&self) -> &str {
        &self.phrase
    }

    /// How it goes so far. `None` until there is enough to say something.
    pub fn rating(&self) -> Option<Rating> {
        // With no note right and hardly a clear voice, it was loud speakers.
        let (voiced, clear) = self.singer.voiced;
        rating::rate(&self.sung).filter(|r| r.score >= 3 || clear * 2 > voiced)
    }

    /// The person went back in the song, so what they sang from there on will be sung again.
    pub fn back_to(&mut self, song_ms: u64) {
        self.sung.retain(|s| s.song_ms < song_ms);
        self.hinted = self.sung.len();
        self.skip();
    }

    /// Another song begins. Returns how this one went.
    pub fn finish(&mut self) -> Option<Rating> {
        let rating = self.rating();
        self.sung.clear();
        self.singer.voiced = (0, 0);
        self.hinted = 0;
        self.skip();
        // The next song has another key, and some of its notes are known already.
        let first = self.now() / HOP as i64;
        self.original.notes.retain(|n| n.0 as i64 >= first);
        self.original.find_key();
        rating
    }

    /// What is heard now, in samples of the original's track.
    fn now(&self) -> i64 {
        self.singer.track.range.map_or(0, |r| r.1) - self.original.track.start()
    }

    /// Forgets notes from before now that are not collected yet.
    fn skip(&mut self) {
        let now = self.now();
        while self
            .ahead
            .front()
            .is_some_and(|n| ((n.start * HOP) as i64) < now)
        {
            self.ahead.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TUNE: [f32; 8] = [57.0, 60.0, 62.0, 64.0, 60.0, 65.0, 62.0, 57.0];

    /// Sings the tune over and over: half a second a note, with a breath after every fourth.
    fn sing(seconds: usize, change: impl Fn(f32) -> f32) -> Vec<f32> {
        let note = RATE / 2;
        let mut phase = 0.0f32;
        (0..seconds * RATE)
            .map(|i| {
                let (n, at) = (i / note, i % note);
                if n % 5 == 4 {
                    return 0.0;
                }
                let pitch = change(TUNE[(n - n / 5) % 8]);
                phase = (phase + 440.0 * ((pitch - 69.0) / 12.0).exp2() / RATE as f32).fract();
                let fade = (at.min(note - at) as f32 / 400.0).min(1.0);
                (1..6)
                    .map(|h| (std::f32::consts::TAU * phase * h as f32).sin() / h as f32)
                    .sum::<f32>()
                    * 0.2
                    * fade
            })
            .collect()
    }

    /// Feeds both singers in the pieces that the app gets.
    fn run(scorer: &mut Scorer, original: &[f32], singer: &[f32]) -> Vec<Hint> {
        let quiet = vec![0.0; original.len()];
        let mut hints = Vec::new();
        for at in (0..original.len()).step_by(2 * RATE) {
            let end = (at + 2 * RATE).min(original.len());
            scorer.original(at as i64, &original[at..end], &quiet[at..end]);
            for from in (at..end).step_by(1603) {
                let to = (from + 1603).min(end);
                let song_ms = to as u64 / 16;
                hints.extend(scorer.microphone(from as i64, &singer[from..to], song_ms));
            }
        }
        hints
    }

    fn score(singer: &[f32]) -> (Option<Rating>, Hint) {
        let mut scorer = Scorer::default();
        let hints = run(&mut scorer, &sing(30, |p| p), singer);
        (scorer.finish(), *hints.last().unwrap())
    }

    #[test]
    fn tells_good_from_bad() {
        let (rating, hint) = score(&sing(30, |p| p));
        assert!(rating.unwrap().score > 95, "{rating:?}");
        assert_eq!(hint, Hint::SpotOn);

        // An octave lower and a quarter of a second late is just as good.
        let mut late = vec![0.0; RATE / 4];
        late.extend(sing(30, |p| p - 12.0));
        let (rating, hint) = score(&late[..30 * RATE]);
        assert!(rating.unwrap().score > 95, "{rating:?}");
        assert_eq!(hint, Hint::SpotOn);

        let (rating, hint) = score(&sing(30, |p| p - 1.3));
        assert!(rating.unwrap().score < 40, "{rating:?}");
        assert_eq!(hint, Hint::Low);

        let (rating, hint) = score(&vec![0.0; 30 * RATE]);
        assert_eq!((rating, hint), (None, Hint::Quiet));
    }

    #[test]
    fn what_is_far_from_the_own_voice_is_not_sung() {
        let mut scorer = Scorer::default();
        // Three octaves up for a moment, as a hiss may look, and one octave up, as people sing.
        let mut singer = sing(20, |p| p - 12.0);
        singer[8 * RATE..9 * RATE].copy_from_slice(&sing(20, |p| p + 24.0)[8 * RATE..9 * RATE]);
        singer[12 * RATE..13 * RATE].copy_from_slice(&sing(20, |p| p)[12 * RATE..13 * RATE]);
        run(&mut scorer, &sing(20, |p| p), &singer);
        let line = scorer.melody().singer;
        let shown = |from: f32| {
            let part = line.iter().filter(|p| p.0 > from + 0.2 && p.0 < from + 0.8);
            part.filter(|p| p.1.is_some()).count()
        };
        assert_eq!(shown(8.0), 0);
        assert!(
            shown(7.0) > 12 && shown(12.0) > 12,
            "{} {}",
            shown(7.0),
            shown(12.0)
        );
    }

    #[test]
    fn says_how_a_phrase_was_judged() {
        let mut scorer = Scorer::default();
        run(&mut scorer, &sing(30, |p| p), &sing(30, |p| p - 12.0));
        let phrase = scorer.phrase();
        assert!(
            phrase.contains("0 ms late") && phrase.contains("(-12)"),
            "{phrase}"
        );
    }

    #[test]
    fn only_parts_with_words_count() {
        let mut scorer = Scorer::default();
        // Wrong in the first half, and right in the second.
        let mut singer = sing(30, |p| p + 1.3);
        singer.splice(15 * RATE.., sing(30, |p| p).split_off(15 * RATE));
        let original = sing(30, |p| p);
        run(&mut scorer, &original, &singer);
        let all = scorer.rating().unwrap();
        assert!((30..80).contains(&all.score), "{all:?}");
        scorer.only(Some(vec![(15_500, 60_000)]));
        assert!(scorer.rating().unwrap().score > 95, "{:?}", scorer.rating());
        assert!(scorer.hinted <= scorer.sung.len());

        let mut scorer = Scorer::default();
        scorer.only(Some(Vec::new()));
        assert_eq!(run(&mut scorer, &original, &original), []);
        assert_eq!(scorer.finish(), None);
    }

    #[test]
    fn a_few_right_notes_are_no_high_score() {
        let mut singer = sing(60, |p| p);
        singer[12 * RATE..].fill(0.0);
        let mut scorer = Scorer::default();
        run(&mut scorer, &sing(60, |p| p), &singer);
        let rating = scorer.rating().unwrap();
        assert!(rating.pitch > 90 && rating.score < 45, "{rating:?}");
    }

    #[test]
    fn rewards_harmonies() {
        // The tune is in A minor. A third above: C E F G E A F C.
        let above = |p: f32| match p as i32 {
            57 => 60.0,
            60 => 64.0,
            62 => 65.0,
            64 => 67.0,
            _ => 69.0,
        };
        let (rating, hint) = score(&sing(30, above));
        let rating = rating.unwrap();
        assert!(rating.score > 60 && rating.harmony >= 6, "{rating:?}");
        assert!(
            matches!(hint, Hint::Harmony | Hint::MoreHarmony),
            "{hint:?}"
        );
        // Off by the same amount all the time is not a harmony.
        let (rating, _) = score(&sing(30, |p| p + 2.4));
        assert_eq!(rating.unwrap().harmony, 0);

        let mut scorer = Scorer::default();
        run(&mut scorer, &sing(30, |p| p), &sing(30, |p| p));
        let melody = scorer.melody();
        assert_eq!(melody.original.len(), melody.harmony.len());
        assert!(melody.harmony.contains(&Some((3.0, -4.0))), "A to C and F");
    }

    #[test]
    fn shows_the_melody_before_it_is_heard() {
        let mut scorer = Scorer::default();
        let tune = sing(10, |p| p);
        let quiet = vec![0.0; tune.len()];
        scorer.original(-1600, &tune, &quiet);
        let ahead = scorer.melody();
        assert_eq!(ahead.now, None);
        let at = |points: &[Point], time: f32| {
            let near = |p: &&Point| (p.0 - time).abs() < 0.02;
            points.iter().find(near).unwrap().1
        };
        assert!((at(&ahead.original, 0.15).unwrap() - TUNE[0]).abs() < 0.2);
        assert!((at(&ahead.original, 9.2).unwrap() - TUNE[7]).abs() < 0.2);
        assert_eq!(at(&ahead.original, 2.15), None, "a breath");

        for at in (0..RATE * 13 / 10).step_by(1600) {
            scorer.microphone(at as i64, &tune[at..at + 1600], 0);
        }
        let sung = scorer.melody();
        assert!(sung.original.is_empty() && !sung.restart);
        assert_eq!(sung.now, Some(1.3));
        assert!((at(&sung.singer, 0.7).unwrap() - TUNE[1]).abs() < 0.2);
        assert!(sung.singer.last().unwrap().0 > 0.9);
        scorer.restart();
        assert!(scorer.melody().restart);
    }

    #[test]
    fn a_skipped_part_is_neither_shown_nor_missed() {
        let mut scorer = Scorer::default();
        let tune = sing(20, |p| p);
        let quiet = vec![0.0; tune.len()];
        scorer.original(0, &tune[..6 * RATE], &quiet[..6 * RATE]);
        scorer.microphone(0, &quiet[..RATE], 0);
        scorer.melody();
        scorer.skip_ahead(8.0); // so up to 9
        assert_eq!(scorer.melody().cut, Some(9.0));
        scorer.original(6 * RATE as i64, &tune[6 * RATE..], &quiet[6 * RATE..]);
        let melody = scorer.melody().original;
        let first = melody.iter().find(|p| p.1.is_some()).unwrap();
        assert!((8.9..9.2).contains(&first.0), "{first:?}");
        for at in (RATE..18 * RATE).step_by(1600) {
            scorer.microphone(at as i64, &tune[at..at + 1600], 0);
        }
        assert!(scorer.rating().unwrap().sung > 95);
    }

    #[test]
    fn going_back_replaces_what_was_sung() {
        let mut scorer = Scorer::default();
        run(&mut scorer, &sing(20, |p| p), &sing(20, |p| p - 1.4));
        let sung = scorer.sung.len();
        assert!(sung > 25, "{sung}");
        scorer.back_to(10_000);
        assert!((10..20).contains(&scorer.sung.len()));
        scorer.back_to(0);
        scorer.restart();
        run(&mut scorer, &sing(20, |p| p), &sing(20, |p| p));
        assert!(scorer.rating().unwrap().score > 95);
        scorer.finish();
        assert_eq!(scorer.rating(), None);
    }
}
