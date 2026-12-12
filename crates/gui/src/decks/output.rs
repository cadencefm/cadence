//! GPU Output deck: trigger-locked phosphor oscilloscope inside a recessed glass
//! stage + 32-bit float `-60..+6 dBFS` stereo peak/RMS VU meters with `0 dB` hairline,
//! pre-fader ticks, peak-hold ticks, live stereo phase correlation bar, `HOT`/`!CLIP`
//! status badges, and live Master dynamics gain reduction telemetry.
use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::layout_stack::CardShell;
use crate::widgets::studio::{
    correlation_height, GrMeter, MeterOrientation, Oscilloscope, StereoMeter,
};
use cadence_app::view::{OutputDeckView, UiModeKind, METER_SCALE_MARKS};

pub(crate) use crate::widgets::studio::METER_ZERO_DB_NORM;

pub fn draw_output(
    dl: &mut DisplayList,
    area: Rect,
    view: &OutputDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let frame_accent = if view.clipped {
        theme.meter.clip
    } else if view.hot {
        theme.meter.hot
    } else {
        theme.accent.routing
    };
    let right_badge = if view.clipped {
        Some("!CLIP")
    } else if view.hot {
        Some("HOT")
    } else {
        None
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: view.title,
            right_badge,
            accent: frame_accent,
            focused,
            mode,
        },
        theme,
    );
    if inner.w < 120.0 || inner.h < 22.0 {
        return;
    }

    dl.with_lens_geometry(inner, theme, |dl, inner, theme| {
        let meter_w = (inner.w * 0.44)
            .clamp(270.0, 460.0)
            .min((inner.w * 0.58).max(160.0));
        let (scope_area, meter_area) = inner.split_right(meter_w);
        let scope_box = Rect::new(
            scope_area.x,
            scope_area.y,
            (scope_area.w - 10.0).max(0.0),
            scope_area.h,
        );

        // Recessed 2-stop glass stage + trigger-locked rising-zero-crossing phosphor oscilloscope.
        if !scope_box.is_empty() {
            let mut scope_shell = CardShell::stage_glass(theme.radii.pill, 3.0, 2.0);
            scope_shell.shadow_offset_y = 2.0;
            scope_shell.shadow_expand = 0.5;
            scope_shell.shadow_alpha = 0.16;
            scope_shell.sheen_inset_x = 8.0;
            let scope_inner = scope_shell.draw(dl, scope_box, theme);
            if view.waveform.len() >= 2 {
                Oscilloscope::new(&view.waveform, theme.accent.routing)
                    .stroke_width(1.75)
                    .framed(false)
                    .show_graticules(true)
                    .trigger_lock(true)
                    .draw(dl, scope_inner, theme);
            } else {
                dl.text(
                    scope_inner,
                    "Awaiting engine waveform",
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
            }
        }

        // Right stereo VU meters on -60..+6 dBFS scale: L/R peak + inner RMS + peak-hold +
        // pre-fader input ticks + live stereo phase correlation bar (-1..+1).
        let show_corr = meter_area.h >= 34.0;
        let lbl_w = 14.0;
        let readout_w = theme.scale_px(72.0).max(66.0);
        let track_x = meter_area.x + lbl_w + 3.0;
        let track_w = (meter_area.w - lbl_w - readout_w - 8.0).max(32.0);
        let show_ruler = meter_area.h >= 62.0 && (track_w - 2.0) >= 110.0;
        let ruler_h = if show_ruler { 13.0 } else { 0.0 };
        let status_gap = if show_ruler { 0.0 } else { 3.0 };
        let show_status = meter_area.h >= 50.0;
        let status_h = if show_status { 16.0 } else { 0.0 };
        let extra_h = ruler_h + status_gap + status_h;
        let max_meter_h = theme.scale_px(64.0).max(52.0);
        let meter_block_h = if meter_area.h >= 62.0 {
            (meter_area.h - extra_h).clamp(38.0, max_meter_h)
        } else {
            (meter_area.h - extra_h).clamp(20.0, 38.0)
        };
        let total_block_h = meter_block_h + extra_h;
        let block_y = meter_area.y + ((meter_area.h - total_block_h) * 0.5).max(0.0);
        let meter_rect = Rect::new(track_x, block_y, track_w, meter_block_h);

        let corr = if view.observed && view.stereo_correlation.is_finite() {
            view.stereo_correlation.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let mut stereo = StereoMeter::from_norms(view.meter)
            .hot(view.hot)
            .clipped(view.clipped)
            .is_master(true)
            .observed(view.observed)
            .orientation(MeterOrientation::Horizontal)
            .channel_gap(2.0)
            .show_graticules(true);
        if !show_corr {
            stereo.correlation = None;
        } else {
            stereo = stereo.correlation(corr);
        }
        stereo.draw(dl, meter_rect, theme);

        // Channel labels ("L", "R", "±") and fixed-width dB / phase correlation readouts
        // aligned 1:1 with StereoMeter's internal bar geometry.
        let (bars_h, corr_row) = if show_corr && meter_block_h >= 16.0 {
            let corr_h = correlation_height(meter_block_h, theme);
            let bh = (meter_block_h - corr_h - 2.0).max(2.0);
            (bh, Some((meter_rect.bottom() - corr_h - 1.5, corr_h + 3.0)))
        } else {
            (meter_block_h, None)
        };
        let ch_h = ((bars_h - 2.0) * 0.5).max(8.0);
        let readout_x = meter_area.right() - readout_w;
        for (idx, (ch_lbl, peak, db_text)) in [
            ("L", view.peak_left, view.peak_left_db.as_str()),
            ("R", view.peak_right, view.peak_right_db.as_str()),
        ]
        .into_iter()
        .enumerate()
        {
            let ry = meter_rect.y + idx as f32 * (ch_h + 2.0);
            dl.text(
                Rect::new(meter_area.x, ry, lbl_w, ch_h),
                ch_lbl,
                theme.font.small,
                true,
                theme.accent.routing,
                TextAlign::Left,
            );
            let is_over = view.observed && peak > 1.0;
            dl.text(
                Rect::new(readout_x, ry, readout_w, ch_h),
                db_text,
                theme.font.small,
                is_over,
                if is_over {
                    theme.meter.clip
                } else {
                    theme.text.secondary
                },
                TextAlign::Right,
            );
        }

        if let Some((cy, ch)) = corr_row {
            let corr_col = if !view.observed {
                theme.text.muted
            } else if corr < 0.0 {
                theme.meter.clip
            } else if corr < 0.25 {
                theme.meter.high
            } else {
                theme.meter.mid
            };
            dl.text(
                Rect::new(meter_area.x, cy, lbl_w, ch),
                "±",
                theme.font.micro,
                true,
                corr_col,
                TextAlign::Left,
            );
            let corr_str = if view.observed {
                format!("ph {corr:+.2}")
            } else {
                "ph   --".into()
            };
            dl.text(
                Rect::new(readout_x, cy, readout_w, ch),
                corr_str,
                theme.font.micro,
                view.observed && corr < 0.0,
                corr_col,
                TextAlign::Right,
            );
        }

        let inner_track = meter_rect.inset(1.0, 0.0);
        if show_ruler {
            let ruler_y = meter_rect.bottom() + 1.0;
            let font_sz = theme.font.nano;
            let cw = theme.char_width(font_sz);
            let mut last_right = f32::NEG_INFINITY;
            for &(norm, is_headroom, is_zero, label) in METER_SCALE_MARKS.iter().rev() {
                let x = inner_track.x + inner_track.w * norm;
                let w = (label.len() as f32 * cw + 2.0).ceil();
                let (rx, align) = if is_headroom {
                    (
                        Rect::new(inner_track.right() - w, ruler_y, w, 11.0),
                        TextAlign::Right,
                    )
                } else {
                    let left = (x - w * 0.5).max(inner_track.x);
                    (Rect::new(left, ruler_y, w, 11.0), TextAlign::Center)
                };
                if rx.x < last_right + 2.0 {
                    continue;
                }
                last_right = rx.right();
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

        let status_y = if show_ruler {
            meter_rect.bottom() + 13.0
        } else {
            meter_rect.bottom() + 3.0
        };
        if meter_area.bottom() >= status_y + 14.0 {
            let row = Rect::new(
                meter_area.x,
                status_y,
                meter_area.w,
                (meter_area.bottom() - status_y).min(16.0),
            );
            let mut right_edge = row.right();

            // Far-right headroom status badge: !CLIP (red) or HOT (amber).
            if view.clipped || view.hot {
                let (label, accent, glow, w) = if view.clipped {
                    ("!CLIP", theme.meter.clip, theme.glow.clip * 0.45, 48.0)
                } else {
                    ("HOT", theme.meter.hot, 0.18, 38.0)
                };
                let prect = Rect::new(right_edge - w, row.y + 0.5, w, (row.h - 1.0).max(12.0));
                let (pbg, _, pfg) = theme.pill_colors(accent, false);
                dl.panel(
                    prect,
                    pbg,
                    theme.focus_ring(accent),
                    theme.radii.badge,
                    theme.stroke.hairline,
                    glow,
                );
                dl.text(prect, label, theme.font.micro, true, pfg, TextAlign::Center);
                right_edge = prect.x - 6.0;
            }

            // Live Master dynamics GR meter (`GrMeter`) with tag (`LIM` / `CMP`).
            if let Some(tag) = view.master_gr_tag {
                let avail_for_gr = right_edge - row.x;
                let gr_w = if avail_for_gr >= 230.0 {
                    118.0
                } else if avail_for_gr >= 175.0 {
                    92.0
                } else {
                    0.0
                };
                if gr_w > 0.0 {
                    let tag_w = 24.0;
                    let total_w = tag_w + 4.0 + gr_w;
                    let gx = right_edge - total_w;
                    let active_gr = view.master_gr_db > 0.05 || view.master_gr_hold_db > 0.05;
                    let tag_col = if view.master_gr_db >= 6.0 || view.master_gr_hold_db >= 9.0 {
                        theme.meter.clip
                    } else if active_gr {
                        theme.meter.gr
                    } else {
                        theme.text.muted
                    };
                    dl.text(
                        Rect::new(gx, row.y, tag_w, row.h),
                        tag,
                        theme.font.micro,
                        active_gr,
                        tag_col,
                        TextAlign::Right,
                    );
                    GrMeter::new(view.master_gr_db, view.master_gr_hold_db)
                        .orientation(MeterOrientation::Horizontal)
                        .show_readout(true)
                        .draw(
                            dl,
                            Rect::new(gx + tag_w + 4.0, row.y + 1.5, gr_w, (row.h - 3.0).max(10.0)),
                            theme,
                        );
                    right_edge = gx - 8.0;
                }
            }

            let left_w = (right_edge - row.x).max(0.0);
            let hold_str = view
                .hold_summary
                .as_deref()
                .unwrap_or("Unity 32-bit float · 0 dBFS DAC/WAV");
            let max_chars = (left_w / theme.char_width(theme.font.caption)).max(8.0) as usize;
            dl.text(
                Rect::new(row.x, row.y, left_w, row.h),
                trim_label(hold_str, max_chars),
                theme.font.caption,
                view.clipped,
                if view.clipped {
                    theme.meter.clip
                } else if view.hot {
                    theme.meter.hot
                } else {
                    theme.text.muted
                },
                TextAlign::Left,
            );
        }
    });
}

/// Shared DSP CPU load color ramp reused by the top chrome DSP pill and Devices Audio CPU card.
pub fn dsp_cpu_color(cpu_load: f32, overloaded: bool, theme: &Theme) -> crate::theme::Color {
    if cpu_load >= 0.85 || overloaded {
        theme.meter.clip
    } else if cpu_load >= 0.70 {
        theme.meter.hot
    } else if cpu_load >= 0.45 {
        theme.meter.mid
    } else {
        theme.meter.low
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::StereoMeterNorms;

    #[test]
    fn master_output_ruler_orders_db_marks_left_to_right_without_overlap() {
        let theme = Theme::cadence_dark();
        let view = OutputDeckView {
            title: "MASTER OUTPUT · 32-bit float",
            waveform: vec![0.0; 64],
            meter: StereoMeterNorms::from_peaks([0.75, 0.72]),
            peak_left_db: "-2.4 dB".into(),
            peak_right_db: "-2.9 dB".into(),
            hold_summary: Some("Hold L   -1.5 R   -1.9".into()),
            input_left: Some(0.8),
            input_right: Some(0.8),
            input_hold_left: Some(0.85),
            input_hold_right: Some(0.85),
            peak_left: 0.75,
            peak_right: 0.72,
            rms_left: 0.45,
            rms_right: 0.42,
            stereo_correlation: 0.72,
            hold_left: Some(0.84),
            hold_right: Some(0.80),
            hot: false,
            clipped: false,
            master_gr_db: 0.0,
            master_gr_hold_db: 0.0,
            master_gr_tag: None,
            observed: true,
        };
        let mut dl = DisplayList::new(1040.0, 116.0, 1.0);
        draw_output(
            &mut dl,
            Rect::new(0.0, 0.0, 1040.0, 116.0),
            &view,
            false,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);

        let marks: Vec<_> = ["-48", "-24", "-12", "0", "+6"]
            .into_iter()
            .map(|lbl| {
                dl.base
                    .texts
                    .iter()
                    .find(|t| t.text == lbl)
                    .unwrap_or_else(|| panic!("expected ruler mark {lbl:?}"))
            })
            .collect();
        for pair in marks.windows(2) {
            assert!(
                pair[0].rect.right() <= pair[1].rect.x,
                "ruler marks {:?} ({:?}) and {:?} ({:?}) must increase left-to-right without overlap",
                pair[0].text,
                pair[0].rect,
                pair[1].text,
                pair[1].rect,
            );
        }
        let zero_mark = marks[3];
        assert!(zero_mark.bold, "0 dB mark must render bold");
        assert_eq!(zero_mark.color, theme.text.secondary);
    }
}
