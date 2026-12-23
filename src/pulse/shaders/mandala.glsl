// A kaleidoscope: a few strokes, mirrored, and fed back into itself.
vec2 fold(vec2 p, float n) {
    float a = atan(p.y, p.x), part = TAU / n;
    a = abs(mod(a + part * 0.5, part) - part * 0.5);
    return length(p) * vec2(cos(a), sin(a));
}
vec3 scene(vec2 p) {
    float f = uDt * 60.0;
    float n = 6.0 + 2.0 * floor(mod(uBeat / 16.0 + uSeed * 5.0, 4.0));
    float turn = hop(uBeat * 0.25) * PI / 8.0;
    vec2 q = fold(rot(turn) * p, n);

    vec2 from = p * (1.0 - f * (0.010 + 0.030 * uKick * uWild)) * rot(f * 0.012 * sin(uBeat * PI / 16.0));
    from += 0.004 * f * sin(from.yx * 9.0 + uBeat * PI / 4.0) * (0.3 + uMid);
    vec3 old = turnHue(before(from), 0.02 * f) * keep(0.915);
    vec3 c = vec3(0.0);

    // The wave, standing on each mirror line.
    float x = q.x;
    float w = wave(x * 0.6) * 0.16 * uWild + 0.10 + 0.08 * sin(uBeat * PI / 8.0);
    c += pal(x * 0.5 + uBeat / 16.0) * glow(q.y - abs(w) * smoothstep(0.0, 0.3, x), 0.0035) * smoothstep(1.9, 0.2, x) * 0.9;

    // Beads that step outwards beat by beat.
    for (int i = 0; i < 4; i++) {
        float k = float(i);
        float at = fract(hop(uBeat * 0.5) * 0.25 + k * 0.25);
        float size = 0.012 + 0.05 * at * spec(0.1 + k * 0.2);
        float d = length(q - vec2(at * 1.7, 0.10 * at)) - size;
        c += pal(k * 0.21 + uBeat / 32.0) * glow(d, 0.005) * (0.4 + 0.8 * thump()) * (1.0 - at);
    }
    float petals = abs(q.y - 0.22 * sin(q.x * 7.0 - uBeat * PI / 2.0) * spec(q.x * 0.5));
    c += pal(0.7 + q.x * 0.3) * glow(petals, 0.0025) * 0.5 * (0.4 + uSnare);
    float r = length(p);
    c += mix(pal(uBeat / 8.0), vec3(1.0), 0.3) * exp(-r * r * 90.0) * (0.2 + 1.2 * uKick);
    return max(old * 0.80, c) + min(old, c) * 0.10;
}
