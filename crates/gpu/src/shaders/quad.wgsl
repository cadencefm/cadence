// A rectangle with rounded corners, by its signed distance: filled from its top
// colour to its bottom one, hatched where it is hatched, and bordered inside its
// edge.

// How wide a hatch line is, in points.
const HATCH_WIDTH: f32 = 1.0;
// One over the square root of two: how far along the normal of a line rising at
// forty-five degrees a step of one pixel right or down moves.
const DIAGONAL: f32 = 0.70710678;

struct Quad {
    // Left, top, width and height, in the frame's pixels.
    @location(0) rect: vec4<f32>,
    // The light of the fill at the top edge and at the bottom one.
    @location(1) top: vec4<f32>,
    @location(2) bottom: vec4<f32>,
    // The light of the border.
    @location(3) border: vec4<f32>,
    // The corners' radius, the border's width and the hatch lines' spacing, in
    // pixels, and how much it glows.
    @location(4) form: vec4<f32>,
}

struct Fragment {
    @builtin(position) position: vec4<f32>,
    // Left, top, width and height, in pixels.
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) top: vec4<f32>,
    @location(2) @interpolate(flat) bottom: vec4<f32>,
    @location(3) @interpolate(flat) border: vec4<f32>,
    @location(4) @interpolate(flat) form: vec4<f32>,
}

@vertex
fn place(@builtin(vertex_index) index: u32, quad: Quad) -> Fragment {
    // Out to a texel past the edge, where an edge's coverage runs out.
    let reach = vec2<f32>(view.texel);
    let local = corner(index) * (quad.rect.zw + 2.0 * reach) - reach;
    var out: Fragment;
    out.position = placed(quad.rect.xy + local);
    out.rect = quad.rect;
    out.top = quad.top;
    out.bottom = quad.bottom;
    out.border = quad.border;
    out.form = quad.form;
    return out;
}

// How far `p` is outside a rounded box centred on the origin, inward negative.
fn box_distance(p: vec2<f32>, half: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(radius);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

// The share of a texel at `local` inside the rounded rectangle, moved in from its
// edge by `inset`. Along a straight edge the box filter is exact, and holds a shape
// thinner than a texel to its true share; at a corner the distance gives the share.
fn covered(local: vec2<f32>, size: vec2<f32>, radius: f32, inset: f32) -> f32 {
    let square = spanned(local.x, inset, size.x - inset) * spanned(local.y, inset, size.y - inset);
    let half = 0.5 * size;
    let curved = inside(box_distance(local - half, half, radius) + inset);
    return min(square, curved);
}

// The share of a texel on a hatch line: lines rising from left to right, `spacing`
// apart, one through the top left corner.
fn hatched(local: vec2<f32>, spacing: f32) -> f32 {
    let across = (local.x + local.y) * DIAGONAL;
    let off = across - spacing * round(across / spacing);
    let half = 0.5 * HATCH_WIDTH * view.point;
    return spanned(off, -half, half);
}

// The light the quad lays down on a texel.
fn shade(in: Fragment) -> vec4<f32> {
    let local = centre(in.position) - in.rect.xy;
    let size = in.rect.zw;
    let radius = in.form.x;
    let border = in.form.y;
    let spacing = in.form.z;
    let outer = covered(local, size, radius, 0.0);
    var fill = mix(in.top, in.bottom, clamp(local.y / size.y, 0.0, 1.0));
    if spacing > 0.0 {
        fill = fill * hatched(local, spacing);
    }
    var light = fill * outer;
    if border > 0.0 {
        // The border lies over the fill, as one shape painted over another.
        let band = max(outer - covered(local, size, radius, border), 0.0);
        light = in.border * band + light * (1.0 - in.border.a * band);
    }
    return light;
}

@fragment
fn paint(in: Fragment) -> @location(0) vec4<f32> {
    return shade(in);
}

@fragment
fn glow(in: Fragment) -> @location(0) vec4<f32> {
    return glowing(shade(in), in.form.w);
}
