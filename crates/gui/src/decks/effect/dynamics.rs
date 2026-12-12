//! Compressor & Brickwall Limiter transfer-curve + Gain Reduction visualizers.
use super::{
    draw_card_header, draw_gr_meter_panel, draw_handle_callout_pill, EffectPresentation,
    GrMeterSpec, TransferPlot,
};
use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use cadence_app::view::effect::{COMP_TRANSFER_MAX_DB, COMP_TRANSFER_MIN_DB};
use cadence_app::view::EffectVisualView;

pub(super) fn draw_compressor_visual(
    dl: &mut DisplayList,
    area: Rect,
    visual: &EffectVisualView,
    presentation: EffectPresentation,
    bypassed: bool,
    theme: &Theme,
) {
    let EffectVisualView::Compressor {
        transfer_curve,
        compression_curve,
        threshold_norm,
        knee_span,
        gain_reduction_db,
        gr_hold_db,
        threshold_db,
        ratio,
        makeup_db,
        summary,
        ..
    } = visual
    else {
        return;
    };
    let (threshold_norm, knee_span, gain_reduction_db, gr_hold_db, threshold_db, ratio, makeup_db) = (
        *threshold_norm,
        *knee_span,
        *gain_reduction_db,
        *gr_hold_db,
        *threshold_db,
        *ratio,
        *makeup_db,
    );
    let gr_w = (area.w * 0.16).clamp(96.0, 132.0);
    let (left_card, right_card) = presentation.split_side_card(area, gr_w);

    // Left: Input-vs-Output dB Transfer Curve (-48..+6 dB float headroom).
    let (hdr, body) = presentation.header_and_body(dl, left_card, theme);
    let curve_col = if bypassed {
        theme.text.muted
    } else {
        theme.accent.focus
    };
    draw_card_header(
        dl,
        hdr,
        "TRANSFER  ·  IN vs OUT (dB)",
        summary,
        curve_col,
        theme,
    );

    if transfer_curve.len() >= 2 && body.h >= 40.0 {
        let (upper, x_axis_full) = body.split_bottom(14.0);
        let (y_axis, plot) = upper.split_left(30.0);
        let x_axis = Rect::new(plot.x, x_axis_full.y, plot.w, x_axis_full.h);
        if !plot.is_empty() {
            let tp = TransferPlot { plot };
            let db_span = (COMP_TRANSFER_MAX_DB - COMP_TRANSFER_MIN_DB).max(1.0);
            let db_norm = |db: f32| ((db - COMP_TRANSFER_MIN_DB) / db_span).clamp(0.0, 1.0);
            let font_sz = theme.font.micro;
            let show_plus6_y = plot.h >= 96.0;
            let dense_y = plot.h >= 66.0;
            let show_zero_x = plot.w >= 180.0;
            let dense_x = plot.w >= 260.0;

            for (db, label) in [
                (6.0_f32, "+6"),
                (0.0, "0"),
                (-12.0, "-12"),
                (-24.0, "-24"),
                (-36.0, "-36"),
                (-48.0, "-48"),
            ] {
                let n = db_norm(db);
                let y = tp.py_of(n);
                let x = tp.px_of(n);
                let is_zero = db == 0.0;
                let line_col = theme.grid_line(is_zero);
                dl.fill(Rect::new(plot.x, y, plot.w, 1.0), line_col);
                dl.fill(Rect::new(x, plot.y, 1.0, plot.h), line_col);
                let show_y = is_zero
                    || db == -24.0
                    || db == -48.0
                    || (db == 6.0 && show_plus6_y)
                    || ((db == -12.0 || db == -36.0) && dense_y);
                if show_y {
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
                let show_x = db == -48.0
                    || db == -24.0
                    || db == 6.0
                    || (is_zero && show_zero_x)
                    || ((db == -12.0 || db == -36.0) && dense_x);
                if show_x {
                    let (rx, align) = if db == -48.0 {
                        (Rect::new(plot.x, x_axis.y, 32.0, x_axis.h), TextAlign::Left)
                    } else if db == 6.0 {
                        (
                            Rect::new(plot.right() - 28.0, x_axis.y, 28.0, x_axis.h),
                            TextAlign::Right,
                        )
                    } else {
                        (
                            Rect::new(x - 16.0, x_axis.y, 32.0, x_axis.h),
                            TextAlign::Center,
                        )
                    };
                    dl.text(
                        rx,
                        label,
                        font_sz,
                        is_zero,
                        if is_zero {
                            theme.text.secondary
                        } else {
                            theme.text.muted
                        },
                        align,
                    );
                }
            }

            dl.with_clip(plot, |dl| {
                // Subtle 32-bit float headroom zone above 0 dBFS (> 0 dB input or output lift).
                let zero_n = db_norm(0.0);
                let zero_x = tp.px_of(zero_n);
                let zero_y = tp.py_of(zero_n);
                let headroom_col = theme
                    .translucent_tint(theme.accent.warning_key, if bypassed { 0.08 } else { 0.18 });
                if zero_y > plot.y {
                    dl.fill(
                        Rect::new(plot.x, plot.y, plot.w, (zero_y - plot.y).max(0.0)),
                        headroom_col,
                    );
                }
                if zero_x < plot.right() {
                    dl.fill(
                        Rect::new(
                            zero_x,
                            zero_y,
                            (plot.right() - zero_x).max(0.0),
                            (plot.bottom() - zero_y).max(0.0),
                        ),
                        headroom_col,
                    );
                }
                // Soft-knee vertical band around threshold (±3 dB).
                let kx0 = tp.px_of(knee_span.0);
                let kx1 = tp.px_of(knee_span.1);
                if kx1 > kx0 {
                    dl.fill(
                        Rect::new(kx0, plot.y, kx1 - kx0, plot.h),
                        theme.translucent_tint(
                            theme.accent.warning_key,
                            if bypassed { 0.15 } else { 0.42 },
                        ),
                    );
                }

                // 1:1 unity reference diagonal.
                tp.draw_unity_diagonal(dl, theme);

                // Threshold crosshair.
                let tx = tp.px_of(threshold_norm);
                let ty_unity = tp.py_of(threshold_norm);
                dl.fill(
                    Rect::new(tx, plot.y, 1.0, plot.h),
                    theme.dimmed(
                        theme.accent.warning_key,
                        if bypassed {
                            theme.opacity.faint
                        } else {
                            theme.opacity.secondary
                        },
                    ),
                );
                dl.fill(
                    Rect::new(plot.x, ty_unity, plot.w, 1.0),
                    theme.dimmed(
                        theme.accent.warning_key,
                        if bypassed {
                            theme.opacity.trace
                        } else {
                            theme.opacity.ghost
                        },
                    ),
                );

                // Faint pre-makeup compression curve when makeup gain lifts the output.
                if makeup_db.abs() > 0.25 && compression_curve.len() >= 2 {
                    let cpts: Vec<(f32, f32)> = compression_curve
                        .iter()
                        .map(|&(nx, ny)| (tp.px_of(nx), tp.py_of(ny)))
                        .collect();
                    dl.polyline(
                        &cpts,
                        1.3,
                        theme.dimmed(theme.text.muted, theme.opacity.prominent),
                        theme.glow.none,
                        None,
                    );
                }

                // Active transfer curve with makeup + mix & glowing threshold knee handle halo.
                tp.draw_active_curve(dl, transfer_curve, 2.1, curve_col, bypassed, theme);
                let knee_pt =
                    tp.draw_knee_dot(dl, transfer_curve, threshold_norm, 0.52, bypassed, theme);
                let thr_tag = format!("Thr {threshold_db:.1} dB · {ratio:.1}:1");
                draw_handle_callout_pill(
                    dl,
                    plot,
                    knee_pt,
                    &thr_tag,
                    theme.accent.warning_key,
                    bypassed,
                    theme,
                );
            });
        }
    }

    // Right: Dedicated Live Gain Reduction (GR) Meter Strip.
    if let Some(rcard) = right_card {
        draw_gr_meter_panel(
            dl,
            rcard,
            &GrMeterSpec {
                gain_reduction_db,
                gr_hold_db,
                alert_gr_db: 9.0,
                alert_hold_db: 12.0,
                bypassed,
            },
            theme,
        );
    }
}

pub(super) fn draw_limiter_visual(
    dl: &mut DisplayList,
    area: Rect,
    visual: &EffectVisualView,
    presentation: EffectPresentation,
    bypassed: bool,
    theme: &Theme,
) {
    let EffectVisualView::Limiter {
        ceiling_db,
        input_drive_db,
        transfer_curve,
        gain_reduction_db,
        gr_hold_db,
        modulated,
        ceiling_norm,
        summary,
        ..
    } = visual
    else {
        return;
    };
    let (ceiling_db, input_drive_db, gain_reduction_db, gr_hold_db, modulated, ceiling_norm) = (
        *ceiling_db,
        *input_drive_db,
        *gain_reduction_db,
        *gr_hold_db,
        *modulated,
        *ceiling_norm,
    );
    let gr_w = (area.w * 0.16).clamp(96.0, 132.0);
    let (left_card, right_card) = presentation.split_side_card(area, gr_w);

    // Left: Brickwall Limiter Transfer Curve + Ceiling Line (-48..0 dB).
    let (hdr, body) = presentation.header_and_body(dl, left_card, theme);
    let curve_col = if bypassed {
        theme.text.muted
    } else if modulated {
        theme.accent.modulation
    } else {
        theme.accent.focus
    };
    let ceil_col = if bypassed {
        theme.text.muted
    } else {
        theme.accent.alert
    };
    draw_card_header(
        dl,
        hdr,
        "BRICKWALL  ·  TRANSFER & CEILING",
        summary,
        curve_col,
        theme,
    );

    if transfer_curve.len() >= 2 && body.h >= 40.0 {
        let (upper, x_axis_full) = body.split_bottom(14.0);
        let (y_axis, plot) = upper.split_left(30.0);
        let x_axis = Rect::new(plot.x, x_axis_full.y, plot.w, x_axis_full.h);
        if !plot.is_empty() {
            let tp = TransferPlot { plot };
            let font_sz = theme.font.micro;
            let dense_y = plot.h >= 66.0;

            for (db, label) in [
                (0.0_f32, "0"),
                (-12.0, "-12"),
                (-24.0, "-24"),
                (-36.0, "-36"),
                (-48.0, "-48"),
            ] {
                let n = ((db + 48.0) / 48.0).clamp(0.0, 1.0);
                let y = tp.py_of(n);
                let x = tp.px_of(n);
                let line_col = theme.grid_line(db == 0.0);
                dl.fill(Rect::new(plot.x, y, plot.w, 1.0), line_col);
                dl.fill(Rect::new(x, plot.y, 1.0, plot.h), line_col);
                if dense_y || db == 0.0 || db == -24.0 || db == -48.0 {
                    dl.text(
                        Rect::new(y_axis.x, y - 6.0, y_axis.w - 4.0, 12.0),
                        label,
                        font_sz,
                        false,
                        theme.text.muted,
                        TextAlign::Right,
                    );
                }
                let (rx, align) = if db == -48.0 {
                    (Rect::new(plot.x, x_axis.y, 32.0, x_axis.h), TextAlign::Left)
                } else if db == 0.0 {
                    (
                        Rect::new(plot.right() - 28.0, x_axis.y, 28.0, x_axis.h),
                        TextAlign::Right,
                    )
                } else {
                    (
                        Rect::new(x - 16.0, x_axis.y, 32.0, x_axis.h),
                        TextAlign::Center,
                    )
                };
                dl.text(rx, label, font_sz, false, theme.text.muted, align);
            }

            dl.with_clip(plot, |dl| {
                // Brickwall ceiling forbidden zone above `ceiling_db`.
                let ceil_y = tp.py_of(ceiling_norm);
                if ceil_y > plot.y {
                    dl.fill(
                        Rect::new(plot.x, plot.y, plot.w, (ceil_y - plot.y).max(0.0)),
                        theme.translucent_tint(ceil_col, if bypassed { 0.16 } else { 0.54 }),
                    );
                }

                // 1:1 unity reference diagonal.
                tp.draw_unity_diagonal(dl, theme);

                // Effective threshold where driven input meets ceiling.
                let knee_in_db = (ceiling_db - input_drive_db).clamp(-48.0, 0.0);
                let knee_norm = ((knee_in_db + 48.0) / 48.0).clamp(0.0, 1.0);
                let knee_x = tp.px_of(knee_norm);
                dl.fill(
                    Rect::new(knee_x, plot.y, 1.0, plot.h),
                    theme.dimmed(
                        theme.accent.warning_key,
                        if bypassed {
                            theme.opacity.faint
                        } else {
                            theme.opacity.muted
                        },
                    ),
                );

                // Glowing horizontal brickwall ceiling line.
                dl.polyline(
                    &[(plot.x, ceil_y), (plot.right(), ceil_y)],
                    1.7,
                    ceil_col,
                    if bypassed { 0.0 } else { 0.48 },
                    None,
                );

                // Active brickwall transfer curve & glowing knee handle where input meets ceiling.
                tp.draw_active_curve(dl, transfer_curve, 2.2, curve_col, bypassed, theme);
                let knee_pt =
                    tp.draw_knee_dot(dl, transfer_curve, knee_norm, 0.54, bypassed, theme);
                let ctag = if input_drive_db.abs() >= 0.05 {
                    format!("Ceil {ceiling_db:.1} dB · +{input_drive_db:.1} dB")
                } else {
                    format!("Ceil {ceiling_db:.1} dB")
                };
                draw_handle_callout_pill(dl, plot, knee_pt, &ctag, ceil_col, bypassed, theme);
            });
        }
    }

    // Right: Dedicated Live Gain Reduction (GR) Meter Strip.
    if let Some(rcard) = right_card {
        draw_gr_meter_panel(
            dl,
            rcard,
            &GrMeterSpec {
                gain_reduction_db,
                gr_hold_db,
                alert_gr_db: 6.0,
                alert_hold_db: 9.0,
                bypassed,
            },
            theme,
        );
    }
}
