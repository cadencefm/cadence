//! A display list as the device draws it: each layer's instances in painter's order,
//! in batches of one kind under one scissor.
//!
//! Lengths become the frame's pixels here, colours become light, and a shape with a
//! figure that is not a number is left out. What a plan holds is kept from frame to
//! frame and refilled, so a frame no larger than one before allocates nothing.

use crate::bloom::Bloom;
use crate::color::Light;
use crate::kind::{GlyphInstance, Instance, Kind, Part, QuadInstance, StrokeInfo, StrokeInstance};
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
/// How many segments either way along a stroke are always checked for fold-backs
/// (such as dense waveforms) when building each segment's neighbour window.
const NEIGHBOUR_SEARCH_STEPS: usize = 16;
/// The furthest along a stroke a segment's neighbour window extends when finely
/// subdivided segments stay within each other's reach, capping work on collapsed
/// lines.
const NEIGHBOUR_MAX_WINDOW: usize = 256;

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

    /// Whether a bounding box `[min_x, min_y, max_x, max_y]` in pixels, dilated by
    /// `pad` pixels on every side, overlaps this scissor.
    fn touches(self, bounds: [f32; 4], pad: f32) -> bool {
        let [min_x, min_y, max_x, max_y] = bounds;
        max_x + pad > self.x as f32
            && min_x - pad < (self.x + self.width) as f32
            && max_y + pad > self.y as f32
            && min_y - pad < (self.y + self.height) as f32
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
    strokes: Vec<StrokeInfo>,
    /// Reusable per-stroke scratch for computing neighbour windows without warm
    /// allocations.
    seg_bounds: Vec<[f32; 4]>,
    seg_lengths: Vec<f32>,
    seg_windows: Vec<[u32; 2]>,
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
        self.strokes.clear();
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
            // One texel for vertex dilation plus up to one texel for scissor
            // rounding in a blooming layer's glow target.
            let reach_texel = if blooms(layer) {
                Bloom::texel(self.reach)
            } else {
                1.0
            };
            let pad = 2.0 * reach_texel;
            for drawn in list.layer(layer) {
                let clip = [drawn.clip.x, drawn.clip.y, drawn.clip.w, drawn.clip.h];
                let Some(scissor) = Scissor::of(clip, pixels_per_point, frame) else {
                    continue;
                };
                let before = self.counts();
                let (kind, glow) = match &drawn.shape {
                    Shape::Quad(quad) => {
                        (Kind::Quad, self.quad(quad, pixels_per_point, scissor, pad))
                    }
                    Shape::Stroke(stroke) => (
                        Kind::Stroke,
                        self.stroke(stroke, pixels_per_point, scissor, reach_texel, pad),
                    ),
                    Shape::Text(text) => (
                        Kind::Glyph,
                        self.text(text, family, pixels_per_point, scissor, pad, outlines),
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

    /// Every stroke part's shared metadata, as bytes.
    pub(crate) fn strokes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.strokes)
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
    fn quad(&mut self, quad: &Quad, pixels_per_point: f32, scissor: Scissor, pad: f32) -> f32 {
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
        let bounds = [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]];
        if !scissor.touches(bounds, pad) {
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
    fn stroke(
        &mut self,
        stroke: &Stroke,
        pixels_per_point: f32,
        scissor: Scissor,
        reach_texel: f32,
        pad: f32,
    ) -> f32 {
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
        let mut bounds = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for point in &stroke.points {
            let point = [px(point.x), px(point.y)];
            if !point.iter().all(|figure| figure.is_finite()) {
                self.points.truncate(start);
                return 0.0;
            }
            if self.points[start..].last() != Some(&point) {
                bounds[0] = bounds[0].min(point[0]);
                bounds[1] = bounds[1].min(point[1]);
                bounds[2] = bounds[2].max(point[0]);
                bounds[3] = bounds[3].max(point[1]);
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
        let count = last - first;
        if half > 0.0 {
            bounds[0] -= half;
            bounds[1] -= half;
            bounds[2] += half;
            bounds[3] += half;
        }
        if let Some((_, floor)) = under {
            bounds[1] = bounds[1].min(floor);
            bounds[3] = bounds[3].max(floor);
        }
        if !scissor.touches(bounds, pad) {
            self.points.truncate(start);
            return 0.0;
        }
        let glow = stroke.glow.max(0.0);
        let mut emitted = false;
        if let Some((light, floor)) = under {
            let Ok(stroke_index) = u32::try_from(self.strokes.len()) else {
                self.points.truncate(start);
                return 0.0;
            };
            let mut under_emitted = false;
            for segment in first..last {
                let a = self.points[segment as usize];
                let b = self.points[segment as usize + 1];
                let seg_bounds = [
                    a[0].min(b[0]),
                    a[1].min(b[1]).min(floor),
                    a[0].max(b[0]),
                    a[1].max(b[1]).max(floor),
                ];
                if !scissor.touches(seg_bounds, pad) {
                    continue;
                }
                under_emitted = true;
                push(
                    &mut self.instances,
                    StrokeInstance {
                        place: [segment, stroke_index, 0, 0],
                    },
                );
            }
            if under_emitted {
                self.strokes.push(StrokeInfo {
                    light,
                    form: [half.max(0.0), floor, glow, 0.0],
                    span: [first, count, Part::Under as u32, 0],
                });
                emitted = true;
            }
        }
        if half > 0.0 {
            let Ok(stroke_index) = u32::try_from(self.strokes.len()) else {
                if !emitted {
                    self.points.truncate(start);
                }
                return 0.0;
            };
            let n = count as usize;
            let closed = n >= 2 && self.points[first as usize] == self.points[last as usize];
            // Two segments can both shade one texel only when their bounding boxes
            // sit within twice the segment reach (half-width + half the widest texel).
            // Every shape on a blooming layer is drawn into its glow target at
            // `reach_texel` to occlude glow behind it, whether or not it glows.
            let gap = 2.0 * (half + 0.5 * reach_texel) + 1e-3;
            self.compute_stroke_windows(first as usize, n, closed, gap);
            let mut line_emitted = false;
            for local in 0..n {
                let b = self.seg_bounds[local];
                let seg_bounds = [b[0] - half, b[1] - half, b[2] + half, b[3] + half];
                if !scissor.touches(seg_bounds, pad) {
                    continue;
                }
                let [before, after] = self.seg_windows[local];
                line_emitted = true;
                push(
                    &mut self.instances,
                    StrokeInstance {
                        place: [first + local as u32, stroke_index, before, after],
                    },
                );
            }
            if line_emitted {
                self.strokes.push(StrokeInfo {
                    light,
                    form: [half, floor, glow, 0.0],
                    span: [first, count, Part::Line as u32, 0],
                });
                emitted = true;
            }
        }
        if !emitted {
            self.points.truncate(start);
            return 0.0;
        }
        glow
    }

    /// Works out each segment's symmetric neighbour window `[before, after]` along
    /// the stroke, wrapping modulo `n` where the stroke is closed.
    fn compute_stroke_windows(&mut self, first: usize, n: usize, closed: bool, gap: f32) {
        self.seg_bounds.clear();
        self.seg_lengths.clear();
        self.seg_windows.clear();
        self.seg_bounds.reserve(n);
        self.seg_lengths.reserve(n);
        self.seg_windows.resize(n, [0, 0]);
        for local in 0..n {
            let a = self.points[first + local];
            let b = self.points[first + local + 1];
            self.seg_bounds.push([
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[0].max(b[0]),
                a[1].max(b[1]),
            ]);
            // Chebyshev length never exceeds Euclidean length, so keeping `arc <= gap`
            // is strictly conservative without a square root per segment.
            self.seg_lengths
                .push((b[0] - a[0]).abs().max((b[1] - a[1]).abs()));
        }
        let max_cyclic = if closed { (n - 1) / 2 } else { 0 };
        for s in 0..n {
            let sb = self.seg_bounds[s];
            // Scan forward from `s`; updating both `after[s]` and `before[other]`
            // covers every pair within `NEIGHBOUR_SEARCH_STEPS` once and keeps the
            // neighbour relation symmetric.
            let max_ahead = if closed { max_cyclic } else { n - 1 - s }.min(NEIGHBOUR_MAX_WINDOW);
            let mut arc = 0.0f32;
            for step in 1..=max_ahead {
                let other = if s + step < n { s + step } else { s + step - n };
                let overlaps = aabb_within(sb, self.seg_bounds[other], gap);
                if overlaps {
                    self.seg_windows[s][1] = self.seg_windows[s][1].max(step as u32);
                    self.seg_windows[other][0] = self.seg_windows[other][0].max(step as u32);
                }
                arc += self.seg_lengths[other];
                if step >= NEIGHBOUR_SEARCH_STEPS && !overlaps && arc > gap {
                    break;
                }
            }
        }
        // Only where a segment already overlaps out to `NEIGHBOUR_SEARCH_STEPS` behind
        // it can a long segment reach further back across shorter ones.
        for s in 0..n {
            if (self.seg_windows[s][0] as usize) < NEIGHBOUR_SEARCH_STEPS {
                continue;
            }
            let sb = self.seg_bounds[s];
            let max_behind = if closed { max_cyclic } else { s }.min(NEIGHBOUR_MAX_WINDOW);
            let mut arc = 0.0f32;
            for step in 1..=max_behind {
                let other = if s >= step { s - step } else { s + n - step };
                arc += self.seg_lengths[other];
                if step <= NEIGHBOUR_SEARCH_STEPS {
                    continue;
                }
                let overlaps = aabb_within(sb, self.seg_bounds[other], gap);
                if overlaps {
                    self.seg_windows[s][0] = self.seg_windows[s][0].max(step as u32);
                    self.seg_windows[other][1] = self.seg_windows[other][1].max(step as u32);
                }
                if !overlaps && arc > gap {
                    break;
                }
            }
        }
        // For an even-length closed ring, check antipodal pairs (distance n / 2).
        if closed && n.is_multiple_of(2) {
            let half_n = n / 2;
            if half_n <= NEIGHBOUR_MAX_WINDOW {
                for s in 0..half_n {
                    let other = s + half_n;
                    if aabb_within(self.seg_bounds[s], self.seg_bounds[other], gap) {
                        self.seg_windows[s][0] = self.seg_windows[s][0].max(half_n as u32);
                        self.seg_windows[other][0] = self.seg_windows[other][0].max(half_n as u32);
                    }
                }
            }
        }
    }

    /// Plans a line of text, a glyph at a time, and gives its glow.
    fn text(
        &mut self,
        text: &Text,
        family: Family,
        pixels_per_point: f32,
        scissor: Scissor,
        pad: f32,
        outlines: &mut Outlines,
    ) -> f32 {
        let size = text.size * pixels_per_point;
        let mut origin = [text.at.x * pixels_per_point, text.at.y * pixels_per_point];
        let figures = [size, origin[0], origin[1], text.turn, text.glow];
        let Some(light) = Light::of(text.color) else {
            return 0.0;
        };
        if !figures.iter().all(|figure| figure.is_finite()) || size <= 0.0 || text.text.is_empty() {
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
        let extents = outlines.extents(family, text.face);
        if let Some(ext) = extents {
            // Whole-string conservative bounds: every glyph stays inside `ext.bounds`
            // and advances by at most `ext.max_advance`. Using byte length as an
            // upper bound on character count avoids scanning a huge clipped string.
            let max_chars = text.text.len().saturating_sub(1) as f32;
            let span = [
                ext.bounds[0],
                ext.bounds[1],
                ext.bounds[2] + ext.max_advance * max_chars,
                ext.bounds[3],
            ];
            if !scissor.touches(em_bounds(origin, across, up, span), pad) {
                return 0.0;
            }
        }
        let glow = text.glow.max(0.0);
        let right_edge = (scissor.x + scissor.width) as f32;
        let mut pen = 0.0;
        for ch in text.text.chars() {
            let gx = origin[0] + across[0] * pen;
            let gy = origin[1] + across[1] * pen;
            if let Some(ext) = extents {
                if text.turn == 0.0 && gx + ext.bounds[0] * size - pad >= right_edge {
                    // OpenType advance widths are non-negative, so once the pen passes
                    // the right edge of the scissor no later glyph can reach it.
                    break;
                }
                if !scissor.touches(em_bounds([gx, gy], across, up, ext.bounds), pad) {
                    pen += outlines.advance(family, text.face, ch);
                    continue;
                }
            }
            let glyph = outlines.glyph(family, text.face, ch);
            if let Some(outline) = glyph.outline {
                if scissor.touches(em_bounds([gx, gy], across, up, outline.rect), pad) {
                    self.push(GlyphInstance {
                        origin: [gx, gy],
                        across,
                        up,
                        rect: outline.rect,
                        light,
                        bands: outline.bands,
                        glow,
                    });
                }
            }
            pen += glyph.advance;
        }
        glow
    }
}

/// The pixel bounding box `[min_x, min_y, max_x, max_y]` of an em-space rectangle
/// `[left, bottom, right, top]` placed at `origin` with basis vectors `across` and `up`.
fn em_bounds(origin: [f32; 2], across: [f32; 2], up: [f32; 2], rect: [f32; 4]) -> [f32; 4] {
    let [l, b, r, t] = rect;
    let (ax0, ax1) = (across[0] * l, across[0] * r);
    let (ux0, ux1) = (up[0] * b, up[0] * t);
    let (ay0, ay1) = (across[1] * l, across[1] * r);
    let (uy0, uy1) = (up[1] * b, up[1] * t);
    [
        origin[0] + ax0.min(ax1) + ux0.min(ux1),
        origin[1] + ay0.min(ay1) + uy0.min(uy1),
        origin[0] + ax0.max(ax1) + ux0.max(ux1),
        origin[1] + ay0.max(ay1) + uy0.max(uy1),
    ]
}

/// Whether two axis-aligned boxes `[min_x, min_y, max_x, max_y]` come within `gap`
/// along both axes.
fn aabb_within(a: [f32; 4], b: [f32; 4], gap: f32) -> bool {
    a[0] <= b[2] + gap && b[0] <= a[2] + gap && a[1] <= b[3] + gap && b[1] <= a[3] + gap
}

fn push<I: Instance>(instances: &mut [Vec<u8>; Kind::COUNT], instance: I) {
    instances[I::KIND.index()].extend_from_slice(bytemuck::bytes_of(&instance));
}
