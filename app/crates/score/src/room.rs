//! Tells a voice from everything else that the microphone hears: the room, and
//! the music out of the speakers or headphones. Learns both while listening.

use std::collections::VecDeque;

/// Steps on each side that are looked at together, 110 ms in all.
const SIDE: usize = 5;
const WINDOW: usize = 2 * SIDE + 1;
/// The room is as loud as the quietest moment of this many steps.
const ROOM: usize = 800;
/// It is never taken to be louder than this, as someone may sing without a pause.
const LOUDEST_ROOM_DB: f32 = -50.0;
/// Below this nothing was recorded at all.
const NOTHING_DB: f32 = -90.0;
/// How much louder than the room a voice is.
const ABOVE_ROOM_DB: f32 = 4.0;
/// Sound still rings in the room for this many steps.
const RINGING: usize = 30;
/// How loud the music arrives at the microphone is looked at every so many
/// steps, and known from the quietest of the last looks: then nobody sang.
const LOOK: usize = 10;
const LOOKS: usize = 300;
const QUIETEST: f32 = 0.05;
/// A voice makes it louder than that. By little if the speakers are loud.
const ABOVE_MUSIC_DB: f32 = 0.0;
/// With this much, the music does not disturb.
const CLEAR_DB: f32 = 20.0;
/// The canceller takes away more than this only where there is no voice.
const LEFT_DB: f32 = -10.0;

/// Powers during one step or more.
#[derive(Debug, Clone, Copy, Default)]
struct Power {
    heard: f32,
    /// What the canceller left of it.
    left: f32,
    played: f32,
}

#[derive(Default)]
pub struct Room {
    steps: VecDeque<Power>,
    /// How many steps came before those.
    forgotten: usize,
    looks: VecDeque<Power>,
    /// How much of the played music is heard, and how much the canceller leaves.
    music: Power,
}

fn power(sound: &[f32]) -> f32 {
    sound.iter().map(|v| v * v).sum::<f32>() / sound.len() as f32
}

fn db(ratio: f32) -> f32 {
    10.0 * ratio.max(1e-14).log10()
}

impl Room {
    /// Takes in the next step. `gain` is what the microphone's sound was amplified by.
    pub fn listen(&mut self, played: &[f32], heard: &[f32], left: &[f32], gain: f32) {
        self.steps.push_back(Power {
            heard: power(heard) / (gain * gain),
            left: power(left) / (gain * gain),
            played: power(played),
        });
        while self.steps.len() > 2 * ROOM {
            self.steps.pop_front();
            self.forgotten += 1;
        }
        if (self.forgotten + self.steps.len()).is_multiple_of(LOOK) {
            self.look();
        }
    }

    fn newest(&self) -> usize {
        self.steps.len().saturating_sub(SIDE + 1)
    }

    fn look(&mut self) {
        let at = self.newest();
        let around = self.around(at);
        // Not while it only rings.
        let end = (at + SIDE + 1).min(self.steps.len());
        let playing = self.steps.range(at.saturating_sub(SIDE).min(end)..end);
        let playing = playing.map(|step| step.played).sum::<f32>() / WINDOW as f32;
        let steady = db(playing) > db(around.played) - 6.0;
        if steady && db(playing) > -50.0 && db(around.heard) > NOTHING_DB {
            self.looks.push_back(Power {
                heard: around.heard / around.played,
                left: around.left / around.played,
                played: 1.0,
            });
        }
        if self.looks.len() > LOOKS {
            self.looks.pop_front();
        }
        let quietest = |of: fn(&Power) -> f32| {
            let mut all: Vec<f32> = self.looks.iter().map(of).collect();
            all.sort_unstable_by(f32::total_cmp);
            all.get((all.len() as f32 * QUIETEST) as usize)
                .copied()
                .unwrap_or(0.0)
        };
        if self.looks.len() >= 5 {
            self.music = Power {
                heard: quietest(|p| p.heard),
                left: quietest(|p| p.left),
                played: 1.0,
            };
        }
    }

    /// What is known around a step. What was played is the loudest that may still ring.
    fn around(&self, at: usize) -> Power {
        let end = (at + SIDE + 1).min(self.steps.len());
        let mut sum = Power::default();
        for step in self.steps.range(at.saturating_sub(SIDE).min(end)..end) {
            sum.heard += step.heard / WINDOW as f32;
            sum.left += step.left / WINDOW as f32;
        }
        let rings = self.steps.range(at.saturating_sub(RINGING).min(end)..end);
        sum.played = rings.map(|step| step.played).fold(0.0, f32::max);
        sum
    }

    /// Whether the newest sound is so much louder than the music in it that the
    /// canceller could only do harm.
    pub fn is_clear(&self) -> bool {
        let now = self.around(self.newest());
        db(now.heard) > db(self.music.heard * now.played) + CLEAR_DB
    }

    /// Whether someone sings or speaks during a step, counted from the first.
    pub fn has_voice(&self, step: usize) -> bool {
        let Some(at) = step.checked_sub(self.forgotten) else {
            return false;
        };
        let now = self.around(at);
        let room = (at.saturating_sub(ROOM)..=at + SIDE)
            .step_by(SIDE)
            .map(|at| db(self.around(at).heard))
            .filter(|&db| db > NOTHING_DB)
            .fold(LOUDEST_ROOM_DB, f32::min);
        db(now.heard) > room + ABOVE_ROOM_DB
            && db(now.left) > db(now.heard) + LEFT_DB
            && (db(now.heard) > db(self.music.heard * now.played) + ABOVE_MUSIC_DB
                || db(now.left) > db(self.music.left * now.played) + ABOVE_MUSIC_DB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::STEP;

    /// Noise of the given loudness.
    fn sound(db: f32, seed: &mut u32) -> [f32; STEP] {
        std::array::from_fn(|_| {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (*seed as f32 / u32::MAX as f32 - 0.5) * 12f32.sqrt() * 10f32.powf(db / 20.0)
        })
    }

    /// Someone sings during the last second of each four. Returns for how much
    /// of that time, and of the rest, there was a voice.
    fn listen(voice: f32, music: f32, room: f32) -> (usize, usize) {
        let mut seed = 1;
        let mut state = Room::default();
        let (mut right, mut wrong) = (0, 0);
        for step in 0..2000 {
            let sings = step % 400 >= 300;
            let played = sound(-20.0, &mut seed);
            let (own, noise) = (sound(voice, &mut seed), sound(room, &mut seed));
            let with = |music: f32| -> [f32; STEP] {
                std::array::from_fn(|i| {
                    let own = if sings { own[i] } else { 0.0 };
                    own + noise[i] + played[i] * 10f32.powf((music + 20.0) / 20.0)
                })
            };
            // The canceller leaves a little of the music.
            state.listen(&played, &with(music), &with(music - 20.0), 1.0);
            if step > 400 && (10..90).contains(&(step % 100)) {
                let found = usize::from(state.has_voice(step - SIDE));
                *(if sings { &mut right } else { &mut wrong }) += found;
            }
        }
        (right * 100 / 320, wrong * 100 / 960)
    }

    #[test]
    fn hears_a_voice_and_not_the_room_or_the_music() {
        for (voice, music, room) in [
            (-35.0, -90.0, -65.0),
            (-45.0, -90.0, -65.0),
            (-35.0, -55.0, -65.0),
            (-35.0, -45.0, -70.0),
            (-35.0, -35.0, -70.0),
        ] {
            let (right, wrong) = listen(voice, music, room);
            assert!(right > 95 && wrong < 3, "{voice} {music}: {right} {wrong}");
        }
    }
}
