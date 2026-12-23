precision highp float;
precision highp int;

// The size of the picture, in pixels.
uniform vec2 uRes;
uniform float uTime;
// Seconds since the last frame.
uniform float uDt;
// Beats counted so far: whole on the beat.
uniform float uBeat;
// Where in the bar of four beats, 0 to 1.
uniform float uBar;
// How sure the beat is, 0 to 1.
uniform float uSure;
uniform float uKick, uSnare, uHat;
uniform float uBass, uMid, uHigh, uEnergy;
// 1 as the bass comes back, fading; and the tension before it.
uniform float uDrop, uBuild;
uniform float uSeed;
// How wild to be: 0.4 calm, 1 usual, 1.5 wild.
uniform float uWild;
uniform vec3 uPal[5];
// Row 0 the spectrum, row 1 the wave.
uniform sampler2D uSound;
// The spectrum over the last seconds, newest at uPast.
uniform sampler2D uHistory;
uniform float uPast;
uniform sampler2D uPrev;
uniform sampler2D uCover;
uniform float uHasCover;

in vec2 vUv;
out vec4 outColour;

const float PI = 3.14159265;
const float TAU = 6.2831853;

mat2 rot(float a) { float c = cos(a), s = sin(a); return mat2(c, -s, s, c); }
float sat(float x) { return clamp(x, 0.0, 1.0); }

float hash1(float n) { return fract(sin(n * 127.1 + 11.7) * 43758.5453); }
float hash(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
vec2 hash2(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.xx + q.yz) * q.zy);
}
float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1, 0)), u.x),
               mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), u.x), u.y);
}
float fbm(vec2 p) {
    float sum = 0.0, part = 0.5;
    for (int i = 0; i < 5; i++) {
        sum += part * noise(p);
        p = mat2(1.6, 1.2, -1.2, 1.6) * p + 3.7;
        part *= 0.5;
    }
    return sum;
}
// Which way noise swirls: never bunches up or thins out.
vec2 curl(vec2 p) {
    const float e = 0.08;
    return vec2(noise(p + vec2(0, e)) - noise(p - vec2(0, e)),
                noise(p - vec2(e, 0)) - noise(p + vec2(e, 0))) / (2.0 * e);
}

// The palette as a loop, 0 to 1.
vec3 pal(float t) {
    float x = fract(t) * 5.0;
    int i = int(x);
    float f = smoothstep(0.0, 1.0, x - float(i));
    return mix(uPal[i], uPal[i == 4 ? 0 : i + 1], f);
}
// The spectrum, bass at 0 and treble at 1.
float spec(float x) { return texture(uSound, vec2(clamp(x, 0.0, 1.0), 0.25)).r; }
// The wave, -1 to 1.
float wave(float x) { return texture(uSound, vec2(clamp(x, 0.0, 1.0), 0.75)).r; }
// The spectrum `ago` looks back, 0 to 1.
float past(float x, float ago) {
    return texture(uHistory, vec2(clamp(x, 0.004, 0.996), fract(uPast - clamp(ago, 0.0, 0.97)))).r;
}
// Moves on by one with every beat: fast off the beat, then resting.
float hop(float beats) { return floor(beats) + 1.0 - pow(1.0 - fract(beats), 4.0); }
// 1 on the beat, gone before the next.
float thump() { return max(exp(-4.5 * fract(uBeat)) * mix(0.35, 1.0, uSure), uKick) * (0.6 + 0.9 * uWild); }

vec2 toUv(vec2 p) { return p * vec2(uRes.y / uRes.x, 1.0) * 0.5 + 0.5; }
vec2 toP(vec2 uv) { return (uv * 2.0 - 1.0) * vec2(uRes.x / uRes.y, 1.0); }
vec3 before(vec2 p) { return max(texture(uPrev, toUv(p)).rgb, 0.0); }
// How much of the last picture stays, the same at any frame rate.
float keep(float sixtieth) { return pow(sixtieth, uDt * 60.0); }
// Light over a trail: it adds up a little, and never burns out.
vec3 lay(vec3 old, vec3 new) { return max(old, new) + min(old, new) * 0.22; }
float glow(float d, float width) { return width / (abs(d) + width * 0.35); }
vec3 turnHue(vec3 c, float a) {
    const vec3 k = vec3(0.57735);
    float s = sin(a), o = cos(a);
    return c * o + cross(k, c) * s + k * dot(k, c) * (1.0 - o);
}
