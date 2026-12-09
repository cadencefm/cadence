//! Song / Project Properties (`Cmd/Ctrl+Shift+I`) modal overlay — styled cohesively
//! with Settings (modeless `←/→` adjustment + inline Title/exact value entry).
use super::{draw_modal_sheet, draw_vertical_scrollbar, SCROLLBAR_RESERVE_PX};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::Theme;
use cadence_app::SongPropertiesView;

pub(super) fn draw_song_properties(
    dl: &mut DisplayList,
    rect: Rect,
    view: &SongPropertiesView,
    theme: &Theme,
) {
    let active_edit = view.title_editing.is_some();
    let title = match (active_edit, view.dirty) {
        (true, true) => "CADENCE  ·  SONG PROPERTIES [RENAME]  *",
        (true, false) => "CADENCE  ·  SONG PROPERTIES [RENAME]",
        (false, true) => "CADENCE  ·  SONG PROPERTIES  *",
        (false, false) => "CADENCE  ·  SONG PROPERTIES",
    };
    let frame_accent = if active_edit {
        theme.accent.edit
    } else {
        theme.accent.focus
    };
    let inner = draw_modal_sheet(dl, rect, title, frame_accent, theme);
    dl.with_clip(inner, |dl| {
        let (summary_bar, rest) = inner.split_top(26.0);
        let footer_h = if view.title_editing.is_some() {
            76.0
        } else {
            36.0
        };
        let (body, footer) = rest.split_bottom(footer_h);
        let small_cw = theme.char_width(theme.font.small);

        // Compact live project summary ribbon.
        dl.panel(
            Rect::new(summary_bar.x, summary_bar.y, summary_bar.w, 22.0),
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.badge,
            1.0,
            0.0,
        );
        let max_sum = ((summary_bar.w - 16.0) / small_cw).floor().max(12.0) as usize;
        dl.text(
            Rect::new(
                summary_bar.x + 8.0,
                summary_bar.y,
                summary_bar.w - 16.0,
                22.0,
            ),
            trim_label(view.summary.as_str(), max_sum),
            theme.font.small,
            true,
            theme.text.secondary,
            TextAlign::Left,
        );

        let super::GroupedListLayout {
            items,
            scroll_y,
            content_h,
        } = super::layout_grouped_rows_with_scroll(
            &view.rows,
            4.0,
            body.h,
            theme.ui_scale(),
            view.scroll_offset,
            |row| row.group,
            |row| row.selected,
        );
        let overflows = content_h > body.h + 0.5;
        let row_w = if overflows {
            (body.w - SCROLLBAR_RESERVE_PX).max(120.0)
        } else {
            body.w
        };

        dl.with_clip(body, |dl| {
            for (item_y, item_h, item) in items {
                let y = body.y + item_y - scroll_y;
                if y + item_h < body.y - 2.0 || y > body.bottom() + 2.0 {
                    continue;
                }
                match item {
                    super::GroupedListItem::Header(group) => {
                        dl.text(
                            Rect::new(body.x + 2.0, y, row_w, item_h),
                            group,
                            theme.font.small - 1.0,
                            true,
                            theme.accent.routing,
                            TextAlign::Left,
                        );
                    }
                    super::GroupedListItem::Row(row_idx, row) => {
                        let r = Rect::new(body.x, y, row_w, item_h);
                        dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::Row(row_idx)));
                        let editing_row = row.selected && active_edit;
                        let (row_bg, row_border, row_fg) =
                            theme.row_colors(row.selected, editing_row);
                        let fill = if editing_row {
                            theme.tint_surface(theme.accent.edit, 0.65)
                        } else {
                            row_bg
                        };
                        dl.panel(
                            r,
                            fill,
                            row_border,
                            theme.radii.pill,
                            if editing_row {
                                2.0
                            } else if row.selected {
                                1.4
                            } else {
                                1.0
                            },
                            if editing_row {
                                theme.glow.edit_border * 0.65
                            } else if row.selected {
                                0.16
                            } else {
                                0.0
                            },
                        );
                        let (left, right) = r.inset(10.0, 4.0).split_right(260.0);
                        dl.text(
                            Rect::new(left.x, left.y, left.w, 18.0),
                            row.label,
                            theme.font.body,
                            row.selected,
                            row_fg,
                            TextAlign::Left,
                        );
                        let max_detail = ((left.w - 8.0) / small_cw).max(10.0) as usize;
                        dl.text(
                            Rect::new(left.x, left.y + 18.0, left.w, 16.0),
                            trim_label(row.detail, max_detail),
                            theme.font.small - 0.5,
                            false,
                            if row.selected {
                                theme.text.secondary
                            } else {
                                theme.text.muted
                            },
                            TextAlign::Left,
                        );

                        let val_rect =
                            Rect::new(right.x + 8.0, right.y + 4.0, right.w - 8.0, right.h - 8.0);
                        let val_text = if editing_row && row.adjustable {
                            format!("◀ {} ▶", row.value)
                        } else {
                            row.value.clone()
                        };
                        let (vbg, vborder, vfg) = if editing_row {
                            theme.pill_colors(theme.accent.edit, true)
                        } else if row.selected {
                            theme.pill_colors(theme.accent.focus, true)
                        } else {
                            (
                                theme.surface.elevated,
                                theme.border.subtle,
                                theme.text.primary,
                            )
                        };
                        dl.panel(
                            val_rect,
                            vbg,
                            vborder,
                            theme.radii.badge,
                            if editing_row { 1.4 } else { 1.0 },
                            if editing_row { 0.25 } else { 0.0 },
                        );
                        let max_val = ((val_rect.w - 12.0) / small_cw).max(8.0) as usize;
                        dl.text(
                            val_rect.inset(6.0, 0.0),
                            trim_label(&val_text, max_val),
                            theme.font.small,
                            true,
                            vfg,
                            TextAlign::Center,
                        );
                    }
                }
            }
            if overflows {
                draw_vertical_scrollbar(
                    dl,
                    body,
                    scroll_y,
                    body.h,
                    content_h,
                    frame_accent,
                    theme,
                );
            }
        });

        // Footer + optional inline Title edit input box.
        dl.fill(
            Rect::new(footer.x, footer.y, footer.w, 1.0),
            theme.border.subtle,
        );
        if let Some(buf) = &view.title_editing {
            dl.text(
                Rect::new(footer.x, footer.y + 6.0, footer.w, 16.0),
                "EDIT SONG TITLE (1–120 printable characters)",
                theme.font.small,
                true,
                theme.accent.edit,
                TextAlign::Left,
            );
            let box_rect = Rect::new(footer.x, footer.y + 24.0, footer.w, 28.0);
            dl.panel(
                box_rect,
                theme.surface.recessed,
                theme.focus_ring(theme.accent.edit),
                theme.radii.badge,
                1.4,
                theme.glow.edit_border * 0.45,
            );
            dl.text(
                box_rect.inset(8.0, 0.0),
                format!("> {buf}▏"),
                theme.font.body,
                true,
                theme.text.primary,
                TextAlign::Left,
            );
            dl.text(
                Rect::new(footer.x, footer.bottom() - 18.0, footer.w, 18.0),
                "Enter rename song  ·  Ctrl+u clear  ·  Esc cancel",
                theme.font.small,
                true,
                theme.accent.warning_key,
                TextAlign::Left,
            );
        } else {
            let max_foot = (footer.w / small_cw).floor().max(12.0) as usize;
            dl.text(
                Rect::new(footer.x, footer.y + 10.0, footer.w, 20.0),
                trim_label(
                    "↑/↓ row  ·  Tab group  ·  ←/→ adjust  ·  0/Bksp reset  ·  Enter exact/rename  ·  Cmd/Ctrl+Z undo  ·  Esc close",
                    max_foot,
                ),
                theme.font.small,
                true,
                theme.accent.warning_key,
                TextAlign::Left,
            );
        }
    });
}
