// A ring of the spectrum round a core that bursts with the kick; everything
// it throws off streams outwards.
vec3 scene(vec2 p) {
    float r = length(p);
    float f = uDt * 60.0;
    float away = 1.0 - f * (0.012 + 0.035 * uKick * uWild + 0.03 * uDrop);
    float swirl = f * (0.010 * sin(uBeat * PI / 8.0) + 0.016 * uSnare) / (0.4 + r);
    vec2 from = rot(swirl) * p * away;
    from += curl(p * 2.2 + uTime * 0.12) * 0.0016 * f * (0.4 + uMid);
    vec3 old = turnHue(before(from) * keep(0.925) * 0.985, 0.012 * f);
    vec3 c = vec3(0.0);

    float a = atan(p.y, p.x) + 0.25 * hop(uBeat * 0.5);
    float place = abs(fract(a / TAU * 2.0) * 2.0 - 1.0);
    float level = spec(place * 0.85);
    float ring = 0.34 + 0.07 * thump() + 0.05 * uBass;
    float edge = r - ring - level * 0.36 * uWild;
    vec3 tone = pal(place * 0.6 + uBeat / 32.0);
    c += tone * glow(edge, 0.0035) * (0.35 + level) * 1.1;
    float bars = smoothstep(0.25, 0.0, abs(fract(a / TAU * 96.0) - 0.5));
    c += tone * bars * step(ring, r) * smoothstep(0.01, 0.0, edge) * level * 0.8;

    float core = exp(-r * r / (0.012 + 0.03 * uKick));
    c += mix(pal(uBeat / 16.0), vec3(1.0), 0.45) * core * (0.10 + 0.9 * uKick);
    // Along a circle, not the angle, which jumps where it starts over.
    float rays = pow(noise(vec2(cos(a), sin(a)) * 5.0 + vec2(uTime * 0.5, uTime * -0.4)), 5.0);
    c += pal(0.3 + uBeat / 16.0) * rays * exp(-r * 2.2) * (0.15 + 1.3 * uSnare);
    return max(old * 0.90, c) + min(old, c) * 0.15;
}
