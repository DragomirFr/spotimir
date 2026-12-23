// Curtains of light over still water; each hangs from part of the spectrum.
vec3 lights(vec2 p) {
    vec3 c = vec3(0.0);
    for (int i = 0; i < 6; i++) {
        float k = float(i);
        float drift = uTime * (0.05 + 0.012 * k) + k * 3.1;
        float x = p.x * (0.7 + 0.12 * k) + 0.35 * sin(p.y * 1.7 + drift * 2.0);
        float level = spec(fract(abs(x) * 0.22 + k * 0.15));
        float foot = -0.02 + 0.10 * k + 0.16 * sin(x * 2.3 + drift * 3.0) + 0.07 * sin(x * 6.0 - drift * 5.0);
        foot -= 0.05 * thump();
        float over = p.y - foot;
        float rays = 0.45 + 0.75 * noise(vec2(x * 20.0 + drift * 6.0, p.y * 0.7 + k));
        float tall = 2.6 - 1.5 * level * uWild;
        float curtain = smoothstep(-0.015, 0.03, over) * exp(-max(over, 0.0) * tall * 1.5);
        vec3 tone = mix(pal(0.08 * k + uBeat / 64.0), pal(0.45 + 0.08 * k), sat(over * 1.6));
        c += tone * curtain * rays * (0.16 + 0.95 * level + 0.10 * uEnergy);
    }
    return c;
}
vec3 scene(vec2 p) {
    float shore = -0.42;
    vec3 c;
    if (p.y > shore) {
        c = lights(p);
        vec2 grid = p * 34.0;
        vec2 seed = hash2(floor(grid));
        float star = smoothstep(0.09, 0.0, length(fract(grid) - 0.2 - seed * 0.6)) * step(0.94, seed.x);
        c += star * (0.25 + 0.9 * uHat * seed.y) * exp(-dot(c, vec3(1.0)));
        c += pal(0.6) * 0.035 * exp(-(p.y - shore) * 1.8);
    } else {
        // The water, in rings from the beat.
        float down = shore - p.y;
        vec2 at = vec2(p.x / (down + 0.25), 0.6 / (down + 0.12));
        float ring = length(at * vec2(1.0, 0.7) - vec2(0.0, 1.4));
        float ripple = sin(ring * 9.0 - uBeat * TAU) * 0.020 * (0.35 + thump()) * uWild;
        ripple += (noise(vec2(p.x * 5.0, at.y * 7.0 - uTime * 1.4)) - 0.5) * 0.07 * (0.3 + down);
        vec2 mirror = vec2(p.x + ripple, 2.0 * shore - p.y + ripple * 2.2);
        c = lights(mirror) * (0.62 - down * 0.55) + pal(0.6) * 0.012;
    }
    // Hills between the two.
    float ridge = shore + 0.05 + 0.10 * fbm(vec2(p.x * 1.6 + 4.0, 2.0)) - 0.02;
    c *= 1.0 - smoothstep(0.006, 0.0, p.y - ridge) * step(shore, p.y) * 0.96;
    return c;
}
