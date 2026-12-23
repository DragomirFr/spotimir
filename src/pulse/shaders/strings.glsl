// The wave itself, as ropes of light wound round one another in space.
vec3 scene(vec2 p) {
    float f = uDt * 60.0;
    vec3 old = before(p * (1.0 - 0.012 * f - 0.02 * uKick * f) + vec2(0.0, 0.0015 * f)) * keep(0.93);
    old = turnHue(old, 0.010 * f);
    vec3 c = vec3(0.0);
    float tilt = 0.5 * sin(uBeat * PI / 16.0);
    p *= rot(tilt + PI * 0.5 * hop(uBeat / 16.0));
    float x = p.x / (uRes.x / uRes.y) * 0.5 + 0.5;
    float ends = smoothstep(0.0, 0.16, x) * smoothstep(1.0, 0.84, x);
    float w = wave(x);
    for (int i = 0; i < 9; i++) {
        float k = float(i) / 8.0;
        float turn = p.x * 2.1 + k * TAU + hop(uBeat) * PI / 4.0;
        float deep = 0.5 + 0.5 * cos(turn);
        float level = spec(k * 0.8);
        float y = sin(turn) * (0.26 + 0.42 * level) + w * (0.20 + 0.55 * k) * uWild * ends;
        float wide = 0.0012 + 0.0030 * deep + 0.003 * uKick;
        c += pal(k * 0.7 + x * 0.25 + uBeat / 32.0) * glow(p.y - y * ends, wide)
             * (0.05 + 0.30 * deep) * (0.35 + 1.1 * level) * (0.25 + ends) * 1.1;
    }
    // Sparks that shoot along them on the snare.
    float run = fract(x - uBeat * 0.5);
    c += vec3(1.0) * exp(-pow((p.y - w * 0.3 * ends) * 60.0, 2.0)) * exp(-run * 26.0) * (0.2 + uSnare);
    return lay(old, c);
}
