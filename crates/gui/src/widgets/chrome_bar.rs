//! Zero-jitter floating-capsule top workspace chrome (`ChromeBarView`),
//! top-left spatial breadcrumb pill, whisper-quiet centered floating bottom hint pill,
//! and floating transient `status_toast` pill.

use crate::canvas::waveform::draw_oscilloscope_box;
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::icon::IconId;
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::jam_hud::jam_hud_height;
use crate::widgets::primitives::{
    draw_glass_top_sheen, draw_mono_text_ui, draw_pill_ui, fit_mono_text_ui,
    measure_capsule_width_ui, PillStyle,
};
use crate::widgets::studio::{MeterOrientation, StereoMeter};
use cadence_app::view::prelude::{CausalRank, WorkspaceMode};
use cadence_app::view::{ChromeBarView, WorkspaceView};

/// Co-emitted [`HitTarget::ChromeControl`] slot identifiers for top chrome & breadcrumb interactions.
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
pub const CHROME_HIT_ZOOM_FIT: u16 = 11;
pub const CHROME_HIT_ZOOM_1X: u16 = 12;
pub const CHROME_HIT_RIBBON: u16 = 13;
pub const CHROME_HIT_BREADCRUMB: u16 = 14;

/// Named SPOT floating-capsule chrome geometry constants (logical pixels).
const CHROME_EDGE_PAD_X: f32 = 10.0;
const CHROME_ISLAND_INSET_Y: f32 = 7.0;
const CHROME_ISLAND_MIN_H: f32 = 24.0;
const CHROME_ISLAND_MAX_H: f32 = 32.0;
const CHROME_ISLAND_PAD_X: f32 = 7.0;
const CHROME_ISLAND_GAP: f32 = 8.0;
const CHROME_ITEM_GAP: f32 = 4.5;
const CHROME_CLUSTER_GAP: f32 = 5.5;
const CHROME_DIVIDER_GAP: f32 = 7.0;
const CHROME_DIVIDER_AFTER_PAD_X: f32 = 5.5;
const CHROME_DIVIDER_INSET_Y: f32 = 6.0;
const CHROME_PILL_PAD_X: f32 = 5.5;
const CHROME_PILL_INSET_Y: f32 = 6.0;
const CHROME_PILL_MIN_H: f32 = 18.0;
const CHROME_PILL_MAX_H: f32 = 23.0;
const CHROME_ICON_SIZE_RATIO: f32 = 0.50;
const CHROME_ICON_MIN_PX: f32 = 9.0;
const CHROME_ICON_MAX_PX: f32 = 12.0;
const CHROME_ICON_GAP: f32 = 4.5;
const CHROME_MODE_SEG_PAD_X: f32 = 6.0;
const CHROME_MODE_INSET: f32 = 2.0;
const CHROME_ZOOM_SEG_PAD_X: f32 = 5.0;
const CHROME_DIRTY_DOT_SIZE: f32 = 5.5;
const CHROME_DIRTY_DOT_GAP: f32 = 6.0;
const CHROME_MIN_TITLE_W: f32 = 56.0;
const CHROME_MAX_TITLE_W: f32 = 228.0;
const CHROME_MIN_SECTION_W: f32 = 68.0;
const CHROME_MAX_SECTION_W: f32 = 122.0;
const CHROME_KEY_MAX_W: f32 = 98.0;
const CHROME_METER_W: f32 = 70.0;
const CHROME_METER_H: f32 = 13.0;
const CHROME_METER_CHANNEL_GAP: f32 = 2.5;
const CHROME_SCOPE_W: f32 = 52.0;
const CHROME_SCOPE_MIN_H: f32 = 15.0;
const CHROME_SCOPE_MAX_H: f32 = 20.0;
const CHROME_SCOPE_INSET_Y: f32 = 8.0;
const CHROME_SCOPE_STROKE_W: f32 = 1.35;
const CHROME_SCOPE_MIN_SAMPLES: usize = 8;
const CHROME_CPU_WARN_THRESHOLD: f32 = 0.80;
const CHROME_CLIP_SLOT_MIN_W: f32 = 44.0;
const CHROME_DB_SLOT_SLACK_PX: f32 = 4.0;
const CHROME_TEXT_SLACK_PX: f32 = 2.0;
const CHROME_FIT_ZOOM_THRESHOLD: f32 = 0.72;
const CHROME_UNITY_ZOOM_EPS: f32 = 0.04;

/// Top-left breadcrumb pill geometry constants (strictly clears TL Corner Moons & Ribbon).
const BREADCRUMB_TOP_OFFSET_Y: f32 = 3.0;
const BREADCRUMB_BASE_H: f32 = 19.0;
const BREADCRUMB_PAD_X: f32 = 9.0;
const BREADCRUMB_MIN_W: f32 = 84.0;
const BREADCRUMB_MAX_W: f32 = 300.0;
const BREADCRUMB_RIBBON_GAP: f32 = 10.0;

/// Fixed-width monospace measurement templates ensuring zero horizontal jitter as live values tick.
const TEMPLATE_PLAY_STOP: &str = "STOP";
const TEMPLATE_PLAYHEAD: &str = "000.0.0";
const TEMPLATE_BPM_METER: &str = "240.0 BPM · 12/8";
const TEMPLATE_KEY_SCALE: &str = "C#4 Harmonic";
const TEMPLATE_ZOOM: &str = "2.20×";
const TEMPLATE_CPU: &str = "CPU 100%";
const TEMPLATE_AUDIO_HEALTH: &str = "48k · 256";
const TEMPLATE_DB_READOUT: &str = "-118.2 dB";
const TEMPLATE_CLIP_SLOT: &str = "!CLIP";

/// Floating bottom hint pill & transient status toast geometry constants.
const FOOTER_PILL_INSET_Y: f32 = 5.0;
const FOOTER_PILL_MIN_H: f32 = 19.0;
const FOOTER_PILL_MAX_H: f32 = 23.0;
const FOOTER_PILL_PAD_X: f32 = 12.0;
const FOOTER_PILL_MAX_W: f32 = 960.0;
const FOOTER_PILL_SIDE_MARGIN: f32 = 16.0;
const FOOTER_MODE_DOT_SIZE: f32 = 5.0;
const FOOTER_HINT_PAIR_GAP: f32 = 4.0;
const FOOTER_HINT_SEP_GAP: f32 = 6.0;
const FOOTER_BANNER_MAX_RATIO: f32 = 0.34;
const FOOTER_BANNER_MIN_W: f32 = 110.0;
const TOAST_HEIGHT: f32 = 30.0;
const TOAST_BOTTOM_MARGIN: f32 = 10.0;
const TOAST_MAX_WIDTH_RATIO: f32 = 0.56;
const TOAST_MIN_W: f32 = 140.0;
const TOAST_MAX_W: f32 = 620.0;
const TOAST_PAD_X: f32 = 12.0;
const TOAST_RAIL_W: f32 = 2.5;
const TOAST_RAIL_INSET_Y: f32 = 6.0;
const TOAST_DOT_SIZE: f32 = 8.0;
const TOAST_JAM_MAX_H_FRAC: f32 = 0.42;

/// Draw a floating obsidian-glass outer capsule shell with subtle shadow and specular top sheen.
fn draw_floating_capsule(
    dl: &mut DisplayList,
    rect: Rect,
    opacity: f32,
    border_override: Option<Color>,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let radius = rect.h * 0.5;
    let shadow = Rect::new(rect.x - 0.5, rect.y + 2.0, rect.w + 1.0, rect.h + 0.5);
    dl.rounded(shadow, theme.scrim(0.22), radius + 0.5);

    let (glass_top, glass_bot, glass_border) = theme.glass_surface(opacity);
    dl.quad_full(
        rect,
        QuadStyle {
            color_top: glass_top,
            color_bottom: glass_bot,
            radius,
            border_color: border_override.unwrap_or(glass_border),
            border_width: 1.0,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );

    let sheen_inset = (radius * 0.72).max(8.0);
    draw_glass_top_sheen(dl, rect, sheen_inset, theme.starfield.glass_highlight);
}

#[inline]
fn draw_island_divider(dl: &mut DisplayList, x: f32, island: Rect, theme: &Theme) {
    let h = (island.h - CHROME_DIVIDER_INSET_Y * 2.0).max(4.0);
    dl.fill(
        Rect::new(x, island.y + CHROME_DIVIDER_INSET_Y, 1.0, h),
        theme.border.subtle.mix(theme.border.hairline, 0.55),
    );
}

#[inline]
fn subtle_capsule_style(font_size: f32, pill_h: f32, theme: &Theme) -> PillStyle {
    let mut st = PillStyle::subtle(theme);
    st.fill = theme.surface.recessed.with_alpha(0.76);
    st.border = theme.border.subtle.mix(theme.border.hairline, 0.45);
    st.radius = (pill_h * 0.5).min(10.0);
    st.font_size = font_size;
    st.pad_x = CHROME_PILL_PAD_X;
    st
}

#[inline]
fn accent_capsule_style(
    accent: Color,
    active: bool,
    font_size: f32,
    pill_h: f32,
    theme: &Theme,
) -> PillStyle {
    let (fill, border, text_color) = theme.pill_colors(accent, active);
    PillStyle {
        fill,
        border: border.with_alpha(if active { 0.85 } else { 0.50 }),
        text_color,
        font_size,
        bold: true,
        radius: (pill_h * 0.5).min(10.0),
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
    let icon_sz = (rect.h * CHROME_ICON_SIZE_RATIO)
        .clamp(CHROME_ICON_MIN_PX, CHROME_ICON_MAX_PX * metrics.ui_scale);
    let text_w = metrics.text_width(label, style.font_size);
    let content_w = icon_sz + CHROME_ICON_GAP + text_w;
    let start_x = (rect.x + (rect.w - content_w) * 0.5).max(rect.x + style.pad_x * 0.55);
    let icon_rect = Rect::new(start_x, rect.y + (rect.h - icon_sz) * 0.5, icon_sz, icon_sz);
    dl.icon(icon_rect, icon, icon_color, 0.0, 0.0);

    let text_x = icon_rect.right() + CHROME_ICON_GAP;
    let avail_text_w = (rect.right() - style.pad_x * 0.45 - text_x).max(0.0);
    draw_mono_text_ui(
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

#[inline]
fn measure_mode_segmented_w(font_sz: f32, metrics: &UiMetrics) -> (f32, f32, f32) {
    let map_w = (metrics.text_width(WorkspaceMode::Map.label(), font_sz)
        + CHROME_MODE_SEG_PAD_X * 2.0)
        .ceil();
    let lens_w = (metrics.text_width(WorkspaceMode::Lens.label(), font_sz)
        + CHROME_MODE_SEG_PAD_X * 2.0)
        .ceil();
    let total_w = map_w + lens_w + CHROME_MODE_INSET * 2.0;
    (map_w, lens_w, total_w)
}

/// Draw the fixed-width two-segment `Map | Lens` mode indicator capsule.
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
    let (map_w, lens_w, total_w) = measure_mode_segmented_w(font_sz, metrics);
    let outer = Rect::new(x, y, total_w, h);
    let outer_r = h * 0.5;

    dl.panel(
        outer,
        theme.surface.recessed.with_alpha(0.82),
        theme.border.subtle.mix(theme.border.hairline, 0.55),
        outer_r,
        1.0,
        0.0,
    );

    let seg_y = y + CHROME_MODE_INSET;
    let seg_h = (h - CHROME_MODE_INSET * 2.0).max(8.0);
    let seg_r = seg_h * 0.5;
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
            dl.panel(seg_rect, fill, border.with_alpha(0.75), seg_r, 1.0, 0.0);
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

#[inline]
fn measure_zoom_cluster_w(font_sz: f32, metrics: &UiMetrics) -> (f32, f32, f32, f32) {
    let fit_w = (metrics.text_width("0 Fit", font_sz) + CHROME_ZOOM_SEG_PAD_X * 2.0).ceil();
    let one_w = (metrics.text_width("1 1×", font_sz) + CHROME_ZOOM_SEG_PAD_X * 2.0).ceil();
    let val_w = (metrics.text_width(TEMPLATE_ZOOM, font_sz) + CHROME_ZOOM_SEG_PAD_X * 2.0).ceil();
    let total_w = fit_w + one_w + val_w + CHROME_MODE_INSET * 2.0;
    (fit_w, one_w, val_w, total_w)
}

/// Draw the fixed-width `0 Fit | 1 1× | 1.00×` zoom capsule inside the Center Island.
fn draw_zoom_cluster_pill(
    dl: &mut DisplayList,
    x: f32,
    y: f32,
    h: f32,
    cam_zoom: f32,
    metrics: &UiMetrics,
    theme: &Theme,
) -> Rect {
    let font_sz = metrics.font.caption;
    let (fit_w, one_w, val_w, total_w) = measure_zoom_cluster_w(font_sz, metrics);
    let outer = Rect::new(x, y, total_w, h);
    let outer_r = h * 0.5;
    let seg_y = y + CHROME_MODE_INSET;
    let seg_h = (h - CHROME_MODE_INSET * 2.0).max(8.0);
    let seg_r = seg_h * 0.5;

    dl.panel(
        outer,
        theme.surface.recessed.with_alpha(0.76),
        theme.border.subtle.mix(theme.border.hairline, 0.50),
        outer_r,
        1.0,
        0.0,
    );

    let is_fit = cam_zoom < CHROME_FIT_ZOOM_THRESHOLD;
    let is_one = (cam_zoom - 1.0).abs() <= CHROME_UNITY_ZOOM_EPS;

    let fit_rect = Rect::new(x + CHROME_MODE_INSET, seg_y, fit_w, seg_h);
    let one_rect = Rect::new(fit_rect.right(), seg_y, one_w, seg_h);
    let val_rect = Rect::new(one_rect.right(), seg_y, val_w, seg_h);

    for (seg_rect, label, active, hit_id) in [
        (fit_rect, "0 Fit", is_fit, CHROME_HIT_ZOOM_FIT),
        (one_rect, "1 1×", is_one, CHROME_HIT_ZOOM_1X),
    ] {
        if active {
            let (fill, border, _) = theme.pill_colors(theme.accent.focus, false);
            dl.panel(seg_rect, fill, border.with_alpha(0.65), seg_r, 1.0, 0.0);
        }
        dl.text(
            seg_rect,
            label,
            font_sz,
            active,
            if active {
                theme.text.primary
            } else {
                theme.text.muted
            },
            TextAlign::Center,
        );
        dl.push_hit(HitTarget::ChromeControl(hit_id), HitShape::Rect(seg_rect));
    }

    let zoom_lbl = format!("{:.2}×", cam_zoom.clamp(0.10, 9.99));
    dl.text(
        val_rect,
        &zoom_lbl,
        font_sz,
        true,
        theme.accent.focus,
        TextAlign::Center,
    );
    outer
}

/// Render the zero-jitter 3-island floating glass top chrome bar resting cleanly over the sky:
/// - **Left Island:** Play/Stop + `002.2.3` + `BPM · Meter` + `Key/Scale` + `Title` + dirty dot
/// - **Center Island:** `Map | Lens` + `0 Fit | 1 1× | zoom` + `§ Section` + `Vamp` + `Ribbon`
/// - **Right Island:** `48k · 256` / `!XRUN` + `CPU` + Mini Scope + StereoMeter + `-2.4 dB` + `!CLIP`
pub fn draw_top_chrome_bar(
    dl: &mut DisplayList,
    rect: Rect,
    view: &WorkspaceView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    let font_small = metrics.font.small;
    let font_caption = metrics.font.caption;

    dl.with_clip(rect, |dl| {
        let chrome: &ChromeBarView = &view.chrome;
        let scale = metrics.ui_scale;
        let island_max_h = (CHROME_ISLAND_MAX_H * scale).round();
        let pill_max_h = (CHROME_PILL_MAX_H * scale).round();
        let icon_max_px = (CHROME_ICON_MAX_PX * scale).round();
        let max_title_w = (CHROME_MAX_TITLE_W * scale).round();
        let max_section_w = (CHROME_MAX_SECTION_W * scale).round();
        let key_max_w = (CHROME_KEY_MAX_W * scale).round();
        let island_h = (rect.h - CHROME_ISLAND_INSET_Y).clamp(CHROME_ISLAND_MIN_H, island_max_h);
        let island_y = rect.y + (rect.h - island_h) * 0.5;
        let pill_h = (island_h - CHROME_PILL_INSET_Y).clamp(CHROME_PILL_MIN_H, pill_max_h);
        let pill_y = island_y + (island_h - pill_h) * 0.5;
        let icon_sz = (pill_h * CHROME_ICON_SIZE_RATIO).clamp(CHROME_ICON_MIN_PX, icon_max_px);

        // ------------------------------------------------------------------
        // Pre-measure deterministic fixed-template widths for all 3 islands
        // so live ticking values NEVER shift any island or hit rect.
        // ------------------------------------------------------------------
        let avail_total_w = (rect.w - CHROME_EDGE_PAD_X * 2.0).max(0.0);

        // Left Island fixed slot measurements.
        let play_w = (measure_capsule_width_ui(
            TEMPLATE_PLAY_STOP,
            font_caption,
            CHROME_PILL_PAD_X,
            metrics,
        ) + icon_sz
            + CHROME_ICON_GAP)
            .ceil();
        let rec_w = if chrome.record_armed {
            (measure_capsule_width_ui("REC", font_caption, CHROME_PILL_PAD_X, metrics)
                + icon_sz
                + CHROME_ICON_GAP)
                .ceil()
        } else {
            0.0
        };
        let ph_w =
            measure_capsule_width_ui(TEMPLATE_PLAYHEAD, font_caption, CHROME_PILL_PAD_X, metrics);
        let tempo_lbl = format!(
            "{:.1} BPM · {}/{}",
            chrome.bpm, chrome.meter.numerator, chrome.meter.denominator
        );
        let tempo_w =
            measure_capsule_width_ui(TEMPLATE_BPM_METER, font_caption, CHROME_PILL_PAD_X, metrics)
                .max(measure_capsule_width_ui(
                    &tempo_lbl,
                    font_caption,
                    CHROME_PILL_PAD_X,
                    metrics,
                ));
        let key_w = if chrome.key_scale_label.is_empty() {
            0.0
        } else {
            measure_capsule_width_ui(TEMPLATE_KEY_SCALE, font_caption, CHROME_PILL_PAD_X, metrics)
                .max(measure_capsule_width_ui(
                    &chrome.key_scale_label,
                    font_caption,
                    CHROME_PILL_PAD_X,
                    metrics,
                ))
                .min(key_max_w)
        };
        let dot_reserve = CHROME_DIRTY_DOT_GAP + CHROME_DIRTY_DOT_SIZE + 2.0;
        let raw_title_w = (metrics.text_width(&chrome.title, font_small)
            + CHROME_TEXT_SLACK_PX
            + dot_reserve
            + 2.0)
            .ceil()
            .clamp(CHROME_MIN_TITLE_W, max_title_w);

        // Center Island fixed slot measurements.
        let (_, _, mode_w) = measure_mode_segmented_w(font_caption, metrics);
        let (_, _, _, zoom_w) = measure_zoom_cluster_w(font_caption, metrics);
        let sec_lbl = format!(
            "§ {} · {}",
            chrome.active_section_name, chrome.active_pass_label
        );
        let full_sec_w =
            measure_capsule_width_ui(&sec_lbl, font_caption, CHROME_PILL_PAD_X, metrics)
                .clamp(CHROME_MIN_SECTION_W, max_section_w);
        let vamp_w = (measure_capsule_width_ui("VAMP", font_caption, CHROME_PILL_PAD_X, metrics)
            + icon_sz
            + CHROME_ICON_GAP)
            .ceil();
        let ribbon_w = measure_capsule_width_ui("Ribbon", font_caption, CHROME_PILL_PAD_X, metrics);
        let follow_w = if chrome.follow_enabled {
            measure_capsule_width_ui("FOLLOW", font_caption, CHROME_PILL_PAD_X, metrics)
        } else {
            0.0
        };

        // Right Island fixed slot measurements.
        let audio_text = if chrome.audio_pill.is_empty() {
            TEMPLATE_AUDIO_HEALTH
        } else {
            chrome.audio_pill.as_str()
        };
        let min_audio_w = measure_capsule_width_ui(
            TEMPLATE_AUDIO_HEALTH,
            font_caption,
            CHROME_PILL_PAD_X,
            metrics,
        );
        let audio_w = if chrome.xrun_warning {
            (measure_capsule_width_ui(audio_text, font_caption, CHROME_PILL_PAD_X, metrics)
                + icon_sz
                + CHROME_ICON_GAP)
                .max(min_audio_w)
        } else {
            measure_capsule_width_ui(audio_text, font_caption, CHROME_PILL_PAD_X, metrics)
                .max(min_audio_w)
        };
        let cpu_w = if chrome.cpu_load.is_some() {
            measure_capsule_width_ui(TEMPLATE_CPU, font_caption, CHROME_PILL_PAD_X, metrics)
        } else {
            0.0
        };
        let has_master = chrome.master_peak_norm.is_some();
        let has_scope = has_master && chrome.master_waveform.len() >= CHROME_SCOPE_MIN_SAMPLES;
        let db_w = if has_master {
            (metrics.text_width(TEMPLATE_DB_READOUT, font_caption) + CHROME_DB_SLOT_SLACK_PX).ceil()
        } else {
            0.0
        };
        let clip_w = if has_master {
            measure_capsule_width_ui(TEMPLATE_CLIP_SLOT, font_caption, CHROME_PILL_PAD_X, metrics)
                .max(CHROME_CLIP_SLOT_MIN_W)
        } else {
            0.0
        };

        // Determine deterministic optional-slot visibility for tight viewports (template-based only).
        let mut show_scope = has_scope;
        let mut show_cpu = cpu_w > 0.0;
        let mut show_zoom = true;
        let mut show_ribbon = true;
        let mut show_title = true;
        let mut title_slot_w = raw_title_w;
        let mut sec_slot_w = full_sec_w;
        let mut show_key = key_w > 0.0;

        let calc_widths = |show_scope: bool,
                           show_cpu: bool,
                           show_zoom: bool,
                           show_ribbon: bool,
                           show_title: bool,
                           title_slot_w: f32,
                           sec_slot_w: f32,
                           show_key: bool|
         -> (f32, f32, f32) {
            let mut lw = CHROME_ISLAND_PAD_X * 2.0
                + play_w
                + CHROME_ITEM_GAP
                + ph_w
                + CHROME_ITEM_GAP
                + tempo_w;
            if rec_w > 0.0 {
                lw += CHROME_ITEM_GAP + rec_w;
            }
            if show_key {
                lw += CHROME_ITEM_GAP + key_w;
            }
            if show_title {
                lw += CHROME_ITEM_GAP + CHROME_DIVIDER_AFTER_PAD_X + title_slot_w;
            }

            let mut cw = CHROME_ISLAND_PAD_X * 2.0
                + mode_w
                + CHROME_ITEM_GAP
                + sec_slot_w
                + CHROME_ITEM_GAP
                + vamp_w;
            if show_zoom {
                cw += CHROME_ITEM_GAP + zoom_w;
            }
            if show_ribbon {
                cw += CHROME_ITEM_GAP + ribbon_w;
            }
            if follow_w > 0.0 {
                cw += CHROME_ITEM_GAP + follow_w;
            }

            let mut rw = CHROME_ISLAND_PAD_X * 2.0 + audio_w;
            if show_cpu {
                rw += CHROME_ITEM_GAP + cpu_w;
            }
            if show_scope {
                rw += CHROME_CLUSTER_GAP + CHROME_SCOPE_W;
            }
            if has_master {
                rw += CHROME_CLUSTER_GAP
                    + CHROME_METER_W
                    + CHROME_ITEM_GAP
                    + db_w
                    + CHROME_ITEM_GAP
                    + clip_w;
            }
            (lw, cw, rw)
        };

        let mut widths = calc_widths(
            show_scope,
            show_cpu,
            show_zoom,
            show_ribbon,
            show_title,
            title_slot_w,
            sec_slot_w,
            show_key,
        );
        let needs_trim =
            |(lw, cw, rw): (f32, f32, f32)| lw + cw + rw + CHROME_ISLAND_GAP * 2.0 > avail_total_w;

        if needs_trim(widths) && show_scope {
            show_scope = false;
            widths = calc_widths(
                show_scope,
                show_cpu,
                show_zoom,
                show_ribbon,
                show_title,
                title_slot_w,
                sec_slot_w,
                show_key,
            );
        }
        if needs_trim(widths) && show_title && title_slot_w > CHROME_MIN_TITLE_W {
            let excess = widths.0 + widths.1 + widths.2 + CHROME_ISLAND_GAP * 2.0 - avail_total_w;
            title_slot_w = (title_slot_w - excess).max(CHROME_MIN_TITLE_W);
            widths = calc_widths(
                show_scope,
                show_cpu,
                show_zoom,
                show_ribbon,
                show_title,
                title_slot_w,
                sec_slot_w,
                show_key,
            );
        }
        if needs_trim(widths) && sec_slot_w > CHROME_MIN_SECTION_W {
            let excess = widths.0 + widths.1 + widths.2 + CHROME_ISLAND_GAP * 2.0 - avail_total_w;
            sec_slot_w = (sec_slot_w - excess).max(CHROME_MIN_SECTION_W);
            widths = calc_widths(
                show_scope,
                show_cpu,
                show_zoom,
                show_ribbon,
                show_title,
                title_slot_w,
                sec_slot_w,
                show_key,
            );
        }
        if needs_trim(widths) && show_ribbon {
            show_ribbon = false;
            widths = calc_widths(
                show_scope,
                show_cpu,
                show_zoom,
                show_ribbon,
                show_title,
                title_slot_w,
                sec_slot_w,
                show_key,
            );
        }
        if needs_trim(widths) && show_cpu {
            show_cpu = false;
            widths = calc_widths(
                show_scope,
                show_cpu,
                show_zoom,
                show_ribbon,
                show_title,
                title_slot_w,
                sec_slot_w,
                show_key,
            );
        }
        if needs_trim(widths) && show_zoom {
            show_zoom = false;
            widths = calc_widths(
                show_scope,
                show_cpu,
                show_zoom,
                show_ribbon,
                show_title,
                title_slot_w,
                sec_slot_w,
                show_key,
            );
        }
        if needs_trim(widths) && show_title {
            show_title = false;
            widths = calc_widths(
                show_scope,
                show_cpu,
                show_zoom,
                show_ribbon,
                show_title,
                title_slot_w,
                sec_slot_w,
                show_key,
            );
        }
        if needs_trim(widths) && show_key {
            show_key = false;
            widths = calc_widths(
                show_scope,
                show_cpu,
                show_zoom,
                show_ribbon,
                show_title,
                title_slot_w,
                sec_slot_w,
                show_key,
            );
        }

        let (left_w, center_w, right_w) = widths;
        let left_island = Rect::new(rect.x + CHROME_EDGE_PAD_X, island_y, left_w, island_h);
        let right_island = Rect::new(
            (rect.right() - CHROME_EDGE_PAD_X - right_w)
                .max(left_island.right() + CHROME_ISLAND_GAP),
            island_y,
            right_w,
            island_h,
        );
        let center_min_x = left_island.right() + CHROME_ISLAND_GAP;
        let center_max_x = (right_island.x - CHROME_ISLAND_GAP - center_w).max(center_min_x);
        let center_x = (rect.x + (rect.w - center_w) * 0.5).clamp(center_min_x, center_max_x);
        let center_island = Rect::new(
            center_x,
            island_y,
            center_w.min((right_island.x - CHROME_ISLAND_GAP - center_x).max(0.0)),
            island_h,
        );

        // ==================================================================
        // ISLAND 1 (LEFT): Transport, Playhead, Tempo/Meter, Key/Scale, Title
        // ==================================================================
        draw_floating_capsule(dl, left_island, 0.94, None, theme);
        let mut lx = left_island.x + CHROME_ISLAND_PAD_X;

        // 1a. Play/Stop capsule with vector `IconId::{Play, Stop}`.
        let play_rect = Rect::new(lx, pill_y, play_w, pill_h);
        let (play_icon, play_lbl, play_style) = if chrome.playing {
            let mut st =
                PillStyle::solid_accent(theme.accent.playhead, theme.glow.playhead * 0.35, theme);
            st.font_size = font_caption;
            st.radius = (pill_h * 0.5).min(10.0);
            st.pad_x = CHROME_PILL_PAD_X;
            (IconId::Play, "PLAY", st)
        } else {
            (
                IconId::Stop,
                "STOP",
                subtle_capsule_style(font_caption, pill_h, theme),
            )
        };
        draw_icon_capsule(
            dl,
            play_rect,
            play_icon,
            play_lbl,
            play_style,
            play_style.text_color,
            metrics,
        );
        dl.push_hit(
            HitTarget::ChromeControl(CHROME_HIT_PLAY_STOP),
            HitShape::Rect(play_rect),
        );
        lx = play_rect.right() + CHROME_ITEM_GAP;

        // 1b. Optional `REC` pill when record-armed.
        if chrome.record_armed && rec_w > 0.0 {
            let mut rec_st =
                PillStyle::solid_accent(theme.accent.alert, theme.glow.clip * 0.45, theme);
            rec_st.font_size = font_caption;
            rec_st.radius = (pill_h * 0.5).min(10.0);
            rec_st.pad_x = CHROME_PILL_PAD_X;
            let rec_rect = Rect::new(lx, pill_y, rec_w, pill_h);
            draw_icon_capsule(
                dl,
                rec_rect,
                IconId::Dot,
                "REC",
                rec_st,
                rec_st.text_color,
                metrics,
            );
            lx = rec_rect.right() + CHROME_ITEM_GAP;
        }

        // 1c. Fixed-width `001.1.1` playhead readout.
        let ph_text = if chrome.playhead_label.is_empty() {
            "001.1.1"
        } else {
            chrome.playhead_label.as_str()
        };
        let mut ph_st = subtle_capsule_style(font_caption, pill_h, theme);
        ph_st.bold = true;
        ph_st.text_color = if chrome.playing {
            theme.accent.playhead
        } else {
            theme.text.primary
        };
        draw_pill_ui(
            dl,
            Rect::new(lx, pill_y, ph_w, pill_h),
            ph_text,
            ph_st,
            metrics,
        );
        lx += ph_w + CHROME_ITEM_GAP;

        // 1d. Fixed-width `BPM · Meter` readout.
        let tempo_rect = Rect::new(lx, pill_y, tempo_w, pill_h);
        draw_pill_ui(
            dl,
            tempo_rect,
            &tempo_lbl,
            subtle_capsule_style(font_caption, pill_h, theme),
            metrics,
        );
        dl.push_hit(
            HitTarget::ChromeControl(CHROME_HIT_TEMPO),
            HitShape::Rect(tempo_rect),
        );
        lx = tempo_rect.right() + CHROME_ITEM_GAP;

        // 1e. `Key/Scale` pill.
        if show_key {
            let key_rect = Rect::new(lx, pill_y, key_w, pill_h);
            draw_pill_ui(
                dl,
                key_rect,
                &chrome.key_scale_label,
                accent_capsule_style(theme.badges.conductor, false, font_caption, pill_h, theme),
                metrics,
            );
            dl.push_hit(
                HitTarget::ChromeControl(CHROME_HIT_KEY_SCALE),
                HitShape::Rect(key_rect),
            );
            lx = key_rect.right() + CHROME_ITEM_GAP;
        }

        // 1f. Divider + Project `Title` + reserved dirty-dot slot.
        if show_title {
            draw_island_divider(dl, lx, left_island, theme);
            lx += CHROME_DIVIDER_AFTER_PAD_X;
            let title_right = left_island.right() - CHROME_ISLAND_PAD_X;
            let max_title_text_w = (title_right - lx - dot_reserve).max(0.0);
            let fitted_title =
                fit_mono_text_ui(&chrome.title, max_title_text_w, font_small, metrics);
            let measured_title_w = metrics
                .text_width(&fitted_title, font_small)
                .min(max_title_text_w);
            let title_hit_w = (measured_title_w + dot_reserve).min((title_right - lx).max(0.0));
            if !fitted_title.is_empty() {
                dl.text(
                    Rect::new(lx, pill_y, max_title_text_w, pill_h),
                    &fitted_title,
                    font_small,
                    true,
                    theme.text.primary,
                    TextAlign::Left,
                );
            }
            if chrome.dirty {
                let dot_x = lx + measured_title_w + CHROME_DIRTY_DOT_GAP;
                let dot_y = left_island.y + (left_island.h - CHROME_DIRTY_DOT_SIZE) * 0.5;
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

        // ==================================================================
        // ISLAND 2 (CENTER): Map|Lens, Zoom, Section, Vamp, Ribbon
        // ==================================================================
        if center_island.w >= mode_w + CHROME_ISLAND_PAD_X * 2.0 {
            draw_floating_capsule(dl, center_island, 0.94, None, theme);
            let mut cx = center_island.x + CHROME_ISLAND_PAD_X;
            let center_right = center_island.right() - CHROME_ISLAND_PAD_X;

            // 2a. `Map | Lens` segmented capsule.
            let mode_rect =
                draw_mode_segmented_pill(dl, cx, pill_y, pill_h, chrome.mode, metrics, theme);
            cx = mode_rect.right() + CHROME_ITEM_GAP;

            // 2b. `0 Fit | 1 1× | zoom` cluster.
            if show_zoom && cx + zoom_w <= center_right + 0.5 {
                let zoom_rect = draw_zoom_cluster_pill(
                    dl,
                    cx,
                    pill_y,
                    pill_h,
                    view.starfield.cam_zoom,
                    metrics,
                    theme,
                );
                cx = zoom_rect.right() + CHROME_ITEM_GAP;
            }

            // 2c. `§ Section · Pass` pill.
            if cx + sec_slot_w <= center_right + 0.5 {
                let sec_rect = Rect::new(cx, pill_y, sec_slot_w, pill_h);
                let sec_st = accent_capsule_style(
                    theme.badges.target_section,
                    false,
                    font_caption,
                    pill_h,
                    theme,
                );
                draw_pill_ui(dl, sec_rect, &sec_lbl, sec_st, metrics);
                dl.push_hit(
                    HitTarget::ChromeControl(CHROME_HIT_SECTION),
                    HitShape::Rect(sec_rect),
                );
                cx = sec_rect.right() + CHROME_ITEM_GAP;
            }

            // 2d. `Vamp` toggle chip.
            if cx + vamp_w <= center_right + 0.5 {
                let vamp_rect = Rect::new(cx, pill_y, vamp_w, pill_h);
                let vamp_st = if chrome.vamp_enabled {
                    accent_capsule_style(
                        theme.accent.warning_key,
                        true,
                        font_caption,
                        pill_h,
                        theme,
                    )
                } else {
                    let mut quiet = subtle_capsule_style(font_caption, pill_h, theme);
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
                    metrics,
                );
                dl.push_hit(
                    HitTarget::ChromeControl(CHROME_HIT_VAMP),
                    HitShape::Rect(vamp_rect),
                );
                cx = vamp_rect.right() + CHROME_ITEM_GAP;
            }

            // 2e. `Ribbon` visibility toggle chip.
            if show_ribbon && cx + ribbon_w <= center_right + 0.5 {
                let rib_rect = Rect::new(cx, pill_y, ribbon_w, pill_h);
                let rib_st = if view.arrangement_ribbon.visible {
                    accent_capsule_style(theme.accent.focus, false, font_caption, pill_h, theme)
                } else {
                    let mut quiet = subtle_capsule_style(font_caption, pill_h, theme);
                    quiet.text_color = theme.text.muted;
                    quiet
                };
                draw_pill_ui(dl, rib_rect, "Ribbon", rib_st, metrics);
                dl.push_hit(
                    HitTarget::ChromeControl(CHROME_HIT_RIBBON),
                    HitShape::Rect(rib_rect),
                );
                cx = rib_rect.right() + CHROME_ITEM_GAP;
            }

            // 2f. Optional `FOLLOW` pill.
            if chrome.follow_enabled && follow_w > 0.0 && cx + follow_w <= center_right + 0.5 {
                let follow_rect = Rect::new(cx, pill_y, follow_w, pill_h);
                let follow_st =
                    accent_capsule_style(theme.accent.focus, false, font_caption, pill_h, theme);
                draw_pill_ui(dl, follow_rect, "FOLLOW", follow_st, metrics);
                dl.push_hit(
                    HitTarget::ChromeControl(CHROME_HIT_FOLLOW),
                    HitShape::Rect(follow_rect),
                );
            }
        }

        // ==================================================================
        // ISLAND 3 (RIGHT): Audio Health, CPU, Scope, StereoMeter, dB, !CLIP
        // ==================================================================
        draw_floating_capsule(dl, right_island, 0.94, None, theme);
        let mut rx = right_island.x + CHROME_ISLAND_PAD_X;

        // 3a. Audio health pill (`48k · 256` / `!XRUN`).
        let audio_rect = Rect::new(rx, pill_y, audio_w, pill_h);
        if chrome.xrun_warning {
            let mut st = PillStyle::solid_accent(theme.accent.alert, theme.glow.clip * 0.45, theme);
            st.font_size = font_caption;
            st.radius = (pill_h * 0.5).min(10.0);
            st.pad_x = CHROME_PILL_PAD_X;
            draw_icon_capsule(
                dl,
                audio_rect,
                IconId::Warning,
                audio_text,
                st,
                st.text_color,
                metrics,
            );
        } else {
            draw_pill_ui(
                dl,
                audio_rect,
                audio_text,
                subtle_capsule_style(font_caption, pill_h, theme),
                metrics,
            );
        }
        dl.push_hit(
            HitTarget::ChromeControl(CHROME_HIT_AUDIO_HEALTH),
            HitShape::Rect(audio_rect),
        );
        rx = audio_rect.right() + CHROME_ITEM_GAP;

        // 3b. Optional fixed-width `CPU 100%` pill.
        if show_cpu {
            if let Some(cpu) = chrome.cpu_load {
                let pct = (cpu * 100.0).round().clamp(0.0, 999.0) as u32;
                let cpu_lbl = format!("CPU {pct:>3}%");
                let cpu_st = if cpu > CHROME_CPU_WARN_THRESHOLD {
                    accent_capsule_style(theme.accent.alert, true, font_caption, pill_h, theme)
                } else {
                    subtle_capsule_style(font_caption, pill_h, theme)
                };
                draw_pill_ui(
                    dl,
                    Rect::new(rx, pill_y, cpu_w, pill_h),
                    &cpu_lbl,
                    cpu_st,
                    metrics,
                );
                rx += cpu_w + CHROME_CLUSTER_GAP;
            }
        } else {
            rx += CHROME_CLUSTER_GAP - CHROME_ITEM_GAP;
        }

        // 3c. Optional Mini Scope + StereoMeter + fixed-width dB + reserved `!CLIP` latch.
        if let Some([norm_l, norm_r]) = chrome.master_peak_norm {
            if show_scope {
                let scope_h = (island_h - CHROME_SCOPE_INSET_Y)
                    .clamp(CHROME_SCOPE_MIN_H, (CHROME_SCOPE_MAX_H * scale).round());
                let scope_col = if chrome.audition_node.is_some() {
                    theme.accent.audition
                } else {
                    theme.accent.playhead
                };
                draw_oscilloscope_box(
                    dl,
                    Rect::new(
                        rx,
                        island_y + (island_h - scope_h) * 0.5,
                        CHROME_SCOPE_W,
                        scope_h,
                    ),
                    &chrome.master_waveform,
                    CHROME_SCOPE_STROKE_W,
                    scope_col,
                    theme,
                );
                rx += CHROME_SCOPE_W + CHROME_CLUSTER_GAP;
            }

            let meter_h = (CHROME_METER_H * scale)
                .round()
                .min(island_h - 6.0)
                .max(CHROME_METER_H);
            let meter_y = island_y + (island_h - meter_h) * 0.5;
            StereoMeter::new([norm_l, norm_r], [norm_l, norm_r])
                .hot(chrome.master_hot)
                .clipped(chrome.master_clipped)
                .orientation(MeterOrientation::Horizontal)
                .channel_gap(CHROME_METER_CHANNEL_GAP)
                .draw(dl, Rect::new(rx, meter_y, CHROME_METER_W, meter_h), theme);
            rx += CHROME_METER_W + CHROME_ITEM_GAP;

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
            draw_mono_text_ui(
                dl,
                Rect::new(rx, pill_y, db_w, pill_h),
                db_str,
                font_caption,
                chrome.master_clipped || chrome.master_hot,
                db_col,
                TextAlign::Right,
                metrics,
            );
            rx += db_w + CHROME_ITEM_GAP;

            let clip_rect = Rect::new(rx, pill_y, clip_w, pill_h);
            let (clip_lbl, mut clip_st) = if chrome.master_clipped {
                (
                    "!CLIP",
                    PillStyle::solid_accent(theme.meter.clip, theme.glow.clip * 0.50, theme),
                )
            } else if chrome.master_hot {
                (
                    "HOT",
                    accent_capsule_style(theme.meter.hot, true, font_caption, pill_h, theme),
                )
            } else {
                let mut quiet = subtle_capsule_style(font_caption, pill_h, theme);
                quiet.fill = theme.surface.recessed.with_alpha(0.55);
                quiet.text_color = theme.dimmed(theme.text.muted, 0.55);
                ("CLIP", quiet)
            };
            clip_st.font_size = font_caption;
            clip_st.radius = (pill_h * 0.5).min(10.0);
            draw_pill_ui(dl, clip_rect, clip_lbl, clip_st, metrics);
            dl.push_hit(
                HitTarget::ChromeControl(CHROME_HIT_CLEAR_CLIPS),
                HitShape::Rect(clip_rect),
            );
        }

        // ------------------------------------------------------------------
        // Transient badges floating cleanly in the gap left of Right Island
        // (never shifts Left, Center, or Right island coordinates).
        // ------------------------------------------------------------------
        let mut badge_right = right_island.x - CHROME_ISLAND_GAP * 0.6;
        let badge_min_x = center_island.right() + CHROME_ISLAND_GAP * 0.6;
        let mut push_floating_badge = |label: &str, style: PillStyle| {
            let w = measure_capsule_width_ui(label, style.font_size, style.pad_x, metrics);
            if badge_right - w >= badge_min_x {
                badge_right -= w;
                draw_pill_ui(
                    dl,
                    Rect::new(badge_right, pill_y, w, pill_h),
                    label,
                    style,
                    metrics,
                );
                badge_right -= CHROME_ITEM_GAP;
            }
        };
        if let Some(learn) = &chrome.midi_learn_badge {
            push_floating_badge(
                learn,
                accent_capsule_style(theme.accent.modulation, true, font_caption, pill_h, theme),
            );
        }
        if chrome.any_solo {
            let mut st = PillStyle::solid_accent(theme.accent.warning_key, 0.0, theme);
            st.font_size = font_caption;
            st.radius = (pill_h * 0.5).min(10.0);
            push_floating_badge("SOLO", st);
        }
        if chrome.audition_node.is_some() {
            push_floating_badge(
                "AUDITION",
                accent_capsule_style(theme.accent.audition, true, font_caption, pill_h, theme),
            );
        }
        if let Some(yank) = &chrome.yank_register {
            let lbl = format!("YANK · {yank}");
            push_floating_badge(
                &lbl,
                accent_capsule_style(
                    theme.badges.inline_chain,
                    false,
                    font_caption,
                    pill_h,
                    theme,
                ),
            );
        }
        if let Some(cord) = &chrome.cord_register {
            let lbl = format!("CORD · {cord}");
            push_floating_badge(
                &lbl,
                accent_capsule_style(theme.accent.edit, false, font_caption, pill_h, theme),
            );
        }
    });
}

/// Render the subtle floating top-left spatial breadcrumb pill (`← 1.00× › Rig › Active Hero`)
/// cleanly below the Left Island, strictly clearing TL Corner Moons and the Arrangement Ribbon.
pub fn draw_breadcrumb_pill(
    dl: &mut DisplayList,
    workspace: Rect,
    ribbon_rect: Rect,
    view: &WorkspaceView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    if workspace.is_empty() {
        return;
    }
    let scale = metrics.ui_scale;
    let h = (BREADCRUMB_BASE_H * scale).round();
    let x = workspace.x + CHROME_EDGE_PAD_X;
    let y = workspace.y + BREADCRUMB_TOP_OFFSET_Y;

    let mut max_w = (workspace.w * 0.28).min((BREADCRUMB_MAX_W * scale).round());
    if !ribbon_rect.is_empty() && ribbon_rect.y < y + h + 6.0 {
        max_w = max_w.min((ribbon_rect.x - x - BREADCRUMB_RIBBON_GAP).max(0.0));
    }
    if max_w < BREADCRUMB_MIN_W {
        return;
    }

    let font_sz = metrics.font.micro;
    let zoom_str = format!("{:.2}×", view.starfield.cam_zoom.clamp(0.10, 9.99));

    let focused_node = view
        .starfield
        .nodes
        .iter()
        .find(|n| n.is_hero || n.is_focused)
        .or_else(|| view.starfield.nodes.first());

    let short_rank = |rank: CausalRank| -> &'static str {
        match rank {
            CausalRank::Material => "Material",
            CausalRank::Voices => "Voices",
            CausalRank::Processing => "FX",
            CausalRank::Buses => "Mix",
            CausalRank::Score => "Score",
        }
    };

    let (lead, mid, tail, lead_col) = if view.mode == WorkspaceMode::Lens {
        if let Some(lens) = &view.lens {
            let region = focused_node.map(|n| short_rank(n.rank)).unwrap_or("Lens");
            (
                format!("← Map {zoom_str}"),
                region.to_string(),
                lens.title.clone(),
                theme.accent.focus,
            )
        } else {
            (
                format!("← Map {zoom_str}"),
                "Lens".to_string(),
                String::new(),
                theme.accent.focus,
            )
        }
    } else if let Some(node) = focused_node {
        (
            format!("← {zoom_str}"),
            short_rank(node.rank).to_string(),
            node.title.clone(),
            theme.accent.focus,
        )
    } else {
        (
            format!("← {zoom_str}"),
            "Starfield".to_string(),
            view.chrome.title.clone(),
            theme.accent.focus,
        )
    };

    let sep = " › ";
    let full_str = if tail.is_empty() {
        format!("{lead}{sep}{mid}")
    } else {
        format!("{lead}{sep}{mid}{sep}{tail}")
    };
    let pill_w = (metrics.text_width(&full_str, font_sz)
        + BREADCRUMB_PAD_X * 2.0
        + CHROME_TEXT_SLACK_PX
        + 4.0)
        .ceil()
        .clamp(BREADCRUMB_MIN_W, max_w);
    let pill = Rect::new(x, y, pill_w, h);

    dl.with_clip(pill, |dl| {
        draw_floating_capsule(
            dl,
            pill,
            0.84,
            Some(theme.starfield.glass_border.with_alpha(0.32)),
            theme,
        );

        let mut tx = pill.x + BREADCRUMB_PAD_X;
        let max_x = pill.right() - BREADCRUMB_PAD_X;

        let lead_w = metrics
            .text_width(&lead, font_sz)
            .min((max_x - tx).max(0.0));
        if lead_w > 2.0 {
            draw_mono_text_ui(
                dl,
                Rect::new(tx, pill.y, lead_w + CHROME_TEXT_SLACK_PX + 2.0, pill.h),
                &lead,
                font_sz,
                true,
                lead_col,
                TextAlign::Left,
                metrics,
            );
            tx += lead_w;
        }

        let sep_w = metrics.text_width(sep, font_sz);
        if tx + sep_w + 12.0 < max_x {
            dl.text(
                Rect::new(tx, pill.y, sep_w + 1.0, pill.h),
                sep,
                font_sz,
                false,
                theme.dimmed(theme.text.muted, 0.70),
                TextAlign::Left,
            );
            tx += sep_w;

            let mid_w = metrics.text_width(&mid, font_sz).min((max_x - tx).max(0.0));
            draw_mono_text_ui(
                dl,
                Rect::new(tx, pill.y, mid_w + CHROME_TEXT_SLACK_PX + 2.0, pill.h),
                &mid,
                font_sz,
                false,
                theme.text.secondary,
                TextAlign::Left,
                metrics,
            );
            tx += mid_w;
        }

        if !tail.is_empty() && tx + sep_w + 16.0 < max_x {
            dl.text(
                Rect::new(tx, pill.y, sep_w + 1.0, pill.h),
                sep,
                font_sz,
                false,
                theme.dimmed(theme.text.muted, 0.70),
                TextAlign::Left,
            );
            tx += sep_w;

            let rem_w = (max_x - tx + CHROME_TEXT_SLACK_PX).max(0.0);
            draw_mono_text_ui(
                dl,
                Rect::new(tx, pill.y, rem_w, pill.h),
                &tail,
                font_sz,
                true,
                theme.text.primary,
                TextAlign::Left,
                metrics,
            );
        }
    });

    dl.push_hit(
        HitTarget::ChromeControl(CHROME_HIT_BREADCRUMB),
        HitShape::Rect(pill),
    );
}

/// Render the whisper-quiet centered floating glass bottom hint pill (zero full-width footer bar)
/// plus any active `status_banner` pill and floating transient `status_toast` pill.
pub fn draw_bottom_hints_bar(
    dl: &mut DisplayList,
    rect: Rect,
    view: &WorkspaceView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let font_caption = metrics.font.caption;
    let toast_text = view
        .status_toast
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if !rect.is_empty() {
        dl.with_clip(rect, |dl| {
            let pill_max_h = (FOOTER_PILL_MAX_H * metrics.ui_scale).round();
            let pill_h = (rect.h - FOOTER_PILL_INSET_Y).clamp(FOOTER_PILL_MIN_H, pill_max_h);
            let pill_y = rect.y + (rect.h - pill_h) * 0.5;
            let max_total_w = (rect.w - FOOTER_PILL_SIDE_MARGIN * 2.0).max(0.0);

            let accent = if view.confirm.is_some() {
                theme.accent.warning_key
            } else if view.radial.is_some() || view.sheet.is_some() || view.starfield.flash_active {
                theme.accent.edit
            } else if view.jam_hud.is_some() {
                theme.accent.jam
            } else {
                match view.mode {
                    WorkspaceMode::Map => theme.accent.focus,
                    WorkspaceMode::Lens => theme.accent.edit,
                }
            };

            // Optional compact amber status banner width (suppressed when identical to the active
            // floating `status_toast` so `set_status_toast` renders strictly one floating pill).
            let banner_text = view
                .status_banner
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .filter(|&b| toast_text != Some(b));
            let banner_w = banner_text.map_or(0.0, |b| {
                let max_bw = (rect.w * FOOTER_BANNER_MAX_RATIO).max(FOOTER_BANNER_MIN_W);
                measure_capsule_width_ui(b, font_caption, CHROME_PILL_PAD_X + 2.0, metrics)
                    .min(max_bw)
            });
            let banner_gap = if banner_w > 0.0 && view.show_key_hints {
                CHROME_ISLAND_GAP
            } else {
                0.0
            };

            // Measure how many contextual hints fit gracefully inside the centered whisper-quiet glass pill.
            let mode_lbl_owned: String;
            let mode_lbl: &str = if view.mode_badge.is_empty()
                || (view.mode == WorkspaceMode::Map && view.mode_badge == "MAP")
            {
                mode_lbl_owned = format!(
                    "{} {:.2}×",
                    view.mode.label(),
                    view.starfield.cam_zoom.clamp(0.10, 9.99)
                );
                &mode_lbl_owned
            } else {
                view.mode_badge
            };
            let sep_w = metrics.text_width("·", font_caption);
            let max_hint_pill_w =
                (max_total_w - banner_w - banner_gap).clamp(0.0, FOOTER_PILL_MAX_W);

            let mut fitted_hints: Vec<(&str, &str, f32, f32)> = Vec::new();
            let mut hints_pill_w = 0.0_f32;
            if view.show_key_hints && max_hint_pill_w >= 110.0 {
                let mode_w = metrics.text_width(mode_lbl, font_caption);
                let mut inner_w = FOOTER_PILL_PAD_X * 2.0
                    + FOOTER_MODE_DOT_SIZE
                    + 5.0
                    + mode_w
                    + CHROME_DIVIDER_GAP
                    + 2.0;

                for hint in &view.footer_hints {
                    let kw = metrics.text_width(hint.keys, font_caption);
                    let lw = metrics.text_width(hint.label, font_caption);
                    let sep_extra = if fitted_hints.is_empty() {
                        0.0
                    } else {
                        FOOTER_HINT_SEP_GAP * 2.0 + sep_w
                    };
                    let needed = sep_extra + kw + FOOTER_HINT_PAIR_GAP + lw;
                    if inner_w + needed > max_hint_pill_w {
                        break;
                    }
                    inner_w += needed;
                    fitted_hints.push((hint.keys, hint.label, kw, lw));
                }
                if !fitted_hints.is_empty() {
                    hints_pill_w = inner_w.ceil();
                }
            }

            let combined_w = banner_w
                + if banner_w > 0.0 && hints_pill_w > 0.0 {
                    CHROME_ISLAND_GAP
                } else {
                    0.0
                }
                + hints_pill_w;
            if combined_w <= 0.0 {
                return;
            }

            let mut cur_x = rect.x + (rect.w - combined_w) * 0.5;

            if let Some(banner) = banner_text {
                let mut st = accent_capsule_style(
                    theme.accent.warning_key,
                    true,
                    font_caption,
                    pill_h,
                    theme,
                );
                st.radius = pill_h * 0.5;
                st.pad_x = CHROME_PILL_PAD_X + 2.0;
                draw_pill_ui(
                    dl,
                    Rect::new(cur_x, pill_y, banner_w, pill_h),
                    banner,
                    st,
                    metrics,
                );
                cur_x += banner_w + CHROME_ISLAND_GAP;
            }

            if hints_pill_w > 0.0 {
                let hint_pill = Rect::new(cur_x, pill_y, hints_pill_w, pill_h);
                draw_floating_capsule(
                    dl,
                    hint_pill,
                    0.86,
                    Some(theme.starfield.glass_border.with_alpha(0.36)),
                    theme,
                );

                let mut tx = hint_pill.x + FOOTER_PILL_PAD_X;
                dl.rounded(
                    Rect::new(
                        tx,
                        hint_pill.y + (hint_pill.h - FOOTER_MODE_DOT_SIZE) * 0.5,
                        FOOTER_MODE_DOT_SIZE,
                        FOOTER_MODE_DOT_SIZE,
                    ),
                    accent,
                    FOOTER_MODE_DOT_SIZE * 0.5,
                );
                tx += FOOTER_MODE_DOT_SIZE + 5.0;

                let mode_w = metrics.text_width(mode_lbl, font_caption);
                dl.text(
                    Rect::new(tx, hint_pill.y, mode_w + 1.0, hint_pill.h),
                    mode_lbl,
                    font_caption,
                    true,
                    theme.muted_accent(accent),
                    TextAlign::Left,
                );
                tx += mode_w + CHROME_DIVIDER_GAP * 0.5;
                draw_island_divider(dl, tx, hint_pill, theme);
                tx += CHROME_DIVIDER_GAP * 0.5 + 2.0;

                let sep_col = theme.dimmed(theme.text.muted, 0.55);
                for (idx, (keys, label, kw, lw)) in fitted_hints.into_iter().enumerate() {
                    if idx > 0 {
                        tx += FOOTER_HINT_SEP_GAP;
                        dl.text(
                            Rect::new(tx, hint_pill.y, sep_w + 1.0, hint_pill.h),
                            "·",
                            font_caption,
                            false,
                            sep_col,
                            TextAlign::Center,
                        );
                        tx += sep_w + FOOTER_HINT_SEP_GAP;
                    }
                    dl.text(
                        Rect::new(tx, hint_pill.y, kw + 1.0, hint_pill.h),
                        keys,
                        font_caption,
                        true,
                        theme.text.secondary,
                        TextAlign::Left,
                    );
                    tx += kw + FOOTER_HINT_PAIR_GAP;
                    dl.text(
                        Rect::new(tx, hint_pill.y, lw + 1.0, hint_pill.h),
                        label,
                        font_caption,
                        false,
                        theme.text.muted,
                        TextAlign::Left,
                    );
                    tx += lw;
                }
            }
        });
    }

    // Always render transient `view.status_toast` as a floating translucent glass pill cleanly above
    // the centered bottom hint pill (or viewport floor when hints are hidden, and above Jam HUD
    // when open) so chrome geometry stays 100% invariant.
    if let Some(toast) = toast_text {
        draw_floating_status_toast(dl, rect, toast, view.jam_hud.is_some(), metrics, theme);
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
    let scale = metrics.ui_scale;
    let font_sz = metrics.font.small;
    let toast_h = (TOAST_HEIGHT * scale).round();
    let toast_radius = toast_h * 0.5;
    let max_w = (vp.w * TOAST_MAX_WIDTH_RATIO)
        .min((TOAST_MAX_W * scale).round())
        .min((vp.w - 32.0).max(TOAST_MIN_W));
    let content_w = TOAST_PAD_X * 2.0
        + TOAST_RAIL_W
        + CHROME_ICON_GAP
        + TOAST_DOT_SIZE
        + CHROME_ICON_GAP
        + metrics.text_width(toast, font_sz)
        + CHROME_TEXT_SLACK_PX;
    let toast_w = content_w.clamp(TOAST_MIN_W.min(max_w), max_w);
    let anchor_bottom_y = if bottom_bar.is_empty() {
        vp.bottom()
    } else {
        bottom_bar.y
    };
    let jam_lift = if jam_open {
        let body_h = (anchor_bottom_y - (vp.y + metrics.top_chrome_h)).max(0.0);
        jam_hud_height(metrics).min(body_h * TOAST_JAM_MAX_H_FRAC)
    } else {
        0.0
    };
    let toast_y = (anchor_bottom_y - jam_lift - toast_h - TOAST_BOTTOM_MARGIN)
        .max(vp.y + metrics.top_chrome_h + TOAST_BOTTOM_MARGIN);
    let toast_rect = Rect::new(vp.x + (vp.w - toast_w) * 0.5, toast_y, toast_w, toast_h);

    dl.with_clip(vp, |dl| {
        let shadow = Rect::new(
            toast_rect.x - 1.0,
            toast_rect.y + 3.0,
            toast_rect.w + 2.0,
            toast_rect.h + 1.0,
        );
        dl.rounded(shadow, theme.scrim(0.28), toast_radius + 1.0);

        let (glass_top, glass_bot, _) = theme.glass_surface(0.96);
        dl.quad_full(
            toast_rect,
            QuadStyle {
                color_top: glass_top,
                color_bottom: glass_bot,
                radius: toast_radius,
                border_color: theme.subtle_border(theme.accent.focus).with_alpha(0.55),
                border_width: 1.0,
                emissive: 0.0,
                hatch_period: 0.0,
            },
        );
        dl.rounded(
            Rect::new(
                toast_rect.x + 4.0,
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
        draw_mono_text_ui(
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
    use crate::metrics::FontFamily;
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
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let ui = UiMetrics::for_family(vp, 1.0, FontFamily::default());
        let bar = Rect::new(0.0, 0.0, 1440.0, ui.top_chrome_h);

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
        draw_top_chrome_bar(&mut dl_calm, bar, &calm, &ui, &theme);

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
        draw_top_chrome_bar(&mut dl_active, bar, &active, &ui, &theme);

        for target in [
            HitTarget::ChromeControl(CHROME_HIT_MODE),
            HitTarget::ChromeControl(CHROME_HIT_PLAY_STOP),
            HitTarget::ChromeControl(CHROME_HIT_TEMPO),
            HitTarget::ChromeControl(CHROME_HIT_KEY_SCALE),
            HitTarget::ChromeControl(CHROME_HIT_SECTION),
            HitTarget::ChromeControl(CHROME_HIT_VAMP),
            HitTarget::ChromeControl(CHROME_HIT_RIBBON),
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
    fn bottom_chrome_breadcrumb_and_floating_status_toast_render_cleanly_in_both_themes() {
        let mut view = sample_workspace_view();
        view.status_banner = Some("Live Audio Engine Ready".into());
        view.status_toast = Some("Saved project to stage_glass.cadence".into());
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let ui = UiMetrics::for_family(vp, 1.0, FontFamily::default());

        for theme in [Theme::cadence_dark(), Theme::studio_light()] {
            let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
            let workspace = Rect::new(
                0.0,
                ui.top_chrome_h,
                1440.0,
                900.0 - ui.top_chrome_h - ui.bottom_chrome_h,
            );
            let ribbon = Rect::new(325.0, ui.top_chrome_h + 8.0, 790.0, 29.0);
            draw_breadcrumb_pill(&mut dl, workspace, ribbon, &view, &ui, &theme);

            let bottom = Rect::new(0.0, 900.0 - ui.bottom_chrome_h, 1440.0, ui.bottom_chrome_h);
            draw_bottom_hints_bar(&mut dl, bottom, &view, &ui, &theme);
            assert_eq!(dl.clip_depth(), 1);
            assert!(!dl.base.quads.is_empty());
            assert!(!dl.base.glyphs.is_empty());
            assert!(hit_rect_for(&dl, HitTarget::ChromeControl(CHROME_HIT_BREADCRUMB)).is_some());
        }
    }

    #[test]
    fn canonical_open_graph_studio_title_fits_untruncated_at_1440p() {
        let mut view = sample_workspace_view();
        view.chrome.title = "Canonical Open-Graph Studio".into();
        view.chrome.key_scale_label = "C4 Minor".into();
        view.chrome.cpu_load = Some(0.24);
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let ui = UiMetrics::for_family(vp, 1.0, FontFamily::default());
        let theme = Theme::cadence_dark();
        let bar = Rect::new(0.0, 0.0, 1440.0, ui.top_chrome_h);

        let mut dl = DisplayList::new(1440.0, 900.0, 1.0);
        draw_top_chrome_bar(&mut dl, bar, &view, &ui, &theme);
        assert!(
            dl.first_missing_glyph().is_none(),
            "top chrome must emit zero missing glyphs"
        );
        let title_hit = hit_rect_for(&dl, HitTarget::ChromeControl(CHROME_HIT_TITLE))
            .expect("project title hit target present at 1440x900");
        let dot_reserve = CHROME_DIRTY_DOT_GAP + CHROME_DIRTY_DOT_SIZE + 2.0;
        let fitted = fit_mono_text_ui(
            &view.chrome.title,
            title_hit.w - dot_reserve + CHROME_TEXT_SLACK_PX,
            ui.font.small,
            &ui,
        );
        assert_eq!(
            fitted, "Canonical Open-Graph Studio",
            "title must render completely untruncated at 1440x900"
        );
    }

    #[test]
    fn duplicate_status_banner_is_suppressed_when_matching_floating_status_toast() {
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let ui = UiMetrics::for_family(vp, 1.0, FontFamily::default());
        let theme = Theme::cadence_dark();
        let bottom = Rect::new(0.0, 900.0 - ui.bottom_chrome_h, 1440.0, ui.bottom_chrome_h);

        let mut toast_only = sample_workspace_view();
        toast_only.status_banner = None;
        toast_only.status_toast = Some("Phrase Bloom: COMPOSE Mode".into());

        let mut both_same = toast_only.clone();
        both_same.status_banner = Some("  Phrase Bloom: COMPOSE Mode  ".into());

        let mut dl_toast_only = DisplayList::new(1440.0, 900.0, 1.0);
        draw_bottom_hints_bar(&mut dl_toast_only, bottom, &toast_only, &ui, &theme);

        let mut dl_both_same = DisplayList::new(1440.0, 900.0, 1.0);
        draw_bottom_hints_bar(&mut dl_both_same, bottom, &both_same, &ui, &theme);

        assert_eq!(
            dl_both_same.base.quads.len(),
            dl_toast_only.base.quads.len(),
            "matching status_banner must not emit a second inline pill alongside status_toast"
        );
        assert_eq!(
            dl_both_same.base.glyphs.len(),
            dl_toast_only.base.glyphs.len(),
            "matching status_banner must not emit duplicate glyphs alongside status_toast"
        );
    }

    #[test]
    fn status_toast_renders_when_key_hints_hidden_and_footer_rect_is_empty() {
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let ui = UiMetrics::for_family(vp, 1.0, FontFamily::default());
        let theme = Theme::cadence_dark();

        let mut view = sample_workspace_view();
        view.show_key_hints = false;
        view.status_banner = None;
        view.status_toast = Some("Saved project cleanly".into());

        // Case 1: zero-height footer rect (when workspace_footer_height == 0.0)
        let mut dl_empty = DisplayList::new(1440.0, 900.0, 1.0);
        draw_bottom_hints_bar(
            &mut dl_empty,
            Rect::new(0.0, 900.0, 1440.0, 0.0),
            &view,
            &ui,
            &theme,
        );
        assert!(
            !dl_empty.base.quads.is_empty() && !dl_empty.base.glyphs.is_empty(),
            "status_toast must render visibly even when bottom_bar rect has zero height"
        );

        // Case 2: non-empty footer rect with show_key_hints == false (combined_w == 0.0)
        let mut dl_hidden = DisplayList::new(1440.0, 900.0, 1.0);
        draw_bottom_hints_bar(
            &mut dl_hidden,
            Rect::new(0.0, 900.0 - ui.bottom_chrome_h, 1440.0, ui.bottom_chrome_h),
            &view,
            &ui,
            &theme,
        );
        assert!(
            !dl_hidden.base.quads.is_empty() && !dl_hidden.base.glyphs.is_empty(),
            "status_toast must render visibly even when key hints are hidden"
        );
        assert_eq!(dl_empty.clip_depth(), 1);
        assert_eq!(dl_hidden.clip_depth(), 1);
    }
}
