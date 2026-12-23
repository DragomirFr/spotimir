//! Draws the scenes with the window's own OpenGL context.
//!
//! A scene is a fragment shader over the whole picture that can read its own
//! last frame, which is how trails, smoke and echoes come about. The result
//! gets a glow, then goes to the window.

use std::collections::HashMap;
use std::time::Instant;

use eframe::egui_glow::Painter;
use eframe::glow::{self, HasContext};

use super::beat::BANDS;
use super::{Frame, SCENES, WAVE, smooth_bands};

/// Rows of the spectrum's past: about four seconds.
const PAST: usize = 256;
const PAST_STEP: f32 = 1.0 / 60.0;
/// The tallest picture drawn; larger windows stretch it.
const TALLEST: f32 = 1440.0;
/// The shares of the full resolution there are.
const SCALES: [f32; 6] = [1.0, 0.85, 0.7, 0.55, 0.42, 0.32];

const COMMON: &str = include_str!("shaders/common.glsl");
const VERTEX: &str = include_str!("shaders/vertex.glsl");
const SCENE_MAIN: &str = include_str!("shaders/scene_main.glsl");
const JOIN: &str = include_str!("shaders/join.glsl");
const BLUR: &str = include_str!("shaders/blur.glsl");
const FINISH: &str = include_str!("shaders/finish.glsl");

/// A texture that can be drawn into.
struct Target {
    texture: glow::Texture,
    framebuffer: glow::Framebuffer,
    width: i32,
    height: i32,
}

/// A program, and where its uniforms are.
struct Program {
    program: glow::Program,
    places: HashMap<&'static str, Option<glow::UniformLocation>>,
}

/// A program the driver may still be compiling.
struct Started {
    program: glow::Program,
    shaders: [glow::Shader; 2],
}

/// A scene being got ready: the driver may still be at it.
enum Making {
    Compiling(Started, Instant),
    Ready(Program),
    Failed,
}

/// One scene at work: the frame it draws and the one before.
struct Stage {
    scene: usize,
    seed: f32,
    targets: [Target; 2],
    /// Which of the two holds the newest frame.
    newest: usize,
}

/// Finds the resolution the computer keeps up with, for each scene.
#[derive(Clone, Copy, Debug)]
struct Pace {
    level: usize,
    usual: f32,
    frames: u32,
}

impl Pace {
    fn new(scale: f32) -> Self {
        let level = SCALES
            .iter()
            .position(|one| *one <= scale)
            .unwrap_or_default();
        Self {
            level,
            usual: 0.0,
            frames: 0,
        }
    }

    /// Notes how long a frame took against how long it may; whether the
    /// resolution changed.
    fn note(&mut self, seconds: f32, pace: f32) -> bool {
        // The first frames of a scene are never typical.
        self.frames += 1;
        if self.frames < 30 {
            self.usual = pace;
            return false;
        }
        self.usual += (seconds.min(0.1) - self.usual) * 0.04;
        if self.usual > pace * 1.45 && self.level + 1 < SCALES.len() {
            self.level += 1;
            self.frames = 0;
            return true;
        }
        false
    }
}

pub struct Engine {
    header: String,
    /// Textures that hold more light than white; without them, plain ones.
    deep: bool,
    vao: glow::VertexArray,
    sound: glow::Texture,
    past: glow::Texture,
    row: usize,
    since_row: f32,
    scenes: HashMap<usize, Making>,
    paces: Vec<Pace>,
    join: Program,
    blur: Program,
    finish: Program,
    stage: Option<Stage>,
    leaving: Option<Stage>,
    joined: Option<Target>,
    /// The glow at a quarter, an eighth and a sixteenth of the size, each
    /// with one to blur by way of.
    glows: Vec<[Target; 2]>,
    size: (i32, i32),
    began: Instant,
}

unsafe fn shader(
    gl: &glow::Context,
    program: glow::Program,
    kind: u32,
    source: &str,
) -> Result<glow::Shader, String> {
    // SAFETY: the caller has the context current.
    unsafe {
        let shader = gl.create_shader(kind)?;
        gl.shader_source(shader, source);
        gl.compile_shader(shader);
        gl.attach_shader(program, shader);
        Ok(shader)
    }
}

unsafe fn start_program(
    gl: &glow::Context,
    header: &str,
    fragment: &[&str],
) -> Result<Started, String> {
    // SAFETY: the caller has the context current.
    unsafe {
        let program = gl.create_program()?;
        let vertex = shader(
            gl,
            program,
            glow::VERTEX_SHADER,
            &format!("{header}\n{VERTEX}"),
        )?;
        let source = format!("{header}\n{}", fragment.join("\n#line 1\n"));
        let fragment = shader(gl, program, glow::FRAGMENT_SHADER, &source)?;
        gl.link_program(program);
        Ok(Started {
            program,
            shaders: [vertex, fragment],
        })
    }
}

unsafe fn finish_program(gl: &glow::Context, started: &Started) -> Result<Program, String> {
    let program = started.program;
    // SAFETY: the caller has the context current.
    unsafe {
        if !gl.get_program_link_status(program) {
            let mut why = gl.get_program_info_log(program);
            for shader in started.shaders {
                why.push_str(&gl.get_shader_info_log(shader));
                gl.delete_shader(shader);
            }
            gl.delete_program(program);
            return Err(why);
        }
        for shader in started.shaders {
            gl.delete_shader(shader);
        }
        Ok(Program {
            program,
            places: HashMap::new(),
        })
    }
}

impl Program {
    unsafe fn place(
        &mut self,
        gl: &glow::Context,
        name: &'static str,
    ) -> Option<&glow::UniformLocation> {
        let program = self.program;
        self.places
            .entry(name)
            // SAFETY: the caller has the context current.
            .or_insert_with(|| unsafe { gl.get_uniform_location(program, name) })
            .as_ref()
    }

    unsafe fn float(&mut self, gl: &glow::Context, name: &'static str, value: f32) {
        // SAFETY: the caller has the context current and this program in use.
        unsafe { gl.uniform_1_f32(self.place(gl, name), value) }
    }

    unsafe fn pair(&mut self, gl: &glow::Context, name: &'static str, x: f32, y: f32) {
        // SAFETY: as above.
        unsafe { gl.uniform_2_f32(self.place(gl, name), x, y) }
    }

    unsafe fn whole(&mut self, gl: &glow::Context, name: &'static str, value: i32) {
        // SAFETY: as above.
        unsafe { gl.uniform_1_i32(self.place(gl, name), value) }
    }

    /// Has the sampler `name` read `texture` through unit `unit`.
    unsafe fn texture(
        &mut self,
        gl: &glow::Context,
        name: &'static str,
        unit: u32,
        texture: Option<glow::Texture>,
    ) {
        // SAFETY: as above.
        unsafe {
            gl.active_texture(glow::TEXTURE0 + unit);
            gl.bind_texture(glow::TEXTURE_2D, texture);
            gl.uniform_1_i32(self.place(gl, name), unit as i32);
        }
    }
}

fn bytes(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_ne_bytes())
        .collect()
}

unsafe fn data_texture(
    gl: &glow::Context,
    width: usize,
    height: usize,
    round: bool,
) -> Result<glow::Texture, String> {
    // SAFETY: the caller has the context current; the data is as large as
    // the size says.
    unsafe {
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::R16F as i32,
            width as i32,
            height as i32,
            0,
            glow::RED,
            glow::FLOAT,
            glow::PixelUnpackData::Slice(Some(&bytes(&vec![0.0; width * height]))),
        );
        let linear = glow::LINEAR as i32;
        let edge = glow::CLAMP_TO_EDGE as i32;
        let down = if round { glow::REPEAT as i32 } else { edge };
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, linear);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, linear);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, edge);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, down);
        Ok(texture)
    }
}

impl Engine {
    /// Makes what every scene needs. The context must be current.
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        let version = gl.version();
        let header = if version.is_embedded {
            "#version 300 es"
        } else if (version.major, version.minor) >= (3, 2) {
            "#version 150"
        } else {
            "#version 130"
        };
        if version.major < 3 {
            return Err(format!("OpenGL {}.{}", version.major, version.minor));
        }
        // SAFETY: called from a paint callback, where the context is current.
        unsafe {
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let ready = |fragment: &str| {
                start_program(gl, header, &[fragment])
                    .and_then(|started| finish_program(gl, &started))
            };
            let mut new = Self {
                header: header.to_owned(),
                deep: true,
                vao: gl.create_vertex_array()?,
                sound: data_texture(gl, WAVE, 2, false)?,
                past: data_texture(gl, BANDS, PAST, true)?,
                row: 0,
                since_row: 0.0,
                scenes: HashMap::new(),
                paces: SCENES.iter().map(|scene| Pace::new(scene.scale)).collect(),
                join: ready(JOIN)?,
                blur: ready(BLUR)?,
                finish: ready(FINISH)?,
                stage: None,
                leaving: None,
                joined: None,
                glows: Vec::new(),
                size: (0, 0),
                began: Instant::now(),
            };
            // Phones and old cards may not draw into deep textures.
            match new.target(gl, 16, 16) {
                Ok(target) => target.destroy(gl),
                Err(_) => {
                    new.deep = false;
                    new.target(gl, 16, 16)?.destroy(gl);
                }
            }
            Ok(new)
        }
    }

    unsafe fn target(&self, gl: &glow::Context, width: i32, height: i32) -> Result<Target, String> {
        let (inner, kind) = if self.deep {
            (glow::RGBA16F, glow::HALF_FLOAT)
        } else {
            (glow::RGBA8, glow::UNSIGNED_BYTE)
        };
        // SAFETY: the caller has the context current.
        unsafe {
            let texture = gl.create_texture()?;
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                inner as i32,
                width,
                height,
                0,
                glow::RGBA,
                kind,
                glow::PixelUnpackData::Slice(None),
            );
            for (what, how) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::MIRRORED_REPEAT),
                (glow::TEXTURE_WRAP_T, glow::MIRRORED_REPEAT),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, what, how as i32);
            }
            let framebuffer = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let target = Target {
                texture,
                framebuffer,
                width,
                height,
            };
            if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                target.destroy(gl);
                return Err("no framebuffer to draw into".into());
            }
            gl.disable(glow::SCISSOR_TEST);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            Ok(target)
        }
    }

    /// Has the driver start on a scene, without waiting for it.
    unsafe fn prepare(&mut self, gl: &glow::Context, scene: usize) {
        if self.scenes.contains_key(&scene) {
            return;
        }
        let source = scene_source(scene);
        // SAFETY: the caller has the context current.
        let started =
            unsafe { start_program(gl, &self.header, &[COMMON, &source, SCENE_MAIN]) };
        let making = match started {
            Ok(started) => Making::Compiling(started, Instant::now()),
            Err(error) => {
                log::warn!("Pulse's {}: {error}", SCENES[scene].name);
                Making::Failed
            }
        };
        self.scenes.insert(scene, making);
    }

    /// The scene's program, waiting for the driver if it has to.
    unsafe fn ready(&mut self, gl: &glow::Context, scene: usize) -> Option<&mut Program> {
        // SAFETY: the caller has the context current.
        unsafe { self.prepare(gl, scene) };
        let making = self.scenes.get_mut(&scene)?;
        if let Making::Compiling(started, since) = making {
            // SAFETY: as above.
            *making = match unsafe { finish_program(gl, started) } {
                Ok(program) => {
                    log::debug!(
                        "Pulse: {} was ready within {:?}",
                        SCENES[scene].name,
                        since.elapsed()
                    );
                    Making::Ready(program)
                }
                Err(error) => {
                    log::warn!("Pulse's {} doesn't compile: {error}", SCENES[scene].name);
                    Making::Failed
                }
            };
        }
        match making {
            Making::Ready(program) => Some(program),
            _ => None,
        }
    }

    unsafe fn stage(
        &self,
        gl: &glow::Context,
        scene: usize,
        seed: f32,
        size: (i32, i32),
    ) -> Result<Stage, String> {
        // SAFETY: the caller has the context current.
        unsafe {
            Ok(Stage {
                scene,
                seed,
                targets: [
                    self.target(gl, size.0, size.1)?,
                    self.target(gl, size.0, size.1)?,
                ],
                newest: 0,
            })
        }
    }

    /// Gives `stage` another resolution and keeps its picture.
    unsafe fn resize(
        &self,
        gl: &glow::Context,
        stage: &mut Stage,
        size: (i32, i32),
    ) -> Result<(), String> {
        let old = &stage.targets[stage.newest];
        if (old.width, old.height) == size {
            return Ok(());
        }
        // SAFETY: the caller has the context current; the old objects are
        // this engine's own and not used after.
        unsafe {
            let new = [
                self.target(gl, size.0, size.1)?,
                self.target(gl, size.0, size.1)?,
            ];
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(old.framebuffer));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(new[0].framebuffer));
            gl.blit_framebuffer(
                0,
                0,
                old.width,
                old.height,
                0,
                0,
                size.0,
                size.1,
                glow::COLOR_BUFFER_BIT,
                glow::LINEAR,
            );
            for target in std::mem::replace(&mut stage.targets, new) {
                target.destroy(gl);
            }
        }
        stage.newest = 0;
        Ok(())
    }

    /// Draws the next frame of `stage`; `false` if its scene can't be.
    unsafe fn act(
        &mut self,
        gl: &glow::Context,
        stage: &mut Stage,
        frame: &Frame,
        cover: Option<glow::Texture>,
    ) -> bool {
        let (sound, past, row) = (self.sound, self.past, self.row);
        // SAFETY: the caller has the context current.
        unsafe {
            let Some(program) = self.ready(gl, stage.scene) else {
                return false;
            };
            let old = stage.newest;
            let new = 1 - old;
            let target = &stage.targets[new];
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.framebuffer));
            gl.viewport(0, 0, target.width, target.height);
            gl.use_program(Some(program.program));
            let moment = &frame.moment;
            program.pair(gl, "uRes", target.width as f32, target.height as f32);
            for (name, value) in [
                ("uTime", frame.time),
                ("uDt", frame.seconds),
                // Whole turns of every length the scenes count in, so
                // nothing jumps when it starts over.
                ("uBeat", moment.beat.rem_euclid(1536.0) as f32),
                ("uBar", moment.bar),
                ("uSure", moment.sure),
                ("uKick", moment.kick),
                ("uSnare", moment.snare),
                ("uHat", moment.hat),
                ("uBass", moment.bass),
                ("uMid", moment.mid),
                ("uHigh", moment.high),
                ("uEnergy", moment.energy),
                ("uDrop", moment.drop),
                ("uBuild", moment.build),
                ("uSeed", stage.seed),
                ("uWild", frame.wild),
                ("uHasCover", if cover.is_some() { 1.0 } else { 0.0 }),
                ("uPast", (row as f32 + 0.5) / PAST as f32),
            ] {
                program.float(gl, name, value);
            }
            let colours: Vec<f32> = frame.colours.iter().flatten().copied().collect();
            gl.uniform_3_f32_slice(program.place(gl, "uPal[0]"), &colours);
            program.texture(gl, "uSound", 0, Some(sound));
            program.texture(gl, "uHistory", 1, Some(past));
            program.texture(gl, "uPrev", 2, Some(stage.targets[old].texture));
            program.texture(gl, "uCover", 3, cover.or(Some(sound)));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            stage.newest = new;
        }
        true
    }

    unsafe fn hear(&mut self, gl: &glow::Context, frame: &Frame) {
        // SAFETY: the caller has the context current; every slice is as
        // large as the size given with it.
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.sound));
            let mut rows = smooth_bands(&frame.moment.bands).to_vec();
            rows.extend_from_slice(&frame.wave);
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                WAVE as i32,
                2,
                glow::RED,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(Some(&bytes(&rows))),
            );
            gl.bind_texture(glow::TEXTURE_2D, Some(self.past));
            self.since_row += frame.seconds;
            let mut rows = 0;
            while self.since_row >= PAST_STEP && rows < 8 {
                self.since_row -= PAST_STEP;
                self.row = (self.row + 1) % PAST;
                rows += 1;
                gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    self.row as i32,
                    BANDS as i32,
                    1,
                    glow::RED,
                    glow::FLOAT,
                    glow::PixelUnpackData::Slice(Some(&bytes(&frame.moment.bands))),
                );
            }
        }
    }

    /// Draws `frame` where `info` says.
    pub fn draw(
        &mut self,
        frame: &Frame,
        info: &egui::PaintCallbackInfo,
        painter: &Painter,
    ) -> Result<(), String> {
        let gl = painter.gl();
        let view = info.viewport_in_pixels();
        if view.width_px <= 0 || view.height_px <= 0 {
            return Ok(());
        }
        // SAFETY: the painter calls this with its context current. All
        // objects are this engine's own, and what of egui's state changes
        // here is put back below or by the painter itself.
        unsafe {
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            if !gl.version().is_embedded {
                gl.disable(glow::FRAMEBUFFER_SRGB);
            }
            gl.bind_vertex_array(Some(self.vao));
            let drawn = self.picture(gl, frame, painter, (view.width_px, view.height_px));
            gl.bind_framebuffer(glow::FRAMEBUFFER, painter.intermediate_fbo());
            gl.viewport(
                view.left_px,
                view.from_bottom_px,
                view.width_px,
                view.height_px,
            );
            let clip = info.clip_rect_in_pixels();
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(
                clip.left_px,
                clip.from_bottom_px,
                clip.width_px,
                clip.height_px,
            );
            let result = drawn.map(|picture| {
                let finish = &mut self.finish;
                gl.use_program(Some(finish.program));
                finish.pair(gl, "uRes", view.width_px as f32, view.height_px as f32);
                finish.float(gl, "uTime", frame.time);
                let jolt = frame.jolt;
                finish.float(gl, "uPunch", jolt.punch);
                finish.pair(gl, "uShift", jolt.shift[0], jolt.shift[1]);
                finish.float(gl, "uTilt", jolt.tilt);
                finish.float(gl, "uHue", jolt.hue);
                finish.float(gl, "uFlash", jolt.glow);
                finish.float(gl, "uSplit", jolt.split);
                finish.float(gl, "uLight", frame.light);
                finish.texture(gl, "uPicture", 0, Some(picture));
                for (unit, name) in ["uGlow0", "uGlow1", "uGlow2"].into_iter().enumerate() {
                    let glow = self.glows.get(unit).map(|glow| glow[0].texture);
                    finish.texture(gl, name, unit as u32 + 1, glow);
                }
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            });
            for unit in 0..4 {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            gl.active_texture(glow::TEXTURE0);
            gl.bind_vertex_array(None);
            gl.use_program(None);
            result
        }
    }

    /// The scene, the change to it and its glow, up to the last step.
    unsafe fn picture(
        &mut self,
        gl: &glow::Context,
        frame: &Frame,
        painter: &Painter,
        window: (i32, i32),
    ) -> Result<glow::Texture, String> {
        let scene = frame.scene.min(SCENES.len() - 1);
        // SAFETY: the caller has the context current.
        unsafe {
            self.hear(gl, frame);
            let full = (TALLEST / window.1 as f32).min(1.0);
            let sized = |share: f32| {
                let share = full * share;
                (
                    ((window.0 as f32 * share) as i32).max(16),
                    ((window.1 as f32 * share) as i32).max(16),
                )
            };
            let pace = if frame.pace > 0.0 {
                frame.pace
            } else {
                1.0 / 60.0
            };
            if frame.detail.is_none() && frame.leaving.is_none() {
                if self.paces[scene].note(frame.seconds, pace) {
                    log::info!(
                        "Pulse: {} is drawn at {} of the size now",
                        SCENES[scene].name,
                        SCALES[self.paces[scene].level]
                    );
                }
            }
            let share = |engine: &Self, scene: usize| match frame.detail {
                Some(detail) => detail,
                None => SCALES[engine.paces[scene].level],
            };
            let size = sized(share(self, scene));

            // Whichever scene took its place, the old one goes on beside it.
            if self
                .stage
                .as_ref()
                .is_none_or(|stage| (stage.scene, stage.seed) != (scene, frame.seed))
            {
                let new = self.stage(gl, scene, frame.seed, size)?;
                let old = self.stage.replace(new);
                if let Some(gone) = std::mem::replace(&mut self.leaving, old) {
                    gone.destroy(gl);
                }
            }
            if frame.leaving.is_none()
                && let Some(gone) = self.leaving.take()
            {
                gone.destroy(gl);
            }
            let cover = frame.cover.and_then(|id| painter.texture(id));

            let mut stage = self.stage.take().ok_or("no stage")?;
            self.resize(gl, &mut stage, size)?;
            let shown = self.act(gl, &mut stage, frame, cover);
            let mut picture = stage.targets[stage.newest].texture;
            if let Some(leaving) = frame.leaving
                && let Some(mut old) = self.leaving.take()
            {
                self.act(gl, &mut old, frame, cover);
                let joined = match self.joined.take() {
                    Some(joined) if (joined.width, joined.height) == size => joined,
                    other => {
                        if let Some(other) = other {
                            other.destroy(gl);
                        }
                        self.target(gl, size.0, size.1)?
                    }
                };
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(joined.framebuffer));
                gl.viewport(0, 0, size.0, size.1);
                let join = &mut self.join;
                gl.use_program(Some(join.program));
                join.texture(gl, "uFrom", 0, Some(old.targets[old.newest].texture));
                join.texture(gl, "uTo", 1, Some(picture));
                join.float(gl, "uMix", if shown { leaving.done } else { 0.0 });
                join.whole(gl, "uWay", leaving.way);
                join.float(gl, "uAspect", size.0 as f32 / size.1 as f32);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                picture = joined.texture;
                self.joined = Some(joined);
                self.leaving = Some(old);
            }
            self.stage = Some(stage);
            self.glow(gl, picture, sized(1.0))?;

            // Get the next one ready while nothing else happens, but not in
            // the first second, which has its own to compile.
            if frame.leaving.is_none() && self.began.elapsed().as_secs() >= 2 {
                self.prepare(gl, frame.coming.min(SCENES.len() - 1));
            }
            Ok(picture)
        }
    }

    unsafe fn glow(
        &mut self,
        gl: &glow::Context,
        picture: glow::Texture,
        size: (i32, i32),
    ) -> Result<(), String> {
        // SAFETY: the caller has the context current.
        unsafe {
            if self.size != size || self.glows.is_empty() {
                for target in self.glows.drain(..).flatten() {
                    target.destroy(gl);
                }
                for part in [4, 8, 16] {
                    let (width, height) = ((size.0 / part).max(4), (size.1 / part).max(4));
                    let pair = [
                        self.target(gl, width, height)?,
                        self.target(gl, width, height)?,
                    ];
                    self.glows.push(pair);
                }
                self.size = size;
            }
            let blur = &mut self.blur;
            gl.use_program(Some(blur.program));
            let mut from = picture;
            for (index, [one, two]) in self.glows.iter().enumerate() {
                let (width, height) = (one.width as f32, one.height as f32);
                for (target, source, reach, threshold) in [
                    (two, from, 0.5, if index == 0 { 0.45 } else { 0.0 }),
                    (one, two.texture, 1.5, 0.0),
                ] {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.framebuffer));
                    gl.viewport(0, 0, target.width, target.height);
                    blur.texture(gl, "uPicture", 0, Some(source));
                    blur.pair(gl, "uStep", reach / width, reach / height);
                    blur.float(gl, "uThreshold", threshold);
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                }
                from = one.texture;
            }
            Ok(())
        }
    }

    /// Frees everything. The context must be current.
    pub fn destroy(mut self, gl: &glow::Context) {
        // SAFETY: called from a paint callback, where the context is
        // current; nothing is used after.
        unsafe {
            for making in std::mem::take(&mut self.scenes).into_values() {
                match making {
                    Making::Compiling(started, _) => {
                        for shader in started.shaders {
                            gl.delete_shader(shader);
                        }
                        gl.delete_program(started.program);
                    }
                    Making::Ready(program) => gl.delete_program(program.program),
                    Making::Failed => {}
                }
            }
            for program in [&self.join, &self.blur, &self.finish] {
                gl.delete_program(program.program);
            }
            for stage in [self.stage.take(), self.leaving.take()].into_iter().flatten() {
                stage.destroy(gl);
            }
            if let Some(joined) = self.joined.take() {
                joined.destroy(gl);
            }
            for target in self.glows.drain(..).flatten() {
                target.destroy(gl);
            }
            gl.delete_texture(self.sound);
            gl.delete_texture(self.past);
            gl.delete_vertex_array(self.vao);
        }
    }
}

/// A scene's shader; a demo reads it from the folder in
/// `SPOTIMIR_PULSE_SHADERS`, to try changes without building.
fn scene_source(scene: usize) -> std::borrow::Cow<'static, str> {
    let scene = &SCENES[scene];
    #[cfg(feature = "demo")]
    if let Some(folder) = std::env::var_os("SPOTIMIR_PULSE_SHADERS")
        && let Ok(source) = std::fs::read_to_string(
            std::path::Path::new(&folder).join(format!("{}.glsl", scene.key)),
        )
    {
        return source.into();
    }
    scene.source.into()
}

impl Target {
    unsafe fn destroy(self, gl: &glow::Context) {
        // SAFETY: the caller has the context current.
        unsafe {
            gl.delete_framebuffer(self.framebuffer);
            gl.delete_texture(self.texture);
        }
    }
}

impl Stage {
    unsafe fn destroy(self, gl: &glow::Context) {
        for target in self.targets {
            // SAFETY: the caller has the context current.
            unsafe { target.destroy(gl) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_scene_loses_resolution_and_a_quick_one_keeps_it() {
        let mut quick = Pace::new(1.0);
        let mut slow = Pace::new(0.75);
        assert_eq!(SCALES[slow.level], 0.7);
        for _ in 0..600 {
            quick.note(1.0 / 60.0, 1.0 / 60.0);
            slow.note(1.0 / 25.0, 1.0 / 60.0);
        }
        assert_eq!(quick.level, 0);
        assert_eq!(slow.level, SCALES.len() - 1);
        // One slow moment is not a slow computer.
        quick.note(0.1, 1.0 / 60.0);
        assert_eq!(quick.level, 0);
    }
}
