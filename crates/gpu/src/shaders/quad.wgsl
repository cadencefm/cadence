// A rectangle with rounded corners, by its signed distance: filled from one edge's
// colour to the opposite edge's, hatched where it is hatched, and bordered inside
// its edge.

// One over the square root of two: how far along the normal of a line rising at
// forty-five degrees a step of one pixel right or down moves.
const DIAGONAL: f32 = 0.70710678;

struct Quad {
    // Left, top, width and height, in the frame's pixels.
    @location(0) rect: vec4<f32>,
    // The light of the fill at the edge it runs from and at the edge it runs to.
    @location(1) start: vec4<f32>,
    @location(2) finish: vec4<f32>,
    // The light of the border.
    @location(3) border: vec4<f32>,
    // Each corner's radius in pixels: top left, top right, bottom right, bottom left.
    @location(4) corners: vec4<f32>,
    // The border's width and the hatch lines' spacing and width, in pixels, and how
    // much it glows.
    @location(5) form: vec4<f32>,
    // The way the fill runs, as a step of one: down or across.
    @location(6) run: vec2<f32>,
}

struct Fragment {
    @builtin(position) position: vec4<f32>,
    // Left, top, width and height, in pixels.
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) start: vec4<f32>,
    @location(2) @interpolate(flat) finish: vec4<f32>,
    @location(3) @interpolate(flat) border: vec4<f32>,
    @location(4) @interpolate(flat) corners: vec4<f32>,
    @location(5) @interpolate(flat) form: vec4<f32>,
    @location(6) @interpolate(flat) run: vec2<f32>,
}

@vertex
fn place(@builtin(vertex_index) index: u32, quad: Quad) -> Fragment {
    // Out to a texel past the edge, where an edge's coverage runs out.
    let reach = vec2<f32>(view.texel);
    let local = corner(index) * (quad.rect.zw + 2.0 * reach) - reach;
    var out: Fragment;
    out.position = placed(quad.rect.xy + local);
    out.rect = quad.rect;
    out.start = quad.start;
    out.finish = quad.finish;
    out.border = quad.border;
    out.corners = quad.corners;
    out.form = quad.form;
    out.run = quad.run;
    return out;
}

// How far `p` is outside a rounded box centred on the origin, inward negative. Each
// quarter of the box is rounded by its own corner's radius.
fn box_distance(p: vec2<f32>, half: vec2<f32>, corners: vec4<f32>) -> f32 {
    let top = select(corners.x, corners.y, p.x > 0.0);
    let bottom = select(corners.w, corners.z, p.x > 0.0);
    let radius = select(top, bottom, p.y > 0.0);
    let q = abs(p) - half + vec2<f32>(radius);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

// The share of a texel at `local` inside the rounded rectangle, moved in from its
// edge by `inset`. Along a straight edge the box filter is exact, and holds a shape
// thinner than a texel to its true share; at a corner the distance gives the share.
fn covered(local: vec2<f32>, size: vec2<f32>, corners: vec4<f32>, inset: f32) -> f32 {
    let square = spanned(local.x, inset, size.x - inset) * spanned(local.y, inset, size.y - inset);
    let half = 0.5 * size;
    let curved = inside(box_distance(local - half, half, corners) + inset);
    return min(square, curved);
}

// The share of a texel on a hatch line: lines `width` wide rising from left to
// right, `spacing` apart, one through the top left corner. The nearest line and one
// either side are counted, for lines closer together than a texel is wide.
fn hatched(local: vec2<f32>, spacing: f32, width: f32) -> f32 {
    let across = (local.x + local.y) * DIAGONAL;
    let off = across - spacing * round(across / spacing);
    let half = 0.5 * width;
    let near = spanned(off, -half, half);
    let either = spanned(off - spacing, -half, half) + spanned(off + spacing, -half, half);
    return min(near + either, 1.0);
}

// The light the quad lays down on a texel.
fn shade(in: Fragment) -> vec4<f32> {
    let local = centre(in.position) - in.rect.xy;
    let size = in.rect.zw;
    let border = in.form.x;
    let spacing = in.form.y;
    let outer = covered(local, size, in.corners, 0.0);
    let along = clamp(dot(local, in.run) / dot(size, in.run), 0.0, 1.0);
    var fill = mix(in.start, in.finish, along);
    if spacing > 0.0 {
        fill = fill * hatched(local, spacing, in.form.z);
    }
    var light = fill * outer;
    if border > 0.0 {
        // The border lies inside the outer edge, over the fill: within `band` it
        // covers `in.border.a` of the fill and lets the rest through, while the
        // inner region (`outer - band`) shows the fill whole.
        let band = max(outer - covered(local, size, in.corners, border), 0.0);
        light = in.border * band + fill * (outer - in.border.a * band);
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
