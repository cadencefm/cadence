//! Right-pane `SheetPreviewView` diagnostic and context cards (`45%` width of `SplitPane`
//! floating glass `SheetView`): `Waveform`, `SubgraphCard`, `AudioDiag`, `MidiMonitor`,
//! `ThemePreview`, `HelpDoc`, and `TakeJournal`.

use crate::canvas::waveform::{draw_oscilloscope_box, draw_waveform_peaks_box};
use crate::display::{trim_label, trim_path_tail, DisplayList, QuadStyle, Rect, TextAlign};
use crate::font::global_slug_atlas;
use crate::icon::IconId;
use crate::metrics::{UiMetrics, UI_SCALE_DEFAULT};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_meter_bar, draw_pill, draw_safe_tag, MeterBarSpec, PillStyle,
};
use cadence_app::view::prelude::{SignalKind, ThemeId};
use cadence_app::view::{
    AudioDiagCard, HelpDocCard, MidiMonitorCard, SamplePreviewCard, SheetPreviewView,
    SubgraphPreviewCard, TakeJournalCard, ThemePreviewCard,
};

const PREVIEW_HEADER_H: f32 = 24.0;
const PREVIEW_HEADER_GAP: f32 = 8.0;
const PREVIEW_SECTION_GAP: f32 = 10.0;
const PREVIEW_CARD_RADIUS: f32 = 10.0;
const PREVIEW_CARD_PAD_X: f32 = 14.0;
const PREVIEW_CARD_PAD_Y: f32 = 10.0;
const PREVIEW_EYEBROW_H: f32 = 18.0;
const PREVIEW_ROW_H: f32 = 22.0;
const PREVIEW_LOG_ROW_H: f32 = 18.0;
const PREVIEW_PILL_PAD_X: f32 = 8.0;
const PREVIEW_LIVE_PREFIX: &str = "LIVE PREVIEW · ";
const PREVIEW_LIVE_BADGE: &str = "LIVE PREVIEW";
const PREVIEW_LIVE_DOT_SIZE: f32 = 7.0;
const PREVIEW_LIVE_GAP: f32 = 5.0;
const PREVIEW_TEXT_SLACK_PX: f32 = 2.0;
const PREVIEW_KV_MIN_KEY_W: f32 = 88.0;
const PREVIEW_KV_MAX_KEY_RATIO: f32 = 0.48;
const PREVIEW_KV_GAP: f32 = 10.0;
const AUDIO_METER_CARD_H: f32 = 126.0;
const AUDIO_METER_ROW_STEP: f32 = 26.0;
const AUDIO_METER_LABEL_W: f32 = 46.0;
const AUDIO_METER_DB_W: f32 = 68.0;
const AUDIO_METER_BAR_H: f32 = 10.0;
const AUDIO_SCOPE_H: f32 = 54.0;
const AUDIO_SCOPE_MIN_REMAINING_H: f32 = 180.0;
const AUDIO_SCOPE_STROKE_W: f32 = 1.6;
const AUDIO_SCOPE_MIN_SAMPLES: usize = 8;
const MIDI_INFO_CARD_H: f32 = 112.0;
const THEME_SWATCH_H: f32 = 84.0;
const THEME_SWATCH_GAP: f32 = 8.0;
const TAKE_META_CARD_H: f32 = 154.0;
const SUBGRAPH_NODE_ROW_H: f32 = 22.0;
const SUBGRAPH_NODE_ROW_STEP: f32 = 25.0;

/// Format a count with grammatically accurate singular/plural nouns (`"1 slice"` vs `"4 slices"`).
#[inline]
pub(super) fn pluralize(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

#[inline]
fn preview_metrics(dl: &DisplayList) -> UiMetrics {
    UiMetrics::for_viewport(
        dl.viewport,
        UI_SCALE_DEFAULT,
        global_slug_atlas().metrics(false),
    )
}

#[inline]
fn fit_mono(text: &str, avail_w: f32, font_size: f32, metrics: &UiMetrics) -> String {
    let cols = metrics.max_chars((avail_w - PREVIEW_TEXT_SLACK_PX).max(0.0), font_size);
    trim_label(text, cols)
}

#[inline]
fn fit_path(path: &str, avail_w: f32, font_size: f32, metrics: &UiMetrics) -> String {
    let cols = metrics.max_chars((avail_w - PREVIEW_TEXT_SLACK_PX).max(0.0), font_size);
    trim_path_tail(path, cols)
}

#[allow(clippy::too_many_arguments)]
fn draw_fitted_text(
    dl: &mut DisplayList,
    rect: Rect,
    text: &str,
    font_size: f32,
    bold: bool,
    color: Color,
    align: TextAlign,
    metrics: &UiMetrics,
) {
    if rect.is_empty() || text.is_empty() {
        return;
    }
    let fitted = fit_mono(text, rect.w, font_size, metrics);
    if !fitted.is_empty() {
        dl.text(rect, fitted, font_size, bold, color, align);
    }
}

/// Draw a quiet recessed glass inner card matching the Starfield / Lens aesthetic.
fn draw_glass_inner_card(dl: &mut DisplayList, rect: Rect, theme: &Theme) {
    if rect.is_empty() {
        return;
    }
    let fill_top = theme
        .surface
        .elevated
        .mix(
            theme.surface.recessed,
            if theme.is_light() { 0.30 } else { 0.22 },
        )
        .with_alpha(0.92);
    let fill_bottom = theme.surface.recessed.with_alpha(0.92);
    let border = theme.border.subtle.mix(theme.border.hairline, 0.55);
    dl.quad_full(
        rect,
        QuadStyle {
            color_top: fill_top,
            color_bottom: fill_bottom,
            radius: PREVIEW_CARD_RADIUS,
            border_color: border,
            border_width: 1.0,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );
}

fn draw_preview_header(
    dl: &mut DisplayList,
    rect: Rect,
    title: &str,
    live_preview: bool,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let mut title_w = rect.w;
    if live_preview {
        let font_sz = metrics.font.caption;
        let badge_w = (metrics.text_width(PREVIEW_LIVE_BADGE, font_sz)
            + PREVIEW_LIVE_DOT_SIZE
            + PREVIEW_LIVE_GAP
            + PREVIEW_PILL_PAD_X * 2.0
            + PREVIEW_TEXT_SLACK_PX)
            .ceil();
        if rect.w > badge_w + 64.0 {
            let badge_h = 20.0_f32.min(rect.h);
            let badge_rect = Rect::new(
                rect.right() - badge_w,
                rect.y + (rect.h - badge_h) * 0.5,
                badge_w,
                badge_h,
            );
            let (bg, border, text_col) = theme.pill_colors(theme.accent.audition, true);
            dl.panel(
                badge_rect,
                bg,
                border.with_alpha(0.80),
                theme.radii.pill,
                1.0,
                0.0,
            );
            let dot_rect = Rect::new(
                badge_rect.x + PREVIEW_PILL_PAD_X,
                badge_rect.y + (badge_rect.h - PREVIEW_LIVE_DOT_SIZE) * 0.5,
                PREVIEW_LIVE_DOT_SIZE,
                PREVIEW_LIVE_DOT_SIZE,
            );
            dl.icon(dot_rect, IconId::Dot, theme.accent.audition, 0.0, 0.0);
            let tx = dot_rect.right() + PREVIEW_LIVE_GAP;
            dl.text(
                Rect::new(
                    tx,
                    badge_rect.y,
                    (badge_rect.right() - PREVIEW_PILL_PAD_X - tx).max(0.0),
                    badge_rect.h,
                ),
                PREVIEW_LIVE_BADGE,
                font_sz,
                true,
                text_col,
                TextAlign::Left,
            );
            title_w = (badge_rect.x - rect.x - 8.0).max(24.0);
        }
    }

    draw_fitted_text(
        dl,
        Rect::new(rect.x, rect.y, title_w, rect.h),
        title,
        metrics.font.body,
        true,
        theme.text.primary,
        TextAlign::Left,
        metrics,
    );
}

/// Render the active [`SheetPreviewView`] card inside `rect`.
pub fn draw_sheet_preview(
    dl: &mut DisplayList,
    rect: Rect,
    preview: &SheetPreviewView,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let metrics = preview_metrics(dl);
    match preview {
        SheetPreviewView::Waveform(card) => draw_sample_preview(dl, rect, card, &metrics, theme),
        SheetPreviewView::SubgraphCard(card) => {
            draw_subgraph_preview(dl, rect, card, &metrics, theme)
        }
        SheetPreviewView::AudioDiag(card) => {
            draw_audio_diag_preview(dl, rect, card, &metrics, theme)
        }
        SheetPreviewView::MidiMonitor(card) => {
            draw_midi_monitor_preview(dl, rect, card, &metrics, theme)
        }
        SheetPreviewView::ThemePreview(card) => draw_theme_preview(dl, rect, card, &metrics, theme),
        SheetPreviewView::HelpDoc(card) => draw_help_doc_preview(dl, rect, card, &metrics, theme),
        SheetPreviewView::TakeJournal(card) => {
            draw_take_journal_preview(dl, rect, card, &metrics, theme)
        }
    }
}

fn draw_sample_preview(
    dl: &mut DisplayList,
    rect: Rect,
    card: &SamplePreviewCard,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let (clean_name, is_live) = match card.name.strip_prefix(PREVIEW_LIVE_PREFIX) {
        Some(rest) => (rest, true),
        None => (card.name.as_str(), false),
    };
    draw_preview_header(
        dl,
        Rect::new(rect.x, rect.y, rect.w, PREVIEW_HEADER_H),
        &format!("SAMPLE · {clean_name}"),
        is_live,
        metrics,
        theme,
    );

    let wave_y = rect.y + PREVIEW_HEADER_H + PREVIEW_HEADER_GAP;
    let wave_h = (rect.h * 0.48).clamp(110.0, 220.0);
    let wave_rect = Rect::new(rect.x, wave_y, rect.w, wave_h);
    draw_waveform_peaks_box(dl, wave_rect, &card.peaks, theme.accent.routing, theme);

    let meta_y = wave_rect.bottom() + PREVIEW_SECTION_GAP;
    let meta_rect = Rect::new(rect.x, meta_y, rect.w, (rect.bottom() - meta_y).max(0.0));
    draw_glass_inner_card(dl, meta_rect, theme);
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
            format!(
                "{:?} · {}",
                card.loop_mode,
                pluralize(card.slice_count, "slice", "slices")
            ),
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
    draw_kv_rows(
        dl,
        meta_rect.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y),
        &specs,
        metrics,
        theme,
    );
}

fn draw_subgraph_preview(
    dl: &mut DisplayList,
    rect: Rect,
    card: &SubgraphPreviewCard,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let (clean_cat, is_live) = match card.category.strip_prefix(PREVIEW_LIVE_PREFIX) {
        Some(rest) => (rest, true),
        None => (card.category.as_str(), false),
    };
    draw_preview_header(
        dl,
        Rect::new(rect.x, rect.y, rect.w, PREVIEW_HEADER_H),
        &format!("{} · {clean_cat}", card.name),
        is_live,
        metrics,
        theme,
    );

    let top_y = rect.y + PREVIEW_HEADER_H + PREVIEW_HEADER_GAP;
    let top_box = Rect::new(rect.x, top_y, rect.w, (rect.h * 0.52).max(110.0));
    draw_glass_inner_card(dl, top_box, theme);
    let top_inner = top_box.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y);
    let mut ny = top_inner.y;
    let summary = format!(
        "{} · {} · {}",
        pluralize(card.node_labels.len(), "node", "nodes"),
        pluralize(card.wire_count, "SmartWire", "SmartWires"),
        pluralize(card.group_count, "group", "groups"),
    );
    draw_fitted_text(
        dl,
        Rect::new(top_inner.x, ny, top_inner.w, PREVIEW_EYEBROW_H),
        &summary,
        metrics.font.small,
        true,
        theme.accent.routing,
        TextAlign::Left,
        metrics,
    );
    ny += PREVIEW_EYEBROW_H + 6.0;
    for lbl in card.node_labels.iter().take(6) {
        if ny + SUBGRAPH_NODE_ROW_H > top_inner.bottom() + 0.5 {
            break;
        }
        let mut pill_st = PillStyle::subtle(theme);
        pill_st.font_size = metrics.font.small;
        pill_st.fill = theme.surface.elevated.with_alpha(0.85);
        pill_st.border = theme.border.subtle.mix(theme.border.hairline, 0.5);
        draw_pill(
            dl,
            Rect::new(top_inner.x, ny, top_inner.w, SUBGRAPH_NODE_ROW_H),
            lbl,
            pill_st,
            theme,
        );
        ny += SUBGRAPH_NODE_ROW_STEP;
    }

    let pin_y = top_box.bottom() + PREVIEW_SECTION_GAP;
    let pin_box = Rect::new(rect.x, pin_y, rect.w, (rect.bottom() - pin_y).max(0.0));
    if pin_box.h < 44.0 {
        return;
    }
    draw_glass_inner_card(dl, pin_box, theme);
    let pin_inner = pin_box.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y);
    draw_fitted_text(
        dl,
        Rect::new(pin_inner.x, pin_inner.y, pin_inner.w, PREVIEW_EYEBROW_H),
        "EXPOSED GROUP MACROS",
        metrics.font.caption,
        true,
        theme.accent.modulation,
        TextAlign::Left,
        metrics,
    );
    let mut py = pin_inner.y + PREVIEW_EYEBROW_H + 6.0;
    if card.macro_pins.is_empty() {
        draw_fitted_text(
            dl,
            Rect::new(pin_inner.x, py, pin_inner.w, PREVIEW_ROW_H),
            "No macro pins exposed on this preset.",
            metrics.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
            metrics,
        );
    } else {
        for (tag, lbl) in card.macro_pins.iter().take(5) {
            if py + PREVIEW_ROW_H > pin_inner.bottom() + 0.5 {
                break;
            }
            let tw = draw_safe_tag(
                dl,
                pin_inner.x,
                py,
                19.0,
                &tag.as_char().to_string(),
                false,
                theme.accent.modulation,
                theme,
            );
            draw_fitted_text(
                dl,
                Rect::new(
                    pin_inner.x + tw + 8.0,
                    py,
                    (pin_inner.w - tw - 8.0).max(16.0),
                    19.0,
                ),
                lbl,
                metrics.font.small,
                false,
                theme.text.primary,
                TextAlign::Left,
                metrics,
            );
            py += 23.0;
        }
    }
}

fn draw_audio_diag_preview(
    dl: &mut DisplayList,
    rect: Rect,
    card: &AudioDiagCard,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    draw_preview_header(
        dl,
        Rect::new(rect.x, rect.y, rect.w, PREVIEW_HEADER_H),
        "LIVE AUDIO TELEMETRY",
        false,
        metrics,
        theme,
    );

    let meter_y = rect.y + PREVIEW_HEADER_H + PREVIEW_HEADER_GAP;
    let meter_card = Rect::new(rect.x, meter_y, rect.w, AUDIO_METER_CARD_H);
    draw_glass_inner_card(dl, meter_card, theme);
    let inner = meter_card.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y);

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
        let ry = inner.y + i as f32 * AUDIO_METER_ROW_STEP;
        draw_fitted_text(
            dl,
            Rect::new(inner.x, ry, AUDIO_METER_LABEL_W, 20.0),
            lbl,
            metrics.font.small,
            true,
            theme.text.secondary,
            TextAlign::Left,
            metrics,
        );
        let bar_w = (inner.w - AUDIO_METER_LABEL_W - AUDIO_METER_DB_W - 14.0).max(24.0);
        draw_meter_bar(
            dl,
            Rect::new(
                inner.x + AUDIO_METER_LABEL_W + 4.0,
                ry + 5.0,
                bar_w,
                AUDIO_METER_BAR_H,
            ),
            MeterBarSpec {
                level_norm: *norm,
                hold_norm: *norm,
                hot: *hot,
                clipped: *hot && i < 2,
            },
            theme,
        );
        draw_fitted_text(
            dl,
            Rect::new(inner.right() - AUDIO_METER_DB_W, ry, AUDIO_METER_DB_W, 20.0),
            db_lbl,
            metrics.font.small,
            false,
            theme.text.primary,
            TextAlign::Right,
            metrics,
        );
    }

    let mut diag_y = meter_card.bottom() + PREVIEW_SECTION_GAP;
    if card.out_waveform.len() >= AUDIO_SCOPE_MIN_SAMPLES
        && rect.bottom() - diag_y > AUDIO_SCOPE_MIN_REMAINING_H
    {
        let scope_rect = Rect::new(rect.x, diag_y, rect.w, AUDIO_SCOPE_H);
        draw_oscilloscope_box(
            dl,
            scope_rect,
            &card.out_waveform,
            AUDIO_SCOPE_STROKE_W,
            theme.accent.playhead,
            theme,
        );
        diag_y = scope_rect.bottom() + PREVIEW_SECTION_GAP;
    }

    let diag_card = Rect::new(rect.x, diag_y, rect.w, (rect.bottom() - diag_y).max(0.0));
    draw_glass_inner_card(dl, diag_card, theme);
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
        (
            "Buffer XRuns",
            pluralize(card.xruns as usize, "xrun", "xruns"),
        ),
    ];
    draw_kv_rows(
        dl,
        diag_card.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y),
        &specs,
        metrics,
        theme,
    );
}

fn draw_midi_monitor_preview(
    dl: &mut DisplayList,
    rect: Rect,
    card: &MidiMonitorCard,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    draw_preview_header(
        dl,
        Rect::new(rect.x, rect.y, rect.w, PREVIEW_HEADER_H),
        "MIDI MONITOR & BINDINGS",
        false,
        metrics,
        theme,
    );

    let info_y = rect.y + PREVIEW_HEADER_H + PREVIEW_HEADER_GAP;
    let info_card = Rect::new(rect.x, info_y, rect.w, MIDI_INFO_CARD_H);
    draw_glass_inner_card(dl, info_card, theme);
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
    draw_kv_rows(
        dl,
        info_card.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y),
        &specs,
        metrics,
        theme,
    );

    let log_y = info_card.bottom() + PREVIEW_SECTION_GAP;
    let log_card = Rect::new(rect.x, log_y, rect.w, (rect.bottom() - log_y).max(0.0));
    draw_glass_inner_card(dl, log_card, theme);
    let inner = log_card.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y);
    draw_fitted_text(
        dl,
        Rect::new(inner.x, inner.y, inner.w, PREVIEW_EYEBROW_H),
        &format!(
            "RECENT EVENTS ({}) · BINDINGS ({})",
            card.recent_events.len(),
            card.bindings.len()
        ),
        metrics.font.caption,
        true,
        theme.accent.modulation,
        TextAlign::Left,
        metrics,
    );

    let mut ly = inner.y + PREVIEW_EYEBROW_H + 6.0;
    if card.recent_events.is_empty() && card.bindings.is_empty() {
        draw_fitted_text(
            dl,
            Rect::new(inner.x, ly, inner.w, PREVIEW_ROW_H),
            "Move a hardware knob, pad, or key to inspect MIDI…",
            metrics.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
            metrics,
        );
    } else {
        for ev in card.recent_events.iter().rev().take(5) {
            if ly + PREVIEW_LOG_ROW_H > inner.bottom() {
                break;
            }
            draw_fitted_text(
                dl,
                Rect::new(inner.x, ly, inner.w, PREVIEW_LOG_ROW_H - 1.0),
                ev,
                metrics.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
                metrics,
            );
            ly += PREVIEW_LOG_ROW_H;
        }
        for (_, src, dst) in card.bindings.iter().take(4) {
            if ly + PREVIEW_LOG_ROW_H > inner.bottom() {
                break;
            }
            draw_fitted_text(
                dl,
                Rect::new(inner.x, ly, inner.w, PREVIEW_LOG_ROW_H - 1.0),
                &format!("{src} -> {dst}"),
                metrics.font.small,
                false,
                theme.accent.focus,
                TextAlign::Left,
                metrics,
            );
            ly += PREVIEW_LOG_ROW_H;
        }
    }
}

fn draw_theme_preview(
    dl: &mut DisplayList,
    rect: Rect,
    card: &ThemePreviewCard,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    draw_preview_header(
        dl,
        Rect::new(rect.x, rect.y, rect.w, PREVIEW_HEADER_H),
        "THEME PALETTE & SESSION DEFAULTS",
        false,
        metrics,
        theme,
    );

    let sw_y = rect.y + PREVIEW_HEADER_H + PREVIEW_HEADER_GAP;
    let sw_w = ((rect.w - THEME_SWATCH_GAP * 2.0) / 3.0).max(40.0);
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
        let sr = Rect::new(
            rect.x + i as f32 * (sw_w + THEME_SWATCH_GAP),
            sw_y,
            sw_w,
            THEME_SWATCH_H,
        );
        dl.quad_full(
            sr,
            QuadStyle {
                color_top: sub_t.surface.elevated,
                color_bottom: sub_t.surface.canvas,
                radius: PREVIEW_CARD_RADIUS,
                border_color: if active {
                    sub_t.accent.focus
                } else {
                    sub_t.border.hairline
                },
                border_width: if active { 1.5 } else { 1.0 },
                emissive: 0.0,
                hatch_period: 0.0,
            },
        );
        if active {
            dl.rounded(
                Rect::new(sr.x + 2.5, sr.y + 8.0, 2.5, (sr.h - 16.0).max(4.0)),
                sub_t.accent.focus,
                1.25,
            );
        }
        draw_fitted_text(
            dl,
            Rect::new(sr.x + 10.0, sr.y + 8.0, (sr.w - 16.0).max(12.0), 18.0),
            sub_t.name,
            metrics.font.small,
            true,
            sub_t.text.primary,
            TextAlign::Left,
            metrics,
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

    let meta_y = sw_y + THEME_SWATCH_H + PREVIEW_SECTION_GAP;
    let meta_card = Rect::new(rect.x, meta_y, rect.w, (rect.bottom() - meta_y).max(0.0));
    draw_glass_inner_card(dl, meta_card, theme);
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
    draw_kv_rows(
        dl,
        meta_card.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y),
        &specs,
        metrics,
        theme,
    );
}

fn draw_help_doc_preview(
    dl: &mut DisplayList,
    rect: Rect,
    card: &HelpDocCard,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let header_title = if card.scope.contains('/') || card.scope.contains('\\') {
        "FILE & WORKSPACE INSPECTOR"
    } else {
        "DETAILS & REFERENCE"
    };
    draw_preview_header(
        dl,
        Rect::new(rect.x, rect.y, rect.w, PREVIEW_HEADER_H),
        header_title,
        false,
        metrics,
        theme,
    );

    let doc_y = rect.y + PREVIEW_HEADER_H + PREVIEW_HEADER_GAP;
    let doc_box = Rect::new(rect.x, doc_y, rect.w, (rect.bottom() - doc_y).max(0.0));
    draw_glass_inner_card(dl, doc_box, theme);
    let inner = doc_box.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y + 2.0);
    if inner.is_empty() {
        return;
    }

    let mut content_y = inner.y;
    let badge_h = 24.0;
    let mut sx = inner.x;
    if !card.chord.is_empty() {
        let tw = draw_safe_tag(
            dl,
            sx,
            content_y,
            badge_h,
            &card.chord,
            true,
            theme.accent.focus,
            theme,
        );
        sx += tw + 8.0;
    }

    let avail_scope_w = (inner.right() - sx).max(24.0);
    let is_path = card.scope.contains('/') || card.scope.contains('\\');
    let scope_display = if is_path {
        fit_path(
            &card.scope,
            avail_scope_w - 16.0,
            metrics.font.small,
            metrics,
        )
    } else {
        fit_mono(
            &card.scope,
            avail_scope_w - 16.0,
            metrics.font.small,
            metrics,
        )
    };
    if !scope_display.is_empty() {
        let mut scope_st = PillStyle::badge(theme.accent.routing, theme);
        scope_st.font_size = metrics.font.small;
        scope_st.pad_x = PREVIEW_PILL_PAD_X;
        let sw = (metrics.text_width(&scope_display, scope_st.font_size)
            + scope_st.pad_x * 2.0
            + PREVIEW_TEXT_SLACK_PX)
            .min(avail_scope_w);
        draw_pill(
            dl,
            Rect::new(sx, content_y + 1.0, sw, badge_h - 2.0),
            &scope_display,
            scope_st,
            theme,
        );
    }
    content_y += badge_h + 14.0;

    // Subtle divider between metadata header and top-aligned multi-line wrapped description.
    dl.fill(
        Rect::new(inner.x, content_y - 6.0, inner.w, 1.0),
        theme.border.subtle.mix(theme.border.hairline, 0.45),
    );

    let avail_h = (inner.bottom() - content_y).max(24.0);
    let body_line_h = metrics.line_height(metrics.font.body);
    let max_cols = metrics.max_chars(inner.w, metrics.font.body).max(1);
    let max_lines = (avail_h / body_line_h).floor().max(1.0) as usize;
    let est_lines = estimate_wrapped_lines(&card.summary, max_cols, max_lines);
    let desc_h = (est_lines as f32 * body_line_h + 2.0).min(avail_h);
    let desc_rect = Rect::new(inner.x, content_y + 4.0, inner.w, desc_h);
    dl.text(
        desc_rect,
        &card.summary,
        metrics.font.body,
        false,
        theme.text.primary,
        TextAlign::Left,
    );
}

/// Deterministic word-wrap line counter shared with `sheet.rs` so single-line and multi-line
/// text blocks top-align cleanly without vertical centering drift inside tall containers.
pub(super) fn estimate_wrapped_lines(text: &str, max_cols: usize, max_lines: usize) -> usize {
    if text.is_empty() {
        return 0;
    }
    let max_cols = max_cols.max(1);
    let max_lines = max_lines.max(1);
    let mut lines = 0_usize;
    for raw_para in text.split('\n') {
        if lines >= max_lines {
            break;
        }
        if raw_para.is_empty() {
            lines += 1;
            continue;
        }
        let mut rest = raw_para;
        while !rest.is_empty() && lines < max_lines {
            let total_chars = rest.chars().count();
            if total_chars <= max_cols {
                lines += 1;
                break;
            }
            let mut split_byte = rest.len();
            let mut last_space_byte: Option<usize> = None;
            for (count, (byte_idx, ch)) in rest.char_indices().enumerate() {
                if count == max_cols {
                    split_byte = byte_idx;
                    break;
                }
                if ch == ' ' {
                    last_space_byte = Some(byte_idx);
                }
            }
            if let Some(sp) = last_space_byte.filter(|&sp| sp > 0) {
                lines += 1;
                rest = rest[sp + 1..].trim_start_matches(' ');
            } else {
                lines += 1;
                rest = &rest[split_byte..];
            }
        }
    }
    lines.max(1)
}

fn draw_take_journal_preview(
    dl: &mut DisplayList,
    rect: Rect,
    card: &TakeJournalCard,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    draw_preview_header(
        dl,
        Rect::new(rect.x, rect.y, rect.w, PREVIEW_HEADER_H),
        &format!("TAKE · {}", card.title),
        false,
        metrics,
        theme,
    );

    let meta_y = rect.y + PREVIEW_HEADER_H + PREVIEW_HEADER_GAP;
    let meta_h = TAKE_META_CARD_H.min((rect.bottom() - meta_y).max(80.0));
    let meta_rect = Rect::new(rect.x, meta_y, rect.w, meta_h);
    draw_glass_inner_card(dl, meta_rect, theme);
    let specs = [
        ("Take File", card.name.clone()),
        (
            "Span",
            format!(
                "step {} -> {} ({})",
                card.start_step,
                card.end_step,
                pluralize(card.bars as usize, "bar", "bars")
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
    draw_kv_rows(
        dl,
        meta_rect.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y),
        &specs,
        metrics,
        theme,
    );

    let log_y = meta_rect.bottom() + PREVIEW_SECTION_GAP;
    let log_rect = Rect::new(rect.x, log_y, rect.w, (rect.bottom() - log_y).max(0.0));
    if log_rect.h < 40.0 {
        return;
    }
    draw_glass_inner_card(dl, log_rect, theme);
    let inner = log_rect.inset(PREVIEW_CARD_PAD_X, PREVIEW_CARD_PAD_Y);
    draw_fitted_text(
        dl,
        Rect::new(inner.x, inner.y, inner.w, PREVIEW_EYEBROW_H),
        "RECORDED PERFORMANCE EVENTS",
        metrics.font.caption,
        true,
        theme.accent.modulation,
        TextAlign::Left,
        metrics,
    );

    let mut ly = inner.y + PREVIEW_EYEBROW_H + 6.0;
    if card.event_highlights.is_empty() {
        let empty_msg = if card.empty_state {
            card.path.as_str()
        } else {
            "Baseline project snapshot (0 live performance events)."
        };
        dl.text(
            Rect::new(inner.x, ly, inner.w, (inner.bottom() - ly).max(20.0)),
            empty_msg,
            metrics.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
    } else {
        for line in &card.event_highlights {
            if ly + PREVIEW_LOG_ROW_H > inner.bottom() {
                break;
            }
            draw_fitted_text(
                dl,
                Rect::new(inner.x, ly, inner.w, PREVIEW_LOG_ROW_H - 1.0),
                line,
                metrics.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
                metrics,
            );
            ly += PREVIEW_LOG_ROW_H;
        }
    }
}

fn draw_kv_rows(
    dl: &mut DisplayList,
    rect: Rect,
    rows: &[(&str, String)],
    metrics: &UiMetrics,
    theme: &Theme,
) {
    if rect.is_empty() || rows.is_empty() {
        return;
    }
    let max_key_w = rows
        .iter()
        .map(|(k, _)| metrics.text_width(k, metrics.font.small) + 6.0)
        .fold(PREVIEW_KV_MIN_KEY_W, f32::max);
    let kw = max_key_w.min((rect.w * PREVIEW_KV_MAX_KEY_RATIO).max(PREVIEW_KV_MIN_KEY_W));

    for (i, (k, v)) in rows.iter().enumerate() {
        let ry = rect.y + i as f32 * PREVIEW_ROW_H;
        if ry + PREVIEW_ROW_H > rect.bottom() + 2.0 {
            break;
        }
        draw_fitted_text(
            dl,
            Rect::new(rect.x, ry, kw, PREVIEW_ROW_H),
            k,
            metrics.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
            metrics,
        );
        draw_fitted_text(
            dl,
            Rect::new(
                rect.x + kw + PREVIEW_KV_GAP,
                ry,
                (rect.w - kw - PREVIEW_KV_GAP).max(16.0),
                PREVIEW_ROW_H,
            ),
            v,
            metrics.font.small,
            true,
            theme.text.primary,
            TextAlign::Right,
            metrics,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pluralize_formats_singular_and_plural_cleanly() {
        assert_eq!(pluralize(0, "slice", "slices"), "0 slices");
        assert_eq!(pluralize(1, "slice", "slices"), "1 slice");
        assert_eq!(pluralize(4, "slice", "slices"), "4 slices");
        assert_eq!(pluralize(1, "xrun", "xruns"), "1 xrun");
        assert_eq!(pluralize(0, "xrun", "xruns"), "0 xruns");
        assert_eq!(pluralize(1, "bar", "bars"), "1 bar");
        assert_eq!(pluralize(8, "bar", "bars"), "8 bars");
    }
}
