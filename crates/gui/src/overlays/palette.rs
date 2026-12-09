//! Fuzzy Action Palette (`` ` `` and `Cmd/Ctrl+K` -> `Mode::Palette`) GPU modal overlay.
//! Categorized live-filtered actions with shortcut pills.
use super::{
    draw_modal_sheet, draw_search_bar, draw_vertical_scrollbar, SearchBarSpec, SCROLLBAR_RESERVE_PX,
};
use crate::display::{centered_window_start, trim_label, DisplayList, Rect, TextAlign};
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
    let inner = draw_modal_sheet(
        dl,
        rect,
        "ACTION PALETTE  ·  ` / Cmd+K",
        theme.accent.focus,
        theme,
    );
    dl.with_clip(inner, |dl| {
        let (input_row, rest) = inner.split_top(38.0);
        let (list_area, footer) = rest.split_bottom(24.0);

        // Shared search input box.
        let count_text = format!(
            "{} action{}",
            view.total_matches,
            if view.total_matches == 1 { "" } else { "s" }
        );
        draw_search_bar(
            dl,
            Rect::new(input_row.x, input_row.y, input_row.w, 32.0),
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
                let row_h = 28.0;
                let visible = ((list_box.h / row_h).floor() as usize).max(1);
                let total = view.items.len();
                let overflows = total > visible;
                let row_w = if overflows {
                    (list_box.w - SCROLLBAR_RESERVE_PX).max(80.0)
                } else {
                    list_box.w
                };
                let first = view.scroll_offset.map_or_else(
                    || centered_window_start(view.cursor, total, visible),
                    |off| off.min(total.saturating_sub(visible)),
                );
                for (idx, item) in view.items.iter().enumerate().skip(first).take(visible) {
                    let y = list_box.y + (idx - first) as f32 * row_h;
                    let row = Rect::new(list_box.x, y, row_w, row_h - 2.0);
                    dl.push_hit_rect(row, HitTarget::Overlay(OverlayHit::Row(idx)));
                    let cat_col = category_color(item.category_tone, theme);
                    let (row_bg, row_border, row_fg) = theme.row_colors(item.selected, false);

                    if item.selected {
                        dl.panel(row, row_bg, row_border, theme.radii.badge, 1.2, 0.16);
                    } else if idx % 2 == 1 {
                        dl.rounded(
                            row,
                            theme.dimmed(theme.surface.recessed, 0.45),
                            theme.radii.badge,
                        );
                    }

                    // Left category badge (generous width for 10-char "INSTRUMENT" / "TRANSPORT").
                    let cat_w = 88.0;
                    let cat_rect = Rect::new(row.x + 6.0, row.y + 4.0, cat_w, row.h - 8.0);
                    let (cbg, cborder, cfg) = theme.pill_colors(cat_col, false);
                    dl.panel(cat_rect, cbg, cborder, theme.radii.badge, 0.8, 0.0);
                    dl.text(
                        cat_rect,
                        item.category,
                        theme.font.small - 0.5,
                        true,
                        cfg,
                        TextAlign::Center,
                    );

                    // Right shortcut pill inside a fixed gutter so every label & detail column aligns vertically.
                    let sc_font = theme.font.small - 0.5;
                    let cw_sc = theme.char_width(sc_font);
                    let sc_gutter = 148.0_f32.min((row.w * 0.24).max(96.0));
                    let sc_w = if item.shortcut.is_empty() {
                        0.0
                    } else {
                        (item.shortcut.chars().count() as f32 * cw_sc + 14.0).clamp(38.0, sc_gutter)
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
                            1.0,
                            0.0,
                        );
                        dl.text(
                            sc_rect,
                            trim_label(item.shortcut, max_sc),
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
                    let label_w = (content_w * 0.48).clamp(165.0, 265.0);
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
                            theme.font.small - 0.5,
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
                if overflows {
                    draw_vertical_scrollbar(
                        dl,
                        list_box,
                        first as f32,
                        visible as f32,
                        total as f32,
                        theme.accent.focus,
                        theme,
                    );
                }
            }
        });

        // Footer hints.
        dl.fill(
            Rect::new(footer.x, footer.y, footer.w, 1.0),
            theme.border.hairline,
        );
        let max_foot = (footer.w / cw_small).floor().max(12.0) as usize;
        dl.text(
            Rect::new(footer.x, footer.y + 4.0, footer.w, footer.h - 4.0),
            trim_label(
                "type fuzzy search  ·  ↑/↓ Ctrl+n/p Tab select  ·  Enter run  ·  Ctrl+u clear  ·  Esc close",
                max_foot,
            ),
            theme.font.small,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );
    });
}
