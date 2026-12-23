// Dye in water: drops fall on the beat and the music stirs them.
vec3 scene(vec2 p) {
    float f = uDt * 60.0;
    vec2 flow = curl(p * 1.3 + vec2(uTime * 0.05, uSeed * 9.0)) * 0.0045
              + curl(p * 3.6 - uTime * 0.09) * 0.0022 * (0.5 + 2.0 * uMid)
              + curl(p * 8.0 + uTime * 0.2) * 0.0012 * uHigh;
    // Each beat pushes outwards from where its drop fell.
    float beat = floor(uBeat);
    vec2 place = (hash2(vec2(beat, uSeed * 17.0)) - 0.5) * vec2(2.4, 1.3);
    vec2 to = p - place;
    float reach = 0.15 + fract(uBeat) * 0.7;
    float wavefront = exp(-pow((length(to) - reach) * 7.0, 2.0)) * (1.0 - fract(uBeat));
    flow += normalize(to + 1e-4) * wavefront * 0.010 * uWild;
    vec3 c = before(p - flow * f) * keep(0.9885);

    float rough = fbm(to * 6.0 + beat) * 0.10;
    float drop = smoothstep(0.17 + 0.07 * uBass, 0.02, length(to) + rough);
    vec3 dye = pal(beat * 0.19) * (0.55 + 0.6 * uSure);
    c = mix(c, dye * 1.25, drop * exp(-9.0 * fract(uBeat)) * 0.7);
    // The snare splashes smaller ones.
    vec2 small = (hash2(vec2(beat, 3.0 + floor(uTime * 5.0))) - 0.5) * vec2(3.2, 1.8);
    c += pal(0.5 + beat * 0.13) * smoothstep(0.09, 0.0, length(p - small) + rough * 0.6) * uSnare * 0.30;
    // Threads of light along the stream.
    c += pal(p.x * 0.2 + 0.4) * pow(sat(1.0 - abs(fbm(p * 2.0 + flow * 60.0 + uTime * 0.06) - 0.5) * 14.0), 4.0) * (0.012 + 0.05 * uHigh);
    return min(c, vec3(1.7));
}
