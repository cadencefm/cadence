// What every shape's shader shares: where the target lies in the frame, how much of
// a texel a span covers, and what a shape gives the bloom.
//
// Positions are in the frame's pixels. A shape is drawn twice when its layer glows:
// once into the frame, where a texel is a pixel, and once into the bloom's light,
// where a texel spans several. Every coverage is worked out over the texel the
// fragment stands for, so a shape's light in the bloom is its paint, filtered.

struct View {
    // How many of the frame's pixels the target spans, across and down.
    extent: vec2<f32>,
    // How many of the frame's pixels one texel of the target spans.
    texel: f32,
    // How many of the frame's pixels a point spans.
    point: f32,
}

@group(0) @binding(0) var<uniform> view: View;

// A corner of a shape's box, from its top left, as two triangles give them.
fn corner(index: u32) -> vec2<f32> {
    var corners = array<vec2<f32>, SHAPE_CORNERS>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    return corners[index];
}

// Where in the frame the centre of the texel a fragment shades lies. Read from the
// fragment's own position, not interpolated, so every shape that shades a texel
// sees it at exactly the same place.
fn centre(position: vec4<f32>) -> vec2<f32> {
    return position.xy * view.texel;
}

// A position in the frame as the rasteriser takes it.
fn placed(at: vec2<f32>) -> vec4<f32> {
    let unit = at / view.extent;
    return vec4<f32>(unit.x * 2.0 - 1.0, 1.0 - unit.y * 2.0, 0.0, 1.0);
}

// The share of a texel centred at `at` that lies between `low` and `high`, along
// one axis: the box filter, exact for an edge across that axis.
fn spanned(at: f32, low: f32, high: f32) -> f32 {
    let half = 0.5 * view.texel;
    return clamp((min(at + half, high) - max(at - half, low)) / view.texel, 0.0, 1.0);
}

// The share of a texel inside an edge `distance` pixels away, outward positive.
fn inside(distance: f32) -> f32 {
    return clamp(0.5 - distance / view.texel, 0.0, 1.0);
}

// What a shape gives the bloom where it lays down `light`: light only as much as it
// glows, and what it hides in full, so a glow it covers stays covered.
fn glowing(light: vec4<f32>, glow: f32) -> vec4<f32> {
    return vec4<f32>(light.rgb * glow, light.a);
}
