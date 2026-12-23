precision highp float;
uniform sampler2D uFrom, uTo;
uniform float uMix;
uniform int uWay;
uniform float uAspect;
in vec2 vUv;
out vec4 outColour;
float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }
void main() {
    float t = smoothstep(0.0, 1.0, uMix);
    vec2 p = (vUv - 0.5) * vec2(uAspect, 1.0);
    vec3 a, b;
    float m;
    if (uWay == 0) {
        // Through the bright parts first.
        a = texture(uFrom, vUv).rgb; b = texture(uTo, vUv).rgb;
        m = smoothstep(0.0, 0.35, t * 1.35 - 1.0 + min(dot(b, vec3(0.4)), 1.0) * 0.35 + 0.65 * t);
    } else if (uWay == 1) {
        // Dive into one and out of the other.
        a = texture(uFrom, 0.5 + (vUv - 0.5) * (1.0 - 0.75 * t)).rgb;
        b = texture(uTo, 0.5 + (vUv - 0.5) * (1.0 + 0.9 * (1.0 - t))).rgb;
        m = smoothstep(0.35, 0.65, t);
    } else if (uWay == 2) {
        // A ring opens from the middle.
        float edge = t * 1.35 - length(p);
        vec2 bend = normalize(p + 1e-4) * 0.05 * exp(-abs(edge) * 14.0);
        a = texture(uFrom, vUv - bend).rgb; b = texture(uTo, vUv - bend).rgb;
        m = smoothstep(-0.03, 0.03, edge);
        b += b * exp(-abs(edge) * 26.0) * 1.5;
    } else {
        // Strips slide past one another.
        float strip = floor(vUv.y * 14.0);
        float late = hash(vec2(strip, 3.0)) * 0.5;
        float s = smoothstep(late, late + 0.5, t);
        float way = hash(vec2(strip, 9.0)) > 0.5 ? 1.0 : -1.0;
        float x = vUv.x + way * s;
        a = texture(uFrom, vec2(x, vUv.y)).rgb;
        b = texture(uTo, vec2(x - way, vUv.y)).rgb;
        m = (x < 0.0 || x > 1.0) ? 1.0 : 0.0;
    }
    outColour = vec4(mix(a, b, m), 1.0);
}
