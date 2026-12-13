//! Shared split-pane live-preview browser shell consumed by `PresetBrowserView` and
//! `GrooveBrowserView` (live preview status pill, match count badge, optional category tabs,
//! `/` search bar, scrollable categorized row list with `OverlayHit::Row`, right inspector pane
//! with error banner, and footer hint legend).
use super::{
    draw_search_bar,
    sheet::{draw_browser_actions, draw_footer_hints, draw_tabs, SheetRows},
    OverlaySheet, SearchBarSpec,
};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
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
    pub actions: &'a [cadence_app::BrowserAction],
    pub hints: &'a [(String, String)],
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
    let inner = OverlaySheet::open(dl, rect, spec.title, accent, theme).body;
    dl.with_clip(inner, |dl| {
        let has_cats = !spec.categories.is_empty();
        let top_h = theme.space.row_h + theme.space.xs;
        let (top, rest) = inner.split_top(top_h * if has_cats { 3.0 } else { 2.0 });
        let (body, footer) = rest.split_bottom(theme.space.row_h);
        let cw = theme.char_width(theme.font.small);

        // Row 1: Live preview status pill + match count badge.
        let status_row = top.split_top(theme.space.row_h).0;
        let (pill_text, pill_color, pill_glow) = if let Some(name) = spec.live_preview_name {
            (
                format!("● LIVE PREVIEW: {name}"),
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
            .clamp(
                theme.scale_px(spec.count_min_w),
                theme.scale_px(spec.count_max_w),
            )
            .min(top.w * 0.42);
        let (pill_rect, count_rect) = status_row.split_right(count_w);
        let pill_rect = Rect::new(
            pill_rect.x,
            pill_rect.y,
            (pill_rect.w - 8.0).max(0.0),
            pill_rect.h,
        );
        let (pbg, pborder, pfg) = theme.pill_colors(pill_color, true);
        dl.panel(
            pill_rect,
            pbg,
            pborder,
            theme.radii.badge,
            theme.stroke.hairline,
            pill_glow,
        );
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
            theme.stroke.hairline,
            theme.glow.none,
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
            let category_rect = Rect::new(top.x, top.y + top_h, top.w, theme.space.row_h);
            draw_tabs(dl, category_rect, spec.categories, false, theme);
        }

        draw_search_bar(
            dl,
            top.split_bottom(theme.space.row_h).1,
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
        let (list_pane, inspector_pane) = OverlaySheet::split(
            body.inset(0., theme.space.gap),
            spec.inspector_ratio,
            spec.inspector_min_w,
            spec.inspector_max_w,
            theme,
        );
        dl.panel(
            list_pane,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.pill,
            theme.stroke.hairline,
            theme.glow.none,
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
                let rows = SheetRows::new(
                    list_inner,
                    spec.rows.len(),
                    spec.cursor,
                    spec.scroll_offset,
                    theme.space.row_h,
                    theme,
                );
                for (idx, item) in spec
                    .rows
                    .iter()
                    .enumerate()
                    .skip(rows.first)
                    .take(rows.visible)
                {
                    let row_rect = rows.row(idx);
                    dl.push_hit_rect(row_rect, HitTarget::Overlay(OverlayHit::Row(idx)));
                    let (row_bg, row_border, row_fg) = theme.row_colors(item.selected, false);
                    if item.selected {
                        dl.panel(
                            row_rect,
                            row_bg,
                            row_border,
                            theme.radii.badge,
                            theme.stroke.focus,
                            theme.glow.active,
                        );
                    }
                    let cat_rect = Rect::new(
                        row_rect.x + 4.0,
                        row_rect.y + 3.0,
                        theme.scale_px(item.category_w).min(row_rect.w * 0.30),
                        row_rect.h - 6.0,
                    );
                    let (cat_bg, cat_border, cat_fg) =
                        theme.pill_colors(item.category_accent, false);
                    dl.panel(
                        cat_rect,
                        cat_bg,
                        cat_border,
                        theme.radii.badge,
                        0.8,
                        theme.glow.none,
                    );
                    let max_cat = theme.fit_chars(cat_rect.w - theme.space.xs, theme.font.caption);
                    dl.text(
                        cat_rect,
                        trim_label(item.category, max_cat),
                        theme.font.caption,
                        true,
                        cat_fg,
                        TextAlign::Center,
                    );

                    let name_x = cat_rect.right() + 8.0;
                    let name_w = (row_rect.w * item.name_ratio)
                        .clamp(
                            theme.scale_px(item.name_min_w),
                            theme.scale_px(item.name_max_w),
                        )
                        .min((row_rect.right() - name_x - theme.space.xs).max(0.));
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
                            theme.font.caption,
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
                rows.draw_scrollbar(dl, theme);
            }
        });

        // Right inspector panel + live preview error banner.
        dl.panel(
            inspector_pane,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.pill,
            theme.stroke.hairline,
            theme.glow.none,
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

        let hint_area = draw_browser_actions(dl, footer, spec.actions, theme);
        draw_footer_hints(dl, hint_area, spec.hints, theme);
    });
}
