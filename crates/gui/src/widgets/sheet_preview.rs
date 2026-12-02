//! Right-pane `SheetPreviewView` diagnostic and context cards (`45%` width of `SheetView`):
//! `Waveform`, `SubgraphCard`, `AudioDiag`, `MidiMonitor`, `ThemePreview`, and `HelpDoc`.

use crate::canvas::waveform::{draw_oscilloscope_box, draw_waveform_peaks_box};
use crate::display::{DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_meter_bar, draw_mono_text, draw_pill, draw_safe_tag, measure_pill_width,
    CardFrameSpec, MeterBarSpec, PillStyle,
};
use cadence_app::view::prelude::{SignalKind, ThemeId};
use cadence_app::view::{
    AudioDiagCard, HelpDocCard, MidiMonitorCard, SamplePreviewCard, SheetPreviewView,
    SubgraphPreviewCard, TakeJournalCard, ThemePreviewCard,
};

/// Render the active [`SheetPreviewView`] card inside `rect`.
pub fn draw_sheet_preview(
    dl: &mut DisplayList,
    rect: Rect,
    preview: &SheetPreviewView,
    theme: &Theme,
) {
    match preview {
        SheetPreviewView::Waveform(card) => draw_sample_preview(dl, rect, card, theme),
        SheetPreviewView::SubgraphCard(card) => draw_subgraph_preview(dl, rect, card, theme),
        SheetPreviewView::AudioDiag(card) => draw_audio_diag_preview(dl, rect, card, theme),
        SheetPreviewView::MidiMonitor(card) => draw_midi_monitor_preview(dl, rect, card, theme),
        SheetPreviewView::ThemePreview(card) => draw_theme_preview(dl, rect, card, theme),
        SheetPreviewView::HelpDoc(card) => draw_help_doc_preview(dl, rect, card, theme),
        SheetPreviewView::TakeJournal(card) => draw_take_journal_preview(dl, rect, card, theme),
    }
}

fn draw_sample_preview(dl: &mut DisplayList, rect: Rect, card: &SamplePreviewCard, theme: &Theme) {
    draw_mono_text(
        dl,
        Rect::new(rect.x, rect.y, rect.w, 22.0),
        &format!("SAMPLE PREVIEW · {}", card.name),
        theme.font.body,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );
    let wave_h = (rect.h * 0.50).clamp(110.0, 220.0);
    let wave_rect = Rect::new(rect.x, rect.y + 28.0, rect.w, wave_h);
    draw_waveform_peaks_box(dl, wave_rect, &card.peaks, theme.accent.routing, theme);

    let meta_y = wave_rect.bottom() + 12.0;
    let meta_rect = Rect::new(rect.x, meta_y, rect.w, (rect.bottom() - meta_y).max(0.0));
    draw_card_frame(dl, meta_rect, CardFrameSpec::elevated(theme), theme);
    let dur_s = if card.sample_rate > 0 {
        card.frames as f32 / card.sample_rate as f32
    } else {
        0.0
    };
    let specs = [
        (
            "Format",
            format!("{} Hz · {} ch", card.sample_rate, card.channels),
        ),
        ("Duration", format!("{} fr ({dur_s:.2} s)", card.frames)),
        (
            "Root Note",
            format!("{} (MIDI {})", card.root_note_name, card.root_midi),
        ),
        (
            "Loop / Slices",
            format!("{:?} · {} slices", card.loop_mode, card.slice_count),
        ),
        (
            "Auto-Audition",
            if card.auto_audition {
                "Enabled (Ctrl+A)".into()
            } else {
                "Muted (Ctrl+A)".into()
            },
        ),
    ];
    draw_kv_rows(dl, meta_rect.inset(12.0, 8.0), &specs, theme);
}

fn draw_subgraph_preview(
    dl: &mut DisplayList,
    rect: Rect,
    card: &SubgraphPreviewCard,
    theme: &Theme,
) {
    draw_mono_text(
        dl,
        Rect::new(rect.x, rect.y, rect.w, 22.0),
        &format!("SUBGRAPH · {} [{}]", card.name, card.category),
        theme.font.body,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );
    let top_box = Rect::new(rect.x, rect.y + 28.0, rect.w, (rect.h * 0.52).max(110.0));
    draw_card_frame(dl, top_box, CardFrameSpec::elevated(theme), theme);
    let mut ny = top_box.y + 10.0;
    draw_mono_text(
        dl,
        Rect::new(top_box.x + 12.0, ny, top_box.w - 24.0, 18.0),
        &format!(
            "{} nodes · {} SmartWires · {} groups",
            card.node_labels.len(),
            card.wire_count,
            card.group_count
        ),
        theme.font.small,
        true,
        theme.accent.routing,
        TextAlign::Left,
        theme,
    );
    ny += 22.0;
    for lbl in card.node_labels.iter().take(6) {
        if ny + 22.0 > top_box.bottom() - 6.0 {
            break;
        }
        draw_pill(
            dl,
            Rect::new(top_box.x + 12.0, ny, top_box.w - 24.0, 20.0),
            lbl,
            PillStyle::subtle(theme),
            theme,
        );
        ny += 23.0;
    }

    let pin_y = top_box.bottom() + 10.0;
    let pin_box = Rect::new(rect.x, pin_y, rect.w, (rect.bottom() - pin_y).max(0.0));
    draw_card_frame(dl, pin_box, CardFrameSpec::elevated(theme), theme);
    draw_mono_text(
        dl,
        Rect::new(pin_box.x + 12.0, pin_box.y + 8.0, pin_box.w - 24.0, 18.0),
        "EXPOSED GROUP MACROS",
        theme.font.small,
        true,
        theme.accent.modulation,
        TextAlign::Left,
        theme,
    );
    let mut py = pin_box.y + 30.0;
    for (tag, lbl) in card.macro_pins.iter().take(5) {
        if py + 22.0 > pin_box.bottom() - 6.0 {
            break;
        }
        let tw = draw_safe_tag(
            dl,
            pin_box.x + 12.0,
            py,
            19.0,
            &tag.as_char().to_string(),
            false,
            theme.accent.modulation,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(pin_box.x + 18.0 + tw, py, pin_box.w - 30.0 - tw, 19.0),
            lbl,
            theme.font.small,
            false,
            theme.text.primary,
            TextAlign::Left,
            theme,
        );
        py += 23.0;
    }
}

fn draw_audio_diag_preview(dl: &mut DisplayList, rect: Rect, card: &AudioDiagCard, theme: &Theme) {
    draw_mono_text(
        dl,
        Rect::new(rect.x, rect.y, rect.w, 22.0),
        "LIVE AUDIO TELEMETRY",
        theme.font.body,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );

    let meter_card = Rect::new(rect.x, rect.y + 28.0, rect.w, 128.0);
    draw_card_frame(dl, meter_card, CardFrameSpec::elevated(theme), theme);
    let inner = meter_card.inset(12.0, 10.0);

    let rows = [
        (
            "Out L",
            card.out_peak_norm[0],
            card.out_hot[0],
            card.out_peak_db[0].as_str(),
        ),
        (
            "Out R",
            card.out_peak_norm[1],
            card.out_hot[1],
            card.out_peak_db[1].as_str(),
        ),
        (
            "In  L",
            card.in_peak_norm[0],
            card.in_hot[0],
            card.in_peak_db[0].as_str(),
        ),
        (
            "In  R",
            card.in_peak_norm[1],
            card.in_hot[1],
            card.in_peak_db[1].as_str(),
        ),
    ];
    for (i, (lbl, norm, hot, db_lbl)) in rows.iter().enumerate() {
        let ry = inner.y + i as f32 * 27.0;
        draw_mono_text(
            dl,
            Rect::new(inner.x, ry, 46.0, 20.0),
            lbl,
            theme.font.small,
            true,
            theme.text.secondary,
            TextAlign::Left,
            theme,
        );
        let db_w = 64.0;
        let bar_w = (inner.w - 46.0 - db_w - 14.0).max(24.0);
        draw_meter_bar(
            dl,
            Rect::new(inner.x + 50.0, ry + 5.0, bar_w, 10.0),
            MeterBarSpec {
                level_norm: *norm,
                hold_norm: *norm,
                hot: *hot,
                clipped: *hot && i < 2,
            },
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(inner.right() - db_w, ry, db_w, 20.0),
            db_lbl,
            theme.font.small,
            false,
            theme.text.primary,
            TextAlign::Right,
            theme,
        );
    }

    let mut diag_y = meter_card.bottom() + 10.0;
    if card.out_waveform.len() >= 8 && rect.bottom() - diag_y > 190.0 {
        let scope_rect = Rect::new(rect.x, diag_y, rect.w, 54.0);
        draw_oscilloscope_box(
            dl,
            scope_rect,
            &card.out_waveform,
            1.6,
            theme.accent.playhead,
            theme,
        );
        diag_y = scope_rect.bottom() + 10.0;
    }
    let diag_card = Rect::new(rect.x, diag_y, rect.w, (rect.bottom() - diag_y).max(0.0));
    draw_card_frame(dl, diag_card, CardFrameSpec::elevated(theme), theme);
    let cb_str = card
        .callback_ms
        .map_or_else(|| "Auto".into(), |ms| format!("{ms:.2} ms"));
    let rt_str = card
        .round_trip_ms
        .map_or_else(|| "Inactive".into(), |ms| format!("{ms:.2} ms"));
    let specs = [
        ("Output Stream", card.status_label.clone()),
        ("Stream Format", card.format_label.clone()),
        ("Callback Window", cb_str),
        ("Round-Trip Est.", rt_str),
        ("Input Stream", card.input_status_label.clone()),
        ("Buffer XRuns", format!("{} xruns", card.xruns)),
    ];
    draw_kv_rows(dl, diag_card.inset(12.0, 8.0), &specs, theme);
}

fn draw_midi_monitor_preview(
    dl: &mut DisplayList,
    rect: Rect,
    card: &MidiMonitorCard,
    theme: &Theme,
) {
    draw_mono_text(
        dl,
        Rect::new(rect.x, rect.y, rect.w, 22.0),
        "MIDI MONITOR & BINDINGS",
        theme.font.body,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );
    let info_card = Rect::new(rect.x, rect.y + 28.0, rect.w, 118.0);
    draw_card_frame(dl, info_card, CardFrameSpec::elevated(theme), theme);
    let specs = [
        ("Profile", card.profile.clone()),
        (
            "MIDI In",
            card.in_port
                .clone()
                .unwrap_or_else(|| "Disconnected".into()),
        ),
        (
            "MIDI Out",
            card.out_port
                .clone()
                .unwrap_or_else(|| "Disconnected".into()),
        ),
        (
            "Encoders",
            format!(
                "{} · Pickup {}",
                card.encoder_mode,
                if card.pickup { "ON" } else { "OFF" }
            ),
        ),
    ];
    draw_kv_rows(dl, info_card.inset(12.0, 8.0), &specs, theme);

    let log_y = info_card.bottom() + 10.0;
    let log_card = Rect::new(rect.x, log_y, rect.w, (rect.bottom() - log_y).max(0.0));
    draw_card_frame(dl, log_card, CardFrameSpec::elevated(theme), theme);
    let inner = log_card.inset(12.0, 8.0);
    draw_mono_text(
        dl,
        Rect::new(inner.x, inner.y, inner.w, 18.0),
        &format!(
            "RECENT EVENTS ({}) · BINDINGS ({})",
            card.recent_events.len(),
            card.bindings.len()
        ),
        theme.font.small,
        true,
        theme.accent.modulation,
        TextAlign::Left,
        theme,
    );
    let mut ly = inner.y + 22.0;
    if card.recent_events.is_empty() && card.bindings.is_empty() {
        draw_mono_text(
            dl,
            Rect::new(inner.x, ly, inner.w, 22.0),
            "Move a hardware knob, pad, or key to inspect MIDI…",
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
    } else {
        for ev in card.recent_events.iter().rev().take(5) {
            if ly + 18.0 > inner.bottom() {
                break;
            }
            draw_mono_text(
                dl,
                Rect::new(inner.x, ly, inner.w, 17.0),
                ev,
                theme.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
                theme,
            );
            ly += 18.0;
        }
        for (_, src, dst) in card.bindings.iter().take(4) {
            if ly + 18.0 > inner.bottom() {
                break;
            }
            draw_mono_text(
                dl,
                Rect::new(inner.x, ly, inner.w, 17.0),
                &format!("{src} -> {dst}"),
                theme.font.small,
                false,
                theme.accent.focus,
                TextAlign::Left,
                theme,
            );
            ly += 18.0;
        }
    }
}

fn draw_theme_preview(dl: &mut DisplayList, rect: Rect, card: &ThemePreviewCard, theme: &Theme) {
    draw_mono_text(
        dl,
        Rect::new(rect.x, rect.y, rect.w, 22.0),
        "THEME PALETTE & SESSION DEFAULTS",
        theme.font.body,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );
    let sw_y = rect.y + 28.0;
    let gap = 8.0;
    let sw_w = ((rect.w - gap * 2.0) / 3.0).max(40.0);
    let sw_h = 84.0;
    for (i, tid) in [
        ThemeId::CadenceDark,
        ThemeId::MidnightNeon,
        ThemeId::StudioLight,
    ]
    .into_iter()
    .enumerate()
    {
        let sub_t = Theme::from_id(tid);
        let active = tid == card.theme;
        let sr = Rect::new(rect.x + i as f32 * (sw_w + gap), sw_y, sw_w, sw_h);
        draw_card_frame(
            dl,
            sr,
            CardFrameSpec {
                fill_top: sub_t.surface.elevated,
                fill_bottom: sub_t.surface.canvas,
                border: if active {
                    sub_t.border.focused
                } else {
                    sub_t.border.hairline
                },
                border_width: if active { 2.0 } else { 1.0 },
                radius: theme.radii.panel,
                emissive: if active { theme.glow.focus_border } else { 0.0 },
                left_rail: Some(sub_t.accent.focus),
                top_rail: None,
            },
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(sr.x + 10.0, sr.y + 8.0, sr.w - 16.0, 18.0),
            sub_t.name,
            theme.font.small,
            true,
            sub_t.text.primary,
            TextAlign::Left,
            theme,
        );
        for (di, dom) in [
            SignalKind::Score,
            SignalKind::Events,
            SignalKind::Control,
            SignalKind::Audio,
        ]
        .into_iter()
        .enumerate()
        {
            let bw = ((sr.w - 26.0) / 4.0).max(6.0);
            dl.rounded(
                Rect::new(
                    sr.x + 10.0 + di as f32 * (bw + 2.0),
                    sr.bottom() - 18.0,
                    bw,
                    8.0,
                ),
                sub_t.domain_color(dom),
                2.0,
            );
        }
    }

    let meta_y = sw_y + sw_h + 12.0;
    let meta_card = Rect::new(rect.x, meta_y, rect.w, (rect.bottom() - meta_y).max(0.0));
    draw_card_frame(dl, meta_card, CardFrameSpec::elevated(theme), theme);
    let specs = [
        ("Active Theme", theme.name.to_string()),
        ("Top Bar Meter", card.top_bar_meter_label.clone()),
        (
            "Top Bar CPU",
            if card.show_cpu {
                "Visible".into()
            } else {
                "Hidden".into()
            },
        ),
        ("Default Tempo", format!("{:.1} BPM", card.default_bpm)),
        ("Default Scale", card.default_scale.clone()),
        ("Sample Dirs", card.sample_dirs_label.clone()),
        ("Preset Dirs", card.preset_dirs_label.clone()),
    ];
    draw_kv_rows(dl, meta_card.inset(12.0, 8.0), &specs, theme);
}

fn draw_help_doc_preview(dl: &mut DisplayList, rect: Rect, card: &HelpDocCard, theme: &Theme) {
    draw_mono_text(
        dl,
        Rect::new(rect.x, rect.y, rect.w, 22.0),
        "CHORD & COMMAND REFERENCE",
        theme.font.body,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );
    let doc_box = Rect::new(rect.x, rect.y + 28.0, rect.w, (rect.h - 28.0).max(0.0));
    draw_card_frame(dl, doc_box, CardFrameSpec::elevated(theme), theme);
    let inner = doc_box.inset(14.0, 12.0);
    let tw = draw_safe_tag(
        dl,
        inner.x,
        inner.y,
        26.0,
        &card.chord,
        true,
        theme.accent.edit,
        theme,
    );
    let scope_st = PillStyle::badge(theme.accent.focus, theme);
    let sw = measure_pill_width(&card.scope, scope_st, theme);
    draw_pill(
        dl,
        Rect::new(inner.x + tw + 8.0, inner.y + 2.0, sw, 22.0),
        &card.scope,
        scope_st,
        theme,
    );

    let desc_rect = Rect::new(
        inner.x,
        inner.y + 40.0,
        inner.w,
        (inner.h - 44.0).clamp(24.0, 96.0),
    );
    dl.text(
        desc_rect,
        card.summary.clone(),
        theme.font.body,
        false,
        theme.text.primary,
        TextAlign::Left,
    );
}

fn draw_take_journal_preview(
    dl: &mut DisplayList,
    rect: Rect,
    card: &TakeJournalCard,
    theme: &Theme,
) {
    draw_mono_text(
        dl,
        Rect::new(rect.x, rect.y, rect.w, 22.0),
        &format!("TAKE JOURNAL · {}", card.title),
        theme.font.body,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );

    let meta_h = 152.0_f32.min((rect.h - 36.0).max(80.0));
    let meta_rect = Rect::new(rect.x, rect.y + 28.0, rect.w, meta_h);
    draw_card_frame(dl, meta_rect, CardFrameSpec::elevated(theme), theme);
    let specs = [
        ("Take File", card.name.clone()),
        (
            "Span",
            format!(
                "step {} -> {} ({} bars)",
                card.start_step, card.end_step, card.bars
            ),
        ),
        ("Events", format!("{} recorded", card.event_count)),
        ("Tempo", card.bpm_label.clone()),
        ("Size", card.size_label.clone()),
        (
            "Action",
            if card.empty_state {
                "Enable Auto-Record in g,".into()
            } else {
                "Enter -> Replay Take".into()
            },
        ),
    ];
    draw_kv_rows(dl, meta_rect.inset(12.0, 8.0), &specs, theme);

    let log_y = meta_rect.bottom() + 10.0;
    let log_rect = Rect::new(rect.x, log_y, rect.w, (rect.bottom() - log_y).max(0.0));
    if log_rect.h < 32.0 {
        return;
    }
    draw_card_frame(dl, log_rect, CardFrameSpec::elevated(theme), theme);
    let inner = log_rect.inset(12.0, 8.0);
    draw_mono_text(
        dl,
        Rect::new(inner.x, inner.y, inner.w, 18.0),
        "RECORDED PERFORMANCE EVENTS",
        theme.font.small,
        true,
        theme.accent.modulation,
        TextAlign::Left,
        theme,
    );
    let mut ly = inner.y + 22.0;
    if card.event_highlights.is_empty() {
        draw_mono_text(
            dl,
            Rect::new(inner.x, ly, inner.w, 22.0),
            if card.empty_state {
                &card.path
            } else {
                "Baseline project snapshot (0 live performance events)."
            },
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
    } else {
        for line in &card.event_highlights {
            if ly + 18.0 > inner.bottom() {
                break;
            }
            draw_mono_text(
                dl,
                Rect::new(inner.x, ly, inner.w, 17.0),
                line,
                theme.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
                theme,
            );
            ly += 18.0;
        }
    }
}

fn draw_kv_rows(dl: &mut DisplayList, rect: Rect, rows: &[(&str, String)], theme: &Theme) {
    let row_h = 22.0;
    for (i, (k, v)) in rows.iter().enumerate() {
        let ry = rect.y + i as f32 * row_h;
        if ry + row_h > rect.bottom() + 2.0 {
            break;
        }
        let kw = (rect.w * 0.44).min(130.0);
        draw_mono_text(
            dl,
            Rect::new(rect.x, ry, kw, row_h),
            k,
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(rect.x + kw + 6.0, ry, (rect.w - kw - 6.0).max(16.0), row_h),
            v,
            theme.font.small,
            true,
            theme.text.primary,
            TextAlign::Right,
            theme,
        );
    }
}
