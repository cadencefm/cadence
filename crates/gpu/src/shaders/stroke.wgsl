// A line through points, and the room between it and a floor.
//
// The line covers every point nearer to it than half its width, so its ends and
// its corners are round. Each segment is drawn as a box around it, and a texel is
// painted by the one segment nearest it among its neighbours along the line, so
// where segments meet, or fold back over each other, nothing is painted twice. The
// room under the line is drawn a column for each segment, each column taking the
// texels whose centres lie over its span.

// How many segments either way along a line are weighed for the one nearest a
// texel. A line that comes back within its width of itself after more than this
// many segments paints the texels it meets again.
const NEIGHBOURS: u32 = 16u;

@group(1) @binding(0) var<storage, read> points: array<vec2<f32>>;

struct Part {
    // The segment's first point and its last, in the frame's pixels.
    @location(0) ends: vec4<f32>,
    // Where the segment's first point is among the points, where its line's first
    // and last points are, and which part this is: `LINE` or `UNDER`.
    @location(1) place: vec4<u32>,
    @location(2) light: vec4<f32>,
    // Half the line's width and the floor, in pixels, and how much it glows.
    @location(3) form: vec4<f32>,
}

struct Fragment {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) ends: vec4<f32>,
    @location(1) @interpolate(flat) place: vec4<u32>,
    @location(2) @interpolate(flat) light: vec4<f32>,
    @location(3) @interpolate(flat) form: vec4<f32>,
}

@vertex
fn place(@builtin(vertex_index) index: u32, part: Part) -> Fragment {
    let unit = corner(index);
    let a = part.ends.xy;
    let b = part.ends.zw;
    var at: vec2<f32>;
    if part.place.w == LINE {
        // A box along the segment, out to where its coverage runs out.
        let reach = part.form.x + view.texel;
        let along = b - a;
        let span = length(along);
        let tangent = select(vec2<f32>(1.0, 0.0), along / span, span > 0.0);
        let normal = vec2<f32>(-tangent.y, tangent.x);
        at = a - tangent * reach + tangent * (unit.x * (span + 2.0 * reach))
            + normal * ((unit.y * 2.0 - 1.0) * reach);
    } else {
        let floor_y = part.form.y;
        let low = vec2<f32>(min(a.x, b.x), min(min(a.y, b.y), floor_y)) - view.texel;
        let high = vec2<f32>(max(a.x, b.x), max(max(a.y, b.y), floor_y)) + view.texel;
        at = mix(low, high, unit);
    }
    var out: Fragment;
    out.position = placed(at);
    out.ends = part.ends;
    out.place = part.place;
    out.light = part.light;
    out.form = part.form;
    return out;
}

// How far `p` is from the segment from `a` to `b`.
fn segment_distance(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let along = b - a;
    let off = p - a;
    let span = dot(along, along);
    let t = select(0.0, clamp(dot(off, along) / span, 0.0, 1.0), span > 0.0);
    return length(off - along * t);
}

// The share of a texel the line covers, where this segment is the nearest of its
// neighbours to it, and nothing elsewhere.
fn line(in: Fragment) -> f32 {
    let at = centre(in.position);
    let segment = in.place.x;
    let first = in.place.y;
    let last = in.place.z;
    let low = max(first, segment - min(segment, NEIGHBOURS));
    let high = min(last - 1u, segment + NEIGHBOURS);
    var nearest = segment;
    var distance = segment_distance(at, points[segment], points[segment + 1u]);
    for (var other = low; other <= high; other = other + 1u) {
        let d = segment_distance(at, points[other], points[other + 1u]);
        if d < distance || (d == distance && other < nearest) {
            distance = d;
            nearest = other;
        }
    }
    if nearest != segment {
        return 0.0;
    }
    let half = in.form.x;
    return spanned(distance, -half, half);
}

// The share of a texel in the room between the line and the floor, over this
// segment's span. Where the span ends at an end of the line its edge is filtered;
// where it meets the next segment's, a texel belongs wholly to the one its centre
// is over. The line's edge is filtered across the segment and the floor's down, and
// the two shares are joined as two edges facing each other, exact where the room
// is thinner than a texel.
fn under(in: Fragment) -> f32 {
    let at = centre(in.position);
    let a = in.ends.xy;
    let b = in.ends.zw;
    let segment = in.place.x;
    let a_ends = segment == in.place.y;
    let b_ends = segment + 1u == in.place.z;
    let rightward = a.x <= b.x;
    let low = min(a.x, b.x);
    let high = max(a.x, b.x);
    let half = 0.5 * view.texel;
    var left = at.x - half;
    if select(b_ends, a_ends, rightward) {
        left = max(left, low);
    } else if at.x < low {
        return 0.0;
    }
    var right = at.x + half;
    if select(a_ends, b_ends, rightward) {
        right = min(right, high);
    } else if at.x >= high {
        return 0.0;
    }
    let across = clamp((right - left) / view.texel, 0.0, 1.0);
    if across <= 0.0 {
        return 0.0;
    }
    let floor_y = in.form.y;
    let t = clamp((at.x - a.x) / (b.x - a.x), 0.0, 1.0);
    let line_y = mix(a.y, b.y, t);
    // Toward the floor from the line, down the screen or up it.
    let toward = select(-1.0, 1.0, floor_y >= line_y);
    var normal = normalize(vec2<f32>(a.y - b.y, b.x - a.x));
    if normal.y * toward < 0.0 {
        normal = -normal;
    }
    let past_line = clamp(0.5 + dot(at - a, normal) / view.texel, 0.0, 1.0);
    let short_of_floor = clamp(0.5 + (floor_y - at.y) * toward / view.texel, 0.0, 1.0);
    return across * max(past_line + short_of_floor - 1.0, 0.0);
}

fn shade(in: Fragment) -> vec4<f32> {
    if in.place.w == LINE {
        return in.light * line(in);
    }
    return in.light * under(in);
}

@fragment
fn paint(in: Fragment) -> @location(0) vec4<f32> {
    return shade(in);
}

@fragment
fn glow(in: Fragment) -> @location(0) vec4<f32> {
    return glowing(shade(in), in.form.z);
}
