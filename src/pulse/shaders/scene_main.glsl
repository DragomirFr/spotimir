void main() {
    vec3 c = scene(toP(vUv));
    // One bad pixel would spread through the feedback for good.
    if (!(dot(c, c) < 1e4)) c = vec3(0.0);
    outColour = vec4(clamp(c, 0.0, 12.0), 1.0);
}
