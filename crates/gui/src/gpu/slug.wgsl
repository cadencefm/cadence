// ============================================================================
// Slug GPU Vector Outline Shader for Cadence (`wgpu` WGSL)
//
// Based on the Slug algorithm by Eric Lengyel (http://sluglibrary.com/).
// Reference shader algorithm Copyright (c) 2017-2026, Terathon Software LLC
// (Released under the MIT License; US Patent #10,373,352 dedicated to the
// public domain March 2026). Adapted to idiomatic WGSL with NaN/Inf-safe root
// solvers, Lengyel weighted-average coverage, theme-aware linear stem
// compensation, and Cadence selective premultiplied emissive bloom output.
// ============================================================================

const EMISSIVE_ENCODE_SCALE: f32 = 0.5;
const DILATION_PX: f32 = 0.75;

// Packed band index & header layout mirrored identically from `crates/gui/src/font.rs`.
const BAND_HEADER_OFFSET_MASK: u32 = 0xFFFFu;
const BAND_HEADER_COUNT_SHIFT: u32 = 16u;
const BAND_LOC_OFFSET_MASK: u32 = 0x0FFFFFFFu;
const BAND_LOC_COUNT_SHIFT: u32 = 28u;

// Numerical tolerances mirrored from `crates/gui/src/font.rs`.
const MIN_AXIS_LEN_PX: f32 = 1e-4;
const MIN_DERIV_EM: f32 = 1e-5;
const MIN_RECT_SPAN_EM: f32 = 1e-5;
const BAND_UV_MAX: f32 = 0.999999;
const LINEAR_POLY_EPS: f32 = 1e-5;
const LINEAR_SLOPE_EPS: f32 = 1e-6;
const COVERAGE_WEIGHT_FLOOR: f32 = 1.0 / 65536.0;
const COVERAGE_DISCARD_EPS: f32 = 0.002;

// Theme-aware linear stem compensation at small physical sizes (< 16 px/em).
const REC709_LUMA_WEIGHTS: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);
const SMALL_TEXT_PX_CUTOFF: f32 = 16.0;
const SMALL_TEXT_RAMP_SPAN: f32 = 8.0;
const BRIGHT_LUMA_LO: f32 = 0.08;
const BRIGHT_LUMA_HI: f32 = 0.35;
const DARK_THEME_STEM_GAMMA: f32 = 0.84;
const LIGHT_THEME_STEM_GAMMA: f32 = 1.04;

struct Globals {
    viewport: vec2<f32>,
    _pad: vec2<f32>,
}

struct SlugCurve {
    p01: vec4<f32>,    // (p0.x, p0.y, p1.x, p1.y) in Y-up em-space
    p2_pad: vec4<f32>, // (p2.x, p2.y, 0.0, 0.0) in Y-up em-space
}

@group(0) @binding(0)
var<uniform> globals: Globals;

@group(1) @binding(0)
var<storage, read> slug_curves: array<SlugCurve>;

@group(1) @binding(1)
var<storage, read> slug_bands: array<u32>;

struct GlyphIn {
    @location(0) origin: vec2<f32>,
    @location(1) axis_x: vec2<f32>,
    @location(2) axis_y: vec2<f32>,
    @location(3) em_rect: vec4<f32>,
    @location(4) color: vec4<f32>,
    @location(5) band_packed: u32,
    @location(6) emissive: f32,
}

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) em_pos: vec2<f32>,
    @location(1) @interpolate(flat) em_rect: vec4<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) band_loc: vec2<u32>,
    @location(4) @interpolate(flat) px_em_emissive: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: GlyphIn) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let uv = corners[vid];

    // Dynamic half-pixel dilation in em-space so AA fringes never clip on quad edges.
    let len_x = max(length(inst.axis_x), MIN_AXIS_LEN_PX);
    let len_y = max(length(inst.axis_y), MIN_AXIS_LEN_PX);
    let pad_em = vec2<f32>(DILATION_PX / len_x, DILATION_PX / len_y);

    let em_min = inst.em_rect.xy - pad_em;
    let em_max = inst.em_rect.zw + pad_em;
    let em_pos = mix(em_min, em_max, uv);

    let px = inst.origin + inst.axis_x * em_pos.x + inst.axis_y * em_pos.y;
    let ndc = vec2<f32>(
        (px.x / globals.viewport.x) * 2.0 - 1.0,
        1.0 - (px.y / globals.viewport.y) * 2.0,
    );

    let band_offset = inst.band_packed & BAND_LOC_OFFSET_MASK;
    let band_count = inst.band_packed >> BAND_LOC_COUNT_SHIFT;

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.em_pos = em_pos;
    out.em_rect = inst.em_rect;
    out.color = inst.color;
    out.band_loc = vec2<u32>(band_offset, band_count);
    out.px_em_emissive = vec2<f32>(min(len_x, len_y), inst.emissive);
    return out;
}

// Compute Lengyel's 4-bit root eligibility code from the signs of (y1, y2, y3).
fn calc_root_code(y1: f32, y2: f32, y3: f32) -> u32 {
    let i1 = bitcast<u32>(y1) >> 31u;
    let i2 = bitcast<u32>(y2) >> 30u;
    let i3 = bitcast<u32>(y3) >> 29u;
    var shift = (i2 & 2u) | (i1 & ~2u);
    shift = (i3 & 4u) | (shift & ~4u);
    return (0x2E74u >> shift) & 0x0101u;
}

// NaN/Inf-safe horizontal ray intersection: solves y(t) = 0 and returns [x(t1), x(t2)].
fn solve_horiz_poly(p01: vec4<f32>, p2: vec2<f32>) -> vec2<f32> {
    let a = p01.xy - p01.zw * 2.0 + p2;
    let b = p01.xy - p01.zw;
    var t1: f32;
    var t2: f32;

    if abs(a.y) < LINEAR_POLY_EPS {
        if abs(b.y) < LINEAR_SLOPE_EPS {
            t1 = 0.0;
        } else {
            t1 = p01.y * (0.5 / b.y);
        }
        t2 = t1;
    } else {
        let ra = 1.0 / a.y;
        let d = sqrt(max(b.y * b.y - a.y * p01.y, 0.0));
        t1 = (b.y - d) * ra;
        t2 = (b.y + d) * ra;
    }
    return vec2<f32>(
        (a.x * t1 - b.x * 2.0) * t1 + p01.x,
        (a.x * t2 - b.x * 2.0) * t2 + p01.x,
    );
}

// NaN/Inf-safe vertical ray intersection: solves x(t) = 0 and returns [y(t1), y(t2)].
fn solve_vert_poly(p01: vec4<f32>, p2: vec2<f32>) -> vec2<f32> {
    let a = p01.xy - p01.zw * 2.0 + p2;
    let b = p01.xy - p01.zw;
    var t1: f32;
    var t2: f32;

    if abs(a.x) < LINEAR_POLY_EPS {
        if abs(b.x) < LINEAR_SLOPE_EPS {
            t1 = 0.0;
        } else {
            t1 = p01.x * (0.5 / b.x);
        }
        t2 = t1;
    } else {
        let ra = 1.0 / a.x;
        let d = sqrt(max(b.x * b.x - a.x * p01.x, 0.0));
        t1 = (b.x - d) * ra;
        t2 = (b.x + d) * ra;
    }
    return vec2<f32>(
        (a.y * t1 - b.y * 2.0) * t1 + p01.y,
        (a.y * t2 - b.y * 2.0) * t2 + p01.y,
    );
}

fn hypot_vec2(a: f32, b: f32) -> f32 {
    return sqrt(a * a + b * b);
}

fn eval_slug_coverage(in: VsOut) -> f32 {
    // Evaluate hardware derivatives in uniform control flow before any non-uniform branch.
    let em_dx = dpdx(in.em_pos);
    let em_dy = dpdy(in.em_pos);

    let band_base = in.band_loc.x;
    let band_count = in.band_loc.y;
    if band_count == 0u {
        return 0.0;
    }

    // Rotation- and zoom-aware physical pixels per em unit.
    let pixels_per_em = vec2<f32>(
        1.0 / max(hypot_vec2(em_dx.x, em_dy.x), MIN_DERIV_EM),
        1.0 / max(hypot_vec2(em_dx.y, em_dy.y), MIN_DERIV_EM),
    );

    let rect_span = max(in.em_rect.zw - in.em_rect.xy, vec2<f32>(MIN_RECT_SPAN_EM));
    let band_uv = clamp((in.em_pos - in.em_rect.xy) / rect_span, vec2<f32>(0.0), vec2<f32>(BAND_UV_MAX));
    let h_idx = u32(band_uv.y * f32(band_count));
    let v_idx = u32(band_uv.x * f32(band_count));

    // 1. Horizontal (+X) ray winding accumulation with edge-proximity weighting.
    let h_hdr = slug_bands[band_base + h_idx];
    let h_start = band_base + (h_hdr & BAND_HEADER_OFFSET_MASK);
    let h_len = h_hdr >> BAND_HEADER_COUNT_SHIFT;
    var x_cov = 0.0;
    var x_wgt = 0.0;

    for (var i = 0u; i < h_len; i = i + 1u) {
        let cid = slug_bands[h_start + i];
        let c = slug_curves[cid];
        let p01 = c.p01 - vec4<f32>(in.em_pos, in.em_pos);
        let p2 = c.p2_pad.xy - in.em_pos;

        // Horizontal bands are sorted by descending max_x: early exit.
        if max(max(p01.x, p01.z), p2.x) * pixels_per_em.x < -0.5 {
            break;
        }
        let code = calc_root_code(p01.y, p01.w, p2.y);
        if code != 0u {
            let r = solve_horiz_poly(p01, p2) * pixels_per_em.x;
            if (code & 1u) != 0u {
                x_cov = x_cov + clamp(r.x + 0.5, 0.0, 1.0);
                x_wgt = max(x_wgt, clamp(1.0 - abs(r.x) * 2.0, 0.0, 1.0));
            }
            if code > 1u {
                x_cov = x_cov - clamp(r.y + 0.5, 0.0, 1.0);
                x_wgt = max(x_wgt, clamp(1.0 - abs(r.y) * 2.0, 0.0, 1.0));
            }
        }
    }

    // 2. Vertical (+Y) ray winding accumulation with edge-proximity weighting.
    let v_hdr = slug_bands[band_base + band_count + v_idx];
    let v_start = band_base + (v_hdr & BAND_HEADER_OFFSET_MASK);
    let v_len = v_hdr >> BAND_HEADER_COUNT_SHIFT;
    var y_cov = 0.0;
    var y_wgt = 0.0;

    for (var j = 0u; j < v_len; j = j + 1u) {
        let cid = slug_bands[v_start + j];
        let c = slug_curves[cid];
        let p01 = c.p01 - vec4<f32>(in.em_pos, in.em_pos);
        let p2 = c.p2_pad.xy - in.em_pos;

        // Vertical bands are sorted by descending max_y: early exit.
        if max(max(p01.y, p01.w), p2.y) * pixels_per_em.y < -0.5 {
            break;
        }
        let code = calc_root_code(p01.x, p01.z, p2.x);
        if code != 0u {
            let r = solve_vert_poly(p01, p2) * pixels_per_em.y;
            if (code & 1u) != 0u {
                y_cov = y_cov - clamp(r.x + 0.5, 0.0, 1.0);
                y_wgt = max(y_wgt, clamp(1.0 - abs(r.x) * 2.0, 0.0, 1.0));
            }
            if code > 1u {
                y_cov = y_cov + clamp(r.y + 0.5, 0.0, 1.0);
                y_wgt = max(y_wgt, clamp(1.0 - abs(r.y) * 2.0, 0.0, 1.0));
            }
        }
    }

    // Lengyel weighted-average coverage combination (exact AA on all 4 sides of stems).
    let raw_cov = clamp(
        max(
            abs(x_cov * x_wgt + y_cov * y_wgt) / max(x_wgt + y_wgt, COVERAGE_WEIGHT_FLOOR),
            min(abs(x_cov), abs(y_cov)),
        ),
        0.0,
        1.0,
    );
    if raw_cov <= 0.0 {
        return 0.0;
    }

    // Theme-aware linear stem compensation at small physical sizes (< SMALL_TEXT_PX_CUTOFF).
    let luma = dot(in.color.rgb, REC709_LUMA_WEIGHTS);
    let bright_t = smoothstep(BRIGHT_LUMA_LO, BRIGHT_LUMA_HI, luma);
    let small_t = clamp((SMALL_TEXT_PX_CUTOFF - in.px_em_emissive.x) / SMALL_TEXT_RAMP_SPAN, 0.0, 1.0);
    let gamma = mix(1.0, mix(LIGHT_THEME_STEM_GAMMA, DARK_THEME_STEM_GAMMA, bright_t), small_t);
    return pow(raw_cov, gamma);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let cov = eval_slug_coverage(in);
    if cov <= COVERAGE_DISCARD_EPS {
        discard;
    }
    return vec4<f32>(in.color.rgb, in.color.a * cov);
}

@fragment
fn fs_emissive(in: VsOut) -> @location(0) vec4<f32> {
    let cov = eval_slug_coverage(in);
    if cov <= COVERAGE_DISCARD_EPS {
        discard;
    }
    let alpha = in.color.a * cov;
    let emissive = max(in.px_em_emissive.y, 0.0);
    // Encode linear emissive [0, 2] into Rgba8Unorm [0, 1] premultiplied by alpha
    // so Porter-Duff OVER preserves exact Z-order occlusion behind opaque surfaces.
    return vec4<f32>(
        in.color.rgb * (emissive * EMISSIVE_ENCODE_SCALE * alpha),
        alpha,
    );
}
