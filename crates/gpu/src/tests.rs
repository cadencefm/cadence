//! The renderer drawing display lists, judged by the pixels it gives.
//!
//! Each test states a rule in figures. They need a graphics device and fail when none
//! is present.

use crate::color::text_weight;
use crate::{Cost, Fault, Renderer, Scale, Size, Unavailable};
use cadence_scene::display::{
    Bloom, Border, Color, Corners, DisplayList, Fill, Hatch, Layer, Point, Quad, Rect, Shape,
    Stroke, Text, Under,
};
use cadence_scene::text::{font, Face, Family};
use cadence_scene::theme::Theme;
use cadence_scene::{Image, Viewport};

/// A renderer at `pixels_per_point` on whatever adapter there is.
fn renderer(pixels_per_point: f32) -> Renderer {
    let Some(scale) = Scale::new(pixels_per_point) else {
        panic!("{pixels_per_point} is a scale");
    };
    match Renderer::offscreen(scale) {
        Ok(renderer) => renderer,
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
    let mut renderer = renderer(1.0);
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
        let mut renderer = renderer(scale);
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
        let mut renderer = renderer(scale);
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
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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
    assert!(image.rgba.as_chunks::<4>().0.iter().all(|px| *px == BLACK));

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

    // A partially clipped multi-segment stroke sends only the segments near the clip.
    let mut partial_stroke = list(200.0, 40.0);
    partial_stroke.clipped(rect(0.0, 0.0, 30.0, 40.0), |display| {
        display.draw(Stroke {
            points: (0..=200)
                .map(|step| Point {
                    x: step as f32,
                    y: 20.0,
                })
                .collect(),
            width: 2.0,
            color: WHITE,
            under: None,
            glow: 0.0,
        });
    });
    let _ = capture(&mut renderer, &partial_stroke);
    let stroke_cost = renderer.cost();
    let stroke_bytes = std::mem::size_of::<crate::kind::StrokeInstance>() as u64;
    let points_and_info = 201 * std::mem::size_of::<[f32; 2]>() as u64
        + std::mem::size_of::<crate::kind::StrokeInfo>() as u64;
    assert!(
        stroke_cost.sent > points_and_info
            && stroke_cost.sent < points_and_info + 50 * stroke_bytes,
        "only stroke segments reaching the clip are sent: {stroke_cost:?}"
    );
}

#[test]
fn a_later_shape_covers_an_earlier_one_of_any_kind() {
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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

/// Exact analytical pixel-area rasterizer for a glyph outline, in pixels, y down.
///
/// Accumulates each flattened edge's signed trapezoid area per pixel row and column,
/// then integrates across each row to yield exact coverage in `[0, 1]`.
struct ExactRaster {
    width: usize,
    height: usize,
    area: Vec<f32>,
    cover: Vec<f32>,
    origin: [f32; 2],
    scale: f32,
    start: [f32; 2],
    at: [f32; 2],
}

/// How many straight segments a curve is flattened into for the exact-area reference.
const FLATTENED: u32 = 16;

impl ExactRaster {
    fn new(width: usize, height: usize, origin: [f32; 2], scale: f32) -> Self {
        Self {
            width,
            height,
            area: vec![0.0; width * height],
            cover: vec![0.0; width * height],
            origin,
            scale,
            start: [0.0; 2],
            at: [0.0; 2],
        }
    }

    fn point(&self, x: f32, y: f32) -> [f32; 2] {
        [
            self.origin[0] + x * self.scale,
            self.origin[1] - y * self.scale,
        ]
    }

    fn edge(&mut self, a: [f32; 2], b: [f32; 2]) {
        let dy = b[1] - a[1];
        if dy == 0.0 {
            return;
        }
        let (dir, mut x0, mut y0, x1, y1) = if dy > 0.0 {
            (1.0f32, a[0], a[1], b[0], b[1])
        } else {
            (-1.0f32, b[0], b[1], a[0], a[1])
        };
        if y1 <= 0.0 || y0 >= self.height as f32 {
            return;
        }
        let dx_dy = (x1 - x0) / (y1 - y0);
        if y0 < 0.0 {
            x0 += -y0 * dx_dy;
            y0 = 0.0;
        }
        let y_end = y1.min(self.height as f32);
        let mut row = y0.floor() as isize;
        while (row as f32) < y_end && (row as usize) < self.height {
            let y_next = ((row + 1) as f32).min(y_end);
            let h = y_next - y0;
            let x_next = x0 + h * dx_dy;
            if h > 0.0 && row >= 0 {
                self.row_segment(row as usize, x0, x_next, dir * h);
            }
            x0 = x_next;
            y0 = y_next;
            row += 1;
        }
    }

    fn row_segment(&mut self, row: usize, x0: f32, x1: f32, dh: f32) {
        let base = row * self.width;
        if x0 <= 0.0 && x1 <= 0.0 {
            self.cover[base] += dh;
            return;
        }
        if x0 >= self.width as f32 && x1 >= self.width as f32 {
            return;
        }
        let (lx, rx) = if x0 < x1 { (x0, x1) } else { (x1, x0) };
        let span = rx - lx;
        if span < 1e-6 {
            let x = x0.floor() as isize;
            if x < 0 {
                self.cover[base] += dh;
            } else if (x as usize) < self.width {
                let col = x as usize;
                self.area[base + col] += dh * ((col as f32 + 1.0) - x0);
                if col + 1 < self.width {
                    self.cover[base + col + 1] += dh;
                }
            }
            return;
        }
        let mut cx = lx;
        if cx < 0.0 {
            let next = rx.min(0.0);
            self.cover[base] += dh * (next - cx) / span;
            cx = next;
        }
        let end = rx.min(self.width as f32);
        let mut col = cx.floor() as isize;
        while (col as f32) < end && (col as usize) < self.width {
            let next = ((col + 1) as f32).min(end);
            let sub_dh = dh * (next - cx) / span;
            if col >= 0 {
                let c = col as usize;
                self.area[base + c] += sub_dh * ((c as f32 + 1.0) - 0.5 * (cx + next));
                if c + 1 < self.width {
                    self.cover[base + c + 1] += sub_dh;
                }
            }
            cx = next;
            col += 1;
        }
    }

    fn finish(&self) -> Vec<f32> {
        let mut out = vec![0.0; self.width * self.height];
        for y in 0..self.height {
            let mut acc = 0.0f32;
            for x in 0..self.width {
                let idx = y * self.width + x;
                acc += self.cover[idx];
                out[idx] = (acc + self.area[idx]).abs().min(1.0);
            }
        }
        out
    }
}

impl skrifa::outline::OutlinePen for ExactRaster {
    fn move_to(&mut self, x: f32, y: f32) {
        let at = self.point(x, y);
        self.start = at;
        self.at = at;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.edge(self.at, to);
        self.at = to;
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (from, via, to) = (self.at, self.point(cx, cy), self.point(x, y));
        let mut prev = from;
        for step in 1..=FLATTENED {
            let t = step as f32 / FLATTENED as f32;
            let u = 1.0 - t;
            let w = [u * u, 2.0 * u * t, t * t];
            let next = [
                w[0] * from[0] + w[1] * via[0] + w[2] * to[0],
                w[0] * from[1] + w[1] * via[1] + w[2] * to[1],
            ];
            self.edge(prev, next);
            prev = next;
        }
        self.at = to;
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (from, c1, c2, to) = (
            self.at,
            self.point(cx0, cy0),
            self.point(cx1, cy1),
            self.point(x, y),
        );
        let mut prev = from;
        for step in 1..=FLATTENED {
            let t = step as f32 / FLATTENED as f32;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let next = [
                w[0] * from[0] + w[1] * c1[0] + w[2] * c2[0] + w[3] * to[0],
                w[0] * from[1] + w[1] * c1[1] + w[2] * c2[1] + w[3] * to[1],
            ];
            self.edge(prev, next);
            prev = next;
        }
        self.at = to;
    }
    fn close(&mut self) {
        let start = self.start;
        if self.at != start {
            self.edge(self.at, start);
            self.at = start;
        }
    }
}

/// Exact analytical pixel coverage of one glyph at `ppem` pixels per em, placed with
/// its origin at `origin` inside a `width x height` pixel cell.
fn exact_glyph(
    font_ref: &skrifa::FontRef<'_>,
    ch: char,
    ppem: f32,
    origin: [f32; 2],
    width: usize,
    height: usize,
) -> Vec<f32> {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::DrawSettings;
    use skrifa::MetadataProvider;
    let em = f32::from(
        font_ref
            .metrics(Size::unscaled(), LocationRef::default())
            .units_per_em
            .max(1),
    );
    let mut raster = ExactRaster::new(width, height, origin, ppem / em);
    let Some(id) = font_ref.charmap().map(ch) else {
        panic!("the font has {ch}");
    };
    let Some(glyph) = font_ref.outline_glyphs().get(id) else {
        panic!("{ch} has an outline");
    };
    if let Err(why) = glyph.draw(
        DrawSettings::unhinted(Size::unscaled(), LocationRef::default()),
        &mut raster,
    ) {
        panic!("{ch} is drawn: {why}");
    }
    raster.finish()
}

/// Geometric coverage across all 94 printable ASCII glyphs in both families and both
/// faces at 9, 11 and 13 pt, at 1x, 1.5x and 2x, and at three sub-pixel positions.
///
/// Below `MULTI_RAY_TEXELS`, four midpoint-spaced rays per axis bound sharp-corner
/// quadrature error to `1 / (2 * 4) = 0.125`, plus under `0.025` for 8-bit sRGB
/// quantization and half-float transfer (`<= 0.15` worst pixel, `< 0.1%` of edge
/// pixels off by more than `0.10`, every glyph's total ink within `±8%`, and each
/// batch's total ink within `±1%`). Large display glyphs above `MULTI_RAY_TEXELS`
/// use one ray per axis (`<= 0.25` worst pixel, `<= 1%` total ink).
#[test]
fn text_covers_the_pixels_its_outline_covers() {
    let chars: Vec<char> = (0x21u8..=0x7eu8).map(char::from).collect();
    let subpixels = [0.0f32, 1.0 / 3.0, 2.0 / 3.0];

    for scale in [1.0f32, 1.5, 2.0] {
        let mut renderer = renderer(scale);
        for (family, face) in [
            (Family::IntelOne, Face::Regular),
            (Family::IntelOne, Face::Bold),
            (Family::JetBrains, Face::Regular),
            (Family::JetBrains, Face::Bold),
        ] {
            let Ok(font_ref) = skrifa::FontRef::new(font(family, face)) else {
                panic!("the embedded font is read");
            };
            for size in [9.0f32, 11.0, 13.0] {
                let cols = 16usize;
                let items: Vec<(char, f32)> = chars
                    .iter()
                    .flat_map(|&ch| subpixels.iter().map(move |&sp| (ch, sp)))
                    .collect();
                let rows = items.len().div_ceil(cols);
                let cell_w = (size * 1.3).ceil();
                let cell_h = (size * 1.8).ceil();
                let mut display = DisplayList::new(
                    Viewport {
                        width: cell_w * cols as f32,
                        height: cell_h * rows as f32,
                    },
                    family,
                    BLOOM,
                );
                let mut origins = Vec::with_capacity(items.len());
                for (k, &(ch, sp)) in items.iter().enumerate() {
                    let cx = (k % cols) as f32 * cell_w;
                    let cy = (k / cols) as f32 * cell_h;
                    let ax = cx + size * 0.25 + sp / scale;
                    let ay = cy + size * 1.3;
                    display.draw(Text {
                        at: Point { x: ax, y: ay },
                        text: ch.to_string(),
                        face,
                        size,
                        color: WHITE,
                        turn: 0.0,
                        glow: 0.0,
                    });
                    origins.push((ax, ay));
                }
                let image = capture(&mut renderer, &display);
                let (mut sum_drawn, mut sum_want) = (0.0f32, 0.0f32);
                let (mut edge_px, mut over_10) = (0u64, 0u64);
                for (k, &(ch, sp)) in items.iter().enumerate() {
                    let (ax, ay) = origins[k];
                    let x0 = ((k % cols) as f32 * cell_w * scale).floor() as usize;
                    let y0 = ((k / cols) as f32 * cell_h * scale).floor() as usize;
                    let x1 = ((((k % cols) + 1) as f32 * cell_w * scale).floor() as usize)
                        .min(image.width as usize);
                    let y1 = ((((k / cols) + 1) as f32 * cell_h * scale).floor() as usize)
                        .min(image.height as usize);
                    let (w, h) = (x1 - x0, y1 - y0);
                    let ox = ax * scale - x0 as f32;
                    let oy = (ay * scale).round() - y0 as f32;
                    let want = exact_glyph(&font_ref, ch, size * scale, [ox, oy], w, h);
                    let (mut worst, mut drawn, mut wanted) = (0.0f32, 0.0f32, 0.0f32);
                    for y in 0..h {
                        for x in 0..w {
                            let px = pixel(&image, (x0 + x) as u32, (y0 + y) as u32)[0];
                            let seen = text_weight::invert(light(px), 1.0);
                            let expected = want[y * w + x];
                            let err = (seen - expected).abs();
                            worst = worst.max(err);
                            drawn += seen;
                            wanted += expected;
                            if (expected > 0.02 && expected < 0.98) || (seen > 0.02 && seen < 0.98)
                            {
                                edge_px += 1;
                                over_10 += u64::from(err > 0.10);
                            }
                        }
                    }
                    assert!(
                        worst <= 0.15,
                        "{family:?} {face:?} {scale}x {size}pt '{ch}' (sp={sp:.2}): worst px {worst}"
                    );
                    let ink_ratio = drawn / wanted;
                    assert!(
                        (ink_ratio - 1.0).abs() <= 0.08,
                        "{family:?} {face:?} {scale}x {size}pt '{ch}' (sp={sp:.2}): ink ratio {ink_ratio}"
                    );
                    sum_drawn += drawn;
                    sum_want += wanted;
                }
                let batch_ink = sum_drawn / sum_want;
                assert!(
                    (batch_ink - 1.0).abs() <= 0.01,
                    "{family:?} {face:?} {scale}x {size}pt batch ink {batch_ink}"
                );
                let over_rate = over_10 as f32 / edge_px.max(1) as f32;
                assert!(
                    over_rate <= 0.001,
                    "{family:?} {face:?} {scale}x {size}pt: {over_10}/{edge_px} edge pixels > 0.10"
                );
            }
        }
    }

    // Large display text above MULTI_RAY_TEXELS exercises the single-ray path.
    let mut renderer = renderer(1.0);
    let Ok(font_ref) = skrifa::FontRef::new(font(Family::IntelOne, Face::Regular)) else {
        panic!("the embedded font is read");
    };
    let size = 64.0;
    for ch in "Ag@S".chars() {
        let origin = [size / 8.0, size];
        let mut display = list(size, size * 1.3);
        display.draw(text(&ch.to_string(), size, origin[0], origin[1], WHITE));
        let image = capture(&mut renderer, &display);
        let want = exact_glyph(
            &font_ref,
            ch,
            size,
            origin,
            image.width as usize,
            image.height as usize,
        );
        let (mut worst, mut drawn, mut wanted) = (0.0f32, 0.0f32, 0.0f32);
        for y in 0..image.height as usize {
            for x in 0..image.width as usize {
                let seen = text_weight::invert(light(pixel(&image, x as u32, y as u32)[0]), 1.0);
                let expected = want[y * image.width as usize + x];
                worst = worst.max((seen - expected).abs());
                drawn += seen;
                wanted += expected;
            }
        }
        assert!(worst <= 0.25, "64pt '{ch}': worst {worst}");
        assert!(
            (drawn - wanted).abs() / wanted <= 0.01,
            "64pt '{ch}': {drawn} against {wanted}"
        );
    }
}

#[test]
fn light_on_dark_and_dark_on_light_stems_match_in_perceived_width() {
    let sample = "HHIIllnn0011+-=";
    let srgb_luma = |c: Color| {
        text_weight::LUMA_R * c.r + text_weight::LUMA_G * c.g + text_weight::LUMA_B * c.b
    };
    let px_luma = |px: [u8; 4]| {
        (text_weight::LUMA_R * f32::from(px[0])
            + text_weight::LUMA_G * f32::from(px[1])
            + text_weight::LUMA_B * f32::from(px[2]))
            / 255.0
    };

    for scale in [1.0f32, 1.5, 2.0] {
        let mut renderer = renderer(scale);
        for size in [9.0f32, 11.0, 13.0] {
            for (label, dark_fg, dark_bg, light_fg, light_bg, tolerance) in [
                (
                    "white/black",
                    WHITE,
                    Color::rgb(0, 0, 0),
                    Color::rgb(0, 0, 0),
                    WHITE,
                    0.06f32,
                ),
                (
                    "theme primary",
                    Theme::CADENCE_DARK.ink.primary,
                    Theme::CADENCE_DARK.surface.canvas,
                    Theme::STUDIO_LIGHT.ink.primary,
                    Theme::STUDIO_LIGHT.surface.canvas,
                    0.06f32,
                ),
            ] {
                let render = |renderer: &mut Renderer, fg: Color, bg: Color| {
                    let mut display = list(200.0, 36.0);
                    display.draw(Quad::solid(rect(0.0, 0.0, 200.0, 36.0), bg));
                    display.draw(text(sample, size, 8.0, 26.0, fg));
                    capture(renderer, &display)
                };
                let dark = render(&mut renderer, dark_fg, dark_bg);
                let light_img = render(&mut renderer, light_fg, light_bg);
                let (df, db) = (srgb_luma(dark_fg), srgb_luma(dark_bg));
                let (lf, lb) = (srgb_luma(light_fg), srgb_luma(light_bg));
                let dark_ink: f32 = (0..dark.height)
                    .flat_map(|y| (0..dark.width).map(move |x| (x, y)))
                    .map(|(x, y)| (px_luma(pixel(&dark, x, y)) - db) / (df - db))
                    .sum();
                let light_ink: f32 = (0..light_img.height)
                    .flat_map(|y| (0..light_img.width).map(move |x| (x, y)))
                    .map(|(x, y)| (lb - px_luma(pixel(&light_img, x, y))) / (lb - lf))
                    .sum();
                let ratio = dark_ink / light_ink;
                assert!(
                    (ratio - 1.0).abs() <= tolerance,
                    "{label} at {scale}x {size}pt: dark {dark_ink:.2} vs light {light_ink:.2} (ratio {ratio:.4})"
                );
            }
        }
    }
}

#[test]
fn a_glow_on_the_overlay_changes_nothing_and_on_the_base_spreads_past_its_shape() {
    let mut renderer = renderer(2.0);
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
    let mut renderer = renderer(2.0);
    let display = everything();
    let first = capture(&mut renderer, &display);
    for _ in 0..3 {
        assert_eq!(capture(&mut renderer, &display), first);
    }
}

#[test]
fn one_and_two_pixels_to_the_point_agree_once_the_larger_is_brought_down() {
    let (mut one, mut two) = (renderer(1.0), renderer(2.0));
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
    let mut renderer = renderer(2.0);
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
    let mut renderer = renderer(1.0);
    let display = everything();
    let before = capture(&mut renderer, &display);
    renderer.lose_device();
    let after = capture(&mut renderer, &display);
    assert_eq!(before, after);
}

#[test]
fn a_shape_with_a_figure_that_is_not_a_number_is_not_drawn() {
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);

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
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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
    let mut renderer = renderer(1.0);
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
        let mut renderer = renderer(scale);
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
    let mut renderer = renderer(1.0);
    let mut cases: Vec<(String, Vec<Point>, u32)> = [8usize, 18, 64, 512]
        .into_iter()
        .map(|segments| {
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
            (format!("{segments}-segment ring"), points, 600)
        })
        .collect();
    // Tight even-length closed shapes whose antipodal segments overlap each other.
    cases.push((
        String::from("2-segment closed stroke"),
        vec![
            Point { x: 20.0, y: 40.0 },
            Point { x: 60.0, y: 40.0 },
            Point { x: 20.0, y: 40.0 },
        ],
        150,
    ));
    cases.push((
        String::from("4-segment tight closed square"),
        vec![
            Point { x: 38.0, y: 38.0 },
            Point { x: 42.0, y: 38.0 },
            Point { x: 42.0, y: 42.0 },
            Point { x: 38.0, y: 42.0 },
            Point { x: 38.0, y: 38.0 },
        ],
        40,
    ));

    for (label, points, min_covered) in cases {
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
                    "{label} double-painted at ({x}, {y}): {seen}"
                );
                if distance < width / 2.0 - 0.5 {
                    assert!(
                        seen >= 0.49,
                        "{label} missed interior pixel ({x}, {y}): {seen}"
                    );
                    covered += 1;
                }
            }
        }
        assert!(covered > min_covered, "{label} covered {covered}");
    }
}

#[test]
fn unavailable_and_fault_display_format_without_debug_variant_names() {
    for (family, face, expected) in [
        (
            Family::IntelOne,
            Face::Regular,
            "the Intel One Mono regular font could not be read",
        ),
        (
            Family::IntelOne,
            Face::Bold,
            "the Intel One Mono bold font could not be read",
        ),
        (
            Family::JetBrains,
            Face::Regular,
            "the JetBrains Mono regular font could not be read",
        ),
        (
            Family::JetBrains,
            Face::Bold,
            "the JetBrains Mono bold font could not be read",
        ),
    ] {
        let message = Unavailable::Font(family, face).to_string();
        assert_eq!(message, expected);
        for token in ["IntelOne", "Regular", "Bold"] {
            assert!(!message.contains(token), "{message}");
        }
    }
    assert_eq!(
        Fault::TooLarge(Size {
            width: 32_000,
            height: 1_000,
        })
        .to_string(),
        "a frame of 32000 by 1000 pixels is larger than the graphics device draws"
    );
}

#[test]
fn cost_resets_after_zero_size_capture_offscreen_present_and_refused_frame() {
    let mut renderer = renderer(1.0);
    let mut filled = list(40.0, 20.0);
    filled.draw(Quad::solid(rect(0.0, 0.0, 40.0, 20.0), RED));

    capture(&mut renderer, &filled);
    assert!(renderer.cost().sent > 0 && renderer.cost().draws > 0);

    // Zero-width and zero-height captures draw nothing and report zero cost.
    let empty_w = capture(&mut renderer, &list(0.0, 20.0));
    assert_eq!((empty_w.width, empty_w.height), (0, 20));
    assert_eq!(renderer.cost(), Cost::default());

    capture(&mut renderer, &filled);
    assert!(renderer.cost().sent > 0);
    let empty_h = capture(&mut renderer, &list(40.0, 0.0));
    assert_eq!((empty_h.width, empty_h.height), (40, 0));
    assert_eq!(renderer.cost(), Cost::default());

    // Offscreen present draws nothing and resets cost.
    capture(&mut renderer, &filled);
    assert!(renderer.cost().sent > 0);
    assert_eq!(renderer.present(&filled), Ok(()));
    assert_eq!(renderer.cost(), Cost::default());

    // A frame refused as TooLarge resets cost rather than carrying the prior frame's.
    capture(&mut renderer, &filled);
    assert!(renderer.cost().sent > 0);
    let huge = list(1_000_000.0, 20.0);
    assert!(matches!(renderer.capture(&huge), Err(Fault::TooLarge(_))));
    assert_eq!(renderer.cost(), Cost::default());
}

#[test]
fn a_tiny_scale_keeps_bloom_texels_at_least_one_pixel_wide() {
    let mut renderer = renderer(0.01);
    let mut display = DisplayList::new(
        Viewport {
            width: 20_000.0,
            height: 1_000.0,
        },
        Family::IntelOne,
        Bloom { reach: 2.3 },
    );
    display.draw(Quad {
        glow: 1.0,
        ..Quad::solid(rect(5_000.0, 200.0, 4_000.0, 600.0), WHITE)
    });
    let image = capture(&mut renderer, &display);
    assert_eq!((image.width, image.height), (200, 10));
    assert_eq!(pixel(&image, 70, 5), [255; 4]);
    assert_eq!(pixel(&image, 5, 5), BLACK);
}

#[test]
fn consecutive_shapes_under_different_clips_keep_their_own_scissors() {
    let mut renderer = renderer(1.0);
    let mut display = list(40.0, 20.0);
    display.clipped(rect(0.0, 0.0, 20.0, 20.0), |display| {
        display.draw(Quad::solid(rect(0.0, 0.0, 40.0, 20.0), RED));
    });
    display.clipped(rect(20.0, 0.0, 20.0, 20.0), |display| {
        display.draw(Quad::solid(rect(0.0, 0.0, 40.0, 20.0), BLUE));
    });
    let image = capture(&mut renderer, &display);
    assert_eq!(pixel(&image, 10, 10), RED_BYTES);
    assert_eq!(pixel(&image, 30, 10), BLUE_BYTES);
    assert_eq!(renderer.cost().draws, 3);
}

#[test]
fn a_float_shape_over_a_glowing_base_draws_in_its_own_layer_and_receives_no_base_bloom() {
    let mut renderer = renderer(1.0);
    let mut display = list(40.0, 30.0);
    display.draw(Quad {
        glow: 1.0,
        ..Quad::solid(rect(10.0, 10.0, 10.0, 10.0), RED)
    });
    let cover = Color::rgb(20, 20, 20);
    display.on(Layer::Float, |display| {
        display.draw(Quad::solid(rect(21.0, 10.0, 10.0, 10.0), cover));
    });
    let image = capture(&mut renderer, &display);
    // Base's bloom runs before Float draws, so Float's opaque quad covers the bloom
    // cleanly rather than being merged into Base and lit by Base's bloom.
    assert_eq!(pixel(&image, 22, 15), [20, 20, 20, 255]);
    // Base + 3 bloom passes + Float + Output = 6 passes.
    assert_eq!(renderer.cost().passes, 6);
}

#[test]
fn an_opaque_non_glowing_shape_hides_a_glowing_shape_behind_it_from_the_bloom() {
    let mut renderer = renderer(1.0);
    let mut display = list(40.0, 40.0);
    display.draw(Quad {
        glow: 1.0,
        ..Quad::solid(rect(14.0, 14.0, 12.0, 12.0), RED)
    });
    let cover = Color::rgb(10, 10, 10);
    display.draw(Quad::solid(rect(10.0, 10.0, 20.0, 20.0), cover));
    let image = capture(&mut renderer, &display);
    assert_eq!(pixel(&image, 8, 20), BLACK);
    assert_eq!(pixel(&image, 31, 20), BLACK);
    assert_eq!(pixel(&image, 20, 20), [10, 10, 10, 255]);
}

#[test]
fn a_glow_conserves_energy_and_draws_no_light_from_past_the_targets_edge() {
    let mut renderer = renderer(1.0);

    // Energy conservation: a low-brightness glowing quad stays below saturation
    // even where its bloom adds over itself, so the added bloom energy equals the
    // quad's own painted light energy.
    let mid = Color::rgb(128, 128, 128);
    let make = |glow: f32| {
        let mut display = DisplayList::new(
            Viewport {
                width: 100.0,
                height: 100.0,
            },
            Family::IntelOne,
            Bloom { reach: 3.0 },
        );
        display.draw(Quad {
            glow,
            ..Quad::solid(rect(45.0, 45.0, 10.0, 10.0), mid)
        });
        display
    };
    let crisp = capture(&mut renderer, &make(0.0));
    let lit = capture(&mut renderer, &make(1.0));
    let energy = |img: &Image| -> f32 {
        (0..img.height)
            .flat_map(|y| (0..img.width).map(move |x| light(pixel(img, x, y)[0])))
            .sum()
    };
    let base_energy = energy(&crisp);
    let bloom_energy = energy(&lit) - base_energy;
    let ratio = bloom_energy / base_energy;
    assert!(
        (ratio - 1.0).abs() <= 0.02,
        "bloom energy {bloom_energy} vs base {base_energy} (ratio {ratio})"
    );

    // Target edge: a glowing bar flush with x = 0 loses the negative half of its
    // Gaussian outside the target rather than clamping to the lit edge pixel.
    let reach = 4.0;
    let mut edge_display = DisplayList::new(
        Viewport {
            width: 60.0,
            height: 40.0,
        },
        Family::IntelOne,
        Bloom { reach },
    );
    edge_display.draw(Quad {
        glow: 1.0,
        ..Quad::solid(rect(0.0, 0.0, 4.0, 40.0), mid)
    });
    let edge_img = capture(&mut renderer, &edge_display);
    let bar_light = light(128);
    let expected = bar_light + spread_beside(0.5, 0.0, 4.0, reach) * bar_light;
    let seen = light(pixel(&edge_img, 0, 20)[0]);
    assert!(
        (seen - expected).abs() <= 0.02,
        "edge pixel light {seen} against zero-padded {expected}"
    );
}

#[test]
fn a_single_point_stroke_draws_a_round_dot() {
    let mut renderer = renderer(1.0);
    let mut display = list(40.0, 40.0);
    let width = 10.0;
    display.draw(Stroke {
        points: vec![Point { x: 20.0, y: 20.0 }],
        width,
        color: WHITE,
        under: None,
        glow: 0.0,
    });
    let image = capture(&mut renderer, &display);
    assert_eq!(pixel(&image, 20, 20), [255; 4]);
    assert_eq!(pixel(&image, 10, 20), BLACK);
    let img = &image;
    let total: f32 = (0..40)
        .flat_map(|y| (0..40).map(move |x| light(pixel(img, x, y)[0])))
        .sum();
    let expected_area = std::f32::consts::PI * (width / 2.0) * (width / 2.0);
    assert!(
        (total - expected_area).abs() <= 3.0,
        "dot area {total} against {expected_area}"
    );
}

#[test]
fn level_text_snaps_its_baseline_to_whole_pixels() {
    let mut renderer = renderer(1.0);
    let render = |renderer: &mut Renderer, baseline: f32| {
        let mut display = list(30.0, 30.0);
        display.draw(text("H", 12.0, 8.0, baseline, WHITE));
        capture(renderer, &display)
    };
    let at_20 = render(&mut renderer, 20.0);
    let at_20_4 = render(&mut renderer, 20.4);
    let at_20_6 = render(&mut renderer, 20.6);
    let at_21 = render(&mut renderer, 21.0);
    assert_eq!(at_20, at_20_4);
    assert_eq!(at_20_6, at_21);
    assert_ne!(at_20, at_21);
}

#[test]
fn a_string_advances_each_glyph_by_its_exact_font_advance() {
    let mut renderer = renderer(1.0);
    let size = 16.0;
    let start_x = 4.0;
    let baseline = 24.0;
    let advance = cadence_scene::text::Font::of(Family::IntelOne, Face::Regular).width("0", size);

    let mut run = list(160.0, 32.0);
    run.draw(text("0        0", size, start_x, baseline, WHITE));
    let run_img = capture(&mut renderer, &run);

    let tenth_x = start_x + 9.0 * advance;
    let mut single = list(160.0, 32.0);
    single.draw(text("0", size, tenth_x, baseline, WHITE));
    let single_img = capture(&mut renderer, &single);

    let check_from = (tenth_x - 2.0).floor() as u32;
    let mut lit = 0u32;
    for y in 0..32 {
        for x in check_from..160 {
            let a = pixel(&run_img, x, y);
            let b = pixel(&single_img, x, y);
            assert_eq!(a, b, "10th glyph mismatch at ({x}, {y})");
            lit += u32::from(a[0] > 128);
        }
    }
    assert!(lit > 10, "10th glyph had {lit} bright pixels");
}

#[test]
fn turned_text_rotates_both_baseline_and_ascenders_clockwise() {
    let mut renderer = renderer(1.0);
    let mut display = list(48.0, 48.0);
    display.draw(Text {
        at: Point { x: 24.0, y: 8.0 },
        text: "H".into(),
        face: Face::Regular,
        size: 16.0,
        color: WHITE,
        turn: std::f32::consts::FRAC_PI_2,
        glow: 0.0,
    });
    let image = capture(&mut renderer, &display);
    let mut right_lit = 0u32;
    for y in 0..48 {
        for x in 0..23 {
            assert_eq!(
                pixel(&image, x, y),
                BLACK,
                "ascenders must rotate right (+x), not left: ({x}, {y})"
            );
        }
        for x in 25..48 {
            right_lit += u32::from(pixel(&image, x, y)[0] > 128);
        }
    }
    assert!(right_lit > 15, "turned glyph lit {right_lit} pixels on +x");
}

#[test]
fn a_gradient_halfway_between_bytes_dithers_across_both_neighbours() {
    let mut renderer = renderer(1.0);
    let mut display = list(64.0, 64.0);
    display.draw(Quad {
        fill: Fill::Down {
            top: Color::rgb(100, 100, 100),
            bottom: Color::rgb(101, 101, 101),
        },
        ..Quad::solid(rect(0.0, 0.0, 64.0, 64.0), WHITE)
    });
    let image = capture(&mut renderer, &display);
    let mut low = 0u32;
    let mut high = 0u32;
    for x in 0..64 {
        match pixel(&image, x, 31)[0] {
            100 => low += 1,
            101 => high += 1,
            other => panic!("unexpected dithered byte {other} at x={x}"),
        }
    }
    assert!(
        low >= 10 && high >= 10,
        "mid-step row should dither between 100 and 101: low={low}, high={high}"
    );
}

#[test]
fn a_quad_thinner_than_a_pixel_covers_its_exact_subpixel_share() {
    let mut renderer = renderer(1.0);
    let mut display = list(30.0, 30.0);
    display.draw(Quad::solid(rect(10.3, 4.0, 0.4, 20.0), WHITE));
    let image = capture(&mut renderer, &display);
    let seen = light(pixel(&image, 10, 14)[0]);
    assert!(
        (seen - 0.4).abs() <= 0.02,
        "0.4-pixel-wide quad covered {seen} instead of 0.40"
    );
    assert_eq!(pixel(&image, 9, 14), BLACK);
    assert_eq!(pixel(&image, 11, 14), BLACK);
}

#[test]
fn the_room_under_a_translucent_multisegment_line_has_no_double_painted_seam() {
    let mut renderer = renderer(1.0);
    let mut display = list(40.0, 40.0);
    display.draw(Stroke {
        points: vec![
            Point { x: 5.0, y: 10.0 },
            Point { x: 19.6, y: 10.0 },
            Point { x: 35.0, y: 10.0 },
        ],
        width: 1.0,
        color: WHITE,
        under: Some(Under {
            floor: 30.0,
            color: WHITE.faded(0.5),
        }),
        glow: 0.0,
    });
    let image = capture(&mut renderer, &display);
    for y in 16..28 {
        for x in 6..34 {
            let seen = light(pixel(&image, x, y)[0]);
            assert!(
                (seen - 0.5).abs() <= 0.015,
                "under-fill seam at ({x}, {y}): {seen}"
            );
        }
    }
}

#[test]
fn a_corner_radius_larger_than_half_the_shorter_side_clamps_to_half() {
    let mut renderer = renderer(1.0);
    let draw = |renderer: &mut Renderer, radius: f32| {
        let mut display = list(32.0, 32.0);
        display.draw(Quad {
            corners: Corners::all(radius),
            ..Quad::solid(rect(6.0, 6.0, 20.0, 20.0), WHITE)
        });
        capture(renderer, &display)
    };
    let clamped = draw(&mut renderer, 10.0);
    let oversized = draw(&mut renderer, 20.0);
    assert_eq!(oversized, clamped);
}

#[test]
fn a_frame_where_nothing_glows_runs_no_bloom_passes() {
    let mut renderer = renderer(1.0);
    let mut base_only = list(40.0, 40.0);
    base_only.draw(Quad::solid(rect(4.0, 4.0, 12.0, 12.0), RED));
    capture(&mut renderer, &base_only);
    assert_eq!(renderer.cost().passes, 2);

    let mut two_layers = list(40.0, 40.0);
    two_layers.draw(Quad::solid(rect(4.0, 4.0, 12.0, 12.0), RED));
    two_layers.on(Layer::Float, |display| {
        display.draw(Quad::solid(rect(20.0, 4.0, 12.0, 12.0), BLUE));
    });
    capture(&mut renderer, &two_layers);
    assert_eq!(renderer.cost().passes, 3);
}

#[test]
fn a_clipped_glowing_strip_starting_mid_texel_still_blooms() {
    let mut renderer = renderer(1.0);
    let mut display = DisplayList::new(
        Viewport {
            width: 40.0,
            height: 40.0,
        },
        Family::IntelOne,
        Bloom { reach: 4.6 },
    );
    // At reach = 4.6, Bloom::texel is 2.0 px, so x = 1..2 starts mid-texel.
    display.clipped(rect(1.0, 4.0, 1.0, 24.0), |display| {
        display.draw(Quad {
            glow: 1.0,
            ..Quad::solid(rect(0.0, 0.0, 40.0, 40.0), WHITE)
        });
    });
    let image = capture(&mut renderer, &display);
    assert!(
        pixel(&image, 3, 16)[0] > 10,
        "mid-texel clipped glowing strip must bloom past its clip: {:?}",
        pixel(&image, 3, 16)
    );
}

#[test]
fn a_device_lost_while_drawing_is_reopened_and_the_frame_retried() {
    let mut renderer = renderer(1.0);
    let display = everything();
    let expected = capture(&mut renderer, &display);
    let viewport = display.viewport();
    let size = Size {
        width: crate::plan::pixels(viewport.width, renderer.scale().pixels_per_point()),
        height: crate::plan::pixels(viewport.height, renderer.scale().pixels_per_point()),
    };
    let mut attempts = 0u32;
    let result = renderer.recovering(|renderer| {
        attempts += 1;
        if attempts == 1 {
            renderer.lose_device();
        }
        renderer.capture_once(&display, size)
    });
    let image = match result {
        Ok(image) => image,
        Err(why) => panic!("capture recovers from a mid-frame device loss: {why}"),
    };
    assert_eq!(attempts, 2);
    assert_eq!(image, expected);
}
