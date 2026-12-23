// A road through hills made of the song's last seconds, under a slow sun.
float hills(vec2 q) {
    float side = abs(q.x);
    float valley = smoothstep(0.55, 2.4, side);
    float level = past(0.04 + fract(side * 0.13) * 0.75, q.y * 0.05);
    return valley * (level * 1.9 + noise(q * vec2(1.2, 1.0) + vec2(0, floor(uTime * 0.0))) * 0.5);
}
vec3 scene(vec2 p) {
    p.y += 0.04 * thump() * uWild;
    p *= rot(0.05 * sin(uBeat * PI / 16.0));
    float horizon = 0.08;
    vec3 sky = mix(pal(0.05) * 0.34, pal(0.55) * 0.05, smoothstep(horizon, 0.75, p.y));
    vec3 c = sky * smoothstep(-0.2, 0.6, p.y + 0.4);

    // Stars that twinkle with the hats.
    vec2 cell = floor(p * 28.0);
    vec2 spot = hash2(cell);
    float star = smoothstep(0.10, 0.0, length(fract(p * 28.0) - 0.2 - spot * 0.6));
    c += star * step(0.93, spot.x) * (0.3 + 1.5 * uHat * step(0.5, spot.y)) * step(horizon, p.y);

    vec2 s = p - vec2(0.0, 0.43);
    float size = 0.36 + 0.035 * thump() + 0.05 * uDrop;
    float sun = smoothstep(size, size - 0.012, length(s));
    float slot = fract((s.y - uBeat * 0.02) * 12.0);
    float cut = smoothstep(0.0, 0.05, slot - mix(0.0, 0.62, sat(0.35 - s.y * 1.6)));
    vec3 fire = mix(pal(0.0), pal(0.25), sat(s.y * 1.4 + 0.5));
    c = mix(c, fire * (1.0 + 0.5 * uBass), sun * cut);
    c += fire * 0.16 * exp(-max(length(s) - size, 0.0) * 5.0) * (0.7 + uBass);

    // The ground, looked for along the ray.
    vec3 ray = normalize(vec3(p.x, p.y - horizon - 0.02, 1.5));
    float rate = hop(uBeat) * 0.35 + uBeat * 0.65;
    float reach = 0.0;
    bool hit = false;
    vec3 at = vec3(0.0);
    if (ray.y < 0.35) {
        float stride = 0.10;
        for (int i = 0; i < 70; i++) {
            reach += stride;
            at = vec3(0.0, 0.62, 0.0) + ray * reach;
            float over = at.y - hills(at.xz);
            if (over < 0.0) { hit = true; break; }
            stride = max(0.05, over * 0.45) + reach * 0.012;
            if (reach > 18.0) break;
        }
        // Close in on where it met the ground, or the grid breaks up.
        for (int i = 0; i < 7 && hit; i++) {
            stride *= 0.5;
            at = vec3(0.0, 0.62, 0.0) + ray * reach;
            reach += at.y < hills(at.xz) ? -stride : stride;
        }
    }
    if (hit) {
        at = vec3(0.0, 0.62, 0.0) + ray * reach;
        vec2 grid = abs(fract(vec2(at.x * 2.0, (at.z + rate) * 1.0)) - 0.5);
        vec2 wide = vec2(0.02 + reach * 0.007, 0.015 + reach * 0.012);
        float line = max(smoothstep(0.5 - wide.x, 0.5, grid.x), smoothstep(0.5 - wide.y, 0.5, grid.y));
        float high = sat(hills(at.xz) * 0.9);
        vec3 neon = mix(pal(0.45), pal(0.75), high);
        vec3 land = pal(0.6) * 0.03 + neon * line * (0.55 + 1.3 * high + 0.7 * thump());
        // A pulse runs down the road with every beat.
        float pulse = exp(-8.0 * abs(fract(at.z * 0.12 + uBeat) - 0.5));
        land += pal(0.2) * pulse * line * smoothstep(1.2, 0.0, abs(at.x)) * 1.1;
        c = mix(land, sky * 1.2 + pal(0.05) * 0.12, 1.0 - exp(-reach * reach * 0.010));
    }
    return c;
}
