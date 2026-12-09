//! Shared split-pane live-preview browser shell consumed by `PresetBrowserView` and
//! `GrooveBrowserView` (live preview status pill, match count badge, optional category tabs,
//! `/` search bar, scrollable categorized row list with `OverlayHit::Row`, right inspector pane
//! with error banner, and footer hint legend).
use super::{
    draw_modal_sheet, draw_search_bar, draw_vertical_scrollbar, SearchBarSpec, SCROLLBAR_RESERVE_PX,
};
use crate::display::{centered_window_start, trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::{Color, Theme};

pub(super) struct SplitBrowserRowSpec<'a> {
    pub category: &'a str,
    pub category_accent: Color,
    pub category_w: f32,
    pub name: &'a str,
    pub name_ratio: f32,
    pub name_min_w: f32,
    pub name_max_w: f32,
    pub summary: &'a str,
    pub is_original: bool,
    pub selected: bool,
}

pub(super) struct SplitBrowserSpec<'a> {
    pub title: &'a str,
    pub searching: bool,
    pub query: &'a str,
    pub live_preview_name: Option<&'a str>,
    pub original_status_text: &'a str,
    pub count_text: &'a str,
    pub count_min_w: f32,
    pub count_max_w: f32,
    pub categories: &'a [(&'static str, bool)],
    pub search_placeholder: &'a str,
    pub empty_message: &'a str,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub rows: &'a [SplitBrowserRowSpec<'a>],
    pub inspector_ratio: f32,
    pub inspector_min_w: f32,
    pub inspector_max_w: f32,
    pub preview_error: Option<&'a str>,
    pub footer_searching: &'a str,
    pub footer_filtered: &'a str,
    pub footer_normal: &'a str,
}

pub(super) fn draw_split_preview_browser(
    dl: &mut DisplayList,
    rect: Rect,
    spec: &SplitBrowserSpec<'_>,
    theme: &Theme,
    draw_inspector: impl FnOnce(&mut DisplayList, Rect),
) {
    let accent = if spec.searching {
        theme.accent.edit
    } else {
        theme.accent.focus
    };
    let inner = draw_modal_sheet(dl, rect, spec.title, accent, theme);
    dl.with_clip(inner, |dl| {
        let has_cats = !spec.categories.is_empty();
        let (top, rest) = inner.split_top(if has_cats { 86.0 } else { 58.0 });
        let (body, footer) = rest.split_bottom(24.0);
        let cw = theme.char_width(theme.font.small);

        // Row 1: Live preview status pill + match count badge.
        let status_row = Rect::new(top.x, top.y, top.w, 24.0);
        let (pill_text, pill_color, pill_glow) = if let Some(name) = spec.live_preview_name {
            (
                format!("● LIVE PREVIEW: {name}  (non-destructive · Esc restores original)"),
                theme.accent.edit,
                theme.glow.edit_border * 0.40,
            )
        } else {
            (
                spec.original_status_text.to_string(),
                theme.accent.playhead,
                0.16,
            )
        };
        let count_w = (spec.count_text.chars().count() as f32 * cw + 16.0)
            .clamp(spec.count_min_w, spec.count_max_w);
        let (pill_rect, count_rect) = status_row.split_right(count_w);
        let pill_rect = Rect::new(
            pill_rect.x,
            pill_rect.y,
            (pill_rect.w - 8.0).max(0.0),
            pill_rect.h,
        );
        let (pbg, pborder, pfg) = theme.pill_colors(pill_color, true);
        dl.panel(pill_rect, pbg, pborder, theme.radii.badge, 1.1, pill_glow);
        let max_pill = ((pill_rect.w - 16.0) / cw).max(12.0) as usize;
        dl.text(
            pill_rect.inset(8.0, 0.0),
            trim_label(&pill_text, max_pill),
            theme.font.small,
            true,
            pfg,
            TextAlign::Left,
        );
        dl.panel(
            count_rect,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.badge,
            1.0,
            0.0,
        );
        dl.text(
            count_rect,
            spec.count_text,
            theme.font.small,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );

        // Row 2 (optional): Category filter pills (`OverlayHit::Tab`).
        if has_cats {
            let cat_row = Rect::new(top.x, top.y + 29.0, top.w, 22.0);
            dl.with_clip(cat_row, |dl| {
                let mut cx = cat_row.x;
                for (cat_idx, &(label, active)) in spec.categories.iter().enumerate() {
                    let pw = label.chars().count() as f32 * cw + 18.0;
                    if cx + pw > cat_row.right() {
                        break;
                    }
                    let pr = Rect::new(cx, cat_row.y + 1.0, pw, cat_row.h - 2.0);
                    let (cbg, cborder, cfg) = if active {
                        theme.pill_colors(theme.accent.focus, true)
                    } else {
                        (
                            theme.surface.recessed,
                            theme.border.subtle,
                            theme.text.secondary,
                        )
                    };
                    dl.panel(
                        pr,
                        cbg,
                        cborder,
                        theme.radii.badge,
                        if active { 1.2 } else { 1.0 },
                        if active { 0.16 } else { 0.0 },
                    );
                    dl.text(pr, label, theme.font.small, active, cfg, TextAlign::Center);
                    dl.push_hit_rect(pr, HitTarget::Overlay(OverlayHit::Tab(cat_idx)));
                    cx += pw + 6.0;
                }
                let hint_w = (cat_row.right() - cx - 8.0).max(0.0);
                if hint_w >= 120.0 {
                    let hfont = theme.font.small - 1.0;
                    let max_h = (hint_w / theme.char_width(hfont)).floor().max(6.0) as usize;
                    dl.text(
                        Rect::new(cx + 6.0, cat_row.y, hint_w - 6.0, cat_row.h),
                        trim_label("←/→ or Tab: category", max_h),
                        hfont,
                        false,
                        theme.text.muted,
                        TextAlign::Right,
                    );
                }
            });
        }

        // Row 3 (or 2): Shared `/` search bar.
        let search_y = if has_cats { top.y + 57.0 } else { top.y + 30.0 };
        draw_search_bar(
            dl,
            Rect::new(top.x, search_y, top.w, 26.0),
            &SearchBarSpec {
                query: spec.query,
                searching: spec.searching,
                prefix: "/",
                placeholder: spec.search_placeholder,
                filter_suffix: None,
                right_meta: None,
                active_accent: theme.accent.edit,
                filter_accent: theme.accent.focus,
                body_font: false,
                placeholder_when_empty_searching: false,
            },
            theme,
        );

        // Main split: left scrollable item list + right live inspector.
        let body_area = body.inset(0.0, 6.0);
        let inspector_w =
            (body_area.w * spec.inspector_ratio).clamp(spec.inspector_min_w, spec.inspector_max_w);
        let (list_pane, inspector_pane) = body_area.split_right(inspector_w);
        let list_pane = Rect::new(
            list_pane.x,
            list_pane.y,
            (list_pane.w - 10.0).max(0.0),
            list_pane.h,
        );

        dl.panel(
            list_pane,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.pill,
            1.0,
            0.0,
        );
        let list_inner = list_pane.inset(6.0, 6.0);
        dl.with_clip(list_inner, |dl| {
            if spec.rows.is_empty() {
                dl.text(
                    Rect::new(
                        list_inner.x + 8.0,
                        list_inner.y + 12.0,
                        list_inner.w - 16.0,
                        22.0,
                    ),
                    spec.empty_message,
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            } else {
                let row_h = 26.0;
                let visible = ((list_inner.h / row_h).floor() as usize).max(1);
                let total = spec.rows.len();
                let overflows = total > visible;
                let row_w = if overflows {
                    (list_inner.w - SCROLLBAR_RESERVE_PX).max(60.0)
                } else {
                    list_inner.w
                };
                let first = spec.scroll_offset.map_or_else(
                    || centered_window_start(spec.cursor, total, visible),
                    |off| off.min(total.saturating_sub(visible)),
                );
                for (idx, item) in spec.rows.iter().enumerate().skip(first).take(visible) {
                    let y = list_inner.y + (idx - first) as f32 * row_h;
                    let row_rect = Rect::new(list_inner.x, y, row_w, row_h - 2.0);
                    dl.push_hit_rect(row_rect, HitTarget::Overlay(OverlayHit::Row(idx)));
                    let (row_bg, row_border, row_fg) = theme.row_colors(item.selected, false);
                    if item.selected {
                        dl.panel(row_rect, row_bg, row_border, theme.radii.badge, 1.2, 0.14);
                    }
                    let cat_rect = Rect::new(
                        row_rect.x + 4.0,
                        row_rect.y + 3.0,
                        item.category_w,
                        row_rect.h - 6.0,
                    );
                    let (cat_bg, cat_border, cat_fg) =
                        theme.pill_colors(item.category_accent, false);
                    dl.panel(cat_rect, cat_bg, cat_border, theme.radii.badge, 0.8, 0.0);
                    let max_cat = ((item.category_w - 6.0) / cw).max(4.0) as usize;
                    dl.text(
                        cat_rect,
                        trim_label(item.category, max_cat),
                        theme.font.small - 0.5,
                        true,
                        cat_fg,
                        TextAlign::Center,
                    );

                    let name_x = cat_rect.right() + 8.0;
                    let name_w =
                        (row_rect.w * item.name_ratio).clamp(item.name_min_w, item.name_max_w);
                    let max_name = ((name_w - 4.0) / cw).max(6.0) as usize;
                    let name_label = if item.is_original {
                        format!("{} ●", item.name)
                    } else {
                        item.name.to_string()
                    };
                    dl.text(
                        Rect::new(name_x, row_rect.y, name_w, row_rect.h),
                        trim_label(&name_label, max_name),
                        theme.font.small,
                        item.selected,
                        if item.selected {
                            row_fg
                        } else {
                            theme.text.primary
                        },
                        TextAlign::Left,
                    );

                    let sum_x = name_x + name_w + 6.0;
                    let sum_w = (row_rect.right() - sum_x - 6.0).max(0.0);
                    if sum_w > 36.0 {
                        let max_sum = (sum_w / cw).max(4.0) as usize;
                        dl.text(
                            Rect::new(sum_x, row_rect.y, sum_w, row_rect.h),
                            trim_label(item.summary, max_sum),
                            theme.font.small - 0.5,
                            false,
                            if item.selected {
                                theme.text.secondary
                            } else {
                                theme.text.muted
                            },
                            TextAlign::Right,
                        );
                    }
                }
                if overflows {
                    draw_vertical_scrollbar(
                        dl,
                        list_inner,
                        first as f32,
                        visible as f32,
                        total as f32,
                        theme.accent.focus,
                        theme,
                    );
                }
            }
        });

        // Right inspector panel + live preview error banner.
        dl.panel(
            inspector_pane,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.pill,
            1.0,
            0.0,
        );
        let insp_inner = inspector_pane.inset(10.0, 8.0);
        dl.with_clip(insp_inner, |dl| {
            draw_inspector(dl, insp_inner);
            if let Some(err) = spec.preview_error {
                dl.text(
                    Rect::new(insp_inner.x, insp_inner.bottom() - 32.0, insp_inner.w, 30.0),
                    format!("! {err}"),
                    theme.font.small,
                    true,
                    theme.accent.alert,
                    TextAlign::Left,
                );
            }
        });

        // Footer legend.
        let footer_text = if spec.searching {
            spec.footer_searching
        } else if !spec.query.is_empty() {
            spec.footer_filtered
        } else {
            spec.footer_normal
        };
        let max_foot = (footer.w / cw).floor().max(12.0) as usize;
        dl.text(
            footer,
            trim_label(footer_text, max_foot),
            theme.font.small,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );
    });
}
