//! The renderer drawing display lists, judged by the pixels it gives.
//!
//! Each test states a rule in figures. They need a graphics device: where there is
//! no adapter, a test says so and draws nothing.

use crate::{Renderer, Scale, Unavailable};
use cadence_scene::display::{
    Bloom, Border, Color, Corners, DisplayList, Fill, Hatch, Layer, Point, Quad, Rect, Shape,
    Stroke, Text, Under,
};
use cadence_scene::text::{font, Face, Family};
use cadence_scene::{Image, Viewport};

/// A renderer at `pixels_per_point` on whatever adapter there is, or nothing, said
/// aloud, where there is none.
fn renderer(pixels_per_point: f32) -> Option<Renderer> {
    let Some(scale) = Scale::new(pixels_per_point) else {
        panic!("{pixels_per_point} is a scale");
    };
    match Renderer::offscreen(scale) {
        Ok(renderer) => Some(renderer),
        Err(Unavailable::NoAdapter(why)) => {
            eprintln!("skipped: there is no graphics adapter to draw with ({why})");
            None
        }
        Err(why) => panic!("the renderer is made: {why}"),
    }
}

fn capture(renderer: &mut Renderer, list: &DisplayList) -> Image {
    match renderer.capture(list) {
        Ok(image) => image,
        Err(why) => panic!("the list is drawn: {why}"),
    }
}

/// How far the tests' glowing shapes bloom, in points.
const BLOOM: Bloom = Bloom { reach: 2.3 };

fn list(width: f32, height: f32) -> DisplayList {
    DisplayList::new(Viewport { width, height }, Family::IntelOne, BLOOM)
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * image.width + x) * 4) as usize;
    [
        image.rgba[at],
        image.rgba[at + 1],
        image.rgba[at + 2],
        image.rgba[at + 3],
    ]
}

/// A byte as the light it stands for.
fn light(byte: u8) -> f32 {
    let encoded = f32::from(byte) / 255.0;
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: Color = Color::rgb(220, 40, 30);
const RED_BYTES: [u8; 4] = [220, 40, 30, 255];
const BLUE: Color = Color::rgb(30, 90, 230);
const BLUE_BYTES: [u8; 4] = [30, 90, 230, 255];
const WHITE: Color = Color::rgb(255, 255, 255);

#[test]
fn a_flat_colour_comes_out_as_the_bytes_it_was_written_with() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    // Rows enough that every byte meets the dither's whole range.
    let rows = 32;
    let mut display = list(256.0, rows as f32);
    let shade = |value: u8| [value, 255 - value, value.wrapping_mul(7)];
    for value in 0..=255u8 {
        let [r, g, b] = shade(value);
        display.draw(Quad::solid(
            rect(f32::from(value), 0.0, 1.0, rows as f32),
            Color::rgb(r, g, b),
        ));
    }
    let image = capture(&mut renderer, &display);
    for value in 0..=255u8 {
        let [r, g, b] = shade(value);
        for y in 0..rows {
            assert_eq!(
                pixel(&image, u32::from(value), y),
                [r, g, b, 255],
                "{value}"
            );
        }
    }
}

#[test]
fn a_solid_quad_paints_its_colour_inside_and_nothing_outside() {
    for scale in [1.0, 2.0] {
        let Some(mut renderer) = renderer(scale) else {
            return;
        };
        let mut display = list(40.0, 30.0);
        display.draw(Quad::solid(rect(10.0, 5.0, 20.0, 15.0), RED));
        let image = capture(&mut renderer, &display);
        assert_eq!(
            (image.width, image.height),
            ((40.0 * scale) as u32, (30.0 * scale) as u32)
        );
        for y in 0..image.height {
            for x in 0..image.width {
                let (px, py) = (x as f32 / scale, y as f32 / scale);
                let inside = (10.0..30.0).contains(&px) && (5.0..20.0).contains(&py);
                let expected = if inside { RED_BYTES } else { BLACK };
                assert_eq!(pixel(&image, x, y), expected, "{x}, {y} at {scale}");
            }
        }
    }
}

#[test]
fn fractional_viewports_and_scales_fill_every_captured_pixel() {
    for (width, height, scale, expected_size) in [
        (101.0f32, 101.0f32, 1.5f32, (151u32, 151u32)),
        (18.0, 18.0, 1.25, (22, 22)),
        (10.4, 10.6, 1.0, (10, 11)),
    ] {
        let Some(mut renderer) = renderer(scale) else {
            return;
        };
        let mut display = list(width, height);
        display.draw(Quad::solid(rect(0.0, 0.0, width, height), RED));
        let image = capture(&mut renderer, &display);
        assert_eq!(
            (image.width, image.height),
            expected_size,
            "{width}x{height} at {scale}"
        );
        // Every pixel inside the capture, including the last column and row, is
        // painted rather than clipped out by a disagreeing scissor rule.
        for x in 0..image.width {
            assert_ne!(
                pixel(&image, x, image.height - 1),
                BLACK,
                "bottom edge x={x} at {width}x{height}@{scale}"
            );
        }
        for y in 0..image.height {
            assert_ne!(
                pixel(&image, image.width - 1, y),
                BLACK,
                "right edge y={y} at {width}x{height}@{scale}"
            );
        }
        // For exact half-pixel viewport extents, every pixel centre lies at least
        // half a pixel inside the quad so the edge pixels are solid RED.
        if expected_size == (151, 151) || expected_size == (22, 22) {
            assert_eq!(pixel(&image, image.width - 1, image.height - 1), RED_BYTES);
        }
    }
}

#[test]
fn a_clip_paints_nothing_outside_it_and_all_whose_centres_it_holds() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(40.0, 40.0);
    display.clipped(rect(5.4, 6.6, 20.0, 10.0), |display| {
        display.draw(Quad::solid(rect(0.0, 0.0, 40.0, 40.0), RED));
        display.draw(Stroke {
            points: vec![Point { x: 0.0, y: 0.0 }, Point { x: 40.0, y: 40.0 }],
            width: 6.0,
            color: BLUE,
            under: None,
            glow: 0.0,
        });
    });
    let image = capture(&mut renderer, &display);
    for y in 0..40 {
        for x in 0..40 {
            let centre = (x as f32 + 0.5, y as f32 + 0.5);
            let held = (5.4..25.4).contains(&centre.0) && (6.6..16.6).contains(&centre.1);
            let seen = pixel(&image, x, y);
            if held {
                assert_ne!(seen, BLACK, "{x}, {y}");
            } else {
                assert_eq!(seen, BLACK, "{x}, {y}");
            }
        }
    }
}

#[test]
fn shapes_outside_their_scissor_are_culled_before_sending() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(80.0, 40.0);
    // Warm up the outline cache with 'A' so outlines uploaded does not skew `sent`.
    display.draw(text("A", 12.0, 5.0, 20.0, WHITE));
    capture(&mut renderer, &display);

    let huge = "A".repeat(100_000);
    let mut culled = list(80.0, 40.0);
    culled.clipped(rect(10.0, 10.0, 20.0, 20.0), |display| {
        // Quad wholly outside the clip (and glowing: must not trigger bloom either).
        display.draw(Quad {
            glow: 1.0,
            ..Quad::solid(rect(40.0, 10.0, 20.0, 20.0), RED)
        });
        // Stroke wholly outside the clip.
        display.draw(Stroke {
            points: vec![Point { x: 40.0, y: 10.0 }, Point { x: 70.0, y: 35.0 }],
            width: 3.0,
            color: BLUE,
            under: Some(Under {
                floor: 38.0,
                color: BLUE.faded(0.3),
            }),
            glow: 1.0,
        });
        // Long text clipped below and to the right of the clip.
        display.draw(text(&huge, 12.0, 10.0, 38.0 + 30.0, WHITE));
        display.draw(text(&huge, 12.0, 45.0, 22.0, WHITE));
        // Long text turned outside the clip.
        display.draw(Text {
            at: Point { x: 60.0, y: 20.0 },
            text: "turned off clip".into(),
            face: Face::Regular,
            size: 12.0,
            color: WHITE,
            turn: std::f32::consts::FRAC_PI_2,
            glow: 0.0,
        });
    });
    let image = capture(&mut renderer, &culled);
    let cost = renderer.cost();
    assert_eq!(cost.sent, 0, "culled shapes send nothing: {cost:?}");
    assert_eq!(cost.passes, 2, "culled glow triggers no bloom: {cost:?}");
    assert_eq!(cost.draws, 1, "only the output pass draws: {cost:?}");
    assert!(image.rgba.chunks_exact(4).all(|px| px == BLACK));

    // A partially clipped line sends only the glyphs near the clip, not the rest.
    let mut partial = list(80.0, 40.0);
    partial.clipped(rect(0.0, 0.0, 30.0, 40.0), |display| {
        display.draw(text(&"A".repeat(200), 12.0, 2.0, 22.0, WHITE));
    });
    let _ = capture(&mut renderer, &partial);
    let partial_cost = renderer.cost();
    let glyph_bytes = std::mem::size_of::<crate::kind::GlyphInstance>() as u64;
    assert!(
        partial_cost.sent > 0 && partial_cost.sent < 10 * glyph_bytes,
        "only glyphs reaching the clip are sent: {partial_cost:?}"
    );
}

#[test]
fn a_later_shape_covers_an_earlier_one_of_any_kind() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(60.0, 40.0);
    display.draw(Quad::solid(rect(0.0, 0.0, 40.0, 40.0), RED));
    display.draw(text("MW", 30.0, 5.0, 30.0, WHITE));
    display.draw(Quad::solid(rect(20.0, 0.0, 40.0, 40.0), BLUE));
    let image = capture(&mut renderer, &display);
    for y in 0..40 {
        for x in 0..20 {
            assert!(pixel(&image, x, y) != BLUE_BYTES, "{x}, {y}");
        }
        for x in 20..60 {
            assert_eq!(pixel(&image, x, y), BLUE_BYTES, "{x}, {y}");
        }
    }
    assert!(
        (0..40).any(|y| (0..20).any(|x| pixel(&image, x, y)[1] > 200)),
        "the text shows left of the cover"
    );
}

#[test]
fn layers_stack_the_base_then_the_float_then_the_overlay_whatever_order_they_are_drawn_in() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(30.0, 10.0);
    display.on(Layer::Overlay, |display| {
        display.draw(Quad::solid(rect(20.0, 0.0, 10.0, 10.0), WHITE))
    });
    display.on(Layer::Float, |display| {
        display.draw(Quad::solid(rect(10.0, 0.0, 20.0, 10.0), BLUE))
    });
    display.draw(Quad::solid(rect(0.0, 0.0, 30.0, 10.0), RED));
    let image = capture(&mut renderer, &display);
    assert_eq!(pixel(&image, 5, 5), RED_BYTES);
    assert_eq!(pixel(&image, 15, 5), BLUE_BYTES);
    assert_eq!(pixel(&image, 25, 5), [255; 4]);
}

/// The share of the pixel at `x`, `y` inside a rounded rectangle, by sampling it on
/// a fine grid.
fn rounded_share(x: u32, y: u32, rect: [f32; 4], radius: f32) -> f32 {
    const GRID: u32 = 64;
    let [left, top, width, height] = rect;
    let inside = |px: f32, py: f32| {
        let cx = px.clamp(left + radius, left + width - radius);
        let cy = py.clamp(top + radius, top + height - radius);
        let inner = (left..left + width).contains(&px) && (top..top + height).contains(&py);
        inner && (px - cx).hypot(py - cy) <= radius
    };
    let mut count = 0;
    for sy in 0..GRID {
        for sx in 0..GRID {
            let px = x as f32 + (sx as f32 + 0.5) / GRID as f32;
            let py = y as f32 + (sy as f32 + 0.5) / GRID as f32;
            count += u32::from(inside(px, py));
        }
    }
    count as f32 / (GRID * GRID) as f32
}

#[test]
fn a_rounded_corner_covers_within_a_twentieth_of_each_pixels_share() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(40.0, 40.0);
    let (bounds, radius) = ([4.0, 4.0, 32.0, 32.0], 12.0);
    display.draw(Quad {
        corners: Corners::all(radius),
        ..Quad::solid(rect(bounds[0], bounds[1], bounds[2], bounds[3]), WHITE)
    });
    let image = capture(&mut renderer, &display);
    let mut edge = 0;
    for y in 0..20 {
        for x in 0..20 {
            let expected = rounded_share(x, y, bounds, radius);
            let seen = light(pixel(&image, x, y)[0]);
            assert!(
                (seen - expected).abs() <= 0.05,
                "{x}, {y}: {seen} against {expected}"
            );
            edge += u32::from(expected > 0.0 && expected < 1.0);
        }
    }
    assert!(edge > 10, "the corner's edge crosses {edge} pixels");
}

fn text(text: &str, size: f32, x: f32, baseline: f32, color: Color) -> Shape {
    Shape::Text(Text {
        at: Point { x, y: baseline },
        text: text.into(),
        face: Face::Regular,
        size,
        color,
        turn: 0.0,
        glow: 0.0,
    })
}

/// An outline flattened into straight edges, in pixels, y down.
struct Edges {
    edges: Vec<[f32; 4]>,
    start: [f32; 2],
    at: [f32; 2],
    origin: [f32; 2],
}

/// How many straight edges a curve is flattened into.
const FLATTENED: u32 = 32;

impl Edges {
    fn point(&self, x: f32, y: f32) -> [f32; 2] {
        [self.origin[0] + x, self.origin[1] - y]
    }

    fn edge(&mut self, to: [f32; 2]) {
        let from = self.at;
        self.edges.push([from[0], from[1], to[0], to[1]]);
        self.at = to;
    }

    /// The winding of the outline around a point.
    fn winding(&self, x: f32, y: f32) -> i32 {
        let mut winding = 0;
        for &[x0, y0, x1, y1] in &self.edges {
            if (y0 <= y) != (y1 <= y) {
                let cross = x0 + (y - y0) / (y1 - y0) * (x1 - x0);
                if cross > x {
                    winding += if y1 > y0 { 1 } else { -1 };
                }
            }
        }
        winding
    }
}

impl skrifa::outline::OutlinePen for Edges {
    fn move_to(&mut self, x: f32, y: f32) {
        let at = self.point(x, y);
        self.start = at;
        self.at = at;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.edge(to);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (from, via, to) = (self.at, self.point(cx, cy), self.point(x, y));
        for step in 1..=FLATTENED {
            let t = step as f32 / FLATTENED as f32;
            let u = 1.0 - t;
            let w = [u * u, 2.0 * u * t, t * t];
            self.edge([
                w[0] * from[0] + w[1] * via[0] + w[2] * to[0],
                w[0] * from[1] + w[1] * via[1] + w[2] * to[1],
            ]);
        }
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (from, c1, c2, to) = (
            self.at,
            self.point(cx0, cy0),
            self.point(cx1, cy1),
            self.point(x, y),
        );
        for step in 1..=FLATTENED {
            let t = step as f32 / FLATTENED as f32;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            self.edge([
                w[0] * from[0] + w[1] * c1[0] + w[2] * c2[0] + w[3] * to[0],
                w[0] * from[1] + w[1] * c1[1] + w[2] * c2[1] + w[3] * to[1],
            ]);
        }
    }
    fn close(&mut self) {
        let start = self.start;
        if self.at != start {
            self.edge(start);
        }
    }
}

/// A glyph's outline as `size` pixels to the em puts it with its origin at `origin`.
fn outline(ch: char, size: f32, origin: [f32; 2]) -> Edges {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::DrawSettings;
    use skrifa::MetadataProvider;
    let Ok(font) = skrifa::FontRef::new(font(Family::IntelOne, Face::Regular)) else {
        panic!("the font is read");
    };
    let Some(id) = font.charmap().map(ch) else {
        panic!("the font has {ch}");
    };
    let Some(glyph) = font.outline_glyphs().get(id) else {
        panic!("{ch} has an outline");
    };
    let mut edges = Edges {
        edges: Vec::new(),
        start: [0.0; 2],
        at: [0.0; 2],
        origin,
    };
    if let Err(why) = glyph.draw(
        DrawSettings::unhinted(Size::new(size), LocationRef::default()),
        &mut edges,
    ) {
        panic!("{ch} is drawn: {why}");
    }
    edges
}

/// Text drawn at `size` pixels to the em, its worst pixel's distance from the share
/// its outline covers, and the ink drawn against the ink outlined.
fn text_against_outline(renderer: &mut Renderer, ch: char, size: f32) -> (f32, f32, f32) {
    const GRID: u32 = 16;
    let origin = [size / 8.0, size];
    let mut display = list(size, size * 1.3);
    display.draw(text(&ch.to_string(), size, origin[0], origin[1], WHITE));
    let image = capture(renderer, &display);
    let edges = outline(ch, size, origin);
    let (mut drawn, mut outlined, mut worst) = (0.0, 0.0, 0.0f32);
    for y in 0..image.height {
        for x in 0..image.width {
            let mut count = 0;
            for sy in 0..GRID {
                for sx in 0..GRID {
                    let px = x as f32 + (sx as f32 + 0.5) / GRID as f32;
                    let py = y as f32 + (sy as f32 + 0.5) / GRID as f32;
                    count += u32::from(edges.winding(px, py) != 0);
                }
            }
            let expected = count as f32 / (GRID * GRID) as f32;
            let seen = light(pixel(&image, x, y)[0]);
            worst = worst.max((seen - expected).abs());
            drawn += seen;
            outlined += expected;
        }
    }
    (worst, drawn, outlined)
}

/// Text's coverage is estimated from two rays, each filtering along its own axis,
/// weighed together. Where an em spans many pixels a pixel is within a fifth of its
/// share and the ink in all within half a percent of the outline's; at the sizes
/// text is read at, a pixel on a diagonal is within a quarter and the ink within
/// six percent, diagonals coming out a little heavier.
#[test]
fn text_covers_the_pixels_its_outline_covers() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    for (size, glyphs, pixel_off, ink_off) in
        [(48.0, "Ag@S", 0.2, 0.005), (12.0, "aeosmgxW", 0.25, 0.06)]
    {
        for ch in glyphs.chars() {
            let (worst, drawn, outlined) = text_against_outline(&mut renderer, ch, size);
            assert!(outlined > 1.0, "{ch} has ink: {outlined}");
            assert!(
                worst <= pixel_off,
                "{ch} at {size}: a pixel is {worst} from its share"
            );
            let ink = (drawn - outlined).abs() / outlined;
            assert!(
                ink <= ink_off,
                "{ch} at {size}: {drawn} drawn against {outlined} outlined"
            );
        }
    }
}

#[test]
fn a_glow_on_the_overlay_changes_nothing_and_on_the_base_spreads_past_its_shape() {
    let Some(mut renderer) = renderer(2.0) else {
        return;
    };
    let glowing = |layer: Layer, glow: f32| {
        let mut display = list(40.0, 40.0);
        display.draw(Quad::solid(
            rect(0.0, 0.0, 40.0, 40.0),
            Color::rgb(10, 12, 16),
        ));
        display.on(layer, |display| {
            display.draw(Quad {
                glow,
                ..Quad::solid(rect(15.0, 15.0, 10.0, 10.0), RED)
            });
        });
        display
    };
    let crisp = capture(&mut renderer, &glowing(Layer::Overlay, 0.0));
    let overlay = capture(&mut renderer, &glowing(Layer::Overlay, 1.0));
    assert_eq!(crisp, overlay);
    let base = capture(&mut renderer, &glowing(Layer::Base, 1.0));
    // Two points out from the shape's edge, its light has spread.
    let (x, y) = (2 * 13, 2 * 20);
    assert!(
        pixel(&base, x, y)[0] > pixel(&crisp, x, y)[0] + 4,
        "{:?}",
        pixel(&base, x, y)
    );
    // Far from it, nothing.
    assert_eq!(pixel(&base, 2, 2), pixel(&crisp, 2, 2));
}

/// A list with every kind of shape on every layer, clipped and glowing.
fn everything() -> DisplayList {
    let mut display = list(120.0, 80.0);
    display.draw(Quad::solid(
        rect(0.0, 0.0, 120.0, 80.0),
        Color::rgb(18, 20, 26),
    ));
    display.draw(Quad {
        rect: rect(6.0, 6.0, 50.0, 30.0),
        fill: Fill::Down {
            top: Color::rgb(70, 80, 120),
            bottom: Color::rgb(30, 34, 50),
        },
        corners: Corners::all(6.0),
        border: Some(Border {
            color: Color::rgb(140, 150, 200),
            width: 1.0,
        }),
        hatch: Some(Hatch {
            spacing: 5.0,
            width: 1.0,
        }),
        glow: 0.0,
    });
    display.clipped(rect(60.0, 6.0, 54.0, 30.0), |display| {
        display.draw(Stroke {
            points: (0..40)
                .map(|step| Point {
                    x: 58.0 + step as f32 * 1.5,
                    y: 21.0 + 10.0 * (step as f32 * 0.4).sin(),
                })
                .collect(),
            width: 1.5,
            color: Color::rgb(120, 220, 160),
            under: Some(Under {
                floor: 34.0,
                color: Color::rgb(120, 220, 160).faded(0.25),
            }),
            glow: 0.8,
        });
    });
    display.draw(text(
        "Cadence 128",
        11.0,
        8.0,
        52.0,
        Color::rgb(230, 230, 235),
    ));
    display.on(Layer::Float, |display| {
        display.draw(Quad {
            glow: 1.0,
            corners: Corners::all(4.0),
            ..Quad::solid(rect(70.0, 44.0, 30.0, 12.0), Color::rgb(250, 170, 40))
        });
    });
    display.on(Layer::Overlay, |display| {
        display.draw(Quad {
            corners: Corners::all(3.0),
            ..Quad::solid(
                rect(40.0, 60.0, 70.0, 16.0),
                Color::rgb(36, 40, 52).faded(0.9),
            )
        });
        display.draw(text("overlay", 9.0, 46.0, 71.0, WHITE));
    });
    display
}

#[test]
fn a_capture_is_the_same_every_time() {
    let Some(mut renderer) = renderer(2.0) else {
        return;
    };
    let display = everything();
    let first = capture(&mut renderer, &display);
    for _ in 0..3 {
        assert_eq!(capture(&mut renderer, &display), first);
    }
}

#[test]
fn one_and_two_pixels_to_the_point_agree_once_the_larger_is_brought_down() {
    let (Some(mut one), Some(mut two)) = (renderer(1.0), renderer(2.0)) else {
        return;
    };
    let display = everything();
    let small = capture(&mut one, &display);
    let large = capture(&mut two, &display);
    let (mut total, mut worst) = (0.0, 0.0f32);
    for y in 0..small.height {
        for x in 0..small.width {
            for channel in 0..3 {
                let block: f32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .map(|(dx, dy)| light(pixel(&large, 2 * x + dx, 2 * y + dy)[channel]))
                    .sum::<f32>()
                    / 4.0;
                let difference = (block - light(pixel(&small, x, y)[channel])).abs();
                total += difference;
                worst = worst.max(difference);
            }
        }
    }
    let mean = total / (small.width * small.height * 3) as f32;
    assert!(mean <= 0.005, "on average {mean}");
    assert!(worst <= 0.25, "at worst {worst}");
}

#[test]
fn a_second_frame_makes_nothing_and_reads_no_outline_again() {
    let Some(mut renderer) = renderer(2.0) else {
        return;
    };
    let display = everything();
    capture(&mut renderer, &display);
    let first = renderer.cost();
    assert!(first.made > 0 && first.outlines > 0, "{first:?}");
    capture(&mut renderer, &display);
    let second = renderer.cost();
    assert_eq!((second.made, second.outlines), (0, 0), "{second:?}");
    assert_eq!(second.sent, first.sent - first.outlines);
    // The base and the float glow: three passes each besides their own, three
    // layers, and the frame written out.
    assert_eq!(second.passes, 3 + 3 + 3 + 1);
}

#[test]
fn a_lost_device_is_opened_again_and_draws_the_same_picture() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let display = everything();
    let before = capture(&mut renderer, &display);
    renderer.lose_device();
    let after = capture(&mut renderer, &display);
    assert_eq!(before, after);
}

#[test]
fn a_shape_with_a_figure_that_is_not_a_number_is_not_drawn() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let empty = capture(&mut renderer, &list(20.0, 20.0));
    let mut display = list(20.0, 20.0);
    display.draw(Quad::solid(rect(2.0, 2.0, f32::NAN, 10.0), RED));
    display.draw(Quad {
        corners: Corners::top(f32::INFINITY),
        ..Quad::solid(rect(2.0, 2.0, 10.0, 10.0), RED)
    });
    display.draw(Stroke {
        points: vec![
            Point { x: 1.0, y: 1.0 },
            Point {
                x: f32::NAN,
                y: 9.0,
            },
        ],
        width: 2.0,
        color: RED,
        under: None,
        glow: 0.0,
    });
    display.draw(text("x", f32::NAN, 2.0, 12.0, RED));
    assert_eq!(capture(&mut renderer, &display), empty);
}

#[test]
fn a_stroke_covers_its_width_rounds_its_ends_and_joins_without_double_painting() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(60.0, 40.0);
    let half = WHITE.faded(0.5);
    display.draw(Stroke {
        points: vec![
            Point { x: 10.0, y: 10.0 },
            Point { x: 30.0, y: 30.0 },
            Point { x: 31.0, y: 30.5 },
            Point { x: 50.0, y: 10.0 },
        ],
        width: 6.0,
        color: half,
        under: None,
        glow: 0.0,
    });
    let image = capture(&mut renderer, &display);
    let mut covered = 0;
    for y in 0..40 {
        for x in 0..60 {
            let seen = light(pixel(&image, x, y)[0]);
            // Half the light, and never more: no pixel is painted twice.
            assert!(seen <= 0.5 + 0.01, "{x}, {y}: {seen}");
            covered += u32::from(seen >= 0.49);
        }
    }
    assert!(covered > 150, "{covered} pixels wholly covered");
    // Within the width at the first end, beyond it nothing.
    assert!(light(pixel(&image, 9, 9)[0]) >= 0.49);
    assert!(light(pixel(&image, 5, 5)[0]) <= 0.01);
}

#[test]
fn the_room_under_a_line_is_filled_down_to_its_floor() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(40.0, 40.0);
    display.draw(Stroke {
        points: vec![Point { x: 5.0, y: 10.0 }, Point { x: 35.0, y: 10.0 }],
        width: 2.0,
        color: WHITE,
        under: Some(Under {
            floor: 30.0,
            color: RED,
        }),
        glow: 0.0,
    });
    let image = capture(&mut renderer, &display);
    for y in 12..30 {
        for x in 5..35 {
            assert_eq!(pixel(&image, x, y), RED_BYTES, "{x}, {y}");
        }
    }
    for x in 0..40 {
        assert_eq!(pixel(&image, x, 30), BLACK, "{x} under the floor");
    }
    for y in 12..30 {
        assert_eq!(pixel(&image, 4, y), BLACK, "{y} left of the line");
        assert_eq!(pixel(&image, 35, y), BLACK, "{y} right of the line");
    }
    assert_eq!(pixel(&image, 20, 9), [255; 4]);
}

#[test]
fn a_border_lies_inside_the_edge_over_a_fill_shaded_from_top_to_bottom() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(40.0, 40.0);
    display.draw(Quad {
        rect: rect(0.0, 0.0, 40.0, 40.0),
        fill: Fill::Down {
            top: Color::rgb(255, 0, 0),
            bottom: Color::rgb(0, 0, 255),
        },
        corners: Corners::NONE,
        border: Some(Border {
            color: WHITE,
            width: 2.0,
        }),
        hatch: None,
        glow: 0.0,
    });
    let image = capture(&mut renderer, &display);
    for at in 0..40 {
        for edge in [0, 1, 38, 39] {
            assert_eq!(pixel(&image, at, edge), [255; 4]);
            assert_eq!(pixel(&image, edge, at), [255; 4]);
        }
    }
    // Inside the border the fill's light goes from the top colour's to the bottom's
    // as a pixel's centre goes down.
    for y in 2..38 {
        let down = (y as f32 + 0.5) / 40.0;
        let [red, _, blue, _] = pixel(&image, 20, y);
        assert!((light(red) - (1.0 - down)).abs() < 0.01, "{y}: {red}");
        assert!((light(blue) - down).abs() < 0.01, "{y}: {blue}");
    }
}

#[test]
fn an_opaque_or_translucent_border_blends_cleanly_over_its_fill_at_subpixel_edges() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };

    // Opaque blue border over opaque red fill, shifted half a pixel so the outer
    // edge pixel (x = 10) has outer = 0.5 and band = 0.5: zero red fill may bleed.
    let mut display = list(40.0, 20.0);
    display.draw(Quad {
        rect: rect(10.5, 2.0, 20.0, 16.0),
        fill: Fill::Solid(Color::rgb(255, 0, 0)),
        corners: Corners::NONE,
        border: Some(Border {
            color: Color::rgb(0, 0, 255),
            width: 2.0,
        }),
        hatch: None,
        glow: 0.0,
    });
    let image = capture(&mut renderer, &display);
    let edge = pixel(&image, 10, 10);
    assert_eq!(
        edge[0], 0,
        "opaque border hides fill at outer edge: {edge:?}"
    );
    assert!(
        (light(edge[2]) - 0.5).abs() < 0.01,
        "half-covered opaque border pixel: {edge:?}"
    );

    // Grey hairline over white fill at a sub-pixel edge carries no white bleed.
    let mut display = list(40.0, 20.0);
    let grey = Color::rgb(40, 40, 40);
    display.draw(Quad {
        rect: rect(10.5, 2.0, 20.0, 16.0),
        fill: Fill::Solid(WHITE),
        corners: Corners::NONE,
        border: Some(Border {
            color: grey,
            width: 1.0,
        }),
        hatch: None,
        glow: 0.0,
    });
    let image = capture(&mut renderer, &display);
    let edge_l = light(pixel(&image, 10, 10)[0]);
    let want_l = 0.5 * light(40);
    assert!(
        (edge_l - want_l).abs() < 0.01,
        "hairline outer edge {edge_l} against {want_l}"
    );

    // Half-transparent blue border over opaque red fill: interior border pixel
    // carries 0.5 red + 0.5 blue; half-covered outer pixel carries 0.25 each.
    let mut display = list(40.0, 20.0);
    display.draw(Quad {
        rect: rect(10.5, 2.0, 20.0, 16.0),
        fill: Fill::Solid(Color::rgb(255, 0, 0)),
        corners: Corners::NONE,
        border: Some(Border {
            color: Color::rgb(0, 0, 255).faded(0.5),
            width: 2.0,
        }),
        hatch: None,
        glow: 0.0,
    });
    let image = capture(&mut renderer, &display);
    let inside = pixel(&image, 11, 10);
    assert!(
        (light(inside[0]) - 0.5).abs() < 0.01 && (light(inside[2]) - 0.5).abs() < 0.01,
        "interior translucent border: {inside:?}"
    );
    let outer = pixel(&image, 10, 10);
    assert!(
        (light(outer[0]) - 0.25).abs() < 0.01 && (light(outer[2]) - 0.25).abs() < 0.01,
        "outer translucent border edge: {outer:?}"
    );
}

#[test]
fn a_hatch_shows_its_fill_only_on_its_lines() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(64.0, 64.0);
    display.draw(Quad {
        hatch: Some(Hatch {
            spacing: 8.0,
            width: 1.0,
        }),
        ..Quad::solid(rect(0.0, 0.0, 64.0, 64.0), WHITE)
    });
    let image = capture(&mut renderer, &display);
    let mut sum = 0.0;
    for y in 0..64 {
        for x in 0..64 {
            sum += light(pixel(&image, x, y)[0]);
        }
    }
    // A line a point wide every eight points: an eighth of the fill.
    let share = sum / (64.0 * 64.0);
    assert!((share - 0.125).abs() < 0.01, "{share}");
    // Halfway between two lines, and on the third from the top left corner.
    assert!(light(pixel(&image, 20, 30)[0]) < 0.01);
    assert!(light(pixel(&image, 16, 17)[0]) > 0.9);
}

#[test]
fn a_hatch_covers_as_much_more_as_its_lines_are_wider() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let spacing = 12.0;
    let mut shares = Vec::new();
    for width in [1.0, 3.0] {
        let mut display = list(96.0, 96.0);
        display.draw(Quad {
            hatch: Some(Hatch { spacing, width }),
            ..Quad::solid(rect(0.0, 0.0, 96.0, 96.0), WHITE)
        });
        let image = capture(&mut renderer, &display);
        let sum: f32 = (0..96)
            .flat_map(|y| (0..96).map(move |x| (x, y)))
            .map(|(x, y)| light(pixel(&image, x, y)[0]))
            .sum();
        let share = sum / (96.0 * 96.0);
        assert!((share - width / spacing).abs() < 0.01, "{width}: {share}");
        shares.push(share);
    }
    let ratio = shares[1] / shares[0];
    assert!((ratio - 3.0).abs() < 0.15, "{ratio}");
}

#[test]
fn lines_as_wide_as_their_spacing_fill_a_hatch_whole() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(32.0, 32.0);
    display.draw(Quad {
        hatch: Some(Hatch {
            spacing: 4.0,
            width: 4.0,
        }),
        ..Quad::solid(rect(0.0, 0.0, 32.0, 32.0), RED)
    });
    let image = capture(&mut renderer, &display);
    for (x, y) in [(0, 0), (5, 9), (31, 31), (17, 2)] {
        assert_eq!(pixel(&image, x, y), RED_BYTES, "{x}, {y}");
    }
}

#[test]
fn a_fill_across_runs_from_its_left_colour_to_its_right_one_in_light() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(100.0, 10.0);
    display.draw(Quad {
        fill: Fill::Across {
            left: Color::rgb(0, 0, 0),
            right: WHITE,
        },
        ..Quad::solid(rect(0.0, 0.0, 100.0, 10.0), WHITE)
    });
    let image = capture(&mut renderer, &display);
    for x in [10, 50, 90] {
        let along = (x as f32 + 0.5) / 100.0;
        for y in [1, 5, 8] {
            let seen = light(pixel(&image, x, y)[0]);
            assert!((seen - along).abs() < 0.01, "{x}, {y}: {seen}");
        }
    }
}

#[test]
fn a_quad_rounded_at_the_top_alone_has_square_corners_at_the_bottom() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let mut display = list(40.0, 40.0);
    let (bounds, radius) = ([4.0, 4.0, 32.0, 32.0], 12.0);
    display.draw(Quad {
        corners: Corners::top(radius),
        ..Quad::solid(rect(bounds[0], bounds[1], bounds[2], bounds[3]), WHITE)
    });
    let image = capture(&mut renderer, &display);
    for y in 0..20 {
        for x in 0..20 {
            let expected = rounded_share(x, y, bounds, radius);
            // The top right corner is the top left's mirror.
            for x in [x, 39 - x] {
                let seen = light(pixel(&image, x, y)[0]);
                assert!(
                    (seen - expected).abs() <= 0.05,
                    "{x}, {y}: {seen} against {expected}"
                );
            }
        }
    }
    // The bottom corners' pixels are covered whole, up to the corner itself.
    for (x, y) in [(4, 35), (35, 35), (5, 34), (34, 34)] {
        assert_eq!(pixel(&image, x, y), [255; 4], "{x}, {y}");
    }
    assert_eq!(pixel(&image, 3, 36), BLACK);
}

/// The light a glow of one, of white, gives at `x` beside a bar from `left` to
/// `right` that runs the whole height of the frame: the bar's share of a Gaussian of
/// deviation `reach` centred on `x`, summed finely across it.
fn spread_beside(x: f32, left: f32, right: f32, reach: f32) -> f32 {
    const STEPS_PER_POINT: u32 = 100;
    let steps = ((right - left) * STEPS_PER_POINT as f32) as u32;
    let step = 1.0 / STEPS_PER_POINT as f32;
    let norm = 1.0 / (reach * (2.0 * std::f32::consts::PI).sqrt());
    (0..steps)
        .map(|at| {
            let off = left + (at as f32 + 0.5) * step - x;
            norm * (-off * off / (2.0 * reach * reach)).exp() * step
        })
        .sum()
}

#[test]
fn a_glow_spreads_as_a_gaussian_of_the_lists_reach() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    let (left, right) = (80.0, 120.0);
    for reach in [2.0, 5.0] {
        let viewport = Viewport {
            width: 200.0,
            height: 60.0,
        };
        let mut display = DisplayList::new(viewport, Family::IntelOne, Bloom { reach });
        display.draw(Quad {
            glow: 1.0,
            ..Quad::solid(rect(left, 0.0, right - left, 60.0), WHITE)
        });
        let image = capture(&mut renderer, &display);
        let mut worst = 0.0f32;
        let mut lit = 0;
        for x in (40..80).chain(120..160) {
            let expected = spread_beside(x as f32 + 0.5, left, right, reach);
            let seen = light(pixel(&image, x, 30)[0]);
            worst = worst.max((seen - expected).abs());
            lit += u32::from(expected > 0.05);
        }
        // Within a hundredth of the light: the texels the light is drawn on and the
        // filter it is read back through widen the spread by a few hundredths of a
        // deviation, and no more.
        assert!(worst <= 0.01, "{reach}: {worst}");
        assert!(lit as f32 >= 2.0 * reach, "{reach}: {lit} pixels lit");
    }
}

/// How far a point is from a line through points.
fn distance_to(points: &[Point], x: f32, y: f32) -> f32 {
    points
        .windows(2)
        .map(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let t = (((x - a.x) * dx + (y - a.y) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            (x - a.x - t * dx).hypot(y - a.y - t * dy)
        })
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn a_line_paints_its_width_without_double_painting_joins_folds_or_closed_seams() {
    let eight: Vec<Point> = (0..=64)
        .map(|step| {
            let turn = step as f32 / 64.0 * std::f32::consts::TAU;
            Point {
                x: 30.0 + 22.0 * (2.0 * turn).sin(),
                y: 30.0 + 16.0 * turn.sin(),
            }
        })
        .collect();
    // Dense as a waveform drawn a point at a time: it comes back within its width of
    // itself every few segments.
    let wave: Vec<Point> = (0..=120)
        .map(|step| Point {
            x: 66.0 + step as f32 * 0.5,
            y: 30.0 + 20.0 * (step as f32 * 0.9).sin(),
        })
        .collect();
    for scale in [1.0, 1.5, 2.0] {
        let Some(mut renderer) = renderer(scale) else {
            return;
        };
        for points in [&eight, &wave] {
            let mut display = list(130.0, 60.0);
            let width = 5.0;
            display.draw(Stroke {
                points: points.clone(),
                width,
                color: WHITE.faded(0.5),
                under: None,
                glow: 0.0,
            });
            let image = capture(&mut renderer, &display);
            for y in 0..image.height {
                for x in 0..image.width {
                    let centre = ((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
                    let distance = distance_to(points, centre.0, centre.1);
                    let seen = light(pixel(&image, x, y)[0]);
                    // Where the eight crosses itself, its two strokes meet at forty
                    // degrees, further apart along it than its neighbour window
                    // reaches, and overlap out to half their width over the sine of
                    // half that angle: there a pixel may be painted twice.
                    let overlap = width / 2.0 / 20f32.to_radians().sin() + 0.5;
                    let crossing = (centre.0 - 30.0).hypot(centre.1 - 30.0) < overlap;
                    if !crossing {
                        assert!(seen <= 0.5 + 0.01, "{x}, {y} at {scale}: {seen}");
                    }
                    // A pixel half of whose width lies within the line is painted.
                    if distance < width / 2.0 - 0.5 / scale {
                        assert!(seen >= 0.49, "{x}, {y} at {scale}: {seen} at {distance}");
                    }
                }
            }
        }
    }
}

#[test]
fn closed_translucent_rings_of_any_length_paint_each_pixel_once_including_the_seam() {
    let Some(mut renderer) = renderer(1.0) else {
        return;
    };
    for segments in [8usize, 18, 64, 512] {
        let mut points: Vec<Point> = (0..segments)
            .map(|step| {
                let turn = step as f32 / segments as f32 * std::f32::consts::TAU;
                Point {
                    x: 40.0 + 24.0 * turn.cos(),
                    y: 40.0 + 24.0 * turn.sin(),
                }
            })
            .collect();
        // Close the ring by repeating its exact first point as its last.
        points.push(points[0]);

        let mut display = list(80.0, 80.0);
        let width = 6.0;
        display.draw(Stroke {
            points: points.clone(),
            width,
            color: WHITE.faded(0.5),
            under: None,
            glow: 0.0,
        });
        let image = capture(&mut renderer, &display);
        let mut covered = 0u32;
        for y in 0..image.height {
            for x in 0..image.width {
                let centre = (x as f32 + 0.5, y as f32 + 0.5);
                let distance = distance_to(&points, centre.0, centre.1);
                let seen = light(pixel(&image, x, y)[0]);
                assert!(
                    seen <= 0.5 + 0.01,
                    "{segments}-segment ring double-painted at ({x}, {y}): {seen}"
                );
                if distance < width / 2.0 - 0.5 {
                    assert!(
                        seen >= 0.49,
                        "{segments}-segment ring missed interior pixel ({x}, {y}): {seen}"
                    );
                    covered += 1;
                }
            }
        }
        assert!(covered > 600, "{segments}-segment ring covered {covered}");
    }
}
