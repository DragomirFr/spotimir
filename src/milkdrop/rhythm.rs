//! Makes MilkDrop follow the song's beat.
//!
//! A preset only knows how loud the lows, the middle and the highs are
//! against how loud they usually are, and in most songs that hardly moves.
//! Here Pulse's tracker finds the beat, and MilkDrop gets three things of it:
//! sound in which each kick and snare stands out, a pulse for the picture
//! (`lens`), and the moment a bar begins, for changing presets.

use std::time::{Duration, Instant};

use super::Cue;
use super::shm::Ring;
use crate::pulse::beat::{Jolt, Moment, Tracker};

/// How strongly to follow the beat, as the setting has it.
pub const OFF: u32 = 0;
pub const WILD: u32 = 3;

/// Sound that stops for this long has been paused.
const QUIET: Duration = Duration::from_millis(400);

/// What the app asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wish {
    /// [`OFF`], 1 for gently, 2 for strongly, or [`WILD`].
    pub strength: u32,
    /// How many samples the speakers are behind the newest in the ring.
    pub lag: u32,
}

impl Default for Wish {
    fn default() -> Self {
        Self {
            strength: WILD,
            lag: super::LAG as u32,
        }
    }
}

pub struct Rhythm {
    tracker: Tracker,
    /// Up to where the tracker has heard the ring, which is ahead of what
    /// the picture gets.
    cursor: u64,
    last: Instant,
    sounded: Option<Instant>,
    moment: Moment,
    /// How loud the lows of each side are, for lifting only them.
    lows: [f32; 2],
    /// The gains the last sample was given, so that they never jump.
    gains: [f32; 2],
}

impl Rhythm {
    pub fn new() -> Self {
        Self {
            tracker: Tracker::default(),
            cursor: 0,
            last: Instant::now(),
            sounded: None,
            moment: Moment::default(),
            lows: [0.0; 2],
            gains: [1.0, 0.0],
        }
    }

    /// Listens on, and says what there is to change a preset on.
    pub fn listen(&mut self, ring: &Ring, lag: usize) -> Cue {
        let now = Instant::now();
        let heard = ring.since(&mut self.cursor, 0);
        let mono: Vec<f32> = heard.iter().map(|[l, r]| (l + r) * 0.5).collect();
        let seconds = now.saturating_duration_since(self.last).as_secs_f32();
        self.last = now;
        if !mono.is_empty() {
            self.sounded = Some(now);
        }
        let playing = self
            .sounded
            .is_some_and(|at| now.saturating_duration_since(at) < QUIET);
        self.follow(&mono, seconds, lag, playing)
    }

    fn follow(&mut self, mono: &[f32], seconds: f32, lag: usize, playing: bool) -> Cue {
        self.tracker.hear(mono);
        let before = self.moment;
        self.moment = self.tracker.advance(seconds, lag, playing);
        Cue {
            steady: playing && self.moment.sure > 0.35,
            bar: self.moment.bar < before.bar - 0.5,
            drop: self.moment.drop > before.drop + 0.3,
        }
    }

    /// Lifts the sound on each hit and lowers it between them.
    pub fn shape(&mut self, frames: &mut [[f32; 2]], strength: u32) {
        let much = much(strength);
        let pulse = self.moment.pulse();
        // Quieter between the beats, as a preset only sees the difference.
        let whole = 1.0 + much * (1.2 * pulse + 0.6 * self.moment.snare - 0.36);
        let wanted = [whole, much * 1.6 * pulse];
        let from = self.gains;
        let count = frames.len().max(1) as f32;
        for (index, frame) in frames.iter_mut().enumerate() {
            let way = (index + 1) as f32 / count;
            let [whole, low] = [0, 1].map(|part| from[part] + (wanted[part] - from[part]) * way);
            for (sample, kept) in frame.iter_mut().zip(&mut self.lows) {
                // Under about 180 Hz.
                *kept += (*sample - *kept) * 0.025;
                *sample = *sample * whole + *kept * low;
            }
        }
        if !frames.is_empty() {
            self.gains = wanted;
        }
    }

    /// How the picture is thrown about at this moment.
    pub fn jolt(&self, strength: u32) -> Jolt {
        if strength == OFF {
            return Jolt::default();
        }
        self.moment.jolt(much(strength))
    }
}

fn much(strength: u32) -> f32 {
    [0.0, 0.5, 1.0, 1.8][strength.min(WILD) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pulse::beat::{RATE, drums};

    /// Plays drums at 120 to it, sixty frames a second.
    fn play(seconds: f64, mut see: impl FnMut(&mut Rhythm, f64, &[f32], Cue)) {
        let sound = drums(120.0, seconds);
        let mut rhythm = Rhythm::new();
        let frame = (RATE / 60.0) as usize;
        for (index, chunk) in sound.chunks(frame).enumerate() {
            let cue = rhythm.follow(chunk, 1.0 / 60.0, 0, true);
            see(&mut rhythm, (index as f64 + 1.0) / 60.0, chunk, cue);
        }
    }

    #[test]
    fn the_picture_and_the_sound_jump_on_the_beat_and_rest_between() {
        let (mut on, mut off) = (Vec::new(), Vec::new());
        play(14.0, |rhythm, time, chunk, _| {
            let mut sound: Vec<[f32; 2]> = chunk.iter().map(|_| [0.1, 0.1]).collect();
            rhythm.shape(&mut sound, WILD);
            let jolt = rhythm.jolt(WILD);
            if time < 7.0 {
                return;
            }
            let last = sound.last().unwrap()[0];
            let beat = (time * 2.0).fract();
            if (0.06..0.2).contains(&beat) {
                on.push((jolt.punch, jolt.glow, last));
            } else if beat > 0.75 {
                off.push((jolt.punch, jolt.glow, last));
            }
        });
        let mean = |list: &[(f32, f32, f32)], part: fn(&(f32, f32, f32)) -> f32| {
            list.iter().map(part).sum::<f32>() / list.len() as f32
        };
        assert!(mean(&on, |now| now.0) > 0.05, "it jumps");
        assert!(mean(&on, |now| now.0) > 2.5 * mean(&off, |now| now.0));
        assert!(mean(&on, |now| now.1) > 0.4 + mean(&off, |now| now.1));
        assert!(mean(&on, |now| now.2) > 2.5 * mean(&off, |now| now.2));
    }

    #[test]
    fn bars_are_told_once_every_four_beats() {
        let mut bars = Vec::new();
        play(20.0, |_, time, _, cue| {
            if time > 8.0 && cue.bar {
                assert!(cue.steady, "a tempo this plain is sure");
                bars.push(time);
            }
        });
        assert!((5..=7).contains(&bars.len()), "{bars:?}");
        for pair in bars.windows(2) {
            assert!((pair[1] - pair[0] - 2.0).abs() < 0.1, "{bars:?}");
        }
    }

    #[test]
    fn switched_off_nothing_is_changed() {
        play(6.0, |rhythm, _, chunk, _| {
            let sound: Vec<[f32; 2]> = chunk.iter().map(|sample| [*sample, -*sample]).collect();
            let mut shaped = sound.clone();
            rhythm.shape(&mut shaped, OFF);
            assert_eq!(shaped, sound);
            assert_eq!(rhythm.jolt(OFF), Jolt::default());
        });
    }

    #[test]
    fn silence_is_left_dark_and_still() {
        let mut rhythm = Rhythm::new();
        for _ in 0..300 {
            rhythm.follow(&[0.0; 735], 1.0 / 60.0, 0, true);
        }
        let jolt = rhythm.jolt(WILD);
        assert!(jolt.punch.abs() < 0.001 && jolt.glow.abs() < 0.001, "{jolt:?}");
    }
}
