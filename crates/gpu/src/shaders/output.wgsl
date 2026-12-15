// The frame's light written out as the bytes a screen or an image holds: the one
// place light becomes sRGB.

// The most the output is moved before it is rounded to a byte, in steps of a byte.
// A colour between two bytes is spread between them, so a gradient does not band.
// A colour that is a byte exactly stays that byte: light is carried as half floats
// and some devices write a byte from a half float, which together move a value by
// under a tenth of a step, and this with that stays under half a step.
const DITHER_STEPS: f32 = 0.375;
// Interleaved gradient noise (Jimenez, "Next Generation Post Processing in Call of
// Duty: Advanced Warfare", 2014): a pattern over the pixels whose neighbours differ
// as much as they can, so the dither reads as grain and never as a texture.
const NOISE_SCALE: f32 = 52.9829189;
const NOISE_ACROSS: vec2<f32> = vec2<f32>(0.06711056, 0.00583715);
// The steps of a byte.
const STEPS: f32 = 255.0;

@group(0) @binding(0) var light: texture_2d<f32>;

// Light as an sRGB value.
fn encoded(linear: vec3<f32>) -> vec3<f32> {
    let l = clamp(linear, vec3<f32>(0.0), vec3<f32>(1.0));
    let line = l * SRGB_SLOPE;
    let curve = (1.0 + SRGB_OFFSET) * pow(l, vec3<f32>(1.0 / SRGB_GAMMA)) - SRGB_OFFSET;
    return select(curve, line, l <= vec3<f32>(SRGB_LINEAR_KNEE));
}

fn noise(at: vec2<f32>) -> f32 {
    return fract(NOISE_SCALE * fract(dot(at, NOISE_ACROSS)));
}

@fragment
fn encode(in: Covering) -> @location(0) vec4<f32> {
    let frame = textureLoad(light, vec2<i32>(in.position.xy), 0).rgb;
    let dither = (noise(floor(in.position.xy)) - 0.5) * (2.0 * DITHER_STEPS / STEPS);
    return vec4<f32>(encoded(frame) + vec3<f32>(dither), 1.0);
}
