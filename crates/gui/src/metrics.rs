//! Single-source-of-truth font-derived typography tokens and viewport-scaled UI metrics.
//!
//! All character widths, line heights, and spacing scales derive directly from `skrifa`
//! [`FontMetrics`] and the user's `ui_scale` (`0.85..=1.50`), eliminating hardcoded
//! advance ratios across layout, badges, and truncation.

use crate::display::Rect;
use crate::font::{global_slug_atlas, FontMetrics};
pub use cadence_app::view::{FontFamily, UI_SCALE_DEFAULT, UI_SCALE_MAX, UI_SCALE_MIN};

/// Base typographic ramp at `ui_scale = 1.0` (logical px/em).
const BASE_TITLE_PX: f32 = 14.5;
const BASE_BODY_PX: f32 = 12.5;
const BASE_SMALL_PX: f32 = 11.0;
const BASE_CAPTION_PX: f32 = 10.25;
const BASE_MICRO_PX: f32 = 9.5;
const BASE_NANO_PX: f32 = 8.25;

/// Viewport compactness thresholds and density floor.
const COMPACT_VIEWPORT_MIN_W: f32 = 1000.0;
const COMPACT_VIEWPORT_MIN_H: f32 = 640.0;
const COMPACT_DENSITY_SCALE: f32 = 0.92;

/// Base chrome, workspace, ribbon, padding, and control heights at `ui_scale = 1.0` with viewport caps/floors.
pub const LAYOUT_GAP: f32 = 6.0;
const BASE_TOP_CHROME_H: f32 = 36.0;
const TOP_CHROME_MAX_VIEWPORT_RATIO: f32 = 0.10;
const BASE_BOTTOM_CHROME_H: f32 = 24.0;
const BOTTOM_CHROME_MAX_VIEWPORT_RATIO: f32 = 0.08;
const BASE_TRAIL_H: f32 = 22.0;
const TRAIL_MAX_VIEWPORT_RATIO: f32 = 0.08;
const BASE_OUTPUT_H: f32 = 104.0;
const OUTPUT_MAX_VIEWPORT_RATIO: f32 = 0.26;
const BASE_RIBBON_H: f32 = 38.0;
const RIBBON_MAX_VIEWPORT_RATIO: f32 = 0.14;

const BASE_PAD_XS: f32 = 4.0;
const MIN_PAD_XS: f32 = 2.0;
const BASE_PAD_SM: f32 = 8.0;
const MIN_PAD_SM: f32 = 4.0;
const BASE_PAD_MD: f32 = 12.0;
const MIN_PAD_MD: f32 = 6.0;
const BASE_PAD_LG: f32 = 18.0;
const MIN_PAD_LG: f32 = 10.0;

const ROW_PAD_Y: f32 = 10.0;
const MIN_ROW_H: f32 = 22.0;
const PILL_PAD_Y: f32 = 4.0;
const MIN_PILL_H: f32 = 18.0;
const MIN_CHAR_WIDTH_PX: f32 = 1.0;

/// Semantic typographic size ramp and exact `skrifa`-derived monospace advance ratio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontTokens {
    pub family: &'static str,
    pub ui_scale: f32,
    pub title: f32,
    pub body: f32,
    pub small: f32,
    pub caption: f32,
    pub micro: f32,
    pub nano: f32,
    pub mono_advance_ratio: f32,
    pub line_height_em: f32,
}

impl FontTokens {
    /// Derive [`FontTokens`] directly from parsed `skrifa` [`FontMetrics`] and `ui_scale`
    /// for the default `Intel One Mono` family.
    pub fn from_metrics(metrics: &FontMetrics, ui_scale: f32) -> Self {
        Self::from_family(FontFamily::default(), metrics, ui_scale)
    }

    /// Derive [`FontTokens`] for a specific embedded [`FontFamily`] and `ui_scale`.
    pub fn from_family(family: FontFamily, metrics: &FontMetrics, ui_scale: f32) -> Self {
        let s = sanitize_ui_scale(ui_scale);
        Self {
            family: family.label(),
            ui_scale: s,
            title: BASE_TITLE_PX * s,
            body: BASE_BODY_PX * s,
            small: BASE_SMALL_PX * s,
            caption: BASE_CAPTION_PX * s,
            micro: BASE_MICRO_PX * s,
            nano: BASE_NANO_PX * s,
            mono_advance_ratio: metrics.advance_em,
            line_height_em: metrics.line_height_em,
        }
    }

    #[inline]
    pub fn line_height(self, size: f32) -> f32 {
        (size * self.line_height_em).ceil().max(1.0)
    }

    /// Exact single-cell monospace advance width in logical pixels at `font_size`.
    #[inline]
    pub fn char_width(self, font_size: f32) -> f32 {
        (font_size * self.mono_advance_ratio).max(0.0)
    }
}

/// Spacing and control heights measured at the active typography density.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpaceTokens {
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    pub gap: f32,
    pub row_h: f32,
    pub pill_h: f32,
}

impl SpaceTokens {
    pub fn for_font(font: FontTokens) -> Self {
        let scale = font.ui_scale;
        let line_h = font.line_height(font.body);
        Self {
            xs: (BASE_PAD_XS * scale).round().max(MIN_PAD_XS),
            sm: (BASE_PAD_SM * scale).round().max(MIN_PAD_SM),
            md: (BASE_PAD_MD * scale).round().max(MIN_PAD_MD),
            lg: (BASE_PAD_LG * scale).round().max(MIN_PAD_LG),
            gap: (LAYOUT_GAP * scale).round(),
            row_h: (line_h + ROW_PAD_Y * scale).round().max(MIN_ROW_H),
            pill_h: (line_h + PILL_PAD_Y * scale).round().max(MIN_PILL_H),
        }
    }
}

/// Complete viewport-calibrated typography & spacing metrics derived from `skrifa` [`FontMetrics`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiMetrics {
    pub viewport: Rect,
    pub ui_scale: f32,
    pub font_family: FontFamily,
    pub font: FontTokens,
    pub font_metrics: FontMetrics,
    pub ascent_em: f32,
    pub descent_em: f32,
    pub leading_em: f32,
    pub cap_height_em: f32,
    pub advance_em: f32,
    pub line_height_em: f32,
    pub top_chrome_h: f32,
    pub bottom_chrome_h: f32,
    pub trail_h: f32,
    pub output_h: f32,
    pub ribbon_h: f32,
    pub pad_xs: f32,
    pub pad_sm: f32,
    pub pad_md: f32,
    pub pad_lg: f32,
    pub row_h: f32,
    pub pill_h: f32,
}

/// Shared scale for pane capacity estimates and actual content geometry.
pub(crate) fn effective_ui_scale(viewport: Rect, ui_scale: f32) -> f32 {
    let compact = viewport.w < COMPACT_VIEWPORT_MIN_W || viewport.h < COMPACT_VIEWPORT_MIN_H;
    let density = if compact { COMPACT_DENSITY_SCALE } else { 1.0 };
    (sanitize_ui_scale(ui_scale) * density).clamp(UI_SCALE_MIN, UI_SCALE_MAX)
}

impl UiMetrics {
    /// Compute viewport-aware UI metrics for the embedded [`FontFamily`] and user `ui_scale`.
    pub fn for_family(viewport: Rect, ui_scale: f32, font_family: FontFamily) -> Self {
        let fm = global_slug_atlas().metrics_for(font_family, false);
        Self::for_viewport_with_family(viewport, ui_scale, font_family, fm)
    }

    /// Compute viewport-aware UI metrics from `viewport`, user `ui_scale` (`0.85..=1.50`),
    /// and exact `skrifa`-extracted `font_metrics` (defaulting to `Intel One Mono`).
    pub fn for_viewport(viewport: Rect, ui_scale: f32, font_metrics: &FontMetrics) -> Self {
        Self::for_viewport_with_family(viewport, ui_scale, FontFamily::default(), font_metrics)
    }

    /// Compute viewport-aware UI metrics for an explicit [`FontFamily`] and [`FontMetrics`].
    pub fn for_viewport_with_family(
        viewport: Rect,
        ui_scale: f32,
        font_family: FontFamily,
        font_metrics: &FontMetrics,
    ) -> Self {
        let s = sanitize_ui_scale(ui_scale);
        let eff_scale = effective_ui_scale(viewport, s);

        let font = FontTokens::from_family(font_family, font_metrics, eff_scale);
        let space = SpaceTokens::for_font(font);

        let (top_chrome_h, bottom_chrome_h, trail_h, output_h) =
            scaled_chrome_heights(s, viewport.h);

        Self {
            viewport,
            ui_scale: s,
            font_family,
            font,
            font_metrics: *font_metrics,
            ascent_em: font_metrics.ascent_em,
            descent_em: font_metrics.descent_em,
            leading_em: font_metrics.leading_em,
            cap_height_em: font_metrics.cap_height_em,
            advance_em: font_metrics.advance_em,
            line_height_em: font_metrics.line_height_em,
            top_chrome_h,
            bottom_chrome_h,
            trail_h,
            output_h,
            ribbon_h: (BASE_RIBBON_H * eff_scale)
                .round()
                .min(viewport.h * RIBBON_MAX_VIEWPORT_RATIO),
            pad_xs: space.xs,
            pad_sm: space.sm,
            pad_md: space.md,
            pad_lg: space.lg,
            row_h: space.row_h,
            pill_h: space.pill_h,
        }
    }

    /// Exact monospace character cell advance in logical pixels.
    #[inline]
    pub fn char_width(&self, font_size: f32) -> f32 {
        (font_size * self.advance_em).max(MIN_CHAR_WIDTH_PX)
    }

    /// Exact single-line monospace text width in logical pixels (zero shaping cache needed).
    #[inline]
    pub fn text_width(&self, text: &str, font_size: f32) -> f32 {
        let count = text.chars().count();
        if count == 0 {
            0.0
        } else {
            (count as f32 * self.char_width(font_size)).ceil()
        }
    }

    /// Exact single-line height in logical pixels delegated to the single [`FontMetrics::line_height_px`] SPOT.
    #[inline]
    pub fn line_height(&self, font_size: f32) -> f32 {
        self.font_metrics.line_height_px(font_size)
    }

    /// Bounded UI scale clamped into `[UI_SCALE_MIN, max_scale]` for dense geometric widgets
    /// so scaling stays crisp without crowding.
    #[inline]
    pub fn bounded_scale(&self, max_scale: f32) -> f32 {
        self.ui_scale
            .clamp(UI_SCALE_MIN, max_scale.clamp(UI_SCALE_MIN, UI_SCALE_MAX))
    }

    /// Maximum monospace character count that fits strictly within `avail_width_px`.
    #[inline]
    pub fn max_chars(&self, avail_width_px: f32, font_size: f32) -> usize {
        if avail_width_px <= 0.0 || !avail_width_px.is_finite() {
            return 0;
        }
        (avail_width_px / self.char_width(font_size))
            .floor()
            .max(0.0) as usize
    }
}

#[inline]
pub fn sanitize_ui_scale(ui_scale: f32) -> f32 {
    if ui_scale.is_finite() {
        ui_scale.clamp(UI_SCALE_MIN, UI_SCALE_MAX)
    } else {
        UI_SCALE_DEFAULT
    }
}

/// Authoritative SPOT for top/bottom chrome, breadcrumb trail, and pinned Output deck heights
/// scaled with `ui_scale` while keeping `ui_scale == 1.0` geometry pixel-exact.
#[inline]
pub fn scaled_chrome_heights(ui_scale: f32, viewport_h: f32) -> (f32, f32, f32, f32) {
    let s = sanitize_ui_scale(ui_scale);
    if (s - 1.0).abs() < 1e-4 {
        return (
            BASE_TOP_CHROME_H,
            BASE_BOTTOM_CHROME_H,
            BASE_TRAIL_H,
            BASE_OUTPUT_H,
        );
    }
    let vh = if viewport_h.is_finite() {
        viewport_h.max(0.0)
    } else {
        0.0
    };
    let header_h = (BASE_TOP_CHROME_H * s)
        .round()
        .min((vh * TOP_CHROME_MAX_VIEWPORT_RATIO).max(BASE_TOP_CHROME_H));
    let footer_h = (BASE_BOTTOM_CHROME_H * s)
        .round()
        .min((vh * BOTTOM_CHROME_MAX_VIEWPORT_RATIO).max(BASE_BOTTOM_CHROME_H));
    let trail_h = (BASE_TRAIL_H * s)
        .round()
        .min((vh * TRAIL_MAX_VIEWPORT_RATIO).max(BASE_TRAIL_H));
    let output_h = (BASE_OUTPUT_H * s)
        .round()
        .min((vh * OUTPUT_MAX_VIEWPORT_RATIO).max(BASE_OUTPUT_H));
    (header_h, footer_h, trail_h, output_h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::global_slug_atlas;

    #[test]
    fn ui_metrics_derives_exact_skrifa_advance_and_clamps_scale() {
        let fm = global_slug_atlas().metrics(false);
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);

        let m_def = UiMetrics::for_viewport(vp, 1.0, fm);
        assert_eq!(m_def.advance_em, fm.advance_em);
        assert_eq!(m_def.font.mono_advance_ratio, fm.advance_em);
        assert!(m_def.font.title > m_def.font.body);
        assert!(m_def.font.body > m_def.font.small);
        assert!(m_def.font.small > m_def.font.caption);
        assert!(m_def.font.caption > m_def.font.micro);
        assert!(m_def.font.micro > m_def.font.nano);

        // Scale clamping (`85%..150%`) and NaN guard.
        let m_low = UiMetrics::for_viewport(vp, 0.2, fm);
        assert!((m_low.ui_scale - UI_SCALE_MIN).abs() < 1e-6);
        let m_hi = UiMetrics::for_viewport(vp, 3.0, fm);
        assert!((m_hi.ui_scale - UI_SCALE_MAX).abs() < 1e-6);
        let m_nan = UiMetrics::for_viewport(vp, f32::NAN, fm);
        assert!((m_nan.ui_scale - UI_SCALE_DEFAULT).abs() < 1e-6);

        // Monotonic scaling between 100% and 150%.
        assert!(m_hi.font.body > m_def.font.body);
        assert!(m_hi.font.nano > m_def.font.nano);
        assert!(m_hi.row_h > m_def.row_h);

        // Exact O(1) measurement matches char_width * count.
        let w = m_def.text_width("Acid Filter", m_def.font.body);
        assert_eq!(w, (11.0 * m_def.font.body * fm.advance_em).ceil());
        assert_eq!(m_def.max_chars(w, m_def.font.body), 11);
    }
}
