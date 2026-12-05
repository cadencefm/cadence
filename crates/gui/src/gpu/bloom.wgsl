// Separable 9-tap phosphor bloom blur and hardware-additive bloom composite shader.
// Selective emissive glow composites cleanly over opaque surfaces in painter's order.

const EMISSIVE_DECODE_SCALE: f32 = 2.0;

// 9-tap bilinear-sampled separable Gaussian kernel (sigma ~ 2.0 px).
const GAUSS_W0: f32 = 0.22702703;
const GAUSS_W1: f32 = 0.31621622;
const GAUSS_W2: f32 = 0.07027027;
const GAUSS_OFF1: f32 = 1.3846154;
const GAUSS_OFF2: f32 = 3.2307692;

struct BlurParams {
    texel_dir: vec2<f32>,  // (dx, 0) for horizontal or (0, dy) for vertical
    strength: f32,
    _pad: f32,
}

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> params: BlurParams;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let p = positions[vid];
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_blur(in: VsOut) -> @location(0) vec4<f32> {
    let d = params.texel_dir;
    var acc = textureSample(src_tex, src_sampler, in.uv) * GAUSS_W0;
    acc += textureSample(src_tex, src_sampler, in.uv + d * GAUSS_OFF1) * GAUSS_W1;
    acc += textureSample(src_tex, src_sampler, in.uv - d * GAUSS_OFF1) * GAUSS_W1;
    acc += textureSample(src_tex, src_sampler, in.uv + d * GAUSS_OFF2) * GAUSS_W2;
    acc += textureSample(src_tex, src_sampler, in.uv - d * GAUSS_OFF2) * GAUSS_W2;
    return acc;
}

@fragment
fn fs_composite(in: VsOut) -> @location(0) vec4<f32> {
    let glow = textureSample(src_tex, src_sampler, in.uv);
    return vec4<f32>(glow.rgb * (EMISSIVE_DECODE_SCALE * params.strength), 0.0);
}
