// One triangle over the whole target, for the passes that work texel by texel.

struct Covering {
    @builtin(position) position: vec4<f32>,
}

@vertex
fn cover(@builtin(vertex_index) index: u32) -> Covering {
    var corners = array<vec2<f32>, SCREEN_CORNERS>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return Covering(vec4<f32>(corners[index], 0.0, 1.0));
}
