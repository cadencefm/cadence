//! GPU Effect deck: dedicated studio DSP visualizers for all 8 native insert FX
//! (EQ, Filter/PCF, Compressor + live GR meter, Limiter + ceiling/GR meter, Drive,
//! Delay, Chorus, Reverb), crisp ACTIVE/BYPASSED badge, and normalized keyboard-driven
//! parameter controls.
mod drive;
mod dynamics;
mod eq;
pub(crate) mod filter;
mod reverb;
mod time;

use crate::chrome::{draw_deck_frame_with_badge_hit, DeckFrameSpec};
use crate::decks::instrument::cards::{draw_semantic_pods_row, semantic_pods_height};
pub(super) use crate::decks::vis::{
    draw_card_panel, draw_control_handle, draw_curve_corridor, draw_freq_ticks_and_grid,
    draw_handle_callout_pill, draw_handle_callout_pill_avoiding,
};
pub(super) use crate::display::{build_curve_pts, sample_curve_y};
use crate::display::{DisplayList, Rect, TextAlign};
use crate::hit::{EffectHit, HitTarget};
use crate::theme::{Color, Theme};
use crate::widgets::param_pill_strip::ControlHitDomain;
use crate::widgets::{draw_param_pill_strip, GrMeter, MeterOrientation};
use cadence_app::view::{
    ControlPodView, ControlView, EffectDeckView, EffectVisualView, UiModeKind,
};

pub fn draw_effect(
    dl: &mut DisplayList,
    area: Rect,
    view: &EffectDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let accent = if view.bypassed {
        theme.accent.alert
    } else {
        theme.accent.focus
    };
    let raw_title = if view.rack_name.is_empty() {
        format!("EFFECT  ·  {}", view.name)
    } else {
        format!("EFFECT  ·  {}  ·  on {}", view.name, view.rack_name)
    };
    let status_text = if view.bypassed { "BYPASSED" } else { "ACTIVE" };
    let right_badge = if view.kind_label.is_empty() {
        status_text.to_string()
    } else {
        format!("{}  ·  {status_text}", view.kind_label)
    };

    let inner = draw_deck_frame_with_badge_hit(
        dl,
        area,
        &DeckFrameSpec {
            title: &raw_title,
            right_badge: Some(&right_badge),
            accent,
            focused,
            mode,
        },
        Some(HitTarget::Effect(EffectHit::BypassToggle)),
        theme,
    );

    if inner.w < 160.0 || inner.h < 56.0 {
        return;
    }
    dl.with_clip(inner, |dl| {
        draw_effect_body(dl, inner, view, focused, mode, theme);
    });
}

/// The rack overview owns its surrounding panel, heading and click target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EffectPresentation {
    Editor,
    Overview,
}

impl EffectPresentation {
    fn split_side_card(self, area: Rect, side_w: f32) -> (Rect, Option<Rect>) {
        match self {
            Self::Editor => crate::decks::vis::split_side_card(area, 460.0, side_w),
            Self::Overview => (area, None),
        }
    }

    fn header_and_body(self, dl: &mut DisplayList, area: Rect, theme: &Theme) -> (Rect, Rect) {
        match self {
            Self::Editor => draw_card_panel(dl, area, theme).split_top(18.0),
            Self::Overview => (Rect::ZERO, area),
        }
    }
}

/// Render the live DSP curve/transfer/tap visualizer for any `EffectVisualView` into `area`.
/// Shared by both standalone `EffectDeckView` and compact tall FX cards inside the Sound Rack Lens.
pub(crate) fn draw_effect_visual_only(
    dl: &mut DisplayList,
    area: Rect,
    visual: &EffectVisualView,
    presentation: EffectPresentation,
    bypassed: bool,
    theme: &Theme,
) {
    if area.w < 64.0 || area.h < 40.0 {
        return;
    }
    dl.with_lens_geometry(area, theme, |dl, area, theme| match visual {
        EffectVisualView::Eq { .. } => {
            eq::draw_eq_visual(dl, area, visual, presentation, bypassed, theme);
        }
        EffectVisualView::Filter { .. } => {
            filter::draw_filter_visual(dl, area, visual, presentation, bypassed, theme);
        }
        EffectVisualView::Compressor { .. } => {
            dynamics::draw_compressor_visual(dl, area, visual, presentation, bypassed, theme);
        }
        EffectVisualView::Limiter { .. } => {
            dynamics::draw_limiter_visual(dl, area, visual, presentation, bypassed, theme);
        }
        EffectVisualView::Drive { .. } => {
            drive::draw_drive_visual(dl, area, visual, presentation, bypassed, theme);
        }
        EffectVisualView::Delay { .. } => {
            time::draw_delay_visual(dl, area, visual, presentation, bypassed, theme);
        }
        EffectVisualView::Chorus { .. } => {
            time::draw_chorus_visual(dl, area, visual, presentation, bypassed, theme);
        }
        EffectVisualView::Reverb { .. } => {
            reverb::draw_reverb_visual(dl, area, visual, presentation, bypassed, theme);
        }
        EffectVisualView::Missing => {}
    });
}

/// Render the full interactive Effect visualizer + semantic parameter pods into `body`.
/// Shared by standalone `draw_effect` and in-place Sound Rack FX editing (`RackChainFocus::Effect`).
pub(crate) fn draw_effect_body(
    dl: &mut DisplayList,
    body: Rect,
    view: &EffectDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    if body.w < 120.0 || body.h < 56.0 {
        return;
    }
    let bypassed = view.bypassed;
    if matches!(view.visual, EffectVisualView::Missing) {
        draw_param_pill_strip(
            dl,
            body,
            &view.controls,
            view.control_cursor,
            ControlHitDomain::Effect,
            focused,
            mode,
            theme,
        );
        return;
    }

    let fallback_pods: Vec<ControlPodView>;
    let pods_slice: &[ControlPodView] = if !view.pods.is_empty() {
        &view.pods
    } else {
        let knob_controls: Vec<ControlView> = view
            .controls
            .iter()
            .filter(|c| !c.is_chain_item)
            .cloned()
            .collect();
        fallback_pods = if knob_controls.is_empty() {
            Vec::new()
        } else {
            vec![ControlPodView {
                title: "PARAMETERS",
                controls: knob_controls,
            }]
        };
        &fallback_pods
    };

    let pods_h = semantic_pods_height(pods_slice, body.w, body.h, theme);
    let (vis_area, pods_area) = if pods_h > 0.0 && body.h >= pods_h + 64.0 {
        let vh = (body.h - pods_h - 5.0).max(56.0);
        (
            Rect::new(body.x, body.y, body.w, vh),
            Some(Rect::new(body.x, body.y + vh + 5.0, body.w, pods_h)),
        )
    } else {
        (body, None)
    };

    draw_effect_visual_only(
        dl,
        vis_area,
        &view.visual,
        EffectPresentation::Editor,
        bypassed,
        theme,
    );

    if let Some(p_rect) = pods_area {
        draw_semantic_pods_row(
            dl,
            p_rect,
            pods_slice,
            ControlHitDomain::Effect,
            focused,
            theme,
        );
    }
}

pub(super) fn draw_card_header(
    dl: &mut DisplayList,
    hdr: Rect,
    title: &str,
    summary: &str,
    title_col: Color,
    theme: &Theme,
) {
    if hdr.is_empty() {
        return;
    }
    crate::decks::vis::draw_card_header(
        dl,
        hdr,
        title,
        (!summary.is_empty()).then_some(summary),
        title_col,
        theme.text.secondary,
        false,
        theme,
    );
}

pub(super) struct ModeBadgeHeader<'a> {
    pub badge: &'a str,
    pub badge_col: Color,
    pub title: &'a str,
    pub summary: &'a str,
    pub title_col: Color,
    pub bypassed: bool,
}

/// Card header featuring a crisp mode badge pill on the left, followed by the card title
/// and right-aligned summary (strictly styled from `&Theme`, zero overlap).
pub(super) fn draw_mode_badge_header(
    dl: &mut DisplayList,
    hdr: Rect,
    spec: &ModeBadgeHeader<'_>,
    theme: &Theme,
) {
    if hdr.is_empty() {
        return;
    }
    crate::decks::vis::draw_badge_header(
        dl,
        hdr,
        &[(spec.badge, spec.badge_col)],
        spec.title,
        (!spec.summary.is_empty()).then_some(spec.summary),
        spec.title_col,
        spec.bypassed,
        theme,
    );
}

pub(super) struct LpResponseSpec<'a> {
    pub title: &'a str,
    pub summary: &'a str,
    pub freq_axis: &'a cadence_app::view::FreqAxisView,
    pub curve_db: &'a [f32],
    pub cutoff_norm: f32,
    pub curve_col: Color,
    pub marker_line_col: Color,
    pub marker_dot_col: Color,
    pub bypassed: bool,
}

/// Shared `-24..+3 dB` low-pass frequency-response card (used by Drive Tone & Reverb HF Damping).
pub(super) fn draw_lp_response_card(
    dl: &mut DisplayList,
    card: Rect,
    spec: &LpResponseSpec<'_>,
    theme: &Theme,
) {
    let LpResponseSpec {
        title,
        summary,
        freq_axis,
        curve_db,
        cutoff_norm,
        curve_col,
        marker_line_col,
        marker_dot_col,
        bypassed,
    } = *spec;
    let rinner = draw_card_panel(dl, card, theme);
    let (rhdr, rbody) = rinner.split_top(18.0);
    draw_card_header(dl, rhdr, title, summary, curve_col, theme);
    if curve_db.len() >= 2 && rbody.h >= 36.0 {
        let (upper, x_axis_full) = rbody.split_bottom(14.0);
        let (y_axis, plot) = upper.split_left(28.0);
        let x_axis = Rect::new(plot.x, x_axis_full.y, plot.w, x_axis_full.h);
        if !plot.is_empty() {
            let bounds = [-24.0_f32, 3.0_f32];
            let y_of_db = |db: f32| -> f32 {
                let yn = ((db - bounds[0]) / (bounds[1] - bounds[0])).clamp(0.0, 1.0);
                plot.bottom() - 3.0 - yn * (plot.h - 6.0).max(1.0)
            };
            let font_sz = theme.font.micro;
            for (db, label) in [(0.0_f32, "0"), (-12.0, "-12"), (-24.0, "-24")] {
                let y = y_of_db(db);
                dl.fill(
                    Rect::new(plot.x, y, plot.w, 1.0),
                    theme.grid_line(db == 0.0),
                );
                dl.text(
                    Rect::new(y_axis.x, y - 6.0, y_axis.w - 4.0, 12.0),
                    label,
                    font_sz,
                    db == 0.0,
                    theme.text.muted,
                    TextAlign::Right,
                );
            }
            draw_freq_ticks_and_grid(dl, plot, x_axis, freq_axis, theme);
            dl.with_clip(plot, |dl| {
                let pts = build_curve_pts(curve_db, bounds, plot);
                dl.polyline(
                    &pts,
                    1.9,
                    curve_col,
                    if bypassed {
                        0.0
                    } else {
                        theme.glow.scope * 0.7
                    },
                    Some((plot.bottom(), if bypassed { 0.04 } else { 0.14 })),
                );
                let cx = plot.x + plot.w * cutoff_norm.clamp(0.0, 1.0);
                let cy = sample_curve_y(curve_db, cutoff_norm, bounds, plot);
                dl.fill(Rect::new(cx - 0.5, plot.y, 1.0, plot.h), marker_line_col);
                draw_control_handle(dl, cx, cy, marker_dot_col, false, bypassed, 0.48, theme);
            });
        }
    }
}

/// Choose the richest title + GR readout pair that fits inside `hdr_w` without truncation
/// at the active `Theme` typography metrics.
fn fit_gr_header_text(meter: &GrMeter, hdr_w: f32, theme: &Theme) -> (&'static str, String) {
    let cw = theme.char_width(theme.font.caption);
    let pad = 6.0;
    let fits = |title: &str, label: &str| {
        let title_w = title.chars().count() as f32 * cw + pad;
        let label_w = label.chars().count() as f32 * cw + pad;
        title_w + pad + label_w <= hdr_w
    };
    let with_hold = meter.readout(true);
    let compact = meter.readout(false);
    if fits("GAIN REDUCTION", &with_hold) {
        ("GAIN REDUCTION", with_hold)
    } else if fits("GR", &with_hold) {
        ("GR", with_hold)
    } else if fits("GAIN REDUCTION", &compact) {
        ("GAIN REDUCTION", compact)
    } else {
        ("GR", compact)
    }
}

/// Shared right-hand Gain Reduction (`0..-24 dB`) panel composing unified
/// [`crate::widgets::studio::GrMeter`] alongside calibrated dB scale ticks.
fn draw_gr_meter_panel(
    dl: &mut DisplayList,
    card: Rect,
    meter: GrMeter,
    bypassed: bool,
    theme: &Theme,
) {
    let meter = if bypassed {
        GrMeter::new(0.0, 0.0)
    } else {
        meter
    };
    let rinner = draw_card_panel(dl, card, theme);
    let hdr_h = theme
        .line_height(theme.font.caption)
        .max(theme.scale_px(18.0));
    let (rhdr, rbody) = rinner.split_top(hdr_h);
    let (title, gr_label) = fit_gr_header_text(&meter, rhdr.w, theme);
    let gr_col = meter.readout_color(theme);
    crate::decks::vis::draw_card_header(
        dl,
        rhdr,
        title,
        Some(&gr_label),
        theme.text.muted,
        gr_col,
        true,
        theme,
    );

    let meter_area = rbody.inset(4.0, 2.0);
    if meter_area.h >= 36.0 {
        let strip_w = 56.0_f32.min(meter_area.w);
        let strip_x = meter_area.x + ((meter_area.w - strip_w) * 0.5).max(0.0);
        let strip = Rect::new(strip_x, meter_area.y, strip_w, meter_area.h);
        let (scale_col, bar_col) = strip.split_left(28.0);
        let track = Rect::new(
            bar_col.x + 6.0,
            bar_col.y,
            18.0_f32.min((bar_col.w - 6.0).max(6.0)),
            bar_col.h,
        );
        meter
            .orientation(MeterOrientation::Vertical)
            .draw(dl, track, theme);

        let font_sz = theme.font.micro;
        let dense_ticks = track.h >= 68.0;
        for (db, label) in [
            (0.0_f32, "0"),
            (6.0, "-6"),
            (12.0, "-12"),
            (18.0, "-18"),
            (GrMeter::DEFAULT_RANGE_DB, "-24"),
        ] {
            let y = track.y + track.h * (db / GrMeter::DEFAULT_RANGE_DB);
            if dense_ticks || db == 0.0 || db == 12.0 || db == GrMeter::DEFAULT_RANGE_DB {
                let ty = (y - 5.5).clamp(track.y - 1.0, track.bottom() - 10.5);
                dl.text(
                    Rect::new(scale_col.x, ty, scale_col.w, 11.0),
                    label,
                    font_sz,
                    db == 0.0,
                    theme.text.muted,
                    TextAlign::Right,
                );
            }
            if db > 0.0 && db < GrMeter::DEFAULT_RANGE_DB {
                dl.fill(
                    Rect::new(track.x + 1.0, y, track.w - 2.0, 1.0),
                    theme.dimmed(theme.grid_line(false), theme.opacity.prominent),
                );
            }
        }
    }
}

/// Shared normalized `[0, 1] x [0, 1]` transfer-curve coordinate helper for dynamics plots.
#[derive(Clone, Copy, Debug)]
pub(super) struct TransferPlot {
    pub plot: Rect,
}

impl TransferPlot {
    pub(super) fn px_of(self, nx: f32) -> f32 {
        self.plot.x + 3.0 + nx.clamp(0.0, 1.0) * (self.plot.w - 6.0).max(1.0)
    }

    pub(super) fn py_of(self, ny: f32) -> f32 {
        self.plot.bottom() - 3.0 - ny.clamp(0.0, 1.0) * (self.plot.h - 6.0).max(1.0)
    }

    pub(super) fn draw_unity_diagonal(self, dl: &mut DisplayList, theme: &Theme) {
        dl.polyline(
            &[
                (self.px_of(0.0), self.py_of(0.0)),
                (self.px_of(1.0), self.py_of(1.0)),
            ],
            1.1,
            theme.grid_line(true),
            theme.glow.none,
            None,
        );
    }

    pub(super) fn draw_active_curve(
        self,
        dl: &mut DisplayList,
        transfer_curve: &[(f32, f32)],
        stroke_width: f32,
        curve_col: Color,
        bypassed: bool,
        theme: &Theme,
    ) {
        let tpts: Vec<(f32, f32)> = transfer_curve
            .iter()
            .map(|&(nx, ny)| (self.px_of(nx), self.py_of(ny)))
            .collect();
        dl.polyline(
            &tpts,
            stroke_width,
            curve_col,
            if bypassed {
                0.0
            } else {
                theme.glow.scope * 0.85
            },
            Some((self.plot.bottom() - 3.0, if bypassed { 0.04 } else { 0.14 })),
        );
    }

    pub(super) fn draw_knee_dot(
        self,
        dl: &mut DisplayList,
        transfer_curve: &[(f32, f32)],
        norm_x: f32,
        glow: f32,
        bypassed: bool,
        theme: &Theme,
    ) -> [f32; 2] {
        let idx = ((norm_x * (transfer_curve.len() - 1) as f32).round() as usize)
            .min(transfer_curve.len() - 1);
        let (kx, ky) = transfer_curve[idx];
        let accent = if bypassed {
            theme.text.muted
        } else {
            theme.accent.warning_key
        };
        let px = self.px_of(kx);
        let py = self.py_of(ky);
        draw_control_handle(dl, px, py, accent, true, bypassed, glow, theme);
        dl.push_hit_circle(
            [px, py],
            10.0,
            HitTarget::Effect(EffectHit::DynamicsThresholdHandle),
        );
        [px, py]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::{FontFamily, UiMetrics};
    use crate::widgets::studio::GrAlert;

    #[test]
    fn gr_meter_panel_colors_readout_and_avoids_truncation_across_scales() {
        let viewport = Rect::new(0.0, 0.0, 1440.0, 860.0);
        let meter = GrMeter::new(4.2, 6.8).alert(GrAlert::Compressor);
        let expected_readout = meter.readout(true);

        for scale in [1.0_f32, 1.5] {
            let ui = UiMetrics::for_family(viewport, scale, FontFamily::default());
            let theme = Theme::cadence_dark().with_font_tokens(ui.font);
            let card_w = (viewport.w * 0.18).clamp(theme.scale_px(108.0), theme.scale_px(168.0));
            let card = Rect::new(0.0, 0.0, card_w, theme.scale_px(220.0));
            let mut dl = DisplayList::new(viewport.w, viewport.h, scale);
            draw_gr_meter_panel(&mut dl, card, meter, false, &theme);

            let readout_run = dl
                .base
                .texts
                .iter()
                .find(|t| t.text == expected_readout)
                .unwrap_or_else(|| {
                    let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
                    panic!("scale={scale}: expected untruncated peak readout {expected_readout:?}, got {texts:?}");
                });
            assert_eq!(
                readout_run.color.srgb(),
                meter.readout_color(&theme).srgb(),
                "scale={scale}: GR dB readout must carry meter alert color"
            );

            let title_run = dl
                .base
                .texts
                .iter()
                .find(|t| t.text == "GR" || t.text == "GAIN REDUCTION")
                .expect("GR header title");
            assert_eq!(
                title_run.color.srgb(),
                theme.text.muted.srgb(),
                "scale={scale}: GR title stays neutral while dB readout carries alert color"
            );
        }
    }
}
