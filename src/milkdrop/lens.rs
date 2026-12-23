//! The last step of a MilkDrop frame: the finished picture seen through a
//! lens that jumps and glows with the beat, whatever the preset does.
//! projectM never sees it, so it doesn't build up from frame to frame.

use eframe::glow::{self, HasContext};

use crate::pulse::beat::Jolt;

const VERTEX: &str = "#version 330 core
out vec2 at;
void main() {
    at = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
    gl_Position = vec4(at * 2.0 - 1.0, 0.0, 1.0);
}
";

const FRAGMENT: &str = "#version 330 core
uniform sampler2D picture;
uniform vec3 bend;
// Aside, over, and round the colours.
uniform vec4 knock;
uniform vec2 blocks;
in vec2 at;
out vec4 colour;

vec3 look(vec2 from, float wider) {
    vec2 place = 0.5 + from * wider;
    // A smaller inner resolution keeps its hard pixels.
    if (blocks.x > 0.0) place = (floor(place * blocks) + 0.5) / blocks;
    // Past an edge the picture goes on, mirrored.
    place = 1.0 - abs(1.0 - mod(place, 2.0));
    return texture(picture, place).rgb;
}

void main() {
    vec2 from = at - 0.5;
    float out_there = dot(from, from);
    vec2 size = vec2(textureSize(picture, 0));
    float wide = size.x / size.y;
    float s = sin(knock.z), o = cos(knock.z);
    from.x *= wide;
    from = mat2(o, s, -s, o) * from;
    from.x /= wide;
    // The middle comes closest.
    from = from * (1.0 - bend.x * (1.15 - out_there)) + knock.xy;
    float split = bend.z * out_there * 4.0;
    vec3 c = look(from, 1.0);
    if (split > 0.0) {
        c.r = look(from, 1.0 + split).r;
        c.b = look(from, 1.0 - split).b;
    }
    const vec3 k = vec3(0.57735);
    float t = sin(knock.w), n = cos(knock.w);
    c = c * n + cross(k, c) * t + k * dot(k, c) * (1.0 - n);
    // Brighter without going past white.
    // Dark pictures flash most; one that is bright already is left some shape.
    c = clamp(c, 0.0, 1.0);
    float room = 1.0 - dot(c, vec3(0.3, 0.59, 0.11));
    if (bend.y > 0.0) c = 1.0 - pow(1.0 - c, vec3(1.0 + bend.y * room));
    else c *= 1.0 + bend.y;
    float grey = dot(c, vec3(0.3, 0.59, 0.11));
    c = mix(vec3(grey), c, 1.0 + max(bend.y, 0.0) * 0.35);
    colour = vec4(clamp(c, 0.0, 1.0), 1.0);
}
";

/// The program that draws it. Freed by [`Lens::free`], while the context is
/// current.
pub struct Lens {
    program: glow::Program,
    corners: glow::VertexArray,
    bend: Option<glow::UniformLocation>,
    knock: Option<glow::UniformLocation>,
    blocks: Option<glow::UniformLocation>,
}

impl Lens {
    /// `None` when the driver won't take it; the picture then goes without.
    pub fn new(gl: &glow::Context) -> Option<Self> {
        // SAFETY: the context is current; plain GL calls on new objects.
        unsafe {
            let program = gl.create_program().ok()?;
            for (kind, source) in [
                (glow::VERTEX_SHADER, VERTEX),
                (glow::FRAGMENT_SHADER, FRAGMENT),
            ] {
                let Ok(shader) = gl.create_shader(kind) else {
                    gl.delete_program(program);
                    return None;
                };
                gl.shader_source(shader, source);
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    log::warn!("MilkDrop's lens: {}", gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(program);
            let corners = gl.create_vertex_array().ok();
            let (true, Some(corners)) = (gl.get_program_link_status(program), corners) else {
                log::warn!("MilkDrop's lens: {}", gl.get_program_info_log(program));
                gl.delete_program(program);
                return None;
            };
            Some(Self {
                bend: gl.get_uniform_location(program, "bend"),
                knock: gl.get_uniform_location(program, "knock"),
                blocks: gl.get_uniform_location(program, "blocks"),
                program,
                corners,
            })
        }
    }

    /// Draws `picture` over the viewport of the framebuffer that is bound.
    /// `blocks` is the picture's size when its pixels are to stay hard.
    pub fn draw(
        &self,
        gl: &glow::Context,
        picture: glow::Texture,
        jolt: Jolt,
        blocks: Option<[u32; 2]>,
    ) {
        let [across, down] = blocks.unwrap_or([0, 0]);
        // SAFETY: the context is current and the objects are live.
        unsafe {
            let blending = gl.is_enabled(glow::BLEND);
            gl.disable(glow::BLEND);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.corners));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(picture));
            // projectM leaves samplers bound, which would decide instead of
            // the texture how it is read.
            gl.bind_sampler(0, None);
            gl.uniform_3_f32(self.bend.as_ref(), jolt.punch, jolt.glow, jolt.split);
            let [x, y] = jolt.shift;
            gl.uniform_4_f32(self.knock.as_ref(), x, y, jolt.tilt, jolt.hue);
            gl.uniform_2_f32(self.blocks.as_ref(), across as f32, down as f32);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_vertex_array(None);
            gl.use_program(None);
            if blending {
                gl.enable(glow::BLEND);
            }
        }
    }

    pub fn free(self, gl: &glow::Context) {
        // SAFETY: the context is current and the objects are this lens's.
        unsafe {
            gl.delete_program(self.program);
            gl.delete_vertex_array(self.corners);
        }
    }
}
