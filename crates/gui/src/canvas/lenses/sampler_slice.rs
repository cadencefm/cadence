//! `WaveformSlice` Lens (`Sampler` — overview minimap, ruler, trim/loop regions, slice markers,
//! and `[Z] Zero-Snap` / Loop Mode toolbar controls).

use super::chrome::draw_empty_state_card;
use super::geometry::{WaveformSliceLayout, LENS_HANDLE_SAMPLER_LOOP_MODE};
use super::LensAnchorRegistry;
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_mono_text_ui, draw_pill_ui, measure_pill_width_ui, PillStyle,
};
use cadence_app::lens::{LENS_HANDLE_LOOP_REGION, LENS_HANDLE_SLICE, LENS_HANDLE_ZERO_SNAP};
use cadence_app::sheet::pluralize;
use cadence_app::view::prelude::SampleLoopMode;
use cadence_app::view::WaveformSliceLensView;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_waveform_slice_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &WaveformSliceLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let layout = WaveformSliceLayout::compute(body, v.view_start, v.view_end);
    let toolbar = layout.toolbar;
    let mini_rect = layout.mini_rect;
    let ruler = layout.ruler;
    let wave_box = layout.wave_box;
    let inner = layout.inner;

    // 1. Toolbar: sample filename / [NO SAMPLE], sample rate, Root note, Loop mode, and `[Z] Zero-Snap`.
    let mut lx = toolbar.x;
    let ph = 21.0_f32.min(toolbar.h);
    let py = toolbar.y + (toolbar.h - ph) * 0.5;
    let sample_lbl = v.sample_label.as_deref().unwrap_or("NO SAMPLE LOADED");
    let sample_col = if v.total_frames == 0 || v.sample_label.is_none() {
        theme.starfield.no_sample_pill
    } else {
        accent
    };
    let mut s_st = PillStyle::badge(sample_col, theme);
    s_st.font_size = ui.font.caption;
    let sw = measure_pill_width_ui(sample_lbl, s_st, ui).min(toolbar.w * 0.38);
    draw_pill_ui(dl, Rect::new(lx, py, sw, ph), sample_lbl, s_st, ui);
    lx += sw + 6.0;

    let zsnap_lbl = if v.zero_snap {
        "[Z] Zero-Snap: ON"
    } else {
        "[Z] Zero-Snap: OFF"
    };
    let mut z_st = PillStyle::subtle(theme);
    z_st.font_size = ui.font.caption;
    z_st.pad_x = 10.0;
    z_st.radius = ph * 0.5;
    if v.zero_snap {
        z_st.fill = theme.accent.playhead.with_alpha(0.16);
        z_st.border = theme.accent.playhead.with_alpha(0.88);
        z_st.text_color = theme.accent.playhead;
        z_st.bold = true;
    }
    let zw = measure_pill_width_ui(zsnap_lbl, z_st, ui);
    let z_rect = Rect::new(toolbar.right() - zw, py, zw, ph);
    draw_pill_ui(dl, z_rect, zsnap_lbl, z_st, ui);
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_ZERO_SNAP,
            index: 0,
        },
        HitShape::Rect(z_rect),
    );
    anchors.record_rect(LENS_HANDLE_ZERO_SNAP, 0, z_rect);

    let right_limit = (z_rect.x - 8.0).max(lx);
    let loop_str = match v.loop_mode {
        SampleLoopMode::Off => "Loop Off",
        SampleLoopMode::Forward => "Loop Fwd",
        SampleLoopMode::PingPong => "Loop PingPong",
    };
    let toolbar_items = [
        (format!("{} Hz", v.sample_rate), theme.accent.routing, false),
        (
            format!("Root {}", v.root_note_name),
            theme.accent.focus,
            false,
        ),
        (loop_str.to_string(), theme.accent.modulation, true),
        (
            pluralize(v.slices.len(), "Slice", "Slices"),
            theme.badges.conductor,
            false,
        ),
    ];
    for (txt, col, is_loop_pill) in toolbar_items {
        let mut st = PillStyle::subtle(theme);
        st.font_size = ui.font.caption;
        st.radius = ph * 0.5;
        st.text_color = col;
        if is_loop_pill && v.loop_mode != SampleLoopMode::Off {
            st.fill = col.with_alpha(0.14);
            st.border = col.with_alpha(0.72);
            st.bold = true;
        }
        let w = measure_pill_width_ui(&txt, st, ui);
        if lx + w > right_limit {
            break;
        }
        let pr = Rect::new(lx, py, w, ph);
        draw_pill_ui(dl, pr, &txt, st, ui);
        if is_loop_pill {
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_SAMPLER_LOOP_MODE,
                    index: 0,
                },
                HitShape::Rect(pr),
            );
            anchors.record_rect(LENS_HANDLE_SAMPLER_LOOP_MODE, 0, pr);
            anchors.record_rect(LENS_HANDLE_LOOP_REGION, 0, pr);
        }
        lx += w + 6.0;
    }

    // 2. Overview minimap with viewport zoom bracket.
    dl.panel(
        mini_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.badge,
        1.0,
        0.0,
    );
    let mini_in = mini_rect.inset(3.0, 3.0);
    if !v.overview_peaks.is_empty() {
        dl.peak_envelope(mini_in, &v.overview_peaks, theme.dimmed(accent, 0.72), 0.0);
    }
    let total_f = v.total_frames.max(1) as f32;
    let vx0 = mini_in.x + (v.view_start as f32 / total_f).clamp(0.0, 1.0) * mini_in.w;
    let vx1 = mini_in.x + (v.view_end as f32 / total_f).clamp(0.0, 1.0) * mini_in.w;
    if vx1 > vx0 + 2.0 {
        dl.panel(
            Rect::new(vx0, mini_in.y, vx1 - vx0, mini_in.h),
            theme.translucent_tint(theme.accent.focus, 0.25),
            theme.accent.focus,
            2.0,
            1.2,
            0.0,
        );
    }

    // 3. Time / Frame ruler.
    for (frac, lbl) in &v.ruler_ticks {
        let rx = ruler.x + frac.clamp(0.0, 1.0) * ruler.w;
        dl.fill(
            Rect::new(rx, ruler.bottom() - 5.0, 1.0, 5.0),
            theme.border.hairline,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                (rx - 28.0).clamp(ruler.x, (ruler.right() - 56.0).max(ruler.x)),
                ruler.y,
                56.0,
                13.0,
            ),
            lbl,
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    }

    // 4. Main high-resolution symmetric peak waveform stage.
    dl.panel(
        wave_box,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    if inner.is_empty() {
        return wave_box.center();
    }

    let mid_y = inner.center()[1];
    dl.fill(
        Rect::new(inner.x, inner.y + inner.h * 0.25, inner.w, 1.0),
        theme.grid_line(false),
    );
    dl.fill(
        Rect::new(inner.x, inner.y + inner.h * 0.75, inner.w, 1.0),
        theme.grid_line(false),
    );
    dl.fill(
        Rect::new(inner.x, mid_y, inner.w, 1.0),
        theme.grid_line(true),
    );

    if v.loop_mode != SampleLoopMode::Off && v.loop_end > v.loop_start {
        let lx0 = layout
            .frame_to_x(v.loop_start)
            .clamp(inner.x, inner.right());
        let lx1 = layout.frame_to_x(v.loop_end).clamp(inner.x, inner.right());
        if lx1 > lx0 + 1.0 {
            let lrect = Rect::new(lx0, inner.y, lx1 - lx0, inner.h);
            dl.quad(
                lrect,
                QuadStyle::solid(theme.starfield.lens_loop_wash)
                    .with_radius(4.0)
                    .with_border(theme.accent.routing.with_alpha(0.32), 1.0),
            );
            anchors.record_anchor(
                LENS_HANDLE_LOOP_REGION,
                0,
                Rect::new(lx0, inner.y + 4.0, (lx1 - lx0).min(80.0), 18.0),
                [(lx0 + lx1) * 0.5, inner.y + 18.0],
            );
        }
    }

    if v.peaks.is_empty() {
        draw_empty_state_card(
            dl,
            inner,
            "No audio buffer loaded — press [gs] to browse & load a sample",
            false,
            ui,
            theme,
        );
    } else {
        dl.peak_envelope(inner, &v.peaks, accent, theme.glow.scope * 0.75);
    }

    let trim_start_x = layout
        .frame_to_x(v.sample_start)
        .clamp(inner.x, inner.right());
    let trim_end_x = layout
        .frame_to_x(v.sample_end)
        .clamp(inner.x, inner.right());
    if trim_start_x > inner.x + 1.0 {
        dl.fill(
            Rect::new(inner.x, inner.y, trim_start_x - inner.x, inner.h),
            theme.scrim(0.45),
        );
    }
    if trim_end_x < inner.right() - 1.0 {
        dl.fill(
            Rect::new(trim_end_x, inner.y, inner.right() - trim_end_x, inner.h),
            theme.scrim(0.45),
        );
    }

    let pill_h = (ui.line_height(ui.font.nano) + 5.0).round().max(17.0);
    let mut focal = inner.center();
    for sl in &v.slices {
        let sx = layout.frame_to_x(sl.frame);
        if sx < inner.x - 1.0 || sx > inner.right() + 1.0 {
            continue;
        }
        let col = if sl.selected {
            theme.accent.edit
        } else {
            theme.accent.warning_key
        };
        dl.fill(
            Rect::new(
                sx - 0.75,
                inner.y,
                if sl.selected { 2.0 } else { 1.2 },
                inner.h,
            ),
            col,
        );
        let tag = sl
            .label
            .clone()
            .unwrap_or_else(|| format!("S{}", sl.index + 1));
        let mut st = PillStyle::subtle(theme);
        st.font_size = ui.font.nano;
        st.pad_x = 6.0;
        st.radius = 5.0;
        st.fill = if sl.selected {
            col.with_alpha(0.24)
        } else {
            theme.starfield.card_fill
        };
        st.border = col.with_alpha(if sl.selected { 0.95 } else { 0.65 });
        st.text_color = col;
        st.bold = true;
        let tw = measure_pill_width_ui(&tag, st, ui);
        let tr = Rect::new(
            (sx - tw * 0.5).clamp(inner.x + 2.0, (inner.right() - tw - 2.0).max(inner.x)),
            inner.bottom() - pill_h - 3.0,
            tw,
            pill_h,
        );
        draw_pill_ui(dl, tr, &tag, st, ui);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_SLICE,
                index: sl.index as u32,
            },
            HitShape::Rect(Rect::new(sx - 8.0, inner.y, 16.0, inner.h)),
        );
        anchors.record_anchor(LENS_HANDLE_SLICE, sl.index as u32, tr, [sx, mid_y]);
        if sl.selected {
            focal = [sx, mid_y];
        }
    }

    for &ph_frame in &v.playheads {
        let px = layout.frame_to_x(ph_frame);
        if px >= inner.x && px <= inner.right() {
            dl.rounded_glow(
                Rect::new(px - 1.0, inner.y, 2.0, inner.h),
                theme.accent.playhead,
                1.0,
                theme.glow.playhead,
            );
        }
    }

    focal
}
