// The bloom: the light a layer's shapes give, spread by a Gaussian one axis at a
// time, then added over the layer.

struct Kernel {
    // How far one texel of the source lies, in its coordinates, along the axis spread.
    step: vec2<f32>,
    // How many taps the kernel has, the centre first.
    taps: u32,
    unused: u32,
    // Each tap's distance from the centre in texels, and its weight. A tap past the
    // centre reads between two texels, so the filter weighs both at once.
    kernel: array<vec4<f32>, KERNEL_TAPS>,
}

struct Reach {
    // The bloom's coordinates per pixel of the frame.
    scale: vec2<f32>,
    unused: vec2<f32>,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var filtered: sampler;
@group(0) @binding(2) var<uniform> kernel: Kernel;
@group(0) @binding(3) var<uniform> reach: Reach;

// The light at `at`, and none past the target's edges: what lies outside the frame
// gives no light.
fn light_at(at: vec2<f32>) -> vec4<f32> {
    let light = textureSample(source, filtered, at);
    let inside = all(at >= vec2<f32>(0.0)) && all(at <= vec2<f32>(1.0));
    return select(vec4<f32>(0.0), light, inside);
}

@fragment
fn spread(in: Covering) -> @location(0) vec4<f32> {
    let at = in.position.xy / vec2<f32>(textureDimensions(source));
    var sum = light_at(at) * kernel.kernel[0].y;
    for (var tap = 1u; tap < kernel.taps; tap = tap + 1u) {
        let off = kernel.step * kernel.kernel[tap].x;
        sum += (light_at(at + off) + light_at(at - off)) * kernel.kernel[tap].y;
    }
    return sum;
}

// Adds the spread light over the frame. Only its colour is added: what the frame's
// shapes hide is theirs.
@fragment
fn add(in: Covering) -> @location(0) vec4<f32> {
    let light = textureSample(source, filtered, in.position.xy * reach.scale);
    return vec4<f32>(light.rgb, 0.0);
}
