//! Live pointer gesture and anchored inline overlays rendered onto `DisplayList::overlay` (`Overlay` layer):
//! - Marking-Menu Flick threshold ring (`38 px`), origin dot, and emerald aiming ray.
//! - Magnetic `+18 px` Drag-to-Patch quadratic Bézier patch cord and snap halo.
//! - Lightweight anchored Inline Event Provenance card (`Catch [C]`).

use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{eval_quad_bezier, HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::pointer::{
    FLICK_RAY_MIN_DIST_PX, MAGNETIC_PORT_SNAP_RADIUS_PX, MARKING_FLICK_THRESHOLD_PX,
};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_circle_outline, draw_glass_top_sheen, draw_mono_text_ui, draw_pill_ui,
    measure_pill_width_ui, PillStyle,
};
use cadence_app::view::prelude::ProvenanceAction;
use cadence_app::view::InlineProvenanceView;
use std::f32::consts::{FRAC_PI_2, TAU};

/// Dash count for the `38 px` Marking-Menu Flick threshold ring.
const FLICK_RING_DASH_COUNT: usize = 32;
/// Dash duty cycle for the `38 px` Marking-Menu Flick threshold ring.
const FLICK_RING_DASH_DUTY: f32 = 0.54;
/// Polyline sample count for the live quadratic Bézier drag-to-patch cord preview.
const PATCH_CORD_BEZIER_STEPS: usize = 24;

/// Render the active Marking-Menu Flick threshold ring and aiming ray onto `dl`.
pub fn draw_marking_flick_overlay(
    dl: &mut DisplayList,
    viewport: Rect,
    flick_origin: [f32; 2],
    cursor_pos: [f32; 2],
    subrings_entered: usize,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }
    let dx = cursor_pos[0] - flick_origin[0];
    let dy = cursor_pos[1] - flick_origin[1];
    let dist = dx.hypot(dy);
    if dist <= FLICK_RAY_MIN_DIST_PX && subrings_entered == 0 {
        return;
    }
    let s = ui.ui_scale;
    dl.with_clip(viewport, |dl| {
        let armed = dist >= MARKING_FLICK_THRESHOLD_PX;
        let ring_col = if armed {
            theme.accent.playhead.with_alpha(0.78)
        } else {
            theme.text.secondary.with_alpha(0.46)
        };
        let step = TAU / FLICK_RING_DASH_COUNT as f32;
        let arc = step * FLICK_RING_DASH_DUTY;
        let ring_stroke = (1.35 * s).clamp(1.2, 2.0);
        for i in 0..FLICK_RING_DASH_COUNT {
            let a0 = -FRAC_PI_2 + i as f32 * step;
            let a1 = a0 + arc * 0.5;
            let a2 = a0 + arc;
            let pts = [
                [
                    flick_origin[0] + MARKING_FLICK_THRESHOLD_PX * a0.cos(),
                    flick_origin[1] + MARKING_FLICK_THRESHOLD_PX * a0.sin(),
                ],
                [
                    flick_origin[0] + MARKING_FLICK_THRESHOLD_PX * a1.cos(),
                    flick_origin[1] + MARKING_FLICK_THRESHOLD_PX * a1.sin(),
                ],
                [
                    flick_origin[0] + MARKING_FLICK_THRESHOLD_PX * a2.cos(),
                    flick_origin[1] + MARKING_FLICK_THRESHOLD_PX * a2.sin(),
                ],
            ];
            dl.stroke_pts(&pts, ring_stroke, ring_col, 0.0);
        }

        // Origin anchor dot + glowing emerald ray to cursor.
        let ray_col = theme.accent.playhead;
        let orig_r = (3.2 * s).clamp(2.8, 4.8);
        dl.rounded(
            Rect::new(
                flick_origin[0] - orig_r,
                flick_origin[1] - orig_r,
                orig_r * 2.0,
                orig_r * 2.0,
            ),
            ray_col.with_alpha(0.90),
            orig_r,
        );
        if dist > 1.5 {
            let seg = [flick_origin, cursor_pos];
            dl.stroke_pts(&seg, 4.8 * s.min(1.25), ray_col.with_alpha(0.22), 0.0);
            dl.stroke_pts(
                &seg,
                2.0 * s.min(1.25),
                ray_col.with_alpha(0.95),
                theme.glow.playhead * 0.55,
            );
        }
        if armed {
            let glow_r = 12.0 * s.min(1.25);
            dl.quad(
                Rect::new(
                    cursor_pos[0] - glow_r,
                    cursor_pos[1] - glow_r,
                    glow_r * 2.0,
                    glow_r * 2.0,
                ),
                QuadStyle::radial_glow(ray_col.with_alpha(0.42), glow_r, 0.25),
            );
        }
        let tip_r = (4.0 * s).clamp(3.4, 5.6);
        dl.rounded(
            Rect::new(
                cursor_pos[0] - tip_r,
                cursor_pos[1] - tip_r,
                tip_r * 2.0,
                tip_r * 2.0,
            ),
            ray_col,
            tip_r,
        );
    });
}

/// Render the live drag-to-patch quadratic Bézier cord and magnetic snap halo onto `dl`.
pub fn draw_patch_cord_overlay(
    dl: &mut DisplayList,
    viewport: Rect,
    source_pos: [f32; 2],
    cursor_pos: [f32; 2],
    snap_point: Option<[f32; 2]>,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }
    let s = ui.ui_scale;
    dl.with_clip(viewport, |dl| {
        let end_pos = snap_point.unwrap_or(cursor_pos);
        let col = if snap_point.is_some() {
            theme.accent.playhead
        } else {
            theme.accent.routing
        };

        // Magnetic `+18 px` snap halo around snapped target jack.
        if let Some(snap_pt) = snap_point {
            let r = MAGNETIC_PORT_SNAP_RADIUS_PX;
            dl.quad(
                Rect::new(snap_pt[0] - r, snap_pt[1] - r, r * 2.0, r * 2.0),
                QuadStyle::radial_glow(col.with_alpha(0.42), r, 0.28),
            );
            let ring_r = (8.5 * s).clamp(7.5, 11.5);
            draw_circle_outline(
                dl,
                snap_pt,
                ring_r,
                (1.6 * s).clamp(1.4, 2.2),
                col.with_alpha(0.95),
                24,
            );
        }

        // Glowing quadratic Bézier patch cord from source jack to cursor/snap point.
        let p0 = source_pos;
        let p2 = end_pos;
        let span = (p2[0] - p0[0]).hypot(p2[1] - p0[1]);
        let bow = (span * 0.18).clamp(12.0, 56.0);
        let p1 = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5 - bow];
        let mut pts = Vec::with_capacity(PATCH_CORD_BEZIER_STEPS + 1);
        for i in 0..=PATCH_CORD_BEZIER_STEPS {
            let t = i as f32 / PATCH_CORD_BEZIER_STEPS as f32;
            pts.push(eval_quad_bezier(p0, p1, p2, t));
        }
        dl.stroke_pts(&pts, 5.2 * s.min(1.25), col.with_alpha(0.24), 0.0);
        dl.stroke_pts(
            &pts,
            2.2 * s.min(1.25),
            col.with_alpha(0.96),
            theme.glow.playhead * 0.55,
        );
        let jack_r = (4.0 * s).clamp(3.4, 5.6);
        dl.rounded(
            Rect::new(p0[0] - jack_r, p0[1] - jack_r, jack_r * 2.0, jack_r * 2.0),
            col,
            jack_r,
        );
        let end_r = (4.2 * s).clamp(3.6, 5.8);
        dl.rounded(
            Rect::new(p2[0] - end_r, p2[1] - end_r, end_r * 2.0, end_r * 2.0),
            theme.text.primary.mix(col, 0.55),
            end_r,
        );
    });
}

/// Render the lightweight anchored Inline Event Provenance card (`Catch [C]`) showing
/// multi-hop upstream breadcrumb, Root Input (`A`) vs Evaluated Output (`B`) mini-lanes,
/// shared-consumer count, and clickable `A/B` / `Keep Here` / `Edit Shared` / `Lens` buttons.
pub fn draw_inline_provenance_card(
    dl: &mut DisplayList,
    viewport: Rect,
    anchor: [f32; 2],
    prov: &InlineProvenanceView,
    ui: &UiMetrics,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }
    let s = ui.ui_scale;
    let card_w = (412.0 * s).clamp(320.0, (viewport.w - 32.0).max(240.0));
    let card_h = (196.0 * s).clamp(168.0, (viewport.h - 48.0).max(150.0));
    let margin = 16.0;
    let x = (anchor[0] - card_w * 0.5).clamp(
        viewport.x + margin,
        (viewport.right() - card_w - margin).max(viewport.x + margin),
    );
    let prefer_above = anchor[1] - card_h - 18.0;
    let y = if prefer_above >= viewport.y + margin {
        prefer_above
    } else {
        (anchor[1] + 22.0).clamp(
            viewport.y + margin,
            (viewport.bottom() - card_h - margin).max(viewport.y + margin),
        )
    };
    let card = Rect::new(x, y, card_w, card_h);
    let radius = 12.0;

    dl.with_clip(viewport, |dl| {
        let (top_c, bot_c, border_c) = theme.glass_surface(0.96);
        dl.quad_full(
            card,
            QuadStyle {
                color_top: top_c,
                color_bottom: bot_c,
                radius,
                border_color: theme.accent.routing.with_alpha(0.75).mix(border_c, 0.35),
                border_width: 1.35,
                emissive: 0.08,
                hatch_period: 0.0,
            },
        );
        draw_glass_top_sheen(dl, card, radius, theme.starfield.glass_highlight);

        let inner = card.inset(12.0, 10.0);
        // Header row: breadcrumb + close button.
        let (hdr_row, rest) = inner.split_top(22.0);
        let close_w = 22.0;
        let close_rect = Rect::new(hdr_row.right() - close_w, hdr_row.y, close_w, 20.0);
        let chain_txt = if prov.chain.is_empty() {
            prov.node_name.clone()
        } else {
            prov.chain.join(" → ")
        };
        let title_rect = Rect::new(
            hdr_row.x,
            hdr_row.y,
            (hdr_row.w - close_w - 8.0).max(40.0),
            hdr_row.h,
        );
        let max_ch = ui.max_chars(title_rect.w, ui.font.caption);
        draw_mono_text_ui(
            dl,
            title_rect,
            &trim_label(&format!("◆ Catch · {chain_txt}"), max_ch),
            ui.font.caption,
            true,
            theme.text.primary,
            TextAlign::Left,
            ui,
        );
        let mut close_st = PillStyle::subtle(theme);
        close_st.font_size = ui.font.caption;
        close_st.pad_x = 4.0;
        close_st.radius = 6.0;
        draw_pill_ui(dl, close_rect, "×", close_st, ui);
        dl.push_hit(
            HitTarget::ProvenanceAction(ProvenanceAction::Close),
            HitShape::Rect(close_rect),
        );

        // Subtitle: shared consumer impact + event counts.
        let (sub_row, rest) = rest.split_top(16.0);
        let shared_txt = if prov.shared_consumers > 1 {
            format!(
                "Shared source ({} consumers) · A {} ev → B {} ev",
                prov.shared_consumers, prov.root_event_count, prov.output_event_count
            )
        } else {
            format!(
                "A Root ({} ev) → B Output ({} ev)",
                prov.root_event_count, prov.output_event_count
            )
        };
        let sub_max = ui.max_chars(sub_row.w, ui.font.nano);
        draw_mono_text_ui(
            dl,
            sub_row,
            &trim_label(&shared_txt, sub_max),
            ui.font.nano,
            false,
            theme.text.secondary,
            TextAlign::Left,
            ui,
        );

        // Two stacked mini event-roll lanes: Root Input (A) and Evaluated Output (B).
        let (_, lanes_and_btns) = rest.split_top(6.0);
        let (lanes_area, btn_area) = lanes_and_btns.split_bottom(30.0);
        let lane_gap = 6.0;
        let lane_h = ((lanes_area.h - lane_gap) * 0.5).max(28.0);
        let lane_a = Rect::new(lanes_area.x, lanes_area.y, lanes_area.w, lane_h);
        let lane_b = Rect::new(
            lanes_area.x,
            lanes_area.y + lane_h + lane_gap,
            lanes_area.w,
            lane_h,
        );

        let draw_mini_lane = |dl: &mut DisplayList,
                              rect: Rect,
                              tag: &str,
                              events: &[(f32, f32, f32)],
                              accent: Color,
                              active: bool| {
            dl.quad_full(
                rect,
                QuadStyle {
                    color_top: theme.surface.recessed.with_alpha(0.92),
                    color_bottom: theme.starfield.hero_plot_bg,
                    radius: 6.0,
                    border_color: if active {
                        accent.with_alpha(0.85)
                    } else {
                        theme.border.subtle.with_alpha(0.45)
                    },
                    border_width: if active { 1.3 } else { 0.85 },
                    emissive: 0.0,
                    hatch_period: 0.0,
                },
            );
            let tag_rect = Rect::new(rect.x + 6.0, rect.y + 2.0, 56.0, rect.h - 4.0);
            draw_mono_text_ui(
                dl,
                tag_rect,
                tag,
                ui.font.nano,
                active,
                if active { accent } else { theme.text.muted },
                TextAlign::Left,
                ui,
            );
            let plot = Rect::new(
                rect.x + 64.0,
                rect.y + 4.0,
                (rect.w - 70.0).max(20.0),
                (rect.h - 8.0).max(10.0),
            );
            for beat in 1..4 {
                let bx = plot.x + plot.w * (beat as f32 / 4.0);
                dl.quad(
                    Rect::new(bx, plot.y, 1.0, plot.h),
                    QuadStyle::solid(theme.border.subtle.with_alpha(0.28)),
                );
            }
            for &(s0, dur, pitch_n) in events {
                let ex = plot.x + s0.clamp(0.0, 0.98) * plot.w;
                let ew = (dur * plot.w).clamp(3.0, (plot.right() - ex).max(2.0));
                let eh = 3.5;
                let ey = plot.bottom() - eh - pitch_n.clamp(0.0, 1.0) * (plot.h - eh).max(1.0);
                dl.quad(
                    Rect::new(ex, ey, ew, eh),
                    QuadStyle::solid(accent.with_alpha(if active { 0.95 } else { 0.65 }))
                        .with_radius(1.5),
                );
            }
        };

        let a_label = prov
            .root_name
            .as_deref()
            .map(|n| format!("A {}", trim_label(n, 6)))
            .unwrap_or_else(|| "A Root".into());
        let b_label = format!("B {}", trim_label(&prov.node_name, 6));
        draw_mini_lane(
            dl,
            lane_a,
            &a_label,
            &prov.root_events,
            theme.accent.routing,
            prov.compare_root_a,
        );
        draw_mini_lane(
            dl,
            lane_b,
            &b_label,
            &prov.output_events,
            theme.accent.edit,
            !prov.compare_root_a,
        );

        // Action button bar at bottom.
        let mut bx = btn_area.x;
        let by = btn_area.y + 6.0;
        let bh = 22.0;
        let gap = 6.0;
        let buttons: [(&str, ProvenanceAction, bool, Color); 5] = [
            (
                "[a] Root A",
                ProvenanceAction::AuditionRootA,
                prov.compare_root_a,
                theme.accent.routing,
            ),
            (
                "[b] Out B",
                ProvenanceAction::AuditionOutputB,
                !prov.compare_root_a,
                theme.accent.edit,
            ),
            (
                if prov.can_freeze {
                    "[k] Keep Here"
                } else {
                    "[k] Edit Node"
                },
                ProvenanceAction::KeepHereFreeze,
                false,
                theme.accent.playhead,
            ),
            (
                "[s] Shared",
                ProvenanceAction::KeepSharedRoot,
                false,
                theme.accent.focus,
            ),
            (
                "Lens →",
                ProvenanceAction::OpenFullLens,
                false,
                theme.text.secondary,
            ),
        ];
        for (lbl, act, active, accent) in buttons {
            let mut st = PillStyle::subtle(theme);
            st.font_size = ui.font.nano;
            st.pad_x = 6.5;
            st.radius = 7.0;
            if active {
                st.fill = theme.tint_surface(accent, 0.34);
                st.border = accent.with_alpha(0.92);
                st.text_color = theme.text.primary;
                st.bold = true;
            } else {
                st.border = accent.with_alpha(0.55);
                st.text_color = accent.brighten(0.15);
            }
            let bw = measure_pill_width_ui(lbl, st, ui);
            if bx + bw > btn_area.right() + 2.0 {
                break;
            }
            let r = Rect::new(bx, by, bw, bh);
            draw_pill_ui(dl, r, lbl, st, ui);
            dl.push_hit(HitTarget::ProvenanceAction(act), HitShape::Rect(r));
            bx += bw + gap;
        }
    });
}
