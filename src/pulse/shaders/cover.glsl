// The song's own cover, broken into tiles that breathe with their notes.
vec3 art(vec2 uv) {
    vec2 q = abs(fract(uv * 0.5 + 0.5) * 2.0 - 1.0);
    vec3 made = pal(q.x * 0.5 + q.y * 0.3 + uBeat / 64.0) * (0.35 + 0.65 * noise(q * 6.0));
    return mix(made, texture(uCover, vec2(q.x, 1.0 - q.y)).rgb, uHasCover);
}
vec3 scene(vec2 p) {
    p *= rot(0.10 * sin(uBeat * PI / 16.0)) * (1.0 - 0.06 * thump() - 0.08 * uDrop);
    float many = 5.0 + 3.0 * floor(mod(uBeat / 16.0, 3.0));
    vec3 c = vec3(0.0);
    // Behind: the whole of it, large and dim.
    c += art(p * 0.35 + 0.5 + 0.03 * vec2(sin(uTime * 0.2), cos(uTime * 0.17))) * 0.18;
    vec2 g = p * many * 0.5;
    vec2 base = floor(g);
    for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
        vec2 id = base + vec2(x, y);
        vec2 seed = hash2(id + uSeed * 13.0);
        float level = spec(0.02 + 0.9 * seed.x);
        vec2 mid = id + 0.5;
        float ring = exp(-pow(length(mid / many * 2.0) - fract(uBeat) * 2.2, 2.0) * 9.0) * uSure;
        float size = 0.62 + 0.20 * level * uWild + 0.10 * ring;
        float turn = (seed.y - 0.5) * (0.5 * uMid + 1.2 * uBuild) + PI * 0.5 * step(0.8, seed.y) * hop(uBeat * 0.25);
        vec2 q = rot(turn) * (g - mid) / size;
        float box = max(abs(q.x), abs(q.y));
        float inside = smoothstep(0.5, 0.47, box);
        vec2 uv = ((mid + q * 0.92) / many * 2.0) * 0.5 + 0.5;
        // Its colours slip apart as it moves.
        float slip = 0.006 + 0.02 * level + 0.03 * uSnare;
        vec3 tile = vec3(art(uv + vec2(slip, 0)).r, art(uv).g, art(uv - vec2(slip, 0)).b);
        tile *= 0.45 + 0.6 * level + 0.45 * ring;
        tile += pal(seed.x) * smoothstep(0.42, 0.5, box) * inside * (0.35 + 1.2 * level);
        c = mix(c, tile, inside);
    }
    vec3 old = before(p * (0.99 - 0.02 * uKick));
    return c * 0.9 + old * keep(0.75) * 0.22;
}
