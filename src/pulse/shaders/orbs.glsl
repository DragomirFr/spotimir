// Drops of glowing glass that run together and part, one leap to a beat.
float field(vec3 q) {
    float d = 1e3;
    float leap = hop(uBeat * 0.5);
    for (int i = 0; i < 7; i++) {
        float k = float(i);
        float level = spec(0.03 + k * 0.12);
        vec3 at = vec3(sin(leap * 0.9 + k * 2.4), cos(leap * 0.7 + k * 1.7), sin(leap * 0.5 + k * 3.3))
                * (0.80 + 0.25 * sin(k + uBeat * PI / 16.0));
        float one = length(q - at) - (0.30 + 0.26 * level + 0.07 * uKick);
        float h = sat(0.5 + 0.5 * (d - one) / 0.38);
        d = mix(d, one, h) - 0.38 * h * (1.0 - h);
    }
    return d + sin(q.x * 9.0 + uTime) * sin(q.y * 9.0) * sin(q.z * 9.0) * 0.022 * uHigh * uWild;
}
vec3 room(vec3 ray) {
    float t = sat(ray.y * 0.5 + 0.5);
    vec3 c = mix(pal(0.0), pal(0.4), t) * 0.16;
    float bars = pow(sat(sin(ray.x * 7.0 + ray.z * 4.0 + ray.y * 3.0 + uBeat * PI / 4.0)), 12.0);
    c += pal(0.7 + ray.x * 0.2) * bars * (0.35 + 0.9 * uMid);
    c += pal(0.2) * pow(sat(ray.y), 6.0) * (0.6 + 1.2 * thump());
    return c;
}
vec3 scene(vec2 p) {
    float go = uBeat * PI / 32.0;
    vec3 eye = vec3(sin(go) * 2.6, 0.5 * sin(go * 0.7), -cos(go) * 2.7);
    vec3 ahead = normalize(-eye), side = normalize(cross(vec3(0, 1, 0), ahead));
    vec3 ray = normalize(ahead * 1.55 + side * p.x + cross(ahead, side) * p.y);
    float reach = 0.9, halo = 1e3;
    bool hit = false;
    for (int i = 0; i < 56; i++) {
        float d = field(eye + ray * reach);
        halo = min(halo, d);
        if (d < 0.004) { hit = true; break; }
        reach += d * 0.85;
        if (reach > 5.5) break;
    }
    vec3 c = room(ray) * 0.35;
    c += pal(0.15 + uBeat / 16.0) * exp(-max(halo, 0.0) * 7.5) * (0.16 + 0.75 * uKick);
    if (hit) {
        vec3 at = eye + ray * reach;
        const vec2 e = vec2(0.006, 0.0);
        vec3 n = normalize(vec3(field(at + e.xyy) - field(at - e.xyy),
                                field(at + e.yxy) - field(at - e.yxy),
                                field(at + e.yyx) - field(at - e.yyx)));
        float rim = pow(1.0 - sat(dot(n, -ray)), 3.0);
        vec3 bent = refract(ray, n, 0.72);
        vec3 inside = pal(0.3 + at.y * 0.35 + uBeat / 32.0);
        c = room(bent) * inside * 1.3 + inside * (0.07 + 0.25 * uBass);
        c += room(reflect(ray, n)) * (0.35 + 1.6 * rim);
        c += pal(0.85) * rim * (0.4 + 0.9 * thump());
        c += pow(sat(dot(reflect(ray, n), normalize(vec3(0.4, 0.8, -0.4)))), 40.0) * 0.9;
    }
    return c;
}
