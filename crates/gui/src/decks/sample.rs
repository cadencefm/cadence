//! Dedicated GPU Sample / Waveform & Live Input Recording Monitor deck (`gw`):
//! zoomable dual-layer peak+RMS studio waveform canvas inside a recessed glass stage,
//! overview minimap, beat/time ruler, crop & translucent loop/crossfade overlays,
//! numbered/labeled RIFF slice flags, edit cursor bar, live hardware input recording
//! waveform/oscilloscope monitor (`Oscilloscope` + `StereoMeter`), and bottom edit toolbar.
use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, SampleHit};
use crate::theme::{Color, Theme};
use crate::widgets::layout_stack::CardShell;
use crate::widgets::primitives::draw_glass_top_sheen;
use crate::widgets::rotary_dial::{draw_rotary_dial, RotaryDialSpec};
use crate::widgets::studio::{MeterOrientation, Oscilloscope, StereoMeter};
use cadence_app::view::{
    AudioInputMode, CapturePhase, InputMonitorMode, SampleDeckView, SampleLoopMode,
    SampleRecordMonitorView, SampleSliceView, UiModeKind,
};
use cadence_app::SampleToolbarField;

const TOP_STRIP_H: f32 = 24.0;
const MINIMAP_H: f32 = 18.0;
const RULER_H: f32 = 18.0;
const TOOLBAR_H: f32 = 38.0;

fn recessed_glass_shell(radius: f32, pad_x: f32, pad_y: f32) -> CardShell {
    let mut shell = CardShell::stage_glass(radius, pad_x, pad_y);
    shell.shadow_offset_y = 2.0;
    shell.shadow_expand = 0.5;
    shell.shadow_alpha = 0.16;
    shell.sheen_inset_x = (radius + 4.0).max(8.0);
    shell
}

fn pick_ruler_interval_secs(visible_secs: f64, width_px: f32) -> f64 {
    if visible_secs <= 0.0 || width_px <= 1.0 {
        return 1.0;
    }
    let max_ticks = (f64::from(width_px) / 76.0).max(2.0);
    let raw = visible_secs / max_ticks;
    const CANDIDATES: &[f64] = &[
        0.001, 0.002, 0.005, 0.01, 0.02, 0.025, 0.05, 0.1, 0.2, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0,
        15.0, 30.0, 60.0,
    ];
    for &c in CANDIDATES {
        if c >= raw {
            return c;
        }
    }
    60.0
}

#[allow(clippy::too_many_arguments)]
pub fn draw_sample_with_zoom(
    dl: &mut DisplayList,
    area: Rect,
    view: &SampleDeckView,
    v_zoom: f32,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let v_zoom = if v_zoom.is_finite() {
        v_zoom.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let active_rec = view
        .record_monitor
        .as_ref()
        .filter(|r| r.phase != CapturePhase::Idle || !view.loaded);

    let (title, badge, accent) = if let Some(rec) = active_rec {
        let sr_khz = f64::from(rec.sample_rate) / 1000.0;
        let ch_tag = match rec.input_mode {
            AudioInputMode::Stereo => "ST",
            AudioInputMode::MonoLeft => "CH1",
            AudioInputMode::MonoRight => "CH2",
        };
        let (title, badge, accent) = match rec.phase {
            CapturePhase::Recording => {
                let dur = if let Some(target) = rec.target_secs {
                    format!("{:.1}s/{:.1}s", rec.elapsed_secs, target)
                } else {
                    format!("{:.1}s", rec.elapsed_secs)
                };
                (
                    "SAMPLE  ·  RECORDING",
                    format!("● REC {dur} · {sr_khz:.1}kHz {ch_tag}"),
                    theme.accent.alert,
                )
            }
            CapturePhase::Finishing => (
                "SAMPLE  ·  SAVING",
                format!("● FINALIZING {:.1}s WAV…", rec.elapsed_secs),
                theme.accent.warning_key,
            ),
            CapturePhase::Armed => {
                let punch = rec
                    .punch_in_label
                    .as_deref()
                    .map(|p| format!(" → {p}"))
                    .unwrap_or_default();
                (
                    "SAMPLE  ·  ARMED",
                    format!("○ ARMED{punch} · {sr_khz:.1}kHz {ch_tag}"),
                    theme.accent.warning_key,
                )
            }
            CapturePhase::Idle => (
                "SAMPLE  ·  INPUT MONITOR",
                format!("◉ LIVE INPUT · {sr_khz:.1}kHz {ch_tag}"),
                theme.accent.focus,
            ),
        };
        (title, badge, accent)
    } else {
        let badge = if view.loaded {
            let ch = match view.channels {
                1 => "MONO",
                2 => "ST",
                n => return_channels_tag(n),
            };
            let sr_khz = f64::from(view.sample_rate) / 1000.0;
            let slice_part = if view.slices.is_empty() {
                String::new()
            } else {
                format!(
                    " · {} slice{}",
                    view.slices.len(),
                    if view.slices.len() == 1 { "" } else { "s" }
                )
            };
            format!(
                "{} · {sr_khz:.1}kHz {ch} · {}{slice_part} · {:.1}×",
                trim_label(&view.sample_name, 26),
                view.duration_label,
                view.zoom
            )
        } else if view.load_error.is_some() {
            format!("{} · load error", trim_label(&view.sample_name, 24))
        } else {
            "No sample loaded".into()
        };

        let accent = if view.load_error.is_some() {
            theme.accent.alert
        } else if view.riff_sync_dirty {
            theme.accent.warning_key
        } else {
            theme.accent.focus
        };
        ("SAMPLE", badge, accent)
    };

    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title,
            right_badge: Some(&badge),
            accent,
            focused,
            mode,
        },
        theme,
    );
    if inner.w < 140.0 || inner.h < 68.0 {
        return;
    }

    dl.with_lens_geometry(inner, theme, |dl, inner, theme| {
        if let Some(rec) = active_rec {
            draw_recording_monitor(dl, inner, rec, theme);
            return;
        }

        if !view.loaded {
            draw_empty_state(dl, inner, view, theme);
            return;
        }

        let (top_strip, rest) = inner.split_top(TOP_STRIP_H);
        let (canvas_and_mini, toolbar_rect) = if rest.h >= TOOLBAR_H + 54.0 {
            let (top, bot) = rest.split_bottom(TOOLBAR_H);
            (
                Rect::new(top.x, top.y + 3.0, top.w, (top.h - 6.0).max(1.0)),
                Some(bot),
            )
        } else {
            (
                Rect::new(rest.x, rest.y + 3.0, rest.w, (rest.h - 3.0).max(1.0)),
                None,
            )
        };

        draw_top_strip(dl, top_strip, view, v_zoom, theme);

        let (minimap_rect, wave_frame) =
            if canvas_and_mini.h >= MINIMAP_H + 72.0 && !view.overview_peaks.is_empty() {
                let (m, w) = canvas_and_mini.split_top(MINIMAP_H);
                (
                    Some(m),
                    Rect::new(w.x, w.y + 4.0, w.w, (w.h - 4.0).max(1.0)),
                )
            } else {
                (None, canvas_and_mini)
            };

        if let Some(mini) = minimap_rect {
            draw_minimap(dl, mini, view, theme);
        }

        draw_waveform_canvas(dl, wave_frame, view, v_zoom, theme);

        if let Some(tb) = toolbar_rect {
            draw_toolbar(dl, tb, view, focused, theme);
        }
    });
}

fn return_channels_tag(ch: u8) -> &'static str {
    match ch {
        0 => "0CH",
        1 => "MONO",
        2 => "ST",
        _ => "MULTI",
    }
}

fn draw_empty_state(dl: &mut DisplayList, inner: Rect, view: &SampleDeckView, theme: &Theme) {
    let box_h = 108.0_f32.min(inner.h - 12.0).max(56.0);
    let box_w = 540.0_f32.min(inner.w - 16.0).max(120.0);
    let bx = inner.x + (inner.w - box_w) * 0.5;
    let by = inner.y + (inner.h - box_h) * 0.5;
    let card = Rect::new(bx, by, box_w, box_h);
    let card_inner = recessed_glass_shell(theme.radii.panel, 14.0, 10.0).draw(dl, card, theme);
    let (hdr, rest) = card_inner.split_top(22.0);
    let crumb = if view.zone_name.eq_ignore_ascii_case(&view.module_name) {
        format!("{} › {}", view.rack_name, view.zone_name)
    } else {
        format!(
            "{} › {} › {}",
            view.rack_name, view.zone_name, view.module_name
        )
    };
    dl.text(
        hdr,
        crumb,
        theme.font.body,
        true,
        theme.text.primary,
        TextAlign::Center,
    );
    let (body, btn_row) = if rest.h >= 44.0 {
        rest.split_bottom(24.0)
    } else {
        (rest, Rect::new(rest.x, rest.bottom(), rest.w, 0.0))
    };
    let msg = if let Some(err) = &view.load_error {
        format!("Sample error: {err}")
    } else {
        "Assign a sample or record live input.".into()
    };
    dl.text(
        body,
        msg,
        theme.font.small,
        false,
        if view.load_error.is_some() {
            theme.accent.alert
        } else {
            theme.text.muted
        },
        TextAlign::Center,
    );
    if btn_row.h >= 20.0 {
        let bw = 136.0_f32.min(btn_row.w);
        let btn = Rect::new(
            btn_row.x + (btn_row.w - bw) * 0.5,
            btn_row.y + 1.0,
            bw,
            22.0,
        );
        let (bg, border, fg) = theme.pill_colors(theme.accent.focus, false);
        dl.panel(
            btn,
            bg,
            border,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            btn.inset(8.0, 0.0),
            "Browse Samples…",
            theme.font.small,
            true,
            fg,
            TextAlign::Center,
        );
        dl.push_hit_rect(btn, HitTarget::Sample(SampleHit::Browse));
    }
}

fn draw_top_strip(
    dl: &mut DisplayList,
    rect: Rect,
    view: &SampleDeckView,
    v_zoom: f32,
    theme: &Theme,
) {
    // Right-aligned semantic status badges first so we know how much width remains for the breadcrumb.
    let cw = theme.char_width(theme.font.caption);
    let mut right_x = rect.right();

    let mut draw_right_pill =
        |dl: &mut DisplayList, label: &str, accent: Option<Color>, hit: Option<SampleHit>| {
            let w = (label.chars().count() as f32 * cw + 14.0).max(46.0);
            if right_x - w < rect.x + 120.0 {
                return;
            }
            right_x -= w;
            let pr = Rect::new(right_x, rect.y + 3.0, w, (rect.h - 6.0).max(14.0));
            let (bg, border, fg) = match accent {
                Some(col) => theme.pill_colors(col, false),
                None => (
                    theme.surface.recessed,
                    theme.border.subtle,
                    theme.text.muted,
                ),
            };
            dl.panel(
                pr,
                bg,
                border,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(
                pr.inset(5.0, 0.0),
                label,
                theme.font.caption,
                true,
                fg,
                TextAlign::Center,
            );
            if let Some(target) = hit {
                dl.push_hit_rect(pr, HitTarget::Sample(target));
            }
            right_x -= 6.0;
        };

    // RIFF WAV sync badge
    if view.is_wav_file {
        if view.riff_sync_dirty {
            draw_right_pill(
                dl,
                "RIFF MOD",
                Some(theme.accent.warning_key),
                Some(SampleHit::RiffSyncButton),
            );
        } else if view.has_riff_cues {
            draw_right_pill(
                dl,
                "RIFF CUE ✓",
                Some(theme.meter.low),
                Some(SampleHit::RiffSyncButton),
            );
        } else {
            draw_right_pill(dl, "WAV", None, Some(SampleHit::RiffSyncButton));
        }
    }

    // Zero-crossing snap badge
    if view.snap_zero {
        draw_right_pill(
            dl,
            "SNAP ZC",
            Some(theme.accent.routing),
            Some(SampleHit::ToggleSnapZero),
        );
    } else {
        draw_right_pill(dl, "SNAP FREE", None, Some(SampleHit::ToggleSnapZero));
    }

    // Loop mode badge (with pre-formatted loop range when room permits)
    let (loop_lbl, loop_active) = match view.loop_mode {
        SampleLoopMode::Off => ("LOOP OFF".to_string(), false),
        SampleLoopMode::Forward => (
            if rect.w >= 760.0 {
                format!("LOOP FWD {}", view.loop_range_label)
            } else {
                "LOOP FWD".into()
            },
            true,
        ),
        SampleLoopMode::PingPong => (
            if rect.w >= 760.0 {
                format!("LOOP P-P {}", view.loop_range_label)
            } else {
                "LOOP P-P".into()
            },
            true,
        ),
    };
    draw_right_pill(
        dl,
        &loop_lbl,
        loop_active.then_some(theme.accent.playhead),
        Some(SampleHit::ToggleLoop),
    );

    if (v_zoom - 1.0).abs() > 0.05 {
        let vz_lbl = format!("V {v_zoom:.1}×");
        draw_right_pill(dl, &vz_lbl, Some(theme.accent.focus), None);
    }

    // Left breadcrumb + cropped musical length + pre-formatted root/crop + active slice summary.
    let left_w = (right_x - rect.x - 4.0).max(0.0);
    if left_w > 40.0 {
        let bars = view.crop_bars();
        let cropped = view.sample_start > 0 || view.sample_end < view.total_frames;
        let span_str = if cropped {
            format!(
                "Crop {} ({bars:.2} bar @ {:.0} BPM)",
                view.crop_range_label, view.bpm
            )
        } else {
            format!(
                "{} ({bars:.2} bar @ {:.0} BPM)",
                view.duration_label, view.bpm
            )
        };
        let active_str = view
            .active_slice_idx
            .and_then(|i| view.slices.get(i))
            .map(|sl| {
                let lbl = sl
                    .label
                    .as_deref()
                    .map(|s| format!(" '{}'", trim_label(s, 14)))
                    .unwrap_or_default();
                let note = sl
                    .midi_note_label
                    .as_deref()
                    .map(|n| format!(" {n}"))
                    .unwrap_or_default();
                format!(
                    "  ·  SLICE {:02}/{:02}{lbl}{note} ({})",
                    sl.index + 1,
                    view.slices.len(),
                    sl.duration_label
                )
            })
            .unwrap_or_default();
        let line = format!(
            "{} › {}  ·  {span_str}  ·  Root {}{active_str}",
            trim_label(&view.rack_name, 16),
            trim_label(&view.zone_name, 14),
            view.root_note_label,
        );
        let max_chars = (left_w / theme.char_width(theme.font.small))
            .floor()
            .max(8.0) as usize;
        dl.text(
            Rect::new(rect.x, rect.y, left_w, rect.h),
            trim_label(&line, max_chars),
            theme.font.small,
            false,
            theme.text.secondary,
            TextAlign::Left,
        );
    }
}

fn draw_minimap(dl: &mut DisplayList, rect: Rect, view: &SampleDeckView, theme: &Theme) {
    let (top_c, bot_c, _) = theme.card_surface(theme.accent.focus, false, false);
    dl.quad_full(
        rect,
        QuadStyle::gradient(bot_c, top_c)
            .with_radius(theme.radii.badge)
            .with_border(theme.border.hairline, theme.stroke.hairline),
    );
    let plot = rect.inset(2.0, 2.0);
    if plot.is_empty() || view.total_frames == 0 {
        return;
    }
    dl.with_clip(plot, |dl| {
        dl.push_hit_rect(plot, HitTarget::Sample(SampleHit::MinimapCanvas));
        dl.peak_envelope(
            plot,
            &view.overview_peaks,
            theme.muted_accent(theme.accent.focus),
            0.0,
        );
        let tf = view.total_frames as f32;
        let frame_x = |f: usize| plot.x + (f as f32 / tf).clamp(0.0, 1.0) * plot.w;

        // Dimmed crop regions on minimap
        let sx = frame_x(view.sample_start);
        let ex = frame_x(view.sample_end);
        let mask_col = theme.scrim(0.75);
        if sx > plot.x {
            dl.fill(Rect::new(plot.x, plot.y, sx - plot.x, plot.h), mask_col);
        }
        if ex < plot.right() {
            dl.fill(Rect::new(ex, plot.y, plot.right() - ex, plot.h), mask_col);
        }

        // Tiny slice ticks on minimap
        for sl in &view.slices {
            let x = frame_x(sl.frame);
            let col = if sl.active {
                theme.accent.warning_key
            } else {
                theme.dimmed(theme.accent.modulation, theme.opacity.prominent)
            };
            dl.fill(Rect::new(x, plot.y, 1.0, plot.h), col);
        }

        // Viewport lens highlight box
        let vx0 = frame_x(view.view_start_frame);
        let vx1 = frame_x(view.view_end_frame);
        let vw = (vx1 - vx0).max(4.0).min(plot.w);
        dl.panel(
            Rect::new(vx0, plot.y, vw, plot.h),
            theme.translucent_tint(
                theme.accent.focus,
                if view.zoom > 1.01 { 0.30 } else { 0.14 },
            ),
            if view.zoom > 1.01 {
                theme.focus_ring(theme.accent.focus)
            } else {
                theme.subtle_border(theme.accent.focus)
            },
            1.5,
            theme.stroke.hairline,
            theme.glow.none,
        );

        // Edit cursor hairline on minimap
        let cx = frame_x(view.cursor_frame);
        dl.fill(
            Rect::new((cx - 0.75).max(plot.x), plot.y, 1.5, plot.h),
            theme.accent.edit_cursor,
        );
    });
}

fn draw_waveform_canvas(
    dl: &mut DisplayList,
    rect: Rect,
    view: &SampleDeckView,
    v_zoom: f32,
    theme: &Theme,
) {
    let inner = recessed_glass_shell(theme.radii.panel, 2.0, 2.0).draw(dl, rect, theme);
    if inner.w < 24.0 || inner.h < 32.0 || view.total_frames == 0 {
        return;
    }

    let (ruler, wave_body) = if inner.h >= RULER_H + 30.0 {
        inner.split_top(RULER_H)
    } else {
        (Rect::new(inner.x, inner.y, inner.w, 0.0), inner)
    };

    let vis_start = view.view_start_frame;
    let vis_end = view.view_end_frame.max(vis_start + 1);
    let vis_span = (vis_end - vis_start) as f64;
    let frame_to_x = |frame: usize| -> f32 {
        let rel = (frame as f64 - vis_start as f64) / vis_span;
        wave_body.x + (rel as f32) * wave_body.w
    };

    dl.with_clip(inner, |dl| {
        dl.push_hit_rect(wave_body, HitTarget::Sample(SampleHit::WaveformCanvas));
        // 1. Ruler background + time ticks + grid verticals
        if !ruler.is_empty() {
            dl.quad_full(
                ruler,
                QuadStyle::gradient(theme.surface.header, theme.surface.recessed),
            );
            dl.fill(
                Rect::new(ruler.x, ruler.bottom() - 1.0, ruler.w, 1.0),
                theme.border.hairline,
            );
        }

        if view.sample_rate > 0 {
            let sr = f64::from(view.sample_rate);
            let vis_secs = vis_span / sr;
            let step_secs = pick_ruler_interval_secs(vis_secs, wave_body.w);
            let start_secs = vis_start as f64 / sr;
            let first_idx = (start_secs / step_secs).floor() as i64;
            let end_secs = vis_end as f64 / sr;
            let last_idx = (end_secs / step_secs).ceil() as i64;
            let mut last_lbl_right = wave_body.x - 100.0;
            let cw = theme.char_width(theme.font.caption);

            for tick_i in first_idx..=last_idx {
                let t = tick_i as f64 * step_secs;
                if t < 0.0 {
                    continue;
                }
                let frame = (t * sr).round() as usize;
                let x = frame_to_x(frame);
                if x < wave_body.x - 1.0 || x > wave_body.right() + 1.0 {
                    continue;
                }
                dl.fill(
                    Rect::new(x, wave_body.y, 1.0, wave_body.h),
                    theme.dimmed(theme.grid_line(false), theme.opacity.secondary),
                );
                if !ruler.is_empty() {
                    dl.fill(
                        Rect::new(x, ruler.bottom() - 5.0, 1.0, 5.0),
                        theme.border.grid_beat,
                    );
                    let lbl = if step_secs < 0.1 {
                        format!("{:.0}ms", t * 1000.0)
                    } else if step_secs < 1.0 {
                        format!("{t:.2}s")
                    } else {
                        format!("{t:.1}s")
                    };
                    let lw = lbl.chars().count() as f32 * cw + 6.0;
                    // Offset the frame-0 label clear of the edit-cursor cap notch on the left edge.
                    let cursor_x = frame_to_x(view.cursor_frame);
                    let lx = if tick_i == 0 && (cursor_x - x).abs() <= 10.0 {
                        x + 12.0
                    } else {
                        x + 3.0
                    };
                    if lx >= last_lbl_right && lx + lw <= ruler.right() {
                        dl.text(
                            Rect::new(lx, ruler.y, lw, ruler.h - 2.0),
                            lbl,
                            theme.font.caption,
                            false,
                            theme.text.muted,
                            TextAlign::Left,
                        );
                        last_lbl_right = lx + lw + 6.0;
                    }
                }
            }
        }

        // 2. Horizontal waveform reference lines (0 center + ±50%)
        let mid_y = wave_body.y + wave_body.h * 0.5;
        dl.fill(
            Rect::new(wave_body.x, mid_y, wave_body.w, 1.0),
            theme.dimmed(theme.border.grid_beat, theme.opacity.strong),
        );
        for frac in [0.25_f32, 0.75] {
            dl.fill(
                Rect::new(
                    wave_body.x,
                    wave_body.y + wave_body.h * frac,
                    wave_body.w,
                    1.0,
                ),
                theme.dimmed(theme.border.hairline, theme.opacity.secondary),
            );
        }

        // 3. Active slice highlight band
        if let Some(active_sl) = view.active_slice_idx.and_then(|i| view.slices.get(i)) {
            let ax0 = frame_to_x(active_sl.frame).clamp(wave_body.x, wave_body.right());
            let ax1 = frame_to_x(active_sl.end_frame).clamp(wave_body.x, wave_body.right());
            if ax1 > ax0 {
                dl.fill(
                    Rect::new(ax0, wave_body.y, ax1 - ax0, wave_body.h),
                    theme.translucent_tint(theme.accent.focus, 0.14),
                );
            }
        }

        // 4. Translucent loop & loop-crossfade regions (when Forward or PingPong)
        if view.loop_mode != SampleLoopMode::Off && view.loop_end > view.loop_start {
            let raw_lx0 = frame_to_x(view.loop_start);
            let raw_lx1 = frame_to_x(view.loop_end);
            let lx0 = raw_lx0.clamp(wave_body.x, wave_body.right());
            let lx1 = raw_lx1.clamp(wave_body.x, wave_body.right());
            if lx1 > lx0 {
                dl.fill(
                    Rect::new(lx0, wave_body.y, lx1 - lx0, wave_body.h),
                    theme.translucent_tint(theme.accent.playhead, 0.16),
                );
                dl.fill(
                    Rect::new(lx0, wave_body.y, lx1 - lx0, 1.0),
                    theme.subtle_border(theme.accent.playhead),
                );
                dl.fill(
                    Rect::new(lx0, wave_body.bottom() - 1.0, lx1 - lx0, 1.0),
                    theme.subtle_border(theme.accent.playhead),
                );

                // Visualize loop crossfade transition zone when configured (`loop_xfade_ms > 0`).
                if view.loop_xfade_ms > 0.0 && view.sample_rate > 0 {
                    let loop_len = view.loop_end.saturating_sub(view.loop_start);
                    let xfade_frames = ((f64::from(view.loop_xfade_ms) / 1000.0)
                        * f64::from(view.sample_rate))
                    .round() as usize;
                    let clamped_xf = xfade_frames.min(loop_len / 2);
                    if clamped_xf > 0 {
                        let draw_xfade_zone = |dl: &mut DisplayList, f0: usize, f1: usize| {
                            let x0 = frame_to_x(f0).clamp(wave_body.x, wave_body.right());
                            let x1 = frame_to_x(f1).clamp(wave_body.x, wave_body.right());
                            if x1 - x0 >= 2.0 {
                                dl.hatched_band(
                                    Rect::new(
                                        x0,
                                        wave_body.y + 1.0,
                                        x1 - x0,
                                        (wave_body.h - 2.0).max(1.0),
                                    ),
                                    theme.translucent_tint(theme.accent.routing, 0.28),
                                    theme.subtle_border(theme.accent.routing),
                                    0.0,
                                    6.0,
                                    0.0,
                                );
                            }
                        };
                        draw_xfade_zone(dl, view.loop_end - clamped_xf, view.loop_end);
                        if view.loop_mode == SampleLoopMode::PingPong {
                            draw_xfade_zone(dl, view.loop_start, view.loop_start + clamped_xf);
                        }
                    }
                }

                let start_in_view = view.loop_start >= vis_start && view.loop_start <= vis_end;
                let end_in_view = view.loop_end >= vis_start && view.loop_end <= vis_end;
                let (ltag_bg, _, ltag_fg) = theme.pill_colors(theme.accent.playhead, false);
                if start_in_view {
                    dl.fill(
                        Rect::new(lx0, wave_body.y, 1.5, wave_body.h),
                        theme.dimmed(theme.accent.playhead, theme.opacity.strong),
                    );
                    let handle_x =
                        (lx0 - 5.0).clamp(wave_body.x, (wave_body.right() - 10.0).max(wave_body.x));
                    dl.push_hit_rect(
                        Rect::new(
                            handle_x,
                            wave_body.y,
                            10.0_f32.min(wave_body.w),
                            wave_body.h,
                        ),
                        HitTarget::Sample(SampleHit::LoopStart),
                    );
                    if lx0 < wave_body.right() - 24.0 {
                        let tag = Rect::new(lx0 + 2.0, wave_body.bottom() - 16.0, 22.0, 14.0);
                        dl.rounded(tag, ltag_bg, 2.0);
                        dl.text(
                            tag,
                            "{L",
                            theme.font.micro,
                            true,
                            ltag_fg,
                            TextAlign::Center,
                        );
                        dl.push_hit_rect(tag, HitTarget::Sample(SampleHit::LoopStart));
                    }
                }
                if end_in_view {
                    dl.fill(
                        Rect::new((lx1 - 1.5).max(wave_body.x), wave_body.y, 1.5, wave_body.h),
                        theme.dimmed(theme.accent.playhead, theme.opacity.strong),
                    );
                    let handle_x =
                        (lx1 - 5.0).clamp(wave_body.x, (wave_body.right() - 10.0).max(wave_body.x));
                    dl.push_hit_rect(
                        Rect::new(
                            handle_x,
                            wave_body.y,
                            10.0_f32.min(wave_body.w),
                            wave_body.h,
                        ),
                        HitTarget::Sample(SampleHit::LoopEnd),
                    );
                    if lx1 > wave_body.x + 24.0 {
                        let tag = Rect::new(lx1 - 24.0, wave_body.bottom() - 16.0, 22.0, 14.0);
                        dl.rounded(tag, ltag_bg, 2.0);
                        dl.text(
                            tag,
                            "L}",
                            theme.font.micro,
                            true,
                            ltag_fg,
                            TextAlign::Center,
                        );
                        dl.push_hit_rect(tag, HitTarget::Sample(SampleHit::LoopEnd));
                    }
                }
            }
        }

        // 5. Dual-layer high-res zoomed studio waveform: outer peak envelope + richer darker inner RMS core.
        let wave_pad_top = if view.slices.is_empty() { 4.0 } else { 20.0 };
        let wave_plot = Rect::new(
            wave_body.x,
            wave_body.y + wave_pad_top,
            wave_body.w,
            (wave_body.h - wave_pad_top - 4.0).max(16.0),
        );
        if !view.peaks.is_empty() {
            let outer_col = if theme.is_light() {
                theme.muted_accent(theme.accent.focus)
            } else {
                theme.accent.focus
            };
            dl.peak_envelope_scaled(
                wave_plot,
                &view.peaks,
                v_zoom,
                outer_col,
                theme.glow.scope * 0.45,
            );
            if !view.rms_peaks.is_empty() {
                dl.symmetric_envelope_scaled(
                    wave_plot,
                    &view.rms_peaks,
                    v_zoom,
                    theme.waveform_rms_color(),
                    0.0,
                );
            }
        }

        // 6. Dimmed crop masks & [ / ] handles outside [sample_start..sample_end]
        let crop_sx = frame_to_x(view.sample_start);
        let crop_ex = frame_to_x(view.sample_end);
        let crop_mask = theme.scrim(0.78);
        if crop_sx > wave_body.x {
            let mask_w = (crop_sx - wave_body.x).min(wave_body.w);
            dl.fill(
                Rect::new(wave_body.x, wave_body.y, mask_w, wave_body.h),
                crop_mask,
            );
            if crop_sx <= wave_body.right() {
                dl.fill(
                    Rect::new(crop_sx, wave_body.y, 1.5, wave_body.h),
                    theme.accent.warning_key,
                );
                let flag = Rect::new(crop_sx, wave_body.bottom() - 16.0, 14.0, 14.0);
                dl.rounded(
                    flag,
                    theme.dimmed(theme.accent.warning_key, theme.opacity.solid),
                    2.0,
                );
                dl.text(
                    flag,
                    "[",
                    theme.font.caption,
                    true,
                    theme.text.inverted,
                    TextAlign::Center,
                );
                dl.push_hit_rect(flag, HitTarget::Sample(SampleHit::CropStart));
            }
        }
        if view.sample_start >= vis_start && view.sample_start <= vis_end {
            let hx =
                (crop_sx - 5.0).clamp(wave_body.x, (wave_body.right() - 10.0).max(wave_body.x));
            dl.push_hit_rect(
                Rect::new(hx, wave_body.y, 10.0_f32.min(wave_body.w), wave_body.h),
                HitTarget::Sample(SampleHit::CropStart),
            );
        }
        if crop_ex < wave_body.right() {
            let left = crop_ex.max(wave_body.x);
            let mask_w = (wave_body.right() - left).max(0.0);
            dl.fill(Rect::new(left, wave_body.y, mask_w, wave_body.h), crop_mask);
            if crop_ex >= wave_body.x {
                dl.fill(
                    Rect::new(crop_ex - 1.5, wave_body.y, 1.5, wave_body.h),
                    theme.accent.warning_key,
                );
                let flag = Rect::new(
                    (crop_ex - 14.0).max(wave_body.x),
                    wave_body.bottom() - 16.0,
                    14.0,
                    14.0,
                );
                dl.rounded(
                    flag,
                    theme.dimmed(theme.accent.warning_key, theme.opacity.solid),
                    2.0,
                );
                dl.text(
                    flag,
                    "]",
                    theme.font.caption,
                    true,
                    theme.text.inverted,
                    TextAlign::Center,
                );
                dl.push_hit_rect(flag, HitTarget::Sample(SampleHit::CropEnd));
            }
        }
        if view.sample_end >= vis_start && view.sample_end <= vis_end {
            let hx =
                (crop_ex - 5.0).clamp(wave_body.x, (wave_body.right() - 10.0).max(wave_body.x));
            dl.push_hit_rect(
                Rect::new(hx, wave_body.y, 10.0_f32.min(wave_body.w), wave_body.h),
                HitTarget::Sample(SampleHit::CropEnd),
            );
        }

        // 7. Slice markers & collision-free top flag pills
        draw_slice_markers(dl, wave_body, &view.slices, frame_to_x, theme);

        // 8. Full-height Edit Cursor bar with ruler cap notch
        let cx = frame_to_x(view.cursor_frame);
        if cx >= wave_body.x - 1.0 && cx <= wave_body.right() + 1.0 {
            let clamped_cx = cx.clamp(wave_body.x, wave_body.right() - 2.0);
            dl.fill(
                Rect::new(clamped_cx, wave_body.y, 2.0, wave_body.h),
                theme.accent.edit_cursor,
            );
            if !ruler.is_empty() {
                let cap = Rect::new(
                    (clamped_cx - 4.0).clamp(ruler.x, ruler.right() - 10.0),
                    ruler.bottom() - 7.0,
                    10.0,
                    7.0,
                );
                dl.rounded(cap, theme.accent.edit_cursor, 2.0);
            }
        }
    });
}

fn draw_slice_markers(
    dl: &mut DisplayList,
    wave_body: Rect,
    slices: &[SampleSliceView],
    frame_to_x: impl Fn(usize) -> f32,
    theme: &Theme,
) {
    if slices.is_empty() {
        return;
    }
    let cw = theme.char_width(theme.font.micro);
    let mut last_pill_right = wave_body.x - 100.0;

    for sl in slices {
        let x = frame_to_x(sl.frame);
        if x < wave_body.x - 1.0 || x > wave_body.right() + 1.0 {
            continue;
        }
        let col = if sl.active {
            theme.accent.warning_key
        } else {
            theme.accent.modulation
        };
        let line_w = if sl.active { 1.75 } else { 1.0 };
        dl.fill(
            Rect::new(x, wave_body.y, line_w, wave_body.h),
            theme.dimmed(
                col,
                if sl.active {
                    theme.opacity.solid
                } else {
                    theme.opacity.prominent
                },
            ),
        );
        let grab_x = (x - 5.0).clamp(wave_body.x, (wave_body.right() - 10.0).max(wave_body.x));
        dl.push_hit_rect(
            Rect::new(grab_x, wave_body.y, 10.0_f32.min(wave_body.w), wave_body.h),
            HitTarget::Sample(SampleHit::SliceFlag(sl.index)),
        );

        let next_x = frame_to_x(sl.end_frame).min(wave_body.right());
        let avail_w = (next_x - x - 4.0).max(0.0);
        let pill_text = if let Some(lbl) = &sl.label {
            let full = format!("{:02} {}", sl.index + 1, trim_label(lbl, 12));
            if full.chars().count() as f32 * cw + 10.0 <= avail_w || sl.active {
                full
            } else {
                format!("{:02}", sl.index + 1)
            }
        } else if let Some(note_lbl) = sl.midi_note_label.as_deref() {
            let with_note = format!("{:02} {note_lbl}", sl.index + 1);
            if with_note.chars().count() as f32 * cw + 10.0 <= avail_w {
                with_note
            } else {
                format!("{:02}", sl.index + 1)
            }
        } else {
            format!("{:02}", sl.index + 1)
        };

        let pw = (pill_text.chars().count() as f32 * cw + 8.0).max(20.0);
        let px = x + 2.0;
        let overlaps_prev = px < last_pill_right + 2.0;
        if (!overlaps_prev || sl.active) && px + pw <= wave_body.right() {
            let pr = Rect::new(px, wave_body.y + 2.0, pw, 15.0);
            let (bg, border, fg) = if sl.active {
                (col, theme.focus_ring(col), theme.text.inverted)
            } else {
                let (pbg, pbdr, pfg) = theme.pill_colors(col, false);
                (pbg, pbdr, pfg)
            };
            dl.panel(
                pr,
                bg,
                border,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(
                pr.inset(3.0, 0.0),
                pill_text,
                theme.font.micro,
                true,
                fg,
                TextAlign::Center,
            );
            dl.push_hit_rect(pr, HitTarget::Sample(SampleHit::SliceFlag(sl.index)));
            last_pill_right = pr.right();
        }
    }
}

fn draw_toolbar(
    dl: &mut DisplayList,
    rect: Rect,
    view: &SampleDeckView,
    focused: bool,
    theme: &Theme,
) {
    let edit_w = if rect.w >= 700.0 { 86.0 } else { 0.0 };
    let kit_w = if rect.w >= 540.0 { 132.0 } else { 0.0 };
    let right_reserved =
        if kit_w > 0.0 { kit_w + 6.0 } else { 0.0 } + if edit_w > 0.0 { edit_w + 6.0 } else { 0.0 };
    let fields_w = (rect.w - right_reserved).max(100.0);
    let count = SampleToolbarField::ALL.len();
    let gap = 5.0;
    let card_w = ((fields_w - gap * (count.saturating_sub(1)) as f32) / count as f32).max(40.0);

    let mut x = rect.x;
    for (idx, &field) in SampleToolbarField::ALL.iter().enumerate() {
        let selected = focused && view.toolbar_field == field;
        let card = Rect::new(x, rect.y + 2.0, card_w, (rect.h - 2.0).max(20.0));
        dl.push_hit_rect(card, HitTarget::Sample(SampleHit::ToolbarField(idx)));
        let (fill_top, fill_bot, border) =
            theme.card_surface(theme.accent.focus, selected, selected);
        dl.quad_full(
            card,
            QuadStyle::gradient(fill_top, fill_bot)
                .with_radius(theme.radii.pill)
                .with_border(
                    border,
                    if selected {
                        theme.stroke.focus
                    } else {
                        theme.stroke.hairline
                    },
                )
                .with_emissive(if selected {
                    theme.glow.focus_border * 0.45
                } else {
                    0.0
                }),
        );
        draw_glass_top_sheen(dl, card, theme.radii.pill + 1.0, theme.glass.highlight);

        let value_str = match field {
            SampleToolbarField::Cursor => view.cursor_time_label.clone(),
            SampleToolbarField::Sensitivity => format!("{:.0}%", view.sensitivity * 100.0),
            SampleToolbarField::MinGap => format!("{:.0}ms", view.min_gap_ms),
            SampleToolbarField::GridDivisions => format!("{} div", view.grid_divisions),
            SampleToolbarField::LoopXfade => format!("{:.1}ms", view.loop_xfade_ms),
            SampleToolbarField::SnapZero => {
                if view.snap_zero {
                    "ZC ON".into()
                } else {
                    "FREE".into()
                }
            }
        };

        let inner = card.inset(6.0, 2.0);
        let field_lbl = if inner.w < 160.0 {
            match field {
                SampleToolbarField::Sensitivity => "SENS",
                SampleToolbarField::LoopXfade => "XFADE",
                SampleToolbarField::MinGap => "GAP",
                other => other.label(),
            }
        } else {
            field.label()
        };
        let knob_norm = view.toolbar_norm(field);

        let text_area = if let Some(base_norm) = knob_norm.filter(|_| inner.w >= 72.0) {
            let radius = (inner.h * 0.36).clamp(7.0, 11.5);
            let dial_cx = inner.x + radius + 2.0;
            let dial_cy = inner.y + inner.h * 0.54;
            draw_rotary_dial(
                dl,
                &RotaryDialSpec {
                    cx: dial_cx,
                    cy: dial_cy,
                    radius,
                    stroke: 2.0,
                    base_norm,
                    effective_norm: None,
                    bipolar: false,
                    show_inner_cap: true,
                    mod_from_origin: false,
                    rim_dot_only: false,
                    disabled: !view.loaded,
                    active: selected,
                    accent: if selected {
                        theme.accent.focus
                    } else {
                        theme.accent.routing
                    },
                },
                theme,
            );
            let tx = dial_cx + radius + 5.0;
            Rect::new(tx, inner.y, (inner.right() - tx).max(12.0), inner.h)
        } else {
            inner
        };

        if text_area.h >= 24.0 && text_area.w >= 44.0 {
            let (top_r, bot_r) = text_area.split_top(text_area.h * 0.46);
            let align = if knob_norm.is_some() && inner.w >= 72.0 {
                TextAlign::Left
            } else {
                TextAlign::Center
            };
            dl.text(
                top_r,
                field_lbl,
                theme.font.micro,
                selected,
                if selected {
                    theme.accent.focus
                } else {
                    theme.text.muted
                },
                align,
            );
            dl.text(
                bot_r,
                value_str,
                theme.font.caption,
                true,
                if selected {
                    theme.text.primary
                } else {
                    theme.text.secondary
                },
                align,
            );
        } else {
            dl.text(
                text_area,
                format!("{} {}", trim_label(field_lbl, 4), value_str),
                theme.font.micro,
                selected,
                if selected {
                    theme.text.primary
                } else {
                    theme.text.secondary
                },
                TextAlign::Center,
            );
        }
        x += card_w + gap;
    }

    if edit_w > 0.0 {
        let edit_x = rect.right() - kit_w - if kit_w > 0.0 { 6.0 } else { 0.0 } - edit_w;
        let edit_rect = Rect::new(edit_x, rect.y + 2.0, edit_w, (rect.h - 2.0).max(20.0));
        let (ebg, ebdr, efg) = theme.pill_colors(theme.accent.routing, false);
        dl.panel(
            edit_rect,
            ebg,
            ebdr,
            theme.radii.pill,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            edit_rect.inset(4.0, 0.0),
            "WAV EDIT",
            theme.font.caption,
            true,
            efg,
            TextAlign::Center,
        );
        dl.push_hit_rect(edit_rect, HitTarget::Sample(SampleHit::WavEditButton));
    }

    if kit_w > 0.0 {
        let kit_rect = Rect::new(
            rect.right() - kit_w,
            rect.y + 2.0,
            kit_w,
            (rect.h - 2.0).max(20.0),
        );
        let ready = !view.slices.is_empty();
        let (kbg, kbdr, kfg) = if ready {
            let (bg, _, fg) = theme.pill_colors(theme.accent.edit, false);
            (bg, theme.focus_ring(theme.accent.edit), fg)
        } else {
            (
                theme.surface.recessed,
                theme.border.hairline,
                theme.text.muted,
            )
        };
        dl.panel(
            kit_rect,
            kbg,
            kbdr,
            theme.radii.pill,
            theme.stroke.hairline,
            if ready {
                theme.glow.active
            } else {
                theme.glow.none
            },
        );
        dl.text(
            kit_rect.inset(6.0, 0.0),
            if ready {
                format!("KIT ({})", view.slices.len().min(32))
            } else {
                "SLICE".into()
            },
            theme.font.caption,
            true,
            kfg,
            TextAlign::Center,
        );
        dl.push_hit_rect(kit_rect, HitTarget::Sample(SampleHit::SliceActionButton));
    }
}

fn draw_recording_monitor(
    dl: &mut DisplayList,
    inner: Rect,
    rec: &SampleRecordMonitorView,
    theme: &Theme,
) {
    let (top_strip, rest) = inner.split_top(TOP_STRIP_H);
    let (body_top, footer_rect) = if rest.h >= 24.0 + 64.0 {
        let (b, f) = rest.split_bottom(24.0);
        (
            Rect::new(b.x, b.y + 3.0, b.w, (b.h - 6.0).max(1.0)),
            Some(f),
        )
    } else {
        (
            Rect::new(rest.x, rest.y + 3.0, rest.w, (rest.h - 3.0).max(1.0)),
            None,
        )
    };
    let (meter_rect, wave_rect) = if body_top.h >= 34.0 + 48.0 {
        let (m, w) = body_top.split_top(34.0);
        (
            Some(m),
            Rect::new(w.x, w.y + 4.0, w.w, (w.h - 4.0).max(1.0)),
        )
    } else {
        (None, body_top)
    };

    // 1. Top status strip: phase pill + target/device breadcrumb + right status pills.
    let cw = theme.char_width(theme.font.caption);
    let mut right_x = top_strip.right();
    let mut draw_right_pill = |dl: &mut DisplayList, label: &str, accent: Option<Color>| {
        let w = (label.chars().count() as f32 * cw + 14.0).max(46.0);
        if right_x - w < top_strip.x + 150.0 {
            return;
        }
        right_x -= w;
        let pr = Rect::new(right_x, top_strip.y + 3.0, w, (top_strip.h - 6.0).max(14.0));
        let (bg, border, fg) = match accent {
            Some(col) => theme.pill_colors(col, false),
            None => (
                theme.surface.recessed,
                theme.border.subtle,
                theme.text.muted,
            ),
        };
        dl.panel(
            pr,
            bg,
            border,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            pr.inset(5.0, 0.0),
            label,
            theme.font.caption,
            true,
            fg,
            TextAlign::Center,
        );
        right_x -= 6.0;
    };

    let mon_lbl = match rec.monitor_mode {
        InputMonitorMode::Off => "MON OFF",
        InputMonitorMode::Auto => "MON AUTO",
        InputMonitorMode::On => "MON ON",
    };
    draw_right_pill(dl, mon_lbl, rec.monitoring.then_some(theme.accent.playhead));
    if rec.clipped {
        draw_right_pill(dl, "CLIP!", Some(theme.accent.alert));
    }
    if rec.digital_silence {
        draw_right_pill(dl, "! DIGITAL SILENCE", Some(theme.accent.warning_key));
    }
    if rec.dropped_frames > 0 {
        draw_right_pill(
            dl,
            &format!("! {} DROPPED", rec.dropped_frames),
            Some(theme.accent.alert),
        );
    }

    let (phase_lbl, phase_col) = match rec.phase {
        CapturePhase::Recording => ("● REC", theme.accent.alert),
        CapturePhase::Finishing => ("● SAVING", theme.accent.warning_key),
        CapturePhase::Armed => ("○ ARMED", theme.accent.warning_key),
        CapturePhase::Idle => ("◉ IN LIVE", theme.accent.playhead),
    };
    let pw = (phase_lbl.chars().count() as f32 * cw + 14.0).max(58.0);
    let pr = Rect::new(
        top_strip.x,
        top_strip.y + 3.0,
        pw,
        (top_strip.h - 6.0).max(14.0),
    );
    let (pbg, _, pfg) = theme.pill_colors(phase_col, false);
    dl.panel(
        pr,
        pbg,
        theme.focus_ring(phase_col),
        theme.radii.badge,
        theme.stroke.hairline,
        if rec.phase == CapturePhase::Recording {
            theme.glow.focus_border
        } else {
            theme.glow.none
        },
    );
    dl.text(
        pr,
        phase_lbl,
        theme.font.caption,
        true,
        pfg,
        TextAlign::Center,
    );

    let info_x = pr.right() + 8.0;
    let info_w = (right_x - info_x - 4.0).max(0.0);
    if info_w > 40.0 {
        let info = format!(
            "{}  ·  {} ({})",
            trim_label(&rec.target_label, 24),
            trim_label(&rec.device_name, 26),
            rec.input_mode.label(),
        );
        let max_chars = (info_w / theme.char_width(theme.font.small))
            .floor()
            .max(8.0) as usize;
        dl.text(
            Rect::new(info_x, top_strip.y, info_w, top_strip.h),
            trim_label(&info, max_chars),
            theme.font.small,
            false,
            theme.text.secondary,
            TextAlign::Left,
        );
    }

    // 2. Live stereo L/R hardware input meter strip (`StereoMeter`).
    if let Some(mrect) = meter_rect {
        draw_recording_meter_strip(dl, mrect, rec, theme);
    }

    // 3. Main live recording waveform / armed oscilloscope canvas (`Oscilloscope`).
    draw_recording_canvas(dl, wave_rect, rec, theme);

    // 4. Bottom telemetry & key-hint bar.
    if let Some(frect) = footer_rect {
        let sr_khz = f64::from(rec.sample_rate) / 1000.0;
        let left_info = match rec.phase {
            CapturePhase::Recording | CapturePhase::Finishing => {
                if let Some(target) = rec.target_secs {
                    format!(
                        "Captured {:.2}s / {:.2}s  ·  {} frames  ·  {sr_khz:.1}kHz 24-bit WAV",
                        rec.elapsed_secs, target, rec.captured_frames
                    )
                } else {
                    format!(
                        "Captured {:.2}s  ·  {} frames  ·  {sr_khz:.1}kHz 24-bit WAV",
                        rec.elapsed_secs, rec.captured_frames
                    )
                }
            }
            CapturePhase::Armed => {
                let punch = rec
                    .punch_in_label
                    .as_deref()
                    .map(|p| format!("Punch-in at {p}"))
                    .unwrap_or_else(|| "Waiting for transport punch-in".into());
                format!("{punch}  ·  {sr_khz:.1}kHz 24-bit WAV")
            }
            CapturePhase::Idle => {
                format!("Live hardware input ready  ·  {sr_khz:.1}kHz 24-bit WAV")
            }
        };
        let right_status = match rec.phase {
            CapturePhase::Recording => "Recording 24-bit WAV",
            CapturePhase::Finishing => "Finalizing 24-bit WAV…",
            CapturePhase::Armed => "Armed for punch-in",
            CapturePhase::Idle => "Ready · 24-bit WAV",
        };
        let hint_w = (right_status.chars().count() as f32 * theme.char_width(theme.font.caption)
            + 8.0)
            .min(frect.w * 0.42);
        let (l_rect, r_rect) = frect.split_right(hint_w);
        dl.text(
            l_rect,
            trim_label(
                &left_info,
                (l_rect.w / theme.char_width(theme.font.small)).max(8.0) as usize,
            ),
            theme.font.small,
            false,
            theme.text.secondary,
            TextAlign::Left,
        );
        dl.text(
            r_rect,
            trim_label(
                right_status,
                (r_rect.w / theme.char_width(theme.font.caption)).max(8.0) as usize,
            ),
            theme.font.caption,
            matches!(
                rec.phase,
                CapturePhase::Recording | CapturePhase::Armed | CapturePhase::Finishing
            ),
            if matches!(rec.phase, CapturePhase::Recording) {
                theme.accent.alert
            } else if matches!(rec.phase, CapturePhase::Armed) {
                theme.accent.warning_key
            } else {
                theme.text.muted
            },
            TextAlign::Right,
        );
    }
}

fn draw_recording_meter_strip(
    dl: &mut DisplayList,
    rect: Rect,
    rec: &SampleRecordMonitorView,
    theme: &Theme,
) {
    let inner = recessed_glass_shell(theme.radii.badge, 8.0, 4.0).draw(dl, rect, theme);
    if inner.w < 80.0 || inner.h < 18.0 {
        return;
    }
    let ch_lbl_w = 14.0;
    let readout_w = 54.0;
    let bar_x = inner.x + ch_lbl_w + 4.0;
    let bar_w = (inner.w - ch_lbl_w - readout_w - 10.0).max(24.0);
    let meter_rect = Rect::new(bar_x, inner.y, bar_w, inner.h);
    StereoMeter::from_norms(rec.meter)
        .clipped(rec.clipped)
        .orientation(MeterOrientation::Horizontal)
        .channel_gap(2.0)
        .show_graticules(true)
        .draw(dl, meter_rect, theme);

    let row_h = (inner.h - 2.0) * 0.5;
    for (idx, lbl) in ["L", "R"].into_iter().enumerate() {
        let ry = inner.y + idx as f32 * (row_h + 2.0);
        dl.text(
            Rect::new(inner.x, ry, ch_lbl_w, row_h),
            lbl,
            theme.font.micro,
            true,
            theme.text.muted,
            TextAlign::Left,
        );
        let db_str = if idx == 0 && rec.clipped {
            format!("{:>6}", "CLIP!")
        } else {
            rec.peak_db_labels[idx].clone()
        };
        dl.text(
            Rect::new(inner.right() - readout_w, ry, readout_w, row_h),
            db_str,
            theme.font.caption,
            rec.clipped && idx == 0,
            if rec.clipped && idx == 0 {
                theme.meter.clip
            } else {
                theme.text.secondary
            },
            TextAlign::Right,
        );
    }
}

fn draw_recording_canvas(
    dl: &mut DisplayList,
    rect: Rect,
    rec: &SampleRecordMonitorView,
    theme: &Theme,
) {
    let border_col = match rec.phase {
        CapturePhase::Recording => theme.subtle_border(theme.accent.alert),
        CapturePhase::Armed | CapturePhase::Finishing => {
            theme.subtle_border(theme.accent.warning_key)
        }
        CapturePhase::Idle => theme.border.subtle,
    };
    let inner = recessed_glass_shell(theme.radii.panel, 2.0, 2.0)
        .with_border(border_col)
        .draw(dl, rect, theme);
    if inner.w < 24.0 || inner.h < 32.0 {
        return;
    }

    let is_capturing = matches!(rec.phase, CapturePhase::Recording | CapturePhase::Finishing);
    let (ruler, wave_body) = if is_capturing && inner.h >= RULER_H + 30.0 {
        inner.split_top(RULER_H)
    } else {
        (Rect::new(inner.x, inner.y, inner.w, 0.0), inner)
    };

    dl.with_clip(inner, |dl| {
        // 1. Time ruler when actively recording / finalizing.
        let axis_secs = rec
            .target_secs
            .unwrap_or_else(|| rec.elapsed_secs.max(1.0))
            .max(rec.elapsed_secs.max(0.5));
        if !ruler.is_empty() {
            dl.quad_full(
                ruler,
                QuadStyle::gradient(theme.surface.header, theme.surface.recessed),
            );
            dl.fill(
                Rect::new(ruler.x, ruler.bottom() - 1.0, ruler.w, 1.0),
                theme.border.hairline,
            );
            let step_secs = pick_ruler_interval_secs(axis_secs, wave_body.w);
            let max_tick = (axis_secs / step_secs).ceil() as usize;
            let cw = theme.char_width(theme.font.caption);
            let mut last_lbl_right = wave_body.x - 100.0;
            for ti in 0..=max_tick {
                let t = ti as f64 * step_secs;
                if t > axis_secs + 1e-6 {
                    break;
                }
                let x = wave_body.x + ((t / axis_secs) as f32).clamp(0.0, 1.0) * wave_body.w;
                dl.fill(
                    Rect::new(x, wave_body.y, 1.0, wave_body.h),
                    theme.dimmed(theme.grid_line(false), theme.opacity.muted),
                );
                dl.fill(
                    Rect::new(x, ruler.bottom() - 5.0, 1.0, 5.0),
                    theme.border.grid_beat,
                );
                let lbl = if step_secs < 1.0 {
                    format!("{t:.2}s")
                } else {
                    format!("{t:.1}s")
                };
                let lw = lbl.chars().count() as f32 * cw + 6.0;
                if x + 3.0 >= last_lbl_right && x + 3.0 + lw <= ruler.right() {
                    dl.text(
                        Rect::new(x + 3.0, ruler.y, lw, ruler.h - 2.0),
                        lbl,
                        theme.font.caption,
                        false,
                        theme.text.muted,
                        TextAlign::Left,
                    );
                    last_lbl_right = x + 3.0 + lw + 6.0;
                }
            }
        }

        // 2. Center & ±50% amplitude reference lines.
        let mid_y = wave_body.y + wave_body.h * 0.5;
        dl.fill(
            Rect::new(wave_body.x, mid_y, wave_body.w, 1.0),
            theme.dimmed(theme.border.grid_beat, theme.opacity.strong),
        );
        for frac in [0.25_f32, 0.75] {
            dl.fill(
                Rect::new(
                    wave_body.x,
                    wave_body.y + wave_body.h * frac,
                    wave_body.w,
                    1.0,
                ),
                theme.dimmed(theme.border.hairline, theme.opacity.secondary),
            );
        }

        let plot = wave_body.inset(4.0, 8.0);
        if is_capturing {
            // Growing crimson recorded waveform envelope + leading recordhead cursor.
            let fill_frac = if let Some(target) = rec.target_secs.filter(|&t| t > 0.0) {
                (rec.elapsed_secs / target).clamp(0.015, 1.0) as f32
            } else {
                1.0
            };
            let fill_w = (plot.w * fill_frac).max(2.0);
            let env_rect = Rect::new(plot.x, plot.y, fill_w, plot.h);
            if !rec.recording_peaks.is_empty() {
                dl.peak_envelope(
                    env_rect,
                    &rec.recording_peaks,
                    theme.accent.alert,
                    theme.glow.scope * 0.60,
                );
            } else if !rec.live_scope.is_empty() {
                Oscilloscope::new(&rec.live_scope, theme.accent.alert)
                    .stroke_width(1.75)
                    .framed(false)
                    .trigger_lock(true)
                    .draw(dl, plot, theme);
            }
            // Bright vertical recordhead leading bar.
            let head_x = (plot.x + fill_w).clamp(wave_body.x, wave_body.right() - 2.0);
            dl.fill(
                Rect::new(head_x, wave_body.y, 2.0, wave_body.h),
                theme.accent.alert,
            );

            // Sleek inset live hardware oscilloscope in the top-right corner when room allows.
            if !rec.live_scope.is_empty() && wave_body.w >= 440.0 && wave_body.h >= 110.0 {
                let inset_w = 176.0_f32.min(wave_body.w * 0.30);
                let inset_h = 46.0_f32;
                let inset = Rect::new(
                    wave_body.right() - inset_w - 8.0,
                    wave_body.y + 8.0,
                    inset_w,
                    inset_h,
                );
                let scope_inner =
                    recessed_glass_shell(theme.radii.badge, 3.0, 3.0).draw(dl, inset, theme);
                Oscilloscope::new(&rec.live_scope, theme.accent.playhead)
                    .stroke_width(1.5)
                    .framed(true)
                    .show_graticules(true)
                    .trigger_lock(true)
                    .draw(dl, scope_inner, theme);
                dl.text(
                    Rect::new(inset.x + 6.0, inset.y + 3.0, inset.w - 12.0, 12.0),
                    "LIVE IN",
                    theme.font.micro,
                    true,
                    theme.text.muted,
                    TextAlign::Left,
                );
            }
        } else {
            // Armed / Idle live hardware input oscilloscope monitor (`Oscilloscope`).
            let scope_col = if rec.phase == CapturePhase::Armed {
                theme.accent.warning_key
            } else {
                theme.accent.playhead
            };
            if !rec.live_scope.is_empty() {
                Oscilloscope::new(&rec.live_scope, scope_col)
                    .stroke_width(1.75)
                    .framed(false)
                    .trigger_lock(true)
                    .draw(dl, plot, theme);
            } else {
                dl.text(
                    wave_body,
                    "Awaiting live hardware input audio…",
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Center,
                );
            }
            let banner = if rec.phase == CapturePhase::Armed {
                match &rec.punch_in_label {
                    Some(p) => format!("ARMED  ·  WAITING FOR PUNCH-IN @ {p}  ·  LIVE INPUT SCOPE"),
                    None => "ARMED  ·  WAITING FOR TRANSPORT  ·  LIVE INPUT SCOPE".into(),
                }
            } else {
                format!("LIVE INPUT  ·  {}", trim_label(&rec.target_label, 24))
            };
            let bw = (banner.chars().count() as f32 * theme.char_width(theme.font.caption) + 18.0)
                .min(wave_body.w - 16.0);
            if bw >= 80.0 {
                let br = Rect::new(wave_body.x + 8.0, wave_body.y + 8.0, bw, 20.0);
                dl.panel(
                    br,
                    theme.translucent_overlay(0.88),
                    theme.subtle_border(scope_col),
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.text(
                    br.inset(6.0, 0.0),
                    trim_label(
                        &banner,
                        ((br.w - 12.0) / theme.char_width(theme.font.caption)).max(8.0) as usize,
                    ),
                    theme.font.caption,
                    true,
                    scope_col,
                    TextAlign::Center,
                );
            }
        }
    });
}
