// Liquid metal, folded over itself and pushed about by the bass.
float soft(vec2 p) { return noise(p) * 0.68 + noise(p * 2.1 + 5.0) * 0.32; }
float depth(vec2 p) {
    p *= 0.62;
    float t = uTime * 0.10 + hop(uBeat * 0.5) * 0.10;
    vec2 q = vec2(soft(p + t), soft(p + vec2(5.2, 1.3) - t));
    vec2 r = vec2(soft(p + 2.2 * q + vec2(1.7, 9.2) + 0.4 * uBass), soft(p + 2.2 * q + vec2(8.3, 2.8)));
    float d = length(p * 0.55);
    float ripple = sin(d * 16.0 - uBeat * TAU) * exp(-d * 1.4) * 0.05 * (0.3 + thump()) * uWild;
    return soft(p + 2.6 * r) + ripple;
}
vec3 scene(vec2 p) {
    p *= rot(uBeat * PI / 64.0) * (1.15 - 0.10 * thump());
    const float e = 0.012;
    float h = depth(p);
    vec3 n = normalize(vec3(h - depth(p + vec2(e, 0)), h - depth(p + vec2(0, e)), e * 1.5));
    vec3 look = reflect(vec3(0, 0, -1), n);
    // A made-up room for it to mirror: strip lights in the song's colours.
    float strips = pow(sat(sin(look.y * 9.0 + uBeat * PI / 8.0) * 0.5 + 0.5), 6.0);
    float across = pow(sat(sin(look.x * 6.0 - uBeat * PI / 16.0) * 0.5 + 0.5), 10.0);
    vec3 c = pal(h * 1.4 + uBeat / 32.0) * (0.10 + 0.32 * sat(n.y * 0.5 + 0.5));
    c += pal(0.2 + look.y * 0.3) * strips * (0.35 + 0.9 * uMid);
    c += pal(0.6 + look.x * 0.3) * across * (0.30 + 1.1 * uHigh);
    float edge = pow(1.0 - sat(n.z), 3.0);
    c += mix(pal(0.9), vec3(1.0), 0.4) * edge * (0.25 + 1.0 * uKick);
    c += vec3(1.0) * pow(sat(dot(n, normalize(vec3(0.5, 0.6, 0.6)))), 60.0) * (0.35 + uSnare);
    return c * (0.75 + 0.35 * uEnergy);
}
