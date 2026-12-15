// Text by the Slug method: a glyph's coverage worked out where it is drawn from the
// quadratic curves of its outline, with no image of any glyph kept anywhere.
//
// The method is Eric Lengyel's ("GPU-Centered Font Rendering Directly from Glyph
// Outlines", Journal of Computer Graphics Techniques 6(2), 2017). From a texel's
// centre one ray runs right and one runs up. Each curve a ray crosses adds or takes
// away the share of the texel on its inner side, and the two rays' sums are weighed
// by how near their crossings are. Which roots of a curve a ray can cross is read
// from the table of his reference shader, MIT licensed, copyright (c) 2017-2026
// Terathon Software LLC. A glyph's box is cut into bands across and up, and a ray
// weighs only the curves its band lists, nearest first so it can stop early.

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

// Where a curve, moved so the texel's centre is at the origin, meets the line
// y = 0: the x of each of its two roots.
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

// What a ray from the texel's centre gathers from the curves of one band: the
// winding it crosses, each crossing counted by the share of the texel past it, and
// how near its nearest crossing is, as a weight. Where `up` holds, the band's curves
// are turned a quarter, so the ray that runs right along them runs up the glyph.
struct Gathered {
    cover: f32,
    weight: f32,
}

fn gather(in: Fragment, header_at: u32, up: bool) -> Gathered {
    let header = bands[header_at];
    let start = in.bands + (header & HEADER_MASK);
    let count = header >> HEADER_SHIFT;
    let texels = select(in.texels.x, in.texels.y, up);
    // Turning the plane a quarter swaps which side of a crossing is inside.
    let sense = select(1.0, -1.0, up);
    var gathered = Gathered(0.0, 0.0);
    for (var i = 0u; i < count; i = i + 1u) {
        let curve = curves[bands[start + i]];
        var from_via = curve.from_via - vec4<f32>(in.em, in.em);
        var to = curve.to.xy - in.em;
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

// The share of a texel inside the glyph's outline: the two rays' shares, each
// weighed by how near its nearest crossing is to the texel's centre, and never less
// than the lesser of them.
fn coverage(in: Fragment) -> f32 {
    let span = in.rect.zw - in.rect.xy;
    let unit = clamp((in.em - in.rect.xy) / span, vec2<f32>(0.0), vec2<f32>(1.0));
    let band = min(vec2<u32>(unit * f32(BANDS)), vec2<u32>(BANDS - 1u));
    let across = gather(in, in.bands + band.y, false);
    let up = gather(in, in.bands + BANDS + band.x, true);
    let weights = across.weight + up.weight;
    let weighed = select(0.0, abs(across.cover * across.weight + up.cover * up.weight) / weights, weights > 0.0);
    return clamp(max(weighed, min(abs(across.cover), abs(up.cover))), 0.0, 1.0);
}

@fragment
fn paint(in: Fragment) -> @location(0) vec4<f32> {
    return in.light * coverage(in);
}

@fragment
fn glow(in: Fragment) -> @location(0) vec4<f32> {
    return glowing(in.light * coverage(in), in.glow);
}
