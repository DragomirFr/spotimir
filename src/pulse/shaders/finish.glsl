precision highp float;
uniform sampler2D uPicture, uGlow0, uGlow1, uGlow2;
uniform vec2 uRes;
uniform float uTime, uLight;
// How the beat throws the picture about.
uniform float uPunch, uTilt, uHue, uFlash, uSplit;
uniform vec2 uShift;
in vec2 vUv;
out vec4 outColour;
float hash(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
void main() {
    vec2 out_ = vUv - 0.5;
    float wide = uRes.x / uRes.y, s = sin(uTilt), o = cos(uTilt);
    vec2 from = vec2(out_.x * wide, out_.y) * mat2(o, -s, s, o);
    from.x /= wide;
    // The middle comes closest. Past an edge the picture goes on, mirrored.
    vec2 at = 0.5 + from * (1.0 - uPunch * (1.15 - dot(out_, out_))) + uShift;
    // The edges of the lens pull the colours apart as the kick lands.
    float split = (0.0012 + uSplit) * dot(out_, out_) * 4.0;
    vec3 c = vec3(texture(uPicture, at + from * split).r,
                  texture(uPicture, at).g,
                  texture(uPicture, at - from * split).b);
    float halo = 1.0 + max(uFlash, 0.0);
    c += (texture(uGlow0, at).rgb * 0.35 + texture(uGlow1, at).rgb * 0.40 + texture(uGlow2, at).rgb * 0.45) * halo;
    const vec3 k = vec3(0.57735);
    c = max(c * cos(uHue) + cross(k, c) * sin(uHue) + k * dot(k, c) * (1.0 - cos(uHue)), 0.0);
    c *= uLight * (1.0 + 0.8 * uFlash);
    // Film's shoulder: bright colours stay colours.
    float most = max(max(c.r, c.g), max(c.b, 1e-4));
    float held = (most * (2.51 * most + 0.03)) / (most * (2.43 * most + 0.59) + 0.14);
    vec3 each = (c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14);
    c = mix(c / most * held, each, 0.45);
    c = pow(clamp(c, 0.0, 1.0), vec3(0.88));
    c *= 1.0 - 0.55 * smoothstep(0.25, 0.95, length(out_ * vec2(1.05, 1.0)));
    // Grain hides the steps in dark gradients.
    c += (hash(vUv * uRes + fract(uTime) * 61.0) - 0.5) * 0.022;
    outColour = vec4(clamp(c, 0.0, 1.0), 1.0);
}
