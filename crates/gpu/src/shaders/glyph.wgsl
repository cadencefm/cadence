// Text by the Slug method: a glyph's coverage worked out where it is drawn from the
// quadratic curves of its outline, with no image of any glyph kept anywhere.
//
// The method is Eric Lengyel's ("GPU-Centered Font Rendering Directly from Glyph
// Outlines", Journal of Computer Graphics Techniques 6(2), 2017). Each horizontal
// ray integrates the exact 1D share along x at its height and each vertical ray
// integrates the exact 1D share along y at its column. Below `MULTI_RAY_TEXELS`
// texels per em, four midpoint-spaced rays per axis integrate the 2D share of the
// texel in one 4-wide vector pass so thin stems, diagonals and sharp corners stay
// accurate; above that threshold one ray per axis suffices. Which roots of a curve
// a ray can cross is read from the table of his reference shader, MIT licensed,
// copyright (c) 2017-2026 Terathon Software LLC.
//
// Where coverage becomes linear blending alpha, `text_weight` applies a luminance-
// dependent contrast and gamma curve (Skia / DirectWrite style) so light text on
// dark surfaces and dark text on light surfaces read with matching stem weight.

// How little a curve may bend, in ems, to be solved as a straight line: where it
// is, its crossing is under a thousandth of a pixel from the line's at any size
// text is drawn.
const STRAIGHT_EM: f32 = 1.0 / 65536.0;
// How little a straight line may climb, in ems, for a ray to be taken to cross it at
// its start: it is level to well under a pixel.
const LEVEL_EM: f32 = 1.0 / 1048576.0;
// Half a texel: how far either side of an edge its coverage ramps.
const HALF: f32 = 0.5;
// For each of the eight patterns of the signs of a curve's three points, whether a
// ray can cross its first root (the low byte) and its second (the high byte).
const ROOTS: u32 = 0x2E74u;
const ROOT_BITS: u32 = 0x0101u;
// Below this many texels per em, cast four midpoint-spaced rays per axis to
// integrate the texel's 2D area accurately across thin strokes and corners.
const MULTI_RAY_TEXELS: f32 = 50.0;
// Four midpoint offsets across [-0.5, +0.5] of a texel.
const QUAD_OFFSETS: vec4<f32> = vec4<f32>(-0.375, -0.125, 0.125, 0.375);

struct Curve {
    // The first point and the control point, then the last point, in ems, y up.
    from_via: vec4<f32>,
    to: vec4<f32>,
}

@group(1) @binding(0) var<storage, read> curves: array<Curve>;
@group(1) @binding(1) var<storage, read> bands: array<u32>;

struct Glyph {
    // Where the glyph's origin falls, in the frame's pixels.
    @location(0) origin: vec2<f32>,
    // How far in the frame's pixels one em to the right of the origin lies, and
    // one em above it.
    @location(1) across: vec2<f32>,
    @location(2) up: vec2<f32>,
    // The outline's bounds in ems: left, bottom, right and top.
    @location(3) rect: vec4<f32>,
    @location(4) light: vec4<f32>,
    // Where the glyph's bands start.
    @location(5) bands: u32,
    @location(6) glow: f32,
}

struct Fragment {
    @builtin(position) position: vec4<f32>,
    // Where the fragment is, in the glyph's ems.
    @location(0) em: vec2<f32>,
    @location(1) @interpolate(flat) rect: vec4<f32>,
    @location(2) @interpolate(flat) light: vec4<f32>,
    @location(3) @interpolate(flat) bands: u32,
    // How many texels an em spans, along the glyph's x and its y.
    @location(4) @interpolate(flat) texels: vec2<f32>,
    @location(5) @interpolate(flat) glow: f32,
}

@vertex
fn place(@builtin(vertex_index) index: u32, glyph: Glyph) -> Fragment {
    let texels = vec2<f32>(length(glyph.across), length(glyph.up)) / view.texel;
    // Out to half a texel past the outline's bounds, where its coverage runs out.
    let reach = HALF / texels;
    let em = mix(glyph.rect.xy - reach, glyph.rect.zw + reach, corner(index));
    var out: Fragment;
    out.position = placed(glyph.origin + glyph.across * em.x + glyph.up * em.y);
    out.em = em;
    out.rect = glyph.rect;
    out.light = glyph.light;
    out.bands = glyph.bands;
    out.texels = texels;
    out.glow = glyph.glow;
    return out;
}

// Which of a curve's roots a ray along y = 0 crosses, from the signs of its three
// points' heights: the first where bit 0 is set, the second where bit 8 is.
fn root_code(y1: f32, y2: f32, y3: f32) -> u32 {
    let i1 = bitcast<u32>(y1) >> 31u;
    let i2 = bitcast<u32>(y2) >> 30u;
    let i3 = bitcast<u32>(y3) >> 29u;
    var shift = (i2 & 2u) | (i1 & ~2u);
    shift = (i3 & 4u) | (shift & ~4u);
    return (ROOTS >> shift) & ROOT_BITS;
}

// Four-wide root eligibility code for four parallel rays at once.
fn root_code4(y1: vec4<f32>, y2: vec4<f32>, y3: vec4<f32>) -> vec4<u32> {
    let i1 = bitcast<vec4<u32>>(y1) >> vec4<u32>(31u);
    let i2 = bitcast<vec4<u32>>(y2) >> vec4<u32>(30u);
    let i3 = bitcast<vec4<u32>>(y3) >> vec4<u32>(29u);
    var shift = (i2 & vec4<u32>(2u)) | (i1 & vec4<u32>(~2u));
    shift = (i3 & vec4<u32>(4u)) | (shift & vec4<u32>(~4u));
    return (vec4<u32>(ROOTS) >> shift) & vec4<u32>(ROOT_BITS);
}

// Where a curve, moved so the sample point is at the origin, meets the line y = 0:
// the x of each of its two roots.
fn crossings(from_via: vec4<f32>, to: vec2<f32>) -> vec2<f32> {
    let a = from_via.xy - from_via.zw * 2.0 + to;
    let b = from_via.xy - from_via.zw;
    var t1: f32;
    var t2: f32;
    if abs(a.y) < STRAIGHT_EM {
        t1 = select(from_via.y * (0.5 / b.y), 0.0, abs(b.y) < LEVEL_EM);
        t2 = t1;
    } else {
        let d = sqrt(max(b.y * b.y - a.y * from_via.y, 0.0));
        t1 = (b.y - d) / a.y;
        t2 = (b.y + d) / a.y;
    }
    return vec2<f32>(
        (a.x * t1 - b.x * 2.0) * t1 + from_via.x,
        (a.x * t2 - b.x * 2.0) * t2 + from_via.x,
    );
}

// What a ray (or four-ray bundle) gathers from the curves of one axis: average
// coverage across its rays and summed edge-proximity weight.
struct Gathered {
    cover: f32,
    weight: f32,
}

fn band_of(coord: f32, lo: f32, span: f32) -> u32 {
    let unit = clamp((coord - lo) / span, 0.0, 1.0);
    return min(u32(unit * f32(BANDS)), BANDS - 1u);
}

fn gather_ray(in: Fragment, at: vec2<f32>, span: vec2<f32>, up: bool) -> Gathered {
    if up {
        if at.x < in.rect.x || at.x > in.rect.z {
            return Gathered(0.0, 0.0);
        }
    } else {
        if at.y < in.rect.y || at.y > in.rect.w {
            return Gathered(0.0, 0.0);
        }
    }
    let b = select(
        band_of(at.y, in.rect.y, span.y),
        band_of(at.x, in.rect.x, span.x),
        up,
    );
    let header_at = select(in.bands + b, in.bands + BANDS + b, up);
    let header = bands[header_at];
    let start = in.bands + (header & HEADER_MASK);
    let count = header >> HEADER_SHIFT;
    let texels = select(in.texels.x, in.texels.y, up);
    // Turning the plane a quarter swaps which side of a crossing is inside.
    let sense = select(1.0, -1.0, up);
    var gathered = Gathered(0.0, 0.0);
    for (var i = 0u; i < count; i = i + 1u) {
        let curve = curves[bands[start + i]];
        var from_via = curve.from_via - vec4<f32>(at, at);
        var to = curve.to.xy - at;
        if up {
            from_via = from_via.yxwz;
            to = to.yx;
        }
        // The band's curves come furthest first: once one lies wholly behind the
        // ray's start, past where it could reach the texel, so do the rest.
        if max(max(from_via.x, from_via.z), to.x) * texels < -HALF {
            break;
        }
        let code = root_code(from_via.y, from_via.w, to.y);
        if code != 0u {
            let r = crossings(from_via, to) * texels;
            if (code & 1u) != 0u {
                gathered.cover += sense * clamp(r.x + HALF, 0.0, 1.0);
                gathered.weight = max(gathered.weight, clamp(1.0 - abs(r.x) / HALF, 0.0, 1.0));
            }
            if code > 1u {
                gathered.cover -= sense * clamp(r.y + HALF, 0.0, 1.0);
                gathered.weight = max(gathered.weight, clamp(1.0 - abs(r.y) / HALF, 0.0, 1.0));
            }
        }
    }
    return gathered;
}

// Casts four parallel midpoint-spaced rays across one texel along one axis.
// When all four rays lie inside one band and inside the glyph's box, each curve is
// loaded once and solved across all four rays in vector registers.
fn gather_quad(in: Fragment, span: vec2<f32>, up: bool) -> Gathered {
    let cut_em = select(in.em.y, in.em.x, up);
    let cut_lo = select(in.rect.y, in.rect.x, up);
    let cut_hi = select(in.rect.w, in.rect.z, up);
    let cut_span = select(span.y, span.x, up);
    let cut_texel = 1.0 / select(in.texels.y, in.texels.x, up);
    let offs = QUAD_OFFSETS * cut_texel;
    let min_cut = cut_em + offs.x;
    let max_cut = cut_em + offs.w;

    if max_cut < cut_lo || min_cut > cut_hi {
        return Gathered(0.0, 0.0);
    }

    let b_lo = band_of(min_cut, cut_lo, cut_span);
    let b_hi = band_of(max_cut, cut_lo, cut_span);
    if b_lo == b_hi && min_cut >= cut_lo && max_cut <= cut_hi {
        let header_at = select(in.bands + b_lo, in.bands + BANDS + b_lo, up);
        let header = bands[header_at];
        let start = in.bands + (header & HEADER_MASK);
        let count = header >> HEADER_SHIFT;
        let texels = select(in.texels.x, in.texels.y, up);
        let sense = select(1.0, -1.0, up);
        var covers = vec4<f32>(0.0);
        var weights = vec4<f32>(0.0);
        for (var i = 0u; i < count; i = i + 1u) {
            let curve = curves[bands[start + i]];
            var from_via = curve.from_via - vec4<f32>(in.em, in.em);
            var to = curve.to.xy - in.em;
            if up {
                from_via = from_via.yxwz;
                to = to.yx;
            }
            if max(max(from_via.x, from_via.z), to.x) * texels < -HALF {
                break;
            }
            let cy_min = min(min(from_via.y, from_via.w), to.y);
            let cy_max = max(max(from_via.y, from_via.w), to.y);
            if cy_max < offs.x || cy_min > offs.w {
                continue;
            }
            let y1 = vec4<f32>(from_via.y) - offs;
            let y2 = vec4<f32>(from_via.w) - offs;
            let y3 = vec4<f32>(to.y) - offs;
            let code = root_code4(y1, y2, y3);
            if any(code != vec4<u32>(0u)) {
                let a = from_via.xy - from_via.zw * 2.0 + to;
                let b = from_via.xy - from_via.zw;
                var t1: vec4<f32>;
                var t2: vec4<f32>;
                if abs(a.y) < STRAIGHT_EM {
                    let inv = select(0.5 / b.y, 0.0, abs(b.y) < LEVEL_EM);
                    t1 = y1 * inv;
                    t2 = t1;
                } else {
                    let d = sqrt(max(vec4<f32>(b.y * b.y) - a.y * y1, vec4<f32>(0.0)));
                    let inv_ay = 1.0 / a.y;
                    t1 = (vec4<f32>(b.y) - d) * inv_ay;
                    t2 = (vec4<f32>(b.y) + d) * inv_ay;
                }
                let c1 = (code & vec4<u32>(1u)) != vec4<u32>(0u);
                if any(c1) {
                    let r1 = ((a.x * t1 - b.x * 2.0) * t1 + from_via.x) * texels;
                    let cov1 = sense * clamp(r1 + HALF, vec4<f32>(0.0), vec4<f32>(1.0));
                    let w1 = clamp(1.0 - abs(r1) / HALF, vec4<f32>(0.0), vec4<f32>(1.0));
                    covers += select(vec4<f32>(0.0), cov1, c1);
                    weights = max(weights, select(vec4<f32>(0.0), w1, c1));
                }
                let c2 = code > vec4<u32>(1u);
                if any(c2) {
                    let r2 = ((a.x * t2 - b.x * 2.0) * t2 + from_via.x) * texels;
                    let cov2 = sense * clamp(r2 + HALF, vec4<f32>(0.0), vec4<f32>(1.0));
                    let w2 = clamp(1.0 - abs(r2) / HALF, vec4<f32>(0.0), vec4<f32>(1.0));
                    covers -= select(vec4<f32>(0.0), cov2, c2);
                    weights = max(weights, select(vec4<f32>(0.0), w2, c2));
                }
            }
        }
        let clamped = clamp(abs(covers), vec4<f32>(0.0), vec4<f32>(1.0));
        return Gathered(dot(clamped, vec4<f32>(0.25)), dot(weights, vec4<f32>(1.0)));
    }

    var sum_c = 0.0;
    var sum_w = 0.0;
    for (var k = 0u; k < 4u; k = k + 1u) {
        let off = offs[k];
        let at = select(
            in.em + vec2<f32>(0.0, off),
            in.em + vec2<f32>(off, 0.0),
            up,
        );
        let g = gather_ray(in, at, span, up);
        sum_c += clamp(abs(g.cover), 0.0, 1.0);
        sum_w += g.weight;
    }
    return Gathered(sum_c * 0.25, sum_w);
}

// The share of a texel inside the glyph's outline.
fn coverage(in: Fragment) -> f32 {
    let span = in.rect.zw - in.rect.xy;
    let smallest = min(in.texels.x, in.texels.y);
    if smallest >= MULTI_RAY_TEXELS {
        let across = gather_ray(in, in.em, span, false);
        let up = gather_ray(in, in.em, span, true);
        let weights = across.weight + up.weight;
        let weighed = select(
            0.0,
            abs(across.cover * across.weight + up.cover * up.weight) / weights,
            weights > 0.0,
        );
        return clamp(max(weighed, min(abs(across.cover), abs(up.cover))), 0.0, 1.0);
    }
    let across = gather_quad(in, span, false);
    let up = gather_quad(in, span, true);
    let weights = across.weight + up.weight;
    let weighed = select(
        0.5 * (across.cover + up.cover),
        (across.cover * across.weight + up.cover * up.weight) / weights,
        weights > 0.0,
    );
    return clamp(weighed, 0.0, 1.0);
}

// Adjusts geometric coverage by the text colour's perceptual luminance so linear
// alpha blending preserves matching stem weight for light-on-dark and dark-on-light
// text (Skia / DirectWrite gamma and contrast treatment).
fn text_weight(cov: f32, light: vec4<f32>) -> f32 {
    let c = clamp(cov, 0.0, 1.0);
    let straight = light.rgb / max(light.a, 1e-6);
    let lin_luma = clamp(
        dot(straight, vec3<f32>(TEXT_LUMA_R, TEXT_LUMA_G, TEXT_LUMA_B)),
        0.0,
        1.0,
    );
    let luma = pow(lin_luma, 1.0 / TEXT_GAMMA);
    let polarity = smoothstep(0.0, 1.0, luma);
    let dark_ink = 1.0 - pow(1.0 - c, TEXT_GAMMA);
    let light_ink = pow(c, TEXT_GAMMA);
    return mix(dark_ink, light_ink, polarity);
}

@fragment
fn paint(in: Fragment) -> @location(0) vec4<f32> {
    return in.light * text_weight(coverage(in), in.light);
}

@fragment
fn glow(in: Fragment) -> @location(0) vec4<f32> {
    return glowing(in.light * text_weight(coverage(in), in.light), in.glow);
}
