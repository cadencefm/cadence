//! Textureless `Slug` GPU outline compiler and hermetic `skrifa` dual-font atlas.
//!
//! Parses embedded `Intel One Mono` (default) and `JetBrains Mono` (Regular 400 + Bold 700)
//! directly via `skrifa`, extracts exact per-family font design metrics (zero hardcoded
//! advance ratios), and compiles quadratic Bézier outlines
//! into shared dual-axis 8×8 band-accelerated GPU storage buffers (`SlugCurve` + `u32` band words).

use crate::icon::{warning_unit_quads, UnitQuad};
use bytemuck::{Pod, Zeroable};
use cadence_app::view::FontFamily;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};

/// Embedded hermetic JetBrains Mono Regular (400) font bytes.
pub const JETBRAINS_REGULAR: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");
/// Embedded hermetic JetBrains Mono Bold (700) font bytes.
pub const JETBRAINS_BOLD: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf");
/// Embedded hermetic Intel One Mono Regular (400) font bytes.
pub const INTEL_ONE_REGULAR: &[u8] = include_bytes!("../assets/fonts/IntelOneMono-Regular.ttf");
/// Embedded hermetic Intel One Mono Bold (700) font bytes.
pub const INTEL_ONE_BOLD: &[u8] = include_bytes!("../assets/fonts/IntelOneMono-Bold.ttf");

/// Number of embedded monospace font families compiled into [`SlugFontAtlas`].
const FONT_FAMILY_COUNT: usize = 2;

#[inline]
const fn family_index(family: FontFamily) -> usize {
    match family {
        FontFamily::JetBrainsMono => 0,
        FontFamily::IntelOneMono => 1,
    }
}

/// Canonical default embedded monospace family name.
pub const EMBEDDED_FONT_FAMILY: &str = "Intel One Mono";

/// Number of horizontal and vertical Slug acceleration bands per compiled glyph.
pub const BAND_COUNT: usize = 8;

/// Bitmask and shift for packed per-band header words in `slug_bands` (`offset | (count << 16)`).
/// Mirrored identically in `gpu/slug.wgsl`.
pub const BAND_HEADER_OFFSET_MASK: u32 = 0xFFFF;
pub const BAND_HEADER_COUNT_SHIFT: u32 = 16;

/// Bitmask and shift for packed per-instance `band_packed` words (`offset | (count << 28)`).
/// Mirrored identically in `display.rs` (`GlyphInstance`) and `gpu/slug.wgsl`.
pub const BAND_LOC_OFFSET_MASK: u32 = 0x0FFF_FFFF;
pub const BAND_LOC_COUNT_MASK: u32 = 0xF;
pub const BAND_LOC_COUNT_SHIFT: u32 = 28;

/// Boundary overlap padding (in em units) applied when assigning curves to bands
/// so curves grazing a band seam never miss ray-intersection tests.
pub const BAND_OVERLAP_PAD_EM: f32 = 1e-4;

/// Tolerance (in em units) when subdividing cubic Bézier segments (CFF/OTF fonts).
const CUBIC_SUBDIV_TOL_EM: f32 = 1e-4;
const CUBIC_MAX_DEPTH: u8 = 6;
/// Conservative upper-bound denominator converting cubic-to-quadratic control delta to em error.
const CUBIC_ERR_DIVISOR: f32 = 36.0;

/// Minimum sane em-space metric floors & fallbacks for malformed or sparse OpenType tables.
const MIN_ASCENT_EM: f32 = 0.5;
const MIN_CAP_HEIGHT_EM: f32 = 0.4;
const FALLBACK_CAP_TO_ASCENT_RATIO: f32 = 0.72;
const FALLBACK_ADVANCE_EM: f32 = 0.6;
/// Minimum single-line height ratio in em units shared uniformly across wrapping and layout metrics.
pub const MIN_LINE_HEIGHT_EM: f32 = 1.22;

/// Degenerate curve & band geometry tolerances (mirrored in `gpu/slug.wgsl`).
const CURVE_DEGENERATE_LEN_SQ_EM: f32 = 1e-12;
const CURVE_AXIS_FLAT_EPS_EM: f32 = 1e-7;
const BAND_MIN_SPAN_EM: f32 = 1e-5;
const BAND_UV_MAX: f32 = 0.999_999;
const LINEAR_POLY_EPS: f32 = 1e-5;
const LINEAR_SLOPE_EPS: f32 = 1e-6;
const COVERAGE_WEIGHT_FLOOR: f32 = 1.0 / 65536.0;
const INITIAL_BUILDER_CURVES_CAP: usize = 32_768;
const INITIAL_BUILDER_BANDS_CAP: usize = 96_000;
/// Maximum on-demand positive Unicode glyphs cached per `(family, weight)` face.
const MAX_DYNAMIC_EXTRA_GLYPHS_PER_FACE: usize = 2_048;
/// Fixed-size direct-mapped negative lookup slots per `(family, weight)` face (zero heap growth).
const MISSING_GLYPH_CACHE_SLOTS: usize = 256;

/// True for C0/C1 control characters and zero-width Unicode formatting characters
/// that carry no visible ink and should never render `.notdef` tofu boxes.
#[inline]
pub(crate) fn is_ignorable_control_char(ch: char) -> bool {
    let code = ch as u32;
    code < ASCII_START
        || code == 0x7F
        || (0x80..=0x9F).contains(&code)
        || matches!(
            code,
            0x00AD
                | 0x200B..=0x200F
                | 0x202A..=0x202E
                | 0x2060..=0x2064
                | 0x2066..=0x206F
                | 0xFE00..=0xFE0F
                | 0xFEFF
        )
}

/// Printable ASCII range (`0x20..=0x7E`, 95 glyphs) stored in a flat `O(1)` lookup table.
const ASCII_START: u32 = 0x20;
const ASCII_END: u32 = 0x7E;
const ASCII_COUNT: usize = (ASCII_END - ASCII_START + 1) as usize;

/// Cadence's core UI & musical symbol vocabulary pre-compiled at startup alongside ASCII.
pub const PRECOMPILED_SYMBOLS: &str =
    "·→↪›▸▾↗●○▏⌥✓–—…←↑↓↕−≤≥■□▲▶▼◀◆◇◈◉♭♯°±Δ∥↩↔∾✶§‡⊘⚠⊕¹²³⁴⁵⁶⁷⁸⁹╰╯×≠⊞⏎─▌▪◂∞";

/// 32-byte GPU storage record for one quadratic Bézier curve in Y-up em-space.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct SlugCurve {
    /// Control points `(p0.x, p0.y, p1.x, p1.y)` in Y-up em-space.
    pub p01: [f32; 4],
    /// Control point `(p2.x, p2.y)` in Y-up em-space + `[0.0, 0.0]` padding.
    pub p2_pad: [f32; 4],
}

impl SlugCurve {
    #[inline]
    pub const fn new(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2]) -> Self {
        Self {
            p01: [p0[0], p0[1], p1[0], p1[1]],
            p2_pad: [p2[0], p2[1], 0.0, 0.0],
        }
    }

    #[inline]
    pub const fn p0(self) -> [f32; 2] {
        [self.p01[0], self.p01[1]]
    }

    #[inline]
    pub const fn p1(self) -> [f32; 2] {
        [self.p01[2], self.p01[3]]
    }

    #[inline]
    pub const fn p2(self) -> [f32; 2] {
        [self.p2_pad[0], self.p2_pad[1]]
    }

    #[inline]
    pub fn max_x(self) -> f32 {
        self.p01[0].max(self.p01[2]).max(self.p2_pad[0])
    }

    #[inline]
    pub fn min_x(self) -> f32 {
        self.p01[0].min(self.p01[2]).min(self.p2_pad[0])
    }

    #[inline]
    pub fn max_y(self) -> f32 {
        self.p01[1].max(self.p01[3]).max(self.p2_pad[1])
    }

    #[inline]
    pub fn min_y(self) -> f32 {
        self.p01[1].min(self.p01[3]).min(self.p2_pad[1])
    }
}

/// Exact em-normalized font metrics extracted directly from OpenType tables via `skrifa`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontMetrics {
    pub units_per_em: u16,
    /// Height above the baseline in em units (`> 0`).
    pub ascent_em: f32,
    /// Depth below the baseline in em units (`< 0`).
    pub descent_em: f32,
    /// Recommended extra line spacing in em units (`>= 0`).
    pub leading_em: f32,
    /// Capital letter height above baseline in em units (`> 0`).
    pub cap_height_em: f32,
    /// Exact monospace character cell advance width in em units (`> 0`).
    pub advance_em: f32,
    /// Natural single-line height (`ascent_em - descent_em + leading_em`).
    pub line_height_em: f32,
}

impl FontMetrics {
    /// Extract normalized metrics from a `skrifa::FontRef`.
    pub fn from_font_ref(font: &FontRef<'_>) -> Self {
        let m = font.metrics(Size::unscaled(), LocationRef::default());
        let upem = m.units_per_em.max(1);
        let inv_upem = 1.0 / f32::from(upem);

        let ascent_em = (m.ascent * inv_upem).max(MIN_ASCENT_EM);
        let descent_em = -(m.descent.abs() * inv_upem);
        let leading_em = (m.leading * inv_upem).max(0.0);
        let cap_height_em = m
            .cap_height
            .map(|h| (h * inv_upem).max(MIN_CAP_HEIGHT_EM))
            .unwrap_or(ascent_em * FALLBACK_CAP_TO_ASCENT_RATIO);

        let glyph_metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
        let charmap = font.charmap();
        let ref_advance = ['0', 'M', 'A', ' ']
            .into_iter()
            .filter_map(|ch| charmap.map(ch))
            .filter_map(|gid| glyph_metrics.advance_width(gid))
            .find(|&w| w > 0.0)
            .map(|w| w * inv_upem)
            .or_else(|| m.average_width.map(|w| w * inv_upem))
            .unwrap_or(FALLBACK_ADVANCE_EM);

        let line_height_em = (ascent_em - descent_em + leading_em).max(MIN_LINE_HEIGHT_EM);

        Self {
            units_per_em: upem,
            ascent_em,
            descent_em,
            leading_em,
            cap_height_em,
            advance_em: ref_advance,
            line_height_em,
        }
    }

    /// Authoritative single-line height in logical pixels at `font_size` (SPOT across layout & wrapping).
    #[inline]
    pub fn line_height_px(&self, font_size: f32) -> f32 {
        (font_size * self.line_height_em).ceil().max(1.0)
    }

    /// Vertical baseline offset below a box's vertical center to optically center cap height.
    #[inline]
    pub fn optical_baseline_offset_px(&self, font_size: f32) -> f32 {
        font_size * (self.cap_height_em * 0.5)
    }
}

/// GPU-ready metadata for one compiled glyph or vector micro-icon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompiledGlyph {
    /// Nominal glyph identifier (`0` for `.notdef` or synthetic icons).
    pub glyph_id: u32,
    /// Horizontal advance in em units.
    pub advance_em: f32,
    /// Tight outline bounds `[min_x, min_y, max_x, max_y]` in Y-up em-space (`[0.0; 4]` if empty).
    pub em_rect: [f32; 4],
    /// Base word index in `slug_bands` (`u32::MAX` when no outline contours exist, e.g. space).
    pub band_offset: u32,
    /// Number of horizontal/vertical bands (`BAND_COUNT` for outlined glyphs, `0` if empty).
    pub band_count: u32,
    /// First curve index in `slug_curves` (used for cross-family fallback metric retargeting).
    pub curve_start: u32,
    /// Number of curves in `slug_curves`.
    pub curve_count: u32,
    /// True when the source character was absent from the font's `cmap` and fell back to `.notdef`.
    pub is_missing: bool,
}

impl CompiledGlyph {
    #[inline]
    pub const fn empty(glyph_id: u32, advance_em: f32, is_missing: bool) -> Self {
        Self {
            glyph_id,
            advance_em,
            em_rect: [0.0; 4],
            band_offset: u32::MAX,
            band_count: 0,
            curve_start: 0,
            curve_count: 0,
            is_missing,
        }
    }

    #[inline]
    pub const fn has_outline(self) -> bool {
        self.band_count > 0 && self.band_offset != u32::MAX
    }
}

/// Stateful outline compiler packing quadratic Bézier contours into flat GPU curve & band buffers.
#[derive(Default)]
pub struct SlugBuilder {
    pub curves: Vec<SlugCurve>,
    pub bands: Vec<u32>,
}

impl SlugBuilder {
    pub fn with_capacity(curves: usize, bands: usize) -> Self {
        Self {
            curves: Vec::with_capacity(curves),
            bands: Vec::with_capacity(bands),
        }
    }

    /// Compile a single glyph from `font` by `glyph_id` into `self.curves` and `self.bands`.
    pub fn compile_glyph(
        &mut self,
        font: &FontRef<'_>,
        metrics: &FontMetrics,
        glyph_id: GlyphId,
        is_missing: bool,
    ) -> CompiledGlyph {
        let inv_upem = 1.0 / f32::from(metrics.units_per_em.max(1));
        let advance_em = font
            .glyph_metrics(Size::unscaled(), LocationRef::default())
            .advance_width(glyph_id)
            .map(|adv| adv * inv_upem)
            .unwrap_or(metrics.advance_em);

        let outlines = font.outline_glyphs();
        let Some(outline) = outlines.get(glyph_id) else {
            return CompiledGlyph::empty(glyph_id.to_u32(), advance_em, is_missing);
        };

        let mut pen = SlugPen::new(inv_upem);
        let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
        if outline.draw(settings, &mut pen).is_err() || pen.curves.is_empty() {
            return CompiledGlyph::empty(glyph_id.to_u32(), advance_em, is_missing);
        }

        self.pack_curves(
            glyph_id.to_u32(),
            advance_em,
            &pen.curves,
            [pen.min_x, pen.min_y, pen.max_x, pen.max_y],
            is_missing,
        )
    }

    /// Compile unit-space `[0, 1] x [0, 1]` Y-up quadratic contours into em-space aligned to
    /// `[0.0, cap_height_em]` vertically and centered horizontally within `advance_em`.
    pub fn compile_unit_quads(
        &mut self,
        quads: &[UnitQuad],
        metrics: &FontMetrics,
    ) -> CompiledGlyph {
        if quads.is_empty() {
            return CompiledGlyph::empty(0, metrics.advance_em, false);
        }
        let scale = metrics.cap_height_em;
        let x_offset = (metrics.advance_em - scale) * 0.5;
        let map_pt = |p: [f32; 2]| -> [f32; 2] { [x_offset + p[0] * scale, p[1] * scale] };

        let mut curves = Vec::with_capacity(quads.len());
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;

        for q in quads {
            let p0 = map_pt(q.p0);
            let p1 = map_pt(q.p1);
            let p2 = map_pt(q.p2);
            for pt in [p0, p1, p2] {
                min_x = min_x.min(pt[0]);
                min_y = min_y.min(pt[1]);
                max_x = max_x.max(pt[0]);
                max_y = max_y.max(pt[1]);
            }
            curves.push(SlugCurve::new(p0, p1, p2));
        }

        self.pack_curves(
            0,
            metrics.advance_em,
            &curves,
            [min_x, min_y, max_x, max_y],
            false,
        )
    }

    /// Scale and horizontally re-center an already-compiled fallback glyph from `src_metrics`
    /// into `dst_metrics` (`cap_height_em` scale + `advance_em` centering) without re-parsing TTF bytes.
    pub fn retarget_glyph(
        &mut self,
        src: CompiledGlyph,
        src_metrics: &FontMetrics,
        dst_metrics: &FontMetrics,
    ) -> CompiledGlyph {
        if !src.has_outline() || src.curve_count == 0 {
            return CompiledGlyph::empty(src.glyph_id, dst_metrics.advance_em, false);
        }
        let start = src.curve_start as usize;
        let end = start.saturating_add(src.curve_count as usize);
        if end > self.curves.len() {
            return CompiledGlyph::empty(src.glyph_id, dst_metrics.advance_em, false);
        }
        let scale =
            (dst_metrics.cap_height_em / src_metrics.cap_height_em.max(1e-4)).clamp(0.5, 2.0);
        let src_adv = if src.advance_em > 0.0 {
            src.advance_em
        } else {
            src_metrics.advance_em
        };
        let dx = (dst_metrics.advance_em - src_adv * scale) * 0.5;
        let same_metrics = (scale - 1.0).abs() < 1e-4 && dx.abs() < 1e-4;
        if same_metrics {
            return CompiledGlyph {
                advance_em: dst_metrics.advance_em,
                is_missing: false,
                ..src
            };
        }

        let mut transformed = Vec::with_capacity(src.curve_count as usize);
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let map_pt = |p: [f32; 2]| -> [f32; 2] { [dx + p[0] * scale, p[1] * scale] };
        for &c in &self.curves[start..end] {
            let p0 = map_pt(c.p0());
            let p1 = map_pt(c.p1());
            let p2 = map_pt(c.p2());
            for pt in [p0, p1, p2] {
                min_x = min_x.min(pt[0]);
                min_y = min_y.min(pt[1]);
                max_x = max_x.max(pt[0]);
                max_y = max_y.max(pt[1]);
            }
            transformed.push(SlugCurve::new(p0, p1, p2));
        }
        self.pack_curves(
            src.glyph_id,
            dst_metrics.advance_em,
            &transformed,
            [min_x, min_y, max_x, max_y],
            false,
        )
    }

    /// Pack an arbitrary em-space slice of closed quadratic curves into 8×8 sorted bands,
    /// enforcing release-safe bounds on `u32` curve indices, 28-bit `band_offset`, and
    /// 16-bit per-band `(rel_off, count)` header words.
    pub fn pack_curves(
        &mut self,
        glyph_id: u32,
        advance_em: f32,
        glyph_curves: &[SlugCurve],
        em_rect: [f32; 4],
        is_missing: bool,
    ) -> CompiledGlyph {
        if glyph_curves.is_empty() {
            return CompiledGlyph::empty(glyph_id, advance_em, is_missing);
        }

        let orig_curves_len = self.curves.len();
        let Some(end_curves_len) = orig_curves_len.checked_add(glyph_curves.len()) else {
            return CompiledGlyph::empty(glyph_id, advance_em, true);
        };
        if u32::try_from(end_curves_len).is_err() {
            return CompiledGlyph::empty(glyph_id, advance_em, true);
        }
        let Ok(base) = u32::try_from(self.bands.len()) else {
            return CompiledGlyph::empty(glyph_id, advance_em, true);
        };
        if base > BAND_LOC_OFFSET_MASK {
            return CompiledGlyph::empty(glyph_id, advance_em, true);
        }

        let first_cid = orig_curves_len as u32;
        let curve_count = glyph_curves.len() as u32;
        self.curves.extend_from_slice(glyph_curves);

        let [min_x, min_y, max_x, max_y] = em_rect;
        let span_x = (max_x - min_x).max(BAND_MIN_SPAN_EM);
        let span_y = (max_y - min_y).max(BAND_MIN_SPAN_EM);
        let n_f = BAND_COUNT as f32;

        let mut h_bands: [Vec<u32>; BAND_COUNT] = std::array::from_fn(|_| Vec::new());
        let mut v_bands: [Vec<u32>; BAND_COUNT] = std::array::from_fn(|_| Vec::new());

        for (local_idx, &c) in glyph_curves.iter().enumerate() {
            let cid = first_cid + local_idx as u32;
            let p0 = c.p0();
            let p1 = c.p1();
            let p2 = c.p2();

            // Horizontal bands omit degenerate flat-horizontal segments.
            let is_horiz_degenerate = (p0[1] - p1[1]).abs() < CURVE_AXIS_FLAT_EPS_EM
                && (p1[1] - p2[1]).abs() < CURVE_AXIS_FLAT_EPS_EM;
            if !is_horiz_degenerate {
                let c_min_y = c.min_y();
                let c_max_y = c.max_y();
                for (h, band) in h_bands.iter_mut().enumerate() {
                    let lo = min_y + span_y * (h as f32 / n_f) - BAND_OVERLAP_PAD_EM;
                    let hi = min_y + span_y * ((h + 1) as f32 / n_f) + BAND_OVERLAP_PAD_EM;
                    if c_max_y >= lo && c_min_y <= hi {
                        band.push(cid);
                    }
                }
            }

            // Vertical bands omit degenerate flat-vertical segments.
            let is_vert_degenerate = (p0[0] - p1[0]).abs() < CURVE_AXIS_FLAT_EPS_EM
                && (p1[0] - p2[0]).abs() < CURVE_AXIS_FLAT_EPS_EM;
            if !is_vert_degenerate {
                let c_min_x = c.min_x();
                let c_max_x = c.max_x();
                for (v, band) in v_bands.iter_mut().enumerate() {
                    let lo = min_x + span_x * (v as f32 / n_f) - BAND_OVERLAP_PAD_EM;
                    let hi = min_x + span_x * ((v + 1) as f32 / n_f) + BAND_OVERLAP_PAD_EM;
                    if c_max_x >= lo && c_min_x <= hi {
                        band.push(cid);
                    }
                }
            }
        }

        // Sort horizontal bands descending by `max_x` for early +X ray exit.
        for band in &mut h_bands {
            band.sort_by(|&a, &b| {
                let ma = self.curves[a as usize].max_x();
                let mb = self.curves[b as usize].max_x();
                mb.total_cmp(&ma).then_with(|| a.cmp(&b))
            });
        }

        // Sort vertical bands descending by `max_y` for early +Y ray exit.
        for band in &mut v_bands {
            band.sort_by(|&a, &b| {
                let ma = self.curves[a as usize].max_y();
                let mb = self.curves[b as usize].max_y();
                mb.total_cmp(&ma).then_with(|| a.cmp(&b))
            });
        }

        // Enforce release-safe 16-bit `(rel_off, count)` packed band header limits before writing.
        let max_hdr_val = BAND_HEADER_OFFSET_MASK as usize;
        let mut running_rel = BAND_COUNT * 2;
        for band in h_bands.iter().chain(v_bands.iter()) {
            if running_rel > max_hdr_val || band.len() > max_hdr_val {
                self.curves.truncate(orig_curves_len);
                return CompiledGlyph::empty(glyph_id, advance_em, true);
            }
            running_rel = running_rel.saturating_add(band.len());
        }
        if self.bands.len().checked_add(running_rel).is_none() {
            self.curves.truncate(orig_curves_len);
            return CompiledGlyph::empty(glyph_id, advance_em, true);
        }

        self.bands.resize(self.bands.len() + BAND_COUNT * 2, 0);

        for (h, band) in h_bands.iter().enumerate() {
            let rel_off = (self.bands.len() as u32) - base;
            let count = band.len() as u32;
            self.bands[base as usize + h] = (rel_off & BAND_HEADER_OFFSET_MASK)
                | ((count & BAND_HEADER_OFFSET_MASK) << BAND_HEADER_COUNT_SHIFT);
            self.bands.extend_from_slice(band);
        }

        for (v, band) in v_bands.iter().enumerate() {
            let rel_off = (self.bands.len() as u32) - base;
            let count = band.len() as u32;
            self.bands[base as usize + BAND_COUNT + v] = (rel_off & BAND_HEADER_OFFSET_MASK)
                | ((count & BAND_HEADER_OFFSET_MASK) << BAND_HEADER_COUNT_SHIFT);
            self.bands.extend_from_slice(band);
        }

        CompiledGlyph {
            glyph_id,
            advance_em,
            em_rect,
            band_offset: base,
            band_count: BAND_COUNT as u32,
            curve_start: first_cid,
            curve_count,
            is_missing,
        }
    }
}

struct SlugPen {
    inv_upem: f32,
    start: [f32; 2],
    curr: [f32; 2],
    curves: Vec<SlugCurve>,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

impl SlugPen {
    fn new(inv_upem: f32) -> Self {
        Self {
            inv_upem,
            start: [0.0, 0.0],
            curr: [0.0, 0.0],
            curves: Vec::with_capacity(32),
            min_x: f32::INFINITY,
            min_y: f32::INFINITY,
            max_x: f32::NEG_INFINITY,
            max_y: f32::NEG_INFINITY,
        }
    }

    fn push_quad(&mut self, p0: [f32; 2], p1: [f32; 2], p2: [f32; 2]) {
        let d02 = (p2[0] - p0[0]).powi(2) + (p2[1] - p0[1]).powi(2);
        let d01 = (p1[0] - p0[0]).powi(2) + (p1[1] - p0[1]).powi(2);
        if d02 < CURVE_DEGENERATE_LEN_SQ_EM && d01 < CURVE_DEGENERATE_LEN_SQ_EM {
            return;
        }
        for pt in [p0, p1, p2] {
            self.min_x = self.min_x.min(pt[0]);
            self.min_y = self.min_y.min(pt[1]);
            self.max_x = self.max_x.max(pt[0]);
            self.max_y = self.max_y.max(pt[1]);
        }
        self.curves.push(SlugCurve::new(p0, p1, p2));
    }

    fn subdivide_cubic(
        &mut self,
        c0: [f32; 2],
        c1: [f32; 2],
        c2: [f32; 2],
        c3: [f32; 2],
        depth: u8,
    ) {
        let ex = c3[0] - 3.0 * c2[0] + 3.0 * c1[0] - c0[0];
        let ey = c3[1] - 3.0 * c2[1] + 3.0 * c1[1] - c0[1];
        let err = ex.hypot(ey) / CUBIC_ERR_DIVISOR;
        if err <= CUBIC_SUBDIV_TOL_EM || depth >= CUBIC_MAX_DEPTH {
            let q1 = [
                0.75 * (c1[0] + c2[0]) - 0.25 * (c0[0] + c3[0]),
                0.75 * (c1[1] + c2[1]) - 0.25 * (c0[1] + c3[1]),
            ];
            self.push_quad(c0, q1, c3);
            return;
        }
        let mid = |a: [f32; 2], b: [f32; 2]| [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
        let m01 = mid(c0, c1);
        let m12 = mid(c1, c2);
        let m23 = mid(c2, c3);
        let m012 = mid(m01, m12);
        let m123 = mid(m12, m23);
        let split = mid(m012, m123);
        self.subdivide_cubic(c0, m01, m012, split, depth + 1);
        self.subdivide_cubic(split, m123, m23, c3, depth + 1);
    }
}

impl OutlinePen for SlugPen {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = [x * self.inv_upem, y * self.inv_upem];
        self.start = p;
        self.curr = p;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p2 = [x * self.inv_upem, y * self.inv_upem];
        let p0 = self.curr;
        let p1 = [0.5 * (p0[0] + p2[0]), 0.5 * (p0[1] + p2[1])];
        self.push_quad(p0, p1, p2);
        self.curr = p2;
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let p0 = self.curr;
        let p1 = [cx0 * self.inv_upem, cy0 * self.inv_upem];
        let p2 = [x * self.inv_upem, y * self.inv_upem];
        self.push_quad(p0, p1, p2);
        self.curr = p2;
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let c0 = self.curr;
        let c1 = [cx0 * self.inv_upem, cy0 * self.inv_upem];
        let c2 = [cx1 * self.inv_upem, cy1 * self.inv_upem];
        let c3 = [x * self.inv_upem, y * self.inv_upem];
        self.subdivide_cubic(c0, c1, c2, c3, 0);
        self.curr = c3;
    }

    fn close(&mut self) {
        let dx = self.start[0] - self.curr[0];
        let dy = self.start[1] - self.curr[1];
        if dx * dx + dy * dy > 1e-10 {
            let p0 = self.curr;
            let p2 = self.start;
            let p1 = [0.5 * (p0[0] + p2[0]), 0.5 * (p0[1] + p2[1])];
            self.push_quad(p0, p1, p2);
            self.curr = p2;
        }
    }
}

struct FontFaceAtlas {
    regular_bytes: &'static [u8],
    bold_bytes: &'static [u8],
    metrics_regular: FontMetrics,
    metrics_bold: FontMetrics,
    ascii_regular: [CompiledGlyph; ASCII_COUNT],
    ascii_bold: [CompiledGlyph; ASCII_COUNT],
    symbols_regular: HashMap<char, CompiledGlyph>,
    symbols_bold: HashMap<char, CompiledGlyph>,
    notdef_regular: CompiledGlyph,
    notdef_bold: CompiledGlyph,
}

impl FontFaceAtlas {
    fn compile(
        builder: &mut SlugBuilder,
        regular_bytes: &'static [u8],
        bold_bytes: &'static [u8],
        fallback: Option<&FontFaceAtlas>,
    ) -> Self {
        let regular_font =
            FontRef::new(regular_bytes).expect("embedded Regular font must parse cleanly");
        let bold_font = FontRef::new(bold_bytes).expect("embedded Bold font must parse cleanly");

        let metrics_regular = FontMetrics::from_font_ref(&regular_font);
        let metrics_bold = FontMetrics::from_font_ref(&bold_font);

        let notdef_regular =
            builder.compile_glyph(&regular_font, &metrics_regular, GlyphId::NOTDEF, true);
        let notdef_bold = builder.compile_glyph(&bold_font, &metrics_bold, GlyphId::NOTDEF, true);

        let compile_char_with = |builder: &mut SlugBuilder,
                                 font: &FontRef<'_>,
                                 metrics: &FontMetrics,
                                 notdef: CompiledGlyph,
                                 ch: char|
         -> CompiledGlyph {
            match font.charmap().map(ch) {
                Some(gid) if gid != GlyphId::NOTDEF => {
                    builder.compile_glyph(font, metrics, gid, false)
                }
                _ => notdef,
            }
        };

        let ascii_regular: [CompiledGlyph; ASCII_COUNT] = std::array::from_fn(|i| {
            let ch = char::from_u32(ASCII_START + i as u32).unwrap();
            compile_char_with(builder, &regular_font, &metrics_regular, notdef_regular, ch)
        });

        let ascii_bold: [CompiledGlyph; ASCII_COUNT] = std::array::from_fn(|i| {
            let ch = char::from_u32(ASCII_START + i as u32).unwrap();
            compile_char_with(builder, &bold_font, &metrics_bold, notdef_bold, ch)
        });

        let mut symbols_regular = HashMap::with_capacity(PRECOMPILED_SYMBOLS.chars().count());
        let mut symbols_bold = HashMap::with_capacity(PRECOMPILED_SYMBOLS.chars().count());
        let insert_symbol = |map: &mut HashMap<char, CompiledGlyph>,
                             builder: &mut SlugBuilder,
                             font: &FontRef<'_>,
                             metrics: &FontMetrics,
                             fb: Option<(&HashMap<char, CompiledGlyph>, &FontMetrics)>,
                             ch: char| {
            if let std::collections::hash_map::Entry::Vacant(slot) = map.entry(ch) {
                if let Some(gid) = font.charmap().map(ch).filter(|&g| g != GlyphId::NOTDEF) {
                    slot.insert(builder.compile_glyph(font, metrics, gid, false));
                } else if let Some((fb_map, fb_metrics)) = fb {
                    if let Some(&fb_glyph) = fb_map.get(&ch) {
                        slot.insert(builder.retarget_glyph(fb_glyph, fb_metrics, metrics));
                    }
                }
            }
        };
        for ch in PRECOMPILED_SYMBOLS.chars() {
            insert_symbol(
                &mut symbols_regular,
                builder,
                &regular_font,
                &metrics_regular,
                fallback.map(|f| (&f.symbols_regular, &f.metrics_regular)),
                ch,
            );
            insert_symbol(
                &mut symbols_bold,
                builder,
                &bold_font,
                &metrics_bold,
                fallback.map(|f| (&f.symbols_bold, &f.metrics_bold)),
                ch,
            );
        }

        Self {
            regular_bytes,
            bold_bytes,
            metrics_regular,
            metrics_bold,
            ascii_regular,
            ascii_bold,
            symbols_regular,
            symbols_bold,
            notdef_regular,
            notdef_bold,
        }
    }

    #[inline]
    fn metrics(&self, bold: bool) -> &FontMetrics {
        if bold {
            &self.metrics_bold
        } else {
            &self.metrics_regular
        }
    }
}

struct DynamicAtlas {
    builder: SlugBuilder,
    extra_regular: [HashMap<char, CompiledGlyph>; FONT_FAMILY_COUNT],
    extra_bold: [HashMap<char, CompiledGlyph>; FONT_FAMILY_COUNT],
    /// Direct-mapped 256-slot negative lookup table per `(family, bold)` face (`'\0'` = empty),
    /// avoiding unbounded `HashMap` growth when arbitrary missing Unicode codepoints are queried.
    missing_cache: [[char; MISSING_GLYPH_CACHE_SLOTS]; FONT_FAMILY_COUNT * 2],
}

/// Hermetic dual-font Slug outline atlas (`Intel One Mono` + `JetBrains Mono`).
///
/// Pre-compiles printable ASCII (`0x20..=0x7E`) and Cadence's symbol set once at initialization
/// into shared GPU curve/band storage buffers for lock-free `O(1)` lookup, while compiling
/// unseen Unicode characters on demand from embedded font bytes and updating atomic
/// buffer-length watermarks for zero-churn incremental GPU upload.
pub struct SlugFontAtlas {
    faces: [FontFaceAtlas; FONT_FAMILY_COUNT],
    dynamic: RwLock<DynamicAtlas>,
    curves_len: AtomicUsize,
    bands_len: AtomicUsize,
}

impl SlugFontAtlas {
    /// Compile embedded `JetBrains Mono` and `Intel One Mono` (Regular 400 & Bold 700)
    /// and Cadence symbols into a ready-to-upload Slug atlas.
    pub fn new_embedded() -> Self {
        Self::from_dual_font_bytes(
            (JETBRAINS_REGULAR, JETBRAINS_BOLD),
            (INTEL_ONE_REGULAR, INTEL_ONE_BOLD),
        )
    }

    /// Compile custom embedded regular & bold TrueType/OpenType slices into a Slug atlas.
    pub fn from_font_bytes(regular_bytes: &'static [u8], bold_bytes: &'static [u8]) -> Self {
        Self::from_dual_font_bytes((regular_bytes, bold_bytes), (regular_bytes, bold_bytes))
    }

    /// Compile two embedded `(regular, bold)` font families into one shared GPU curve/band atlas.
    pub fn from_dual_font_bytes(
        primary: (&'static [u8], &'static [u8]),
        secondary: (&'static [u8], &'static [u8]),
    ) -> Self {
        let mut builder =
            SlugBuilder::with_capacity(INITIAL_BUILDER_CURVES_CAP, INITIAL_BUILDER_BANDS_CAP);

        let mut jetbrains = FontFaceAtlas::compile(&mut builder, primary.0, primary.1, None);
        let mut intel_one =
            FontFaceAtlas::compile(&mut builder, secondary.0, secondary.1, Some(&jetbrains));

        // Symmetrical precompiled symbol backfill: any symbol native to `intel_one` that was
        // absent from `jetbrains` inherits a metric-scaled & centered outline for lock-free O(1) lookup.
        let intel_reg_entries: Vec<(char, CompiledGlyph)> = intel_one
            .symbols_regular
            .iter()
            .map(|(&c, &g)| (c, g))
            .collect();
        for (ch, src_g) in intel_reg_entries {
            if !src_g.is_missing && !jetbrains.symbols_regular.contains_key(&ch) {
                let retargeted = builder.retarget_glyph(
                    src_g,
                    &intel_one.metrics_regular,
                    &jetbrains.metrics_regular,
                );
                jetbrains.symbols_regular.insert(ch, retargeted);
            }
        }
        let intel_bold_entries: Vec<(char, CompiledGlyph)> = intel_one
            .symbols_bold
            .iter()
            .map(|(&c, &g)| (c, g))
            .collect();
        for (ch, src_g) in intel_bold_entries {
            if !src_g.is_missing && !jetbrains.symbols_bold.contains_key(&ch) {
                let retargeted =
                    builder.retarget_glyph(src_g, &intel_one.metrics_bold, &jetbrains.metrics_bold);
                jetbrains.symbols_bold.insert(ch, retargeted);
            }
        }

        // Synthesize vector warning sign ('⚠') if neither embedded TTF provides it,
        // scaled and centered to each face's exact cap height and advance.
        let default_icon_metrics = match FontFamily::default() {
            FontFamily::JetBrainsMono => jetbrains.metrics_regular,
            FontFamily::IntelOneMono => intel_one.metrics_regular,
        };
        let warn_icon = builder.compile_unit_quads(&warning_unit_quads(), &default_icon_metrics);
        for face in [&mut jetbrains, &mut intel_one] {
            if !face.symbols_regular.contains_key(&'⚠') {
                let g =
                    builder.retarget_glyph(warn_icon, &default_icon_metrics, &face.metrics_regular);
                face.symbols_regular.insert('⚠', g);
            }
            if !face.symbols_bold.contains_key(&'⚠') {
                let g =
                    builder.retarget_glyph(warn_icon, &default_icon_metrics, &face.metrics_bold);
                face.symbols_bold.insert('⚠', g);
            }
        }

        let curves_len = AtomicUsize::new(builder.curves.len());
        let bands_len = AtomicUsize::new(builder.bands.len());

        Self {
            faces: [jetbrains, intel_one],
            dynamic: RwLock::new(DynamicAtlas {
                builder,
                extra_regular: std::array::from_fn(|_| HashMap::new()),
                extra_bold: std::array::from_fn(|_| HashMap::new()),
                missing_cache: [['\0'; MISSING_GLYPH_CACHE_SLOTS]; FONT_FAMILY_COUNT * 2],
            }),
            curves_len,
            bands_len,
        }
    }

    /// Exact font metrics for `family` in Regular (`bold == false`) or Bold (`bold == true`).
    #[inline]
    pub fn metrics_for(&self, family: FontFamily, bold: bool) -> &FontMetrics {
        self.faces[family_index(family)].metrics(bold)
    }

    /// Exact font metrics for the default `Intel One Mono` family.
    #[inline]
    pub fn metrics(&self, bold: bool) -> &FontMetrics {
        self.metrics_for(FontFamily::default(), bold)
    }

    /// Look up `ch` for `(family, bold)`: lock-free `O(1)` for ASCII & precompiled symbols,
    /// compiling unseen Unicode characters on demand from embedded font bytes (with hermetic
    /// symbol fallback onto the sibling embedded family when absent from the active family).
    pub fn ensure_char_for(&self, family: FontFamily, ch: char, bold: bool) -> CompiledGlyph {
        if is_ignorable_control_char(ch) {
            return CompiledGlyph::empty(0, 0.0, false);
        }
        let fidx = family_index(family);
        let face = &self.faces[fidx];
        let code = ch as u32;
        if (ASCII_START..=ASCII_END).contains(&code) {
            let idx = (code - ASCII_START) as usize;
            return if bold {
                face.ascii_bold[idx]
            } else {
                face.ascii_regular[idx]
            };
        }

        let precompiled = if bold {
            &face.symbols_bold
        } else {
            &face.symbols_regular
        };
        if let Some(&glyph) = precompiled.get(&ch) {
            return glyph;
        }

        let notdef = if bold {
            face.notdef_bold
        } else {
            face.notdef_regular
        };
        let miss_face_idx = fidx * 2 + usize::from(bold);
        let miss_slot = (code as usize) & (MISSING_GLYPH_CACHE_SLOTS - 1);

        // Fast read-lock check for previously on-demand compiled or known-missing characters.
        {
            let guard = self.dynamic.read().expect("SlugFontAtlas lock poisoned");
            let map = if bold {
                &guard.extra_bold[fidx]
            } else {
                &guard.extra_regular[fidx]
            };
            if let Some(&glyph) = map.get(&ch) {
                return glyph;
            }
            if ch != '\0' && guard.missing_cache[miss_face_idx][miss_slot] == ch {
                return notdef;
            }
        }

        // Cold path: compile on demand under write lock with bounded cache capacity.
        let mut guard = self.dynamic.write().expect("SlugFontAtlas lock poisoned");
        let existing = if bold {
            guard.extra_bold[fidx].get(&ch).copied()
        } else {
            guard.extra_regular[fidx].get(&ch).copied()
        };
        if let Some(glyph) = existing {
            return glyph;
        }
        if ch != '\0' && guard.missing_cache[miss_face_idx][miss_slot] == ch {
            return notdef;
        }
        let face_map_len = if bold {
            guard.extra_bold[fidx].len()
        } else {
            guard.extra_regular[fidx].len()
        };
        if face_map_len >= MAX_DYNAMIC_EXTRA_GLYPHS_PER_FACE {
            return notdef;
        }

        let (bytes, metrics) = if bold {
            (face.bold_bytes, &face.metrics_bold)
        } else {
            (face.regular_bytes, &face.metrics_regular)
        };
        let peer_idx = 1 - fidx;
        let peer = &self.faces[peer_idx];
        let (p_bytes, p_metrics, p_symbols) = if bold {
            (peer.bold_bytes, &peer.metrics_bold, &peer.symbols_bold)
        } else {
            (
                peer.regular_bytes,
                &peer.metrics_regular,
                &peer.symbols_regular,
            )
        };

        let compiled = FontRef::new(bytes)
            .ok()
            .and_then(|font| {
                let gid = font.charmap().map(ch).filter(|&g| g != GlyphId::NOTDEF)?;
                let g = guard.builder.compile_glyph(&font, metrics, gid, false);
                (!g.is_missing).then_some(g)
            })
            .or_else(|| {
                let cached_peer = p_symbols
                    .get(&ch)
                    .copied()
                    .filter(|g| !g.is_missing)
                    .or_else(|| {
                        let p_extra = if bold {
                            &guard.extra_bold[peer_idx]
                        } else {
                            &guard.extra_regular[peer_idx]
                        };
                        p_extra.get(&ch).copied().filter(|g| !g.is_missing)
                    });
                if let Some(peer_g) = cached_peer {
                    let g = guard.builder.retarget_glyph(peer_g, p_metrics, metrics);
                    return (!g.is_missing).then_some(g);
                }
                let peer_g = FontRef::new(p_bytes).ok().and_then(|font| {
                    let gid = font.charmap().map(ch).filter(|&g| g != GlyphId::NOTDEF)?;
                    let g = guard.builder.compile_glyph(&font, p_metrics, gid, false);
                    (!g.is_missing).then_some(g)
                })?;
                let peer_map = if bold {
                    &mut guard.extra_bold[peer_idx]
                } else {
                    &mut guard.extra_regular[peer_idx]
                };
                if peer_map.len() < MAX_DYNAMIC_EXTRA_GLYPHS_PER_FACE {
                    peer_map.insert(ch, peer_g);
                }
                let g = guard.builder.retarget_glyph(peer_g, p_metrics, metrics);
                (!g.is_missing).then_some(g)
            });

        match compiled {
            Some(g) => {
                if bold {
                    guard.extra_bold[fidx].insert(ch, g);
                } else {
                    guard.extra_regular[fidx].insert(ch, g);
                }
                self.curves_len
                    .store(guard.builder.curves.len(), Ordering::Release);
                self.bands_len
                    .store(guard.builder.bands.len(), Ordering::Release);
                g
            }
            None => {
                if ch != '\0' {
                    guard.missing_cache[miss_face_idx][miss_slot] = ch;
                }
                notdef
            }
        }
    }

    /// Look up `ch` for the default `Intel One Mono` face and `bold` weight.
    #[inline]
    pub fn ensure_char(&self, ch: char, bold: bool) -> CompiledGlyph {
        self.ensure_char_for(FontFamily::default(), ch, bold)
    }

    /// Return the first character in `text` that has no native glyph in `(family, bold)`.
    pub fn first_missing_glyph_for(
        &self,
        family: FontFamily,
        text: &str,
        bold: bool,
    ) -> Option<char> {
        for ch in text.chars() {
            if is_ignorable_control_char(ch) {
                continue;
            }
            if self.ensure_char_for(family, ch, bold).is_missing {
                return Some(ch);
            }
        }
        None
    }

    /// Return the first character in `text` that has no native glyph in the default face.
    #[inline]
    pub fn first_missing_glyph(&self, text: &str, bold: bool) -> Option<char> {
        self.first_missing_glyph_for(FontFamily::default(), text, bold)
    }

    /// Lock-free atomic snapshot of `(curves_len, bands_len)` for GPU upload watermark checks.
    #[inline]
    pub fn buffer_lengths(&self) -> (usize, usize) {
        (
            self.curves_len.load(Ordering::Acquire),
            self.bands_len.load(Ordering::Acquire),
        )
    }

    /// Borrow the underlying `(curves, bands)` slices under a shared read lock.
    pub fn with_buffers<R>(&self, f: impl FnOnce(&[SlugCurve], &[u32]) -> R) -> R {
        let guard = self.dynamic.read().expect("SlugFontAtlas lock poisoned");
        f(&guard.builder.curves, &guard.builder.bands)
    }
}

/// Process-wide shared embedded `SlugFontAtlas` used by `DisplayList` and `GpuRenderer`.
pub fn global_slug_atlas() -> &'static SlugFontAtlas {
    static ATLAS: OnceLock<SlugFontAtlas> = OnceLock::new();
    ATLAS.get_or_init(SlugFontAtlas::new_embedded)
}

/// Compute Lengyel's 4-bit root eligibility code from the signs of `(y1, y2, y3)`.
#[inline]
pub fn calc_root_code_cpu(y1: f32, y2: f32, y3: f32) -> u32 {
    let i1 = y1.to_bits() >> 31;
    let i2 = y2.to_bits() >> 30;
    let i3 = y3.to_bits() >> 29;
    let mut shift = (i2 & 2) | (i1 & !2);
    shift = (i3 & 4) | (shift & !4);
    (0x2E74_u32 >> shift) & 0x0101
}

/// NaN/Inf-safe CPU mirror of `slug.wgsl::solve_horiz_poly`.
#[inline]
pub fn solve_horiz_poly_cpu(p01: [f32; 4], p2: [f32; 2]) -> [f32; 2] {
    let ax = p01[0] - p01[2] * 2.0 + p2[0];
    let ay = p01[1] - p01[3] * 2.0 + p2[1];
    let bx = p01[0] - p01[2];
    let by = p01[1] - p01[3];

    let (t1, t2) = if ay.abs() < LINEAR_POLY_EPS {
        let t = if by.abs() < LINEAR_SLOPE_EPS {
            0.0
        } else {
            p01[1] * (0.5 / by)
        };
        (t, t)
    } else {
        let ra = 1.0 / ay;
        let d = (by * by - ay * p01[1]).max(0.0).sqrt();
        ((by - d) * ra, (by + d) * ra)
    };
    [
        (ax * t1 - bx * 2.0) * t1 + p01[0],
        (ax * t2 - bx * 2.0) * t2 + p01[0],
    ]
}

/// NaN/Inf-safe CPU mirror of `slug.wgsl::solve_vert_poly`.
#[inline]
pub fn solve_vert_poly_cpu(p01: [f32; 4], p2: [f32; 2]) -> [f32; 2] {
    let ax = p01[0] - p01[2] * 2.0 + p2[0];
    let ay = p01[1] - p01[3] * 2.0 + p2[1];
    let bx = p01[0] - p01[2];
    let by = p01[1] - p01[3];

    let (t1, t2) = if ax.abs() < LINEAR_POLY_EPS {
        let t = if bx.abs() < LINEAR_SLOPE_EPS {
            0.0
        } else {
            p01[0] * (0.5 / bx)
        };
        (t, t)
    } else {
        let ra = 1.0 / ax;
        let d = (bx * bx - ax * p01[0]).max(0.0).sqrt();
        ((bx - d) * ra, (bx + d) * ra)
    };
    [
        (ay * t1 - by * 2.0) * t1 + p01[1],
        (ay * t2 - by * 2.0) * t2 + p01[1],
    ]
}

/// Reference CPU mirror of `slug.wgsl`'s Lengyel weighted-average `eval_slug_coverage`.
pub fn eval_slug_coverage_cpu(
    curves: &[SlugCurve],
    bands: &[u32],
    glyph: CompiledGlyph,
    em_pos: [f32; 2],
    pixels_per_em: [f32; 2],
) -> f32 {
    if !glyph.has_outline() {
        return 0.0;
    }
    let band_base = glyph.band_offset as usize;
    let band_count = glyph.band_count as usize;
    let [min_x, min_y, max_x, max_y] = glyph.em_rect;
    let span_x = (max_x - min_x).max(BAND_MIN_SPAN_EM);
    let span_y = (max_y - min_y).max(BAND_MIN_SPAN_EM);

    let uv_x = ((em_pos[0] - min_x) / span_x).clamp(0.0, BAND_UV_MAX);
    let uv_y = ((em_pos[1] - min_y) / span_y).clamp(0.0, BAND_UV_MAX);
    let h_idx = (uv_y * band_count as f32) as usize;
    let v_idx = (uv_x * band_count as f32) as usize;

    // 1. Horizontal (+X) ray winding accumulation
    let h_hdr = bands[band_base + h_idx];
    let h_start = band_base + (h_hdr & BAND_HEADER_OFFSET_MASK) as usize;
    let h_len = (h_hdr >> BAND_HEADER_COUNT_SHIFT) as usize;
    let mut x_cov = 0.0_f32;
    let mut x_wgt = 0.0_f32;

    for i in 0..h_len {
        let cid = bands[h_start + i] as usize;
        let c = curves[cid];
        let p01 = [
            c.p01[0] - em_pos[0],
            c.p01[1] - em_pos[1],
            c.p01[2] - em_pos[0],
            c.p01[3] - em_pos[1],
        ];
        let p2 = [c.p2_pad[0] - em_pos[0], c.p2_pad[1] - em_pos[1]];

        if p01[0].max(p01[2]).max(p2[0]) * pixels_per_em[0] < -0.5 {
            break;
        }
        let code = calc_root_code_cpu(p01[1], p01[3], p2[1]);
        if code != 0 {
            let r = solve_horiz_poly_cpu(p01, p2);
            let rx = r[0] * pixels_per_em[0];
            let ry = r[1] * pixels_per_em[0];
            if (code & 1) != 0 {
                x_cov += (rx + 0.5).clamp(0.0, 1.0);
                x_wgt = x_wgt.max((1.0 - rx.abs() * 2.0).clamp(0.0, 1.0));
            }
            if code > 1 {
                x_cov -= (ry + 0.5).clamp(0.0, 1.0);
                x_wgt = x_wgt.max((1.0 - ry.abs() * 2.0).clamp(0.0, 1.0));
            }
        }
    }

    // 2. Vertical (+Y) ray winding accumulation
    let v_hdr = bands[band_base + band_count + v_idx];
    let v_start = band_base + (v_hdr & BAND_HEADER_OFFSET_MASK) as usize;
    let v_len = (v_hdr >> BAND_HEADER_COUNT_SHIFT) as usize;
    let mut y_cov = 0.0_f32;
    let mut y_wgt = 0.0_f32;

    for j in 0..v_len {
        let cid = bands[v_start + j] as usize;
        let c = curves[cid];
        let p01 = [
            c.p01[0] - em_pos[0],
            c.p01[1] - em_pos[1],
            c.p01[2] - em_pos[0],
            c.p01[3] - em_pos[1],
        ];
        let p2 = [c.p2_pad[0] - em_pos[0], c.p2_pad[1] - em_pos[1]];

        if p01[1].max(p01[3]).max(p2[1]) * pixels_per_em[1] < -0.5 {
            break;
        }
        let code = calc_root_code_cpu(p01[0], p01[2], p2[0]);
        if code != 0 {
            let r = solve_vert_poly_cpu(p01, p2);
            let rx = r[0] * pixels_per_em[1];
            let ry = r[1] * pixels_per_em[1];
            if (code & 1) != 0 {
                y_cov -= (rx + 0.5).clamp(0.0, 1.0);
                y_wgt = y_wgt.max((1.0 - rx.abs() * 2.0).clamp(0.0, 1.0));
            }
            if code > 1 {
                y_cov += (ry + 0.5).clamp(0.0, 1.0);
                y_wgt = y_wgt.max((1.0 - ry.abs() * 2.0).clamp(0.0, 1.0));
            }
        }
    }

    let weighted =
        (x_cov * x_wgt + y_cov * y_wgt).abs() / (x_wgt + y_wgt).max(COVERAGE_WEIGHT_FLOOR);
    weighted.max(x_cov.abs().min(y_cov.abs())).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_curve_is_exactly_32_bytes_and_skrifa_metrics_match_across_weights() {
        assert_eq!(std::mem::size_of::<SlugCurve>(), 32);
        let atlas = SlugFontAtlas::new_embedded();
        let reg = atlas.metrics(false);
        let bold = atlas.metrics(true);

        assert!(reg.units_per_em >= 1000);
        assert_eq!(reg.units_per_em, bold.units_per_em);
        assert!(
            (reg.advance_em - bold.advance_em).abs() < 1e-6,
            "Regular ({}) and Bold ({}) monospace advance_em must match identically",
            reg.advance_em,
            bold.advance_em
        );
        assert!(reg.ascent_em > 0.7 && reg.descent_em < -0.15 && reg.cap_height_em > 0.5);

        for code in ASCII_START..=ASCII_END {
            let ch = char::from_u32(code).unwrap();
            let g_reg = atlas.ensure_char(ch, false);
            let g_bold = atlas.ensure_char(ch, true);
            assert!(!g_reg.is_missing && !g_bold.is_missing);
            assert!(
                (g_reg.advance_em - reg.advance_em).abs() < 1e-5,
                "Regular {ch:?} advance drift: {} vs {}",
                g_reg.advance_em,
                reg.advance_em
            );
            assert!(
                (g_bold.advance_em - bold.advance_em).abs() < 1e-5,
                "Bold {ch:?} advance drift: {} vs {}",
                g_bold.advance_em,
                bold.advance_em
            );
            if ch != ' ' {
                assert!(
                    g_reg.has_outline() && g_bold.has_outline(),
                    "printable ASCII {ch:?} must compile to non-empty Slug outline"
                );
            } else {
                assert!(!g_reg.has_outline() && !g_bold.has_outline());
            }
        }
    }

    #[test]
    fn zero_ligatures_and_full_cadence_symbol_and_icon_coverage() {
        let atlas = SlugFontAtlas::new_embedded();

        for seq in ["-/=", "!=", "->", "=>", "<=", ">=", "</>", "..."] {
            for bold in [false, true] {
                let glyphs: Vec<CompiledGlyph> =
                    seq.chars().map(|c| atlas.ensure_char(c, bold)).collect();
                assert_eq!(glyphs.len(), seq.chars().count());
                assert!(glyphs.iter().all(|g| !g.is_missing && g.has_outline()));
                let total_adv: f32 = glyphs.iter().map(|g| g.advance_em).sum();
                let expected = seq.chars().count() as f32 * atlas.metrics(bold).advance_em;
                assert!((total_adv - expected).abs() < 1e-5);
            }
        }

        // Core Cadence UI Unicode symbol vocabulary must resolve natively with non-empty outlines.
        let required_symbols = "·→↪›▸●○▏⌥✓–—…←↑↓↕−≤≥■□▲▶▼◀◆◇◈◉♭♯°±Δ∥↩↔∾✶§‡⊘⚠×≠¹²³⁴⁵⁶⁷⁸⁹╰╯∞";
        for family in [FontFamily::IntelOneMono, FontFamily::JetBrainsMono] {
            for bold in [false, true] {
                for ch in required_symbols.chars() {
                    let g = atlas.ensure_char_for(family, ch, bold);
                    assert!(
                        !g.is_missing && g.has_outline(),
                        "{family:?} symbol {ch:?} (U+{:04X}, bold={bold}) missing or empty outline",
                        ch as u32
                    );
                }
            }
        }

        let warn = atlas.ensure_char('⚠', false);
        assert!(warn.has_outline());
        assert_eq!(warn.band_count, BAND_COUNT as u32);
    }

    #[test]
    fn on_demand_unicode_compilation_increments_watermarks_cleanly() {
        let atlas = SlugFontAtlas::new_embedded();
        let (c0, b0) = atlas.buffer_lengths();
        let g1 = atlas.ensure_char('é', false);
        assert!(!g1.is_missing && g1.has_outline());
        let (c1, b1) = atlas.buffer_lengths();
        assert!(c1 > c0 && b1 > b0);

        let g2 = atlas.ensure_char('é', false);
        assert_eq!(g1, g2);
        assert_eq!(atlas.buffer_lengths(), (c1, b1));
    }

    #[test]
    fn bands_sort_descending_by_max_coord_and_cull_degenerates() {
        let atlas = SlugFontAtlas::new_embedded();
        atlas.with_buffers(|curves, bands| {
            for ch in ['0', '8', 'B', '@', 'H', 'I', 'W', 'g', 'Q'] {
                let g = atlas.ensure_char(ch, false);
                assert!(g.has_outline());
                let base = g.band_offset as usize;
                let n = g.band_count as usize;
                assert_eq!(n, BAND_COUNT);

                for h in 0..n {
                    let hdr = bands[base + h];
                    let start = base + (hdr & 0xFFFF) as usize;
                    let len = (hdr >> 16) as usize;
                    let mut prev_max_x = f32::INFINITY;
                    for i in 0..len {
                        let c = curves[bands[start + i] as usize];
                        let mx = c.max_x();
                        assert!(
                            mx <= prev_max_x + 1e-6,
                            "H-band {h} of {ch:?} not sorted descending by max_x: {mx} > {prev_max_x}"
                        );
                        prev_max_x = mx;
                        let horiz_deg = (c.p0()[1] - c.p1()[1]).abs() < 1e-7
                            && (c.p1()[1] - c.p2()[1]).abs() < 1e-7;
                        assert!(
                            !horiz_deg,
                            "H-band {h} of {ch:?} must cull degenerate horizontal curves"
                        );
                    }
                }

                for v in 0..n {
                    let hdr = bands[base + n + v];
                    let start = base + (hdr & 0xFFFF) as usize;
                    let len = (hdr >> 16) as usize;
                    let mut prev_max_y = f32::INFINITY;
                    for j in 0..len {
                        let c = curves[bands[start + j] as usize];
                        let my = c.max_y();
                        assert!(
                            my <= prev_max_y + 1e-6,
                            "V-band {v} of {ch:?} not sorted descending by max_y: {my} > {prev_max_y}"
                        );
                        prev_max_y = my;
                        let vert_deg = (c.p0()[0] - c.p1()[0]).abs() < 1e-7
                            && (c.p1()[0] - c.p2()[0]).abs() < 1e-7;
                        assert!(
                            !vert_deg,
                            "V-band {v} of {ch:?} must cull degenerate vertical curves"
                        );
                    }
                }
            }
        });
    }

    #[test]
    fn cw_ccw_winding_compound_holes_and_stem_outer_edge_aa_are_exact() {
        let mut builder = SlugBuilder::default();
        let cw_rect = [
            SlugCurve::new([0.2, 0.1], [0.2, 0.5], [0.2, 0.9]),
            SlugCurve::new([0.2, 0.9], [0.5, 0.9], [0.8, 0.9]),
            SlugCurve::new([0.8, 0.9], [0.8, 0.5], [0.8, 0.1]),
            SlugCurve::new([0.8, 0.1], [0.5, 0.1], [0.2, 0.1]),
        ];
        let ccw_rect = [
            SlugCurve::new([0.2, 0.1], [0.5, 0.1], [0.8, 0.1]),
            SlugCurve::new([0.8, 0.1], [0.8, 0.5], [0.8, 0.9]),
            SlugCurve::new([0.8, 0.9], [0.5, 0.9], [0.2, 0.9]),
            SlugCurve::new([0.2, 0.9], [0.2, 0.5], [0.2, 0.1]),
        ];
        let g_cw = builder.pack_curves(1, 1.0, &cw_rect, [0.2, 0.1, 0.8, 0.9], false);
        let g_ccw = builder.pack_curves(2, 1.0, &ccw_rect, [0.2, 0.1, 0.8, 0.9], false);

        let ppm = [20.0, 20.0];
        for g in [g_cw, g_ccw] {
            let inside =
                eval_slug_coverage_cpu(&builder.curves, &builder.bands, g, [0.5, 0.5], ppm);
            assert!(
                inside >= 0.99,
                "interior must evaluate >= 0.99, got {inside}"
            );

            let outside =
                eval_slug_coverage_cpu(&builder.curves, &builder.bands, g, [0.05, 0.5], ppm);
            assert!(outside <= 1e-4, "exterior must evaluate 0.0, got {outside}");

            let eps = 0.25 / ppm[0];
            for (label, pos) in [
                ("left outer", [0.2 - eps, 0.5]),
                ("right outer", [0.8 + eps, 0.5]),
                ("bottom outer", [0.5, 0.1 - eps]),
                ("top outer", [0.5, 0.9 + eps]),
            ] {
                let cov = eval_slug_coverage_cpu(&builder.curves, &builder.bands, g, pos, ppm);
                assert!(
                    (cov - 0.25).abs() < 0.02,
                    "{label} AA expected ~0.25, got {cov}"
                );
            }
        }

        let atlas = SlugFontAtlas::new_embedded();
        atlas.with_buffers(|curves, bands| {
            let ppm = [64.0, 64.0];
            for ch in ['0', '8', 'B', '@'] {
                let g = atlas.ensure_char(ch, false);
                let [x0, y0, x1, y1] = g.em_rect;
                let mut inside_hits = 0usize;
                let mut hole_hits = 0usize;
                for iy in 2..23 {
                    for ix in 2..23 {
                        let px = x0 + (x1 - x0) * (ix as f32 / 24.0);
                        let py = y0 + (y1 - y0) * (iy as f32 / 24.0);
                        let cov = eval_slug_coverage_cpu(curves, bands, g, [px, py], ppm);
                        assert!(cov.is_finite(), "NaN coverage on {ch:?} at ({px}, {py})");
                        if cov >= 0.98 {
                            inside_hits += 1;
                        } else if cov <= 0.01 && (8..=16).contains(&ix) && (6..=18).contains(&iy) {
                            hole_hits += 1;
                        }
                    }
                }
                assert!(
                    inside_hits >= 20,
                    "compound glyph {ch:?} should have solid interior stroke hits (got {inside_hits})"
                );
                assert!(
                    hole_hits >= 1,
                    "compound glyph {ch:?} should have clear interior hole pixels (got {hole_hits})"
                );
                let ext = eval_slug_coverage_cpu(curves, bands, g, [x0 - 0.5, y0 - 0.5], ppm);
                assert_eq!(ext, 0.0, "exterior of {ch:?} must be 0.0");
            }

            let warn = atlas.ensure_char('⚠', false);
            let m = atlas.metrics(false);
            let s = m.cap_height_em;
            let xoff = (m.advance_em - s) * 0.5;
            let to_em = |u: f32, v: f32| [xoff + u * s, v * s];
            let wall = eval_slug_coverage_cpu(curves, bands, warn, to_em(0.28, 0.25), ppm);
            let hole = eval_slug_coverage_cpu(curves, bands, warn, to_em(0.50, 0.52), ppm);
            let outside = eval_slug_coverage_cpu(curves, bands, warn, to_em(0.05, 0.85), ppm);
            assert!(
                wall >= 0.98,
                "warning triangle wall must be solid, got {wall}"
            );
            assert!(
                hole <= 0.01,
                "warning exclamation stem hole must be 0.0, got {hole}"
            );
            assert!(
                outside <= 0.01,
                "warning corner exterior must be 0.0, got {outside}"
            );
        });
    }

    #[test]
    fn dual_font_families_compile_distinct_outlines_exact_metrics_and_full_symbol_coverage() {
        let atlas = SlugFontAtlas::new_embedded();
        for family in [FontFamily::JetBrainsMono, FontFamily::IntelOneMono] {
            let reg = atlas.metrics_for(family, false);
            let bold = atlas.metrics_for(family, true);
            assert!(reg.units_per_em >= 1000);
            assert_eq!(reg.units_per_em, bold.units_per_em);
            assert!(
                (reg.advance_em - bold.advance_em).abs() < 1e-6,
                "{family:?}: Regular ({}) and Bold ({}) advance_em must match",
                reg.advance_em,
                bold.advance_em
            );
            assert!(atlas
                .first_missing_glyph_for(family, "Verse¹ · § ⊘ ‡ ⚠ · 122 BPM · -/= -> </>", false)
                .is_none());
        }

        let jb_g = atlas.ensure_char_for(FontFamily::JetBrainsMono, 'g', false);
        let io_g = atlas.ensure_char_for(FontFamily::IntelOneMono, 'g', false);
        assert_ne!(jb_g.band_offset, io_g.band_offset);
        assert_ne!(jb_g.em_rect, io_g.em_rect);

        let io_e_acute = atlas.ensure_char_for(FontFamily::IntelOneMono, 'é', false);
        assert!(!io_e_acute.is_missing && io_e_acute.has_outline());
    }

    #[test]
    fn pack_curves_bounds_control_chars_fallback_scaling_and_negative_cache_are_bounded() {
        let atlas = SlugFontAtlas::new_embedded();

        // 1. Control characters and zero-width formatters never trigger missing-glyph tofu or advance.
        for ctrl in [
            '\u{0000}', '\u{0007}', '\u{001B}', '\u{007F}', '\u{200B}', '\u{FEFF}',
        ] {
            let g = atlas.ensure_char(ctrl, false);
            assert!(!g.is_missing);
            assert!(!g.has_outline());
            assert_eq!(g.advance_em, 0.0);
        }
        assert!(atlas
            .first_missing_glyph("Clean\u{200B}\u{FEFF}\u{007F}Label", false)
            .is_none());

        // 2. Thousands of unmapped Unicode codepoints never grow extra_regular HashMap unboundedly.
        let (c_before, b_before) = atlas.buffer_lengths();
        for code in 0x1F600u32..0x1F800u32 {
            if let Some(ch) = char::from_u32(code) {
                let g = atlas.ensure_char(ch, false);
                assert!(g.is_missing);
            }
        }
        assert_eq!(
            atlas.buffer_lengths(),
            (c_before, b_before),
            "unmapped codepoints must not append duplicate curves/bands"
        );
        {
            let guard = atlas.dynamic.read().unwrap();
            assert!(
                guard.extra_regular[family_index(FontFamily::default())].is_empty(),
                "unmapped codepoints must use bounded missing_cache instead of growing extra_regular"
            );
        }

        // 3. Cross-family retarget_glyph scales height and centers horizontally across metrics.
        let mut builder = SlugBuilder::with_capacity(8, 32);
        let src_m = *atlas.metrics_for(FontFamily::JetBrainsMono, false);
        let dst_m = *atlas.metrics_for(FontFamily::IntelOneMono, false);
        let src_icon = builder.compile_unit_quads(&warning_unit_quads(), &src_m);
        let dst_icon = builder.retarget_glyph(src_icon, &src_m, &dst_m);
        let src_h = src_icon.em_rect[3] - src_icon.em_rect[1];
        let dst_h = dst_icon.em_rect[3] - dst_icon.em_rect[1];
        let expected_scale = dst_m.cap_height_em / src_m.cap_height_em;
        assert!(
            ((dst_h / src_h) - expected_scale).abs() < 1e-3,
            "retarget_glyph must scale cap height ({dst_h}/{src_h} vs {expected_scale})"
        );
        let dst_center_x = (dst_icon.em_rect[0] + dst_icon.em_rect[2]) * 0.5;
        assert!(
            (dst_center_x - dst_m.advance_em * 0.5).abs() < 0.02,
            "retarget_glyph must center glyph in destination cell: center={dst_center_x}, half_adv={}",
            dst_m.advance_em * 0.5
        );

        // 4. Release-mode band overflow returns empty missing glyph safely without truncation or panic.
        let mut overflow_builder = SlugBuilder::with_capacity(0, 0);
        let huge_curve = SlugCurve::new([0.0, 0.0], [0.5, 0.5], [1.0, 1.0]);
        let too_many = vec![huge_curve; (BAND_HEADER_OFFSET_MASK as usize) + 2];
        let safe = overflow_builder.pack_curves(42, 0.6, &too_many, [0.0, 0.0, 1.0, 1.0], false);
        assert!(safe.is_missing && !safe.has_outline());
        assert!(overflow_builder.curves.is_empty());
    }

    #[test]
    fn static_chrome_and_precompiled_symbols_have_zero_missing_glyphs_across_all_families() {
        let atlas = SlugFontAtlas::new_embedded();
        let chrome_samples = [
            PRECOMPILED_SYMBOLS,
            "● Follow",
            "○ Follow",
            "Follow",
            "?",
            "×",
            "▾",
            "◀",
            "▶",
            "↗",
            "§ Form",
            "⊕",
            "RIFF CUE ✓",
            "SPLIT ÷3 ╰3╯",
        ];
        for family in [FontFamily::IntelOneMono, FontFamily::JetBrainsMono] {
            for bold in [false, true] {
                for sample in chrome_samples {
                    for ch in sample.chars() {
                        if ch == ' ' {
                            continue;
                        }
                        let g = atlas.ensure_char_for(family, ch, bold);
                        assert!(
                            !g.is_missing && g.has_outline(),
                            "missing glyph U+{:04X} ('{ch}') in {family:?} (bold={bold}) from sample {sample:?}",
                            ch as u32
                        );
                    }
                }
            }
        }
    }
}
