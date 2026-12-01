//! Centered `70% × 68%` (capped `980 × 620 px`) Floating Stage Glass Dual-Pane `Sheet`
//! (`Header` category tabs + `55%` `TaggedForm` / `FilterList` + `45%` `SheetPreview`).

use super::sheet_preview::draw_sheet_preview;
use crate::display::{centered_window_start, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_norm_gauge, draw_pill, draw_safe_tag, measure_pill_width,
    truncate_mono_path, CardFrameSpec, NormGaugeSpec, PillStyle,
};
use cadence_app::view::{FilterItemView, FormControlView, FormRowView, SheetBodyView, SheetView};

/// Render the centered Dual-Pane `SheetView` modal over a dimmed full-viewport scrim.
pub fn draw_sheet_modal(dl: &mut DisplayList, viewport: Rect, sheet: &SheetView, theme: &Theme) {
    if viewport.is_empty() {
        return;
    }
    dl.push_clip(viewport);
    dl.fill(viewport, theme.surface.overlay_scrim);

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
            border: theme.border.focused,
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

    dl.push_clip(left_pane.inset(12.0, 10.0));
    match &sheet.body {
        SheetBodyView::TaggedForm {
            rows,
            focused_row,
            inline_edit,
        } => draw_tagged_form(
            dl,
            left_pane.inset(12.0, 10.0),
            rows,
            *focused_row,
            inline_edit.as_deref(),
            theme,
        ),
        SheetBodyView::FilterList {
            query,
            scope_tabs,
            active_scope,
            items,
            selected,
            auto_audition,
        } => draw_filter_list(
            dl,
            left_pane.inset(12.0, 10.0),
            query,
            scope_tabs,
            *active_scope,
            items,
            *selected,
            *auto_audition,
            theme,
        ),
    }
    dl.pop_clip();

    let preview_inner = right_pane.inset(14.0, 12.0);
    dl.push_clip(preview_inner);
    draw_sheet_preview(dl, preview_inner, &sheet.preview, theme);
    dl.pop_clip();

    dl.pop_clip();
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
        if row.focused {
            dl.panel(
                r_rect,
                theme.surface.selection,
                theme.accent.edit,
                theme.radii.pill,
                1.25,
                theme.glow.edit_border * 0.4,
            );
        } else {
            dl.rounded(
                r_rect,
                theme.surface.active_row.with_alpha(0.55),
                theme.radii.pill,
            );
        }

        let tag_s = row.tag.as_char().to_string();
        let tag_w = draw_safe_tag(
            dl,
            r_rect.x + 8.0,
            r_rect.y + 8.0,
            20.0,
            &tag_s,
            row.focused,
            if row.focused {
                theme.accent.edit
            } else {
                theme.accent.focus
            },
            theme,
        );

        let lx = r_rect.x + 8.0 + tag_w + 8.0;
        let label_w = (r_rect.w * 0.26).clamp(84.0, 124.0);
        draw_mono_text(
            dl,
            Rect::new(lx, r_rect.y, label_w, r_rect.h),
            &row.label,
            theme.font.body,
            row.focused,
            theme.text.primary,
            TextAlign::Left,
            theme,
        );

        let ctrl_x = lx + label_w + 8.0;
        let ctrl_rect = Rect::new(
            ctrl_x,
            r_rect.y + 6.0,
            (r_rect.right() - 8.0 - ctrl_x).max(24.0),
            r_rect.h - 12.0,
        );
        draw_form_control(dl, ctrl_rect, row, inline_edit, theme);
    }
}

fn draw_form_control(
    dl: &mut DisplayList,
    rect: Rect,
    row: &FormRowView,
    inline_edit: Option<&str>,
    theme: &Theme,
) {
    if row.focused {
        if let Some(edit_buf) = inline_edit {
            let txt = format!("= {edit_buf}▌");
            draw_pill(
                dl,
                rect,
                &txt,
                PillStyle::badge(theme.accent.edit, theme),
                theme,
            );
            return;
        }
    }

    match &row.control {
        FormControlView::Toggle(on) => {
            let lbl = if *on { "ON" } else { "OFF" };
            let st = if *on {
                PillStyle::solid_accent(theme.accent.playhead, 0.25, theme)
            } else {
                PillStyle::subtle(theme)
            };
            let w = measure_pill_width(lbl, st, theme).max(52.0);
            draw_pill(
                dl,
                Rect::new(rect.right() - w, rect.y, w, rect.h),
                lbl,
                st,
                theme,
            );
        }
        FormControlView::SegmentedChoice { options, selected } => {
            if options.is_empty() {
                return;
            }
            let max_vis = options.len().min(3);
            let win_start = centered_window_start(*selected, options.len(), max_vis);
            let gap = 4.0;
            let seg_w =
                ((rect.w - gap * (max_vis.saturating_sub(1) as f32)) / max_vis as f32).max(24.0);
            for (i, opt) in options.iter().skip(win_start).take(max_vis).enumerate() {
                let is_sel = win_start + i == *selected;
                let st = if is_sel {
                    PillStyle::badge(theme.accent.focus, theme)
                } else {
                    PillStyle::subtle(theme)
                };
                draw_pill(
                    dl,
                    Rect::new(rect.x + i as f32 * (seg_w + gap), rect.y, seg_w, rect.h),
                    opt,
                    st,
                    theme,
                );
            }
        }
        FormControlView::ContinuousBar { norm, default_norm } => {
            let val_w = 72.0_f32.min(rect.w * 0.42);
            let bar_w = (rect.w - val_w - 8.0).max(24.0);
            draw_norm_gauge(
                dl,
                Rect::new(rect.x, rect.y + (rect.h - 8.0) * 0.5, bar_w, 8.0),
                NormGaugeSpec {
                    base_norm: *norm,
                    effective_norm: *norm,
                    default_norm: Some(*default_norm),
                    bipolar: (*default_norm - 0.5).abs() < 0.02,
                    accent: if row.focused {
                        theme.accent.edit
                    } else {
                        theme.accent.focus
                    },
                    emissive: 0.0,
                },
                theme,
            );
            draw_mono_text(
                dl,
                Rect::new(rect.right() - val_w, rect.y, val_w, rect.h),
                &row.value_label,
                theme.font.small,
                true,
                theme.text.primary,
                TextAlign::Right,
                theme,
            );
        }
        FormControlView::PopupList { .. } => {
            let lbl = format!("◂ {} ▸", row.value_label);
            let st = if row.focused {
                PillStyle::badge(theme.accent.edit, theme)
            } else {
                PillStyle::subtle(theme)
            };
            draw_pill(dl, rect, &lbl, st, theme);
        }
        FormControlView::TextPath { text, editing } => {
            let shown = if *editing {
                format!("{text}▌")
            } else if text.is_empty() {
                "(none)".into()
            } else {
                truncate_mono_path(text, rect.w - 14.0, theme.font.small, theme)
            };
            let st = if *editing {
                PillStyle::badge(theme.accent.edit, theme)
            } else {
                PillStyle::subtle(theme)
            };
            draw_pill(dl, rect, &shown, st, theme);
        }
        FormControlView::Trigger { action_label } => {
            let st = if row.focused {
                PillStyle::solid_accent(theme.accent.edit, 0.35, theme)
            } else {
                PillStyle::badge(theme.accent.focus, theme)
            };
            draw_pill(dl, rect, action_label, st, theme);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_filter_list(
    dl: &mut DisplayList,
    rect: Rect,
    query: &str,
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
        theme.accent.focus,
        theme.radii.pill,
        1.25,
        theme.glow.focus_border * 0.4,
    );
    let count_str = format!("{} items", items.len());
    let count_w = 78.0;
    let prompt = if query.is_empty() {
        "/ Type to filter…▌".to_string()
    } else {
        format!("/ {query}▌")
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
        if item.selected {
            dl.panel(
                r,
                theme.surface.selection,
                theme.accent.edit,
                theme.radii.pill,
                1.25,
                theme.glow.edit_border * 0.4,
            );
        } else {
            dl.rounded(
                r,
                theme.surface.active_row.with_alpha(0.55),
                theme.radii.pill,
            );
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
