// Clouds lit from inside: lightning on the snare, thunder in the bass.
float bolt(vec2 p, float seed) {
    float x = (hash1(seed) - 0.5) * 2.2;
    float bend = 0.0, part = 0.30, scale = 1.7;
    for (int i = 0; i < 5; i++) {
        bend += (noise(vec2(p.y * scale + seed * 7.0, seed)) - 0.5) * part;
        scale *= 2.1; part *= 0.55;
    }
    return abs(p.x - x - bend * (1.4 - p.y * 0.5));
}
vec3 scene(vec2 p) {
    float beat = floor(uBeat);
    p += 0.012 * uKick * uWild * (hash2(vec2(floor(uTime * 24.0), 1.0)) - 0.5);
    vec2 q = p * 1.1 + vec2(uTime * 0.05 + hop(uBeat) * 0.04, 0.0);
    float thick = fbm(q * 1.6 + 1.4 * fbm(q * 2.4 - uTime * 0.05));
    float thin = fbm(q * 4.4 + thick * 2.0);
    float cloud = sat(thick * 1.45 - 0.22 + thin * 0.25);
    vec3 c = mix(pal(0.6) * 0.06, pal(0.35) * 0.30, cloud * cloud) * (0.6 + 1.1 * uBass);

    // Light inside the clouds, each note in a place of its own.
    for (int i = 0; i < 5; i++) {
        float k = float(i);
        vec2 at = vec2(sin(k * 2.3 + beat * 0.7) * 1.4, cos(k * 1.9 + beat * 0.4) * 0.6);
        float level = spec(0.05 + k * 0.19);
        c += pal(k * 0.17 + 0.1) * exp(-dot(p - at, p - at) * 3.4) * level * cloud * 0.9;
    }
    float flash = uSnare * 1.2 + 0.35 * uKick * uKick + uDrop * uDrop;
    for (int i = 0; i < 3; i++) {
        float seed = beat * 3.0 + float(i) + uSeed * 50.0;
        float d = bolt(p, seed);
        float down = smoothstep(-0.9 + 0.6 * hash1(seed + 5.0), 0.9, p.y);
        vec3 tone = mix(pal(0.1 + hash1(seed) * 0.4), vec3(1.0), 0.4);
        c += tone * glow(d, 0.0050) * flash * down * (i == 0 ? 1.6 : 0.6);
        c += tone * exp(-d * 5.5) * flash * cloud * 0.35;
    }
    // Rain that comes down with the hats.
    vec2 r = vec2(p.x * 46.0 + p.y * 5.0, p.y * 2.4 + uTime * 5.5);
    float drop = step(0.90, hash(vec2(floor(r.x), floor(r.y + hash1(floor(r.x)) * 9.0))));
    c += pal(0.5) * drop * smoothstep(0.5, 0.0, abs(fract(r.x) - 0.5)) * (0.02 + 0.13 * uHigh + 0.12 * uHat);
    return c;
}
