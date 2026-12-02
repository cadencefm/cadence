//! Centered `70% × 68%` (capped `980 × 620 px`) Floating Stage Glass Dual-Pane `Sheet`
//! (`Header` category tabs + `55%` `TaggedForm` / `FilterList` + `45%` `SheetPreview`).

use super::sheet_preview::draw_sheet_preview;
use crate::display::{centered_window_start, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_pill, draw_safe_tag, measure_pill_width, CardFrameSpec,
    PillStyle,
};
use crate::widgets::studio::{ControlRow, ControlRowKind};
use cadence_app::view::{
    ConfirmView, FilterItemView, FormControlView, FormRowView, SheetBodyView, SheetView,
};

/// Render the centered Dual-Pane `SheetView` modal over a dimmed full-viewport scrim.
pub fn draw_sheet_modal(dl: &mut DisplayList, viewport: Rect, sheet: &SheetView, theme: &Theme) {
    if viewport.is_empty() {
        return;
    }
    dl.with_clip(viewport, |dl| {
        dl.fill(viewport, theme.scrim(1.0));

        let max_w = (viewport.w - 32.0).max(320.0);
        let max_h = (viewport.h - 32.0).max(240.0);
        let sw = (viewport.w * 0.70).clamp(680.0_f32.min(max_w), 980.0_f32.min(max_w));
        let sh = (viewport.h * 0.68).clamp(430.0_f32.min(max_h), 620.0_f32.min(max_h));
        let modal = Rect::new(
            viewport.x + (viewport.w - sw) * 0.5,
            viewport.y + (viewport.h - sh) * 0.5,
            sw,
            sh,
        );

        draw_card_frame(
            dl,
            modal,
            CardFrameSpec {
                fill_top: theme.surface.overlay,
                fill_bottom: theme.surface.elevated,
                border: theme.focus_ring(theme.border.focused),
                border_width: 1.5,
                radius: theme.radii.panel + 2.0,
                emissive: theme.glow.focus_border * 0.9,
                left_rail: None,
                top_rail: Some(theme.accent.focus),
            },
            theme,
        );

        let (header_rect, content_rect) = modal.split_top(46.0);
        draw_sheet_header(dl, header_rect, sheet, theme);
        dl.fill(
            Rect::new(
                modal.x + 1.0,
                header_rect.bottom() - 1.0,
                modal.w - 2.0,
                1.0,
            ),
            theme.border.hairline,
        );

        let left_w = (content_rect.w * 0.55).round();
        let (left_pane, right_pane) = content_rect.split_left(left_w);
        dl.fill(
            Rect::new(
                right_pane.x,
                right_pane.y + 6.0,
                1.0,
                (right_pane.h - 12.0).max(0.0),
            ),
            theme.border.hairline,
        );

        let left_inner = left_pane.inset(12.0, 10.0);
        dl.with_clip(left_inner, |dl| match &sheet.body {
            SheetBodyView::TaggedForm {
                rows,
                focused_row,
                inline_edit,
            } => draw_tagged_form(
                dl,
                left_inner,
                rows,
                *focused_row,
                inline_edit.as_deref(),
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
            } => draw_filter_list(
                dl,
                left_inner,
                query,
                *query_focused,
                scope_tabs,
                *active_scope,
                items,
                *selected,
                *auto_audition,
                theme,
            ),
        });

        let preview_inner = right_pane.inset(14.0, 12.0);
        dl.with_clip(preview_inner, |dl| {
            draw_sheet_preview(dl, preview_inner, &sheet.preview, theme);
        });
    });
}

fn draw_sheet_header(dl: &mut DisplayList, rect: Rect, sheet: &SheetView, theme: &Theme) {
    let pad_x = 14.0;
    let esc_w = draw_safe_tag(
        dl,
        rect.right() - pad_x - 42.0,
        rect.y + 12.0,
        22.0,
        "Esc",
        false,
        theme.text.muted,
        theme,
    );
    let right_limit = rect.right() - pad_x - esc_w - 10.0;

    let title_max_w = (rect.w * 0.30).clamp(120.0, 240.0);
    draw_mono_text(
        dl,
        Rect::new(rect.x + pad_x, rect.y + 8.0, title_max_w, rect.h - 14.0),
        &sheet.title,
        theme.font.title,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );

    let mut tx = rect.x + pad_x + title_max_w + 8.0;
    let tab_h = 26.0;
    let tab_y = rect.y + (rect.h - tab_h) * 0.5 + 1.0;
    for tab in &sheet.tabs {
        let lbl = format!("[{}] {}", tab.index + 1, tab.label);
        let style = if tab.active {
            PillStyle::active_tab(theme.accent.focus, theme)
        } else {
            PillStyle::subtle(theme)
        };
        let w = measure_pill_width(&lbl, style, theme);
        if tx + w > right_limit {
            break;
        }
        draw_pill(dl, Rect::new(tx, tab_y, w, tab_h), &lbl, style, theme);
        tx += w + 6.0;
    }
}

fn draw_tagged_form(
    dl: &mut DisplayList,
    rect: Rect,
    rows: &[FormRowView],
    focused_row: usize,
    inline_edit: Option<&str>,
    theme: &Theme,
) {
    if rows.is_empty() || rect.is_empty() {
        draw_mono_text(
            dl,
            rect,
            "No configurable parameters in this section.",
            theme.font.body,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
        return;
    }

    let row_h = 36.0;
    let gap = 4.0;
    let visible = ((rect.h / (row_h + gap)).floor() as usize).max(1);
    let start = centered_window_start(focused_row, rows.len(), visible);

    for (vis_idx, row) in rows.iter().skip(start).take(visible).enumerate() {
        let ry = rect.y + vis_idx as f32 * (row_h + gap);
        let r_rect = Rect::new(rect.x, ry, rect.w, row_h);
        let tag_s = row.tag.as_char().to_string();
        let kind = if row.focused {
            if let Some(edit_buf) = inline_edit {
                ControlRowKind::InlineEdit { buffer: edit_buf }
            } else {
                form_control_to_row_kind(&row.control, &row.value_label)
            }
        } else {
            form_control_to_row_kind(&row.control, &row.value_label)
        };
        ControlRow {
            tag: Some(&tag_s),
            label: &row.label,
            value_label: &row.value_label,
            selected: row.focused,
            focused: row.focused,
            accent: None,
            kind,
        }
        .draw(dl, r_rect, theme);
    }
}

fn form_control_to_row_kind<'a>(
    control: &'a FormControlView,
    value_label: &'a str,
) -> ControlRowKind<'a> {
    match control {
        FormControlView::Toggle(on) => ControlRowKind::Toggle { on: *on },
        FormControlView::SegmentedChoice { options, selected } => ControlRowKind::Choice {
            options,
            selected: *selected,
        },
        FormControlView::ContinuousBar { norm, default_norm } => ControlRowKind::Bar {
            base_norm: *norm,
            effective_norm: *norm,
            default_norm: Some(*default_norm),
            bipolar: (*default_norm - 0.5).abs() < 0.02,
            modulated: false,
        },
        FormControlView::PopupList { .. } => ControlRowKind::Popup { value: value_label },
        FormControlView::TextPath { text, editing } => ControlRowKind::Text {
            text,
            editing: *editing,
        },
        FormControlView::Trigger { action_label } => ControlRowKind::Trigger { action_label },
    }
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
    theme: &Theme,
) {
    if rect.is_empty() {
        return;
    }
    // 1. Search bar.
    let search_h = 32.0;
    let search_rect = Rect::new(rect.x, rect.y, rect.w, search_h);
    dl.panel(
        search_rect,
        theme.surface.recessed,
        if query_focused {
            theme.accent.focus
        } else {
            theme.border.hairline
        },
        theme.radii.pill,
        if query_focused { 1.25 } else { 1.0 },
        if query_focused {
            theme.glow.focus_border * 0.4
        } else {
            0.0
        },
    );
    let count_str = format!("{} items", items.len());
    let count_w = 78.0;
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
    draw_mono_text(
        dl,
        Rect::new(
            search_rect.x + 10.0,
            search_rect.y,
            (search_rect.w - count_w - 20.0).max(20.0),
            search_h,
        ),
        &prompt,
        theme.font.body,
        !query.is_empty(),
        if query.is_empty() {
            theme.text.muted
        } else {
            theme.text.primary
        },
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(
            search_rect.right() - count_w - 8.0,
            search_rect.y,
            count_w,
            search_h,
        ),
        &count_str,
        theme.font.small,
        false,
        theme.text.secondary,
        TextAlign::Right,
        theme,
    );

    let mut y = search_rect.bottom() + 8.0;

    // 2. Scope tabs (`Project` / `Factory` / `User`) + Auto-Audition indicator.
    if !scope_tabs.is_empty() {
        let scope_h = 24.0;
        let mut sx = rect.x;
        for (idx, sc) in scope_tabs.iter().enumerate() {
            let st = if idx == active_scope {
                PillStyle::badge(theme.accent.focus, theme)
            } else {
                PillStyle::subtle(theme)
            };
            let w = measure_pill_width(sc, st, theme);
            draw_pill(dl, Rect::new(sx, y, w, scope_h), sc, st, theme);
            sx += w + 6.0;
        }
        let aud_lbl = if auto_audition {
            "AUDITION ON"
        } else {
            "AUDITION OFF"
        };
        let aud_st = if auto_audition {
            PillStyle::badge(theme.accent.audition, theme)
        } else {
            PillStyle::subtle(theme)
        };
        let aw = measure_pill_width(aud_lbl, aud_st, theme);
        if rect.right() - aw > sx + 8.0 {
            draw_pill(
                dl,
                Rect::new(rect.right() - aw, y, aw, scope_h),
                aud_lbl,
                aud_st,
                theme,
            );
        }
        y += scope_h + 8.0;
    }

    // 3. Filtered item list.
    let list_rect = Rect::new(rect.x, y, rect.w, (rect.bottom() - y).max(0.0));
    if items.is_empty() {
        draw_mono_text(
            dl,
            list_rect,
            "No matching entries.",
            theme.font.body,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
        return;
    }

    let row_h = 40.0;
    let gap = 4.0;
    let vis = ((list_rect.h / (row_h + gap)).floor() as usize).max(1);
    let start = centered_window_start(selected, items.len(), vis);

    for (vi, item) in items.iter().skip(start).take(vis).enumerate() {
        let ry = list_rect.y + vi as f32 * (row_h + gap);
        let r = Rect::new(list_rect.x, ry, list_rect.w, row_h);
        let (row_bg, row_border, _) = theme.row_colors(item.selected, item.selected);
        if item.selected {
            dl.panel(
                r,
                row_bg,
                row_border,
                theme.radii.pill,
                1.25,
                theme.glow.edit_border * 0.4,
            );
        } else {
            dl.rounded(r, row_bg, theme.radii.pill);
        }

        let mut right_x = r.right() - 8.0;
        if !item.badge.is_empty() {
            let bst = if item.selected {
                PillStyle::badge(theme.accent.edit, theme)
            } else {
                PillStyle::subtle(theme)
            };
            let bw = measure_pill_width(&item.badge, bst, theme).min(110.0);
            right_x -= bw;
            draw_pill(
                dl,
                Rect::new(right_x, r.y + 9.0, bw, 22.0),
                &item.badge,
                bst,
                theme,
            );
            right_x -= 8.0;
        }

        let text_w = (right_x - (r.x + 10.0)).max(24.0);
        draw_mono_text(
            dl,
            Rect::new(r.x + 10.0, r.y + 3.0, text_w, 19.0),
            &item.title,
            theme.font.body,
            true,
            theme.text.primary,
            TextAlign::Left,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(r.x + 10.0, r.y + 21.0, text_w, 16.0),
            &item.subtitle,
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
            theme,
        );
    }
}

/// Render the compact centered dirty-state [`ConfirmView`] modal over a dimmed scrim.
pub fn draw_confirm_modal(
    dl: &mut DisplayList,
    viewport: Rect,
    confirm: &ConfirmView,
    theme: &Theme,
) {
    if viewport.is_empty() {
        return;
    }
    dl.with_clip(viewport, |dl| {
        dl.fill(viewport, theme.scrim(1.0));

        let mw = (viewport.w * 0.42).clamp(360.0_f32.min(viewport.w - 24.0), 500.0);
        let mh = 156.0_f32.min((viewport.h - 24.0).max(110.0));
        let modal = Rect::new(
            viewport.x + (viewport.w - mw) * 0.5,
            viewport.y + (viewport.h - mh) * 0.5,
            mw,
            mh,
        );
        draw_card_frame(
            dl,
            modal,
            CardFrameSpec {
                fill_top: theme.surface.overlay,
                fill_bottom: theme.surface.elevated,
                border: theme.focus_ring(theme.accent.warning_key),
                border_width: 1.6,
                radius: theme.radii.panel + 2.0,
                emissive: 0.0,
                left_rail: None,
                top_rail: Some(theme.accent.warning_key),
            },
            theme,
        );

        let inner = modal.inset(18.0, 14.0);
        draw_mono_text(
            dl,
            Rect::new(inner.x, inner.y, inner.w, 24.0),
            &confirm.title,
            theme.font.title,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
            theme,
        );
        draw_mono_text(
            dl,
            Rect::new(inner.x, inner.y + 34.0, inner.w, 42.0),
            &confirm.message,
            theme.font.body,
            false,
            theme.text.primary,
            TextAlign::Left,
            theme,
        );

        let btn_h = 28.0;
        let btn_y = inner.bottom() - btn_h;
        let confirm_st = PillStyle::solid_accent(theme.accent.warning_key, 0.0, theme);
        let cancel_st = PillStyle::subtle(theme);
        let cw = measure_pill_width(&confirm.confirm_label, confirm_st, theme);
        let nw = measure_pill_width(&confirm.cancel_label, cancel_st, theme);
        draw_pill(
            dl,
            Rect::new(inner.right() - cw, btn_y, cw, btn_h),
            &confirm.confirm_label,
            confirm_st,
            theme,
        );
        draw_pill(
            dl,
            Rect::new(inner.right() - cw - nw - 10.0, btn_y, nw, btn_h),
            &confirm.cancel_label,
            cancel_st,
            theme,
        );
    });
}
