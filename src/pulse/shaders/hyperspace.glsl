// Flying down a tunnel: one ring of light passes with every beat.
vec3 scene(vec2 p) {
    float t = hop(uBeat) * 0.5 + uBeat * 0.5;
    p += 0.22 * vec2(sin(uBeat * PI / 16.0), cos(uBeat * PI / 12.0));
    p *= rot(0.4 * sin(uBeat * PI / 32.0) + 0.15 * uDrop);
    float sides = 6.0 + 2.0 * floor(mod(uBeat / 32.0, 3.0));
    float a = atan(p.y, p.x);
    float r = length(p);
    // Between round and many-sided.
    float corner = cos(PI / sides) / cos(mod(a, TAU / sides) - PI / sides);
    r /= mix(1.0, corner, 0.5 + 0.5 * sin(uBeat * PI / 24.0));
    float depth = 0.55 / max(r, 0.012);
    float along = depth + t;
    float turn = a / TAU + 0.05 * depth * sin(uBeat * PI / 32.0);

    float cell = floor(along * 2.0);
    float lanes = sides * 4.0;
    float lane = floor(turn * lanes);
    vec2 in_cell = vec2(fract(along * 2.0), fract(turn * lanes));
    float at = abs(fract(lane / lanes * 2.0) * 2.0 - 1.0);
    float level = past(at * 0.9, depth * 0.10);
    float lit = step(0.35, hash(vec2(mod(lane, lanes), cell)));
    float tile = smoothstep(0.0, 0.08, in_cell.x) * smoothstep(1.0, 0.9, in_cell.x)
               * smoothstep(0.0, 0.08, in_cell.y) * smoothstep(1.0, 0.92, in_cell.y);
    vec3 c = pal(cell * 0.07 + at * 0.35) * tile * (0.05 + lit * level * 2.0);

    // The rings, bright where a bar begins.
    float ring = abs(fract(along) - 0.5) * 2.0;
    float beat = floor(along);
    float first = step(abs(mod(beat, 4.0)), 0.5);
    c += pal(0.5 + beat * 0.13) * smoothstep(0.90, 1.0, ring) * (0.5 + first * 1.1)
         * (0.55 + 1.2 * thump());
    float seam = smoothstep(0.94, 1.0, abs(fract(turn * sides) - 0.5) * 2.0);
    c += pal(0.8) * seam * (0.15 + uHigh * 0.9);

    c *= exp(-depth * 0.13) * smoothstep(0.0, 0.10, r);
    c += mix(pal(uBeat / 16.0), vec3(1.0), 0.5) * exp(-r * r * 60.0) * (0.35 + 1.6 * uKick);
    vec3 old = before(p * (0.965 - 0.03 * uKick));
    return c + old * keep(0.62) * 0.55;
}
