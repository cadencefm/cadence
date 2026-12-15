// A line through points, and the room between it and a floor.
//
// The line covers every point nearer to it than half its width, so its ends and
// its corners are round. Each segment is drawn as a box around it, and a texel is
// painted by the one segment nearest it among the neighbour window worked out on
// the processor (wrapping around the seam of a closed ring), so joins, tight folds
// and closed seams are not painted twice. A stroke that crosses itself further
// along its length than its neighbour window can still paint the crossing twice.
// The room under the line is drawn a column for each segment, each column taking
// the texels whose centres lie over its span.

struct StrokeInfo {
    light: vec4<f32>,
    // Half the line's width, the floor, and how much it glows.
    form: vec4<f32>,
    // First point index in `points`, segment count, and part (`LINE` or `UNDER`).
    span: vec4<u32>,
}

@group(1) @binding(0) var<storage, read> points: array<vec2<f32>>;
@group(1) @binding(1) var<storage, read> strokes: array<StrokeInfo>;

struct Part {
    // Segment's first point index, stroke index, neighbours behind, neighbours ahead.
    @location(0) place: vec4<u32>,
}

struct Fragment {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) place: vec4<u32>,
}

@vertex
fn place(@builtin(vertex_index) index: u32, part: Part) -> Fragment {
    let unit = corner(index);
    let segment = part.place.x;
    let stroke = strokes[part.place.y];
    let a = points[segment];
    let b = points[segment + 1u];
    var at: vec2<f32>;
    if stroke.span.z == LINE {
        // A box along the segment, out to where its coverage runs out.
        let reach = stroke.form.x + view.texel;
        let along = b - a;
        let span = length(along);
        let tangent = select(vec2<f32>(1.0, 0.0), along / span, span > 0.0);
        let normal = vec2<f32>(-tangent.y, tangent.x);
        at = a - tangent * reach + tangent * (unit.x * (span + 2.0 * reach))
            + normal * ((unit.y * 2.0 - 1.0) * reach);
    } else {
        let floor_y = stroke.form.y;
        let low = vec2<f32>(min(a.x, b.x), min(min(a.y, b.y), floor_y)) - view.texel;
        let high = vec2<f32>(max(a.x, b.x), max(max(a.y, b.y), floor_y)) + view.texel;
        at = mix(low, high, unit);
    }
    var out: Fragment;
    out.position = placed(at);
    out.place = part.place;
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
// neighbour window to it, and nothing elsewhere.
fn line(in: Fragment, stroke: StrokeInfo) -> f32 {
    let at = centre(in.position);
    let segment = in.place.x;
    let first = stroke.span.x;
    let count = stroke.span.y;
    let local = segment - first;
    let before = in.place.z;
    let after = in.place.w;
    var nearest = segment;
    var distance = segment_distance(at, points[segment], points[segment + 1u]);
    for (var step = 1u; step <= before; step = step + 1u) {
        let other_local = select(local + count - step, local - step, local >= step);
        let other = first + other_local;
        let d = segment_distance(at, points[other], points[other + 1u]);
        if d < distance || (d == distance && other < nearest) {
            distance = d;
            nearest = other;
        }
    }
    for (var step = 1u; step <= after; step = step + 1u) {
        let next = local + step;
        let other_local = select(next - count, next, next < count);
        let other = first + other_local;
        let d = segment_distance(at, points[other], points[other + 1u]);
        if d < distance || (d == distance && other < nearest) {
            distance = d;
            nearest = other;
        }
    }
    if nearest != segment {
        return 0.0;
    }
    let half = stroke.form.x;
    return spanned(distance, -half, half);
}

// The share of a texel in the room between the line and the floor, over this
// segment's span. Where the span ends at an end of the line its edge is filtered;
// where it meets the next segment's, a texel belongs wholly to the one its centre
// is over. The line's edge is filtered across the segment and the floor's down, and
// the two shares are joined as two edges facing each other, exact where the room
// is thinner than a texel.
fn under(in: Fragment, stroke: StrokeInfo) -> f32 {
    let at = centre(in.position);
    let segment = in.place.x;
    let a = points[segment];
    let b = points[segment + 1u];
    let first = stroke.span.x;
    let count = stroke.span.y;
    let a_ends = segment == first;
    let b_ends = segment + 1u == first + count;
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
    let floor_y = stroke.form.y;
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

fn shade(in: Fragment, stroke: StrokeInfo) -> vec4<f32> {
    if stroke.span.z == LINE {
        return stroke.light * line(in, stroke);
    }
    return stroke.light * under(in, stroke);
}

@fragment
fn paint(in: Fragment) -> @location(0) vec4<f32> {
    return shade(in, strokes[in.place.y]);
}

@fragment
fn glow(in: Fragment) -> @location(0) vec4<f32> {
    let stroke = strokes[in.place.y];
    return glowing(shade(in, stroke), stroke.form.z);
}
