//! GPU visualizers for all `ModuleVisualView` variants (`PinnedOverview`, `Vco`, `Sampler`,
//! `Noise`, `Env`, `Lfo`, `Filter`, `Vca`, `Drive`, `LoFi`, `Resonator`, `Out`).
mod plots;

use self::plots::{
    draw_bipolar_transfer_plot, draw_env_plot, draw_filter_plot, draw_noise_band_plot,
    draw_out_soundstage_plot, draw_resonator_plot, draw_sampler_plot, draw_vca_transfer_plot,
    draw_wave_plot, OutSoundstageSpec, SamplerPlotSpec,
};
use super::{draw_badge_header, draw_card_panel, draw_simple_card_header, module_tag_accent};
use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::{Color, Theme};
use crate::widgets::Oscilloscope;
use cadence_app::view::{DriveMode, ModuleKindTag, ModuleVisualView, SampleLoopMode};

pub(super) fn draw_module_visual(
    dl: &mut DisplayList,
    area: Rect,
    visual: &ModuleVisualView,
    theme: &Theme,
) {
    if area.w < 120.0 || area.h < 48.0 {
        return;
    }
    match visual {
        ModuleVisualView::PinnedOverview { .. } => draw_pinned_overview(dl, area, visual, theme),
        ModuleVisualView::Vco { .. } => draw_vco_visual(dl, area, visual, theme),
        ModuleVisualView::Sampler { .. } => draw_sampler_visual(dl, area, visual, theme),
        ModuleVisualView::Noise { .. } => draw_noise_visual(dl, area, visual, theme),
        ModuleVisualView::Env { .. } => draw_env_visual(dl, area, visual, theme),
        ModuleVisualView::Lfo { .. } => draw_lfo_visual(dl, area, visual, theme),
        ModuleVisualView::Filter { .. } => draw_filter_visual(dl, area, visual, theme),
        ModuleVisualView::Vca { .. } => draw_vca_visual(dl, area, visual, theme),
        ModuleVisualView::Drive { .. } => draw_drive_visual(dl, area, visual, theme),
        ModuleVisualView::LoFi { .. } => draw_lofi_visual(dl, area, visual, theme),
        ModuleVisualView::Resonator { .. } => draw_resonator_visual(dl, area, visual, theme),
        ModuleVisualView::Out { .. } => draw_out_visual(dl, area, visual, theme),
    }
}

/// Render a clean headerless interactive 2D plot directly into the upper stage of an
/// Ableton/Polymer-style Quick Strip module card (preserving full direct-manipulation
/// `FilterHandle` / `EnvPoint` hit targets and optional corner `DRY SCOPE` inset).
pub(in crate::decks::instrument) fn draw_quick_card_plot(
    dl: &mut DisplayList,
    plot: Rect,
    visual: &ModuleVisualView,
    theme: &Theme,
) {
    if plot.w < 48.0 || plot.h < 28.0 {
        return;
    }
    match visual {
        ModuleVisualView::Vco {
            curve,
            fm_active,
            active,
            live_waveform,
            ..
        } => {
            let col = if !*active {
                theme.text.muted
            } else if *fm_active {
                theme.accent.modulation
            } else {
                theme.accent.routing
            };
            draw_wave_plot(dl, plot, curve, [-1.2, 1.2], col, *active, theme);
            if !live_waveform.is_empty() {
                draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
            }
        }
        ModuleVisualView::Sampler {
            peaks,
            sample_start,
            sample_end,
            loop_mode,
            loop_start,
            loop_end,
            live_waveform,
            ..
        } => {
            draw_sampler_plot(
                dl,
                plot,
                &SamplerPlotSpec {
                    peaks,
                    sample_start: *sample_start,
                    sample_end: *sample_end,
                    loop_mode: *loop_mode,
                    loop_start: *loop_start,
                    loop_end: *loop_end,
                    quick_card: true,
                },
                theme,
            );
            if !live_waveform.is_empty() {
                draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
            }
        }
        ModuleVisualView::Noise {
            freq_axis,
            band_curve,
            highpass_norm,
            lowpass_norm,
            live_waveform,
            ..
        } => {
            let accent = module_tag_accent(ModuleKindTag::Noise, theme);
            draw_noise_band_plot(
                dl,
                plot,
                band_curve,
                freq_axis,
                *highpass_norm,
                *lowpass_norm,
                accent,
                theme,
            );
            if !live_waveform.is_empty() {
                draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
            }
        }
        ModuleVisualView::Env {
            module_id,
            curve,
            stage_callouts,
            live_waveform,
            ..
        } => {
            draw_env_plot(dl, plot, Some(*module_id), curve, stage_callouts, theme);
            if !live_waveform.is_empty() {
                draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
            }
        }
        ModuleVisualView::Lfo {
            bipolar,
            curve,
            live_waveform,
            ..
        } => {
            let bounds = if *bipolar {
                [-1.15, 1.15]
            } else {
                [-0.08, 1.12]
            };
            draw_wave_plot(
                dl,
                plot,
                curve,
                bounds,
                theme.accent.modulation,
                true,
                theme,
            );
            if !live_waveform.is_empty() {
                draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
            }
        }
        ModuleVisualView::Filter {
            module_id,
            freq_axis,
            base_curve,
            curve,
            cutoff_norm,
            mod_cutoff_norm,
            handle_callout,
            live_waveform,
            ..
        } => {
            draw_filter_plot(
                dl,
                plot,
                Some(*module_id),
                curve,
                (!base_curve.is_empty()).then_some(base_curve.as_slice()),
                freq_axis,
                *cutoff_norm,
                *mod_cutoff_norm,
                (plot.w >= 200.0 && !handle_callout.is_empty()).then_some(handle_callout.as_str()),
                plot.w >= 160.0,
                theme,
            );
            if !live_waveform.is_empty() {
                draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
            }
        }
        ModuleVisualView::Vca {
            ring_mod,
            cv_patched,
            transfer_curve,
            live_waveform,
            ..
        } => {
            let accent = if *ring_mod {
                theme.accent.modulation
            } else if *cv_patched {
                theme.accent.playhead
            } else {
                theme.text.muted
            };
            draw_vca_transfer_plot(dl, plot, transfer_curve, *ring_mod, accent, theme);
            if !live_waveform.is_empty() {
                draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
            }
        }
        ModuleVisualView::Drive {
            mode,
            transfer_curve,
            live_waveform,
            ..
        } => {
            let accent = match mode {
                DriveMode::Fold => theme.accent.modulation,
                DriveMode::HardClip => theme.accent.alert,
                DriveMode::Tape => theme.blend(theme.accent.warning_key, theme.accent.alert, 0.45),
            };
            draw_bipolar_transfer_plot(dl, plot, transfer_curve, [-1.5, 1.5], accent, theme);
            if !live_waveform.is_empty() {
                draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
            }
        }
        ModuleVisualView::LoFi {
            transfer_curve,
            live_waveform,
            ..
        } => {
            let accent = module_tag_accent(ModuleKindTag::LoFi, theme);
            draw_bipolar_transfer_plot(dl, plot, transfer_curve, [-1.2, 1.2], accent, theme);
            if !live_waveform.is_empty() {
                draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
            }
        }
        ModuleVisualView::Resonator {
            freq_axis,
            modes,
            live_waveform,
            ..
        } => {
            let accent = module_tag_accent(ModuleKindTag::Resonator, theme);
            draw_resonator_plot(dl, plot, modes, freq_axis, accent, theme);
            if !live_waveform.is_empty() {
                draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
            }
        }
        ModuleVisualView::Out {
            gain_db,
            pan,
            pan_label,
            spread,
            live_waveform,
            ..
        } => {
            draw_out_soundstage_plot(
                dl,
                plot,
                &OutSoundstageSpec {
                    gain_db: *gain_db,
                    pan: *pan,
                    pan_label,
                    spread: *spread,
                    live_waveform,
                },
                theme,
            );
        }
        ModuleVisualView::PinnedOverview { live_waveform, .. } => {
            Oscilloscope::new(live_waveform, theme.accent.focus)
                .stroke_width(1.4)
                .fill_alpha(Some(0.10))
                .framed(false)
                .show_graticules(true)
                .trigger_lock(true)
                .draw(dl, plot, theme);
        }
    }
}

/// Shared full-width primary stage card with a compact quiet corner `DRY SCOPE` inset overlaid
/// in the top-right of `plot`, giving 2D Bode / Oscillator / Envelope / LFO plots 100% stage width.
fn draw_module_card_with_scope(
    dl: &mut DisplayList,
    area: Rect,
    live_waveform: &[f32],
    theme: &Theme,
    draw_main: impl FnOnce(&mut DisplayList, Rect, Rect),
) {
    let inner = draw_card_panel(dl, area, theme);
    let (hdr, plot) = inner.split_top(18.0);
    draw_main(dl, hdr, plot);
    draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
}

pub(in crate::decks::instrument) fn draw_corner_dry_scope_inset(
    dl: &mut DisplayList,
    plot: Rect,
    live_waveform: &[f32],
    theme: &Theme,
) {
    if plot.w < 176.0 || plot.h < 84.0 {
        return;
    }
    let inset_w = (plot.w * 0.22).clamp(92.0, 144.0);
    let inset_h = (plot.h * 0.24).clamp(38.0, 56.0);
    let inset_rect = Rect::new(plot.right() - inset_w - 6.0, plot.y + 6.0, inset_w, inset_h);
    let peak = live_waveform.iter().fold(
        0.0_f32,
        |m, s| {
            if s.is_finite() {
                m.max(s.abs())
            } else {
                m
            }
        },
    );
    let active = peak > 1e-3;
    let bg = theme.dimmed(theme.surface.elevated, if active { 0.90 } else { 0.72 });
    let border = if active {
        theme.subtle_border(theme.accent.focus)
    } else {
        theme.dimmed(theme.border.subtle, 0.75)
    };
    let glow = if active { 0.14 } else { 0.0 };
    dl.panel(
        inset_rect,
        bg,
        border,
        theme.radii.panel.min(6.0),
        1.0,
        glow,
    );

    let body = inset_rect.inset(5.0, 3.0);
    if body.is_empty() {
        return;
    }
    let cap_font = (theme.font.small - 3.0).max(8.5);
    dl.text(
        Rect::new(body.x, body.y, body.w, 10.0),
        "DRY SCOPE",
        cap_font,
        active,
        if active {
            theme.text.secondary
        } else {
            theme.text.muted
        },
        TextAlign::Left,
    );
    let trace_rect = Rect::new(body.x, body.y + 10.5, body.w, (body.h - 10.5).max(0.0));
    if !trace_rect.is_empty() {
        let trace_col = if active {
            theme.accent.focus
        } else {
            theme.dimmed(theme.text.muted, 0.55)
        };
        dl.with_clip(trace_rect, |dl| {
            Oscilloscope::new(live_waveform, trace_col)
                .stroke_width(if active { 1.3 } else { 1.0 })
                .fill_alpha(active.then_some(0.10))
                .framed(false)
                .show_graticules(false)
                .trigger_lock(true)
                .draw(dl, trace_rect, theme);
        });
    }
}

fn non_redundant_name<'a>(name: &'a str, generic: &str) -> &'a str {
    let trimmed = name.trim();
    if trimmed.eq_ignore_ascii_case(generic) {
        ""
    } else {
        trimmed
    }
}

/// Strip leading module-kind and mode tokens from `label` that are already rendered as badges,
/// keeping custom module names (`"VCO 1"`, `"Amp Env"`, `"Sub Filter"`) and live readouts.
fn concise_header_title(
    label: &str,
    name: &str,
    generic: &str,
    redundant_badges: &[&str],
) -> String {
    let custom_name = non_redundant_name(name, generic);
    let parts: Vec<&str> = label
        .split(" · ")
        .map(str::trim)
        .filter(|tok| {
            if tok.is_empty() {
                return false;
            }
            if custom_name.is_empty() && tok.eq_ignore_ascii_case(generic) {
                return false;
            }
            !redundant_badges
                .iter()
                .any(|b| !b.is_empty() && tok.eq_ignore_ascii_case(b))
        })
        .collect();
    parts.join(" · ")
}

fn draw_pinned_overview(
    dl: &mut DisplayList,
    area: Rect,
    visual: &ModuleVisualView,
    theme: &Theme,
) {
    let ModuleVisualView::PinnedOverview {
        pin_count,
        freq_axis,
        osc_label,
        osc_curve,
        filter_label,
        filter_curve,
        filter_base_curve,
        filter_cutoff_norm,
        filter_mod_cutoff_norm,
        env_label,
        env_curve,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    #[derive(Clone, Copy)]
    enum Slot {
        Osc,
        Filter,
        Env,
    }
    let mut slots = Vec::with_capacity(3);
    if osc_label.is_some() && osc_curve.len() >= 2 {
        slots.push(Slot::Osc);
    }
    if filter_label.is_some() && filter_curve.len() >= 2 {
        slots.push(Slot::Filter);
    }
    if env_label.is_some() && env_curve.len() >= 2 {
        slots.push(Slot::Env);
    }

    let pin_badge = (*pin_count > 0).then(|| format!("{pin_count} PINS"));
    if slots.is_empty() {
        draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, _plot| {
            draw_simple_card_header(
                dl,
                hdr,
                "QUICK OVERVIEW",
                pin_badge.as_deref(),
                theme.accent.focus,
                theme,
            );
        });
        return;
    }

    let gap = 6.0;
    let count = slots.len();
    let card_w = (area.w - gap * count.saturating_sub(1) as f32) / count as f32;

    for (idx, slot) in slots.into_iter().enumerate() {
        let is_last = idx + 1 == count;
        let rect = Rect::new(area.x + idx as f32 * (card_w + gap), area.y, card_w, area.h);
        let right_badge = if is_last { pin_badge.as_deref() } else { None };
        let inner = draw_card_panel(dl, rect, theme);
        let (hdr, plot) = inner.split_top(16.0);
        match slot {
            Slot::Osc => {
                draw_simple_card_header(
                    dl,
                    hdr,
                    osc_label.as_deref().unwrap_or("VCO"),
                    right_badge,
                    theme.accent.routing,
                    theme,
                );
                draw_wave_plot(
                    dl,
                    plot,
                    osc_curve,
                    [-1.2, 1.2],
                    theme.accent.routing,
                    true,
                    theme,
                );
            }
            Slot::Filter => {
                draw_simple_card_header(
                    dl,
                    hdr,
                    filter_label.as_deref().unwrap_or("FILTER"),
                    right_badge,
                    theme.accent.warning_key,
                    theme,
                );
                draw_filter_plot(
                    dl,
                    plot,
                    None,
                    filter_curve,
                    (!filter_base_curve.is_empty()).then_some(filter_base_curve.as_slice()),
                    freq_axis,
                    *filter_cutoff_norm,
                    *filter_mod_cutoff_norm,
                    None,
                    false,
                    theme,
                );
            }
            Slot::Env => {
                draw_simple_card_header(
                    dl,
                    hdr,
                    env_label.as_deref().unwrap_or("ENV"),
                    right_badge,
                    theme.accent.playhead,
                    theme,
                );
                draw_env_plot(dl, plot, None, env_curve, &[], theme);
            }
        }
        if is_last {
            draw_corner_dry_scope_inset(dl, plot, live_waveform, theme);
        }
    }
}

fn draw_vco_visual(dl: &mut DisplayList, area: Rect, visual: &ModuleVisualView, theme: &Theme) {
    let ModuleVisualView::Vco {
        name,
        label,
        waveform_label,
        curve,
        fm_active,
        unison_voices,
        active,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        let wave_col = if !*active {
            theme.text.muted
        } else if *fm_active {
            theme.accent.modulation
        } else {
            theme.accent.routing
        };
        let uni_text = format!("UNI {unison_voices}x");
        let mut badges: Vec<(&str, Color)> = vec![(waveform_label, wave_col)];
        if *fm_active {
            badges.push(("FM", theme.accent.modulation));
        }
        if *unison_voices > 1 {
            badges.push((&uni_text, theme.accent.warning_key));
        }
        if !*active {
            badges.push(("MUTED", theme.text.muted));
        }
        let title = concise_header_title(
            label,
            name,
            "VCO",
            &[waveform_label, if *fm_active { "FM" } else { "" }],
        );
        draw_badge_header(dl, hdr, &badges, &title, None, wave_col, theme);
        draw_wave_plot(dl, plot, curve, [-1.2, 1.2], wave_col, *active, theme);
    });
}

fn draw_sampler_visual(dl: &mut DisplayList, area: Rect, visual: &ModuleVisualView, theme: &Theme) {
    let ModuleVisualView::Sampler {
        name,
        sample_name,
        duration_sec,
        peaks,
        frames,
        sample_start,
        sample_end,
        loop_mode,
        loop_start,
        loop_end,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        let accent = if sample_name.is_some() {
            theme.accent.focus
        } else {
            theme.accent.alert
        };
        let mut badges: Vec<(&str, Color)> = vec![("SMP", accent)];
        match loop_mode {
            SampleLoopMode::Off => {}
            SampleLoopMode::Forward => badges.push(("FWD LOOP", theme.accent.playhead)),
            SampleLoopMode::PingPong => badges.push(("PING-PONG", theme.accent.playhead)),
        }
        let custom = non_redundant_name(name, "Sampler");
        let title = match (custom.is_empty(), sample_name) {
            (true, Some(sn)) => sn.clone(),
            (false, Some(sn)) => format!("{custom} · {sn}"),
            (true, None) => "NO SAMPLE · Click Sample or press Cmd/Ctrl+B".into(),
            (false, None) => format!("{custom} · NO SAMPLE · Click Sample or press Cmd/Ctrl+B"),
        };
        let right_sum = sample_name
            .as_ref()
            .map(|_| format!("{duration_sec:.2}s · {frames} fr"));
        draw_badge_header(
            dl,
            hdr,
            &badges,
            &title,
            right_sum.as_deref(),
            accent,
            theme,
        );
        draw_sampler_plot(
            dl,
            plot,
            &SamplerPlotSpec {
                peaks,
                sample_start: *sample_start,
                sample_end: *sample_end,
                loop_mode: *loop_mode,
                loop_start: *loop_start,
                loop_end: *loop_end,
                quick_card: false,
            },
            theme,
        );
    });
}

fn draw_noise_visual(dl: &mut DisplayList, area: Rect, visual: &ModuleVisualView, theme: &Theme) {
    let ModuleVisualView::Noise {
        name,
        color_label,
        freq_axis,
        band_summary,
        band_curve,
        highpass_norm,
        lowpass_norm,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        let accent = module_tag_accent(ModuleKindTag::Noise, theme);
        let badges = [("NOISE", accent), (*color_label, theme.accent.routing)];
        draw_badge_header(
            dl,
            hdr,
            &badges,
            non_redundant_name(name, "Noise"),
            Some(band_summary.as_str()),
            accent,
            theme,
        );
        draw_noise_band_plot(
            dl,
            plot,
            band_curve,
            freq_axis,
            *highpass_norm,
            *lowpass_norm,
            accent,
            theme,
        );
    });
}

fn draw_env_visual(dl: &mut DisplayList, area: Rect, visual: &ModuleVisualView, theme: &Theme) {
    let ModuleVisualView::Env {
        module_id,
        name,
        label,
        mode_label,
        curve,
        stage_callouts,
        bursts,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        let accent = theme.accent.playhead;
        let burst_txt = format!("{bursts}x BURST");
        let burst_tok = format!("{bursts}x");
        let mut badges: Vec<(&str, Color)> = vec![("ENV", accent), (*mode_label, accent)];
        if *bursts > 1 {
            badges.push((&burst_txt, theme.accent.warning_key));
        }
        let title = concise_header_title(
            label,
            name,
            "Env",
            &[mode_label, if *bursts > 1 { &burst_tok } else { "" }],
        );
        draw_badge_header(dl, hdr, &badges, &title, None, accent, theme);
        draw_env_plot(dl, plot, Some(*module_id), curve, stage_callouts, theme);
    });
}

fn draw_lfo_visual(dl: &mut DisplayList, area: Rect, visual: &ModuleVisualView, theme: &Theme) {
    let ModuleVisualView::Lfo {
        name,
        shape_label,
        bipolar,
        sync,
        rate_label,
        curve,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        let accent = theme.accent.modulation;
        let badges = [
            ("LFO", accent),
            (*shape_label, accent),
            (
                if *bipolar { "BIPOLAR" } else { "UNIPOLAR" },
                theme.accent.routing,
            ),
            (
                if *sync { "SYNC" } else { "FREE" },
                if *sync {
                    theme.accent.focus
                } else {
                    theme.text.muted
                },
            ),
        ];
        draw_badge_header(
            dl,
            hdr,
            &badges,
            non_redundant_name(name, "LFO"),
            Some(rate_label),
            accent,
            theme,
        );
        let bounds = if *bipolar {
            [-1.15, 1.15]
        } else {
            [-0.08, 1.12]
        };
        draw_wave_plot(dl, plot, curve, bounds, accent, true, theme);
    });
}

fn draw_filter_visual(dl: &mut DisplayList, area: Rect, visual: &ModuleVisualView, theme: &Theme) {
    let ModuleVisualView::Filter {
        module_id,
        name,
        label,
        mode_label,
        freq_axis,
        base_curve,
        curve,
        cutoff_norm,
        mod_cutoff_norm,
        handle_callout,
        mix,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        let accent = theme.accent.warning_key;
        let mix_txt = format!("MIX {:.0}%", mix * 100.0);
        let badges = [
            ("FLT", accent),
            (*mode_label, accent),
            (mix_txt.as_str(), theme.accent.routing),
        ];
        let title = concise_header_title(label, name, "Filter", &[mode_label]);
        draw_badge_header(dl, hdr, &badges, &title, None, accent, theme);
        draw_filter_plot(
            dl,
            plot,
            Some(*module_id),
            curve,
            (!base_curve.is_empty()).then_some(base_curve.as_slice()),
            freq_axis,
            *cutoff_norm,
            *mod_cutoff_norm,
            (!handle_callout.is_empty()).then_some(handle_callout.as_str()),
            true,
            theme,
        );
    });
}

fn draw_vca_visual(dl: &mut DisplayList, area: Rect, visual: &ModuleVisualView, theme: &Theme) {
    let ModuleVisualView::Vca {
        name,
        gain,
        bias,
        cv_patched,
        ring_mod,
        transfer_curve,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        let (mode_tag, accent) = if *ring_mod {
            ("RING MOD", theme.accent.modulation)
        } else if *cv_patched {
            ("CV", theme.accent.playhead)
        } else {
            ("THRU", theme.text.muted)
        };
        let right = format!("gain {:.0}% · bias {:.0}%", gain * 100.0, bias * 100.0);
        draw_badge_header(
            dl,
            hdr,
            &[("VCA", accent), (mode_tag, accent)],
            non_redundant_name(name, "VCA"),
            Some(&right),
            accent,
            theme,
        );
        draw_vca_transfer_plot(dl, plot, transfer_curve, *ring_mod, accent, theme);
    });
}

fn draw_drive_visual(dl: &mut DisplayList, area: Rect, visual: &ModuleVisualView, theme: &Theme) {
    let ModuleVisualView::Drive {
        name,
        label,
        mode,
        mode_label,
        transfer_curve,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        let accent = match mode {
            DriveMode::Fold => theme.accent.modulation,
            DriveMode::HardClip => theme.accent.alert,
            DriveMode::Tape => theme.blend(theme.accent.warning_key, theme.accent.alert, 0.45),
        };
        let title = concise_header_title(label, name, "Drive", &[mode_label]);
        draw_badge_header(
            dl,
            hdr,
            &[("DRV", accent), (*mode_label, accent)],
            &title,
            None,
            accent,
            theme,
        );
        draw_bipolar_transfer_plot(dl, plot, transfer_curve, [-1.5, 1.5], accent, theme);
    });
}

fn draw_lofi_visual(dl: &mut DisplayList, area: Rect, visual: &ModuleVisualView, theme: &Theme) {
    let ModuleVisualView::LoFi {
        name,
        bits,
        rate_label,
        mix,
        transfer_curve,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        let accent = module_tag_accent(ModuleKindTag::LoFi, theme);
        let bits_txt = format!("{bits:.1}b");
        let mix_txt = format!("MIX {:.0}%", mix * 100.0);
        let badges = [
            ("LOFI", accent),
            (bits_txt.as_str(), theme.accent.warning_key),
            (rate_label.as_str(), theme.accent.routing),
            (mix_txt.as_str(), theme.accent.focus),
        ];
        draw_badge_header(
            dl,
            hdr,
            &badges,
            non_redundant_name(name, "LoFi"),
            None,
            accent,
            theme,
        );
        draw_bipolar_transfer_plot(dl, plot, transfer_curve, [-1.2, 1.2], accent, theme);
    });
}

fn draw_resonator_visual(
    dl: &mut DisplayList,
    area: Rect,
    visual: &ModuleVisualView,
    theme: &Theme,
) {
    let ModuleVisualView::Resonator {
        name,
        mode_label,
        freq_axis,
        base_freq_label,
        decay_ms,
        brightness,
        mix,
        modes,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        let accent = module_tag_accent(ModuleKindTag::Resonator, theme);
        let dec_txt = if *decay_ms >= 1000.0 {
            format!("{:.2}s", decay_ms * 0.001)
        } else {
            format!("{decay_ms:.0}ms")
        };
        let bri_txt = format!("BRI {:.0}%", brightness * 100.0);
        let mix_txt = format!("MIX {:.0}%", mix * 100.0);
        let badges = [
            ("RES", accent),
            (*mode_label, theme.accent.focus),
            (base_freq_label.as_str(), theme.accent.routing),
            (dec_txt.as_str(), theme.accent.playhead),
            (bri_txt.as_str(), theme.accent.warning_key),
            (mix_txt.as_str(), theme.text.secondary),
        ];
        draw_badge_header(
            dl,
            hdr,
            &badges,
            non_redundant_name(name, "Resonator"),
            None,
            accent,
            theme,
        );
        draw_resonator_plot(dl, plot, modes, freq_axis, accent, theme);
    });
}

fn draw_out_visual(dl: &mut DisplayList, area: Rect, visual: &ModuleVisualView, theme: &Theme) {
    let ModuleVisualView::Out {
        name,
        gain_db,
        pan,
        pan_label,
        spread,
        voice_summary,
        live_waveform,
        ..
    } = visual
    else {
        return;
    };

    let accent = module_tag_accent(ModuleKindTag::Out, theme);
    let gain_badge = format!("{gain_db:+.1} dB");
    let pan_badge = format!("Pan {pan_label}");
    let spread_badge = format!("Width {:.0}%", spread * 100.0);
    let right_summary = (!voice_summary.is_empty()).then_some(voice_summary.as_str());
    draw_module_card_with_scope(dl, area, live_waveform, theme, |dl, hdr, plot| {
        draw_badge_header(
            dl,
            hdr,
            &[
                ("OUT", accent),
                (gain_badge.as_str(), accent),
                (pan_badge.as_str(), theme.accent.warning_key),
                (spread_badge.as_str(), theme.accent.routing),
            ],
            non_redundant_name(name, "Out"),
            right_summary,
            accent,
            theme,
        );
        draw_out_soundstage_plot(
            dl,
            plot,
            &OutSoundstageSpec {
                gain_db: *gain_db,
                pan: *pan,
                pan_label,
                spread: *spread,
                live_waveform,
            },
            theme,
        );
    });
}
