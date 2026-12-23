precision highp float;
// Takes the bright parts down a size at a time, and back up again.
uniform sampler2D uPicture;
uniform vec2 uStep;
uniform float uThreshold;
in vec2 vUv;
out vec4 outColour;
void main() {
    vec3 sum = texture(uPicture, vUv).rgb * 4.0;
    sum += texture(uPicture, vUv + uStep * vec2(-1, -1)).rgb * 2.0;
    sum += texture(uPicture, vUv + uStep * vec2(1, -1)).rgb * 2.0;
    sum += texture(uPicture, vUv + uStep * vec2(-1, 1)).rgb * 2.0;
    sum += texture(uPicture, vUv + uStep * vec2(1, 1)).rgb * 2.0;
    sum += texture(uPicture, vUv + uStep * vec2(-2, 0)).rgb;
    sum += texture(uPicture, vUv + uStep * vec2(2, 0)).rgb;
    sum += texture(uPicture, vUv + uStep * vec2(0, -2)).rgb;
    sum += texture(uPicture, vUv + uStep * vec2(0, 2)).rgb;
    sum /= 16.0;
    float bright = max(sum.r, max(sum.g, sum.b));
    if (uThreshold > 0.0) {
        sum = min(sum, 6.0) * smoothstep(uThreshold, uThreshold * 2.2, bright);
    }
    outColour = vec4(sum, 1.0);
}
