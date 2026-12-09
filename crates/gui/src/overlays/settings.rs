//! Global Settings & Project Live Timing (`Cmd/Ctrl+,`) modal overlay.
use super::{draw_modal_sheet, draw_vertical_scrollbar, SCROLLBAR_RESERVE_PX};
use crate::display::{trim_label, trim_path_tail, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::Theme;

pub(super) fn draw_settings(
    dl: &mut DisplayList,
    rect: Rect,
    view: &cadence_app::view::SettingsView,
    theme: &Theme,
) {
    let title = if view.dirty {
        "CADENCE  ·  SETTINGS & LIVE TIMING  [unsaved]"
    } else {
        "CADENCE  ·  SETTINGS & LIVE TIMING"
    };
    let inner = draw_modal_sheet(dl, rect, title, theme.accent.focus, theme);
    dl.with_clip(inner, |dl| {
        let footer_h = if view.editing_prompt.is_some() {
            78.0
        } else {
            46.0
        };
        let (body, footer) = inner.split_bottom(footer_h);

        // Pre-compute vertical layout for all groups and rows so the viewport scrolls smoothly
        // around the active cursor without ever clipping the selected row or its group header.
        let super::GroupedListLayout {
            items,
            scroll_y,
            content_h,
        } = super::layout_grouped_rows_with_scroll(
            &view.rows,
            2.0,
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
                        let (row_bg, row_border, row_fg) = theme.row_colors(row.selected, false);
                        dl.panel(
                            r,
                            row_bg,
                            row_border,
                            theme.radii.pill,
                            if row.selected { 1.4 } else { 1.0 },
                            if row.selected { 0.16 } else { 0.0 },
                        );
                        let (left, right) = r.inset(10.0, 4.0).split_right(260.0);
                        dl.text(
                            Rect::new(left.x, left.y, left.w, 18.0),
                            row.label.as_str(),
                            theme.font.body,
                            row.selected,
                            row_fg,
                            TextAlign::Left,
                        );
                        let max_detail = ((left.w - 4.0)
                            / theme.char_width(theme.font.small - 1.0))
                        .max(8.0) as usize;
                        dl.text(
                            Rect::new(left.x, left.y + 18.0, left.w, 16.0),
                            trim_label(&row.detail, max_detail),
                            theme.font.small - 1.0,
                            false,
                            if row.selected {
                                theme.text.secondary
                            } else {
                                theme.text.muted
                            },
                            TextAlign::Left,
                        );
                        let val_pill = Rect::new(right.x + 6.0, right.y + 4.0, right.w - 6.0, 26.0);
                        let (vbg, vborder, vfg) = if row.selected {
                            theme.pill_colors(theme.accent.focus, true)
                        } else {
                            (
                                theme.surface.elevated,
                                theme.border.hairline,
                                theme.text.primary,
                            )
                        };
                        dl.panel(
                            val_pill,
                            vbg,
                            vborder,
                            theme.radii.badge,
                            1.0,
                            if row.selected { 0.12 } else { 0.0 },
                        );
                        let max_val = ((val_pill.w - 12.0) / theme.char_width(theme.font.small))
                            .max(8.0) as usize;
                        let val_text = if row.value_is_path {
                            trim_path_tail(&row.value, max_val)
                        } else {
                            trim_label(&row.value, max_val)
                        };
                        dl.text(
                            val_pill.inset(6.0, 0.0),
                            val_text,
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
                    theme.accent.focus,
                    theme,
                );
            }
        });

        let footer = if let Some((prompt, buf)) = &view.editing_prompt {
            let (edit_row, rest_footer) = footer.split_top(30.0);
            let edit_box = Rect::new(edit_row.x, edit_row.y + 2.0, edit_row.w, 24.0);
            dl.panel(
                edit_box,
                theme.tint_surface(theme.accent.focus, 0.58),
                theme.focus_ring(theme.accent.focus),
                theme.radii.badge,
                1.2,
                0.20,
            );
            let max_edit =
                ((edit_box.w - 16.0) / theme.char_width(theme.font.small)).max(12.0) as usize;
            let prefix = format!("{prompt}: ");
            let suffix = "▏  (Enter add · Ctrl+u clear · Esc cancel)";
            let overhead = prefix.chars().count() + suffix.chars().count();
            let edit_text = if max_edit > overhead + 4 {
                format!(
                    "{prefix}{}{suffix}",
                    trim_path_tail(buf, max_edit - overhead)
                )
            } else {
                format!(
                    "{prefix}{}▏",
                    trim_path_tail(buf, max_edit.saturating_sub(prefix.chars().count() + 1))
                )
            };
            dl.text(
                edit_box.inset(8.0, 0.0),
                edit_text,
                theme.font.small,
                true,
                theme.text.primary,
                TextAlign::Left,
            );
            rest_footer
        } else {
            footer
        };
        let (path_row, hint_row) = footer.split_top(20.0);
        let pos_text = format!("{}/{}", view.cursor + 1, view.rows.len().max(1));
        let (path_left, pos_right) = path_row.split_right(54.0);
        let max_p = (path_left.w / theme.char_width(theme.font.small - 1.0)) as usize;
        let cfg_prefix = "Config file: ";
        let cfg_text = if max_p > cfg_prefix.len() + 2 {
            format!(
                "{cfg_prefix}{}",
                trim_path_tail(&view.config_path, max_p - cfg_prefix.len())
            )
        } else {
            trim_path_tail(&view.config_path, max_p)
        };
        dl.text(
            path_left,
            cfg_text,
            theme.font.small - 1.0,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
        dl.text(
            pos_right,
            pos_text,
            theme.font.small - 1.0,
            false,
            theme.text.muted,
            TextAlign::Right,
        );
        let max_h = (hint_row.w / theme.char_width(theme.font.small)) as usize;
        dl.text(
            hint_row,
            trim_label(
                "Click to cycle / edit · ←/→ adjust · Alt-Click or 0 reset · a/x dir · F Finder · Cmd/Ctrl+S save · Esc close",
                max_h,
            ),
            theme.font.small,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::{SettingsRowView, SettingsView};

    #[test]
    fn settings_tail_truncates_directory_rows_and_config_path() {
        let theme = Theme::cadence_dark();
        let rect = Rect::new(20.0, 20.0, 560.0, 420.0);
        let view = SettingsView {
            rows: vec![SettingsRowView {
                group: "ASSET DIRECTORIES",
                label: "↪ Sample Dir".into(),
                value: "/Users/studio/Music/Production/DrumMachines/Roland-TR-909/Kicks".into(),
                value_is_path: true,
                detail: "x remove · a add another · Ctrl+s saves config.json".into(),
                selected: true,
                adjustable: false,
            }],
            cursor: 0,
            scroll_offset: None,
            dirty: false,
            config_path: "/Users/studio/Library/Application Support/dev.cadence.studio/profiles/live/config.json".into(),
            editing_prompt: None,
        };
        let mut dl = DisplayList::new(600.0, 460.0, 1.0);
        dl.begin_overlay();
        draw_settings(&mut dl, rect, &view, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);

        let dir_val = dl
            .overlay
            .texts
            .iter()
            .find(|t| t.text.contains("Roland-TR-909/Kicks"))
            .expect("directory value must preserve trailing folder");
        assert!(
            dir_val.text.starts_with("…/"),
            "expected tail-truncated dir value, got: {}",
            dir_val.text
        );

        let cfg = dl
            .overlay
            .texts
            .iter()
            .find(|t| t.text.contains("config.json"))
            .expect("config path must preserve config.json filename");
        assert!(
            cfg.text.starts_with("Config file: …/"),
            "expected tail-truncated config path, got: {}",
            cfg.text
        );
    }
}
