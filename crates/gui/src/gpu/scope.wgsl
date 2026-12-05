// Antialiased GPU polyline & translucent fill shader for oscilloscopes,
// synth waveforms, filter curves, ADSR envelopes, sampler peaks, and value curves.
// Supports both direct main rendering and half-res selective phosphor emissive passes.

const EMISSIVE_ENCODE_SCALE: f32 = 0.5;
const STROKE_AA_FEATHER_PX: f32 = 0.85;
const COVERAGE_DISCARD_EPS: f32 = 0.002;

struct Globals {
    viewport: vec2<f32>,
    _pad: vec2<f32>,
}

@group(0) @binding(0)
var<uniform> globals: Globals;

struct CurveIn {
    @location(0) pos: vec2<f32>,
    @location(1) edge: f32,
    @location(2) half_width: f32,
    @location(3) color: vec4<f32>,
    @location(4) emissive: f32,
}

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) edge: f32,
    @location(1) half_width: f32,
    @location(2) color: vec4<f32>,
    @location(3) emissive: f32,
}

@vertex
fn vs_main(v: CurveIn) -> VsOut {
    let ndc = vec2<f32>(
        (v.pos.x / globals.viewport.x) * 2.0 - 1.0,
        1.0 - (v.pos.y / globals.viewport.y) * 2.0,
    );
    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.edge = v.edge;
    out.half_width = v.half_width;
    out.color = v.color;
    out.emissive = v.emissive;
    return out;
}

fn shade_rgba(in: VsOut) -> vec4<f32> {
    var cov = 1.0;
    if in.half_width > 0.0 {
        let dist_px = abs(in.edge) * in.half_width;
        cov = 1.0
            - smoothstep(
                max(in.half_width - STROKE_AA_FEATHER_PX, 0.0),
                in.half_width + STROKE_AA_FEATHER_PX,
                dist_px,
            );
        if cov <= COVERAGE_DISCARD_EPS {
            discard;
        }
    }
    let alpha = in.color.a * cov;
    return vec4<f32>(in.color.rgb, alpha);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return shade_rgba(in);
}

@fragment
fn fs_emissive(in: VsOut) -> @location(0) vec4<f32> {
    let col = shade_rgba(in);
    let emissive = max(in.emissive, 0.0);
    return vec4<f32>(
        col.rgb * (emissive * EMISSIVE_ENCODE_SCALE * col.a),
        col.a,
    );
}
