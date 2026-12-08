//! Single-source-of-truth GPU widget primitives: `UiMetrics`-calibrated monospace
//! truncation & pills, mechanical keycaps, normalized modulation gauges, glass
//! specular sheens, arc-length dashed/arc geometry, cubic Bezier evaluation,
//! and proportional vertical scrollbars.

use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use std::f32::consts::TAU;

const MONO_SLACK_PX: f32 = 2.0;
const SAFE_TAG_PAD_W_PX: f32 = 10.0;
const SAFE_TAG_FONT_RATIO: f32 = 0.62;
const SAFE_TAG_MIN_FONT_PX: f32 = 9.5;
const SAFE_TAG_BEVEL_MIN_H_PX: f32 = 14.0;

/// Exact horizontal width in logical pixels using [`UiMetrics`].
#[inline]
pub fn mono_text_width_ui(text: &str, font_size: f32, ui: &UiMetrics) -> f32 {
    if text.is_empty() {
        0.0
    } else {
        (ui.text_width(text, font_size) + MONO_SLACK_PX).ceil()
    }
}

/// Truncate `text` with `…` to fit `avail_width_px` using [`UiMetrics`].
#[inline]
pub fn fit_mono_text_ui(text: &str, avail_width_px: f32, font_size: f32, ui: &UiMetrics) -> String {
    let cols = ui.max_chars((avail_width_px - MONO_SLACK_PX).max(0.0), font_size);
    trim_label(text, cols)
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
    let fitted = fit_mono_text_ui(text, rect.w, font_size, ui);
    if !fitted.is_empty() {
        dl.text(rect, fitted, font_size, bold, color, align);
    }
}

/// Shared visual styling for [`draw_pill_ui`].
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
}

/// Compute exact width of a pill capsule containing `text` using [`UiMetrics`].
#[inline]
pub fn measure_pill_width_ui(text: &str, style: PillStyle, ui: &UiMetrics) -> f32 {
    (mono_text_width_ui(text, style.font_size, ui) + style.pad_x * 2.0).ceil()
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

/// Render a tactile mechanical keycap tag (`[a]`, `[,]`, `[1]`, etc.)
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
    let w = (mono_text_width_ui(tag, font_size, ui) + SAFE_TAG_PAD_W_PX * ui.ui_scale)
        .max(height + 2.0);
    let rect = Rect::new(x, y, w, height);
    let (fill_top, fill_bot, border, bevel, text_col) = theme.keycap_colors(accent, active);
    let (border_w, emissive) = if active {
        (1.5, theme.glow.edit_border * 0.65)
    } else {
        (1.0, 0.0)
    };
    dl.quad_full(
        rect,
        QuadStyle::gradient(fill_top, fill_bot)
            .with_radius(theme.radii.badge)
            .with_border(border, border_w)
            .with_emissive(emissive),
    );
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
    draw_mono_text_ui(
        dl,
        rect,
        tag,
        font_size,
        true,
        text_col,
        TextAlign::Center,
        ui,
    );
    w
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

    if spec.bipolar || eff > 0.004 {
        let tx = (inner.x + inner.w * eff - 1.0).clamp(inner.x, (inner.right() - 2.0).max(inner.x));
        dl.fill(
            Rect::new(tx, inner.y, 2.0_f32.min(inner.w), inner.h),
            theme.dimmed(theme.text.primary, 0.92),
        );
    }
}

/// Evaluate cubic Bezier `(p0, c1, c2, p3)` at parameter `t` in `[0.0, 1.0]`.
#[inline]
pub fn eval_cubic_bezier(
    p0: [f32; 2],
    c1: [f32; 2],
    c2: [f32; 2],
    p3: [f32; 2],
    t: f32,
) -> [f32; 2] {
    let u = 1.0 - t;
    let b0 = u * u * u;
    let b1 = 3.0 * u * u * t;
    let b2 = 3.0 * u * t * t;
    let b3 = t * t * t;
    [
        b0 * p0[0] + b1 * c1[0] + b2 * c2[0] + b3 * p3[0],
        b0 * p0[1] + b1 * c1[1] + b2 * c2[1] + b3 * p3[1],
    ]
}

/// Draw a subtle 1 px top specular glass sheen line inset from the card's left/right corners.
#[inline]
pub fn draw_glass_top_sheen(dl: &mut DisplayList, rect: Rect, inset_x: f32, color: Color) {
    if rect.w > inset_x * 2.0 + 4.0 {
        dl.fill(
            Rect::new(rect.x + inset_x, rect.y + 1.0, rect.w - inset_x * 2.0, 1.0),
            color,
        );
    }
}

/// Draw a single arc-length-parameterized dashed straight segment between `a` and `b`.
#[allow(clippy::too_many_arguments)]
pub fn draw_dashed_segment(
    dl: &mut DisplayList,
    a: [f32; 2],
    b: [f32; 2],
    width: f32,
    color: Color,
    dash_px: f32,
    gap_px: f32,
    emissive: f32,
) {
    draw_dashed_polyline(dl, &[a, b], width, color, dash_px, gap_px, emissive);
}

/// Draw an arc-length-parameterized dashed polyline (`&[[f32; 2]]`) with smooth mitered joins across curves.
#[allow(clippy::too_many_arguments)]
pub fn draw_dashed_polyline(
    dl: &mut DisplayList,
    pts: &[[f32; 2]],
    width: f32,
    color: Color,
    dash_px: f32,
    gap_px: f32,
    emissive: f32,
) {
    draw_dashed_polyline_iter(
        dl,
        pts.iter().map(|&[x, y]| (x, y)),
        width,
        color,
        dash_px,
        gap_px,
        emissive,
    );
}

/// Draw an arc-length-parameterized dashed polyline (`&[(f32, f32)]`) with smooth mitered joins across curves.
#[allow(clippy::too_many_arguments)]
pub fn draw_dashed_polyline_xy(
    dl: &mut DisplayList,
    pts: &[(f32, f32)],
    width: f32,
    color: Color,
    dash_px: f32,
    gap_px: f32,
    emissive: f32,
) {
    draw_dashed_polyline_iter(
        dl,
        pts.iter().copied(),
        width,
        color,
        dash_px,
        gap_px,
        emissive,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_dashed_polyline_iter(
    dl: &mut DisplayList,
    mut pts: impl Iterator<Item = (f32, f32)>,
    width: f32,
    color: Color,
    dash_px: f32,
    gap_px: f32,
    emissive: f32,
) {
    let Some(first) = pts.next() else {
        return;
    };
    let dash = dash_px.max(1.0);
    let gap = gap_px.max(0.5);
    let mut in_dash = true;
    let mut remaining = dash;
    let mut current_dash: Vec<(f32, f32)> = Vec::with_capacity(8);
    current_dash.push(first);
    let mut prev = first;

    for b in pts {
        let a = prev;
        prev = b;
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let mut seg_len = dx.hypot(dy);
        if !seg_len.is_finite() || seg_len <= 1e-4 {
            continue;
        }
        let ux = dx / seg_len;
        let uy = dy / seg_len;
        let mut cur = a;

        while seg_len > 1e-4 {
            if seg_len >= remaining {
                let step = remaining;
                let next = (cur.0 + ux * step, cur.1 + uy * step);
                if in_dash {
                    current_dash.push(next);
                    if current_dash.len() >= 2 {
                        dl.polyline(&current_dash, width, color, emissive, None);
                    }
                    current_dash.clear();
                    in_dash = false;
                    remaining = gap;
                } else {
                    in_dash = true;
                    remaining = dash;
                    current_dash.clear();
                    current_dash.push(next);
                }
                cur = next;
                seg_len -= step;
            } else {
                if in_dash {
                    current_dash.push(b);
                }
                remaining -= seg_len;
                seg_len = 0.0;
            }
        }
    }

    if in_dash && current_dash.len() >= 2 {
        dl.polyline(&current_dash, width, color, emissive, None);
    }
}

/// Draw a dashed rectangular perimeter outline.
pub fn draw_dashed_rect_outline(
    dl: &mut DisplayList,
    rect: Rect,
    width: f32,
    color: Color,
    dash_px: f32,
    gap_px: f32,
) {
    if rect.is_empty() {
        return;
    }
    let edges = [
        ([rect.x, rect.y], [rect.right(), rect.y]),
        ([rect.right(), rect.y], [rect.right(), rect.bottom()]),
        ([rect.right(), rect.bottom()], [rect.x, rect.bottom()]),
        ([rect.x, rect.bottom()], [rect.x, rect.y]),
    ];
    for (a, b) in edges {
        draw_dashed_segment(dl, a, b, width, color, dash_px, gap_px, 0.0);
    }
}

/// Draw a closed circular outline polyline tessellated into `steps` segments.
pub fn draw_circle_outline(
    dl: &mut DisplayList,
    center: [f32; 2],
    radius: f32,
    width: f32,
    color: Color,
    steps: usize,
) {
    draw_arc_polyline(dl, center, radius, 0.0, TAU, width, color, 0.0, steps);
}

/// Draw a circular arc polyline from `start_rad` to `end_rad` tessellated into `steps` segments.
#[allow(clippy::too_many_arguments)]
pub fn draw_arc_polyline(
    dl: &mut DisplayList,
    center: [f32; 2],
    radius: f32,
    start_rad: f32,
    end_rad: f32,
    width: f32,
    color: Color,
    emissive: f32,
    steps: usize,
) {
    let n = steps.max(4);
    let mut pts = Vec::with_capacity(n + 1);
    let span = end_rad - start_rad;
    for i in 0..=n {
        let ang = start_rad + span * (i as f32 / n as f32);
        pts.push([
            center[0] + ang.cos() * radius,
            center[1] + ang.sin() * radius,
        ]);
    }
    dl.stroke_pts(&pts, width, color, emissive);
}

/// Render a rounded vertical scrollbar track and proportional thumb inside `track`
/// whenever `total > visible`. Callers supply the exact `track` rect (e.g. `3.0` px
/// gutter tracks or `3.5` px overlay/list tracks) and final thumb `accent` color.
pub fn draw_vertical_scrollbar(
    dl: &mut DisplayList,
    track: Rect,
    first: usize,
    visible: usize,
    total: usize,
    accent: Color,
    theme: &Theme,
) {
    draw_vertical_scrollbar_f32(
        dl,
        track,
        first as f32,
        visible as f32,
        total as f32,
        accent,
        theme,
    );
}

/// Render a rounded vertical scrollbar track and proportional thumb inside `track`
/// for discrete row windows or continuous pixel-scroll viewports.
/// Returns `true` when the scrollbar was drawn (`total > visible`).
pub fn draw_vertical_scrollbar_f32(
    dl: &mut DisplayList,
    track: Rect,
    offset: f32,
    visible: f32,
    total: f32,
    accent: Color,
    theme: &Theme,
) -> bool {
    if !total.is_finite()
        || !visible.is_finite()
        || total <= visible + 0.5
        || track.w <= 0.0
        || track.h < 8.0
    {
        return false;
    }
    let radius = track.w * 0.5;
    dl.rounded(track, theme.meter.track_bg, radius);
    let frac = (visible / total).clamp(0.12, 1.0);
    let min_thumb = 12.0_f32.min(track.h);
    let thumb_h = (track.h * frac).clamp(min_thumb, track.h);
    let max_offset = (total - visible).max(1e-4);
    let norm = if offset.is_finite() {
        (offset / max_offset).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let thumb_y = track.y + norm * (track.h - thumb_h);
    dl.rounded(
        Rect::new(track.x, thumb_y, track.w, thumb_h),
        accent,
        radius,
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_mono_text_ui_never_exceeds_available_width() {
        let ui = UiMetrics::for_family(
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            1.0,
            crate::metrics::FontFamily::default(),
        );
        let full = "Cross-Port Modal Pluck Resonator";
        let narrow = fit_mono_text_ui(full, 96.0, ui.font.body, &ui);
        assert!(narrow.ends_with('…'));
        assert!(mono_text_width_ui(&narrow, ui.font.body, &ui) <= 98.0);
        assert_eq!(fit_mono_text_ui("VCO", 96.0, ui.font.body, &ui), "VCO");
        assert_eq!(fit_mono_text_ui(full, 3.0, ui.font.body, &ui), "");
    }

    #[test]
    fn primitives_emit_balanced_quads_curves_and_glyphs() {
        let theme = Theme::cadence_dark();
        let mut dl = DisplayList::new(400.0, 200.0, 1.0);
        let ui = UiMetrics::for_family(dl.viewport, 1.0, crate::metrics::FontFamily::default());
        let w = draw_safe_tag_ui(
            &mut dl,
            18.0,
            18.0,
            20.0,
            "c",
            true,
            theme.accent.edit,
            &ui,
            &theme,
        );
        assert!(w >= 22.0);
        draw_pill_ui(
            &mut dl,
            Rect::new(50.0, 18.0, 90.0, 20.0),
            "Cutoff",
            PillStyle::badge(theme.accent.focus, &theme),
            &ui,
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
        draw_dashed_rect_outline(
            &mut dl,
            Rect::new(220.0, 10.0, 120.0, 60.0),
            1.0,
            theme.border.focused,
            5.0,
            3.0,
        );
        draw_circle_outline(&mut dl, [280.0, 130.0], 28.0, 1.5, theme.accent.routing, 24);
        draw_vertical_scrollbar(
            &mut dl,
            Rect::new(390.0, 10.0, 3.5, 180.0),
            4,
            8,
            20,
            theme.accent.focus,
            &theme,
        );
        let mid = eval_cubic_bezier([0.0, 0.0], [10.0, 40.0], [30.0, 40.0], [40.0, 0.0], 0.5);
        assert!((mid[0] - 20.0).abs() < 1e-4 && (mid[1] - 30.0).abs() < 1e-4);

        assert_eq!(dl.clip_depth(), 1);
        assert_eq!(dl.current_clip(), dl.viewport);
        assert!(!dl.base.quads.is_empty());
        assert!(!dl.base.curve_vertices.is_empty());
        assert!(!dl.base.glyphs.is_empty());
    }
}
