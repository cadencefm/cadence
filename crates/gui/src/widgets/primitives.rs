//! Single-source-of-truth GPU widget primitives: monospace cell-width truncation,
//! vertically centered text runs, pills, `SafeTag` mechanical keycaps, perceptual
//! stereo meter bars, normalized modulation gauges, and domain-railed card frames.

use crate::display::{trim_label, trim_path_tail, DisplayList, QuadStyle, Rect, TextAlign};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use cadence_app::view::prelude::CHANNEL_GAIN_UNITY_NORM;

const MONO_SLACK_PX: f32 = 2.0;
const SAFE_TAG_PAD_W_PX: f32 = 10.0;
const SAFE_TAG_FONT_RATIO: f32 = 0.62;
const SAFE_TAG_MIN_FONT_PX: f32 = 9.5;
const SAFE_TAG_BEVEL_MIN_H_PX: f32 = 14.0;

/// Single-cell advance width in logical pixels derived from `skrifa` font metrics at `font_size`.
#[inline]
pub fn mono_cell_width(font_size: f32, theme: &Theme) -> f32 {
    theme.char_width(font_size).max(1.0)
}

/// Exact horizontal width in logical pixels required to render `text` on one line without wrapping.
#[inline]
pub fn mono_text_width(text: &str, font_size: f32, theme: &Theme) -> f32 {
    let chars = text.chars().count() as f32;
    if chars == 0.0 {
        0.0
    } else {
        (chars * mono_cell_width(font_size, theme) + MONO_SLACK_PX).ceil()
    }
}

/// Exact horizontal width in logical pixels using [`UiMetrics`].
#[inline]
pub fn mono_text_width_ui(text: &str, font_size: f32, ui: &UiMetrics) -> f32 {
    if text.is_empty() {
        0.0
    } else {
        (ui.text_width(text, font_size) + MONO_SLACK_PX).ceil()
    }
}

/// Maximum number of monospace characters that fit cleanly inside `avail_width_px`.
#[inline]
pub fn max_mono_chars(avail_width_px: f32, font_size: f32, theme: &Theme) -> usize {
    let usable = (avail_width_px - MONO_SLACK_PX).max(0.0);
    (usable / mono_cell_width(font_size, theme)).floor() as usize
}

/// Truncate `text` with `…` using exact monospace cell math so it never wraps or clips.
pub fn truncate_mono_text(
    text: &str,
    avail_width_px: f32,
    font_size: f32,
    theme: &Theme,
) -> String {
    trim_label(text, max_mono_chars(avail_width_px, font_size, theme))
}

/// Tail-truncate a filesystem path using exact monospace cell math.
pub fn truncate_mono_path(
    path: &str,
    avail_width_px: f32,
    font_size: f32,
    theme: &Theme,
) -> String {
    trim_path_tail(path, max_mono_chars(avail_width_px, font_size, theme))
}

/// Emit a single-line monospace run optically centered vertically inside `rect`
/// and pre-truncated to `rect.w` using exact `skrifa` monospace metrics.
#[allow(clippy::too_many_arguments)]
pub fn draw_mono_text(
    dl: &mut DisplayList,
    rect: Rect,
    text: &str,
    font_size: f32,
    bold: bool,
    color: Color,
    align: TextAlign,
    theme: &Theme,
) {
    if rect.is_empty() || text.is_empty() {
        return;
    }
    let fitted = truncate_mono_text(text, rect.w, font_size, theme);
    if fitted.is_empty() {
        return;
    }
    dl.text(rect, fitted, font_size, bold, color, align);
}

/// Emit a single-line monospace run truncated via [`UiMetrics`].
#[allow(clippy::too_many_arguments)]
pub fn draw_mono_text_ui(
    dl: &mut DisplayList,
    rect: Rect,
    text: &str,
    font_size: f32,
    bold: bool,
    color: Color,
    align: TextAlign,
    ui: &UiMetrics,
) {
    if rect.is_empty() || text.is_empty() {
        return;
    }
    let cols = ui.max_chars((rect.w - MONO_SLACK_PX).max(0.0), font_size);
    let fitted = trim_label(text, cols);
    if !fitted.is_empty() {
        dl.text(rect, fitted, font_size, bold, color, align);
    }
}

/// Shared visual styling for [`draw_pill`].
#[derive(Clone, Copy, Debug)]
pub struct PillStyle {
    pub fill: Color,
    pub border: Color,
    pub text_color: Color,
    pub font_size: f32,
    pub bold: bool,
    pub radius: f32,
    pub border_width: f32,
    pub emissive: f32,
    pub pad_x: f32,
}

impl PillStyle {
    pub fn subtle(theme: &Theme) -> Self {
        Self {
            fill: theme.surface.recessed,
            border: theme.border.hairline,
            text_color: theme.text.secondary,
            font_size: theme.font.small,
            bold: false,
            radius: theme.radii.pill,
            border_width: 1.0,
            emissive: 0.0,
            pad_x: 7.0,
        }
    }

    pub fn badge(accent: Color, theme: &Theme) -> Self {
        let (fill, border, text_color) = theme.pill_colors(accent, false);
        Self {
            fill,
            border,
            text_color,
            font_size: theme.font.small,
            bold: true,
            radius: theme.radii.badge,
            border_width: 1.0,
            emissive: 0.0,
            pad_x: 6.0,
        }
    }

    pub fn solid_accent(accent: Color, emissive: f32, theme: &Theme) -> Self {
        Self {
            fill: accent,
            border: accent,
            text_color: theme.text.inverted,
            font_size: theme.font.small,
            bold: true,
            radius: theme.radii.pill,
            border_width: 1.0,
            emissive,
            pad_x: 8.0,
        }
    }

    pub fn active_tab(accent: Color, theme: &Theme) -> Self {
        let (fill, border, text_color) = theme.pill_colors(accent, true);
        Self {
            fill,
            border,
            text_color,
            font_size: theme.font.body,
            bold: true,
            radius: theme.radii.pill,
            border_width: 1.5,
            emissive: theme.glow.focus_border,
            pad_x: 10.0,
        }
    }
}

/// Compute exact width of a [`draw_pill`] capsule containing `text`.
#[inline]
pub fn measure_pill_width(text: &str, style: PillStyle, theme: &Theme) -> f32 {
    (mono_text_width(text, style.font_size, theme) + style.pad_x * 2.0).ceil()
}

/// Compute exact width of a pill capsule containing `text` using [`UiMetrics`].
#[inline]
pub fn measure_pill_width_ui(text: &str, style: PillStyle, ui: &UiMetrics) -> f32 {
    (mono_text_width_ui(text, style.font_size, ui) + style.pad_x * 2.0).ceil()
}

/// Render a rounded SDF pill with centered, non-wrapping monospace typography.
pub fn draw_pill(dl: &mut DisplayList, rect: Rect, text: &str, style: PillStyle, theme: &Theme) {
    if rect.is_empty() {
        return;
    }
    dl.panel(
        rect,
        style.fill,
        style.border,
        style.radius,
        style.border_width,
        style.emissive,
    );
    let inner = rect.inset((style.pad_x * 0.6).min(rect.w * 0.2), 0.0);
    draw_mono_text(
        dl,
        inner,
        text,
        style.font_size,
        style.bold,
        style.text_color,
        TextAlign::Center,
        theme,
    );
}

/// Render a rounded SDF pill measured and fitted directly via [`UiMetrics`].
pub fn draw_pill_ui(
    dl: &mut DisplayList,
    rect: Rect,
    text: &str,
    style: PillStyle,
    ui: &UiMetrics,
) {
    if rect.is_empty() {
        return;
    }
    dl.panel(
        rect,
        style.fill,
        style.border,
        style.radius,
        style.border_width,
        style.emissive,
    );
    let inner = rect.inset((style.pad_x * 0.6).min(rect.w * 0.2), 0.0);
    draw_mono_text_ui(
        dl,
        inner,
        text,
        style.font_size,
        style.bold,
        style.text_color,
        TextAlign::Center,
        ui,
    );
}

/// Render a `{h, j, k, l}`-free `SafeTag` mechanical keycap (`[a]`, `[,]`, `[1]`, etc.)
/// using [`UiMetrics`] and return the horizontal width consumed in logical pixels.
#[allow(clippy::too_many_arguments)]
pub fn draw_safe_tag_ui(
    dl: &mut DisplayList,
    x: f32,
    y: f32,
    height: f32,
    tag: &str,
    active: bool,
    accent: Color,
    ui: &UiMetrics,
    theme: &Theme,
) -> f32 {
    let font_size = (height * SAFE_TAG_FONT_RATIO).clamp(SAFE_TAG_MIN_FONT_PX, ui.font.body);
    let w = (mono_text_width_ui(tag, font_size, ui) + SAFE_TAG_PAD_W_PX).max(height + 2.0);
    draw_safe_tag_body(
        dl,
        Rect::new(x, y, w, height),
        tag,
        font_size,
        active,
        accent,
        theme,
    );
    w
}

/// Render a `{h, j, k, l}`-free `SafeTag` mechanical keycap (`[a]`, `[,]`, `[1]`, etc.)
/// and return the horizontal width consumed in logical pixels.
#[allow(clippy::too_many_arguments)]
pub fn draw_safe_tag(
    dl: &mut DisplayList,
    x: f32,
    y: f32,
    height: f32,
    tag: &str,
    active: bool,
    accent: Color,
    theme: &Theme,
) -> f32 {
    let font_size = (height * SAFE_TAG_FONT_RATIO).clamp(SAFE_TAG_MIN_FONT_PX, theme.font.body);
    let w = (mono_text_width(tag, font_size, theme) + SAFE_TAG_PAD_W_PX).max(height + 2.0);
    draw_safe_tag_body(
        dl,
        Rect::new(x, y, w, height),
        tag,
        font_size,
        active,
        accent,
        theme,
    );
    w
}

fn draw_safe_tag_body(
    dl: &mut DisplayList,
    rect: Rect,
    tag: &str,
    font_size: f32,
    active: bool,
    accent: Color,
    theme: &Theme,
) {
    let (fill_top, fill_bot, border, bevel, text_col) = theme.keycap_colors(accent, active);
    let (border_w, emissive) = if active {
        (1.5, theme.glow.edit_border * 0.65)
    } else {
        (1.0, 0.0)
    };
    dl.quad_full(
        rect,
        QuadStyle {
            color_top: fill_top,
            color_bottom: fill_bot,
            radius: theme.radii.badge,
            border_color: border,
            border_width: border_w,
            emissive,
            hatch_period: 0.0,
        },
    );
    // Subtle mechanical keycap bottom bevel.
    if rect.h >= SAFE_TAG_BEVEL_MIN_H_PX {
        dl.rounded(
            Rect::new(
                rect.x + 1.5,
                rect.bottom() - 2.0,
                (rect.w - 3.0).max(1.0),
                1.5,
            ),
            bevel,
            1.0,
        );
    }
    draw_mono_text(
        dl,
        rect,
        tag,
        font_size,
        true,
        text_col,
        TextAlign::Center,
        theme,
    );
}

/// Authoritative normalized level-meter zone boundaries (matching studio dB taper scale).
pub const METER_LOW_MAX_NORM: f32 = 0.28;
pub const METER_MID_MAX_NORM: f32 = 0.56;
pub const METER_UNITY_NORM: f32 = CHANNEL_GAIN_UNITY_NORM;

/// Parameters for [`draw_meter_bar`] (horizontal when `rect.w >= rect.h`, vertical otherwise).
///
/// Levels are pre-normalized `[0.0, 1.0]` values projected by `cadence-app::view`.
#[derive(Clone, Copy, Debug, Default)]
pub struct MeterBarSpec {
    pub level_norm: f32,
    pub hold_norm: f32,
    pub hot: bool,
    pub clipped: bool,
}

/// Render a studio dB-tapered level meter bar from pre-normalized `[0.0, 1.0]` levels
/// with ONE authoritative threshold scale, `0 dBFS` unity reference tick, `peak_hold` marker,
/// and `hot` (`> 0 dBFS` amber) / `clip` (red latch) states.
pub fn draw_meter_bar(dl: &mut DisplayList, rect: Rect, spec: MeterBarSpec, theme: &Theme) {
    if rect.is_empty() {
        return;
    }
    let horizontal = rect.w >= rect.h;
    let radius = (rect.w.min(rect.h) * 0.35).clamp(1.5, 3.0);
    dl.panel(
        rect,
        theme.meter.track_bg,
        theme.border.subtle,
        radius,
        1.0,
        0.0,
    );

    let inner = rect.inset(1.0, 1.0);
    if inner.is_empty() {
        return;
    }

    let level = if spec.level_norm.is_finite() {
        spec.level_norm.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let hold = if spec.hold_norm.is_finite() {
        spec.hold_norm.clamp(0.0, 1.0).max(level)
    } else {
        level
    };
    let unity = METER_UNITY_NORM;
    let is_hot = spec.hot || level > unity || hold > unity;

    // Authoritative 4-band studio scale:
    // [0..0.28] low, [0.28..0.56] mid, [0.56..0.75] high (pre-unity), [0.75..1.0] hot/clip (> 0 dBFS).
    let bands: [(f32, f32, Color, f32); 4] = [
        (0.0, METER_LOW_MAX_NORM, theme.meter.low, 0.0),
        (METER_LOW_MAX_NORM, METER_MID_MAX_NORM, theme.meter.mid, 0.0),
        (METER_MID_MAX_NORM, unity, theme.meter.high, 0.0),
        (
            unity,
            1.0,
            if spec.clipped {
                theme.meter.clip
            } else {
                theme.meter.hot
            },
            if spec.clipped {
                theme.glow.clip
            } else {
                theme.glow.override_bar * 0.55
            },
        ),
    ];

    for (b0, b1, col, glow) in bands {
        if level <= b0 {
            break;
        }
        let seg_end = level.min(b1);
        let seg_rect = if horizontal {
            Rect::new(
                inner.x + inner.w * b0,
                inner.y,
                inner.w * (seg_end - b0),
                inner.h,
            )
        } else {
            let y1 = inner.bottom() - inner.h * b0;
            let y0 = inner.bottom() - inner.h * seg_end;
            Rect::new(inner.x, y0, inner.w, (y1 - y0).max(0.0))
        };
        dl.rounded_glow(seg_rect, col, 1.0, glow);
    }

    // Unity 0 dBFS reference hairline.
    let unity_rect = if horizontal {
        Rect::new(inner.x + inner.w * unity - 0.5, inner.y, 1.0, inner.h)
    } else {
        Rect::new(
            inner.x,
            inner.bottom() - inner.h * unity - 0.5,
            inner.w,
            1.0,
        )
    };
    dl.fill(unity_rect, theme.dimmed(theme.meter.zero_db, 0.45));

    // Peak-hold tick.
    if hold > 0.015 {
        let tick_col = if spec.clipped {
            theme.meter.clip
        } else if is_hot && hold > unity {
            theme.meter.hot
        } else {
            theme.meter.hold_tick
        };
        let tick_rect = if horizontal {
            let tx =
                (inner.x + inner.w * hold - 1.0).clamp(inner.x, (inner.right() - 1.5).max(inner.x));
            Rect::new(tx, inner.y, 1.5, inner.h)
        } else {
            let ty = (inner.bottom() - inner.h * hold - 1.0)
                .clamp(inner.y, (inner.bottom() - 1.5).max(inner.y));
            Rect::new(inner.x, ty, inner.w, 1.5)
        };
        dl.fill(tick_rect, tick_col);
    }

    // Upper-bound headroom latch cap: solid clip red on digital clip, amber cap on latched hot (> 0 dBFS).
    if spec.clipped || is_hot {
        let (cap_col, cap_glow, cap_len) = if spec.clipped {
            (theme.meter.clip, theme.glow.clip, 4.0)
        } else {
            (theme.meter.hot, theme.glow.override_bar * 0.45, 2.5)
        };
        let cap = if horizontal {
            Rect::new(
                (inner.right() - cap_len).max(inner.x),
                inner.y,
                cap_len.min(inner.w),
                inner.h,
            )
        } else {
            Rect::new(inner.x, inner.y, inner.w, cap_len.min(inner.h))
        };
        dl.rounded_glow(cap, cap_col, 1.0, cap_glow);
    }
}

/// Parameters for [`draw_norm_gauge`].
#[derive(Clone, Copy, Debug)]
pub struct NormGaugeSpec {
    pub base_norm: f32,
    pub effective_norm: f32,
    pub default_norm: Option<f32>,
    pub bipolar: bool,
    pub accent: Color,
    pub emissive: f32,
}

/// Render a normalized `[0.0, 1.0]` continuous/bipolar fill gauge with bipolar center tick
/// and live modulation span.
pub fn draw_norm_gauge(dl: &mut DisplayList, rect: Rect, spec: NormGaugeSpec, theme: &Theme) {
    if rect.is_empty() {
        return;
    }
    let radius = (rect.h * 0.45).clamp(1.5, 4.0);
    dl.panel(
        rect,
        theme.meter.track_bg,
        theme.border.subtle,
        radius,
        1.0,
        0.0,
    );
    let inner = rect.inset(1.0, 1.0);
    if inner.is_empty() {
        return;
    }

    let sanitize = |v: f32, fallback: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            fallback
        }
    };
    let origin: f32 = if spec.bipolar { 0.5 } else { 0.0 };
    let base = sanitize(spec.base_norm, origin);
    let eff = sanitize(spec.effective_norm, base);
    let lo = origin.min(base);
    let hi = origin.max(base);
    if hi - lo > 0.004 {
        dl.rounded_glow(
            Rect::new(
                inner.x + inner.w * lo,
                inner.y,
                (inner.w * (hi - lo)).max(1.5),
                inner.h,
            ),
            spec.accent,
            (radius - 0.5).max(1.0),
            spec.emissive,
        );
    }

    // Live modulation excursion overlay (`base_norm -> effective_norm`).
    if (eff - base).abs() > 0.005 {
        let m_lo = base.min(eff);
        let m_hi = base.max(eff);
        dl.rounded_glow(
            Rect::new(
                inner.x + inner.w * m_lo,
                inner.y,
                (inner.w * (m_hi - m_lo)).max(2.0),
                inner.h,
            ),
            theme.dimmed(theme.accent.modulation, 0.85),
            1.0,
            theme.glow.override_bar * 0.6,
        );
    }

    // Always draw a crisp center tick for bipolar gauges; also show explicit default detent when distinct.
    if spec.bipolar {
        let cx = inner.x + inner.w * 0.5;
        dl.fill(
            Rect::new(cx - 0.5, inner.y, 1.0, inner.h),
            theme.dimmed(theme.text.secondary, 0.65),
        );
    }
    if let Some(def) = spec.default_norm.filter(|d| d.is_finite()) {
        let def = def.clamp(0.0, 1.0);
        if !spec.bipolar || (def - 0.5).abs() > 0.02 {
            let dx = inner.x + inner.w * def;
            dl.fill(
                Rect::new(dx - 0.5, inner.y, 1.0, inner.h),
                theme.dimmed(theme.text.muted, 0.55),
            );
        }
    }

    // Crisp thumb marker at effective value (omit stray tick on zero unipolar gauges).
    if spec.bipolar || eff > 0.004 {
        let tx = (inner.x + inner.w * eff - 1.0).clamp(inner.x, (inner.right() - 2.0).max(inner.x));
        dl.fill(
            Rect::new(tx, inner.y, 2.0_f32.min(inner.w), inner.h),
            theme.dimmed(theme.text.primary, 0.92),
        );
    }
}

/// Parameters for [`draw_card_frame`].
#[derive(Clone, Copy, Debug)]
pub struct CardFrameSpec {
    pub fill_top: Color,
    pub fill_bottom: Color,
    pub border: Color,
    pub border_width: f32,
    pub radius: f32,
    pub emissive: f32,
    pub left_rail: Option<Color>,
    pub top_rail: Option<Color>,
}

impl CardFrameSpec {
    pub fn elevated(theme: &Theme) -> Self {
        let (fill_top, fill_bottom, border) =
            theme.card_surface(theme.border.hairline, false, false);
        Self {
            fill_top,
            fill_bottom,
            border,
            border_width: 1.0,
            radius: theme.radii.panel,
            emissive: 0.0,
            left_rail: None,
            top_rail: None,
        }
    }
}

/// Render a gradient studio card frame with crisp SDF border and optional domain accent rail.
pub fn draw_card_frame(dl: &mut DisplayList, rect: Rect, spec: CardFrameSpec, _theme: &Theme) {
    if rect.is_empty() {
        return;
    }
    dl.quad_full(
        rect,
        QuadStyle {
            color_top: spec.fill_top,
            color_bottom: spec.fill_bottom,
            radius: spec.radius,
            border_color: spec.border,
            border_width: spec.border_width,
            emissive: spec.emissive,
            hatch_period: 0.0,
        },
    );
    if let Some(rail) = spec.left_rail {
        let inset_y = (spec.radius * 0.6).min(rect.h * 0.25);
        dl.rounded_glow(
            Rect::new(
                rect.x + 2.0,
                rect.y + inset_y,
                3.5,
                (rect.h - inset_y * 2.0).max(2.0),
            ),
            rail,
            1.75,
            spec.emissive * 0.5,
        );
    }
    if let Some(rail) = spec.top_rail {
        let inset_x = (spec.radius * 0.6).min(rect.w * 0.25);
        dl.rounded_glow(
            Rect::new(
                rect.x + inset_x,
                rect.y + 1.5,
                (rect.w - inset_x * 2.0).max(2.0),
                3.0,
            ),
            rail,
            1.5,
            spec.emissive * 0.5,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_mono_text_never_exceeds_available_width() {
        let theme = Theme::cadence_dark();
        let full = "Cross-Port Modal Pluck Resonator";
        let narrow = truncate_mono_text(full, 96.0, theme.font.body, &theme);
        assert!(narrow.ends_with('…'));
        assert!(mono_text_width(&narrow, theme.font.body, &theme) <= 98.0);
        assert_eq!(
            truncate_mono_text("VCO", 96.0, theme.font.body, &theme),
            "VCO"
        );
        assert_eq!(truncate_mono_text(full, 3.0, theme.font.body, &theme), "");
    }

    #[test]
    fn primitives_emit_balanced_quads_and_text_runs() {
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(400.0, 200.0, 1.0);
        draw_card_frame(
            &mut dl,
            Rect::new(10.0, 10.0, 180.0, 80.0),
            CardFrameSpec::elevated(&theme),
            &theme,
        );
        let w = draw_safe_tag(
            &mut dl,
            18.0,
            18.0,
            20.0,
            "c",
            true,
            theme.accent.edit,
            &theme,
        );
        assert!(w >= 22.0);
        draw_pill(
            &mut dl,
            Rect::new(50.0, 18.0, 90.0, 20.0),
            "Cutoff",
            PillStyle::badge(theme.accent.focus, &theme),
            &theme,
        );
        draw_meter_bar(
            &mut dl,
            Rect::new(18.0, 48.0, 140.0, 8.0),
            MeterBarSpec {
                level_norm: 0.72,
                hold_norm: 0.85,
                hot: true,
                clipped: false,
            },
            &theme,
        );
        draw_norm_gauge(
            &mut dl,
            Rect::new(18.0, 64.0, 140.0, 6.0),
            NormGaugeSpec {
                base_norm: 0.45,
                effective_norm: 0.72,
                default_norm: Some(0.5),
                bipolar: false,
                accent: theme.accent.focus,
                emissive: 0.2,
            },
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);
        assert!(!dl.base.quads.is_empty());
        assert!(!dl.base.glyphs.is_empty());
    }
}
