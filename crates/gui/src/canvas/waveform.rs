//! `WaveformDrawerView` canvas (`PEAK_BINS` stereo envelope, top overview minimap with
//! zoom/loop/slices, time/frame ruler, trim region, loop brackets, transient/grid slice
//! markers, live voice playheads, and live recording monitor) plus reusable
//! `draw_waveform_peaks_box` shared with `SheetPreviewView::Waveform`.

use crate::canvas::piano_roll::draw_drawer_shell;
use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_mono_text, draw_pill, measure_pill_width, truncate_mono_path, PillStyle,
};
use crate::widgets::studio::{MeterOrientation, Oscilloscope, StereoMeter};
use cadence_app::view::prelude::SampleLoopMode;
use cadence_app::view::WaveformDrawerView;

const MINIMAP_H: f32 = 26.0;
const RULER_H: f32 = 16.0;
const REC_BAR_H: f32 = 34.0;

/// Shared oscilloscope/sample peak plot box composed by `WaveformDrawerView` and `SheetPreviewView::Waveform`.
pub fn draw_waveform_peaks_box(
    dl: &mut DisplayList,
    rect: Rect,
    peaks: &[(f32, f32)],
    wave_color: Color,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    dl.panel(
        rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let inner = rect.inset(4.0, 4.0);
    if inner.is_empty() {
        return;
    }

    // Center zero-crossing & ±50% amplitude graticules.
    let mid_y = inner.y + inner.h * 0.5;
    dl.fill(
        Rect::new(inner.x, inner.y + inner.h * 0.25, inner.w, 1.0),
        theme.grid_line(false),
    );
    dl.fill(
        Rect::new(inner.x, inner.y + inner.h * 0.75, inner.w, 1.0),
        theme.grid_line(false),
    );
    dl.fill(
        Rect::new(inner.x, mid_y - 0.5, inner.w, 1.0),
        theme.grid_line(true),
    );

    if peaks.is_empty() {
        draw_mono_text(
            dl,
            inner,
            "No audio buffer loaded — press [e] -> [b] to browse samples",
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    } else {
        dl.peak_envelope(inner, peaks, wave_color, theme.glow.scope * 0.75);
    }
}

/// Shared antialiased time-domain oscilloscope polyline renderer delegating to [`Oscilloscope`].
pub fn draw_oscilloscope_trace(
    dl: &mut DisplayList,
    rect: Rect,
    samples: &[f32],
    stroke_width: f32,
    wave_color: Color,
    fill_alpha: Option<f32>,
    theme: &Theme,
) {
    Oscilloscope::new(samples, wave_color)
        .stroke_width(stroke_width)
        .fill_alpha(fill_alpha)
        .framed(false)
        .draw(dl, rect, theme);
}

/// Framed recessed oscilloscope box used in the top chrome bar and Audio I/O telemetry card.
pub fn draw_oscilloscope_box(
    dl: &mut DisplayList,
    rect: Rect,
    samples: &[f32],
    stroke_width: f32,
    wave_color: Color,
    theme: &Theme,
) {
    Oscilloscope::new(samples, wave_color)
        .stroke_width(stroke_width)
        .framed(true)
        .draw(dl, rect, theme);
}

/// Render `WaveformDrawerView` and return the screen-space `[x, y]` of the selected slice or region.
pub fn draw_waveform_drawer(
    dl: &mut DisplayList,
    rect: Rect,
    wv: &WaveformDrawerView,
    has_focus: bool,
    theme: &Theme,
) -> [f32; 2] {
    if rect.is_empty() {
        return rect.center();
    }
    dl.with_clip(rect, |dl| {
        let sample_lbl = wv
            .sample_label
            .as_deref()
            .map(|p| truncate_mono_path(p, 190.0, theme.font.small, theme))
            .unwrap_or_else(|| "Unassigned".into());
        let zoom_pct = if wv.total_frames > 0 && wv.view_end > wv.view_start {
            ((wv.total_frames as f32) / ((wv.view_end - wv.view_start) as f32)).max(1.0)
        } else {
            1.0
        };
        let meta = format!(
            "{} · Root {} · {:.1}× · {:?} · {} slices",
            sample_lbl,
            wv.root_note_name,
            zoom_pct,
            wv.loop_mode,
            wv.slices.len()
        );
        let inner = draw_drawer_shell(
            dl,
            rect,
            "SAMPLER WAVEFORM",
            &wv.title,
            &meta,
            has_focus,
            theme,
        );
        if inner.is_empty() {
            return rect.center();
        }

        let show_rec = wv.record_armed || wv.input_active;
        let show_minimap = !wv.overview_peaks.is_empty() && wv.total_frames > 0 && inner.h >= 120.0;
        let mut cursor_y = inner.y;

        // 1. Top overview minimap showing full waveform, loop region, slice ticks, and active zoom viewport.
        if show_minimap {
            let mm_rect = Rect::new(
                inner.x + 4.0,
                cursor_y,
                (inner.w - 8.0).max(24.0),
                MINIMAP_H,
            );
            draw_overview_minimap(dl, mm_rect, wv, theme);
            cursor_y = mm_rect.bottom() + 4.0;
        }

        // 2. Time/frame ruler strip above main zoomed waveform.
        let show_ruler = !wv.ruler_ticks.is_empty() && inner.h >= 96.0;
        if show_ruler {
            let ruler_rect = Rect::new(inner.x + 4.0, cursor_y, (inner.w - 8.0).max(24.0), RULER_H);
            draw_time_ruler(dl, ruler_rect, &wv.ruler_ticks, theme);
            cursor_y = ruler_rect.bottom() + 2.0;
        }

        let rec_space = if show_rec && inner.h >= 140.0 {
            REC_BAR_H + 5.0
        } else {
            0.0
        };
        let plot = Rect::new(
            inner.x + 4.0,
            cursor_y,
            (inner.w - 8.0).max(24.0),
            (inner.bottom() - rec_space - cursor_y - 2.0).max(48.0),
        );
        draw_waveform_peaks_box(dl, plot, &wv.peaks, theme.accent.routing, theme);

        let wave = plot.inset(4.0, 4.0);
        let v_start = wv.view_start;
        let v_end = wv.view_end.max(v_start + 1);
        let v_span = (v_end - v_start) as f32;
        let frame_to_x = |frame: usize| -> Option<f32> {
            if frame < v_start || frame > v_end {
                None
            } else {
                Some(wave.x + wave.w * ((frame - v_start) as f32 / v_span))
            }
        };

        let focal_anchor = dl.with_clip(wave, |dl| {
            // 3. Dim trimmed-out head/tail outside `[sample_start, sample_end]`.
            if wv.sample_start > v_start {
                let sx = frame_to_x(wv.sample_start.min(v_end)).unwrap_or(wave.right());
                dl.fill(
                    Rect::new(wave.x, wave.y, (sx - wave.x).max(0.0), wave.h),
                    theme.scrim(0.85),
                );
                dl.fill(Rect::new(sx - 1.0, wave.y, 2.0, wave.h), theme.accent.focus);
            }
            if wv.sample_end < v_end && wv.sample_end > 0 {
                let ex = frame_to_x(wv.sample_end.max(v_start)).unwrap_or(wave.x);
                dl.fill(
                    Rect::new(ex, wave.y, (wave.right() - ex).max(0.0), wave.h),
                    theme.scrim(0.85),
                );
                dl.fill(Rect::new(ex - 1.0, wave.y, 2.0, wave.h), theme.accent.focus);
            }

            // 4. Sustain loop bracket (`loop_start .. loop_end`).
            if wv.loop_mode != SampleLoopMode::Off && wv.loop_end > wv.loop_start {
                let lx0 = wave.x
                    + wave.w
                        * ((wv.loop_start.saturating_sub(v_start)) as f32 / v_span).clamp(0.0, 1.0);
                let lx1 = wave.x
                    + wave.w
                        * ((wv.loop_end.saturating_sub(v_start)) as f32 / v_span).clamp(0.0, 1.0);
                if lx1 > lx0 + 2.0 {
                    dl.hatched_band(
                        Rect::new(lx0, wave.y, lx1 - lx0, 16.0),
                        theme.translucent_tint(theme.accent.playhead, 0.92),
                        theme.accent.playhead,
                        2.0,
                        10.0,
                        theme.glow.playhead * 0.35,
                    );
                    dl.fill(Rect::new(lx0, wave.y, 1.5, wave.h), theme.accent.playhead);
                    dl.fill(
                        Rect::new(lx1 - 1.5, wave.y, 1.5, wave.h),
                        theme.accent.playhead,
                    );
                }
            }

            // 5. Transient / grid `SliceMarkerView` flags & vertical lines.
            let mut anchor = wave.center();
            for sl in &wv.slices {
                if let Some(sx) = frame_to_x(sl.frame) {
                    let col = if sl.selected {
                        theme.accent.edit
                    } else {
                        theme.dimmed(theme.accent.warning_key, 0.82)
                    };
                    dl.fill(
                        Rect::new(
                            sx - 0.75,
                            wave.y,
                            if sl.selected { 2.0 } else { 1.25 },
                            wave.h,
                        ),
                        col,
                    );
                    let flag_txt = sl
                        .label
                        .clone()
                        .unwrap_or_else(|| format!("#{}", sl.index + 1));
                    let mut st = if sl.selected {
                        PillStyle::solid_accent(
                            theme.accent.edit,
                            theme.glow.edit_border * 0.5,
                            theme,
                        )
                    } else {
                        PillStyle::badge(theme.accent.warning_key, theme)
                    };
                    st.font_size = 10.0;
                    st.pad_x = 4.5;
                    let fw = measure_pill_width(&flag_txt, st, theme);
                    let fx = sx.min((wave.right() - fw).max(wave.x));
                    draw_pill(
                        dl,
                        Rect::new(fx, wave.y + 4.0, fw, 17.0),
                        &flag_txt,
                        st,
                        theme,
                    );
                    if sl.selected {
                        anchor = [sx, wave.y + wave.h * 0.45];
                    }
                }
            }

            // 6. Live voice playhead needles.
            for &ph in &wv.playheads {
                if let Some(px) = frame_to_x(ph) {
                    dl.rounded_glow(
                        Rect::new(px - 1.0, wave.y, 2.2, wave.h),
                        theme.accent.playhead,
                        1.0,
                        theme.glow.playhead,
                    );
                }
            }

            anchor
        });

        // 7. Live recording / input monitor strip at bottom when active or armed.
        if rec_space > 0.0 {
            let rec_rect = Rect::new(
                inner.x + 4.0,
                plot.bottom() + 5.0,
                (inner.w - 8.0).max(24.0),
                REC_BAR_H,
            );
            draw_recording_monitor_bar(dl, rec_rect, wv, theme);
        }

        focal_anchor
    })
}

fn draw_overview_minimap(dl: &mut DisplayList, rect: Rect, wv: &WaveformDrawerView, theme: &Theme) {
    dl.panel(
        rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.badge,
        1.0,
        0.0,
    );
    let inner = rect.inset(3.0, 2.0);
    if inner.is_empty() || wv.total_frames == 0 {
        return;
    }
    let total = wv.total_frames.max(1) as f32;
    dl.with_clip(inner, |dl| {
        dl.peak_envelope(
            inner,
            &wv.overview_peaks,
            theme.dimmed(theme.accent.routing, 0.55),
            0.0,
        );

        // Loop span bar on minimap.
        if wv.loop_mode != SampleLoopMode::Off && wv.loop_end > wv.loop_start {
            let lx0 = inner.x + inner.w * (wv.loop_start as f32 / total).clamp(0.0, 1.0);
            let lx1 = inner.x + inner.w * (wv.loop_end as f32 / total).clamp(0.0, 1.0);
            if lx1 > lx0 + 1.0 {
                dl.fill(
                    Rect::new(lx0, inner.y, lx1 - lx0, 2.5),
                    theme.accent.playhead,
                );
            }
        }

        // Slice ticks on minimap.
        for sl in &wv.slices {
            let sx = inner.x + inner.w * (sl.frame as f32 / total).clamp(0.0, 1.0);
            dl.fill(
                Rect::new(sx, inner.y, 1.0, inner.h),
                if sl.selected {
                    theme.accent.edit
                } else {
                    theme.dimmed(theme.accent.warning_key, 0.7)
                },
            );
        }

        // Highlighted zoom viewport frame (`[view_start .. view_end]`).
        let vx0 = inner.x + inner.w * (wv.view_start as f32 / total).clamp(0.0, 1.0);
        let vx1 = inner.x + inner.w * (wv.view_end as f32 / total).clamp(0.0, 1.0);
        let vw = (vx1 - vx0).max(6.0).min(inner.right() - vx0);
        dl.panel(
            Rect::new(vx0, inner.y, vw, inner.h),
            theme.translucent_tint(theme.accent.focus, 0.45),
            theme.focus_ring(theme.accent.focus),
            2.0,
            1.3,
            0.0,
        );
    });
}

fn draw_time_ruler(dl: &mut DisplayList, rect: Rect, ticks: &[(f32, String)], theme: &Theme) {
    dl.fill(
        Rect::new(rect.x, rect.bottom() - 1.0, rect.w, 1.0),
        theme.border.subtle,
    );
    for (i, (frac, label)) in ticks.iter().enumerate() {
        let tx = rect.x + rect.w * frac.clamp(0.0, 1.0);
        dl.fill(
            Rect::new(tx, rect.bottom() - 4.0, 1.0, 4.0),
            theme.border.grid_bar,
        );
        let align = if i == 0 {
            TextAlign::Left
        } else if i + 1 == ticks.len() {
            TextAlign::Right
        } else {
            TextAlign::Center
        };
        let box_w = 56.0;
        let bx = match align {
            TextAlign::Left => tx + 2.0,
            TextAlign::Right => (tx - box_w - 2.0).max(rect.x),
            TextAlign::Center => {
                (tx - box_w * 0.5).clamp(rect.x, (rect.right() - box_w).max(rect.x))
            }
        };
        draw_mono_text(
            dl,
            Rect::new(bx, rect.y, box_w, rect.h - 2.0),
            label,
            9.5,
            false,
            theme.text.muted,
            align,
            theme,
        );
    }
}

fn draw_recording_monitor_bar(
    dl: &mut DisplayList,
    rect: Rect,
    wv: &WaveformDrawerView,
    theme: &Theme,
) {
    let accent = if wv.record_armed {
        theme.accent.alert
    } else {
        theme.accent.playhead
    };
    dl.panel(
        rect,
        theme.tint_surface(accent, 0.25),
        theme.subtle_border(accent),
        theme.radii.pill,
        1.1,
        if wv.record_armed {
            theme.glow.clip * 0.25
        } else {
            0.0
        },
    );
    let inner = rect.inset(8.0, 4.0);
    if inner.is_empty() {
        return;
    }

    let badge = if wv.record_armed {
        "REC ARMED"
    } else {
        "IN MONITOR"
    };
    let mut bst = PillStyle::solid_accent(accent, if wv.record_armed { 0.35 } else { 0.15 }, theme);
    bst.font_size = 9.5;
    bst.pad_x = 6.0;
    let bw = measure_pill_width(badge, bst, theme);
    draw_pill(
        dl,
        Rect::new(inner.x, inner.y + (inner.h - 18.0) * 0.5, bw, 18.0),
        badge,
        bst,
        theme,
    );

    let meter_w = 132.0_f32.min(inner.w * 0.25);
    let meter_x = inner.x + bw + 10.0;
    StereoMeter::new(wv.input_peak_norm, wv.input_peak_norm)
        .orientation(MeterOrientation::Horizontal)
        .channel_gap(3.0)
        .draw(
            dl,
            Rect::new(meter_x, inner.y + 4.0, meter_w, (inner.h - 8.0).max(8.0)),
            theme,
        );

    let scope_x = meter_x + meter_w + 10.0;
    let scope_w = (inner.right() - scope_x).max(40.0);
    Oscilloscope::new(&wv.input_waveform, accent)
        .stroke_width(1.5)
        .fill_alpha(Some(0.12))
        .framed(true)
        .trigger_lock(true)
        .draw(dl, Rect::new(scope_x, inner.y, scope_w, inner.h), theme);
}
