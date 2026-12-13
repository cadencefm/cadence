//! Fuzzy Action Palette (`` ` `` and `Cmd/Ctrl+K` -> `Mode::Palette`) GPU modal overlay.
//! Categorized live-filtered actions with shortcut pills.
use super::{
    draw_search_bar,
    sheet::{draw_footer_hints, footer_hints_height, SheetRows},
    OverlaySheet, SearchBarSpec,
};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::{Color, Theme};
use cadence_app::{PaletteCategoryTone, PaletteView};

fn category_color(tone: PaletteCategoryTone, theme: &Theme) -> Color {
    match tone {
        PaletteCategoryTone::Routing => theme.accent.routing,
        PaletteCategoryTone::Modulation => theme.accent.modulation,
        PaletteCategoryTone::Playhead => theme.accent.playhead,
        PaletteCategoryTone::Edit => theme.accent.edit,
        PaletteCategoryTone::Focus => theme.accent.focus,
    }
}

pub(super) fn draw_palette(dl: &mut DisplayList, rect: Rect, view: &PaletteView, theme: &Theme) {
    let inner = OverlaySheet::open(dl, rect, "ACTION PALETTE", theme.accent.focus, theme).body;
    dl.with_clip(inner, |dl| {
        let (input_row, rest) = inner.split_top(theme.space.row_h + theme.space.sm);
        let (list_area, hint_rect) = rest.split_bottom(footer_hints_height(&view.hints, theme));

        // Shared search input box.
        let count_text = format!(
            "{} action{}",
            view.total_matches,
            if view.total_matches == 1 { "" } else { "s" }
        );
        draw_search_bar(
            dl,
            input_row.split_bottom(theme.space.xs).0,
            &SearchBarSpec {
                query: &view.query,
                searching: true,
                prefix: "> ",
                placeholder: "> Type an action, deck, FX, section, or object…",
                filter_suffix: None,
                right_meta: Some(&count_text),
                active_accent: theme.accent.focus,
                filter_accent: theme.accent.focus,
                body_font: true,
                placeholder_when_empty_searching: true,
            },
            theme,
        );

        let cw_small = theme.char_width(theme.font.small);
        // Filtered categorized list.
        let list_box = list_area.inset(0.0, 4.0);
        dl.with_clip(list_box, |dl| {
            if view.items.is_empty() {
                dl.text(
                    Rect::new(list_box.x + 8.0, list_box.y + 12.0, list_box.w - 16.0, 22.0),
                    format!("No matching actions for '{}'", view.query),
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            } else {
                let rows = SheetRows::new(
                    list_box,
                    view.items.len(),
                    view.cursor,
                    view.scroll_offset,
                    theme.space.row_h,
                    theme,
                );
                for (idx, item) in view
                    .items
                    .iter()
                    .enumerate()
                    .skip(rows.first)
                    .take(rows.visible)
                {
                    let row = rows.row(idx);
                    dl.push_hit_rect(row, HitTarget::Overlay(OverlayHit::Row(idx)));
                    let cat_col = category_color(item.category_tone, theme);
                    let (row_bg, row_border, row_fg) = theme.row_colors(item.selected, false);

                    if item.selected {
                        dl.panel(
                            row,
                            row_bg,
                            row_border,
                            theme.radii.badge,
                            theme.stroke.focus,
                            theme.glow.active,
                        );
                    } else if idx % 2 == 1 {
                        dl.rounded(
                            row,
                            theme.dimmed(theme.surface.recessed, theme.opacity.muted),
                            theme.radii.badge,
                        );
                    }

                    // Left category badge (generous width for 10-char "INSTRUMENT" / "TRANSPORT").
                    let cat_w = theme.scale_px(88.0).min(row.w * 0.2);
                    let cat_rect = Rect::new(row.x + 6.0, row.y + 4.0, cat_w, row.h - 8.0);
                    let (cbg, cborder, cfg) = theme.pill_colors(cat_col, false);
                    dl.panel(
                        cat_rect,
                        cbg,
                        cborder,
                        theme.radii.badge,
                        0.8,
                        theme.glow.none,
                    );
                    dl.text(
                        cat_rect,
                        trim_label(
                            item.category,
                            theme.fit_chars(cat_w - theme.space.xs, theme.font.caption),
                        ),
                        theme.font.caption,
                        true,
                        cfg,
                        TextAlign::Center,
                    );

                    // Right shortcut pill inside a fixed gutter so every label & detail column aligns vertically.
                    let sc_font = theme.font.caption;
                    let cw_sc = theme.char_width(sc_font);
                    let sc_gutter = theme.scale_px(168.0).min(row.w * 0.24);
                    let sc_w = if item.shortcut.is_empty() {
                        0.0
                    } else {
                        (item.shortcut.chars().count() as f32 * cw_sc + 14.0).min(sc_gutter)
                    };
                    if sc_w > 0.0 {
                        let sc_rect =
                            Rect::new(row.right() - sc_w - 6.0, row.y + 4.0, sc_w, row.h - 8.0);
                        let max_sc = ((sc_rect.w - 8.0) / cw_sc).floor().max(4.0) as usize;
                        dl.panel(
                            sc_rect,
                            theme.surface.elevated,
                            theme.border.subtle,
                            theme.radii.badge,
                            theme.stroke.hairline,
                            theme.glow.none,
                        );
                        dl.text(
                            sc_rect,
                            trim_label(&item.shortcut, max_sc),
                            sc_font,
                            true,
                            theme.accent.warning_key,
                            TextAlign::Center,
                        );
                    }

                    // Action label + muted detail anchored on consistent vertical column guides.
                    let content_x = cat_rect.right() + 10.0;
                    let content_right = row.right() - sc_gutter - 14.0;
                    let content_w = (content_right - content_x).max(0.0);
                    let label_w = if content_w < theme.scale_px(290.) {
                        content_w
                    } else {
                        (content_w * 0.48).clamp(theme.scale_px(165.), theme.scale_px(265.))
                    };
                    let max_lbl = ((label_w - 4.0) / cw_small).max(8.0) as usize;
                    dl.text(
                        Rect::new(content_x, row.y, label_w, row.h),
                        trim_label(&item.label, max_lbl),
                        theme.font.small,
                        item.selected,
                        if item.selected {
                            row_fg
                        } else {
                            theme.text.primary
                        },
                        TextAlign::Left,
                    );

                    let det_x = content_x + label_w + 8.0;
                    let det_w = (content_right - det_x).max(0.0);
                    if det_w > 40.0 {
                        let max_det = (det_w / cw_small).max(6.0) as usize;
                        dl.text(
                            Rect::new(det_x, row.y, det_w, row.h),
                            trim_label(&item.detail, max_det),
                            theme.font.caption,
                            false,
                            if item.selected {
                                theme.text.secondary
                            } else {
                                theme.text.muted
                            },
                            TextAlign::Left,
                        );
                    }
                }
                rows.draw_scrollbar(dl, theme);
            }
        });
        draw_footer_hints(dl, hint_rect, &view.hints, theme);
    });
}
