// Over a city whose towers are the spectrum, newest at the front.
float tower(vec2 id) {
    float near = length(id) * 0.028;
    float note = fract(hash(id) * 0.85 + 0.02);
    return 0.12 + 2.3 * past(note, near) * (0.55 + 0.45 * uWild) + 0.35 * hash(id + 7.0);
}
vec3 scene(vec2 p) {
    float go = uBeat * PI / 64.0 + 0.05 * uDrop;
    vec3 eye = vec3(sin(go) * 5.0, 2.5 + 0.5 * sin(go * 1.3) - 0.10 * thump(), cos(go) * 5.0);
    vec3 ahead = normalize(vec3(0.0, 0.7, 0.0) - eye), side = normalize(cross(vec3(0, 1, 0), ahead));
    vec3 ray = normalize(ahead * 1.5 + side * p.x + cross(ahead, side) * p.y);
    vec3 c = pal(0.6) * 0.05 * exp(-abs(ray.y) * 5.0);
    float mist = 0.0;
    // From block to block along the ground.
    vec2 id = floor(eye.xz), dir = sign(ray.xz);
    vec2 each = abs(1.0 / (ray.xz + 1e-5));
    vec2 next = (dir * (id - eye.xz) + dir * 0.5 + 0.5) * each;
    float reach = 0.0;
    for (int i = 0; i < 54; i++) {
        float h = tower(id);
        // The box in this block, a street round it.
        vec3 mid = vec3(id.x + 0.5, h * 0.5, id.y + 0.5), half_ = vec3(0.36, h * 0.5, 0.36);
        vec3 m = 1.0 / (ray + 1e-5), n = m * (eye - mid), s = abs(m) * half_;
        vec3 a = -n - s, b = -n + s;
        float enter = max(max(a.x, a.y), a.z), leave = min(min(b.x, b.y), b.z);
        if (enter < leave && leave > 0.0) {
            vec3 at = eye + ray * enter;
            bool top = a.y > a.x && a.y > a.z;
            float far = exp(-enter * 0.105);
            vec3 tone = pal(hash(id) * 0.5 + 0.05 + uBeat / 64.0);
            vec3 face;
            if (top) {
                vec2 q = abs(at.xz - mid.xz) / 0.36;
                float rim = smoothstep(0.78, 0.94, max(q.x, q.y));
                face = tone * (0.12 + 0.55 * h * 0.5 + rim * (0.8 + 1.1 * thump()));
            } else {
                vec2 q = a.x > a.z ? vec2(at.z, at.y) : vec2(at.x, at.y);
                vec2 pane = fract(q * vec2(7.0, 9.0));
                float lit = step(0.45, hash(floor(q * vec2(7.0, 9.0)) + id * 3.1));
                float window = step(0.2, pane.x) * step(pane.x, 0.8) * step(0.25, pane.y) * step(pane.y, 0.75);
                float up = sat(at.y / h);
                face = tone * (0.035 + 0.30 * pow(up, 4.0)) + pal(0.8) * window * lit * (0.10 + 0.55 * uMid);
                face += tone * smoothstep(0.05, 0.0, abs(at.y - fract(uBeat) * 2.4)) * 0.8 * uSure;
            }
            c = mix(c, face, far);
            reach = enter;
            break;
        }
        if (next.x < next.y) { reach = next.x; next.x += each.x; id.x += dir.x; }
        else { reach = next.y; next.y += each.y; id.y += dir.y; }
        float low = eye.y + ray.y * reach;
        if (low < 0.0 || reach > 26.0) {
            // The street: rings of light from the middle, a beat apart.
            vec3 at = eye + ray * (-eye.y / min(ray.y, -1e-3));
            float ring = abs(fract(length(at.xz) * 0.16 - uBeat) - 0.5);
            c += pal(0.3) * exp(-ring * 16.0) * 0.35 * exp(-length(at.xz) * 0.12);
            break;
        }
    }
    return c;
}
