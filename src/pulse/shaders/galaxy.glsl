// Two arms of stars that turn with the beat; each star keeps to a note.
vec3 scene(vec2 p) {
    float turn = uBeat * PI / 32.0 + hop(uBeat) * PI / 64.0;
    // Tilted, seen from a little above.
    vec2 q = rot(0.35 + 0.15 * sin(uBeat * PI / 64.0)) * p;
    q *= 0.72;
    q.y *= 1.75 + 0.35 * sin(uBeat * PI / 48.0);
    float r = length(q), a = atan(q.y, q.x);
    float arm = a * 2.0 + log(r + 0.03) * 5.0 - turn * 2.0;
    float dust = fbm(rot(turn - log(r + 0.03) * 1.6) * q * 4.5);
    float arms = pow(sat(cos(arm) * 0.5 + 0.5), 2.2) * exp(-r * 1.35);
    vec3 c = pal(0.1 + r * 0.45) * arms * dust * (1.1 + 1.2 * uBass);
    c += pal(0.55 + dust * 0.4) * pow(dust, 3.0) * exp(-r * 1.1) * 1.2 * (0.3 + uMid);

    // Stars in rings, each ring at its own pace.
    for (int i = 0; i < 9; i++) {
        float k = float(i);
        float ring = 0.12 + k * 0.155;
        float count = 26.0 + k * 15.0;
        float pace = turn * (1.7 - k * 0.13);
        float s = (a - pace) / TAU * count;
        float id = floor(s);
        vec2 seed = hash2(vec2(mod(id, count), k + uSeed * 31.0));
        float level = spec(0.05 + 0.9 * fract(seed.x * 3.7 + k * 0.11));
        float place = ring + (seed.y - 0.5) * 0.14 + level * 0.035 * uWild;
        vec2 d = vec2((fract(s) - 0.5) * TAU / count * r, r - place);
        float star = 0.0011 + 0.0042 * level * level;
        float shine = star / (dot(d, d) * 26.0 + star * 0.8);
        c += mix(pal(seed.x), vec3(1.0), 0.35) * shine * shine * (0.25 + 2.0 * level);
    }
    // The heart, and a wave from it that crosses the arms.
    c += mix(pal(0.0), vec3(1.0, 0.95, 0.9), 0.55) * exp(-r * r * 24.0) * (0.55 + 1.3 * uKick);
    float front = r - fract(uBeat) * 1.6;
    c += pal(uBeat / 8.0) * exp(-front * front * 130.0) * (1.0 - fract(uBeat)) * 0.30 * uSure;
    vec3 old = before(rot(0.004 * uDt * 60.0) * p * 0.997);
    return c * 0.85 + old * keep(0.82) * 0.30;
}
