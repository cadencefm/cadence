//! 2D geometry, scissor stack, co-emitted `HitMap`, and 3-layer painter-ordered GPU `DisplayList`.
use crate::font::{
    global_slug_atlas, CompiledGlyph, FontMetrics, SlugFontAtlas, BAND_LOC_COUNT_MASK,
    BAND_LOC_COUNT_SHIFT, BAND_LOC_OFFSET_MASK,
};
use crate::hit::{HitEntry, HitLayer, HitMap, HitShape, HitTarget};
use crate::theme::{Color, FontTokens, Theme};
use bytemuck::{Pod, Zeroable};
use cadence_app::view::FontFamily;

/// Initial pre-allocated capacities for frame-reused `DisplayList` buffers.
const INITIAL_POLYLINE_SCRATCH_CAP: usize = 256;
const INITIAL_GLYPH_SCRATCH_CAP: usize = 64;
const INITIAL_HIT_MAP_CAP: usize = 256;
const INITIAL_BASE_QUADS_CAP: usize = 2048;
const INITIAL_BASE_CURVE_VERTS_CAP: usize = 4096;
const INITIAL_BASE_GLYPHS_CAP: usize = 4096;
const INITIAL_BASE_COMMANDS_CAP: usize = 256;
const INITIAL_BASE_TEXTS_CAP: usize = 512;

/// Typography and icon layout thresholds.
const RECT_EMPTY_EPS_PX: f32 = 0.5;
const MIN_TEXT_SIZE_PX: f32 = 0.5;
const WRAP_WIDTH_SLOP_PX: f32 = 0.5;
const WRAP_MIN_LINES_HEIGHT_RATIO: f32 = 1.9;
const AXIS_ALIGNED_ANGLE_EPS: f32 = 1e-6;

/// Polyline stroke, join, and peak-envelope rendering constants.
const POLYLINE_DEDUP_DIST_SQ_PX: f32 = 1e-8;
const POLYLINE_SEG_LEN_EPS: f32 = 1e-8;
const POLYLINE_FILL_BOTTOM_ALPHA: f32 = 0.02;
const POLYLINE_FILL_EMISSIVE_SCALE: f32 = 0.25;
const POLYLINE_MIN_HALF_WIDTH_PX: f32 = 0.75;
const POLYLINE_AA_FEATHER_PX: f32 = 1.0;
const POLYLINE_HAIRPIN_DOT_THRESHOLD: f32 = -0.96;
const POLYLINE_BEVEL_CROSS_EPS: f32 = 1e-5;
const MITER_MAX_SEG_FRACTION: f32 = 0.45;
const PEAK_TOP_ALPHA: f32 = 0.75;
const PEAK_MID_ALPHA: f32 = 0.38;
const PEAK_HALF_HEIGHT_RATIO: f32 = 0.46;
const PEAK_MID_EMISSIVE_SCALE: f32 = 0.5;
/// Negative sentinel in `QuadInstance::params[3]` activating smooth analytical radial falloff in `sdf_quad.wgsl`.
const RADIAL_GLOW_MODE_SENTINEL: f32 = -1.0;

/// Style parameters for [`DisplayList::quad_full`].
#[derive(Clone, Copy, Debug)]
pub struct QuadStyle {
    pub color_top: Color,
    pub color_bottom: Color,
    pub radius: f32,
    pub border_color: Color,
    pub border_width: f32,
    pub emissive: f32,
    pub hatch_period: f32,
}

impl QuadStyle {
    #[inline]
    pub const fn solid(color: Color) -> Self {
        Self::gradient(color, color)
    }

    /// Two-stop vertical glass/surface gradient from `color_top` to `color_bottom`.
    #[inline]
    pub const fn gradient(color_top: Color, color_bottom: Color) -> Self {
        Self {
            color_top,
            color_bottom,
            radius: 0.0,
            border_color: Color::TRANSPARENT,
            border_width: 0.0,
            emissive: 0.0,
            hatch_period: 0.0,
        }
    }

    /// Single-quad continuous analytical radial glow (`C²` falloff + IGN dither, zero Mach bands).
    #[inline]
    pub const fn radial_glow(color: Color, radius: f32, emissive: f32) -> Self {
        Self {
            color_top: color,
            color_bottom: color,
            radius,
            border_color: Color::TRANSPARENT,
            border_width: 0.0,
            emissive,
            hatch_period: RADIAL_GLOW_MODE_SENTINEL,
        }
    }

    #[inline]
    pub const fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    #[inline]
    pub const fn with_border(mut self, color: Color, width: f32) -> Self {
        self.border_color = color;
        self.border_width = width;
        self
    }

    #[inline]
    pub const fn with_emissive(mut self, emissive: f32) -> Self {
        self.emissive = emissive;
        self
    }

    #[inline]
    pub const fn with_hatch(mut self, hatch_period: f32) -> Self {
        self.hatch_period = hatch_period;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        w: 0.0,
        h: 0.0,
    };

    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub const fn expand(self, delta: f32) -> Self {
        Self {
            x: self.x - delta,
            y: self.y - delta,
            w: self.w + delta * 2.0,
            h: self.h + delta * 2.0,
        }
    }

    #[inline]
    pub const fn center(self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y + self.h * 0.5]
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn is_empty(self) -> bool {
        !self.x.is_finite()
            || !self.y.is_finite()
            || !self.w.is_finite()
            || !self.h.is_finite()
            || self.w <= RECT_EMPTY_EPS_PX
            || self.h <= RECT_EMPTY_EPS_PX
    }

    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - dx * 2.0).max(0.0),
            h: (self.h - dy * 2.0).max(0.0),
        }
    }

    pub fn split_top(self, height: f32) -> (Self, Self) {
        let h = height.clamp(0.0, self.h);
        (
            Self::new(self.x, self.y, self.w, h),
            Self::new(self.x, self.y + h, self.w, (self.h - h).max(0.0)),
        )
    }

    pub fn split_bottom(self, height: f32) -> (Self, Self) {
        let h = height.clamp(0.0, self.h);
        let top_h = (self.h - h).max(0.0);
        (
            Self::new(self.x, self.y, self.w, top_h),
            Self::new(self.x, self.y + top_h, self.w, h),
        )
    }

    pub fn split_left(self, width: f32) -> (Self, Self) {
        let w = width.clamp(0.0, self.w);
        (
            Self::new(self.x, self.y, w, self.h),
            Self::new(self.x + w, self.y, (self.w - w).max(0.0), self.h),
        )
    }

    pub fn split_right(self, width: f32) -> (Self, Self) {
        let w = width.clamp(0.0, self.w);
        let left_w = (self.w - w).max(0.0);
        (
            Self::new(self.x, self.y, left_w, self.h),
            Self::new(self.x + left_w, self.y, w, self.h),
        )
    }

    pub fn intersect(self, other: Self) -> Self {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        Self::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }

    pub fn scale(self, factor: f32) -> Self {
        Self::new(
            self.x * factor,
            self.y * factor,
            self.w * factor,
            self.h * factor,
        )
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct QuadInstance {
    pub rect: [f32; 4],
    pub color_top: [f32; 4],
    pub color_bottom: [f32; 4],
    pub border_color: [f32; 4],
    /// `[radius_px, border_width_px, emissive_weight, hatch_period_px]`
    pub params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct CurveVertex {
    pub pos: [f32; 2],
    /// Signed perpendicular offset in `[-1.0, 1.0]` for line AA, or `0.0` for fill triangles.
    pub edge: f32,
    /// Half stroke width in pixels (`<= 0.0` signals a solid/gradient area fill vertex).
    pub half_width: f32,
    pub color: [f32; 4],
    pub emissive: f32,
    pub _pad: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// Recorded logical text run metadata retained alongside Slug GPU glyphs for scene inspection.
#[derive(Clone, Debug)]
pub struct TextRun {
    pub rect: Rect,
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub color: Color,
    pub align: TextAlign,
    pub clip: Rect,
}

/// 64-byte (16-byte aligned) instanced Slug vector glyph or micro-icon in physical pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GlyphInstance {
    /// Baseline-left origin in physical pixels.
    pub origin: [f32; 2],
    /// Screen-space vector for +1.0 em X: `[px_per_em * cos(theta), px_per_em * sin(theta)]`.
    pub axis_x: [f32; 2],
    /// Screen-space vector for +1.0 em Y (up): `[px_per_em * sin(theta), -px_per_em * cos(theta)]`.
    pub axis_y: [f32; 2],
    /// Tight outline bounds `[min_x, min_y, max_x, max_y]` in Y-up em-space.
    pub em_rect: [f32; 4],
    /// Linear RGBA color (`Color::to_linear()`).
    pub color: [f32; 4],
    /// Packed `(band_offset & 0x0FFF_FFFF) | ((band_count & 0xF) << 28)` in `slug_bands`.
    pub band_packed: u32,
    /// Selective bloom weight (`0.0` = crisp UI text, `> 0.0` = glowing header/badge).
    pub emissive: f32,
}

impl GlyphInstance {
    /// Pack `(band_offset, band_count)` into a single `u32` word (28-bit offset + 4-bit count).
    #[inline]
    pub const fn pack_band_loc(band_offset: u32, band_count: u32) -> u32 {
        (band_offset & BAND_LOC_OFFSET_MASK)
            | ((band_count & BAND_LOC_COUNT_MASK) << BAND_LOC_COUNT_SHIFT)
    }

    #[inline]
    pub const fn band_offset(self) -> u32 {
        self.band_packed & BAND_LOC_OFFSET_MASK
    }

    #[inline]
    pub const fn band_count(self) -> u32 {
        self.band_packed >> BAND_LOC_COUNT_SHIFT
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawBatch {
    pub clip: Rect,
    pub start: u32,
    pub count: u32,
}

/// Ordered GPU draw command preserving exact painter's order across quads, curves, and Slug glyphs
/// while coalescing adjacent same-kind, same-clip batches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrawCmd {
    Quads(DrawBatch),
    Curves(DrawBatch),
    Glyphs(DrawBatch),
}

#[derive(Default)]
pub struct DisplayLayer {
    pub quads: Vec<QuadInstance>,
    pub curve_vertices: Vec<CurveVertex>,
    pub glyphs: Vec<GlyphInstance>,
    pub commands: Vec<DrawCmd>,
    pub texts: Vec<TextRun>,
    pub emissive_count: u32,
}

impl DisplayLayer {
    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
            && self.curve_vertices.is_empty()
            && self.glyphs.is_empty()
            && self.texts.is_empty()
    }

    /// Clear all geometry, glyphs, and recorded text runs while retaining allocated `Vec` capacities.
    pub fn clear(&mut self) {
        self.quads.clear();
        self.curve_vertices.clear();
        self.glyphs.clear();
        self.commands.clear();
        self.texts.clear();
        self.emissive_count = 0;
    }

    fn push_quad_cmd(&mut self, clip: Rect, start: u32) {
        if let Some(DrawCmd::Quads(last)) = self.commands.last_mut() {
            if last.clip == clip && last.start + last.count == start {
                last.count += 1;
                return;
            }
        }
        self.commands.push(DrawCmd::Quads(DrawBatch {
            clip,
            start,
            count: 1,
        }));
    }

    fn push_curve_cmd(&mut self, clip: Rect, start: u32, count: u32) {
        if count == 0 {
            return;
        }
        if let Some(DrawCmd::Curves(last)) = self.commands.last_mut() {
            if last.clip == clip && last.start + last.count == start {
                last.count += count;
                return;
            }
        }
        self.commands
            .push(DrawCmd::Curves(DrawBatch { clip, start, count }));
    }

    fn push_glyph_cmd(&mut self, clip: Rect, start: u32, count: u32) {
        if count == 0 {
            return;
        }
        if let Some(DrawCmd::Glyphs(last)) = self.commands.last_mut() {
            if last.clip == clip && last.start + last.count == start {
                last.count += count;
                return;
            }
        }
        self.commands
            .push(DrawCmd::Glyphs(DrawBatch { clip, start, count }));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveLayer {
    Base,
    BaseFloat,
    Overlay,
}

impl ActiveLayer {
    #[inline]
    const fn hit_layer(self) -> HitLayer {
        match self {
            ActiveLayer::Base => HitLayer::Base,
            ActiveLayer::BaseFloat => HitLayer::BaseFloat,
            ActiveLayer::Overlay => HitLayer::Overlay,
        }
    }
}

/// Transform from a lens's logical layout space to the viewport. The device
/// pixel ratio only applies after this transform, never to pointer coordinates.
#[derive(Clone, Copy, Debug)]
struct LensGeometry {
    scale: f32,
}

impl LensGeometry {
    const VIEWPORT: Self = Self { scale: 1.0 };

    fn hit(self, shape: HitShape) -> HitShape {
        let s = self.scale;
        if s == 1.0 {
            return shape;
        }
        let point = |[x, y]: [f32; 2]| [x * s, y * s];
        match shape {
            HitShape::Rect(rect) => HitShape::Rect(rect.scale(s)),
            HitShape::Control { hit, face, framed } => HitShape::Control {
                hit: hit.scale(s),
                face: face.scale(s),
                framed,
            },
            HitShape::Circle { center, radius } => HitShape::Circle {
                center: point(center),
                radius: radius * s,
            },
            HitShape::AnnulusArc {
                center,
                inner_r,
                outer_r,
                start_rad,
                sweep_rad,
            } => HitShape::AnnulusArc {
                center: point(center),
                inner_r: inner_r * s,
                outer_r: outer_r * s,
                start_rad,
                sweep_rad,
            },
            HitShape::QuadBezier {
                p0,
                p1,
                p2,
                half_tol,
            } => HitShape::QuadBezier {
                p0: point(p0),
                p1: point(p1),
                p2: point(p2),
                half_tol: half_tol * s,
            },
            HitShape::CubicBezier {
                p0,
                p1,
                p2,
                p3,
                half_tol,
            } => HitShape::CubicBezier {
                p0: point(p0),
                p1: point(p1),
                p2: point(p2),
                p3: point(p3),
                half_tol: half_tol * s,
            },
        }
    }
}

/// Ordered GPU display list built cleanly each frame in logical coordinates and
/// scaled seamlessly to physical pixels at recording time. Split into three strict
/// painter-ordered layers with unified single-pass `Quads | Curves | Glyphs` interleaving:
/// 1. `base`: decks, chrome bars, meters, curves, and base typography/icons (selective bloom)
/// 2. `base_float`: floating pills, callouts, and active tooltips rendered strictly above `base`
/// 3. `overlay`: modal scrims, HUDs, browsers, settings, and dialogs rendered strictly on top
pub struct DisplayList {
    pub scale: f32,
    pub viewport: Rect,
    /// True while rendering a single maximized BSP tile so deck frames reserve space for the
    /// clickable `[MAXIMIZED]` restore indicator pill in tile headers.
    pub tile_zoomed: bool,
    font_family: FontFamily,
    geometry: LensGeometry,
    clip_stack: Vec<Rect>,
    active_layer: ActiveLayer,
    polyline_scratch: Vec<(f32, f32)>,
    glyph_scratch: Vec<CompiledGlyph>,
    first_missing_glyph: Option<(char, String)>,
    pub hits: HitMap,
    pub base: DisplayLayer,
    pub base_float: DisplayLayer,
    pub overlay: DisplayLayer,
}

impl DisplayList {
    pub fn new(logical_width: f32, logical_height: f32, scale: f32) -> Self {
        let viewport = Rect::new(0.0, 0.0, logical_width, logical_height);
        let mut hits = HitMap::with_capacity(INITIAL_HIT_MAP_CAP);
        hits.set_viewport(viewport);
        Self {
            scale: scale.max(1.0),
            viewport,
            tile_zoomed: false,
            font_family: FontFamily::default(),
            geometry: LensGeometry::VIEWPORT,
            clip_stack: vec![viewport],
            active_layer: ActiveLayer::Base,
            polyline_scratch: Vec::with_capacity(INITIAL_POLYLINE_SCRATCH_CAP),
            glyph_scratch: Vec::with_capacity(INITIAL_GLYPH_SCRATCH_CAP),
            first_missing_glyph: None,
            hits,
            base: DisplayLayer {
                quads: Vec::with_capacity(INITIAL_BASE_QUADS_CAP),
                curve_vertices: Vec::with_capacity(INITIAL_BASE_CURVE_VERTS_CAP),
                glyphs: Vec::with_capacity(INITIAL_BASE_GLYPHS_CAP),
                commands: Vec::with_capacity(INITIAL_BASE_COMMANDS_CAP),
                texts: Vec::with_capacity(INITIAL_BASE_TEXTS_CAP),
                emissive_count: 0,
            },
            base_float: DisplayLayer::default(),
            overlay: DisplayLayer::default(),
        }
    }

    /// Select the active monospace [`FontFamily`] for subsequent `text` and `text_transformed` calls.
    #[inline]
    pub fn set_font_family(&mut self, family: FontFamily) {
        self.font_family = family;
    }

    /// Currently active monospace [`FontFamily`] recorded on this display list.
    #[inline]
    pub const fn font_family(&self) -> FontFamily {
        self.font_family
    }

    /// Clear all recorded commands, geometry, glyphs, text runs, and hit entries while preserving capacities.
    pub fn clear(&mut self) {
        self.tile_zoomed = false;
        self.active_layer = ActiveLayer::Base;
        self.clip_stack.clear();
        self.clip_stack.push(self.viewport);
        self.polyline_scratch.clear();
        self.glyph_scratch.clear();
        self.first_missing_glyph = None;
        self.hits.clear();
        self.base.clear();
        self.base_float.clear();
        self.overlay.clear();
    }

    /// Reset viewport dimensions and scale for a new frame while retaining all `Vec` capacities.
    pub fn reset(&mut self, logical_width: f32, logical_height: f32, scale: f32) {
        self.scale = scale.max(1.0);
        self.viewport = Rect::new(0.0, 0.0, logical_width, logical_height);
        self.hits.set_viewport(self.viewport);
        self.clear();
    }

    /// Borrow the co-emitted immediate-mode [`HitMap`] recorded for this frame.
    #[inline]
    pub fn hits(&self) -> &HitMap {
        &self.hits
    }

    /// Active [`HitLayer`] corresponding to the current painter's-order recording layer.
    #[inline]
    pub const fn current_hit_layer(&self) -> HitLayer {
        self.active_layer.hit_layer()
    }

    /// Record a clip-aware, layer-aware interactive hit entry in logical viewport coordinates.
    #[inline]
    pub fn push_hit(&mut self, shape: HitShape, target: HitTarget) {
        let clip = self.current_clip();
        if clip.is_empty() {
            return;
        }
        let layer = self.current_hit_layer();
        self.hits.push(
            layer,
            self.geometry.hit(shape),
            clip.scale(self.geometry.scale),
            target,
        );
    }

    /// Record a rectangular interactive hit entry using the active layer and scissor clip.
    #[inline]
    pub fn push_hit_rect(&mut self, rect: Rect, target: HitTarget) {
        self.push_hit(HitShape::Rect(rect), target);
    }

    /// Record a circular interactive hit entry using the active layer and scissor clip.
    #[inline]
    pub fn push_hit_circle(&mut self, center: [f32; 2], radius: f32, target: HitTarget) {
        self.push_hit(HitShape::Circle { center, radius }, target);
    }

    /// Record a quadratic Bézier interactive hit entry using the active layer and scissor clip.
    #[inline]
    pub fn push_hit_quad(
        &mut self,
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        half_tol: f32,
        target: HitTarget,
    ) {
        self.push_hit(
            HitShape::QuadBezier {
                p0,
                p1,
                p2,
                half_tol,
            },
            target,
        );
    }

    /// Record a cubic Bézier interactive hit entry using the active layer and scissor clip.
    #[inline]
    pub fn push_hit_cubic(
        &mut self,
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        p3: [f32; 2],
        half_tol: f32,
        target: HitTarget,
    ) {
        self.push_hit(
            HitShape::CubicBezier {
                p0,
                p1,
                p2,
                p3,
                half_tol,
            },
            target,
        );
    }

    /// Query the topmost interactive hit entry at logical viewport coordinates `(x, y)`.
    #[inline]
    pub fn hit_test(&self, x: f32, y: f32) -> Option<&HitEntry> {
        self.hits.hit_test(x, y)
    }

    /// First character encountered during recording that was absent from the embedded font's `cmap`.
    #[inline]
    pub fn first_missing_glyph(&self) -> Option<(char, &str)> {
        self.first_missing_glyph
            .as_ref()
            .map(|(ch, s)| (*ch, s.as_str()))
    }

    /// Iterate over all recorded logical text runs across `base`, `base_float`, and `overlay`.
    pub fn text_runs(&self) -> impl Iterator<Item = &TextRun> {
        self.base
            .texts
            .iter()
            .chain(self.base_float.texts.iter())
            .chain(self.overlay.texts.iter())
    }

    /// Current scissor clip stack depth (`1` when only the root viewport clip is active).
    #[inline]
    pub fn clip_depth(&self) -> usize {
        self.clip_stack.len()
    }

    /// Transition recording from `base` into the `base_float` layer (rendered strictly above `base`
    /// and below `overlay`).
    pub fn begin_base_float(&mut self) {
        debug_assert_eq!(
            self.clip_depth(),
            1,
            "DisplayList::begin_base_float requires clip_depth() == 1, got {}",
            self.clip_depth()
        );
        debug_assert_ne!(
            self.active_layer,
            ActiveLayer::Overlay,
            "DisplayList::begin_base_float cannot be called after begin_overlay"
        );
        self.active_layer = ActiveLayer::BaseFloat;
        self.clip_stack.clear();
        self.clip_stack.push(self.viewport);
    }

    /// Transition recording into the modal `overlay` layer (rendered strictly above `base`
    /// and `base_float`).
    pub fn begin_overlay(&mut self) {
        debug_assert_eq!(
            self.clip_depth(),
            1,
            "DisplayList::begin_overlay requires clip_depth() == 1, got {}",
            self.clip_depth()
        );
        self.active_layer = ActiveLayer::Overlay;
        self.clip_stack.clear();
        self.clip_stack.push(self.viewport);
    }

    #[inline]
    fn layer_mut(&mut self) -> &mut DisplayLayer {
        select_layer_mut(
            self.active_layer,
            &mut self.base,
            &mut self.base_float,
            &mut self.overlay,
        )
    }

    #[inline]
    fn record_missing_glyph(&mut self, missing: Option<char>, source_text: &str) {
        if let Some(ch) = missing {
            if self.first_missing_glyph.is_none() {
                self.first_missing_glyph = Some((ch, source_text.to_owned()));
            }
        }
    }

    pub fn current_clip(&self) -> Rect {
        *self.clip_stack.last().unwrap_or(&self.viewport)
    }

    pub fn push_clip(&mut self, rect: Rect) {
        let clipped = self.current_clip().intersect(rect);
        self.clip_stack.push(clipped);
    }

    pub fn pop_clip(&mut self) {
        debug_assert!(
            self.clip_stack.len() > 1,
            "DisplayList::pop_clip called with empty user clip stack"
        );
        if self.clip_stack.len() > 1 {
            self.clip_stack.pop();
        }
    }

    /// Execute `f` with `rect` intersected against the current scissor clip, guaranteeing
    /// the clip is popped on return so scissor leaks are structurally impossible.
    pub fn with_clip<R>(&mut self, rect: Rect, f: impl FnOnce(&mut Self) -> R) -> R {
        self.push_clip(rect);
        let out = f(self);
        self.pop_clip();
        out
    }

    /// Lay out lens contents at their design size. Shrinking the layout bounds
    /// before measuring lets responsive controls reflow at the requested scale.
    /// The child theme is normalized so nested widgets scale exactly once.
    pub(crate) fn with_lens_geometry<R>(
        &mut self,
        bounds: Rect,
        theme: &Theme,
        paint: impl FnOnce(&mut Self, Rect, &Theme) -> R,
    ) -> R {
        let scale = theme.ui_scale();
        if scale == 1.0 {
            return self.with_clip(bounds, |dl| paint(dl, bounds, theme));
        }
        let previous = self.geometry;
        let metrics = global_slug_atlas().metrics_for(self.font_family, false);
        let design =
            theme.with_font_tokens(FontTokens::from_family(self.font_family, metrics, 1.0));
        let local_clip = self.current_clip().intersect(bounds).scale(scale.recip());
        self.geometry.scale *= scale;
        self.clip_stack.push(local_clip);
        let result = paint(self, bounds.scale(scale.recip()), &design);
        self.pop_clip();
        self.geometry = previous;
        result
    }

    /// Draw a solid or gradient rounded rectangle with optional border, hatch pattern, radial glow, and emissive weight.
    pub fn quad_full(&mut self, rect: Rect, style: QuadStyle) {
        if rect.is_empty() {
            return;
        }
        let clip = self.current_clip();
        if clip.is_empty() {
            return;
        }
        let s = self.scale * self.geometry.scale;
        let phys_clip = clip.scale(s);
        let border_scale = if style.border_width <= 1.0 {
            self.scale
        } else {
            s
        };
        let layer = self.layer_mut();
        let idx = layer.quads.len() as u32;
        if style.emissive > 0.0 {
            layer.emissive_count = layer.emissive_count.saturating_add(1);
        }
        let hatch_param = if style.hatch_period < 0.0 {
            style.hatch_period
        } else {
            style.hatch_period * s
        };
        layer.quads.push(QuadInstance {
            rect: [rect.x * s, rect.y * s, rect.w * s, rect.h * s],
            color_top: style.color_top.to_linear(),
            color_bottom: style.color_bottom.to_linear(),
            border_color: style.border_color.to_linear(),
            params: [
                style.radius * s,
                style.border_width * border_scale,
                style.emissive,
                hatch_param,
            ],
        });
        layer.push_quad_cmd(phys_clip, idx);
    }

    #[inline]
    pub fn quad(&mut self, rect: Rect, style: QuadStyle) {
        self.quad_full(rect, style);
    }

    pub fn fill(&mut self, rect: Rect, color: Color) {
        self.quad_full(rect, QuadStyle::solid(color));
    }

    pub fn rounded(&mut self, rect: Rect, color: Color, radius: f32) {
        self.quad_full(rect, QuadStyle::solid(color).with_radius(radius));
    }

    pub fn rounded_glow(&mut self, rect: Rect, color: Color, radius: f32, emissive: f32) {
        self.quad_full(
            rect,
            QuadStyle::solid(color)
                .with_radius(radius)
                .with_emissive(emissive),
        );
    }

    pub fn panel(
        &mut self,
        rect: Rect,
        fill: Color,
        border: Color,
        radius: f32,
        border_width: f32,
        emissive: f32,
    ) {
        self.quad_full(
            rect,
            QuadStyle::solid(fill)
                .with_radius(radius)
                .with_border(border, border_width)
                .with_emissive(emissive),
        );
    }

    pub fn hatched_band(
        &mut self,
        rect: Rect,
        color: Color,
        border: Color,
        radius: f32,
        hatch_period: f32,
        emissive: f32,
    ) {
        self.quad_full(
            rect,
            QuadStyle::solid(color)
                .with_radius(radius)
                .with_border(border, 1.0)
                .with_emissive(emissive)
                .with_hatch(hatch_period),
        );
    }

    pub fn gradient_v(
        &mut self,
        rect: Rect,
        top: Color,
        bottom: Color,
        radius: f32,
        emissive: f32,
    ) {
        self.quad_full(
            rect,
            QuadStyle::gradient(top, bottom)
                .with_radius(radius)
                .with_emissive(emissive),
        );
    }

    /// Zero-allocation polyline wrapper accepting `[f32; 2]` point slices directly into
    /// `self.polyline_scratch`.
    pub fn stroke_pts(&mut self, pts: &[[f32; 2]], width: f32, color: Color, emissive: f32) {
        if pts.len() < 2 {
            return;
        }
        self.polyline_iter(
            pts.iter().map(|&[x, y]| (x, y)),
            width,
            color,
            emissive,
            None,
        );
    }

    /// Draw an antialiased GPU polyline with bevel/miter vertex joins and optional
    /// translucent gradient fill to `baseline_y`.
    pub fn polyline(
        &mut self,
        points: &[(f32, f32)],
        width: f32,
        color: Color,
        emissive: f32,
        fill_to_y: Option<(f32, f32)>,
    ) {
        if points.len() < 2 {
            return;
        }
        self.polyline_iter(points.iter().copied(), width, color, emissive, fill_to_y);
    }

    /// Stream an arbitrary iterator of `(x, y)` points directly into the reusable polyline scratch buffer
    /// without allocating an intermediate `Vec<(f32, f32)>`.
    pub fn polyline_iter(
        &mut self,
        points: impl IntoIterator<Item = (f32, f32)>,
        width: f32,
        color: Color,
        emissive: f32,
        fill_to_y: Option<(f32, f32)>,
    ) {
        if !width.is_finite() || width <= 0.0 {
            return;
        }
        let clip = self.current_clip();
        if clip.is_empty() {
            return;
        }
        let s = self.scale * self.geometry.scale;
        let phys_clip = clip.scale(s);

        // Filter non-finite and consecutive near-duplicate points into reusable physical-pixel scratch buffer.
        self.polyline_scratch.clear();
        for (x, y) in points {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let p = (x * s, y * s);
            if let Some(&(lx, ly)) = self.polyline_scratch.last() {
                let dx = p.0 - lx;
                let dy = p.1 - ly;
                if dx * dx + dy * dy < POLYLINE_DEDUP_DIST_SQ_PX {
                    continue;
                }
            }
            self.polyline_scratch.push(p);
        }
        if self.polyline_scratch.len() < 2 {
            return;
        }

        let pts = self.polyline_scratch.as_slice();
        let layer = select_layer_mut(
            self.active_layer,
            &mut self.base,
            &mut self.base_float,
            &mut self.overlay,
        );
        let start = layer.curve_vertices.len() as u32;
        let linear = color.to_linear();
        let safe_emissive = if emissive.is_finite() {
            emissive.max(0.0)
        } else {
            0.0
        };

        // Optional translucent gradient fill under/to the baseline first.
        if let Some((base_y, fill_alpha)) =
            fill_to_y.filter(|(by, a)| by.is_finite() && a.is_finite())
        {
            let top_col = color.to_linear_with_alpha(fill_alpha);
            let bot_col = color.to_linear_with_alpha(POLYLINE_FILL_BOTTOM_ALPHA);
            let by = base_y * s;
            for seg in pts.windows(2) {
                let (x0, y0) = seg[0];
                let (x1, y1) = seg[1];
                let v0 = CurveVertex {
                    pos: [x0, y0],
                    edge: 0.0,
                    half_width: 0.0,
                    color: top_col,
                    emissive: safe_emissive * POLYLINE_FILL_EMISSIVE_SCALE,
                    _pad: [0.0; 3],
                };
                let v1 = CurveVertex {
                    pos: [x1, y1],
                    edge: 0.0,
                    half_width: 0.0,
                    color: top_col,
                    emissive: safe_emissive * POLYLINE_FILL_EMISSIVE_SCALE,
                    _pad: [0.0; 3],
                };
                let b0 = CurveVertex {
                    pos: [x0, by],
                    edge: 0.0,
                    half_width: 0.0,
                    color: bot_col,
                    emissive: 0.0,
                    _pad: [0.0; 3],
                };
                let b1 = CurveVertex {
                    pos: [x1, by],
                    edge: 0.0,
                    half_width: 0.0,
                    color: bot_col,
                    emissive: 0.0,
                    _pad: [0.0; 3],
                };
                layer
                    .curve_vertices
                    .extend_from_slice(&[v0, v1, b0, v1, b1, b0]);
            }
        }

        // Antialiased thick stroke quads with 1px AA feather and bowtie-safe miter/bevel joins.
        let stroke_scale = if width <= 1.0 { self.scale } else { s };
        let half_w = (width * stroke_scale * 0.5).max(POLYLINE_MIN_HALF_WIDTH_PX);
        let pad_w = half_w + POLYLINE_AA_FEATHER_PX;
        let edge_scale = pad_w / half_w;
        let seg_count = pts.len() - 1;

        let make_vert = |pos: [f32; 2], edge: f32| CurveVertex {
            pos,
            edge,
            half_width: half_w,
            color: linear,
            emissive: safe_emissive,
            _pad: [0.0; 3],
        };

        let mut prev_frame: Option<SegFrame> = None;
        let mut curr_frame = seg_frame(pts[0], pts[1]);

        for i in 0..seg_count {
            let p0 = pts[i];
            let p1 = pts[i + 1];
            let next_frame = if i + 1 < seg_count {
                Some(seg_frame(pts[i + 1], pts[i + 2]))
            } else {
                None
            };

            let start_off = if let Some(prev) = prev_frame {
                if let Some(m) = compute_miter(prev, curr_frame, pad_w) {
                    m
                } else {
                    let dot = prev.tangent.0 * curr_frame.tangent.0
                        + prev.tangent.1 * curr_frame.tangent.1;
                    let cross = prev.tangent.0 * curr_frame.tangent.1
                        - prev.tangent.1 * curr_frame.tangent.0;
                    let vc = make_vert([p0.0, p0.1], 0.0);
                    if dot < POLYLINE_HAIRPIN_DOT_THRESHOLD {
                        let tip = [p0.0 + prev.tangent.0 * pad_w, p0.1 + prev.tangent.1 * pad_w];
                        let vl = make_vert(
                            [p0.0 + prev.normal.0 * pad_w, p0.1 + prev.normal.1 * pad_w],
                            edge_scale,
                        );
                        let vr = make_vert(
                            [p0.0 - prev.normal.0 * pad_w, p0.1 - prev.normal.1 * pad_w],
                            -edge_scale,
                        );
                        let vtl = make_vert(tip, edge_scale);
                        let vtr = make_vert(tip, -edge_scale);
                        layer
                            .curve_vertices
                            .extend_from_slice(&[vc, vl, vtl, vc, vtr, vr]);
                    } else if cross.abs() > POLYLINE_BEVEL_CROSS_EPS {
                        let outer_sign = if cross > 0.0 { -1.0 } else { 1.0 };
                        let edge = outer_sign * edge_scale;
                        let va = make_vert(
                            [
                                p0.0 + outer_sign * prev.normal.0 * pad_w,
                                p0.1 + outer_sign * prev.normal.1 * pad_w,
                            ],
                            edge,
                        );
                        let vb = make_vert(
                            [
                                p0.0 + outer_sign * curr_frame.normal.0 * pad_w,
                                p0.1 + outer_sign * curr_frame.normal.1 * pad_w,
                            ],
                            edge,
                        );
                        layer.curve_vertices.extend_from_slice(&[vc, va, vb]);
                    }
                    (curr_frame.normal.0 * pad_w, curr_frame.normal.1 * pad_w)
                }
            } else {
                (curr_frame.normal.0 * pad_w, curr_frame.normal.1 * pad_w)
            };

            let end_off = if let Some(next) = next_frame {
                compute_miter(curr_frame, next, pad_w)
                    .unwrap_or((curr_frame.normal.0 * pad_w, curr_frame.normal.1 * pad_w))
            } else {
                (curr_frame.normal.0 * pad_w, curr_frame.normal.1 * pad_w)
            };

            let a = make_vert([p0.0 + start_off.0, p0.1 + start_off.1], edge_scale);
            let b = make_vert([p0.0 - start_off.0, p0.1 - start_off.1], -edge_scale);
            let c = make_vert([p1.0 + end_off.0, p1.1 + end_off.1], edge_scale);
            let d = make_vert([p1.0 - end_off.0, p1.1 - end_off.1], -edge_scale);
            layer.curve_vertices.extend_from_slice(&[a, b, c, b, d, c]);

            prev_frame = Some(curr_frame);
            if let Some(nf) = next_frame {
                curr_frame = nf;
            }
        }

        let count = layer.curve_vertices.len() as u32 - start;
        if count == 0 {
            return;
        }
        if safe_emissive > 0.0 {
            layer.emissive_count = layer.emissive_count.saturating_add(1);
        }
        layer.push_curve_cmd(phys_clip, start, count);
    }

    /// Draw a filled symmetric peak envelope (used by Sampler & Sample Browser waveforms).
    #[inline]
    pub fn peak_envelope(&mut self, rect: Rect, peaks: &[(f32, f32)], color: Color, emissive: f32) {
        self.peak_envelope_scaled(rect, peaks, 1.0, color, emissive);
    }

    /// Draw a filled `(lo, hi)` peak envelope scaled vertically by `gain` without intermediate heap buffers.
    pub fn peak_envelope_scaled(
        &mut self,
        rect: Rect,
        peaks: &[(f32, f32)],
        gain: f32,
        color: Color,
        emissive: f32,
    ) {
        let safe_gain = if gain.is_finite() { gain.max(0.0) } else { 1.0 };
        self.emit_envelope_bands(rect, peaks.len(), color, emissive, |idx| {
            let (lo, hi) = peaks[idx];
            (lo * safe_gain, hi * safe_gain)
        });
    }

    /// Draw a filled symmetric `[-a, +a]` amplitude envelope (e.g. RMS core) scaled by `gain`
    /// without allocating intermediate `(f32, f32)` pairs.
    pub fn symmetric_envelope_scaled(
        &mut self,
        rect: Rect,
        amplitudes: &[f32],
        gain: f32,
        color: Color,
        emissive: f32,
    ) {
        let safe_gain = if gain.is_finite() { gain.max(0.0) } else { 1.0 };
        self.emit_envelope_bands(rect, amplitudes.len(), color, emissive, |idx| {
            let r = amplitudes[idx];
            let a = if r.is_finite() {
                (r * safe_gain).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (-a, a)
        });
    }

    fn emit_envelope_bands(
        &mut self,
        rect: Rect,
        n: usize,
        color: Color,
        emissive: f32,
        sample_pair: impl Fn(usize) -> (f32, f32),
    ) {
        if n == 0 || rect.is_empty() {
            return;
        }
        let clip = self.current_clip();
        if clip.is_empty() {
            return;
        }
        let s = self.scale * self.geometry.scale;
        let phys_clip = clip.scale(s);
        let layer = self.layer_mut();
        let start = layer.curve_vertices.len() as u32;
        let col_top = color.to_linear_scaled_alpha(PEAK_TOP_ALPHA);
        let col_mid = color.to_linear_scaled_alpha(PEAK_MID_ALPHA);
        let mid_y = (rect.y + rect.h * 0.5) * s;
        let half_h = rect.h * PEAK_HALF_HEIGHT_RATIO * s;
        let safe_emissive = if emissive.is_finite() {
            emissive.max(0.0)
        } else {
            0.0
        };
        let clamp_amp = |v: f32| {
            if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        };
        let emit_band = |verts: &mut Vec<CurveVertex>,
                         x0: f32,
                         x1: f32,
                         (lo0, hi0): (f32, f32),
                         (lo1, hi1): (f32, f32)| {
            let yt0 = mid_y - clamp_amp(hi0) * half_h;
            let yb0 = mid_y - clamp_amp(lo0) * half_h;
            let yt1 = mid_y - clamp_amp(hi1) * half_h;
            let yb1 = mid_y - clamp_amp(lo1) * half_h;
            let v_t0 = CurveVertex {
                pos: [x0, yt0],
                edge: 0.0,
                half_width: 0.0,
                color: col_top,
                emissive: safe_emissive,
                _pad: [0.0; 3],
            };
            let v_t1 = CurveVertex {
                pos: [x1, yt1],
                edge: 0.0,
                half_width: 0.0,
                color: col_top,
                emissive: safe_emissive,
                _pad: [0.0; 3],
            };
            let v_b0 = CurveVertex {
                pos: [x0, yb0],
                edge: 0.0,
                half_width: 0.0,
                color: col_mid,
                emissive: safe_emissive * PEAK_MID_EMISSIVE_SCALE,
                _pad: [0.0; 3],
            };
            let v_b1 = CurveVertex {
                pos: [x1, yb1],
                edge: 0.0,
                half_width: 0.0,
                color: col_mid,
                emissive: safe_emissive * PEAK_MID_EMISSIVE_SCALE,
                _pad: [0.0; 3],
            };
            verts.extend_from_slice(&[v_t0, v_t1, v_b0, v_t1, v_b1, v_b0]);
        };

        if n == 1 {
            let p0 = sample_pair(0);
            emit_band(
                &mut layer.curve_vertices,
                rect.x * s,
                rect.right() * s,
                p0,
                p0,
            );
        } else {
            let denom = (n - 1) as f32;
            let mut prev = sample_pair(0);
            for i in 0..(n - 1) {
                let next = sample_pair(i + 1);
                let x0 = (rect.x + rect.w * (i as f32 / denom)) * s;
                let x1 = (rect.x + rect.w * ((i + 1) as f32 / denom)) * s;
                emit_band(&mut layer.curve_vertices, x0, x1, prev, next);
                prev = next;
            }
        }
        let count = layer.curve_vertices.len() as u32 - start;
        if count == 0 {
            return;
        }
        if safe_emissive > 0.0 {
            layer.emissive_count = layer.emissive_count.saturating_add(1);
        }
        layer.push_curve_cmd(phys_clip, start, count);
    }

    /// Emit axis-aligned Slug vector text inside `rect`, optically vertically centered for
    /// single-line labels and cleanly word-wrapped when multi-line space is available.
    /// Snaps physical baseline Y to integer pixels for razor-sharp `1x` stems.
    pub fn text(
        &mut self,
        rect: Rect,
        text: impl Into<String>,
        size: f32,
        bold: bool,
        color: Color,
        align: TextAlign,
    ) {
        if rect.is_empty() || !size.is_finite() || size <= MIN_TEXT_SIZE_PX {
            return;
        }
        let text = text.into();
        if text.is_empty() {
            return;
        }
        let atlas = global_slug_atlas();
        let family = self.font_family;
        let metrics = *atlas.metrics_for(family, bold);
        let line_h = metrics.line_height_px(size);
        let char_adv = size * metrics.advance_em;
        let single_line_w = text.chars().count() as f32 * char_adv;
        let allow_wrap = text.contains('\n')
            || (single_line_w > rect.w + WRAP_WIDTH_SLOP_PX
                && rect.h >= line_h * WRAP_MIN_LINES_HEIGHT_RATIO);

        // Keep horizontal clipping tight to `rect` while giving single-line pill/badge labels
        // vertical ascender/descender clearance bounded strictly by `self.current_clip()`.
        let ink_pad_y = if allow_wrap || rect.h >= line_h {
            0.0
        } else {
            ((line_h - rect.h) * 0.5 + 0.5).min(4.0)
        };
        let text_clip_box = Rect::new(rect.x, rect.y - ink_pad_y, rect.w, rect.h + ink_pad_y * 2.0);
        let clip = self.current_clip().intersect(text_clip_box);
        if clip.is_empty() {
            return;
        }

        let (max_cols, max_lines, line_count) = if allow_wrap {
            let max_lines = (rect.h / line_h).floor().max(1.0) as usize;
            let max_cols = ((rect.w / char_adv.max(1.0)).floor() as usize).max(1);
            let line_count = count_wrapped_mono_lines(&text, max_cols, max_lines).max(1);
            (max_cols, max_lines, line_count)
        } else {
            (0, 1, 1)
        };

        let s = self.scale * self.geometry.scale;
        let px_per_em = size * s;
        let phys_clip = clip.scale(s);
        let linear = color.to_linear();
        let axis_x = [px_per_em, 0.0];
        let axis_y = [0.0, -px_per_em];

        let first_baseline_y = if line_count == 1 {
            rect.y + rect.h * 0.5 + metrics.optical_baseline_offset_px(size)
        } else {
            rect.y + size * metrics.ascent_em
        };

        let mut missing_hit: Option<char> = None;
        let glyph_scratch = &mut self.glyph_scratch;
        let layer = select_layer_mut(
            self.active_layer,
            &mut self.base,
            &mut self.base_float,
            &mut self.overlay,
        );
        let start = layer.glyphs.len() as u32;

        let mut emit_line = |line_idx: usize, line: &str| {
            let baseline_y_phys = ((first_baseline_y + line_idx as f32 * line_h) * s).round();
            let (line_adv_em, line_missing) =
                resolve_text_glyphs_into(atlas, family, line, bold, &metrics, glyph_scratch);
            if missing_hit.is_none() {
                missing_hit = line_missing;
            }
            let line_w_logical = line_adv_em * size;
            let start_x_logical = match align {
                TextAlign::Left => rect.x,
                TextAlign::Center => rect.x + (rect.w - line_w_logical) * 0.5,
                TextAlign::Right => rect.right() - line_w_logical,
            };
            let mut cursor_x_phys = start_x_logical * s;

            for &g in glyph_scratch.iter() {
                if g.has_outline() {
                    layer.glyphs.push(GlyphInstance {
                        origin: [cursor_x_phys, baseline_y_phys],
                        axis_x,
                        axis_y,
                        em_rect: g.em_rect,
                        color: linear,
                        band_packed: GlyphInstance::pack_band_loc(g.band_offset, g.band_count),
                        emissive: 0.0,
                    });
                }
                cursor_x_phys += g.advance_em * px_per_em;
            }
        };

        if allow_wrap {
            let mut line_idx = 0_usize;
            for_each_wrapped_mono_line(&text, max_cols, max_lines, |line| {
                emit_line(line_idx, line);
                line_idx += 1;
            });
        } else {
            emit_line(0, &text);
        }

        let count = layer.glyphs.len() as u32 - start;
        if count > 0 {
            layer.push_glyph_cmd(phys_clip, start, count);
        }
        let missing_src = missing_hit.map(|ch| (ch, text.clone()));
        let layout_scale = self.geometry.scale;
        layer.texts.push(TextRun {
            rect: rect.scale(layout_scale),
            text,
            size: size * layout_scale,
            bold,
            color,
            align,
            clip: clip.scale(layout_scale),
        });
        if let Some((ch, src)) = missing_src {
            self.record_missing_glyph(Some(ch), &src);
        }
    }

    /// Emit arbitrarily rotated and/or emissive Slug vector text anchored at logical `anchor`.
    #[allow(clippy::too_many_arguments)]
    pub fn text_transformed(
        &mut self,
        anchor: [f32; 2],
        text: impl Into<String>,
        size: f32,
        bold: bool,
        color: Color,
        align: TextAlign,
        angle_rad: f32,
        emissive: f32,
    ) {
        if !size.is_finite()
            || size <= MIN_TEXT_SIZE_PX
            || !anchor[0].is_finite()
            || !anchor[1].is_finite()
        {
            return;
        }
        let clip = self.current_clip();
        if clip.is_empty() {
            return;
        }
        let text = text.into();
        if text.is_empty() {
            return;
        }
        let atlas = global_slug_atlas();
        let family = self.font_family;
        let metrics = *atlas.metrics_for(family, bold);
        let safe_angle = if angle_rad.is_finite() {
            angle_rad
        } else {
            0.0
        };
        let safe_emissive = if emissive.is_finite() {
            emissive.max(0.0)
        } else {
            0.0
        };

        let s = self.scale * self.geometry.scale;
        let px_per_em = size * s;
        let cos_a = safe_angle.cos();
        let sin_a = safe_angle.sin();
        let axis_x = [px_per_em * cos_a, px_per_em * sin_a];
        let axis_y = [px_per_em * sin_a, -px_per_em * cos_a];

        let (total_adv_em, missing_hit) = resolve_text_glyphs_into(
            atlas,
            family,
            &text,
            bold,
            &metrics,
            &mut self.glyph_scratch,
        );

        let align_em = match align {
            TextAlign::Left => 0.0,
            TextAlign::Center => -0.5 * total_adv_em,
            TextAlign::Right => -total_adv_em,
        };
        let cap_center_em = -0.5 * metrics.cap_height_em;

        let mut base_x = anchor[0] * s + axis_x[0] * align_em + axis_y[0] * cap_center_em;
        let mut base_y = anchor[1] * s + axis_x[1] * align_em + axis_y[1] * cap_center_em;
        if safe_angle.abs() < AXIS_ALIGNED_ANGLE_EPS {
            base_y = base_y.round();
        }

        let phys_clip = clip.scale(s);
        let linear = color.to_linear();
        let approx_w = total_adv_em * size;
        let approx_h = metrics.line_height_px(size);
        let approx_x = match align {
            TextAlign::Left => anchor[0],
            TextAlign::Center => anchor[0] - approx_w * 0.5,
            TextAlign::Right => anchor[0] - approx_w,
        };
        let approx_rect = Rect::new(approx_x, anchor[1] - approx_h * 0.5, approx_w, approx_h);

        let glyph_scratch = &self.glyph_scratch;
        let layer = select_layer_mut(
            self.active_layer,
            &mut self.base,
            &mut self.base_float,
            &mut self.overlay,
        );
        let start = layer.glyphs.len() as u32;

        for &g in glyph_scratch {
            if g.has_outline() {
                layer.glyphs.push(GlyphInstance {
                    origin: [base_x, base_y],
                    axis_x,
                    axis_y,
                    em_rect: g.em_rect,
                    color: linear,
                    band_packed: GlyphInstance::pack_band_loc(g.band_offset, g.band_count),
                    emissive: safe_emissive,
                });
            }
            base_x += axis_x[0] * g.advance_em;
            base_y += axis_x[1] * g.advance_em;
        }

        let count = layer.glyphs.len() as u32 - start;
        if count > 0 {
            if safe_emissive > 0.0 {
                layer.emissive_count = layer.emissive_count.saturating_add(1);
            }
            layer.push_glyph_cmd(phys_clip, start, count);
        }
        let missing_src = missing_hit.map(|ch| (ch, text.clone()));
        let layout_scale = self.geometry.scale;
        layer.texts.push(TextRun {
            rect: approx_rect.scale(layout_scale),
            text,
            size: size * layout_scale,
            bold,
            color,
            align,
            clip: clip.scale(layout_scale),
        });
        if let Some((ch, src)) = missing_src {
            self.record_missing_glyph(Some(ch), &src);
        }
    }
}

/// Select the mutable target [`DisplayLayer`] for `active` without borrowing unrelated `DisplayList` fields.
#[inline]
fn select_layer_mut<'a>(
    active: ActiveLayer,
    base: &'a mut DisplayLayer,
    base_float: &'a mut DisplayLayer,
    overlay: &'a mut DisplayLayer,
) -> &'a mut DisplayLayer {
    match active {
        ActiveLayer::Base => base,
        ActiveLayer::BaseFloat => base_float,
        ActiveLayer::Overlay => overlay,
    }
}

/// Resolve every character in `text` into compiled Slug glyphs inside `resolved`,
/// returning `(total_advance_em, first_missing_char)` without per-call heap allocations.
fn resolve_text_glyphs_into(
    atlas: &SlugFontAtlas,
    family: FontFamily,
    text: &str,
    bold: bool,
    metrics: &FontMetrics,
    resolved: &mut Vec<CompiledGlyph>,
) -> (f32, Option<char>) {
    resolved.clear();
    let mut total_adv_em = 0.0_f32;
    let mut missing = None;
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' || ch == '\t' {
            total_adv_em += metrics.advance_em;
            resolved.push(CompiledGlyph::empty(0, metrics.advance_em, false));
            continue;
        }
        if crate::font::is_ignorable_control_char(ch) {
            continue;
        }
        let g = atlas.ensure_char_for(family, ch, bold);
        if g.is_missing && missing.is_none() {
            missing = Some(ch);
        }
        total_adv_em += g.advance_em;
        resolved.push(g);
    }
    (total_adv_em, missing)
}

/// Zero-allocation deterministic monospace word-wrapper driving both [`wrap_mono_lines`]
/// and [`count_wrapped_mono_lines`].
fn for_each_wrapped_mono_line<'a>(
    text: &'a str,
    max_cols: usize,
    max_lines: usize,
    mut emit: impl FnMut(&'a str),
) {
    let max_cols = max_cols.max(1);
    let max_lines = max_lines.max(1);
    let mut emitted = 0_usize;
    for raw_para in text.split('\n') {
        if emitted >= max_lines {
            break;
        }
        if raw_para.is_empty() {
            emit("");
            emitted += 1;
            continue;
        }
        let mut rest = raw_para;
        while !rest.is_empty() && emitted < max_lines {
            let total_chars = rest.chars().count();
            if total_chars <= max_cols {
                emit(rest);
                emitted += 1;
                break;
            }
            let mut split_byte = rest.len();
            let mut last_space_byte: Option<usize> = None;
            let mut last_delim_byte: Option<usize> = None;
            for (count, (byte_idx, ch)) in rest.char_indices().enumerate() {
                if ch == ' ' {
                    last_space_byte = Some(byte_idx);
                }
                if count == max_cols {
                    split_byte = byte_idx;
                    break;
                }
                if matches!(ch, '|' | '/' | ',' | ':' | '-') {
                    last_delim_byte = Some(byte_idx + ch.len_utf8());
                }
            }
            if let Some(sp) = last_space_byte.filter(|&sp| sp > 0) {
                emit(&rest[..sp]);
                emitted += 1;
                rest = rest[sp + 1..].trim_start_matches(' ');
            } else {
                let cut = last_delim_byte.unwrap_or(split_byte);
                emit(&rest[..cut]);
                emitted += 1;
                rest = &rest[cut..];
            }
        }
    }
    if emitted == 0 {
        emit("");
    }
}

/// Deterministic monospace word-wrapper splitting on explicit newlines and whitespace boundaries.
pub(crate) fn wrap_mono_lines(text: &str, max_cols: usize, max_lines: usize) -> Vec<&str> {
    let mut lines = Vec::new();
    for_each_wrapped_mono_line(text, max_cols, max_lines, |line| lines.push(line));
    lines
}

/// Zero-allocation wrapped line counter matching [`wrap_mono_lines`] identically
/// (returns `0` when `text.is_empty()`).
pub(crate) fn count_wrapped_mono_lines(text: &str, max_cols: usize, max_lines: usize) -> usize {
    if text.is_empty() {
        return 0;
    }
    let mut count = 0_usize;
    for_each_wrapped_mono_line(text, max_cols, max_lines, |_| count += 1);
    count
}

/// Maximum miter-to-half-width ratio before falling back to a bevel join.
const MITER_LIMIT: f32 = 2.0;

#[derive(Clone, Copy)]
struct SegFrame {
    tangent: (f32, f32),
    normal: (f32, f32),
    len: f32,
}

#[inline]
fn seg_frame(p0: (f32, f32), p1: (f32, f32)) -> SegFrame {
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len <= POLYLINE_SEG_LEN_EPS {
        return SegFrame {
            tangent: (1.0, 0.0),
            normal: (0.0, 1.0),
            len: 0.0,
        };
    }
    let tx = dx / len;
    let ty = dy / len;
    SegFrame {
        tangent: (tx, ty),
        normal: (-ty, tx),
        len,
    }
}

#[inline]
fn compute_miter(prev: SegFrame, curr: SegFrame, pad_w: f32) -> Option<(f32, f32)> {
    let bx = prev.normal.0 + curr.normal.0;
    let by = prev.normal.1 + curr.normal.1;
    let blen = (bx * bx + by * by).sqrt();
    if blen < 1e-4 {
        return None;
    }
    let ux = bx / blen;
    let uy = by / blen;
    let cos_half = ux * prev.normal.0 + uy * prev.normal.1;
    if cos_half <= 1.0 / MITER_LIMIT {
        return None;
    }
    let miter_len = pad_w / cos_half;
    let mx = ux * miter_len;
    let my = uy * miter_len;
    let proj0 = (mx * prev.tangent.0 + my * prev.tangent.1).abs();
    let proj1 = (mx * curr.tangent.0 + my * curr.tangent.1).abs();
    if proj0 > prev.len * MITER_MAX_SEG_FRACTION || proj1 > curr.len * MITER_MAX_SEG_FRACTION {
        return None;
    }
    Some((mx, my))
}

/// Trim text safely on char boundaries with an ellipsis when exceeding `max_chars`.
pub fn trim_label(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    if max_chars == 1 {
        return "…".into();
    }
    let mut out: String = text.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

/// Tail-truncate a filesystem path on char boundaries, snapping to a path separator
/// when possible so the rightmost folder/filename remains intact (e.g.
/// `…/examples/midnight-pulse/project.json`).
pub fn trim_path_tail(path: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max_chars {
        return path.to_owned();
    }
    if max_chars == 1 {
        return "…".into();
    }
    let tail = &chars[chars.len() - (max_chars - 1)..];
    let snapped = if let Some(sep_idx) = tail.iter().position(|&c| c == '/' || c == '\\') {
        if sep_idx + 1 < tail.len() {
            &tail[sep_idx..]
        } else {
            tail
        }
    } else {
        tail
    };
    let mut out = String::with_capacity(snapped.len() + 3);
    out.push('…');
    for &c in snapped {
        out.push(c);
    }
    out
}

/// Compute a clamped scroll start index that centers `selected` within `visible` slots.
pub fn centered_window_start(selected: usize, total: usize, visible: usize) -> usize {
    if total == 0 {
        return 0;
    }
    selected
        .min(total.saturating_sub(1))
        .saturating_sub(visible / 2)
        .min(total.saturating_sub(visible))
}

/// Linearly interpolate `values` at normalized horizontal position `norm_x` and map into `plot` Y coordinates.
pub(crate) fn sample_curve_y(values: &[f32], norm_x: f32, bounds: [f32; 2], plot: Rect) -> f32 {
    let inner_h = (plot.h - 6.0).max(1.0);
    if values.is_empty() {
        return plot.bottom() - 3.0 - 0.5 * inner_h;
    }
    let v = if values.len() == 1 {
        values[0]
    } else {
        let last = values.len() - 1;
        let nx = if norm_x.is_finite() {
            norm_x.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fidx = nx * last as f32;
        let i0 = (fidx.floor() as usize).min(last);
        let i1 = (i0 + 1).min(last);
        let t = fidx - i0 as f32;
        values[i0] * (1.0 - t) + values[i1] * t
    };
    let span = (bounds[1] - bounds[0]).max(1e-4);
    let yn = if v.is_finite() {
        ((v - bounds[0]) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    plot.bottom() - 3.0 - yn * inner_h
}

/// Map a uniformly sampled scalar curve into polyline vertices inside `plot`.
pub(crate) fn build_curve_pts(values: &[f32], bounds: [f32; 2], plot: Rect) -> Vec<(f32, f32)> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    let span = (bounds[1] - bounds[0]).max(1e-4);
    let inner_h = (plot.h - 6.0).max(1.0);
    let map_y = |v: f32| {
        let yn = if v.is_finite() {
            ((v - bounds[0]) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        plot.bottom() - 3.0 - yn * inner_h
    };
    if n == 1 {
        return vec![(plot.x, map_y(values[0]))];
    }
    let denom = (n - 1) as f32;
    values
        .iter()
        .enumerate()
        .map(|(i, &v)| (plot.x + plot.w * (i as f32 / denom), map_y(v)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    #[test]
    fn lens_geometry_preserves_text_hits_and_nested_scissors_at_hidpi() {
        let target = HitTarget::Sample(crate::hit::SampleHit::WaveformCanvas);
        for scale in [0.85, 1.0, 1.5] {
            let theme = Theme::cadence_dark().with_font_tokens(FontTokens::from_metrics(
                global_slug_atlas().metrics(false),
                scale,
            ));
            let mut dl = DisplayList::new(640.0, 480.0, 2.0);
            let area = Rect::new(30.0, 60.0, 300.0, 240.0);
            let control = Rect::new(60.0, 90.0, 90.0, 40.0);
            dl.with_clip(area.inset(4.0, 3.0), |dl| {
                let parent_clip = dl.current_clip();
                dl.with_lens_geometry(area, &theme, |dl, local, design| {
                    assert_eq!(design.ui_scale(), 1.0);
                    assert!((local.w * scale - area.w).abs() < 0.001);
                    dl.with_clip(control, |dl| {
                        dl.fill(control, design.surface.elevated);
                        dl.text(
                            control,
                            "LEVEL",
                            design.font.small,
                            true,
                            design.text.primary,
                            TextAlign::Left,
                        );
                        dl.push_hit_rect(local, target);
                        dl.push_hit_circle([75.0, 110.0], 8.0, target);
                    });
                });
                assert_eq!(dl.current_clip(), parent_clip);
            });
            let run = &dl.base.texts[0];
            assert_eq!(run.rect, control.scale(scale));
            assert_eq!(run.size, theme.font.small);
            assert_eq!(
                dl.base.quads[0].rect,
                [120.0 * scale, 180.0 * scale, 180.0 * scale, 80.0 * scale]
            );
            let circle = dl.hit_test(75.0 * scale, 110.0 * scale).unwrap();
            assert_eq!(
                circle.shape,
                HitShape::Circle {
                    center: [75.0 * scale, 110.0 * scale],
                    radius: 8.0 * scale
                }
            );
            assert!(dl.hit_test(59.0 * scale, 110.0 * scale).is_none());
            assert_eq!(
                dl.hit_test(100.0 * scale, 110.0 * scale).unwrap().target,
                target
            );
            assert_eq!(dl.clip_depth(), 1);
            dl.fill(control, theme.surface.recessed);
            assert_eq!(dl.base.quads[1].rect, [120.0, 180.0, 180.0, 80.0]);
        }
    }

    #[test]
    fn glyph_instance_is_64_bytes_and_packs_band_loc_roundtrip() {
        assert_eq!(std::mem::size_of::<GlyphInstance>(), 64);
        let packed = GlyphInstance::pack_band_loc(0x0123_4567, 8);
        let inst = GlyphInstance {
            origin: [0.0; 2],
            axis_x: [12.0, 0.0],
            axis_y: [0.0, -12.0],
            em_rect: [0.0; 4],
            color: [1.0; 4],
            band_packed: packed,
            emissive: 0.0,
        };
        assert_eq!(inst.band_offset(), 0x0123_4567);
        assert_eq!(inst.band_count(), 8);
    }

    #[test]
    fn draw_commands_preserve_painters_order_across_quads_curves_and_glyphs() {
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(800.0, 600.0, 1.0);
        let full = Rect::new(0.0, 0.0, 800.0, 600.0);

        // Two adjacent quads (same clip) -> coalesced into 1 Quads command of count 2.
        dl.fill(Rect::new(0.0, 0.0, 100.0, 100.0), theme.surface.recessed);
        dl.fill(Rect::new(10.0, 10.0, 80.0, 80.0), theme.surface.elevated);

        // Text interleaved strictly between quads and curves -> DrawCmd::Glyphs!
        let text_rect = Rect::new(12.0, 12.0, 76.0, 24.0);
        dl.text(
            text_rect,
            "MIX",
            12.0,
            true,
            theme.text.primary,
            TextAlign::Left,
        );
        let glyph_count = dl.base.glyphs.len() as u32;
        assert_eq!(glyph_count, 3);

        // Two adjacent curves (same clip) -> coalesced into 1 Curves command.
        dl.polyline(
            &[(10.0, 50.0), (150.0, 50.0)],
            2.0,
            theme.accent.routing,
            0.4,
            None,
        );
        dl.polyline(
            &[(10.0, 70.0), (150.0, 70.0)],
            2.0,
            theme.accent.focus,
            0.0,
            None,
        );
        let curve_verts_after_first = dl.base.curve_vertices.len() as u32;

        // Two quads drawn AFTER curves -> start a NEW Quads command.
        dl.panel(
            Rect::new(40.0, 30.0, 60.0, 60.0),
            theme.surface.elevated,
            theme.accent.focus,
            4.0,
            1.5,
            0.0,
        );
        dl.rounded_glow(
            Rect::new(65.0, 55.0, 8.0, 8.0),
            theme.accent.playhead,
            4.0,
            0.5,
        );

        // Quad under a different clip rect using `with_clip` -> splits cleanly and restores clip_depth == 1.
        let sub = Rect::new(200.0, 200.0, 100.0, 100.0);
        dl.with_clip(sub, |dl| {
            assert_eq!(dl.clip_depth(), 2);
            dl.fill(Rect::new(210.0, 210.0, 50.0, 50.0), theme.surface.selection);
        });
        assert_eq!(dl.clip_depth(), 1);

        assert_eq!(
            dl.base.commands,
            vec![
                DrawCmd::Quads(DrawBatch {
                    clip: full,
                    start: 0,
                    count: 2,
                }),
                DrawCmd::Glyphs(DrawBatch {
                    clip: text_rect,
                    start: 0,
                    count: glyph_count,
                }),
                DrawCmd::Curves(DrawBatch {
                    clip: full,
                    start: 0,
                    count: curve_verts_after_first,
                }),
                DrawCmd::Quads(DrawBatch {
                    clip: full,
                    start: 2,
                    count: 2,
                }),
                DrawCmd::Quads(DrawBatch {
                    clip: sub,
                    start: 4,
                    count: 1,
                }),
            ]
        );
        assert_eq!(dl.base.emissive_count, 2);
    }

    #[test]
    fn display_list_clear_and_reset_retain_vec_capacities() {
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(640.0, 480.0, 1.0);
        for i in 0..64 {
            dl.fill(
                Rect::new(i as f32 * 4.0, 10.0, 10.0, 10.0),
                theme.surface.elevated,
            );
        }
        dl.polyline(
            &[(0.0, 0.0), (100.0, 50.0), (200.0, 10.0)],
            2.0,
            theme.accent.focus,
            0.3,
            None,
        );
        dl.text(
            Rect::new(10.0, 10.0, 100.0, 20.0),
            "Label",
            12.0,
            false,
            theme.text.primary,
            TextAlign::Left,
        );
        dl.begin_base_float();
        dl.rounded(Rect::new(20.0, 20.0, 40.0, 20.0), theme.accent.focus, 4.0);
        dl.push_hit_rect(
            Rect::new(20.0, 20.0, 40.0, 20.0),
            HitTarget::Chrome(crate::hit::ChromeHit::PlayToggle),
        );
        dl.begin_overlay();
        dl.fill(dl.viewport, theme.scrim(0.5));

        let q_cap = dl.base.quads.capacity();
        let c_cap = dl.base.curve_vertices.capacity();
        let g_cap = dl.base.glyphs.capacity();
        let cmd_cap = dl.base.commands.capacity();
        let t_cap = dl.base.texts.capacity();
        let h_cap = dl.hits.capacity();

        dl.reset(1280.0, 720.0, 2.0);

        assert!(dl.base.is_empty());
        assert!(dl.base_float.is_empty());
        assert!(dl.overlay.is_empty());
        assert!(dl.hits.is_empty());
        assert_eq!(dl.base.commands.len(), 0);
        assert_eq!(dl.base.emissive_count, 0);
        assert_eq!(dl.viewport, Rect::new(0.0, 0.0, 1280.0, 720.0));
        assert_eq!(dl.scale, 2.0);
        assert_eq!(dl.clip_depth(), 1);
        assert_eq!(dl.current_clip(), dl.viewport);
        assert!(dl.base.quads.capacity() >= q_cap);
        assert!(dl.base.curve_vertices.capacity() >= c_cap);
        assert!(dl.base.glyphs.capacity() >= g_cap);
        assert!(dl.base.commands.capacity() >= cmd_cap);
        assert!(dl.base.texts.capacity() >= t_cap);
        assert!(dl.hits.capacity() >= h_cap);
    }

    #[test]
    fn radial_glow_preserves_negative_sentinel_under_hidpi_scale() {
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(400.0, 400.0, 2.0);
        dl.quad_full(
            Rect::new(40.0, 40.0, 120.0, 120.0),
            QuadStyle::radial_glow(theme.glow_tint(theme.accent.focus, 0.35), 60.0, 0.25),
        );
        assert_eq!(dl.base.quads.len(), 1);
        assert_eq!(dl.base.quads[0].params[3], RADIAL_GLOW_MODE_SENTINEL);
        assert_eq!(dl.base.quads[0].params[0], 120.0);
        assert_eq!(dl.base.emissive_count, 1);
    }

    #[test]
    fn polyline_emits_clean_miter_bevel_and_hairpin_joins() {
        let theme = Theme::cadence_dark();

        let mut dl = DisplayList::new(400.0, 400.0, 1.0);
        dl.polyline(
            &[(50.0, 200.0), (200.0, 200.0), (200.0, 50.0)],
            4.0,
            theme.accent.focus,
            0.0,
            None,
        );
        assert_eq!(dl.base.curve_vertices.len(), 12);
        assert_eq!(dl.base.curve_vertices[2].pos, dl.base.curve_vertices[6].pos);
        assert_eq!(dl.base.curve_vertices[4].pos, dl.base.curve_vertices[7].pos);

        dl.clear();
        dl.polyline(
            &[(50.0, 200.0), (200.0, 200.0), (70.0, 130.0)],
            4.0,
            theme.accent.warning_key,
            0.0,
            None,
        );
        assert_eq!(dl.base.curve_vertices.len(), 15);

        dl.clear();
        dl.polyline(
            &[(50.0, 200.0), (200.0, 200.0), (50.0, 200.0)],
            4.0,
            theme.accent.alert,
            0.0,
            None,
        );
        assert_eq!(dl.base.curve_vertices.len(), 18);

        dl.clear();
        dl.polyline(
            &[(100.0, 100.0), (102.0, 100.0), (102.0, 98.0)],
            4.0,
            theme.accent.playhead,
            0.0,
            None,
        );
        assert_eq!(dl.base.curve_vertices.len(), 15);
    }

    #[test]
    fn trim_path_tail_preserves_rightmost_folders_and_filename() {
        let long_path = "/Users/studio/projects/cadence/sessions/midnight-pulse/project.json";
        assert_eq!(trim_path_tail(long_path, 120), long_path);
        assert_eq!(
            trim_path_tail(long_path, 42),
            "…/sessions/midnight-pulse/project.json"
        );
        assert_eq!(
            trim_path_tail(long_path, 29),
            "…/midnight-pulse/project.json"
        );
        assert_eq!(trim_path_tail(long_path, 28), "…/project.json");
        assert_eq!(trim_path_tail(long_path, 10), "…ject.json");
        assert_eq!(
            trim_path_tail("/a/b/super-long-folder/", 12),
            "…ong-folder/"
        );
        assert_eq!(trim_path_tail("/a/b/c", 1), "…");
        assert_eq!(trim_path_tail("/a/b/c", 0), "");
    }

    #[test]
    fn centered_window_start_clamps_start_middle_end_and_empty() {
        assert_eq!(centered_window_start(0, 0, 5), 0);
        assert_eq!(centered_window_start(3, 4, 5), 0);
        assert_eq!(centered_window_start(0, 20, 6), 0);
        assert_eq!(centered_window_start(2, 20, 6), 0);
        assert_eq!(centered_window_start(10, 20, 6), 7);
        assert_eq!(centered_window_start(19, 20, 6), 14);
        assert_eq!(centered_window_start(99, 20, 6), 14);
        assert_eq!(centered_window_start(5, 10, 1), 5);
    }

    #[test]
    fn curve_helpers_handle_empty_single_and_non_finite_slices_without_panic_or_nan() {
        let plot = Rect::new(10.0, 20.0, 200.0, 100.0);
        let bounds = [0.0, 1.0];

        let empty_y = sample_curve_y(&[], 0.5, bounds, plot);
        assert!(empty_y.is_finite());
        assert!(empty_y >= plot.y && empty_y <= plot.bottom());
        assert!(build_curve_pts(&[], bounds, plot).is_empty());

        let single_y = sample_curve_y(&[0.5], 0.75, bounds, plot);
        assert!(single_y.is_finite());
        let single_pts = build_curve_pts(&[0.5], bounds, plot);
        assert_eq!(single_pts.len(), 1);
        assert!(single_pts[0].0.is_finite() && single_pts[0].1.is_finite());
        assert!((single_pts[0].0 - plot.x).abs() < 1e-5);
        assert!((single_pts[0].1 - single_y).abs() < 1e-5);

        let nan_y = sample_curve_y(&[f32::NAN, 1.0], f32::NAN, bounds, plot);
        assert!(nan_y.is_finite());
        let nan_pts = build_curve_pts(&[f32::NAN, f32::INFINITY, 0.5], bounds, plot);
        assert_eq!(nan_pts.len(), 3);
        assert!(nan_pts.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
    }
}
