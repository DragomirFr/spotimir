//! Finds the beat of what plays, so the picture can move with it.
//!
//! The sound reaches the tap about a fifth of a second before the speakers
//! play it. Everything here is worked out as it arrives and read back at the
//! moment being heard, so a kick shows as it sounds and not a little after.
//!
//! - Every [`HOP`] samples a spectrum says how strongly each part of the
//!   sound rises: the kick, the snare and the hats.
//! - The rises repeat at the tempo, which their autocorrelation finds.
//! - A comb over the last beats finds where in the beat we are, and a slow
//!   correction keeps the count on it through breaks and fills.

use std::collections::VecDeque;

use crate::vis::Fft;

pub const RATE: f64 = librespot_playback::SAMPLE_RATE as f64;
/// Samples between two looks at the sound: 11.6 ms.
pub const HOP: usize = 512;
const WINDOW: usize = 1024;
/// Looks a second.
const LOOKS: f64 = RATE / HOP as f64;
/// Bands of the spectrum kept for the picture, a fixed ratio apart.
pub const BANDS: usize = 64;
/// How many looks are remembered: twelve seconds.
const KEPT: usize = 1024;
/// How many of them the tempo is worked out from.
const TEMPO_LOOKS: usize = 768;
/// How many looks pass before the tempo is worked out again: half a second.
const TEMPO_EVERY: u64 = 43;
const SLOWEST: f64 = 72.0;
const FASTEST: f64 = 184.0;
/// How long before a rise shows in the spectrum the sound itself began, in
/// looks. Measured with clicks whose time is known.
const LATE: f64 = 1.1;

/// One look at the sound.
#[derive(Clone, Copy, Debug)]
struct Look {
    bands: [f32; BANDS],
    /// How strongly the lows, the middle and the highs rose.
    rises: [f32; 3],
    /// How loud each is, against how loud it has been.
    levels: [f32; 3],
    /// A kick, a snare or a hat began here, and how hard.
    hits: [f32; 3],
    /// The bass came back after a break.
    drop: bool,
}

/// What the picture needs to know of the moment being heard.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Beats since the start: whole on the beat, and it never goes back.
    pub beat: f64,
    /// Where in a bar of four beats, 0 to 1.
    pub bar: f32,
    pub bpm: f32,
    /// How sure the tempo is, 0 to 1.
    pub sure: f32,
    /// How strongly the last kick, snare and hat still ring, 0 to 1.
    pub kick: f32,
    pub snare: f32,
    pub hat: f32,
    pub bass: f32,
    pub mid: f32,
    pub high: f32,
    pub energy: f32,
    /// Fades from 1 after the bass comes back.
    pub drop: f32,
    /// Rises to 1 while the bass is away and tension builds.
    pub build: f32,
    pub bands: [f32; BANDS],
}

impl Default for Moment {
    fn default() -> Self {
        Self {
            beat: 0.0,
            bar: 0.0,
            bpm: 120.0,
            sure: 0.0,
            kick: 0.0,
            snare: 0.0,
            hat: 0.0,
            bass: 0.0,
            mid: 0.0,
            high: 0.0,
            energy: 0.0,
            drop: 0.0,
            build: 0.0,
            bands: [0.0; BANDS],
        }
    }
}

/// How a whole picture is thrown about for one frame, whatever it shows. All
/// zero leaves it alone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Jolt {
    /// How far it jumps at the viewer, as a part of its size.
    pub punch: f32,
    /// How far it is knocked aside, as a part of its size.
    pub shift: [f32; 2],
    /// How far it tips over, and how far its colours turn, in radians.
    pub tilt: f32,
    pub hue: f32,
    /// How much brighter it gets, or darker.
    pub glow: f32,
    /// How far the colours come apart at the edges.
    pub split: f32,
}

impl Moment {
    /// 1 as a beat falls, fading until the next. The kicks make it; between
    /// them the count goes on, softer, so a song whose drums are quiet or
    /// away for a bar still has one.
    pub fn pulse(&self) -> f32 {
        let sure = ((self.sure - 0.2) * 2.0).clamp(0.0, 1.0);
        let counted = (-5.0 * self.beat.fract() as f32).exp() * sure * 0.7;
        self.kick.max(counted * self.loud())
    }

    fn loud(&self) -> f32 {
        (self.energy * 2.5).min(1.0)
    }

    /// The jolt of this moment, `much` times the usual.
    pub fn jolt(&self, much: f32) -> Jolt {
        let pulse = self.pulse();
        // One way on this beat, the other on the next.
        let side = if self.beat.rem_euclid(2.0) < 1.0 { 1.0 } else { -1.0 };
        let way = (self.beat * 2.0).floor().rem_euclid(64.0) as f32 * 2.4;
        let knock = much * (0.012 * self.snare + 0.02 * self.drop);
        Jolt {
            punch: (much * (0.10 * pulse + 0.12 * self.drop)).min(0.4),
            shift: [knock * way.cos(), knock * way.sin()],
            tilt: much * side * (0.030 * pulse + 0.02 * self.drop),
            hue: much * side * 0.30 * pulse,
            glow: much * (0.60 * pulse + 0.30 * self.drop - 0.12 * self.loud()),
            split: much * (0.006 * pulse + 0.010 * self.snare + 0.014 * self.drop),
        }
    }
}

pub struct Tracker {
    fft: Fft,
    /// Samples not looked at yet, after the half window kept from before.
    waiting: Vec<f32>,
    magnitudes: Vec<f32>,
    before: Vec<f32>,
    /// First bin of each band, and the end of the last.
    edges: [usize; BANDS + 1],
    looks: VecDeque<Look>,
    /// Looks taken since the start; the newest is `taken - 1`.
    taken: u64,
    /// The loudest each part has lately been.
    loudest: [f32; 3],
    loudest_band: f32,
    /// The usual rise of each part, for telling a hit from the rest.
    usual: [f32; 3],
    /// The strongest rise of each part lately.
    tallest: [f32; 3],
    since_hit: [u32; 3],
    bass_slow: f32,
    bass_fast: f32,
    /// Looks the bass has been away for.
    away: u32,

    /// Looks in a beat.
    period: f64,
    /// The look a beat fell on, and which beat it was.
    anchor: f64,
    anchor_beat: f64,
    sure: f32,
    /// A tempo that disagrees, and how often in a row it has.
    rival: Option<(f64, u32)>,
    off_beat: u32,
    /// How much falls on each beat of the bar.
    accents: [f32; 4],
    bar_start: usize,
    counted: i64,

    /// Where in the sound the listener is, in looks.
    heard: f64,
    stood: f32,
    moment: Moment,
}

impl Default for Tracker {
    fn default() -> Self {
        // Bands a fixed ratio apart, 35 Hz to 15 kHz, at least a bin each.
        let bin = |hz: f64| (hz * WINDOW as f64 / RATE).round() as usize;
        let mut edges = [0; BANDS + 1];
        let mut last = 0;
        for (index, edge) in edges.iter_mut().enumerate() {
            let hz = 35.0 * (15_000.0f64 / 35.0).powf(index as f64 / BANDS as f64);
            last = bin(hz).max(last + usize::from(index > 0)).max(1);
            *edge = last;
        }
        Self {
            fft: Fft::new(WINDOW),
            waiting: vec![0.0; WINDOW - HOP],
            magnitudes: vec![0.0; WINDOW / 2],
            before: vec![0.0; WINDOW / 2],
            edges,
            looks: VecDeque::with_capacity(KEPT),
            taken: 0,
            loudest: [0.02; 3],
            loudest_band: 0.35,
            usual: [0.0; 3],
            tallest: [0.0; 3],
            since_hit: [100; 3],
            bass_slow: 0.0,
            bass_fast: 0.0,
            away: 0,
            period: LOOKS * 60.0 / 120.0,
            anchor: 0.0,
            anchor_beat: 0.0,
            sure: 0.0,
            rival: None,
            off_beat: 0,
            accents: [0.0; 4],
            bar_start: 0,
            counted: 0,
            heard: 0.0,
            stood: 0.0,
            moment: Moment::default(),
        }
    }
}

impl Tracker {
    /// Takes in the sound that arrived since the last call.
    pub fn hear(&mut self, samples: &[f32]) {
        self.waiting.extend_from_slice(samples);
        let mut from = 0;
        while from + WINDOW <= self.waiting.len() {
            self.look(from);
            from += HOP;
        }
        self.waiting.drain(..from);
    }

    fn look(&mut self, from: usize) {
        self.fft
            .spectrum(&self.waiting[from..from + WINDOW], &mut self.magnitudes);
        // Loudness as it is felt: quiet parts count, loud ones don't drown
        // the rest.
        for magnitude in &mut self.magnitudes {
            *magnitude = (1.0 + *magnitude * 0.6).ln();
        }
        let bin = |hz: f64| ((hz * WINDOW as f64 / RATE) as usize).max(1);
        let spans = [
            (bin(40.0), bin(150.0)),
            (bin(1_200.0), bin(5_000.0)),
            (bin(6_500.0), bin(14_000.0)),
        ];
        let loud = [
            (bin(40.0), bin(200.0)),
            (bin(300.0), bin(3_000.0)),
            (bin(4_000.0), bin(14_000.0)),
        ];
        let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len().max(1) as f32;
        let rises = spans.map(|(low, high)| {
            let sum: f32 = (low..=high)
                .map(|bin| (self.magnitudes[bin] - self.before[bin]).max(0.0))
                .sum();
            sum / (high - low + 1) as f32
        });
        let mut levels = [0.0; 3];
        for (part, (low, high)) in loud.into_iter().enumerate() {
            let level = mean(&self.magnitudes[low..=high]);
            // Quiet songs fill the picture too, given a few seconds.
            let loudest = &mut self.loudest[part];
            *loudest = (*loudest * 0.9988).max(level).max(0.12);
            levels[part] = (level / *loudest).clamp(0.0, 1.0);
        }
        let mut bands = [0.0; BANDS];
        for (band, slot) in bands.iter_mut().enumerate() {
            let (low, high) = (self.edges[band], self.edges[band + 1]);
            let end = high.max(low + 1).min(self.magnitudes.len());
            // The highs are weaker in every song; lifted, they show.
            let lift = 1.0 + band as f32 / BANDS as f32 * 1.2;
            *slot = (mean(&self.magnitudes[low.min(end - 1)..end]) * lift).max(0.0);
        }
        // Quiet songs fill the picture as loud ones do, given a while.
        let top = bands.iter().copied().fold(0.0, f32::max);
        self.loudest_band = (self.loudest_band * 0.9992).max(top).max(0.35);
        for band in &mut bands {
            *band = (*band / self.loudest_band).clamp(0.0, 1.0).powf(0.85);
        }
        std::mem::swap(&mut self.magnitudes, &mut self.before);

        let mut hits = [0.0; 3];
        for part in 0..3 {
            let rise = rises[part];
            let usual = self.usual[part];
            // A sixth of a second at least between two kicks, as each rings on;
            // less for snares and hats.
            let rest = [15, 9, 6][part];
            self.since_hit[part] += 1;
            let tallest = (self.tallest[part] * 0.996).max(rise);
            self.tallest[part] = tallest;
            let stands_out = rise > usual * 2.4 + 0.07 && rise > tallest * 0.4;
            if stands_out && self.since_hit[part] > rest {
                hits[part] = ((rise - usual) / (usual + 0.35)).clamp(0.35, 1.0);
                self.since_hit[part] = 0;
            }
            self.usual[part] = usual + (rise - usual) * 0.03;
        }

        // The bass, over moments and over many seconds.
        let bass = levels[0];
        self.bass_fast += (bass - self.bass_fast) * 0.06;
        self.bass_slow += (bass - self.bass_slow) * 0.0012;
        let mut drop = false;
        if self.bass_slow > 0.15 {
            if self.bass_fast < self.bass_slow * 0.6 {
                self.away += 1;
            } else if self.bass_fast > self.bass_slow * 0.85 {
                drop = f64::from(self.away) > LOOKS * 2.5;
                self.away = 0;
            }
        }

        if self.looks.len() == KEPT {
            self.looks.pop_front();
        }
        self.looks.push_back(Look {
            bands,
            rises,
            levels,
            hits,
            drop,
        });
        self.taken += 1;
        self.count_accent();
        if self.taken.is_multiple_of(TEMPO_EVERY) && self.looks.len() > 200 {
            self.find_beat();
        }
    }

    /// Notes what falls on each beat as it passes, to find where bars start.
    fn count_accent(&mut self) {
        // A little after the beat, so the whole of its rise has been seen.
        let beat = self.beat_at(self.taken as f64 - 4.0).floor() as i64;
        if beat <= self.counted {
            self.counted = self.counted.min(beat + 8);
            return;
        }
        self.counted = beat;
        let near = self.looks.iter().rev().take(8);
        let accent: f32 = near
            .map(|look| look.rises[0] * 1.5 + look.rises[1] * 0.3)
            .fold(0.0, f32::max);
        let place = beat.rem_euclid(4) as usize;
        for accent in &mut self.accents {
            *accent *= 0.985;
        }
        self.accents[place] += accent;
        let best = (0..4)
            .max_by(|a, b| self.accents[*a].total_cmp(&self.accents[*b]))
            .unwrap_or(0);
        if self.accents[best] > self.accents[self.bar_start] * 1.12 {
            self.bar_start = best;
        }
    }

    fn beat_at(&self, look: f64) -> f64 {
        self.anchor_beat + (look - self.anchor) / self.period
    }

    /// The rises as one line, kicks first, with what is usual taken off.
    fn onsets(&self) -> Vec<f32> {
        let line: Vec<f32> = self
            .looks
            .iter()
            .rev()
            .take(TEMPO_LOOKS)
            .rev()
            .map(|look| look.rises[0] * 1.6 + look.rises[1] + look.rises[2] * 0.4)
            .collect();
        let mut out = vec![0.0; line.len()];
        let reach = 16;
        let mut sum: f32 = line.iter().take(reach).sum();
        for index in 0..line.len() {
            if index + reach < line.len() {
                sum += line[index + reach];
            }
            if index > reach {
                sum -= line[index - reach - 1];
            }
            let from = index.saturating_sub(reach);
            let to = (index + reach + 1).min(line.len());
            out[index] = (line[index] - sum / (to - from) as f32).max(0.0);
        }
        out
    }

    fn find_beat(&mut self) {
        let line = self.onsets();
        let power: f32 = line.iter().map(|value| value * value).sum();
        if power < 0.05 {
            self.sure *= 0.8;
            return;
        }
        // How much the line looks like itself a while earlier.
        let longest = (LOOKS * 60.0 / SLOWEST * 4.0).ceil() as usize + 3;
        let longest = longest.min(line.len() / 2);
        let same: Vec<f32> = (0..=longest)
            .map(|lag| {
                let sum: f32 = line[lag..]
                    .iter()
                    .zip(&line)
                    .map(|(now, then)| now * then)
                    .sum();
                sum / power * line.len() as f32 / (line.len() - lag) as f32
            })
            .collect();
        // The rises are a look or two wide, and a beat isn't a whole number
        // of looks, so neighbours count too.
        let at = |lag: f64| -> f32 {
            let floor = lag.floor() as usize;
            if floor + 2 >= same.len() || floor == 0 {
                return 0.0;
            }
            let part = lag.fract() as f32;
            let near = |index: usize| {
                same[index] * 0.6 + (same[index - 1] + same[index + 1]) * 0.35
            };
            near(floor) * (1.0 - part) + near(floor + 1) * part
        };
        let score = |bpm: f64| -> f32 {
            let lag = LOOKS * 60.0 / bpm;
            let on = at(lag) + at(lag * 2.0) * 0.8 + at(lag * 3.0) * 0.5 + at(lag * 4.0) * 0.6;
            // Rises between the beats speak for twice the tempo.
            let off = at(lag * 1.5) * 0.25;
            let away = (bpm / 124.0).log2() / 0.75;
            (on - off) * (-0.5 * away * away).exp() as f32
        };
        let steps = ((FASTEST - SLOWEST) * 4.0) as usize;
        let (mut best, mut most) = (120.0, f32::MIN);
        for step in 0..=steps {
            let bpm = SLOWEST + step as f64 / 4.0;
            // The tempo we follow is kept unless another is clearly better.
            let ours = LOOKS * 60.0 / self.period;
            let loyal = if self.sure > 0.3 && (bpm / ours - 1.0).abs() < 0.03 {
                1.12
            } else {
                1.0
            };
            let score = score(bpm) * loyal;
            if score > most {
                (best, most) = (bpm, score);
            }
        }
        // Four beats apart the peak is four times as exact.
        let coarse = LOOKS * 60.0 / best;
        let mut exact = (coarse, f32::MIN);
        for step in -20..=20 {
            let lag = coarse * (1.0 + f64::from(step) * 0.0006);
            let score = at(lag * 4.0) + at(lag * 3.0) * 0.5;
            if score > exact.1 {
                exact = (lag, score);
            }
        }
        let period = if exact.1 > 0.0 { exact.0 } else { coarse };
        // Noise looks a third like itself at some tempo or other.
        let clear = ((at(coarse) + at(coarse * 4.0) - 0.65) * 1.2).clamp(0.0, 1.0);
        self.sure += (clear - self.sure) * 0.3;

        if (period / self.period - 1.0).abs() < 0.035 {
            self.rival = None;
            self.set_period(self.period + (period - self.period) * 0.25);
        } else {
            let seen = match self.rival {
                Some((rival, seen)) if (rival / period - 1.0).abs() < 0.03 => seen + 1,
                _ => 1,
            };
            self.rival = Some((period, seen));
            // At the start anything is better than a guess.
            if seen >= 3 || self.sure < 0.25 {
                self.rival = None;
                self.set_period(period);
                self.off_beat = 9;
            }
        }
        self.find_phase(&line);
    }

    /// Changes the tempo without moving the beat being heard now.
    fn set_period(&mut self, period: f64) {
        let now = self.taken as f64;
        let beat = self.beat_at(now);
        self.anchor = now;
        self.anchor_beat = beat;
        self.period = period;
    }

    /// Finds where in the beat the rises fall and moves the count there.
    fn find_phase(&mut self, line: &[f32]) {
        let last = line.len() as f64 - 1.0;
        let at = |place: f64| -> f32 {
            if place < 1.0 || place + 2.0 >= line.len() as f64 {
                return 0.0;
            }
            let index = place as usize;
            let part = place.fract() as f32;
            line[index] * (1.0 - part) + line[index + 1] * part
        };
        const STEPS: usize = 64;
        let beats = ((last / self.period) as usize).min(12);
        let mut sums = [0.0f32; STEPS];
        for (step, sum) in sums.iter_mut().enumerate() {
            let back = step as f64 / STEPS as f64 * self.period;
            let mut weight = 1.0;
            for beat in 0..beats {
                let place = last - back - beat as f64 * self.period;
                *sum += (at(place) + 0.5 * (at(place - 1.0) + at(place + 1.0))) * weight;
                weight *= 0.9;
            }
        }
        let (step, most) = sums
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(step, most)| (step, *most))
            .unwrap_or_default();
        let mean = sums.iter().sum::<f32>() / STEPS as f32;
        if most < mean * 1.4 {
            return;
        }
        // Between two steps, by the parabola through the three highest.
        let (left, right) = (sums[(step + STEPS - 1) % STEPS], sums[(step + 1) % STEPS]);
        let bend = left - 2.0 * most + right;
        let shift = if bend.abs() > f32::EPSILON {
            (0.5 * (left - right) / bend).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let back = (step as f64 + f64::from(shift)) / STEPS as f64 * self.period;
        let on = self.taken as f64 - 1.0 - back - LATE;
        // How far from a whole beat our count is there, to the nearer one.
        let beat = self.beat_at(on);
        let error = beat - beat.round();
        if error.abs() < 0.2 {
            self.off_beat = 0;
            self.anchor_beat -= error * 0.45;
        } else {
            // Off the beat once is a fill; again and again it is us.
            self.off_beat += 1;
            if self.off_beat >= 4 {
                self.off_beat = 0;
                self.anchor_beat -= error;
            }
        }
    }

    /// Moves on to what is heard after `seconds` more, `lag` samples before
    /// the newest. `playing` is false when nothing sounds.
    pub fn advance(&mut self, seconds: f32, lag: usize, playing: bool) -> Moment {
        let newest = self.taken as f64;
        // The samples not looked at yet are part of how far ahead we are.
        let extra = (self.waiting.len() as f64 - (WINDOW - HOP) as f64) / HOP as f64;
        let target = (newest + extra - lag as f64 / HOP as f64).max(0.0);
        let seconds = seconds.clamp(0.0, 0.25);
        let moving = f64::from(seconds) * LOOKS;
        if playing && target > 0.0 {
            // Sound arrives in lumps; the clock runs evenly between them.
            let off = target - (self.heard + moving);
            self.heard += moving;
            if off.abs() > LOOKS * 0.4 {
                self.heard = target;
            } else {
                self.heard += off * f64::from((seconds * 2.5).min(1.0));
            }
            self.heard = self.heard.min(newest);
        }
        let previous = self.moment;
        let first = self.taken - self.looks.len() as u64;
        let index = |look: f64| -> Option<usize> {
            let place = look.floor() as i64 - first as i64;
            usize::try_from(place)
                .ok()
                .filter(|place| *place < self.looks.len())
        };
        let mut moment = previous;
        let fade = |rate: f32| (-rate * seconds).exp();
        moment.kick *= fade(7.0);
        moment.snare *= fade(9.0);
        moment.hat *= fade(16.0);
        moment.drop *= fade(0.9);
        let here = index(self.heard).filter(|_| playing);
        // Everything that began since the last frame.
        if let Some(here) = here {
            let from = index(self.heard - moving.max(1.0))
                .unwrap_or(here)
                .min(here);
            for look in self.looks.range(from..=here) {
                moment.kick = moment.kick.max(look.hits[0]);
                moment.snare = moment.snare.max(look.hits[1]);
                moment.hat = moment.hat.max(look.hits[2]);
                if look.drop {
                    moment.drop = 1.0;
                }
            }
        }
        let silent = Look {
            bands: [0.0; BANDS],
            rises: [0.0; 3],
            levels: [0.0; 3],
            hits: [0.0; 3],
            drop: false,
        };
        let look = here.map_or(silent, |here| self.looks[here]);
        // Up fast, down slowly: jumpy numbers make a nervous picture.
        let follow = |old: f32, new: f32, up: f32, down: f32| {
            let rate = if new > old { up } else { down };
            old + (new - old) * (1.0 - (-rate * seconds).exp())
        };
        moment.bass = follow(moment.bass, look.levels[0], 30.0, 7.0);
        moment.mid = follow(moment.mid, look.levels[1], 22.0, 5.0);
        moment.high = follow(moment.high, look.levels[2], 26.0, 8.0);
        let energy = look.levels[0] * 0.5 + look.levels[1] * 0.3 + look.levels[2] * 0.2;
        moment.energy = follow(moment.energy, energy, 3.0, 1.2);
        for (old, new) in moment.bands.iter_mut().zip(look.bands) {
            *old = follow(*old, new, 45.0, 11.0);
        }
        let tension = (f64::from(self.away) / (LOOKS * 8.0)).min(1.0) as f32;
        let tension = if playing { tension } else { 0.0 };
        moment.build = follow(moment.build, tension, 1.5, 6.0);

        // The count moves at the tempo and leans towards the beat found, so
        // a correction never shows as a jump.
        self.stood = if playing { 0.0 } else { self.stood + seconds };
        let pace = if playing {
            1.0
        } else {
            // Nothing sounds: the picture idles on, slowly.
            f64::from((1.0 - self.stood * 0.8).max(0.18))
        };
        let step = moving / self.period * pace;
        let mut beat = previous.beat + step;
        if playing && self.sure > 0.08 {
            let wanted = self.beat_at(self.heard);
            let error = wanted - beat;
            let error = error - error.round();
            beat += error.clamp(-0.5, 0.5) * f64::from((seconds * 6.0).min(1.0));
        }
        // Slower at most, never back.
        moment.beat = beat.max(previous.beat + step * 0.25);
        let skew = (moment.beat - self.beat_at(self.heard)).round();
        let in_bar = moment.beat - skew - self.bar_start as f64;
        moment.bar = (in_bar.rem_euclid(4.0) / 4.0) as f32;
        moment.bpm = (LOOKS * 60.0 / self.period) as f32;
        moment.sure = self.sure;
        self.moment = moment;
        moment
    }
}

/// A song made of drums, for tests and the demo: a kick on every beat, a
/// snare on two and four, hats between, and a bass note under it.
#[cfg(any(test, feature = "demo"))]
pub fn drums(bpm: f64, seconds: f64) -> Vec<f32> {
    use std::f64::consts::TAU;
    let beat = RATE * 60.0 / bpm;
    let mut noise = 12_345u32;
    (0..(seconds * RATE) as usize)
        .map(|index| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = f64::from(noise) / f64::from(u32::MAX) * 2.0 - 1.0;
            let place = index as f64 / beat;
            let since = place.fract() * beat / RATE;
            let count = place as u64 % 4;
            let kick = (TAU * (50.0 * since + 6.0 * (1.0 - (-since * 30.0).exp()))).sin()
                * (-since * 14.0).exp()
                * if count == 0 { 0.75 } else { 0.55 };
            let snare = if count % 2 == 1 {
                hiss * (-since * 22.0).exp() * 0.3
            } else {
                0.0
            };
            let half = (place * 2.0).fract() * beat / 2.0 / RATE;
            let hat = hiss * (-half * 90.0).exp() * 0.1;
            let time = index as f64 / RATE;
            let note = [55.0, 55.0, 65.4, 49.0][(place / 8.0) as usize % 4];
            let bass = (TAU * note * time).sin() * 0.12;
            let chord = [1.0, 1.25, 1.5]
                .iter()
                .map(|step| (TAU * note * 4.0 * step * time).sin())
                .sum::<f64>()
                * 0.04;
            (kick + snare + hat + bass + chord) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAG: usize = crate::vis::LAG;

    /// Plays `sound` to a tracker in lumps, as the sink hands it over, a
    /// frame at a time; `see` gets the second heard and the moment.
    fn play(tracker: &mut Tracker, sound: &[f32], mut see: impl FnMut(f64, Moment)) {
        const LUMP: usize = 2048;
        let frame = 1.0 / 60.0;
        let mut given = 0;
        let mut time = 0.0;
        while given < sound.len() {
            time += frame;
            let ahead = (time * RATE) as usize + LAG;
            while given < ahead && given < sound.len() {
                let to = (given + LUMP).min(sound.len());
                tracker.hear(&sound[given..to]);
                given = to;
            }
            // What was given is up to a lump more than is ahead.
            see(time, tracker.advance(frame as f32, LAG + LUMP / 2, true));
        }
    }

    #[test]
    fn the_tempo_and_the_beat_are_found() {
        for bpm in [84.0, 100.0, 120.0, 128.0, 140.0, 174.0] {
            let sound = drums(bpm, 20.0);
            let mut tracker = Tracker::default();
            let mut worst: f64 = 0.0;
            let mut last = 0.0;
            play(&mut tracker, &sound, |time, moment| {
                assert!(moment.beat >= last, "the count never goes back");
                last = moment.beat;
                if time > 10.0 && time < 19.0 {
                    let real = time * bpm / 60.0;
                    let off = moment.beat - real;
                    worst = worst.max((off - off.round()).abs() * 60.0 / bpm);
                }
            });
            let found = f64::from(tracker.moment.bpm);
            assert!((found / bpm - 1.0).abs() < 0.01, "{bpm}: found {found}");
            assert!(worst < 0.045, "{bpm}: {:.0} ms off the beat", worst * 1e3);
            assert!(tracker.sure > 0.4, "{bpm}: only {} sure", tracker.sure);
        }
    }

    #[test]
    fn a_new_tempo_is_followed() {
        let mut sound = drums(100.0, 14.0);
        sound.extend(drums(132.0, 16.0));
        let mut tracker = Tracker::default();
        play(&mut tracker, &sound, |_, _| {});
        let found = tracker.moment.bpm;
        assert!((found - 132.0).abs() < 2.0, "found {found}");
    }

    #[test]
    fn kicks_ring_when_they_sound() {
        let bpm = 120.0;
        let mut tracker = Tracker::default();
        let mut before = 0.0;
        let mut kicks = Vec::new();
        play(&mut tracker, &drums(bpm, 12.0), |time, moment| {
            if moment.kick > before + 0.1 && time > 4.0 {
                kicks.push(time);
            }
            before = moment.kick;
        });
        assert!((14..=18).contains(&kicks.len()), "{} kicks", kicks.len());
        for time in kicks {
            let off = (time * 2.0 - (time * 2.0).round()).abs() / 2.0;
            assert!(off < 0.05, "a kick {:.0} ms off", off * 1e3);
        }
    }

    #[test]
    fn the_bass_coming_back_is_a_drop() {
        let mut sound = drums(124.0, 14.0);
        // A break: the same without its lows.
        let mut slow = 0.0;
        sound.extend(drums(124.0, 6.0).into_iter().map(|sample| {
            slow += (sample - slow) * 0.12;
            (sample - slow) * 0.4
        }));
        sound.extend(drums(124.0, 6.0));
        let mut tracker = Tracker::default();
        let mut drops = Vec::new();
        let mut built: f32 = 0.0;
        let mut before = 0.0;
        play(&mut tracker, &sound, |time, moment| {
            if moment.drop > before {
                drops.push(time);
            }
            if time > 17.0 && time < 20.0 {
                built = built.max(moment.build);
            }
            before = moment.drop;
        });
        assert_eq!(drops.len(), 1, "{drops:?}");
        assert!((19.8..21.5).contains(&drops[0]), "{drops:?}");
        assert!(built > 0.3, "{built}");
    }

    #[test]
    fn silence_and_noise_do_no_harm() {
        let mut tracker = Tracker::default();
        play(&mut tracker, &vec![0.0; RATE as usize * 6], |_, moment| {
            assert!(moment.beat.is_finite() && moment.kick == 0.0);
        });
        let mut noise = 7u32;
        let hiss: Vec<f32> = (0..RATE as usize * 6)
            .map(|_| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                noise as f32 / u32::MAX as f32 - 0.5
            })
            .collect();
        play(&mut tracker, &hiss, |_, moment| {
            assert!(moment.bands.iter().all(|band| (0.0..=1.0).contains(band)));
        });
        assert!(tracker.sure < 0.4, "{}", tracker.sure);
        // Nothing sounds: everything comes to rest and the count idles on.
        let before = tracker.moment.beat;
        for _ in 0..300 {
            tracker.advance(1.0 / 60.0, LAG, false);
        }
        assert!(tracker.moment.kick < 0.01 && tracker.moment.bass < 0.01);
        assert!(tracker.moment.beat > before);
    }
}
