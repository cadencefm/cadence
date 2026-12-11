//! Parametric Studio EQ response visualizer for the GPU Effect deck.
use super::{
    build_curve_pts, draw_card_header, draw_control_handle, draw_curve_corridor,
    draw_freq_ticks_and_grid, draw_handle_callout_pill_avoiding, sample_curve_y,
    EffectPresentation,
};
use crate::display::{DisplayList, Rect, TextAlign};
use crate::hit::{EffectHit, EqBandKind, HitTarget};
use crate::theme::Theme;
use cadence_app::view::EffectVisualView;

pub(super) fn draw_eq_visual(
    dl: &mut DisplayList,
    area: Rect,
    visual: &EffectVisualView,
    presentation: EffectPresentation,
    bypassed: bool,
    theme: &Theme,
) {
    let EffectVisualView::Eq {
        freq_axis,
        curve_db,
        live_curve_db,
        hpf_norm,
        hpf_active,
        low_db,
        mid_db,
        mid_hz_norm,
        mid_q_span,
        mod_mid_hz_norm,
        high_db,
        band_norms,
        mid_callout,
        hp_callout,
        summary,
        ..
    } = visual
    else {
        return;
    };
    let (
        live_curve_db,
        hpf_norm,
        hpf_active,
        low_db,
        mid_db,
        mid_hz_norm,
        mid_q_span,
        mod_mid_hz_norm,
        high_db,
        band_norms,
    ) = (
        live_curve_db.as_deref(),
        *hpf_norm,
        *hpf_active,
        *low_db,
        *mid_db,
        *mid_hz_norm,
        *mid_q_span,
        *mod_mid_hz_norm,
        *high_db,
        *band_norms,
    );
    let (hdr, body) = presentation.header_and_body(dl, area, theme);
    let curve_col = if bypassed {
        theme.text.muted
    } else {
        theme.accent.focus
    };
    draw_card_header(dl, hdr, "STUDIO EQ  ·  RESPONSE", summary, curve_col, theme);
    if curve_db.len() < 2 || body.h < 40.0 {
        return;
    }

    let (upper, x_axis_full) = body.split_bottom(14.0);
    let (y_axis, plot) = upper.split_left(32.0);
    let x_axis = Rect::new(plot.x, x_axis_full.y, plot.w, x_axis_full.h);
    if plot.is_empty() {
        return;
    }

    let bounds = [-18.0_f32, 18.0_f32];
    let y_of_db = |db: f32| -> f32 {
        let yn = ((db - bounds[0]) / (bounds[1] - bounds[0])).clamp(0.0, 1.0);
        plot.bottom() - 3.0 - yn * (plot.h - 6.0).max(1.0)
    };

    // Calibrated dB gridlines + left labels.
    let font_sz = theme.font.micro;
    for (db, label, show_label) in [
        (18.0_f32, "+18", true),
        (12.0, "+12", true),
        (6.0, "+6", false),
        (0.0, "0dB", true),
        (-6.0, "-6", false),
        (-12.0, "-12", true),
        (-18.0, "-18", true),
    ] {
        let y = y_of_db(db);
        let is_zero = db == 0.0;
        dl.fill(
            Rect::new(plot.x, y, plot.w, if is_zero { 1.2 } else { 1.0 }),
            theme.grid_line(is_zero),
        );
        if show_label {
            dl.text(
                Rect::new(y_axis.x, y - 6.0, y_axis.w - 4.0, 12.0),
                label,
                font_sz,
                is_zero,
                if is_zero {
                    theme.text.secondary
                } else {
                    theme.text.muted
                },
                TextAlign::Right,
            );
        }
    }

    draw_freq_ticks_and_grid(dl, plot, x_axis, freq_axis, theme);

    dl.with_clip(plot, |dl| {
        let zero_y = y_of_db(0.0);

        if hpf_active {
            let hx = plot.x + plot.w * hpf_norm.clamp(0.0, 1.0);
            dl.fill(
                Rect::new(plot.x, plot.y, (hx - plot.x).max(0.0), plot.h),
                theme
                    .translucent_tint(theme.accent.warning_key, if bypassed { 0.12 } else { 0.32 }),
            );
            dl.fill(
                Rect::new(hx, plot.y, 1.0, plot.h),
                theme.dimmed(
                    theme.accent.warning_key,
                    if bypassed {
                        theme.opacity.faint
                    } else {
                        theme.opacity.subdued
                    },
                ),
            );
        }

        // Parametric Mid-band Q bandwidth ribbon + edge markers.
        let qx0 = plot.x + plot.w * mid_q_span.0.clamp(0.0, 1.0);
        let qx1 = plot.x + plot.w * mid_q_span.1.clamp(0.0, 1.0);
        let mid_x = plot.x + plot.w * mid_hz_norm.clamp(0.0, 1.0);
        let mid_y = sample_curve_y(curve_db, mid_hz_norm, bounds, plot);
        let mid_col = if bypassed {
            theme.text.muted
        } else {
            theme.accent.focus
        };
        if qx1 > qx0 {
            let emphasis = if bypassed {
                0.12
            } else if mid_db.abs() > 0.1 {
                0.48
            } else {
                0.28
            };
            dl.fill(
                Rect::new(qx0, plot.y, qx1 - qx0, plot.h),
                theme.translucent_tint(mid_col, emphasis),
            );
            let edge_col = theme.dimmed(
                mid_col,
                if bypassed {
                    theme.opacity.trace
                } else {
                    theme.opacity.faint
                },
            );
            dl.fill(Rect::new(qx0, plot.y, 1.0, plot.h), edge_col);
            dl.fill(Rect::new(qx1, plot.y, 1.0, plot.h), edge_col);
        }
        dl.fill(
            Rect::new(mid_x - 0.5, plot.y, 1.0, plot.h),
            theme.dimmed(
                mid_col,
                if bypassed {
                    theme.opacity.faint
                } else {
                    theme.opacity.muted
                },
            ),
        );

        // Shaded live modulation sweep corridor between static and automated EQ curves.
        if let Some(live) = live_curve_db {
            if live.len() >= 2 && !bypassed {
                draw_curve_corridor(
                    dl,
                    plot,
                    curve_db,
                    live,
                    bounds,
                    theme.accent.modulation,
                    theme,
                );
            }
        }

        let pts = build_curve_pts(curve_db, bounds, plot);
        dl.polyline(
            &pts,
            2.0,
            curve_col,
            if bypassed {
                0.0
            } else {
                theme.glow.scope * 0.8
            },
            Some((zero_y, if bypassed { 0.05 } else { 0.18 })),
        );

        if let Some(live) = live_curve_db {
            if live.len() >= 2 && !bypassed {
                let lpts = build_curve_pts(live, bounds, plot);
                dl.polyline(
                    &lpts,
                    1.85,
                    theme.accent.modulation,
                    theme.glow.scope * 0.85,
                    None,
                );
                if let Some(mod_nx) = mod_mid_hz_norm {
                    let mx = plot.x + plot.w * mod_nx.clamp(0.0, 1.0);
                    let my = sample_curve_y(live, mod_nx, bounds, plot);
                    draw_control_handle(
                        dl,
                        mx,
                        my,
                        theme.accent.modulation,
                        true,
                        false,
                        0.55,
                        theme,
                    );
                }
            }
        }

        // Band 2D control handle rings (HPF + Low/High shelves).
        let hx = plot.x + plot.w * hpf_norm.clamp(0.0, 1.0);
        let hy = sample_curve_y(curve_db, hpf_norm, bounds, plot);
        if hpf_active {
            let col = if bypassed {
                theme.text.muted
            } else {
                theme.accent.warning_key
            };
            draw_control_handle(dl, hx, hy, col, false, bypassed, 0.42, theme);
        }
        if presentation == EffectPresentation::Editor {
            dl.push_hit_circle(
                [hx, hy],
                10.0,
                HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Hpf)),
            );
        }
        for (idx, hit_band, col_base) in [
            (0usize, EqBandKind::Low, theme.accent.routing),
            (2usize, EqBandKind::High, theme.accent.playhead),
        ] {
            let bn = band_norms[idx];
            let bx = plot.x + plot.w * bn.clamp(0.0, 1.0);
            let by = sample_curve_y(curve_db, bn, bounds, plot);
            let col = if bypassed { theme.text.muted } else { col_base };
            draw_control_handle(dl, bx, by, col, false, bypassed, 0.38, theme);
            if presentation == EffectPresentation::Editor {
                dl.push_hit_circle(
                    [bx, by],
                    10.0,
                    HitTarget::Effect(EffectHit::EqBandHandle(hit_band)),
                );
            }
        }

        // Dedicated Mid-band 2D handle ring + Q bandwidth bracket + crisp badge.
        if qx1 - qx0 >= 8.0 {
            let bw_y = mid_y.clamp(plot.y + 8.0, plot.bottom() - 8.0);
            dl.fill(
                Rect::new(qx0, bw_y - 0.75, qx1 - qx0, 1.5),
                theme.dimmed(
                    mid_col,
                    if bypassed {
                        theme.opacity.faint
                    } else {
                        theme.opacity.subdued
                    },
                ),
            );
            let cap_col = theme.dimmed(
                mid_col,
                if bypassed {
                    theme.opacity.ghost
                } else {
                    theme.opacity.strong
                },
            );
            dl.fill(Rect::new(qx0, bw_y - 4.0, 1.5, 8.0), cap_col);
            dl.fill(Rect::new(qx1 - 1.5, bw_y - 4.0, 1.5, 8.0), cap_col);
        }
        draw_control_handle(dl, mid_x, mid_y, mid_col, true, bypassed, 0.55, theme);
        if presentation == EffectPresentation::Editor {
            dl.push_hit_circle(
                [mid_x, mid_y],
                10.0,
                HitTarget::Effect(EffectHit::EqBandHandle(EqBandKind::Mid)),
            );
        }

        let mut placed_callouts = Vec::with_capacity(4);
        draw_handle_callout_pill_avoiding(
            dl,
            plot,
            [mid_x, mid_y],
            mid_callout,
            mid_col,
            bypassed,
            &mut placed_callouts,
            theme,
        );

        if let Some(hp_tag) = hp_callout.as_deref() {
            draw_handle_callout_pill_avoiding(
                dl,
                plot,
                [hx, hy],
                hp_tag,
                theme.accent.warning_key,
                bypassed,
                &mut placed_callouts,
                theme,
            );
        }
        let lx = plot.x + plot.w * band_norms[0].clamp(0.0, 1.0);
        let ly = sample_curve_y(curve_db, band_norms[0], bounds, plot);
        if low_db.abs() >= 0.1 {
            draw_handle_callout_pill_avoiding(
                dl,
                plot,
                [lx, ly],
                &format!("L {low_db:+.1}dB"),
                theme.accent.routing,
                bypassed,
                &mut placed_callouts,
                theme,
            );
        }
        let hix = plot.x + plot.w * band_norms[2].clamp(0.0, 1.0);
        let hiy = sample_curve_y(curve_db, band_norms[2], bounds, plot);
        if high_db.abs() >= 0.1 {
            draw_handle_callout_pill_avoiding(
                dl,
                plot,
                [hix, hiy],
                &format!("H {high_db:+.1}dB"),
                theme.accent.playhead,
                bypassed,
                &mut placed_callouts,
                theme,
            );
        }
    });
}
