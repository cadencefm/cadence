// Instanced analytic SDF rounded-rectangle shader with 2-stop gradients, analytical
// radial optical glow (negative `params.w`), crisp hairline borders, diagonal hatch
// bands (`params.w > 1.0`), 1-LSB IGN dithering, and main / half-res emissive passes.

const EMISSIVE_ENCODE_SCALE: f32 = 0.5;
const RADIAL_MODE_THRESHOLD: f32 = -0.5;
const ELLIPSE_RADIUS_RATIO: f32 = 0.98;
const QUAD_AA_PAD_PX: f32 = 1.0;
const MAIN_AA_PX: f32 = 0.75;
const EMISSIVE_AA_PX: f32 = 1.0;
const OUTER_ALPHA_DISCARD_EPS: f32 = 0.001;
const FINAL_ALPHA_DISCARD_EPS: f32 = 0.0005;
const GRADIENT_DELTA_EPS: f32 = 0.002;
const HATCH_STRIPE_IN_LO: f32 = 0.42;
const HATCH_STRIPE_IN_HI: f32 = 0.48;
const HATCH_STRIPE_OUT_LO: f32 = 0.56;
const HATCH_STRIPE_OUT_HI: f32 = 0.62;
const HATCH_BASE_ALPHA: f32 = 0.45;
const HATCH_STRIPE_ALPHA: f32 = 0.55;
// Jimenez 2014 Interleaved Gradient Noise constants.
const IGN_SCALE: f32 = 52.9829189;
const IGN_DIR: vec2<f32> = vec2<f32>(0.06711056, 0.00583715);
// sRGB IEC 61966-2-1 low-end linear slope & 8-bit LSB dither amplitudes.
const SRGB_LOW_SLOPE: f32 = 12.92;
const DITHER_LINEAR_STRENGTH: f32 = 2.2 / 255.0;
const DITHER_ALPHA_LSB: f32 = 1.0 / 255.0;

struct Globals {
    viewport: vec2<f32>,
    _pad: vec2<f32>,
}

@group(0) @binding(0)
var<uniform> globals: Globals;

struct QuadIn {
    @location(0) rect: vec4<f32>,         // x, y, w, h in physical px
    @location(1) color_top: vec4<f32>,
    @location(2) color_bottom: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) params: vec4<f32>,       // radius, border_width, emissive, hatch_period (< -0.5 = radial glow)
}

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) color_top: vec4<f32>,
    @location(3) color_bottom: vec4<f32>,
    @location(4) border_color: vec4<f32>,
    @location(5) params: vec4<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: QuadIn) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let uv = corners[vid];
    let size = inst.rect.zw;
    let local = uv * (size + vec2<f32>(QUAD_AA_PAD_PX * 2.0)) - vec2<f32>(QUAD_AA_PAD_PX);
    let px = inst.rect.xy + local;
    let ndc = vec2<f32>(
        (px.x / globals.viewport.x) * 2.0 - 1.0,
        1.0 - (px.y / globals.viewport.y) * 2.0,
    );

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local_pos = local;
    out.size = size;
    out.color_top = inst.color_top;
    out.color_bottom = inst.color_bottom;
    out.border_color = inst.border_color;
    out.params = inst.params;
    return out;
}

fn sdf_rounded_box(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - half_size + vec2<f32>(radius);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

fn interleaved_gradient_noise(frag_coord: vec2<f32>) -> f32 {
    return fract(IGN_SCALE * fract(dot(frag_coord, IGN_DIR)));
}

fn shade_rgba(in: VsOut, aa: f32) -> vec4<f32> {
    let half_size = max(in.size * 0.5, vec2<f32>(0.5));
    let p = in.local_pos - half_size;
    let min_half = min(half_size.x, half_size.y);
    let radius = clamp(in.params.x, 0.0, min_half);
    let border_w = max(in.params.y, 0.0);
    let mode_param = in.params.w;

    let d = sdf_rounded_box(p, half_size, radius);
    let outer_alpha = 1.0 - smoothstep(-aa, aa, d);
    if outer_alpha <= OUTER_ALPHA_DISCARD_EPS {
        discard;
    }

    var fill: vec4<f32>;
    if mode_param < RADIAL_MODE_THRESHOLD {
        // Smooth C^2 analytical radial falloff (`(1 - r^2)^3`) with zero Mach-band rings:
        // - Circular / full-ellipse mode when `params.x >= min_half * ELLIPSE_RADIUS_RATIO`
        // - Rounded-box Euclidean skirt mode when `params.x < min_half * ELLIPSE_RADIUS_RATIO`
        var r_norm: f32;
        if in.params.x >= min_half * ELLIPSE_RADIUS_RATIO {
            r_norm = clamp(length(p / half_size), 0.0, 1.0);
        } else {
            let falloff_r = max(radius, 1.0);
            let core = max(half_size - vec2<f32>(falloff_r), vec2<f32>(0.0));
            let radial_q = max(abs(p) - core, vec2<f32>(0.0));
            r_norm = clamp(length(radial_q) / falloff_r, 0.0, 1.0);
        }
        let s = 1.0 - r_norm * r_norm;
        let radial_weight = s * s * s;
        fill = mix(in.color_top, in.color_bottom, r_norm);
        fill.a = fill.a * radial_weight;
    } else {
        let t = clamp(in.local_pos.y / max(in.size.y, 1.0), 0.0, 1.0);
        fill = mix(in.color_top, in.color_bottom, t);

        // Optional crisp diagonal hatch band (for pending loop / override bands).
        if mode_param > 1.0 {
            let diag = in.local_pos.x + in.local_pos.y;
            let phase = fract(diag / mode_param);
            let stripe = smoothstep(HATCH_STRIPE_IN_LO, HATCH_STRIPE_IN_HI, phase)
                - smoothstep(HATCH_STRIPE_OUT_LO, HATCH_STRIPE_OUT_HI, phase);
            fill = vec4<f32>(fill.rgb, fill.a * (HATCH_BASE_ALPHA + HATCH_STRIPE_ALPHA * stripe));
        }
    }

    var final_col = fill;
    if border_w > 0.0 && in.border_color.a > OUTER_ALPHA_DISCARD_EPS {
        let inner_d = d + border_w;
        let border_mix = smoothstep(-aa, aa, inner_d);
        let bcol = in.border_color;
        let out_a = mix(fill.a, bcol.a, border_mix);
        let out_rgb = mix(fill.rgb * fill.a, bcol.rgb * bcol.a, border_mix) / max(out_a, 1e-5);
        final_col = vec4<f32>(out_rgb, out_a);
    }

    final_col.a = final_col.a * outer_alpha;
    if final_col.a <= FINAL_ALPHA_DISCARD_EPS {
        discard;
    }
    return final_col;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var col = shade_rgba(in, MAIN_AA_PX);
    let is_radial = in.params.w < RADIAL_MODE_THRESHOLD;
    let has_grad = any(abs(in.color_top - in.color_bottom) > vec4<f32>(GRADIENT_DELTA_EPS));
    if is_radial || has_grad {
        let ign = interleaved_gradient_noise(in.clip_pos.xy) - 0.5;
        let lsb_linear = max(
            vec3<f32>(DITHER_ALPHA_LSB / SRGB_LOW_SLOPE),
            col.rgb * DITHER_LINEAR_STRENGTH,
        );
        col = vec4<f32>(
            clamp(col.rgb + ign * lsb_linear, vec3<f32>(0.0), vec3<f32>(1.0)),
            clamp(col.a + ign * DITHER_ALPHA_LSB, 0.0, 1.0),
        );
    }
    return col;
}

@fragment
fn fs_emissive(in: VsOut) -> @location(0) vec4<f32> {
    let final_col = shade_rgba(in, EMISSIVE_AA_PX);
    let emissive = max(in.params.z, 0.0);
    let ign = interleaved_gradient_noise(in.clip_pos.xy) - 0.5;
    let dither = select(0.0, ign * DITHER_ALPHA_LSB, emissive > OUTER_ALPHA_DISCARD_EPS);
    // Encode linear emissive [0, 2] into Rgba8Unorm [0, 1] premultiplied by alpha
    // so Porter-Duff OVER preserves exact Z-order occlusion behind opaque cards.
    let enc_rgb = clamp(
        final_col.rgb * (emissive * EMISSIVE_ENCODE_SCALE * final_col.a) + vec3<f32>(dither),
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
    return vec4<f32>(enc_rgb, final_col.a);
}
