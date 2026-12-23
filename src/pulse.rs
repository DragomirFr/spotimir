//! Spotimir's own visualiser: scenes drawn by the graphics card that move
//! with the beat, not merely with the loudness.
//!
//! `beat` follows the music, this file decides which scene shows and when it
//! changes, and `engine` draws it inside the window.

pub mod beat;
pub mod colours;
pub mod engine;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use beat::{BANDS, Moment, Tracker};
pub use colours::Colours;
use colours::Palette;

use crate::vis::AudioTap;

pub struct Scene {
    /// Kept in settings, so it never changes.
    pub key: &'static str,
    pub name: &'static str,
    pub(crate) source: &'static str,
    /// How much of the full resolution it starts at: the ones that march
    /// rays cost many times what the flat ones do.
    pub(crate) scale: f32,
}

macro_rules! scenes {
    ($($key:literal $name:literal $scale:literal),* $(,)?) => {
        pub const SCENES: &[Scene] = &[$(Scene {
            key: $key,
            name: $name,
            source: include_str!(concat!("pulse/shaders/", $key, ".glsl")),
            scale: $scale,
        }),*];
    };
}

scenes! {
    "supernova" "Supernova" 1.0,
    "hyperspace" "Hyperspace" 1.0,
    "mandala" "Mandala" 1.0,
    "neonridge" "Neon Ridge" 0.75,
    "ink" "Ink" 1.0,
    "crystal" "Crystal" 0.75,
    "galaxy" "Galaxy" 1.0,
    "strings" "Strings" 1.0,
    "orbs" "Orbs" 0.75,
    "aurora" "Aurora" 1.0,
    "city" "City Lights" 0.75,
    "chrome" "Liquid Chrome" 0.75,
    "cover" "Shattered Cover" 1.0,
    "storm" "Thunderstorm" 1.0,
}

pub fn scene_named(key: &str) -> Option<usize> {
    SCENES.iter().position(|scene| scene.key == key)
}

/// Points of the wave a scene is given.
pub const WAVE: usize = 512;

/// The last scene, while the next takes its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leaving {
    pub scene: usize,
    pub seed: f32,
    /// How far the change is, 0 to 1.
    pub done: f32,
    /// Which way it changes.
    pub way: i32,
}

/// Everything the engine needs to draw one frame.
#[derive(Clone)]
pub struct Frame {
    pub scene: usize,
    pub seed: f32,
    pub leaving: Option<Leaving>,
    /// The scene to get ready for.
    pub coming: usize,
    pub moment: Moment,
    pub jolt: beat::Jolt,
    pub wave: [f32; WAVE],
    pub time: f32,
    pub seconds: f32,
    pub colours: Palette,
    pub wild: f32,
    pub light: f32,
    pub cover: Option<egui::TextureId>,
    /// The share of the screen's pixels to draw, `None` to find what the
    /// computer keeps up with.
    pub detail: Option<f32>,
    /// Seconds a frame should take, 0 for the screen's own rate.
    pub pace: f32,
}

/// The settings, as their file keeps them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub colours: Colours,
    /// Bars of four beats each scene stays.
    pub bars: u32,
    /// Keep the scene that shows.
    pub hold: bool,
    /// How wild the movement is, in percent.
    pub wild: u8,
    /// The share of the screen's pixels it draws, in percent; 0 finds out.
    pub detail: u8,
    /// Behind full screen lyrics, and as the screensaver.
    pub behind_lyrics: bool,
    pub screensaver: bool,
    /// The key of the scene it was left on.
    pub scene: String,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            colours: Colours::Cover,
            bars: 8,
            hold: false,
            wild: 100,
            detail: 0,
            behind_lyrics: false,
            screensaver: false,
            scene: SCENES[0].key.to_owned(),
        }
    }
}

/// What the listener chose.
#[derive(Clone, Copy, Debug)]
pub struct Wishes {
    /// Bars of four beats each scene stays.
    pub bars: u32,
    /// Keep the scene that shows.
    pub hold: bool,
}

/// Which scene shows. It changes on the first beat of a bar, or with a drop.
#[derive(Debug)]
struct Director {
    scene: usize,
    seed: f32,
    coming: usize,
    /// Scenes still to come before any comes again.
    deck: Vec<usize>,
    since: f64,
    leaving: Option<(usize, f32, f64, f64, i32)>,
    bar: f32,
    drop: f32,
    draws: u32,
}

impl Director {
    fn new(scene: usize) -> Self {
        let mut new = Self {
            scene,
            seed: 0.37,
            coming: scene,
            deck: Vec::new(),
            since: 0.0,
            leaving: None,
            bar: 0.0,
            drop: 0.0,
            draws: rand::random(),
        };
        new.coming = new.draw();
        new
    }

    fn chance(&mut self) -> u32 {
        self.draws = self
            .draws
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.draws >> 12
    }

    /// The next scene off the deck, shuffled anew when it runs out.
    fn draw(&mut self) -> usize {
        self.deck.retain(|scene| *scene != self.scene);
        if self.deck.is_empty() {
            self.deck = (0..SCENES.len())
                .filter(|scene| *scene != self.scene)
                .collect();
        }
        let at = self.chance() as usize % self.deck.len();
        self.deck.swap_remove(at)
    }

    /// Changes to `scene` over `beats`.
    fn change(&mut self, scene: usize, beat: f64, beats: f64) {
        if scene == self.scene {
            return;
        }
        let way = (self.chance() % 4) as i32;
        self.leaving = Some((self.scene, self.seed, beat, beats, way));
        self.scene = scene;
        self.seed = (self.chance() % 1000) as f32 / 1000.0;
        self.since = beat;
        self.coming = self.draw();
    }

    fn step(&mut self, moment: &Moment, wishes: Wishes) {
        let beat = moment.beat;
        let first_beat = moment.bar < self.bar;
        let dropped = moment.drop > self.drop;
        self.bar = moment.bar;
        self.drop = moment.drop;
        if self
            .leaving
            .is_some_and(|(_, _, from, beats, _)| beat >= from + beats)
        {
            self.leaving = None;
        }
        if wishes.hold || self.leaving.is_some() {
            return;
        }
        let stayed = beat - self.since;
        // On a drop the picture changes at once, whatever its time.
        if dropped && stayed > 8.0 {
            self.change(self.coming, beat, 1.0);
        } else if first_beat && stayed + 0.5 >= f64::from(wishes.bars.max(1)) * 4.0 {
            self.change(self.coming, beat, 4.0);
        }
    }

    fn leaving(&self, beat: f64) -> Option<Leaving> {
        self.leaving
            .map(|(scene, seed, from, beats, way)| Leaving {
                scene,
                seed,
                done: ((beat - from) / beats).clamp(0.0, 1.0) as f32,
                way,
            })
    }
}

/// The visualiser as the app keeps it.
pub struct Pulse {
    /// It fills the window.
    pub open: bool,
    pub shown_since: Option<Instant>,
    /// It took the window to full screen, and puts it back when it closes.
    pub filled: bool,
    pub was_maximized: bool,
    pub controls_until: f64,
    #[cfg(feature = "demo")]
    pub demo: Option<(Instant, Vec<f32>)>,
    #[cfg(feature = "demo")]
    pub demo_given: usize,
    clock: Instant,
    /// When the sound was last heard, and when any last sounded.
    listened: Option<f64>,
    sounded: f64,
    /// How long something has sounded, slower while nothing does.
    heard: f64,
    sounding: bool,
    tracker: Tracker,
    cursor: u64,
    director: Director,
    colours: Option<Palette>,
    time: f64,
    last: Option<f64>,
    /// When the picture last began to show, for fading in.
    began: f64,
    pub moment: Moment,
    stage: Arc<Mutex<Option<engine::Engine>>>,
    /// The graphics card can't draw it.
    broken: Arc<std::sync::atomic::AtomicBool>,
}

impl Default for Pulse {
    fn default() -> Self {
        Self {
            open: false,
            filled: false,
            shown_since: None,
            was_maximized: false,
            controls_until: 0.0,
            #[cfg(feature = "demo")]
            demo: None,
            #[cfg(feature = "demo")]
            demo_given: 0,
            clock: Instant::now(),
            listened: None,
            sounded: 0.0,
            heard: 0.0,
            sounding: false,
            tracker: Tracker::default(),
            cursor: 0,
            director: Director::new(0),
            colours: None,
            time: 0.0,
            last: None,
            began: 0.0,
            moment: Moment::default(),
            stage: Arc::default(),
            broken: Arc::default(),
        }
    }
}

/// What a frame is drawn with, besides the sound.
pub struct Look {
    pub colours: Palette,
    pub wild: f32,
    pub light: f32,
    pub detail: Option<f32>,
    pub pace: f32,
    pub cover: Option<egui::TextureId>,
}

impl Pulse {
    pub fn scene(&self) -> usize {
        self.director.scene
    }

    pub fn broken(&self) -> bool {
        self.broken.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Shows `scene`, a change of one beat.
    pub fn show_scene(&mut self, scene: usize) {
        let scene = scene % SCENES.len();
        let beat = self.moment.beat;
        self.director.change(scene, beat, 1.0);
    }

    /// Starts on `scene`, with nothing to change from.
    pub fn start_with(&mut self, scene: usize) {
        self.director = Director::new(scene % SCENES.len());
        self.director.since = self.moment.beat;
    }

    pub fn step_scene(&mut self, by: isize) {
        let many = SCENES.len() as isize;
        let next = (self.director.scene as isize + by).rem_euclid(many);
        self.show_scene(next as usize);
    }

    /// Seconds since anything sounded.
    pub fn quiet_for(&self) -> f64 {
        self.clock.elapsed().as_secs_f64() - self.sounded
    }

    /// Seconds for things that move while the music does.
    pub fn time_heard(&self) -> f32 {
        (self.heard % 3600.0) as f32
    }

    /// Hears what is new and finds the beat in it. Asked twice for the same
    /// frame, it answers the same.
    pub fn listen(&mut self, tap: &AudioTap, lag: usize, sounding: bool) -> Moment {
        let now = self.clock.elapsed().as_secs_f64();
        self.sounding = sounding;
        if sounding {
            self.sounded = now;
        }
        if let Some(last) = self.listened
            && now - last < 0.003
        {
            return self.moment;
        }
        let last = self.listened.replace(now).unwrap_or(now);
        self.heard += (now - last).min(0.25) * if sounding { 1.0 } else { 0.2 };
        let new = tap.since(&mut self.cursor);
        self.tracker.hear(&new);
        self.moment = self
            .tracker
            .advance((now - last).min(0.25) as f32, lag, sounding);
        self.moment
    }

    /// The next frame, of what was last heard.
    pub fn frame(&mut self, tap: &AudioTap, lag: usize, wishes: Wishes, look: Look) -> Frame {
        let now = self.clock.elapsed().as_secs_f64();
        let sounding = self.sounding;
        let last = self.last.replace(now).unwrap_or(now);
        // Away for a while: it fades in again, and what the tap still holds
        // is too little to lose.
        if now - last > 1.0 || self.time == 0.0 {
            self.began = now;
        }
        let seconds = (now - last).clamp(0.0, 0.1) as f32;
        self.director.step(&self.moment, wishes);
        self.time += f64::from(seconds) * if sounding { 1.0 } else { 0.35 };
        let colours = match &self.colours {
            Some(colours) => colours::blend(colours, &look.colours, seconds * 2.0),
            None => look.colours,
        };
        self.colours = Some(colours);
        Frame {
            scene: self.director.scene,
            seed: self.director.seed,
            leaving: self.director.leaving(self.moment.beat),
            coming: self.director.coming,
            jolt: self.moment.jolt(look.wild),
            moment: lively(self.moment, look.wild),
            wave: steady_wave(tap, lag, sounding),
            // Kept small: a graphics card counts in single precision.
            time: (self.time % 3600.0) as f32 + 1.0,
            seconds: seconds.max(0.001),
            colours,
            wild: look.wild,
            light: look.light * ((now - self.began) as f32 * 1.6).clamp(0.0, 1.0),
            cover: look.cover,
            detail: look.detail,
            pace: look.pace,
        }
    }

    /// The shape that draws `frame` over `rect`.
    pub fn shape(&self, rect: egui::Rect, frame: Frame) -> egui::Shape {
        let stage = Arc::clone(&self.stage);
        let broken = Arc::clone(&self.broken);
        let callback = eframe::egui_glow::CallbackFn::new(move |info, painter| {
            use std::sync::atomic::Ordering;
            if broken.load(Ordering::Relaxed) {
                return;
            }
            let mut stage = stage.lock().unwrap_or_else(|broken| broken.into_inner());
            if stage.is_none() {
                match engine::Engine::new(painter.gl()) {
                    Ok(engine) => *stage = Some(engine),
                    Err(error) => {
                        log::warn!("Pulse can't draw here: {error}");
                        broken.store(true, Ordering::Relaxed);
                        return;
                    }
                }
            }
            if let Some(engine) = stage.as_mut()
                && let Err(error) = engine.draw(&frame, &info, painter)
            {
                log::warn!("Pulse stopped: {error}");
                broken.store(true, Ordering::Relaxed);
            }
        });
        egui::Shape::Callback(egui::PaintCallback {
            rect,
            callback: Arc::new(callback),
        })
    }

    /// Gives the graphics memory back once it isn't shown any more; the
    /// shape has to be painted for that, as only then may it be touched.
    pub fn rest(&mut self) -> Option<egui::Shape> {
        const KEPT: f64 = 10.0;
        let now = self.clock.elapsed().as_secs_f64();
        let last = self.last?;
        if now - last < KEPT {
            return None;
        }
        self.last = None;
        let stage = Arc::clone(&self.stage);
        let callback = eframe::egui_glow::CallbackFn::new(move |_, painter| {
            let engine = stage
                .lock()
                .unwrap_or_else(|broken| broken.into_inner())
                .take();
            if let Some(engine) = engine {
                engine.destroy(painter.gl());
            }
        });
        Some(egui::Shape::Callback(egui::PaintCallback {
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1.0, 1.0)),
            callback: Arc::new(callback),
        }))
    }
}

/// The moment as the scenes get it: hits harder, and the spectrum with more
/// between its quiet and its loud, the wilder it is to be.
fn lively(mut moment: Moment, wild: f32) -> Moment {
    let harder = 0.6 + 0.75 * wild;
    moment.kick *= harder;
    moment.snare *= harder;
    let lift = 1.0 + 0.3 * wild * moment.pulse().min(1.0);
    for band in &mut moment.bands {
        *band = (band.powf(1.0 + 0.25 * wild) * (1.0 + 0.1 * wild) * lift).min(1.25);
    }
    moment
}

/// The wave being heard, starting where it rises through the middle so it
/// stands still from frame to frame, and as tall for quiet songs as loud.
fn steady_wave(tap: &AudioTap, lag: usize, sounding: bool) -> [f32; WAVE] {
    let mut out = [0.0; WAVE];
    if !sounding {
        return out;
    }
    let samples = tap.window(WAVE * 3, lag);
    let start = (1..WAVE)
        .filter(|at| samples[at - 1] <= 0.0 && samples[*at] > 0.0)
        // The steepest rise is the same one a frame later.
        .max_by(|a, b| {
            let rise = |at: usize| samples[at + 8] - samples[at];
            rise(*a).total_cmp(&rise(*b))
        })
        .unwrap_or(0);
    let shown = &samples[start..start + WAVE * 2];
    let loudest = shown.iter().fold(0.12f32, |most, s| most.max(s.abs()));
    for (slot, pair) in out.iter_mut().zip(shown.chunks_exact(2)) {
        *slot = (pair[0] + pair[1]) * 0.5 / loudest;
    }
    out
}

/// The spectrum, drawn out to `WAVE` points without corners.
pub(crate) fn smooth_bands(bands: &[f32; BANDS]) -> [f32; WAVE] {
    std::array::from_fn(|index| {
        let place = index as f32 / (WAVE - 1) as f32 * (BANDS - 1) as f32;
        let at = place as usize;
        let part = place.fract();
        let part = part * part * (3.0 - 2.0 * part);
        let next = bands[(at + 1).min(BANDS - 1)];
        bands[at] + (next - bands[at]) * part
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(beat: f64) -> Moment {
        Moment {
            beat,
            bar: (beat.rem_euclid(4.0) / 4.0) as f32,
            ..Moment::default()
        }
    }

    const WISHES: Wishes = Wishes {
        bars: 8,
        hold: false,
    };

    #[test]
    fn scenes_have_names_of_their_own() {
        for (at, scene) in SCENES.iter().enumerate() {
            assert_eq!(scene_named(scene.key), Some(at));
            assert!(scene.source.contains("vec3 scene(vec2 p)"), "{}", scene.key);
        }
        assert_eq!(scene_named("nothing"), None);
    }

    #[test]
    fn scenes_change_as_a_bar_begins() {
        let mut director = Director::new(0);
        let mut changes = Vec::new();
        let mut scene = director.scene;
        for step in 0..60 * 200 {
            let beat = f64::from(step) / 60.0 * 2.0;
            director.step(&moment(beat), WISHES);
            if director.scene != scene {
                changes.push((beat, director.scene));
                scene = director.scene;
            }
        }
        assert!(changes.len() >= 11, "{changes:?}");
        for (beat, _) in &changes {
            assert!(beat.rem_euclid(4.0) < 0.05, "a change at beat {beat}");
        }
        let seen: std::collections::BTreeSet<_> =
            changes.iter().take(10).map(|(_, scene)| scene).collect();
        assert!(seen.len() >= 9, "every scene has its turn: {changes:?}");
    }

    #[test]
    fn a_drop_changes_the_scene_at_once_and_holding_keeps_it() {
        let mut director = Director::new(2);
        director.step(&moment(1.0), WISHES);
        director.step(&moment(9.3), WISHES);
        let dropped = Moment {
            drop: 1.0,
            ..moment(9.4)
        };
        let mut held = Director::new(2);
        held.step(&moment(9.3), WISHES);
        held.step(
            &dropped,
            Wishes {
                hold: true,
                ..WISHES
            },
        );
        assert_eq!(held.scene, 2);
        director.step(&dropped, WISHES);
        assert_ne!(director.scene, 2);
        let leaving = director.leaving(9.9).expect("the old one is leaving");
        assert_eq!(leaving.scene, 2);
        assert!((leaving.done - 0.5).abs() < 0.01);
        director.step(&moment(10.6), WISHES);
        assert_eq!(director.leaving(10.6), None);
    }

    #[test]
    fn choosing_a_scene_shows_it() {
        let mut pulse = Pulse::default();
        pulse.start_with(3);
        pulse.step_scene(-4);
        assert_eq!(pulse.scene(), SCENES.len() - 1);
        pulse.step_scene(1);
        assert_eq!(pulse.scene(), 0);
    }

    #[test]
    fn the_wave_stands_still_and_fills_its_height() {
        let tap = AudioTap::default();
        let hum: Vec<f64> = (0..44_100)
            .flat_map(|index| {
                let sample = (std::f64::consts::TAU * 220.0 * f64::from(index) / 44_100.0).sin();
                [sample * 0.2, sample * 0.2]
            })
            .collect();
        tap.push(&hum, 1.0);
        let one = steady_wave(&tap, 2000, true);
        let two = steady_wave(&tap, 1265, true);
        assert!(one.iter().fold(0.0f32, |most, s| most.max(*s)) > 0.9);
        for (a, b) in one.iter().zip(two) {
            assert!((a - b).abs() < 0.15, "{a} {b}");
        }
        assert_eq!(steady_wave(&tap, 2000, false), [0.0; WAVE]);
    }
}
