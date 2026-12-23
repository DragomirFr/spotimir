// Flying round a crystal that folds a little further with every beat.
float map(vec3 q, out float trap) {
    float size = 1.0;
    trap = 1e3;
    float turn = 0.42 + 0.22 * sin(hop(uBeat * 0.25) * 0.8) + 0.05 * uBass * uWild;
    for (int i = 0; i < 6; i++) {
        q = abs(q) - vec3(0.58, 0.44, 0.50) * (1.0 + 0.05 * thump());
        q.xy *= rot(turn);
        q.xz *= rot(turn * 0.63 + 0.12);
        q *= 1.38;
        size *= 1.38;
        trap = min(trap, abs(length(q) - 0.9) + 0.25 * abs(q.y));
    }
    vec3 b = abs(q) - vec3(0.55, 0.16, 0.95);
    return (length(max(b, 0.0)) + min(max(b.x, max(b.y, b.z)), 0.0)) / size;
}
vec3 scene(vec2 p) {
    float go = uBeat * 0.06 + hop(uBeat) * 0.045;
    vec3 eye = vec3(sin(go) * 3.7, 1.5 * sin(go * 0.63), cos(go) * 3.7) * (1.0 - 0.05 * thump() - 0.12 * uDrop);
    vec3 ahead = normalize(-eye), side = normalize(cross(vec3(0, 1, 0), ahead));
    vec3 ray = normalize(ahead * 1.6 + side * p.x + cross(ahead, side) * p.y);
    float reach = 0.6, trap = 1.0, halo = 0.0;
    bool hit = false;
    for (int i = 0; i < 80; i++) {
        float d = map(eye + ray * reach, trap);
        halo += exp(-d * 9.0) * 0.012;
        if (d < 0.0012 * reach) { hit = true; break; }
        reach += d * 0.85;
        if (reach > 8.0) break;
    }
    vec3 c = pal(0.55 + p.y * 0.12) * 0.035;
    c += pal(0.15 + uBeat / 32.0) * halo * (0.35 + 1.1 * uKick);
    if (hit) {
        vec3 at = eye + ray * reach;
        const vec2 e = vec2(0.0025, 0.0);
        float t;
        vec3 n = normalize(vec3(map(at + e.xyy, t) - map(at - e.xyy, t),
                                map(at + e.yxy, t) - map(at - e.yxy, t),
                                map(at + e.yyx, t) - map(at - e.yyx, t)));
        vec3 tone = pal(trap * 0.45 + length(at) * 0.22 + uBeat / 32.0);
        float lit = sat(dot(n, normalize(vec3(0.5, 0.8, 0.3)))) * 0.34 + 0.05;
        float rim = pow(1.0 - sat(dot(n, -ray)), 4.0);
        c = tone * lit + pal(0.85) * rim * (0.35 + 0.8 * uHigh);
        // Veins that light with the music.
        c += pal(trap + 0.4) * exp(-trap * 12.0) * (0.12 + 0.9 * spec(fract(trap * 2.0 + length(at) * 0.3)));
        c += vec3(1.0) * pow(sat(dot(reflect(ray, n), normalize(vec3(0.4, 0.7, 0.5)))), 50.0) * (0.35 + uSnare);
        // A shell of light leaves the middle on each beat.
        c += tone * exp(-abs(length(at) - fract(uBeat) * 3.2) * 7.0) * 0.9 * uSure;
        c = mix(c, vec3(0.0), sat((reach - 3.4) * 0.22));
    }
    vec3 old = before(p * (0.99 - 0.015 * uKick));
    return c + old * keep(0.62) * 0.25;
}
