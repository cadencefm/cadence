//! `WaveformDrawerView` canvas (`PEAK_BINS` stereo envelope, trim region, loop brackets,
//! transient/grid slice markers, and live voice playheads) plus reusable `draw_waveform_peaks_box`
//! shared with `SheetPreviewView::Waveform`.

use crate::canvas::piano_roll::draw_drawer_shell;
use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_mono_text, draw_pill, measure_pill_width, truncate_mono_path, PillStyle,
};
use crate::widgets::studio::Oscilloscope;
use cadence_app::view::WaveformDrawerView;
use cadence_core::music::note_name;
use cadence_core::sampler::SampleLoopMode;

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
            .map(|p| truncate_mono_path(p, 210.0, theme.font.small, theme))
            .unwrap_or_else(|| "Unassigned".into());
        let meta = format!(
            "{} · Root {} · {:?} · {} slices",
            sample_lbl,
            note_name(wv.root_midi),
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

        let plot = inner.inset(4.0, 2.0);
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

        dl.with_clip(wave, |dl| {
            // 1. Dim trimmed-out head/tail outside `[sample_start, sample_end]`.
            if wv.sample_start > v_start {
                let sx = frame_to_x(wv.sample_start.min(v_end)).unwrap_or(wave.right());
                dl.fill(
                    Rect::new(wave.x, wave.y, (sx - wave.x).max(0.0), wave.h),
                    theme.scrim(1.0),
                );
                dl.fill(Rect::new(sx - 1.0, wave.y, 2.0, wave.h), theme.accent.focus);
            }
            if wv.sample_end < v_end && wv.sample_end > 0 {
                let ex = frame_to_x(wv.sample_end.max(v_start)).unwrap_or(wave.x);
                dl.fill(
                    Rect::new(ex, wave.y, (wave.right() - ex).max(0.0), wave.h),
                    theme.scrim(1.0),
                );
                dl.fill(Rect::new(ex - 1.0, wave.y, 2.0, wave.h), theme.accent.focus);
            }

            // 2. Sustain loop bracket (`loop_start .. loop_end`).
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

            // 3. Transient / grid `SliceMarkerView` flags & vertical lines.
            let mut focal_anchor = wave.center();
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
                        focal_anchor = [sx, wave.y + wave.h * 0.45];
                    }
                }
            }

            // 4. Live voice playhead needles.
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

            focal_anchor
        })
    })
}
