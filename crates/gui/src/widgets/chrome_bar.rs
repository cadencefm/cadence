//! Zero-jitter fixed-width top transport/telemetry chrome bar (`ChromeBarView`),
//! bottom contextual chord-hints bar, and floating transient `status_toast` pill.

use crate::canvas::waveform::draw_oscilloscope_box;
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::font::global_slug_atlas;
use crate::hit::{HitShape, HitTarget};
use crate::icon::IconId;
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::jam_hud::JAM_HUD_H;
use crate::widgets::primitives::{draw_pill, draw_safe_tag, PillStyle};
use crate::widgets::studio::{MeterOrientation, StereoMeter};
use cadence_app::view::prelude::WorkspaceMode;
use cadence_app::view::{ChromeBarView, WorkspaceView};

/// Exported logical height of the top workspace chrome bar.
pub const TOP_CHROME_H: f32 = 36.0;
/// Exported logical height of the bottom contextual chord-hints bar.
pub const BOTTOM_CHROME_H: f32 = 28.0;

/// Co-emitted [`HitTarget::ChromeControl`] slot identifiers for top chrome interactions.
pub const CHROME_HIT_MODE: u16 = 1;
pub const CHROME_HIT_PLAY_STOP: u16 = 2;
pub const CHROME_HIT_TEMPO: u16 = 3;
pub const CHROME_HIT_KEY_SCALE: u16 = 4;
pub const CHROME_HIT_SECTION: u16 = 5;
pub const CHROME_HIT_VAMP: u16 = 6;
pub const CHROME_HIT_FOLLOW: u16 = 7;
pub const CHROME_HIT_AUDIO_HEALTH: u16 = 8;
pub const CHROME_HIT_CLEAR_CLIPS: u16 = 9;
pub const CHROME_HIT_TITLE: u16 = 10;

/// Named SPOT chrome geometry constants (logical pixels).
const CHROME_EDGE_PAD_X: f32 = 10.0;
const CHROME_ITEM_GAP: f32 = 6.0;
const CHROME_CLUSTER_GAP: f32 = 8.0;
const CHROME_DIVIDER_GAP: f32 = 8.0;
const CHROME_DIVIDER_INSET_Y: f32 = 8.0;
const CHROME_PILL_PAD_X: f32 = 7.0;
const CHROME_PILL_MIN_H: f32 = 18.0;
const CHROME_PILL_MAX_H: f32 = 24.0;
const CHROME_PILL_INSET_Y: f32 = 12.0;
const CHROME_ICON_SIZE_RATIO: f32 = 0.50;
const CHROME_ICON_MIN_PX: f32 = 9.0;
const CHROME_ICON_MAX_PX: f32 = 12.0;
const CHROME_ICON_GAP: f32 = 5.0;
const CHROME_MODE_SEG_PAD_X: f32 = 7.0;
const CHROME_MODE_INSET: f32 = 2.0;
const CHROME_DIRTY_DOT_SIZE: f32 = 6.0;
const CHROME_DIRTY_DOT_GAP: f32 = 7.0;
const CHROME_MIN_TITLE_W: f32 = 52.0;
const CHROME_MIN_CENTER_GUARD_W: f32 = 400.0;
const CHROME_MIN_BADGE_GUARD_W: f32 = 440.0;
const CHROME_MIN_SECTION_W: f32 = 72.0;
const CHROME_SECTION_TITLE_RESERVE: f32 = 84.0;
const CHROME_KEY_MAX_W: f32 = 132.0;
const CHROME_METER_W: f32 = 84.0;
const CHROME_METER_H: f32 = 14.0;
const CHROME_METER_CHANNEL_GAP: f32 = 2.5;
const CHROME_SCOPE_W: f32 = 60.0;
const CHROME_SCOPE_MIN_H: f32 = 16.0;
const CHROME_SCOPE_MAX_H: f32 = 22.0;
const CHROME_SCOPE_INSET_Y: f32 = 14.0;
const CHROME_SCOPE_STROKE_W: f32 = 1.4;
const CHROME_SCOPE_MIN_SAMPLES: usize = 8;
const CHROME_CPU_WARN_THRESHOLD: f32 = 0.80;
const CHROME_CLIP_SLOT_MIN_W: f32 = 46.0;
const CHROME_DB_SLOT_SLACK_PX: f32 = 4.0;
const CHROME_TEXT_SLACK_PX: f32 = 2.0;

/// Fixed-width monospace measurement templates ensuring zero horizontal jitter as live values tick.
const TEMPLATE_PLAY_STOP: &str = "STOP";
const TEMPLATE_PLAYHEAD: &str = "000.0.0";
const TEMPLATE_BPM_METER: &str = "240.0 BPM · 12/8";
const TEMPLATE_KEY_SCALE: &str = "C#4 Harmonic";
const TEMPLATE_CPU: &str = "CPU 100%";
const TEMPLATE_AUDIO_HEALTH: &str = "48k · 256";
const TEMPLATE_DB_READOUT: &str = "-118.2 dB";
const TEMPLATE_CLIP_SLOT: &str = "!CLIP";

/// Bottom bar & floating status toast geometry constants.
const FOOTER_TAG_INSET_Y: f32 = 8.0;
const FOOTER_TAG_MIN_H: f32 = 16.0;
const FOOTER_TAG_MAX_H: f32 = 20.0;
const FOOTER_TAG_GAP: f32 = 5.0;
const FOOTER_HINT_GAP: f32 = 12.0;
const FOOTER_BANNER_MAX_RATIO: f32 = 0.36;
const FOOTER_BANNER_MIN_W: f32 = 120.0;
const TOAST_HEIGHT: f32 = 30.0;
const TOAST_BOTTOM_MARGIN: f32 = 10.0;
const TOAST_MAX_WIDTH_RATIO: f32 = 0.56;
const TOAST_MIN_W: f32 = 140.0;
const TOAST_MAX_W: f32 = 620.0;
const TOAST_RADIUS: f32 = 10.0;
const TOAST_PAD_X: f32 = 12.0;
const TOAST_RAIL_W: f32 = 2.5;
const TOAST_RAIL_INSET_Y: f32 = 6.0;
const TOAST_DOT_SIZE: f32 = 8.0;

#[inline]
fn chrome_metrics(dl: &DisplayList, ui_scale: f32) -> UiMetrics {
    UiMetrics::for_viewport(dl.viewport, ui_scale, global_slug_atlas().metrics(false))
}

#[inline]
fn measure_capsule_w(text: &str, font_size: f32, pad_x: f32, metrics: &UiMetrics) -> f32 {
    (metrics.text_width(text, font_size) + pad_x * 2.0 + CHROME_TEXT_SLACK_PX).ceil()
}

#[inline]
fn fit_text(text: &str, avail_w: f32, font_size: f32, metrics: &UiMetrics) -> String {
    let cols = metrics.max_chars((avail_w - CHROME_TEXT_SLACK_PX).max(0.0), font_size);
    trim_label(text, cols)
}

#[inline]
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
    let fitted = fit_text(text, rect.w, font_size, metrics);
    if !fitted.is_empty() {
        dl.text(rect, fitted, font_size, bold, color, align);
    }
}

#[inline]
fn draw_chrome_divider(dl: &mut DisplayList, x: f32, bar_rect: Rect, theme: &Theme) {
    let h = (bar_rect.h - CHROME_DIVIDER_INSET_Y * 2.0).max(4.0);
    dl.fill(
        Rect::new(x, bar_rect.y + CHROME_DIVIDER_INSET_Y, 1.0, h),
        theme.border.subtle.mix(theme.border.hairline, 0.55),
    );
}

#[inline]
fn subtle_capsule_style(font_size: f32, theme: &Theme) -> PillStyle {
    let mut st = PillStyle::subtle(theme);
    st.fill = theme.surface.recessed.with_alpha(0.85);
    st.border = theme.border.subtle.mix(theme.border.hairline, 0.5);
    st.font_size = font_size;
    st.pad_x = CHROME_PILL_PAD_X;
    st
}

#[inline]
fn accent_capsule_style(accent: Color, active: bool, font_size: f32, theme: &Theme) -> PillStyle {
    let (fill, border, text_color) = theme.pill_colors(accent, active);
    PillStyle {
        fill,
        border: border.with_alpha(if active { 0.85 } else { 0.55 }),
        text_color,
        font_size,
        bold: true,
        radius: theme.radii.pill,
        border_width: 1.0,
        emissive: 0.0,
        pad_x: CHROME_PILL_PAD_X,
    }
}

/// Draw a fixed-width capsule pill containing a vector micro-icon + label.
#[allow(clippy::too_many_arguments)]
fn draw_icon_capsule(
    dl: &mut DisplayList,
    rect: Rect,
    icon: IconId,
    label: &str,
    style: PillStyle,
    icon_color: Color,
    metrics: &UiMetrics,
) {
    if rect.is_empty() {
        return;
    }
    dl.panel(
        rect,
        style.fill,
        style.border,
        style.radius,
        style.border_width,
        style.emissive,
    );
    let icon_sz = (rect.h * CHROME_ICON_SIZE_RATIO).clamp(CHROME_ICON_MIN_PX, CHROME_ICON_MAX_PX);
    let text_w = metrics.text_width(label, style.font_size);
    let content_w = icon_sz + CHROME_ICON_GAP + text_w;
    let start_x = (rect.x + (rect.w - content_w) * 0.5).max(rect.x + style.pad_x * 0.6);
    let icon_rect = Rect::new(start_x, rect.y + (rect.h - icon_sz) * 0.5, icon_sz, icon_sz);
    dl.icon(icon_rect, icon, icon_color, 0.0, 0.0);

    let text_x = icon_rect.right() + CHROME_ICON_GAP;
    let avail_text_w = (rect.right() - style.pad_x * 0.5 - text_x).max(0.0);
    draw_fitted_text(
        dl,
        Rect::new(text_x, rect.y, avail_text_w, rect.h),
        label,
        style.font_size,
        style.bold,
        style.text_color,
        TextAlign::Left,
        metrics,
    );
}

/// Draw the fixed-width two-segment `MAP | LENS` mode indicator capsule.
fn draw_mode_segmented_pill(
    dl: &mut DisplayList,
    x: f32,
    y: f32,
    h: f32,
    mode: WorkspaceMode,
    metrics: &UiMetrics,
    theme: &Theme,
) -> Rect {
    let font_sz = metrics.font.caption;
    let map_w = (metrics.text_width(WorkspaceMode::Map.label(), font_sz)
        + CHROME_MODE_SEG_PAD_X * 2.0)
        .ceil();
    let lens_w = (metrics.text_width(WorkspaceMode::Lens.label(), font_sz)
        + CHROME_MODE_SEG_PAD_X * 2.0)
        .ceil();
    let total_w = map_w + lens_w + CHROME_MODE_INSET * 2.0;
    let outer = Rect::new(x, y, total_w, h);

    dl.panel(
        outer,
        theme.surface.recessed,
        theme.border.subtle.mix(theme.border.hairline, 0.65),
        theme.radii.pill,
        1.0,
        0.0,
    );

    let seg_y = y + CHROME_MODE_INSET;
    let seg_h = (h - CHROME_MODE_INSET * 2.0).max(8.0);
    let segments = [
        (
            WorkspaceMode::Map,
            Rect::new(x + CHROME_MODE_INSET, seg_y, map_w, seg_h),
            theme.accent.focus,
        ),
        (
            WorkspaceMode::Lens,
            Rect::new(x + CHROME_MODE_INSET + map_w, seg_y, lens_w, seg_h),
            theme.accent.edit,
        ),
    ];

    for (seg_mode, seg_rect, accent) in segments {
        let active = mode == seg_mode;
        if active {
            let (fill, border, _) = theme.pill_colors(accent, true);
            dl.panel(
                seg_rect,
                fill,
                border.with_alpha(0.75),
                (theme.radii.pill - 1.0).max(2.0),
                1.0,
                0.0,
            );
        }
        let text_col = if active {
            theme.text.primary
        } else {
            theme.text.muted
        };
        dl.text(
            seg_rect,
            seg_mode.label(),
            font_sz,
            active,
            text_col,
            TextAlign::Center,
        );
    }

    dl.push_hit(
        HitTarget::ChromeControl(CHROME_HIT_MODE),
        HitShape::Rect(outer),
    );
    outer
}

/// Render the zero-jitter fixed-width top workspace chrome bar.
pub fn draw_top_chrome_bar(dl: &mut DisplayList, rect: Rect, view: &WorkspaceView, theme: &Theme) {
    if rect.is_empty() {
        return;
    }
    let metrics = chrome_metrics(dl, view.ui_scale);
    let font_small = metrics.font.small;
    let font_caption = metrics.font.caption;

    dl.with_clip(rect, |dl| {
        dl.fill(rect, theme.surface.header);
        dl.fill(
            Rect::new(rect.x, rect.bottom() - 1.0, rect.w, 1.0),
            theme.border.hairline,
        );

        let chrome: &ChromeBarView = &view.chrome;
        let pill_h = (rect.h - CHROME_PILL_INSET_Y).clamp(CHROME_PILL_MIN_H, CHROME_PILL_MAX_H);
        let pill_y = rect.y + (rect.h - pill_h) * 0.5;
        let icon_sz =
            (pill_h * CHROME_ICON_SIZE_RATIO).clamp(CHROME_ICON_MIN_PX, CHROME_ICON_MAX_PX);

        // ------------------------------------------------------------------
        // 1. Right-aligned fixed-width telemetry & health cluster (R -> L)
        // ------------------------------------------------------------------
        let mut rx = rect.right() - CHROME_EDGE_PAD_X;

        if let Some([norm_l, norm_r]) = chrome.master_peak_norm {
            // 1a. Reserved fixed-width `!CLIP` / `HOT` latch slot (never shifts neighbors).
            let clip_w = measure_capsule_w(
                TEMPLATE_CLIP_SLOT,
                font_caption,
                CHROME_PILL_PAD_X,
                &metrics,
            )
            .max(CHROME_CLIP_SLOT_MIN_W);
            rx -= clip_w;
            let clip_rect = Rect::new(rx, pill_y, clip_w, pill_h);
            let (clip_lbl, clip_style) = if chrome.master_clipped {
                (
                    "!CLIP",
                    PillStyle::solid_accent(theme.meter.clip, theme.glow.clip * 0.55, theme),
                )
            } else if chrome.master_hot {
                (
                    "HOT",
                    accent_capsule_style(theme.meter.hot, true, font_caption, theme),
                )
            } else {
                let mut quiet = subtle_capsule_style(font_caption, theme);
                quiet.fill = theme.surface.recessed.with_alpha(0.55);
                quiet.text_color = theme.dimmed(theme.text.muted, 0.55);
                ("CLIP", quiet)
            };
            let mut clip_st = clip_style;
            clip_st.font_size = font_caption;
            draw_pill(dl, clip_rect, clip_lbl, clip_st, theme);
            dl.push_hit(
                HitTarget::ChromeControl(CHROME_HIT_CLEAR_CLIPS),
                HitShape::Rect(clip_rect),
            );
            rx -= CHROME_ITEM_GAP;

            // 1b. Fixed-width `-118.2 dB` readout slot.
            let db_w = (metrics.text_width(TEMPLATE_DB_READOUT, font_small)
                + CHROME_DB_SLOT_SLACK_PX)
                .ceil();
            rx -= db_w;
            let raw_db = chrome.master_peak_db_label.as_deref().unwrap_or("-inf dB");
            let db_str = if chrome.master_clipped && raw_db == "CLIP" {
                "OVER 0dB"
            } else {
                raw_db
            };
            let db_col = if chrome.master_clipped {
                theme.meter.clip
            } else if chrome.master_hot {
                theme.meter.hot
            } else {
                theme.text.secondary
            };
            draw_fitted_text(
                dl,
                Rect::new(rx, pill_y, db_w, pill_h),
                db_str,
                font_small,
                chrome.master_clipped || chrome.master_hot,
                db_col,
                TextAlign::Right,
                &metrics,
            );
            rx -= CHROME_ITEM_GAP;

            // 1c. StereoMeter (fixed width).
            rx -= CHROME_METER_W;
            let meter_y = rect.y + (rect.h - CHROME_METER_H) * 0.5;
            StereoMeter::new([norm_l, norm_r], [norm_l, norm_r])
                .hot(chrome.master_hot)
                .clipped(chrome.master_clipped)
                .orientation(MeterOrientation::Horizontal)
                .channel_gap(CHROME_METER_CHANNEL_GAP)
                .draw(
                    dl,
                    Rect::new(rx, meter_y, CHROME_METER_W, CHROME_METER_H),
                    theme,
                );
            rx -= CHROME_CLUSTER_GAP;

            // 1d. Mini Scope (fixed width when waveform is present and viewport allows).
            if chrome.master_waveform.len() >= CHROME_SCOPE_MIN_SAMPLES
                && rx - CHROME_SCOPE_W > rect.x + CHROME_MIN_CENTER_GUARD_W
            {
                let scope_h =
                    (rect.h - CHROME_SCOPE_INSET_Y).clamp(CHROME_SCOPE_MIN_H, CHROME_SCOPE_MAX_H);
                rx -= CHROME_SCOPE_W;
                let scope_col = if chrome.audition_node.is_some() {
                    theme.accent.audition
                } else {
                    theme.accent.playhead
                };
                draw_oscilloscope_box(
                    dl,
                    Rect::new(
                        rx,
                        rect.y + (rect.h - scope_h) * 0.5,
                        CHROME_SCOPE_W,
                        scope_h,
                    ),
                    &chrome.master_waveform,
                    CHROME_SCOPE_STROKE_W,
                    scope_col,
                    theme,
                );
                rx -= CHROME_CLUSTER_GAP;
            }
        }

        // 1e. Optional fixed-width `CPU 100%` slot.
        if let Some(cpu) = chrome.cpu_load {
            let pct = (cpu * 100.0).round().clamp(0.0, 999.0) as u32;
            let cpu_lbl = format!("CPU {pct:>3}%");
            let cpu_w = measure_capsule_w(TEMPLATE_CPU, font_caption, CHROME_PILL_PAD_X, &metrics);
            if rx - cpu_w > rect.x + CHROME_MIN_CENTER_GUARD_W {
                rx -= cpu_w;
                let cpu_st = if cpu > CHROME_CPU_WARN_THRESHOLD {
                    accent_capsule_style(theme.accent.alert, true, font_caption, theme)
                } else {
                    subtle_capsule_style(font_caption, theme)
                };
                draw_pill(
                    dl,
                    Rect::new(rx, pill_y, cpu_w, pill_h),
                    &cpu_lbl,
                    cpu_st,
                    theme,
                );
                rx -= CHROME_ITEM_GAP;
            }
        }

        // 1f. Audio health pill (`48k · 256` / `!XRUN`).
        let audio_text = if chrome.audio_pill.is_empty() {
            TEMPLATE_AUDIO_HEALTH
        } else {
            chrome.audio_pill.as_str()
        };
        let min_audio_w = measure_capsule_w(
            TEMPLATE_AUDIO_HEALTH,
            font_caption,
            CHROME_PILL_PAD_X,
            &metrics,
        );
        let audio_w = if chrome.xrun_warning {
            let icon_extra = icon_sz + CHROME_ICON_GAP;
            (measure_capsule_w(audio_text, font_caption, CHROME_PILL_PAD_X, &metrics) + icon_extra)
                .max(min_audio_w)
        } else {
            measure_capsule_w(audio_text, font_caption, CHROME_PILL_PAD_X, &metrics)
                .max(min_audio_w)
        };
        if rx - audio_w > rect.x + CHROME_MIN_CENTER_GUARD_W {
            rx -= audio_w;
            let audio_rect = Rect::new(rx, pill_y, audio_w, pill_h);
            if chrome.xrun_warning {
                let mut st =
                    PillStyle::solid_accent(theme.accent.alert, theme.glow.clip * 0.45, theme);
                st.font_size = font_caption;
                st.pad_x = CHROME_PILL_PAD_X;
                draw_icon_capsule(
                    dl,
                    audio_rect,
                    IconId::Warning,
                    audio_text,
                    st,
                    st.text_color,
                    &metrics,
                );
            } else {
                draw_pill(
                    dl,
                    audio_rect,
                    audio_text,
                    subtle_capsule_style(font_caption, theme),
                    theme,
                );
            }
            dl.push_hit(
                HitTarget::ChromeControl(CHROME_HIT_AUDIO_HEALTH),
                HitShape::Rect(audio_rect),
            );
            rx -= CHROME_CLUSTER_GAP;
        }

        // 1g. Active transient state badges (MIDI Learn, Solo, Audition, Yank, Cord).
        let mut push_right_badge = |label: &str, style: PillStyle| {
            let w = measure_capsule_w(label, style.font_size, style.pad_x, &metrics);
            if rx - w > rect.x + CHROME_MIN_BADGE_GUARD_W {
                rx -= w;
                draw_pill(dl, Rect::new(rx, pill_y, w, pill_h), label, style, theme);
                rx -= CHROME_ITEM_GAP;
            }
        };
        if let Some(learn) = &chrome.midi_learn_badge {
            push_right_badge(
                learn,
                accent_capsule_style(theme.accent.modulation, true, font_caption, theme),
            );
        }
        if chrome.any_solo {
            let mut st = PillStyle::solid_accent(theme.accent.warning_key, 0.0, theme);
            st.font_size = font_caption;
            push_right_badge("SOLO", st);
        }
        if chrome.audition_node.is_some() {
            push_right_badge(
                "AUDITION",
                accent_capsule_style(theme.accent.audition, true, font_caption, theme),
            );
        }
        if let Some(yank) = &chrome.yank_register {
            let lbl = format!("YANK · {yank}");
            push_right_badge(
                &lbl,
                accent_capsule_style(theme.badges.inline_chain, false, font_caption, theme),
            );
        }
        if let Some(cord) = &chrome.cord_register {
            let lbl = format!("CORD · {cord}");
            push_right_badge(
                &lbl,
                accent_capsule_style(theme.accent.edit, false, font_caption, theme),
            );
        }

        // ------------------------------------------------------------------
        // 2. Left-aligned mode, transport, fixed-width readouts & title
        // ------------------------------------------------------------------
        let mut lx = rect.x + CHROME_EDGE_PAD_X;

        // 2a. `Map | Lens` mode pill (`view.chrome.mode`).
        let mode_rect =
            draw_mode_segmented_pill(dl, lx, pill_y, pill_h, chrome.mode, &metrics, theme);
        lx = mode_rect.right() + CHROME_CLUSTER_GAP;

        // 2b. Fixed-width Play/Stop badge with vector `IconId::{Play, Stop}`.
        let play_w = (measure_capsule_w(
            TEMPLATE_PLAY_STOP,
            font_caption,
            CHROME_PILL_PAD_X,
            &metrics,
        ) + icon_sz
            + CHROME_ICON_GAP)
            .ceil();
        let play_rect = Rect::new(lx, pill_y, play_w, pill_h);
        let (play_icon, play_lbl, play_style) = if chrome.playing {
            let mut st =
                PillStyle::solid_accent(theme.accent.playhead, theme.glow.playhead * 0.40, theme);
            st.font_size = font_caption;
            st.pad_x = CHROME_PILL_PAD_X;
            (IconId::Play, "PLAY", st)
        } else {
            (
                IconId::Stop,
                "STOP",
                subtle_capsule_style(font_caption, theme),
            )
        };
        draw_icon_capsule(
            dl,
            play_rect,
            play_icon,
            play_lbl,
            play_style,
            play_style.text_color,
            &metrics,
        );
        dl.push_hit(
            HitTarget::ChromeControl(CHROME_HIT_PLAY_STOP),
            HitShape::Rect(play_rect),
        );
        lx = play_rect.right() + CHROME_ITEM_GAP;

        // 2c. Optional `REC` pill when record-armed.
        if chrome.record_armed {
            let mut rec_st =
                PillStyle::solid_accent(theme.accent.alert, theme.glow.clip * 0.50, theme);
            rec_st.font_size = font_caption;
            rec_st.pad_x = CHROME_PILL_PAD_X;
            let rec_w = (measure_capsule_w("REC", font_caption, CHROME_PILL_PAD_X, &metrics)
                + icon_sz
                + CHROME_ICON_GAP)
                .ceil();
            if lx + rec_w < rx - CHROME_MIN_TITLE_W {
                let rec_rect = Rect::new(lx, pill_y, rec_w, pill_h);
                draw_icon_capsule(
                    dl,
                    rec_rect,
                    IconId::Dot,
                    "REC",
                    rec_st,
                    rec_st.text_color,
                    &metrics,
                );
                lx = rec_rect.right() + CHROME_ITEM_GAP;
            }
        }

        // 2d. Fixed-width `001.1.1` playhead readout slot.
        let ph_text = if chrome.playhead_label.is_empty() {
            "001.1.1"
        } else {
            chrome.playhead_label.as_str()
        };
        let ph_w = measure_capsule_w(TEMPLATE_PLAYHEAD, font_small, CHROME_PILL_PAD_X, &metrics);
        if lx + ph_w < rx - CHROME_MIN_TITLE_W {
            let mut ph_st = subtle_capsule_style(font_small, theme);
            ph_st.bold = true;
            ph_st.text_color = if chrome.playing {
                theme.accent.playhead
            } else {
                theme.text.primary
            };
            draw_pill(
                dl,
                Rect::new(lx, pill_y, ph_w, pill_h),
                ph_text,
                ph_st,
                theme,
            );
            lx += ph_w + CHROME_ITEM_GAP;
        }

        // 2e. Fixed-width `BPM · Meter` slot.
        let tempo_lbl = format!(
            "{:.1} BPM · {}/{}",
            chrome.bpm, chrome.meter.numerator, chrome.meter.denominator
        );
        let tempo_w =
            measure_capsule_w(TEMPLATE_BPM_METER, font_small, CHROME_PILL_PAD_X, &metrics).max(
                measure_capsule_w(&tempo_lbl, font_small, CHROME_PILL_PAD_X, &metrics),
            );
        if lx + tempo_w < rx - CHROME_MIN_TITLE_W {
            let tempo_rect = Rect::new(lx, pill_y, tempo_w, pill_h);
            draw_pill(
                dl,
                tempo_rect,
                &tempo_lbl,
                subtle_capsule_style(font_small, theme),
                theme,
            );
            dl.push_hit(
                HitTarget::ChromeControl(CHROME_HIT_TEMPO),
                HitShape::Rect(tempo_rect),
            );
            lx = tempo_rect.right() + CHROME_ITEM_GAP;
        }

        // 2f. `Key/Scale` pill (`view.chrome.key_scale_label`).
        if !chrome.key_scale_label.is_empty() {
            let key_w = measure_capsule_w(
                TEMPLATE_KEY_SCALE,
                font_caption,
                CHROME_PILL_PAD_X,
                &metrics,
            )
            .max(measure_capsule_w(
                &chrome.key_scale_label,
                font_caption,
                CHROME_PILL_PAD_X,
                &metrics,
            ))
            .min(CHROME_KEY_MAX_W);
            if lx + key_w < rx - CHROME_SECTION_TITLE_RESERVE {
                let key_rect = Rect::new(lx, pill_y, key_w, pill_h);
                draw_pill(
                    dl,
                    key_rect,
                    &chrome.key_scale_label,
                    accent_capsule_style(theme.badges.conductor, false, font_caption, theme),
                    theme,
                );
                dl.push_hit(
                    HitTarget::ChromeControl(CHROME_HIT_KEY_SCALE),
                    HitShape::Rect(key_rect),
                );
                lx = key_rect.right() + CHROME_ITEM_GAP;
            }
        }

        // 2g. `§ Section · Pass` pill.
        let sec_lbl = format!(
            "§ {} · {}",
            chrome.active_section_name, chrome.active_pass_label
        );
        let sec_st = accent_capsule_style(theme.badges.target_section, false, font_caption, theme);
        let sec_w = measure_capsule_w(&sec_lbl, sec_st.font_size, sec_st.pad_x, &metrics)
            .min((rx - lx - CHROME_SECTION_TITLE_RESERVE).max(0.0));
        if sec_w >= CHROME_MIN_SECTION_W {
            let sec_rect = Rect::new(lx, pill_y, sec_w, pill_h);
            draw_pill(dl, sec_rect, &sec_lbl, sec_st, theme);
            dl.push_hit(
                HitTarget::ChromeControl(CHROME_HIT_SECTION),
                HitShape::Rect(sec_rect),
            );
            lx = sec_rect.right() + CHROME_ITEM_GAP;
        }

        // 2h. Fixed-width `VAMP` toggle chip (`IconId::Vamp`) always clickable for pointer UX.
        let vamp_w = (measure_capsule_w("VAMP", font_caption, CHROME_PILL_PAD_X, &metrics)
            + icon_sz
            + CHROME_ICON_GAP)
            .ceil();
        if lx + vamp_w < rx - CHROME_MIN_TITLE_W {
            let vamp_rect = Rect::new(lx, pill_y, vamp_w, pill_h);
            let vamp_st = if chrome.vamp_enabled {
                accent_capsule_style(theme.accent.warning_key, true, font_caption, theme)
            } else {
                let mut quiet = subtle_capsule_style(font_caption, theme);
                quiet.text_color = theme.text.muted;
                quiet
            };
            draw_icon_capsule(
                dl,
                vamp_rect,
                IconId::Vamp,
                "VAMP",
                vamp_st,
                vamp_st.text_color,
                &metrics,
            );
            dl.push_hit(
                HitTarget::ChromeControl(CHROME_HIT_VAMP),
                HitShape::Rect(vamp_rect),
            );
            lx = vamp_rect.right() + CHROME_ITEM_GAP;
        }

        if chrome.follow_enabled {
            let follow_st = accent_capsule_style(theme.accent.focus, false, font_caption, theme);
            let fw = measure_capsule_w("FOLLOW", follow_st.font_size, follow_st.pad_x, &metrics);
            if lx + fw < rx - CHROME_MIN_TITLE_W {
                let follow_rect = Rect::new(lx, pill_y, fw, pill_h);
                draw_pill(dl, follow_rect, "FOLLOW", follow_st, theme);
                dl.push_hit(
                    HitTarget::ChromeControl(CHROME_HIT_FOLLOW),
                    HitShape::Rect(follow_rect),
                );
                lx = follow_rect.right() + CHROME_ITEM_GAP;
            }
        }

        // 2i. Subtle vertical divider + Project `Title` + subtle dirty indicator dot (ZERO `[rN]`).
        let mut title_right = rx - CHROME_ITEM_GAP;

        // If bottom bar is completely hidden, surface transient `status_toast` gracefully inside the
        // right edge of the center span so user feedback is never dropped.
        if !view.show_key_hints && view.status_banner.is_none() {
            if let Some(toast) = &view.status_toast {
                let toast_st = accent_capsule_style(theme.accent.focus, true, font_caption, theme);
                let avail_span =
                    (title_right - lx - CHROME_MIN_TITLE_W - CHROME_CLUSTER_GAP).max(0.0);
                let tw = measure_capsule_w(toast, toast_st.font_size, toast_st.pad_x, &metrics)
                    .min(avail_span);
                if tw >= CHROME_MIN_SECTION_W {
                    let tx = title_right - tw;
                    draw_pill(
                        dl,
                        Rect::new(tx, pill_y, tw, pill_h),
                        toast,
                        toast_st,
                        theme,
                    );
                    title_right = tx - CHROME_CLUSTER_GAP;
                }
            }
        }

        let avail_title_span = (title_right - lx - CHROME_DIVIDER_GAP).max(0.0);
        if avail_title_span >= CHROME_MIN_TITLE_W {
            draw_chrome_divider(dl, lx + 2.0, rect, theme);
            lx += CHROME_DIVIDER_GAP;

            // Always reserve the dirty-dot slot width so the title footprint never jitters on dirty transitions.
            let dot_reserve = CHROME_DIRTY_DOT_GAP + CHROME_DIRTY_DOT_SIZE + 2.0;
            let max_title_text_w = (title_right - lx - dot_reserve).max(0.0);
            let fitted_title =
                fit_text(&chrome.title, max_title_text_w, metrics.font.body, &metrics);
            let measured_title_w = metrics
                .text_width(&fitted_title, metrics.font.body)
                .min(max_title_text_w);
            let title_hit_w = (measured_title_w + dot_reserve).min(title_right - lx);
            let title_rect = Rect::new(lx, pill_y, max_title_text_w, pill_h);

            if !fitted_title.is_empty() {
                dl.text(
                    title_rect,
                    &fitted_title,
                    metrics.font.body,
                    true,
                    theme.text.primary,
                    TextAlign::Left,
                );
            }
            if chrome.dirty {
                let dot_x = lx + measured_title_w + CHROME_DIRTY_DOT_GAP;
                let dot_y = rect.y + (rect.h - CHROME_DIRTY_DOT_SIZE) * 0.5;
                if dot_x + CHROME_DIRTY_DOT_SIZE <= title_right {
                    dl.rounded(
                        Rect::new(dot_x, dot_y, CHROME_DIRTY_DOT_SIZE, CHROME_DIRTY_DOT_SIZE),
                        theme.accent.warning_key,
                        CHROME_DIRTY_DOT_SIZE * 0.5,
                    );
                }
            }
            if title_hit_w > 4.0 {
                dl.push_hit(
                    HitTarget::ChromeControl(CHROME_HIT_TITLE),
                    HitShape::Rect(Rect::new(lx, pill_y, title_hit_w, pill_h)),
                );
            }
        }
    });
}

/// Render the bottom contextual chord-hints & status-banner bar, plus any active transient
/// floating `status_toast` pill without shifting top or bottom chrome geometry.
pub fn draw_bottom_hints_bar(
    dl: &mut DisplayList,
    rect: Rect,
    view: &WorkspaceView,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let metrics = chrome_metrics(dl, view.ui_scale);
    let font_small = metrics.font.small;

    dl.with_clip(rect, |dl| {
        dl.fill(rect, theme.surface.header);
        dl.fill(
            Rect::new(rect.x, rect.y, rect.w, 1.0),
            theme.border.hairline,
        );

        let mut x = rect.x + CHROME_EDGE_PAD_X;
        let tag_h = (rect.h - FOOTER_TAG_INSET_Y).clamp(FOOTER_TAG_MIN_H, FOOTER_TAG_MAX_H);
        let tag_y = rect.y + (rect.h - tag_h) * 0.5;

        if let Some(banner) = &view.status_banner {
            let st = accent_capsule_style(theme.accent.warning_key, true, font_small, theme);
            let max_bw = (rect.w * FOOTER_BANNER_MAX_RATIO).max(FOOTER_BANNER_MIN_W);
            let bw = measure_capsule_w(banner, st.font_size, st.pad_x, &metrics).min(max_bw);
            draw_pill(dl, Rect::new(x, tag_y, bw, tag_h), banner, st, theme);
            x += bw + FOOTER_HINT_GAP;
        }

        if view.show_key_hints {
            let accent = match view.mode_badge {
                "CONFIRM" => theme.accent.warning_key,
                "RADIAL" | "SHEET" => theme.accent.edit,
                "JAM" => theme.accent.jam,
                _ => match view.chrome.mode {
                    WorkspaceMode::Map => theme.accent.focus,
                    WorkspaceMode::Lens => theme.accent.edit,
                },
            };
            let limit_x = rect.right() - CHROME_EDGE_PAD_X;
            for hint in &view.footer_hints {
                let key = hint.keys;
                let desc = hint.label;
                let desc_w = metrics.text_width(desc, font_small) + CHROME_TEXT_SLACK_PX;
                let est_tag_w =
                    (metrics.text_width(key, font_small) + CHROME_EDGE_PAD_X).max(tag_h + 2.0);
                if x + est_tag_w + FOOTER_TAG_GAP + desc_w > limit_x {
                    break;
                }
                let used_tag = draw_safe_tag(dl, x, tag_y, tag_h, key, false, accent, theme);
                x += used_tag + FOOTER_TAG_GAP;
                draw_fitted_text(
                    dl,
                    Rect::new(x, tag_y, desc_w, tag_h),
                    desc,
                    font_small,
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                    &metrics,
                );
                x += desc_w + FOOTER_HINT_GAP;
            }
        }
    });

    // Render transient `view.status_toast` as a floating translucent glass pill cleanly above the
    // bottom bar (and above Jam HUD when open) so chrome geometry stays 100% invariant.
    if let Some(toast) = view
        .status_toast
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        draw_floating_status_toast(dl, rect, toast, view.jam_hud.is_some(), &metrics, theme);
    }
}

fn draw_floating_status_toast(
    dl: &mut DisplayList,
    bottom_bar: Rect,
    toast: &str,
    jam_open: bool,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let vp = dl.viewport;
    if vp.is_empty() {
        return;
    }
    let font_sz = metrics.font.small;
    let max_w = (vp.w * TOAST_MAX_WIDTH_RATIO)
        .min(TOAST_MAX_W)
        .min((vp.w - 32.0).max(TOAST_MIN_W));
    let content_w = TOAST_PAD_X * 2.0
        + TOAST_RAIL_W
        + CHROME_ICON_GAP
        + TOAST_DOT_SIZE
        + CHROME_ICON_GAP
        + metrics.text_width(toast, font_sz)
        + CHROME_TEXT_SLACK_PX;
    let toast_w = content_w.clamp(TOAST_MIN_W.min(max_w), max_w);
    let jam_lift = if jam_open { JAM_HUD_H } else { 0.0 };
    let toast_y = (bottom_bar.y - jam_lift - TOAST_HEIGHT - TOAST_BOTTOM_MARGIN)
        .max(vp.y + TOP_CHROME_H + TOAST_BOTTOM_MARGIN);
    let toast_rect = Rect::new(
        vp.x + (vp.w - toast_w) * 0.5,
        toast_y,
        toast_w,
        TOAST_HEIGHT,
    );

    dl.with_clip(vp, |dl| {
        // Soft elevation shadow beneath the floating glass toast pill.
        let shadow = Rect::new(
            toast_rect.x - 1.0,
            toast_rect.y + 3.0,
            toast_rect.w + 2.0,
            toast_rect.h + 1.0,
        );
        dl.rounded(shadow, theme.scrim(0.28), TOAST_RADIUS + 1.0);

        dl.quad_full(
            toast_rect,
            QuadStyle {
                color_top: theme.translucent_overlay(0.95),
                color_bottom: theme.surface.elevated.with_alpha(0.96),
                radius: TOAST_RADIUS,
                border_color: theme.subtle_border(theme.accent.focus).with_alpha(0.55),
                border_width: 1.0,
                emissive: 0.0,
                hatch_period: 0.0,
            },
        );
        dl.rounded(
            Rect::new(
                toast_rect.x + 3.0,
                toast_rect.y + TOAST_RAIL_INSET_Y,
                TOAST_RAIL_W,
                (toast_rect.h - TOAST_RAIL_INSET_Y * 2.0).max(4.0),
            ),
            theme.accent.focus,
            TOAST_RAIL_W * 0.5,
        );

        let dot_x = toast_rect.x + TOAST_PAD_X;
        let dot_rect = Rect::new(
            dot_x,
            toast_rect.y + (toast_rect.h - TOAST_DOT_SIZE) * 0.5,
            TOAST_DOT_SIZE,
            TOAST_DOT_SIZE,
        );
        dl.icon(dot_rect, IconId::Dot, theme.accent.focus, 0.0, 0.0);

        let text_x = dot_rect.right() + CHROME_ICON_GAP;
        let text_w = (toast_rect.right() - TOAST_PAD_X - text_x).max(0.0);
        draw_fitted_text(
            dl,
            Rect::new(text_x, toast_rect.y, text_w, toast_rect.h),
            toast,
            font_sz,
            false,
            theme.text.primary,
            TextAlign::Left,
            metrics,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::AudioTelemetry;
    use cadence_app::{App, MemoryHostIo};
    use std::sync::Arc;

    fn sample_workspace_view() -> WorkspaceView {
        let io = Arc::new(MemoryHostIo::new("/virtual"));
        let app = App::with_host_io(io);
        let tel = AudioTelemetry {
            playing: true,
            sample_rate: 48_000,
            master_peak: [0.64, 0.58],
            master_peak_hold: [0.75, 0.70],
            master_waveform: (0..32).map(|i| (i as f32 * 0.25).sin() * 0.5).collect(),
            ..AudioTelemetry::default()
        };
        app.workspace_view(&tel)
    }

    fn hit_rect_for(dl: &DisplayList, target: HitTarget) -> Option<Rect> {
        dl.hits.regions().iter().find_map(|r| match r.shape {
            HitShape::Rect(rect) if r.target == target => Some(rect),
            _ => None,
        })
    }

    #[test]
    fn top_chrome_slots_remain_zero_jitter_across_state_transitions_and_emit_hits() {
        let theme = Theme::cadence_dark();
        let bar = Rect::new(0.0, 0.0, 1440.0, TOP_CHROME_H);

        let mut calm = sample_workspace_view();
        calm.chrome.playing = false;
        calm.chrome.playhead_label = "001.1.1".into();
        calm.chrome.master_peak_db_label = Some("-118.2 dB".into());
        calm.chrome.master_hot = false;
        calm.chrome.master_clipped = false;
        calm.chrome.cpu_load = Some(0.04);
        calm.chrome.vamp_enabled = false;
        calm.chrome.dirty = false;

        let mut dl_calm = DisplayList::new(1440.0, 900.0, 1.0);
        draw_top_chrome_bar(&mut dl_calm, bar, &calm, &theme);

        let mut active = calm.clone();
        active.chrome.playing = true;
        active.chrome.playhead_label = "099.4.4".into();
        active.chrome.master_peak_db_label = Some("+1.4 dB".into());
        active.chrome.master_hot = true;
        active.chrome.master_clipped = true;
        active.chrome.cpu_load = Some(0.96);
        active.chrome.vamp_enabled = true;
        active.chrome.dirty = true;
        active.chrome.mode = WorkspaceMode::Lens;

        let mut dl_active = DisplayList::new(1440.0, 900.0, 1.0);
        draw_top_chrome_bar(&mut dl_active, bar, &active, &theme);

        for target in [
            HitTarget::ChromeControl(CHROME_HIT_MODE),
            HitTarget::ChromeControl(CHROME_HIT_PLAY_STOP),
            HitTarget::ChromeControl(CHROME_HIT_TEMPO),
            HitTarget::ChromeControl(CHROME_HIT_KEY_SCALE),
            HitTarget::ChromeControl(CHROME_HIT_SECTION),
            HitTarget::ChromeControl(CHROME_HIT_VAMP),
            HitTarget::ChromeControl(CHROME_HIT_AUDIO_HEALTH),
            HitTarget::ChromeControl(CHROME_HIT_CLEAR_CLIPS),
            HitTarget::ChromeControl(CHROME_HIT_TITLE),
        ] {
            let r_calm = hit_rect_for(&dl_calm, target)
                .unwrap_or_else(|| panic!("missing calm hit target {target:?}"));
            let r_active = hit_rect_for(&dl_active, target)
                .unwrap_or_else(|| panic!("missing active hit target {target:?}"));
            assert!(
                (r_calm.x - r_active.x).abs() < 0.01 && (r_calm.w - r_active.w).abs() < 0.01,
                "chrome control {target:?} shifted horizontally between calm ({r_calm:?}) and active ({r_active:?})"
            );
            let [cx, cy] = r_active.center();
            assert_eq!(dl_active.hit_test(cx, cy), Some(target));
        }

        assert_eq!(dl_calm.clip_depth(), 1);
        assert_eq!(dl_active.clip_depth(), 1);
    }

    #[test]
    fn bottom_chrome_and_floating_status_toast_render_cleanly_in_both_themes() {
        let mut view = sample_workspace_view();
        view.status_banner = Some("Live Audio Engine Ready".into());
        view.status_toast = Some("Saved project to stage_glass.cadence".into());

        for theme in [Theme::cadence_dark(), Theme::studio_light()] {
            let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
            let bottom = Rect::new(0.0, 900.0 - BOTTOM_CHROME_H, 1440.0, BOTTOM_CHROME_H);
            draw_bottom_hints_bar(&mut dl, bottom, &view, &theme);
            assert_eq!(dl.clip_depth(), 1);
            assert!(!dl.base.quads.is_empty());
            assert!(!dl.base.glyphs.is_empty());
        }
    }
}
