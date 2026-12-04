//! Earned-Split Floating Stage Glass `Sheet` (`SinglePane` Spotlight/Linear card vs.
//! `SplitPane` `55% / 45%` inspector stage) and dirty-state `Confirm` modal in the
//! cohesive Starfield / Option A Lens glass visual language.

use super::sheet_preview::{draw_sheet_preview, estimate_wrapped_lines, pluralize};
use crate::display::{
    centered_window_start, trim_label, trim_path_tail, DisplayList, QuadStyle, Rect, TextAlign,
};
use crate::hit::{HitShape, HitTarget};
use crate::icon::IconId;
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_norm_gauge, draw_pill_ui, draw_safe_tag_ui, NormGaugeSpec, PillStyle,
};
use cadence_app::view::prelude::{SheetLayout, ThemeId};
use cadence_app::view::{
    ConfirmView, FilterItemView, FormControlView, FormRowView, SheetBodyView, SheetView,
};

/// Co-emitted [`HitTarget::SheetControl`] kind identifiers for Sheet & Confirm interactions.
pub const SHEET_HIT_CARD: u16 = 0;
pub const SHEET_HIT_CLOSE: u16 = 1;
pub const SHEET_HIT_TAB: u16 = 2;
pub const SHEET_HIT_SEARCH: u16 = 3;
pub const SHEET_HIT_SCOPE_TAB: u16 = 4;
pub const SHEET_HIT_AUDITION_TOGGLE: u16 = 5;
pub const SHEET_HIT_FILTER_ROW: u16 = 6;
pub const SHEET_HIT_FORM_ROW: u16 = 7;
pub const CONFIRM_HIT_SAVE_AND_CONTINUE: u16 = 8;

/// Named SPOT glass stage geometry & layout constants (logical pixels).
const STAGE_RADIUS: f32 = 12.0;
const STAGE_SHADOW_OFFSET_Y: f32 = 5.0;
const STAGE_SHADOW_EXPAND: f32 = 2.0;
const STAGE_PAD_X: f32 = 18.0;
const STAGE_PAD_Y: f32 = 16.0;
const STAGE_MARGIN_PX: f32 = 32.0;
const STAGE_SHEEN_INSET_X: f32 = 12.0;

/// Earned-Split sizing envelope (`SinglePane` vs `SplitPane`).
const SINGLE_PANE_W_RATIO: f32 = 0.56;
const SINGLE_PANE_MIN_W: f32 = 560.0;
const SINGLE_PANE_MAX_W: f32 = 740.0;
const SINGLE_PANE_LIST_H_RATIO: f32 = 0.68;
const SINGLE_PANE_LIST_MIN_H: f32 = 440.0;
const SINGLE_PANE_LIST_MAX_H: f32 = 640.0;
const SINGLE_PANE_FORM_MIN_H: f32 = 320.0;
const SINGLE_PANE_FORM_MAX_H: f32 = 600.0;

const SPLIT_PANE_W_RATIO: f32 = 0.72;
const SPLIT_PANE_MIN_W: f32 = 760.0;
const SPLIT_PANE_MAX_W: f32 = 1040.0;
const SPLIT_PANE_H_RATIO: f32 = 0.70;
const SPLIT_PANE_MIN_H: f32 = 460.0;
const SPLIT_PANE_MAX_H: f32 = 660.0;
const SPLIT_LEFT_RATIO: f32 = 0.55;
const SPLIT_DIVIDER_INSET_Y: f32 = 14.0;

/// Header & tab strip geometry.
const HEADER_TITLE_ROW_H: f32 = 46.0;
const HEADER_TAB_ROW_H: f32 = 34.0;
const HEADER_TAB_PILL_H: f32 = 26.0;
const HEADER_TAB_PAD_X: f32 = 10.0;
const HEADER_TAB_GAP: f32 = 6.0;
const HEADER_TAB_UNDERLINE_H: f32 = 2.0;
const HEADER_ESC_KEYCAP_H: f32 = 22.0;
const HEADER_LIVE_DOT_SIZE: f32 = 7.0;
const HEADER_LIVE_BADGE_H: f32 = 22.0;

/// Form row & dynamic `label_w` bounds (`156–240 px`).
const FORM_LABEL_MIN_W: f32 = 156.0;
const FORM_LABEL_MAX_W: f32 = 240.0;
const FORM_LABEL_SLACK_PX: f32 = 10.0;
const FORM_CTRL_MIN_W: f32 = 160.0;
const FORM_ROW_BASE_H: f32 = 38.0;
const FORM_ROW_GAP: f32 = 5.0;
const FORM_ROW_RADIUS: f32 = 7.0;
const FORM_ROW_PAD_X: f32 = 10.0;
const FORM_ROW_RAIL_W: f32 = 2.5;
const FORM_ROW_RAIL_INSET_Y: f32 = 6.0;
const FORM_TAG_H: f32 = 20.0;
const FORM_TAG_GAP: f32 = 9.0;
const FORM_LABEL_CTRL_GAP: f32 = 10.0;
const FORM_CHOICE_PILL_H: f32 = 24.0;
const FORM_CHOICE_DENSE_H: f32 = 22.0;
const FORM_CHOICE_GAP: f32 = 4.0;
const FORM_CHOICE_PAD_X: f32 = 7.0;
const FORM_CHOICE_DENSE_PAD_X: f32 = 5.0;
const FORM_BAR_VAL_MIN_W: f32 = 66.0;
const FORM_BAR_VAL_MAX_RATIO: f32 = 0.42;
const FORM_BAR_H: f32 = 8.0;
const FORM_SWATCH_W: f32 = 24.0;
const FORM_SWATCH_H: f32 = 12.0;
const FORM_SWATCH_GAP: f32 = 7.0;

/// Filter list geometry & zero-ellipsis wrapping.
const SEARCH_BAR_H: f32 = 34.0;
const SEARCH_BAR_RADIUS: f32 = 8.0;
const SEARCH_BAR_PAD_X: f32 = 12.0;
const SCOPE_CHIP_H: f32 = 23.0;
const SCOPE_LINE_GAP: f32 = 5.0;
const SCOPE_PILL_GAP: f32 = 5.0;
const FILTER_ROW_GAP: f32 = 4.0;
const FILTER_ROW_PAD_X: f32 = 12.0;
const FILTER_ROW_PAD_Y: f32 = 7.0;
const FILTER_TITLE_H: f32 = 19.0;
const FILTER_TITLE_SUB_GAP: f32 = 2.0;
const FILTER_FIXED_ROW_H: f32 = 44.0;
const FILTER_BADGE_H: f32 = 22.0;
const FILTER_BADGE_MAX_W: f32 = 136.0;
const FILTER_MIN_SUBTITLE_WRAP_LINES: usize = 1;
const FILTER_MAX_SUBTITLE_WRAP_LINES: usize = 4;

/// Confirm modal geometry.
const CONFIRM_MIN_W: f32 = 440.0;
const CONFIRM_MAX_W: f32 = 620.0;
const CONFIRM_W_RATIO: f32 = 0.44;
const CONFIRM_BASE_H: f32 = 166.0;
const CONFIRM_PAD_X: f32 = 20.0;
const CONFIRM_PAD_Y: f32 = 18.0;
const CONFIRM_BTN_H: f32 = 30.0;
const CONFIRM_BTN_GAP: f32 = 10.0;
const CONFIRM_BTN_PAD_X: f32 = 12.0;
const CONFIRM_ICON_SIZE: f32 = 16.0;
const TEXT_SLACK_PX: f32 = 2.0;

#[inline]
fn measure_pill_w(text: &str, font_size: f32, pad_x: f32, metrics: &UiMetrics) -> f32 {
    (metrics.text_width(text, font_size) + pad_x * 2.0 + TEXT_SLACK_PX).ceil()
}

#[inline]
fn fit_text(text: &str, avail_w: f32, font_size: f32, metrics: &UiMetrics) -> String {
    let cols = metrics.max_chars((avail_w - TEXT_SLACK_PX).max(0.0), font_size);
    trim_label(text, cols)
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
    let fitted = fit_text(text, rect.w, font_size, metrics);
    if !fitted.is_empty() {
        dl.text(rect, fitted, font_size, bold, color, align);
    }
}

/// Draw the unified Starfield / Option A Lens floating glass card container with soft
/// elevation shadow, quiet 1 px hairline rim (`emissive: 0.0`), and subtle top glass sheen.
fn draw_glass_stage(dl: &mut DisplayList, rect: Rect, rim_color: Color, theme: &Theme) {
    let shadow = Rect::new(
        rect.x - STAGE_SHADOW_EXPAND,
        rect.y + STAGE_SHADOW_OFFSET_Y,
        rect.w + STAGE_SHADOW_EXPAND * 2.0,
        rect.h + STAGE_SHADOW_EXPAND,
    );
    dl.rounded(
        shadow,
        theme.scrim(0.32),
        STAGE_RADIUS + STAGE_SHADOW_EXPAND,
    );

    dl.quad_full(
        rect,
        QuadStyle {
            color_top: theme.translucent_overlay(0.96),
            color_bottom: theme.surface.elevated.with_alpha(0.97),
            radius: STAGE_RADIUS,
            border_color: rim_color,
            border_width: 1.0,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );

    let sheen_alpha = if theme.is_light() { 0.35 } else { 0.07 };
    if rect.w > STAGE_SHEEN_INSET_X * 2.0 + 4.0 {
        dl.fill(
            Rect::new(
                rect.x + STAGE_SHEEN_INSET_X,
                rect.y + 1.0,
                rect.w - STAGE_SHEEN_INSET_X * 2.0,
                1.0,
            ),
            theme.text.primary.with_alpha(sheen_alpha),
        );
    }
}

/// Draw a quiet glass list or form row background with soft accent-tinted active fill
/// and crisp `2.5 px` left accent rail (retiring loud full-box orange borders).
fn draw_glass_row_bg(dl: &mut DisplayList, rect: Rect, active: bool, accent: Color, theme: &Theme) {
    if active {
        let fill = theme.tint_surface(accent, 0.50);
        let border = theme.subtle_border(accent).with_alpha(0.45);
        dl.panel(rect, fill, border, FORM_ROW_RADIUS, 1.0, 0.0);
        let rail_h = (rect.h - FORM_ROW_RAIL_INSET_Y * 2.0).max(4.0);
        dl.rounded(
            Rect::new(
                rect.x + 2.0,
                rect.y + FORM_ROW_RAIL_INSET_Y,
                FORM_ROW_RAIL_W,
                rail_h,
            ),
            accent,
            FORM_ROW_RAIL_W * 0.5,
        );
    } else {
        dl.rounded(
            rect,
            theme
                .surface
                .active_row
                .with_alpha(if theme.is_light() { 0.42 } else { 0.28 }),
            FORM_ROW_RADIUS,
        );
    }
}

/// Render the centered Earned-Split Floating Stage Glass `SheetView` modal over a dimmed scrim.
pub fn draw_sheet_modal(
    dl: &mut DisplayList,
    viewport: Rect,
    sheet: &SheetView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }
    let has_tabs = !sheet.tabs.is_empty();
    let header_h = HEADER_TITLE_ROW_H + if has_tabs { HEADER_TAB_ROW_H } else { 0.0 };

    dl.with_clip(viewport, |dl| {
        dl.fill(viewport, theme.scrim(1.0));
        dl.push_hit(HitTarget::ModalBackdrop, HitShape::Rect(viewport));

        let max_w = (viewport.w - STAGE_MARGIN_PX).max(320.0);
        let max_h = (viewport.h - STAGE_MARGIN_PX).max(240.0);

        let (sw, sh) = match sheet.layout {
            SheetLayout::SinglePane => {
                let w = (viewport.w * SINGLE_PANE_W_RATIO)
                    .clamp(SINGLE_PANE_MIN_W.min(max_w), SINGLE_PANE_MAX_W.min(max_w));
                let h = match &sheet.body {
                    SheetBodyView::TaggedForm { rows, .. } => {
                        let inner_w = (w - STAGE_PAD_X * 2.0).max(200.0);
                        let label_w = compute_form_label_w(rows, inner_w, metrics);
                        let natural_rows_h: f32 = rows
                            .iter()
                            .enumerate()
                            .map(|(idx, row)| {
                                let gap = if idx > 0 { FORM_ROW_GAP } else { 0.0 };
                                gap + form_row_height(row, inner_w, label_w, metrics)
                            })
                            .sum();
                        let desired = header_h + STAGE_PAD_Y * 2.0 + natural_rows_h + 12.0;
                        let cap = (viewport.h * SINGLE_PANE_LIST_H_RATIO).clamp(
                            SINGLE_PANE_FORM_MIN_H.min(max_h),
                            SINGLE_PANE_FORM_MAX_H.min(max_h),
                        );
                        desired.clamp(SINGLE_PANE_FORM_MIN_H.min(cap), cap)
                    }
                    SheetBodyView::FilterList { .. } => (viewport.h * SINGLE_PANE_LIST_H_RATIO)
                        .clamp(
                            SINGLE_PANE_LIST_MIN_H.min(max_h),
                            SINGLE_PANE_LIST_MAX_H.min(max_h),
                        ),
                };
                (w, h)
            }
            SheetLayout::SplitPane => {
                let w = (viewport.w * SPLIT_PANE_W_RATIO)
                    .clamp(SPLIT_PANE_MIN_W.min(max_w), SPLIT_PANE_MAX_W.min(max_w));
                let h = (viewport.h * SPLIT_PANE_H_RATIO)
                    .clamp(SPLIT_PANE_MIN_H.min(max_h), SPLIT_PANE_MAX_H.min(max_h));
                (w, h)
            }
        };

        let modal = Rect::new(
            (viewport.x + (viewport.w - sw) * 0.5).round(),
            (viewport.y + (viewport.h - sh) * 0.5).round(),
            sw.round(),
            sh.round(),
        );

        let rim_color = if theme.is_light() {
            theme.border.hairline
        } else {
            theme.border.subtle.mix(theme.border.hairline, 0.72)
        };
        draw_glass_stage(dl, modal, rim_color, theme);
        dl.push_hit(
            HitTarget::SheetControl {
                kind: SHEET_HIT_CARD,
                index: 0,
            },
            HitShape::Rect(modal),
        );

        let (header_rect, content_rect) = modal.split_top(header_h);
        draw_sheet_header(dl, header_rect, sheet, metrics, theme);
        dl.fill(
            Rect::new(
                modal.x + 1.0,
                header_rect.bottom() - 1.0,
                (modal.w - 2.0).max(0.0),
                1.0,
            ),
            theme.border.subtle.mix(theme.border.hairline, 0.55),
        );

        match sheet.layout {
            SheetLayout::SinglePane => {
                let inner = content_rect.inset(STAGE_PAD_X, STAGE_PAD_Y);
                dl.with_clip(inner, |dl| {
                    draw_sheet_body(dl, inner, &sheet.body, true, metrics, theme);
                });
            }
            SheetLayout::SplitPane => {
                let left_w = (content_rect.w * SPLIT_LEFT_RATIO).round();
                let (left_pane, right_pane) = content_rect.split_left(left_w);
                dl.fill(
                    Rect::new(
                        right_pane.x,
                        right_pane.y + SPLIT_DIVIDER_INSET_Y,
                        1.0,
                        (right_pane.h - SPLIT_DIVIDER_INSET_Y * 2.0).max(0.0),
                    ),
                    theme.border.subtle.mix(theme.border.hairline, 0.55),
                );

                let left_inner = left_pane.inset(STAGE_PAD_X, STAGE_PAD_Y);
                dl.with_clip(left_inner, |dl| {
                    draw_sheet_body(dl, left_inner, &sheet.body, false, metrics, theme);
                });

                let preview_inner = right_pane.inset(STAGE_PAD_X, STAGE_PAD_Y);
                dl.with_clip(preview_inner, |dl| {
                    draw_sheet_preview(dl, preview_inner, &sheet.preview, metrics, theme);
                });
            }
        }
    });
}

fn draw_sheet_body(
    dl: &mut DisplayList,
    rect: Rect,
    body: &SheetBodyView,
    wrap_subtitles: bool,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    match body {
        SheetBodyView::TaggedForm {
            rows,
            focused_row,
            inline_edit,
        } => draw_tagged_form(
            dl,
            rect,
            rows,
            *focused_row,
            inline_edit.as_deref(),
            metrics,
            theme,
        ),
        SheetBodyView::FilterList {
            query,
            query_focused,
            scope_tabs,
            active_scope,
            items,
            selected,
            auto_audition,
            show_audition_badge,
        } => draw_filter_list(
            dl,
            rect,
            query,
            *query_focused,
            scope_tabs,
            *active_scope,
            items,
            *selected,
            *auto_audition,
            *show_audition_badge,
            wrap_subtitles,
            metrics,
            theme,
        ),
    }
}

fn draw_sheet_header(
    dl: &mut DisplayList,
    rect: Rect,
    sheet: &SheetView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let title_row = Rect::new(rect.x, rect.y, rect.w, HEADER_TITLE_ROW_H);

    // Right-aligned `[Esc]` close keycap + optional `Tab` hint when tabs are visible.
    let esc_est_w = (metrics.text_width("Esc", metrics.font.caption) + 12.0).max(36.0);
    let esc_x = title_row.right() - STAGE_PAD_X - esc_est_w;
    let esc_y = title_row.y + (title_row.h - HEADER_ESC_KEYCAP_H) * 0.5;
    let esc_w = draw_safe_tag_ui(
        dl,
        esc_x,
        esc_y,
        HEADER_ESC_KEYCAP_H,
        "Esc",
        false,
        theme.text.muted,
        metrics,
        theme,
    );
    dl.push_hit(
        HitTarget::SheetControl {
            kind: SHEET_HIT_CLOSE,
            index: 0,
        },
        HitShape::Rect(Rect::new(esc_x, esc_y, esc_w, HEADER_ESC_KEYCAP_H)),
    );

    let mut right_limit = esc_x - 10.0;
    if !sheet.tabs.is_empty() {
        let tab_hint = "Tab / 1..9";
        let hint_w = metrics.text_width(tab_hint, metrics.font.caption) + 4.0;
        if right_limit - hint_w > title_row.x + 220.0 {
            right_limit -= hint_w;
            dl.text(
                Rect::new(right_limit, title_row.y, hint_w, title_row.h),
                tab_hint,
                metrics.font.caption,
                false,
                theme.text.muted,
                TextAlign::Right,
            );
            right_limit -= 12.0;
        }
    }

    // Left title + prominent `LIVE PREVIEW` pill when active on Browser.
    let title_x = title_row.x + STAGE_PAD_X;
    let title_needed_w = metrics.text_width(&sheet.title, metrics.font.title) + 6.0;
    let avail_title_w = (right_limit - title_x).max(40.0);
    let used_title_w = title_needed_w.min(avail_title_w);
    draw_fitted_text(
        dl,
        Rect::new(title_x, title_row.y, used_title_w, title_row.h),
        &sheet.title,
        metrics.font.title,
        true,
        theme.text.primary,
        TextAlign::Left,
        metrics,
    );

    if sheet.live_preview {
        let pill_x = title_x + used_title_w + 12.0;
        let badge_txt = "LIVE PREVIEW";
        let badge_font = metrics.font.caption;
        let badge_w = (metrics.text_width(badge_txt, badge_font)
            + HEADER_LIVE_DOT_SIZE
            + 6.0
            + HEADER_TAB_PAD_X * 2.0
            + TEXT_SLACK_PX)
            .ceil();
        if pill_x + badge_w <= right_limit {
            let pill_y = title_row.y + (title_row.h - HEADER_LIVE_BADGE_H) * 0.5;
            let pill_rect = Rect::new(pill_x, pill_y, badge_w, HEADER_LIVE_BADGE_H);
            let (bg, border, text_col) = theme.pill_colors(theme.accent.audition, true);
            dl.panel(
                pill_rect,
                bg,
                border.with_alpha(0.85),
                theme.radii.pill,
                1.0,
                0.0,
            );
            let dot_rect = Rect::new(
                pill_rect.x + HEADER_TAB_PAD_X,
                pill_rect.y + (pill_rect.h - HEADER_LIVE_DOT_SIZE) * 0.5,
                HEADER_LIVE_DOT_SIZE,
                HEADER_LIVE_DOT_SIZE,
            );
            dl.icon(dot_rect, IconId::Dot, theme.accent.audition, 0.0, 0.0);
            let tx = dot_rect.right() + 6.0;
            dl.text(
                Rect::new(
                    tx,
                    pill_rect.y,
                    (pill_rect.right() - HEADER_TAB_PAD_X - tx).max(0.0),
                    pill_rect.h,
                ),
                badge_txt,
                badge_font,
                true,
                text_col,
                TextAlign::Left,
            );

            let note_x = pill_rect.right() + 10.0;
            let note = "Enter commits · Esc rolls back";
            let note_w = metrics.text_width(note, metrics.font.caption) + 4.0;
            if note_x + note_w <= right_limit {
                dl.text(
                    Rect::new(note_x, title_row.y, note_w, title_row.h),
                    note,
                    metrics.font.caption,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            }
        }
    }

    // Subtle pill + underline tab strip (completely hidden when `sheet.tabs.is_empty()`).
    if !sheet.tabs.is_empty() {
        let tab_row = Rect::new(
            rect.x + STAGE_PAD_X,
            title_row.bottom() - 2.0,
            (rect.w - STAGE_PAD_X * 2.0).max(0.0),
            HEADER_TAB_ROW_H,
        );
        let tab_y = tab_row.y + (tab_row.h - HEADER_TAB_PILL_H) * 0.5 - 2.0;
        let mut tx = tab_row.x;
        let tab_font = metrics.font.small;

        for tab in &sheet.tabs {
            let lbl = format!("[{}] {}", tab.index + 1, tab.label);
            let w = measure_pill_w(&lbl, tab_font, HEADER_TAB_PAD_X, metrics);
            if tx + w > tab_row.right() + 0.5 && tx > tab_row.x {
                break;
            }
            let clamped_w = w.min((tab_row.right() - tx).max(0.0));
            let tr = Rect::new(tx, tab_y, clamped_w, HEADER_TAB_PILL_H);

            if tab.active {
                let fill = theme.tint_surface(theme.accent.focus, 0.42);
                dl.panel(
                    tr,
                    fill,
                    theme.subtle_border(theme.accent.focus).with_alpha(0.40),
                    theme.radii.pill,
                    1.0,
                    0.0,
                );
                let ul_w = (tr.w - 12.0).max(8.0);
                dl.rounded(
                    Rect::new(
                        tr.x + (tr.w - ul_w) * 0.5,
                        tr.bottom() - HEADER_TAB_UNDERLINE_H,
                        ul_w,
                        HEADER_TAB_UNDERLINE_H,
                    ),
                    theme.accent.focus,
                    HEADER_TAB_UNDERLINE_H * 0.5,
                );
            } else {
                dl.rounded(
                    tr,
                    theme
                        .surface
                        .active_row
                        .with_alpha(if theme.is_light() { 0.35 } else { 0.22 }),
                    theme.radii.pill,
                );
            }

            draw_fitted_text(
                dl,
                tr.inset(HEADER_TAB_PAD_X * 0.5, 0.0),
                &lbl,
                tab_font,
                tab.active,
                if tab.active {
                    theme.text.primary
                } else {
                    theme.text.secondary
                },
                TextAlign::Center,
                metrics,
            );
            dl.push_hit(
                HitTarget::SheetControl {
                    kind: SHEET_HIT_TAB,
                    index: tab.index as u32,
                },
                HitShape::Rect(tr),
            );
            tx += clamped_w + HEADER_TAB_GAP;
        }
    }
}

/// Dynamically measure the optimal form `label_w` across all rows in `[156, 240] px`
/// so zero labels truncate while reserving enough room for interactive controls.
fn compute_form_label_w(rows: &[FormRowView], row_w: f32, metrics: &UiMetrics) -> f32 {
    let measured_max = rows
        .iter()
        .map(|r| metrics.text_width(&r.label, metrics.font.body) + FORM_LABEL_SLACK_PX)
        .fold(FORM_LABEL_MIN_W, f32::max);
    let desired = measured_max.clamp(FORM_LABEL_MIN_W, FORM_LABEL_MAX_W);
    let tag_footprint =
        FORM_ROW_PAD_X * 2.0 + FORM_TAG_H + 6.0 + FORM_TAG_GAP + FORM_LABEL_CTRL_GAP;
    let max_fit = (row_w - tag_footprint - FORM_CTRL_MIN_W).max(FORM_LABEL_MIN_W);
    desired
        .min(max_fit)
        .clamp(FORM_LABEL_MIN_W, FORM_LABEL_MAX_W)
}

#[inline]
fn form_ctrl_width(row_w: f32, label_w: f32) -> f32 {
    let tag_footprint = FORM_ROW_PAD_X + (FORM_TAG_H + 4.0) + FORM_TAG_GAP;
    (row_w - tag_footprint - label_w - FORM_LABEL_CTRL_GAP - FORM_ROW_PAD_X).max(32.0)
}

struct PlacedChoice {
    index: usize,
    x: f32,
    y: f32,
    w: f32,
}

struct PackedChoices {
    placed: Vec<PlacedChoice>,
    lines: usize,
    pill_h: f32,
    font_size: f32,
}

/// Pack `SegmentedChoice` options into crisp horizontal lines inside `avail_w`.
/// Dense choices (`> 3` options, e.g. 7 Sample Rates or 7 Buffer Sizes) use compact
/// `caption` sizing so all 7 options fit cleanly on 1 single row at 1440×900.
fn pack_segmented_choices(options: &[String], avail_w: f32, metrics: &UiMetrics) -> PackedChoices {
    let dense = options.len() > 3;
    let font_size = if dense {
        metrics.font.caption
    } else {
        metrics.font.small
    };
    let pill_h = if dense {
        FORM_CHOICE_DENSE_H
    } else {
        FORM_CHOICE_PILL_H
    };
    let pad_x = if dense {
        FORM_CHOICE_DENSE_PAD_X
    } else {
        FORM_CHOICE_PAD_X
    };
    let max_w = avail_w.max(24.0);
    let mut placed = Vec::with_capacity(options.len());
    let mut row = 0_usize;
    let mut x = 0.0_f32;
    for (index, opt) in options.iter().enumerate() {
        let w = measure_pill_w(opt, font_size, pad_x, metrics).clamp(24.0, max_w);
        if x > 0.0 && x + w > max_w + 0.5 {
            row += 1;
            x = 0.0;
        }
        placed.push(PlacedChoice {
            index,
            x,
            y: row as f32 * (pill_h + FORM_CHOICE_GAP),
            w,
        });
        x += w + FORM_CHOICE_GAP;
    }
    PackedChoices {
        placed,
        lines: row + 1,
        pill_h,
        font_size,
    }
}

fn form_row_height(row: &FormRowView, row_w: f32, label_w: f32, metrics: &UiMetrics) -> f32 {
    let base_h = (FORM_ROW_BASE_H * metrics.ui_scale.clamp(0.92, 1.35))
        .round()
        .max(FORM_ROW_BASE_H);
    match &row.control {
        FormControlView::SegmentedChoice { options, .. } if options.len() > 3 => {
            let ctrl_w = form_ctrl_width(row_w, label_w);
            let packed = pack_segmented_choices(options, ctrl_w, metrics);
            let ctrl_h = packed.lines as f32 * packed.pill_h
                + (packed.lines.saturating_sub(1) as f32) * FORM_CHOICE_GAP;
            (ctrl_h + 14.0).max(base_h)
        }
        _ => base_h,
    }
}

fn match_theme_id_label(label: &str) -> Option<ThemeId> {
    match label {
        "Cadence Dark" => Some(ThemeId::CadenceDark),
        "Midnight Neon" => Some(ThemeId::MidnightNeon),
        "Studio Light" => Some(ThemeId::StudioLight),
        _ => None,
    }
}

fn draw_tagged_form(
    dl: &mut DisplayList,
    rect: Rect,
    rows: &[FormRowView],
    focused_row: usize,
    inline_edit: Option<&str>,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    if rows.is_empty() || rect.is_empty() {
        draw_fitted_text(
            dl,
            rect,
            "No configurable parameters in this section.",
            metrics.font.body,
            false,
            theme.text.muted,
            TextAlign::Center,
            metrics,
        );
        return;
    }

    let label_w = compute_form_label_w(rows, rect.w, metrics);
    let heights: Vec<f32> = rows
        .iter()
        .map(|row| form_row_height(row, rect.w, label_w, metrics))
        .collect();

    // Ensure `focused_row` is always fully scrolled into view.
    let focused = focused_row.min(rows.len() - 1);
    let mut start = 0_usize;
    loop {
        let mut used = 0.0_f32;
        for h in &heights[start..=focused] {
            if used > 0.0 {
                used += FORM_ROW_GAP;
            }
            used += *h;
        }
        if used <= rect.h || start >= focused {
            break;
        }
        start += 1;
    }

    let mut ry = rect.y;
    for (row_idx, (row, &row_h)) in rows.iter().zip(heights.iter()).enumerate().skip(start) {
        if ry + row_h > rect.bottom() + 0.5 && ry > rect.y {
            break;
        }
        let r_rect = Rect::new(
            rect.x,
            ry,
            rect.w,
            row_h.min((rect.bottom() - ry).max(16.0)),
        );
        let is_inline_editing = row.focused && inline_edit.is_some();
        let row_accent = if is_inline_editing {
            theme.accent.edit
        } else {
            theme.accent.focus
        };
        draw_glass_row_bg(dl, r_rect, row.focused, row_accent, theme);

        let header_h = r_rect.h.min(FORM_ROW_BASE_H);
        let mut lx = r_rect.x + FORM_ROW_PAD_X;
        let tag_y = r_rect.y + (header_h - FORM_TAG_H) * 0.5;
        let tag_str = row.tag.as_char().to_string();
        let tag_w = draw_safe_tag_ui(
            dl,
            lx,
            tag_y,
            FORM_TAG_H,
            &tag_str,
            row.focused,
            row_accent,
            metrics,
            theme,
        );
        lx += tag_w + FORM_TAG_GAP;

        draw_fitted_text(
            dl,
            Rect::new(lx, r_rect.y, label_w, header_h),
            &row.label,
            metrics.font.body,
            row.focused,
            if row.focused {
                theme.text.primary
            } else {
                theme.text.secondary
            },
            TextAlign::Left,
            metrics,
        );

        let ctrl_x = lx + label_w + FORM_LABEL_CTRL_GAP;
        let ctrl_rect = Rect::new(
            ctrl_x,
            r_rect.y + 6.0,
            (r_rect.right() - FORM_ROW_PAD_X - ctrl_x).max(24.0),
            (r_rect.h - 12.0).max(12.0),
        );

        if let (true, Some(edit_buf)) = (row.focused, inline_edit) {
            let txt = format!("= {edit_buf}▌");
            let mut st = PillStyle::badge(theme.accent.edit, theme);
            st.font_size = metrics.font.small;
            draw_pill_ui(dl, ctrl_rect, &txt, st, metrics);
        } else {
            draw_form_control(dl, ctrl_rect, row, metrics, theme);
        }

        dl.push_hit(
            HitTarget::SheetControl {
                kind: SHEET_HIT_FORM_ROW,
                index: row_idx as u32,
            },
            HitShape::Rect(r_rect),
        );
        ry += row_h + FORM_ROW_GAP;
    }
}

fn draw_form_control(
    dl: &mut DisplayList,
    ctrl_rect: Rect,
    row: &FormRowView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    match &row.control {
        FormControlView::Toggle(on) => {
            let lbl = if *on { "ON" } else { "OFF" };
            let mut st = if *on {
                let (bg, border, text_col) = theme.pill_colors(theme.accent.playhead, true);
                PillStyle {
                    fill: bg,
                    border: border.with_alpha(0.75),
                    text_color: text_col,
                    font_size: metrics.font.small,
                    bold: true,
                    radius: theme.radii.pill,
                    border_width: 1.0,
                    emissive: 0.0,
                    pad_x: 10.0,
                }
            } else {
                let mut quiet = PillStyle::subtle(theme);
                quiet.font_size = metrics.font.small;
                quiet.pad_x = 10.0;
                quiet
            };
            st.font_size = metrics.font.small;
            let dot_extra = 12.0;
            let w = (measure_pill_w(lbl, st.font_size, st.pad_x, metrics) + dot_extra).max(60.0);
            let pill_rect = Rect::new(ctrl_rect.right() - w, ctrl_rect.y, w, ctrl_rect.h);
            dl.panel(
                pill_rect,
                st.fill,
                st.border,
                st.radius,
                st.border_width,
                0.0,
            );
            let dot_sz = 6.0;
            let dot_col = if *on {
                theme.accent.playhead
            } else {
                theme.text.muted
            };
            dl.rounded(
                Rect::new(
                    pill_rect.x + 10.0,
                    pill_rect.y + (pill_rect.h - dot_sz) * 0.5,
                    dot_sz,
                    dot_sz,
                ),
                dot_col,
                dot_sz * 0.5,
            );
            dl.text(
                Rect::new(
                    pill_rect.x + 20.0,
                    pill_rect.y,
                    (pill_rect.w - 28.0).max(12.0),
                    pill_rect.h,
                ),
                lbl,
                st.font_size,
                st.bold,
                st.text_color,
                TextAlign::Center,
            );
        }
        FormControlView::SegmentedChoice { options, selected } => {
            if options.is_empty() {
                return;
            }
            let is_theme_row =
                row.label == "Theme" && options.iter().all(|o| match_theme_id_label(o).is_some());
            if is_theme_row {
                draw_theme_swatch_choices(dl, ctrl_rect, options, *selected, metrics, theme);
            } else if options.len() <= 3 {
                let gap = FORM_CHOICE_GAP + 2.0;
                let seg_w = ((ctrl_rect.w - gap * (options.len().saturating_sub(1) as f32))
                    / options.len() as f32)
                    .max(24.0);
                for (i, opt) in options.iter().enumerate() {
                    let is_sel = i == *selected;
                    let pill_r = Rect::new(
                        ctrl_rect.x + i as f32 * (seg_w + gap),
                        ctrl_rect.y,
                        seg_w,
                        ctrl_rect.h,
                    );
                    draw_choice_pill(dl, pill_r, opt, is_sel, metrics.font.small, metrics, theme);
                }
            } else {
                let packed = pack_segmented_choices(options, ctrl_rect.w, metrics);
                let total_h = packed.lines as f32 * packed.pill_h
                    + (packed.lines.saturating_sub(1) as f32) * FORM_CHOICE_GAP;
                let y_off = ((ctrl_rect.h - total_h) * 0.5).max(0.0);
                for item in packed.placed {
                    let is_sel = item.index == *selected;
                    let pill_y = ctrl_rect.y + y_off + item.y;
                    let pill_r = Rect::new(
                        ctrl_rect.x + item.x,
                        pill_y,
                        item.w.min((ctrl_rect.w - item.x).max(16.0)),
                        packed.pill_h.min((ctrl_rect.bottom() - pill_y).max(12.0)),
                    );
                    draw_choice_pill(
                        dl,
                        pill_r,
                        &options[item.index],
                        is_sel,
                        packed.font_size,
                        metrics,
                        theme,
                    );
                }
            }
        }
        FormControlView::ContinuousBar {
            norm,
            default_norm,
            bipolar,
        } => {
            let val_w = (metrics.text_width(&row.value_label, metrics.font.small) + 6.0).clamp(
                FORM_BAR_VAL_MIN_W,
                (ctrl_rect.w * FORM_BAR_VAL_MAX_RATIO).max(FORM_BAR_VAL_MIN_W),
            );
            let bar_w = (ctrl_rect.w - val_w - 10.0).max(24.0);
            draw_norm_gauge(
                dl,
                Rect::new(
                    ctrl_rect.x,
                    ctrl_rect.y + (ctrl_rect.h - FORM_BAR_H) * 0.5,
                    bar_w,
                    FORM_BAR_H,
                ),
                NormGaugeSpec {
                    base_norm: *norm,
                    effective_norm: *norm,
                    default_norm: Some(*default_norm),
                    bipolar: *bipolar,
                    accent: theme.accent.focus,
                    emissive: 0.0,
                },
                theme,
            );
            draw_fitted_text(
                dl,
                Rect::new(ctrl_rect.right() - val_w, ctrl_rect.y, val_w, ctrl_rect.h),
                &row.value_label,
                metrics.font.small,
                true,
                theme.text.primary,
                TextAlign::Right,
                metrics,
            );
        }
        FormControlView::PopupList { .. } => {
            let (bg, border, text_col) = if row.focused {
                let (b, br, t) = theme.pill_colors(theme.accent.focus, true);
                (b, br.with_alpha(0.75), t)
            } else {
                (
                    theme.surface.recessed.with_alpha(0.85),
                    theme.border.subtle.mix(theme.border.hairline, 0.55),
                    theme.text.primary,
                )
            };
            dl.panel(ctrl_rect, bg, border, theme.radii.pill, 1.0, 0.0);
            let chev_sz = 9.0;
            let chev_y = ctrl_rect.y + (ctrl_rect.h - chev_sz) * 0.5;
            let chev_col = if row.focused {
                theme.accent.focus
            } else {
                theme.text.muted
            };
            dl.icon(
                Rect::new(ctrl_rect.x + 8.0, chev_y, chev_sz, chev_sz),
                IconId::ChevronLeft,
                chev_col,
                0.0,
                0.0,
            );
            dl.icon(
                Rect::new(ctrl_rect.right() - 8.0 - chev_sz, chev_y, chev_sz, chev_sz),
                IconId::ChevronRight,
                chev_col,
                0.0,
                0.0,
            );
            draw_fitted_text(
                dl,
                ctrl_rect.inset(22.0, 0.0),
                &row.value_label,
                metrics.font.small,
                row.focused,
                text_col,
                TextAlign::Center,
                metrics,
            );
        }
        FormControlView::TextPath { text, editing } => {
            let (bg, border, text_col) = if *editing {
                let (b, br, t) = theme.pill_colors(theme.accent.edit, true);
                (b, br, t)
            } else {
                (
                    theme.surface.recessed.with_alpha(0.85),
                    theme.border.subtle.mix(theme.border.hairline, 0.55),
                    if text.is_empty() {
                        theme.text.muted
                    } else {
                        theme.text.primary
                    },
                )
            };
            dl.panel(
                ctrl_rect,
                bg,
                border,
                theme.radii.pill,
                if *editing { 1.25 } else { 1.0 },
                0.0,
            );
            let inner = ctrl_rect.inset(10.0, 0.0);
            let shown = if *editing {
                format!("{text}▌")
            } else if text.is_empty() {
                "(none)".into()
            } else if text.contains('/') || text.contains('\\') {
                trim_path_tail(text, metrics.max_chars(inner.w, metrics.font.small))
            } else {
                fit_text(text, inner.w, metrics.font.small, metrics)
            };
            if !shown.is_empty() {
                dl.text(
                    inner,
                    shown,
                    metrics.font.small,
                    *editing,
                    text_col,
                    TextAlign::Left,
                );
            }
        }
        FormControlView::Trigger { action_label } => {
            let (bg, border, text_col) = if row.focused {
                let (b, br, t) = theme.pill_colors(theme.accent.focus, true);
                (b, br.with_alpha(0.85), t)
            } else {
                let (b, br, t) = theme.pill_colors(theme.accent.focus, false);
                (b, br.with_alpha(0.55), t)
            };
            dl.panel(ctrl_rect, bg, border, theme.radii.pill, 1.0, 0.0);
            draw_fitted_text(
                dl,
                ctrl_rect.inset(8.0, 0.0),
                action_label,
                metrics.font.small,
                true,
                text_col,
                TextAlign::Center,
                metrics,
            );
        }
    }
}

/// Render inline semantic Theme palette swatch chips (`Cadence Dark`, `Midnight Neon`,
/// `Studio Light`) inside the Settings `[1] Theme & UI` Theme selector row.
fn draw_theme_swatch_choices(
    dl: &mut DisplayList,
    ctrl_rect: Rect,
    options: &[String],
    selected: usize,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let gap = 6.0;
    let seg_w = ((ctrl_rect.w - gap * (options.len().saturating_sub(1) as f32))
        / options.len() as f32)
        .max(48.0);
    for (i, opt) in options.iter().enumerate() {
        let is_sel = i == selected;
        let pill_r = Rect::new(
            ctrl_rect.x + i as f32 * (seg_w + gap),
            ctrl_rect.y,
            seg_w,
            ctrl_rect.h,
        );
        let (bg, border, text_col) = if is_sel {
            let (b, br, t) = theme.pill_colors(theme.accent.focus, true);
            (b, br.with_alpha(0.85), t)
        } else {
            (
                theme.surface.recessed.with_alpha(0.82),
                theme.border.subtle.mix(theme.border.hairline, 0.55),
                theme.text.secondary,
            )
        };
        dl.panel(
            pill_r,
            bg,
            border,
            theme.radii.pill,
            if is_sel { 1.25 } else { 1.0 },
            0.0,
        );

        let mut tx = pill_r.x + 8.0;
        if let Some(tid) = match_theme_id_label(opt) {
            let sub_t = Theme::from_id(tid);
            let sw_rect = Rect::new(
                tx,
                pill_r.y + (pill_r.h - FORM_SWATCH_H) * 0.5,
                FORM_SWATCH_W,
                FORM_SWATCH_H,
            );
            dl.panel(
                sw_rect,
                sub_t.surface.canvas,
                sub_t.border.hairline,
                3.0,
                1.0,
                0.0,
            );
            let inner = sw_rect.inset(2.0, 2.0);
            let bar_w = ((inner.w - 2.0) / 3.0).max(2.0);
            let swatches = [
                sub_t.surface.canvas.mix(sub_t.surface.elevated, 0.35),
                sub_t.accent.focus,
                sub_t.accent.edit,
            ];
            for (si, col) in swatches.into_iter().enumerate() {
                dl.rounded(
                    Rect::new(inner.x + si as f32 * (bar_w + 1.0), inner.y, bar_w, inner.h),
                    col,
                    1.0,
                );
            }
            tx = sw_rect.right() + FORM_SWATCH_GAP;
        }

        let avail_w = (pill_r.right() - 8.0 - tx).max(12.0);
        draw_fitted_text(
            dl,
            Rect::new(tx, pill_r.y, avail_w, pill_r.h),
            opt,
            metrics.font.small,
            is_sel,
            text_col,
            TextAlign::Left,
            metrics,
        );
    }
}

fn draw_choice_pill(
    dl: &mut DisplayList,
    rect: Rect,
    label: &str,
    selected: bool,
    font_size: f32,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let (bg, border, text_col) = if selected {
        let (b, br, t) = theme.pill_colors(theme.accent.focus, true);
        (b, br.with_alpha(0.80), t)
    } else {
        (
            theme.surface.recessed.with_alpha(0.80),
            theme.border.subtle.mix(theme.border.hairline, 0.50),
            theme.text.secondary,
        )
    };
    dl.panel(
        rect,
        bg,
        border,
        theme.radii.pill,
        if selected { 1.25 } else { 1.0 },
        0.0,
    );
    draw_fitted_text(
        dl,
        rect.inset(4.0, 0.0),
        label,
        font_size,
        selected,
        text_col,
        TextAlign::Center,
        metrics,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_filter_list(
    dl: &mut DisplayList,
    rect: Rect,
    query: &str,
    query_focused: bool,
    scope_tabs: &[String],
    active_scope: usize,
    items: &[FilterItemView],
    selected: usize,
    auto_audition: bool,
    show_audition_badge: bool,
    wrap_subtitles: bool,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }

    // 1. Glass search input bar with grammatically accurate singular/plural item counter.
    let search_rect = Rect::new(rect.x, rect.y, rect.w, SEARCH_BAR_H);
    let search_border = if query_focused {
        theme.accent.focus
    } else {
        theme.border.subtle.mix(theme.border.hairline, 0.65)
    };
    dl.panel(
        search_rect,
        theme.surface.recessed,
        search_border,
        SEARCH_BAR_RADIUS,
        if query_focused { 1.25 } else { 1.0 },
        0.0,
    );
    dl.push_hit(
        HitTarget::SheetControl {
            kind: SHEET_HIT_SEARCH,
            index: 0,
        },
        HitShape::Rect(search_rect),
    );

    let count_str = pluralize(items.len(), "item", "items");
    let count_w = (metrics.text_width(&count_str, metrics.font.small) + 8.0).max(64.0);
    let prompt = if query_focused {
        if query.is_empty() {
            "/ Type to filter…▌".to_string()
        } else {
            format!("/ {query}▌")
        }
    } else if query.is_empty() {
        "/ Press / to filter…".to_string()
    } else {
        format!("/ {query}")
    };
    draw_fitted_text(
        dl,
        Rect::new(
            search_rect.x + SEARCH_BAR_PAD_X,
            search_rect.y,
            (search_rect.w - count_w - SEARCH_BAR_PAD_X * 2.0 - 8.0).max(20.0),
            SEARCH_BAR_H,
        ),
        &prompt,
        metrics.font.body,
        !query.is_empty(),
        if query.is_empty() {
            theme.text.muted
        } else {
            theme.text.primary
        },
        TextAlign::Left,
        metrics,
    );
    dl.text(
        Rect::new(
            search_rect.right() - count_w - SEARCH_BAR_PAD_X,
            search_rect.y,
            count_w,
            SEARCH_BAR_H,
        ),
        &count_str,
        metrics.font.small,
        false,
        theme.text.muted,
        TextAlign::Right,
    );

    let mut y = search_rect.bottom() + 10.0;

    // 2. Scope/category chips + Browser-only `AUDITION` toggle pill.
    if !scope_tabs.is_empty() || show_audition_badge {
        let mut first_line_right = rect.right();
        if show_audition_badge {
            let aud_lbl = if auto_audition {
                "AUDITION ON"
            } else {
                "AUDITION OFF"
            };
            let aud_font = metrics.font.caption;
            let icon_sz = 10.0;
            let aw = (metrics.text_width(aud_lbl, aud_font)
                + icon_sz
                + 5.0
                + FORM_CHOICE_PAD_X * 2.0
                + TEXT_SLACK_PX)
                .ceil();
            if rect.w > aw + 16.0 {
                let aud_rect = Rect::new(rect.right() - aw, y, aw, SCOPE_CHIP_H);
                let (bg, border, text_col) = if auto_audition {
                    let (b, br, t) = theme.pill_colors(theme.accent.audition, true);
                    (b, br.with_alpha(0.80), t)
                } else {
                    (
                        theme.surface.recessed.with_alpha(0.85),
                        theme.border.subtle.mix(theme.border.hairline, 0.55),
                        theme.text.muted,
                    )
                };
                dl.panel(aud_rect, bg, border, theme.radii.pill, 1.0, 0.0);
                let ic = if auto_audition {
                    IconId::Speaker
                } else {
                    IconId::SpeakerMuted
                };
                dl.icon(
                    Rect::new(
                        aud_rect.x + FORM_CHOICE_PAD_X,
                        aud_rect.y + (aud_rect.h - icon_sz) * 0.5,
                        icon_sz,
                        icon_sz,
                    ),
                    ic,
                    if auto_audition {
                        theme.accent.audition
                    } else {
                        theme.text.muted
                    },
                    0.0,
                    0.0,
                );
                let tx = aud_rect.x + FORM_CHOICE_PAD_X + icon_sz + 5.0;
                dl.text(
                    Rect::new(
                        tx,
                        aud_rect.y,
                        (aud_rect.right() - FORM_CHOICE_PAD_X - tx).max(0.0),
                        aud_rect.h,
                    ),
                    aud_lbl,
                    aud_font,
                    auto_audition,
                    text_col,
                    TextAlign::Left,
                );
                dl.push_hit(
                    HitTarget::SheetControl {
                        kind: SHEET_HIT_AUDITION_TOGGLE,
                        index: 0,
                    },
                    HitShape::Rect(aud_rect),
                );
                first_line_right = aud_rect.x - 8.0;
            }
        }

        let mut sx = rect.x;
        let mut cur_y = y;
        let mut on_first_line = true;
        let chip_font = metrics.font.caption;
        for (idx, sc) in scope_tabs.iter().enumerate() {
            let active = idx == active_scope;
            let w = measure_pill_w(sc, chip_font, FORM_CHOICE_PAD_X + 1.0, metrics).min(rect.w);
            let limit = if on_first_line {
                first_line_right
            } else {
                rect.right()
            };
            if sx > rect.x && sx + w > limit + 0.5 {
                sx = rect.x;
                cur_y += SCOPE_CHIP_H + SCOPE_LINE_GAP;
                on_first_line = false;
            }
            let chip_rect = Rect::new(sx, cur_y, w, SCOPE_CHIP_H);
            draw_choice_pill(dl, chip_rect, sc, active, chip_font, metrics, theme);
            dl.push_hit(
                HitTarget::SheetControl {
                    kind: SHEET_HIT_SCOPE_TAB,
                    index: idx as u32,
                },
                HitShape::Rect(chip_rect),
            );
            sx += w + SCOPE_PILL_GAP;
        }
        y = cur_y + SCOPE_CHIP_H + 10.0;
    }

    // 3. Filtered item list (wrapped zero-ellipsis rows on SinglePane; crisp fixed rows on SplitPane).
    let list_rect = Rect::new(rect.x, y, rect.w, (rect.bottom() - y).max(0.0));
    if items.is_empty() {
        draw_fitted_text(
            dl,
            list_rect,
            "No matching entries.",
            metrics.font.body,
            false,
            theme.text.muted,
            TextAlign::Center,
            metrics,
        );
        return;
    }

    if wrap_subtitles {
        draw_wrapped_filter_rows(dl, list_rect, items, selected, metrics, theme);
    } else {
        draw_compact_filter_rows(dl, list_rect, items, selected, metrics, theme);
    }
}

fn measure_badge_w(badge: &str, metrics: &UiMetrics) -> f32 {
    if badge.is_empty() {
        0.0
    } else {
        measure_pill_w(
            badge,
            metrics.font.caption,
            FORM_CHOICE_PAD_X + 1.0,
            metrics,
        )
        .min(FILTER_BADGE_MAX_W)
    }
}

fn draw_wrapped_filter_rows(
    dl: &mut DisplayList,
    list_rect: Rect,
    items: &[FilterItemView],
    selected: usize,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let sub_font = metrics.font.small;
    let sub_line_h = metrics.line_height(sub_font);

    let row_layouts: Vec<(f32, f32, usize)> = items
        .iter()
        .map(|item| {
            let bw = measure_badge_w(&item.badge, metrics);
            let badge_space = if bw > 0.0 { bw + 12.0 } else { 0.0 };
            let text_w = (list_rect.w - FILTER_ROW_PAD_X * 2.0 - badge_space).max(60.0);
            let max_cols = metrics.max_chars(text_w, sub_font).max(1);
            let lines = if item.subtitle.is_empty() {
                0
            } else {
                estimate_wrapped_lines(&item.subtitle, max_cols, FILTER_MAX_SUBTITLE_WRAP_LINES)
                    .max(FILTER_MIN_SUBTITLE_WRAP_LINES)
            };
            let sub_h = lines as f32 * sub_line_h;
            let total_h = (FILTER_ROW_PAD_Y * 2.0
                + FILTER_TITLE_H
                + if lines > 0 {
                    FILTER_TITLE_SUB_GAP + sub_h
                } else {
                    0.0
                })
            .ceil();
            (total_h, bw, lines)
        })
        .collect();

    // Scroll window keeping `selected` comfortably visible inside `list_rect.h`.
    let sel = selected.min(items.len() - 1);
    let mut start = 0_usize;
    loop {
        let mut used = 0.0_f32;
        for &(h, _, _) in &row_layouts[start..=sel] {
            if used > 0.0 {
                used += FILTER_ROW_GAP;
            }
            used += h;
        }
        if used <= list_rect.h || start >= sel {
            break;
        }
        start += 1;
    }

    let mut ry = list_rect.y;
    for (idx, (item, &(row_h, bw, lines))) in
        items.iter().zip(row_layouts.iter()).enumerate().skip(start)
    {
        if ry + row_h > list_rect.bottom() + 0.5 && ry > list_rect.y {
            break;
        }
        let r = Rect::new(
            list_rect.x,
            ry,
            list_rect.w,
            row_h.min((list_rect.bottom() - ry).max(20.0)),
        );
        draw_glass_row_bg(dl, r, item.selected, theme.accent.focus, theme);

        let mut right_x = r.right() - FILTER_ROW_PAD_X;
        if bw > 0.0 {
            right_x -= bw;
            let badge_r = Rect::new(
                right_x,
                r.y + FILTER_ROW_PAD_Y,
                bw,
                FILTER_BADGE_H.min(r.h - 4.0),
            );
            draw_choice_pill(
                dl,
                badge_r,
                &item.badge,
                item.selected,
                metrics.font.caption,
                metrics,
                theme,
            );
            right_x -= 12.0;
        }

        let text_x = r.x + FILTER_ROW_PAD_X;
        let text_w = (right_x - text_x).max(24.0);
        draw_fitted_text(
            dl,
            Rect::new(text_x, r.y + FILTER_ROW_PAD_Y, text_w, FILTER_TITLE_H),
            &item.title,
            metrics.font.body,
            true,
            theme.text.primary,
            TextAlign::Left,
            metrics,
        );
        if lines > 0 {
            let sub_y = r.y + FILTER_ROW_PAD_Y + FILTER_TITLE_H + FILTER_TITLE_SUB_GAP;
            let sub_h = (r.bottom() - FILTER_ROW_PAD_Y - sub_y).max(sub_line_h);
            // Zero-ellipsis multi-line word-wrapped Slug text directly via `dl.text`.
            dl.text(
                Rect::new(text_x, sub_y, text_w, sub_h),
                &item.subtitle,
                sub_font,
                false,
                if item.selected {
                    theme.text.secondary
                } else {
                    theme.text.muted
                },
                TextAlign::Left,
            );
        }

        dl.push_hit(
            HitTarget::SheetControl {
                kind: SHEET_HIT_FILTER_ROW,
                index: idx as u32,
            },
            HitShape::Rect(r),
        );
        ry += row_h + FILTER_ROW_GAP;
    }
}

fn draw_compact_filter_rows(
    dl: &mut DisplayList,
    list_rect: Rect,
    items: &[FilterItemView],
    selected: usize,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    let vis = ((list_rect.h / (FILTER_FIXED_ROW_H + FILTER_ROW_GAP)).floor() as usize).max(1);
    let start = centered_window_start(selected, items.len(), vis);

    for (vi, item) in items.iter().skip(start).take(vis).enumerate() {
        let ry = list_rect.y + vi as f32 * (FILTER_FIXED_ROW_H + FILTER_ROW_GAP);
        let r = Rect::new(list_rect.x, ry, list_rect.w, FILTER_FIXED_ROW_H);
        draw_glass_row_bg(dl, r, item.selected, theme.accent.focus, theme);

        let mut right_x = r.right() - FILTER_ROW_PAD_X;
        let bw = measure_badge_w(&item.badge, metrics);
        if bw > 0.0 {
            right_x -= bw;
            let badge_r = Rect::new(
                right_x,
                r.y + (r.h - FILTER_BADGE_H) * 0.5,
                bw,
                FILTER_BADGE_H,
            );
            draw_choice_pill(
                dl,
                badge_r,
                &item.badge,
                item.selected,
                metrics.font.caption,
                metrics,
                theme,
            );
            right_x -= 10.0;
        }

        let text_x = r.x + FILTER_ROW_PAD_X;
        let text_w = (right_x - text_x).max(24.0);
        draw_fitted_text(
            dl,
            Rect::new(text_x, r.y + 4.0, text_w, 19.0),
            &item.title,
            metrics.font.body,
            true,
            theme.text.primary,
            TextAlign::Left,
            metrics,
        );

        let sub_display = if item.subtitle.starts_with('/')
            || item.subtitle.starts_with('~')
            || item.subtitle.contains(":\\")
        {
            trim_path_tail(
                &item.subtitle,
                metrics.max_chars((text_w - TEXT_SLACK_PX).max(0.0), metrics.font.small),
            )
        } else {
            fit_text(&item.subtitle, text_w, metrics.font.small, metrics)
        };
        if !sub_display.is_empty() {
            dl.text(
                Rect::new(text_x, r.y + 23.0, text_w, 16.0),
                sub_display,
                metrics.font.small,
                false,
                if item.selected {
                    theme.text.secondary
                } else {
                    theme.text.muted
                },
                TextAlign::Left,
            );
        }

        dl.push_hit(
            HitTarget::SheetControl {
                kind: SHEET_HIT_FILTER_ROW,
                index: (start + vi) as u32,
            },
            HitShape::Rect(r),
        );
    }
}

/// Render the centered dirty-state [`ConfirmView`] floating glass modal with
/// `Confirm [y / Enter]`, optional `Save & Continue [s]`, and `Cancel [n / Esc]` action pills.
pub fn draw_confirm_modal(
    dl: &mut DisplayList,
    viewport: Rect,
    confirm: &ConfirmView,
    metrics: &UiMetrics,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }
    let btn_font = metrics.font.small;

    dl.with_clip(viewport, |dl| {
        dl.fill(viewport, theme.scrim(1.0));
        dl.push_hit(HitTarget::ModalBackdrop, HitShape::Rect(viewport));

        let save_w = confirm
            .save_and_continue_label
            .as_deref()
            .map_or(0.0, |lbl| {
                measure_pill_w(lbl, btn_font, CONFIRM_BTN_PAD_X, metrics)
            });
        let confirm_w =
            measure_pill_w(&confirm.confirm_label, btn_font, CONFIRM_BTN_PAD_X, metrics);
        let cancel_w = measure_pill_w(&confirm.cancel_label, btn_font, CONFIRM_BTN_PAD_X, metrics);

        let btn_count = if save_w > 0.0 { 3.0 } else { 2.0 };
        let buttons_row_w = save_w + confirm_w + cancel_w + CONFIRM_BTN_GAP * (btn_count - 1.0);
        let min_needed_w = (buttons_row_w + CONFIRM_PAD_X * 2.0 + 16.0).max(CONFIRM_MIN_W);

        let avail_w = (viewport.w - STAGE_MARGIN_PX).max(280.0);
        let mw = (viewport.w * CONFIRM_W_RATIO)
            .max(min_needed_w)
            .min(CONFIRM_MAX_W.max(min_needed_w))
            .min(avail_w);
        let mh = CONFIRM_BASE_H.min((viewport.h - STAGE_MARGIN_PX).max(120.0));
        let modal = Rect::new(
            (viewport.x + (viewport.w - mw) * 0.5).round(),
            (viewport.y + (viewport.h - mh) * 0.5).round(),
            mw.round(),
            mh.round(),
        );

        let rim_color = theme
            .subtle_border(theme.accent.warning_key)
            .with_alpha(0.62);
        draw_glass_stage(dl, modal, rim_color, theme);
        dl.push_hit(
            HitTarget::SheetControl {
                kind: SHEET_HIT_CARD,
                index: 0,
            },
            HitShape::Rect(modal),
        );

        let inner = modal.inset(CONFIRM_PAD_X, CONFIRM_PAD_Y);

        // Header with crisp vector Warning icon + bold title.
        let icon_rect = Rect::new(inner.x, inner.y + 4.0, CONFIRM_ICON_SIZE, CONFIRM_ICON_SIZE);
        dl.icon(
            icon_rect,
            IconId::Warning,
            theme.accent.warning_key,
            0.0,
            0.0,
        );
        draw_fitted_text(
            dl,
            Rect::new(
                icon_rect.right() + 8.0,
                inner.y,
                (inner.w - CONFIRM_ICON_SIZE - 8.0).max(20.0),
                24.0,
            ),
            &confirm.title,
            metrics.font.title,
            true,
            theme.text.primary,
            TextAlign::Left,
            metrics,
        );

        // Top-aligned multi-line wrapped confirmation body copy.
        let msg_y = inner.y + 36.0;
        let avail_msg_h = (inner.bottom() - CONFIRM_BTN_H - 14.0 - msg_y).max(22.0);
        let msg_line_h = metrics.line_height(metrics.font.body);
        let msg_cols = metrics.max_chars(inner.w, metrics.font.body).max(1);
        let msg_max_lines = (avail_msg_h / msg_line_h).floor().max(1.0) as usize;
        let msg_lines = estimate_wrapped_lines(&confirm.message, msg_cols, msg_max_lines);
        let msg_h = (msg_lines as f32 * msg_line_h + 2.0).min(avail_msg_h);
        dl.text(
            Rect::new(inner.x, msg_y, inner.w, msg_h),
            &confirm.message,
            metrics.font.body,
            false,
            theme.text.secondary,
            TextAlign::Left,
        );

        // Spaced action pills aligned right-to-left:
        // [Cancel [n / Esc]]  [Quit [y / Enter]]  [Save & Continue [s]]
        let btn_y = inner.bottom() - CONFIRM_BTN_H;
        let mut rx = inner.right();

        if let Some(save_lbl) = &confirm.save_and_continue_label {
            rx -= save_w;
            let save_rect = Rect::new(rx, btn_y, save_w, CONFIRM_BTN_H);
            let mut save_st = PillStyle::solid_accent(theme.accent.focus, 0.0, theme);
            save_st.font_size = btn_font;
            save_st.pad_x = CONFIRM_BTN_PAD_X;
            draw_pill_ui(dl, save_rect, save_lbl, save_st, metrics);
            dl.push_hit(
                HitTarget::SheetControl {
                    kind: CONFIRM_HIT_SAVE_AND_CONTINUE,
                    index: 0,
                },
                HitShape::Rect(save_rect),
            );
            rx -= CONFIRM_BTN_GAP;
        }

        rx -= confirm_w;
        let confirm_rect = Rect::new(rx, btn_y, confirm_w, CONFIRM_BTN_H);
        let (c_bg, c_border, c_text) = theme.pill_colors(theme.accent.warning_key, true);
        let confirm_st = PillStyle {
            fill: c_bg,
            border: c_border.with_alpha(0.85),
            text_color: c_text,
            font_size: btn_font,
            bold: true,
            radius: theme.radii.pill,
            border_width: 1.0,
            emissive: 0.0,
            pad_x: CONFIRM_BTN_PAD_X,
        };
        draw_pill_ui(
            dl,
            confirm_rect,
            &confirm.confirm_label,
            confirm_st,
            metrics,
        );
        dl.push_hit(HitTarget::ConfirmAction(true), HitShape::Rect(confirm_rect));
        rx -= CONFIRM_BTN_GAP;

        rx -= cancel_w;
        let cancel_rect = Rect::new(rx, btn_y, cancel_w, CONFIRM_BTN_H);
        let mut cancel_st = PillStyle::subtle(theme);
        cancel_st.font_size = btn_font;
        cancel_st.pad_x = CONFIRM_BTN_PAD_X;
        draw_pill_ui(dl, cancel_rect, &confirm.cancel_label, cancel_st, metrics);
        dl.push_hit(HitTarget::ConfirmAction(false), HitShape::Rect(cancel_rect));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::AudioTelemetry;
    use cadence_app::{Action, App, ConfirmAction, KeySequence, KeyStep, MemoryHostIo};
    use std::sync::Arc;

    fn press(app: &mut App, steps: &[&str]) {
        let seq = KeySequence::from_steps(steps.iter().map(|s| KeyStep::stroke(*s)))
            .expect("valid key sequence");
        app.handle_key_sequence(&seq);
    }

    #[test]
    fn sample_rate_and_buffer_size_pack_on_single_row_at_1440p() {
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let metrics = UiMetrics::for_family(
            vp,
            crate::metrics::UI_SCALE_DEFAULT,
            cadence_app::view::prelude::FontFamily::default(),
        );
        let split_w = (vp.w * SPLIT_PANE_W_RATIO).clamp(SPLIT_PANE_MIN_W, SPLIT_PANE_MAX_W);
        let left_inner_w = (split_w * SPLIT_LEFT_RATIO).round() - STAGE_PAD_X * 2.0;
        let ctrl_w = form_ctrl_width(left_inner_w, FORM_LABEL_MIN_W);

        let sr_opts: Vec<String> = ["Auto", "44.1k", "48k", "88.2k", "96k", "176.4k", "192k"]
            .into_iter()
            .map(String::from)
            .collect();
        let sr_packed = pack_segmented_choices(&sr_opts, ctrl_w, &metrics);
        assert_eq!(
            sr_packed.lines, 1,
            "Sample Rate choices must fit cleanly on 1 row"
        );

        let buf_opts: Vec<String> = ["Auto", "64", "128", "256", "512", "1024", "2048"]
            .into_iter()
            .map(String::from)
            .collect();
        let buf_packed = pack_segmented_choices(&buf_opts, ctrl_w, &metrics);
        assert_eq!(
            buf_packed.lines, 1,
            "Buffer Size choices must fit cleanly on 1 row"
        );
    }

    #[test]
    fn sheets_and_confirm_co_emit_hit_targets_for_scrim_tabs_rows_and_buttons() {
        let io = Arc::new(MemoryHostIo::new("/virtual"));
        let mut app = App::with_host_io(io);
        let tel = AudioTelemetry::default();
        let theme = Theme::cadence_dark();
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let ui = UiMetrics::for_family(
            vp,
            crate::metrics::UI_SCALE_DEFAULT,
            cadence_app::view::prelude::FontFamily::default(),
        );

        // 1. Settings SinglePane with tabs + form rows
        press(&mut app, &["g", ","]);
        let vw = app.workspace_view(&tel);
        let sheet = vw.sheet.as_ref().expect("Settings sheet");
        let mut dl = DisplayList::new(vp.w, vp.h, 1.0);
        dl.begin_overlay();
        draw_sheet_modal(&mut dl, vp, sheet, &ui, &theme);

        assert_eq!(dl.hit_test(8.0, 8.0), Some(HitTarget::ModalBackdrop));
        assert!(dl.hits.regions().iter().any(|r| {
            r.target
                == HitTarget::SheetControl {
                    kind: SHEET_HIT_TAB,
                    index: 0,
                }
        }));
        assert!(dl.hits.regions().iter().any(|r| {
            r.target
                == HitTarget::SheetControl {
                    kind: SHEET_HIT_FORM_ROW,
                    index: 0,
                }
        }));
        assert_eq!(dl.clip_depth(), 1);
        press(&mut app, &["Esc"]);

        // 2. Dirty Confirm with Save & Continue [s] + Confirm + Cancel hit targets
        app.apply(Action::SetTempo { bpm: 130.0 }).unwrap();
        let _ = app.request_destructive(ConfirmAction::Quit);
        let vw2 = app.workspace_view(&tel);
        let confirm = vw2.confirm.as_ref().expect("Confirm dialog");
        assert!(confirm.save_and_continue_label.is_some());

        let mut dl2 = DisplayList::new(vp.w, vp.h, 1.0);
        dl2.begin_overlay();
        draw_confirm_modal(&mut dl2, vp, confirm, &ui, &theme);

        assert_eq!(dl2.hit_test(8.0, 8.0), Some(HitTarget::ModalBackdrop));
        for target in [
            HitTarget::ConfirmAction(true),
            HitTarget::ConfirmAction(false),
            HitTarget::SheetControl {
                kind: CONFIRM_HIT_SAVE_AND_CONTINUE,
                index: 0,
            },
        ] {
            let rect = dl2
                .hits
                .regions()
                .iter()
                .find_map(|r| match r.shape {
                    HitShape::Rect(rc) if r.target == target => Some(rc),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing confirm hit target {target:?}"));
            let [cx, cy] = rect.center();
            assert_eq!(dl2.hit_test(cx, cy), Some(target));
        }
        assert_eq!(dl2.clip_depth(), 1);
    }
}
