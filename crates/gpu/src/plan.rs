//! A display list as the device draws it: each layer's instances in painter's order,
//! in batches of one kind under one scissor.
//!
//! Lengths become the frame's pixels here, colours become light, and a shape with a
//! figure that is not a number is left out. What a plan holds is kept from frame to
//! frame and refilled, so a frame no larger than one before allocates nothing.

use crate::color::Light;
use crate::kind::{GlyphInstance, Instance, Kind, Part, QuadInstance, StrokeInstance};
use crate::outline::Outlines;
use crate::Size;
use cadence_scene::display::{DisplayList, Fill, Layer, Quad, Shape, Stroke, Text};
use cadence_scene::text::Family;
use std::ops::Range;

/// How many layers a display list has.
pub(crate) const LAYERS: usize = Layer::ALL.len();
/// A fill that runs from the top edge to the bottom one.
const DOWN: [f32; 2] = [0.0, 1.0];
/// A fill that runs from the left edge to the right one.
const ACROSS: [f32; 2] = [1.0, 0.0];

/// Whether what glows on a layer blooms: on the base and what floats over it, and
/// never on the overlay, which stays crisp.
pub(crate) const fn blooms(layer: Layer) -> bool {
    match layer {
        Layer::Base | Layer::Float => true,
        Layer::Overlay => false,
    }
}

/// The first pixel whose centre lies at or past `points` at `pixels_per_point`
/// pixels to the point, or zero where that is not positive or not a number.
///
/// Used by both capture dimensions and [`Scissor::of`] so a frame's size and its
/// clips agree at every fractional scale.
pub(crate) fn pixels(points: f32, pixels_per_point: f32) -> u32 {
    (points * pixels_per_point - 0.5).ceil().max(0.0) as u32
}

/// The pixels a clip holds: those whose centres lie inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Scissor {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Scissor {
    /// A clip in points, its left, top, width and height, as the frame's pixels, or
    /// nothing where it holds none.
    fn of(clip: [f32; 4], pixels_per_point: f32, frame: Size) -> Option<Self> {
        let edge = |at: f32, limit: u32| pixels(at, pixels_per_point).min(limit);
        if !clip.iter().all(|figure| figure.is_finite()) {
            return None;
        }
        let [x, y, w, h] = clip;
        let (left, right) = (edge(x, frame.width), edge(x + w, frame.width));
        let (top, bottom) = (edge(y, frame.height), edge(y + h, frame.height));
        (left < right && top < bottom).then_some(Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }

    /// The texels of a target whose texel spans `texel` of the frame's pixels that
    /// hold any of these pixels, within `limit`.
    pub(crate) fn in_texels(self, texel: f32, limit: Size) -> Option<Self> {
        let low = |at: u32, limit: u32| ((at as f32 / texel).floor() as u32).min(limit);
        let high = |at: u32, limit: u32| ((at as f32 / texel).ceil() as u32).min(limit);
        let (left, right) = (
            low(self.x, limit.width),
            high(self.x + self.width, limit.width),
        );
        let (top, bottom) = (
            low(self.y, limit.height),
            high(self.y + self.height, limit.height),
        );
        (left < right && top < bottom).then_some(Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }
}

/// Instances of one kind, drawn at once under one scissor.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Batch {
    pub(crate) kind: Kind,
    pub(crate) scissor: Scissor,
    pub(crate) instances: Range<u32>,
}

/// Everything a frame draws.
#[derive(Default)]
pub(crate) struct Plan {
    instances: [Vec<u8>; Kind::COUNT],
    points: Vec<[f32; 2]>,
    batches: Vec<Batch>,
    layers: [Range<usize>; LAYERS],
    glows: [bool; LAYERS],
    /// How far the bloom spreads, in the frame's pixels.
    reach: f32,
}

impl Plan {
    /// Plans a display list drawn into a frame `frame` pixels in size, a point
    /// spanning `pixels_per_point` of them.
    pub(crate) fn make(
        &mut self,
        list: &DisplayList,
        pixels_per_point: f32,
        frame: Size,
        outlines: &mut Outlines,
    ) {
        self.instances.iter_mut().for_each(Vec::clear);
        self.points.clear();
        self.batches.clear();
        let reach = list.bloom().reach * pixels_per_point;
        // A reach that is not a number, or less than nothing, spreads nothing.
        self.reach = if reach > 0.0 && reach.is_finite() {
            reach
        } else {
            0.0
        };
        let family = list.family();
        for (at, layer) in Layer::ALL.into_iter().enumerate() {
            let first = self.batches.len();
            let mut glows = false;
            for drawn in list.layer(layer) {
                let clip = [drawn.clip.x, drawn.clip.y, drawn.clip.w, drawn.clip.h];
                let Some(scissor) = Scissor::of(clip, pixels_per_point, frame) else {
                    continue;
                };
                let before = self.counts();
                let (kind, glow) = match &drawn.shape {
                    Shape::Quad(quad) => (Kind::Quad, self.quad(quad, pixels_per_point)),
                    Shape::Stroke(stroke) => (Kind::Stroke, self.stroke(stroke, pixels_per_point)),
                    Shape::Text(text) => (
                        Kind::Glyph,
                        self.text(text, family, pixels_per_point, outlines),
                    ),
                };
                let instances = before[kind.index()]..self.count(kind);
                if instances.is_empty() {
                    continue;
                }
                glows |= glow > 0.0;
                self.batch(first, kind, scissor, instances);
            }
            self.layers[at] = first..self.batches.len();
            self.glows[at] = glows && blooms(layer);
        }
    }

    /// The batches of the layer at `at`, in painter's order.
    pub(crate) fn layer(&self, at: usize) -> &[Batch] {
        &self.batches[self.layers[at].clone()]
    }

    /// How far the bloom spreads, as the deviation of its blur in the frame's pixels.
    pub(crate) fn reach(&self) -> f32 {
        self.reach
    }

    /// Whether the layer at `at` blooms and something on it glows.
    pub(crate) fn glows(&self, at: usize) -> bool {
        self.glows[at]
    }

    /// Every instance of a kind, as bytes.
    pub(crate) fn instances(&self, kind: Kind) -> &[u8] {
        &self.instances[kind.index()]
    }

    /// Every stroke's points, as bytes.
    pub(crate) fn points(&self) -> &[u8] {
        bytemuck::cast_slice(&self.points)
    }

    fn count(&self, kind: Kind) -> u32 {
        let bytes = self.instances[kind.index()].len() as u64;
        (bytes / kind.spec().stride) as u32
    }

    fn counts(&self) -> [u32; Kind::COUNT] {
        Kind::ALL.map(|kind| self.count(kind))
    }

    fn push<I: Instance>(&mut self, instance: I) {
        push(&mut self.instances, instance);
    }

    /// Adds instances to the layer's last batch where they continue it, or begins one.
    fn batch(&mut self, first: usize, kind: Kind, scissor: Scissor, instances: Range<u32>) {
        if let Some(last) = self.batches[first..].last_mut() {
            if last.kind == kind && last.scissor == scissor && last.instances.end == instances.start
            {
                last.instances.end = instances.end;
                return;
            }
        }
        self.batches.push(Batch {
            kind,
            scissor,
            instances,
        });
    }

    /// Plans a quad and gives its glow.
    fn quad(&mut self, quad: &Quad, pixels_per_point: f32) -> f32 {
        let px = |points: f32| points * pixels_per_point;
        let rect = [
            px(quad.rect.x),
            px(quad.rect.y),
            px(quad.rect.w),
            px(quad.rect.h),
        ];
        let (start, finish, run) = match quad.fill {
            Fill::Solid(color) => (color, color, DOWN),
            Fill::Down { top, bottom } => (top, bottom, DOWN),
            Fill::Across { left, right } => (left, right, ACROSS),
        };
        let (border, width) = match quad.border {
            Some(border) => (Light::of(border.color), px(border.width)),
            None => (Some(Light::NONE), 0.0),
        };
        let (spacing, line) = quad
            .hatch
            .map_or((0.0, 0.0), |hatch| (px(hatch.spacing), px(hatch.width)));
        let corners = quad.corners;
        let corners = [
            corners.top_left,
            corners.top_right,
            corners.bottom_right,
            corners.bottom_left,
        ]
        .map(px);
        let (Some(start), Some(finish), Some(border)) =
            (Light::of(start), Light::of(finish), border)
        else {
            return 0.0;
        };
        let form = [width, spacing, line, quad.glow];
        let mut figures = rect.iter().chain(&corners).chain(&form);
        if !figures.all(|figure| figure.is_finite()) || rect[2] <= 0.0 || rect[3] <= 0.0 {
            return 0.0;
        }
        let most = rect[2].min(rect[3]) / 2.0;
        // Lines as wide as their spacing, or wider, leave no gap: the fill shows whole.
        let hatch = if spacing > line.max(0.0) {
            [spacing, line.max(0.0)]
        } else {
            [0.0, 0.0]
        };
        let glow = quad.glow.max(0.0);
        self.push(QuadInstance {
            rect,
            start,
            finish,
            border,
            corners: corners.map(|radius| radius.clamp(0.0, most)),
            form: [width.max(0.0), hatch[0], hatch[1], glow],
            run,
        });
        glow
    }

    /// Plans a stroke, the room beneath its line first, and gives its glow.
    fn stroke(&mut self, stroke: &Stroke, pixels_per_point: f32) -> f32 {
        let px = |points: f32| points * pixels_per_point;
        let half = px(stroke.width) / 2.0;
        let under = match stroke.under {
            Some(under) => match Light::of(under.color) {
                Some(light) => Some((light, px(under.floor))),
                None => return 0.0,
            },
            None => None,
        };
        let floor = under.map_or(0.0, |(_, floor)| floor);
        let Some(light) = Light::of(stroke.color) else {
            return 0.0;
        };
        if ![half, floor, stroke.glow]
            .iter()
            .all(|figure| figure.is_finite())
            || (half <= 0.0 && under.is_none())
        {
            return 0.0;
        }
        let start = self.points.len();
        for point in &stroke.points {
            let point = [px(point.x), px(point.y)];
            if !point.iter().all(|figure| figure.is_finite()) {
                self.points.truncate(start);
                return 0.0;
            }
            if self.points[start..].last() != Some(&point) {
                self.points.push(point);
            }
        }
        // A line through one point is a dot: a segment that goes nowhere.
        if let [point] = self.points[start..] {
            self.points.push(point);
        }
        let (Ok(first), Ok(last)) = (u32::try_from(start), u32::try_from(self.points.len())) else {
            self.points.truncate(start);
            return 0.0;
        };
        let Some(last) = last.checked_sub(1).filter(|&last| last > first) else {
            return 0.0;
        };
        let glow = stroke.glow.max(0.0);
        let points = &self.points;
        let ends = |segment: u32| {
            let [a, b] = [points[segment as usize], points[segment as usize + 1]];
            [a[0], a[1], b[0], b[1]]
        };
        if let Some((light, floor)) = under {
            for segment in first..last {
                push(
                    &mut self.instances,
                    StrokeInstance {
                        ends: ends(segment),
                        place: [segment, first, last, Part::Under as u32],
                        light,
                        form: [half.max(0.0), floor, glow, 0.0],
                    },
                );
            }
        }
        if half > 0.0 {
            for segment in first..last {
                push(
                    &mut self.instances,
                    StrokeInstance {
                        ends: ends(segment),
                        place: [segment, first, last, Part::Line as u32],
                        light,
                        form: [half, floor, glow, 0.0],
                    },
                );
            }
        }
        glow
    }

    /// Plans a line of text, a glyph at a time, and gives its glow.
    fn text(
        &mut self,
        text: &Text,
        family: Family,
        pixels_per_point: f32,
        outlines: &mut Outlines,
    ) -> f32 {
        let size = text.size * pixels_per_point;
        let mut origin = [text.at.x * pixels_per_point, text.at.y * pixels_per_point];
        let figures = [size, origin[0], origin[1], text.turn, text.glow];
        let Some(light) = Light::of(text.color) else {
            return 0.0;
        };
        if !figures.iter().all(|figure| figure.is_finite()) || size <= 0.0 {
            return 0.0;
        }
        if text.turn == 0.0 {
            // Level text sits on the edge between two rows of pixels, so its baseline
            // and the flat tops of its letters fall between pixels and not across them.
            origin[1] = origin[1].round();
        }
        let (sin, cos) = text.turn.sin_cos();
        let across = [cos * size, sin * size];
        let up = [sin * size, -cos * size];
        let glow = text.glow.max(0.0);
        let mut pen = 0.0;
        for ch in text.text.chars() {
            let glyph = outlines.glyph(family, text.face, ch);
            if let Some(outline) = glyph.outline {
                self.push(GlyphInstance {
                    origin: [origin[0] + across[0] * pen, origin[1] + across[1] * pen],
                    across,
                    up,
                    rect: outline.rect,
                    light,
                    bands: outline.bands,
                    glow,
                });
            }
            pen += glyph.advance;
        }
        glow
    }
}

fn push<I: Instance>(instances: &mut [Vec<u8>; Kind::COUNT], instance: I) {
    instances[I::KIND.index()].extend_from_slice(bytemuck::bytes_of(&instance));
}
