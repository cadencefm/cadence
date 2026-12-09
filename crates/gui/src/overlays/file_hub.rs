//! 5-tab File Hub modal (`Cmd/Ctrl+F` / `Cmd/Ctrl+O`) for Quick Open, Browse, Save & Bundle, Import, and Export workflows.
use super::{
    draw_modal_sheet, draw_search_bar, draw_vertical_scrollbar, SearchBarSpec, SCROLLBAR_RESERVE_PX,
};
use crate::display::{
    centered_window_start, trim_label, trim_path_tail, DisplayList, Rect, TextAlign,
};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::Theme;

pub(super) fn draw_file_hub(
    dl: &mut DisplayList,
    rect: Rect,
    hub: &cadence_app::view::FileHubView,
    theme: &Theme,
) {
    let inner = draw_modal_sheet(
        dl,
        rect,
        "PROJECT & FILE HUB  ·  SAVE · LOAD · BUNDLE · IMPORT · EXPORT",
        theme.accent.focus,
        theme,
    );
    dl.with_clip(inner, |dl| {
        // 1. Tab strip + right-side native Finder badge (30px).
        let (tabs_row, rest) = inner.split_top(30.0);
        let cw = theme.char_width(theme.font.small);
        let mut tx = tabs_row.x;
        for (idx, (label, active)) in hub.tabs.iter().enumerate() {
            let text = format!("{}  {label}", idx + 1);
            let tw = text.chars().count() as f32 * cw + 20.0;
            let tr = Rect::new(tx, tabs_row.y + 2.0, tw, 24.0);
            let (tbg, tborder, tfg) = if *active {
                theme.pill_colors(theme.accent.focus, true)
            } else {
                (
                    theme.surface.recessed,
                    theme.border.subtle,
                    theme.text.secondary,
                )
            };
            dl.panel(
                tr,
                tbg,
                tborder,
                theme.radii.pill,
                if *active { 1.2 } else { 1.0 },
                if *active { 0.25 } else { 0.0 },
            );
            dl.text(tr, text, theme.font.small, *active, tfg, TextAlign::Center);
            dl.push_hit_rect(tr, HitTarget::Overlay(OverlayHit::Tab(idx)));
            tx += tw + 8.0;
        }

        let finder_lbl = "[F] Native Finder";
        let fw = finder_lbl.chars().count() as f32 * cw + 18.0;
        let fr = Rect::new(tabs_row.right() - fw, tabs_row.y + 2.0, fw, 24.0);
        let (fbg, fborder, ffg) = theme.pill_colors(theme.accent.warning_key, true);
        dl.panel(fr, fbg, fborder, theme.radii.pill, 1.0, 0.0);
        dl.text(fr, finder_lbl, theme.font.small, true, ffg, TextAlign::Center);
        dl.push_hit_rect(fr, HitTarget::Overlay(OverlayHit::ActionButton(0)));

        let rest = Rect::new(rest.x, rest.y + 6.0, rest.w, (rest.h - 6.0).max(0.0));

        // 2. Context bar: active inline path editor OR directory + shared search bar (28px).
        let (ctx_row, rest) = rest.split_top(28.0);
        if let Some(editing) = &hub.editing_field {
            dl.panel(
                ctx_row,
                theme.tint_surface(theme.accent.focus, 0.58),
                theme.focus_ring(theme.accent.focus),
                theme.radii.badge,
                1.2,
                0.20,
            );
            let edit_rect = ctx_row.inset(10.0, 0.0);
            let max_edit_line = (edit_rect.w / cw) as usize;
            let prefix = "EDIT PATH: ";
            let suffix = "▏   (Enter apply · Ctrl+u clear · Esc cancel)";
            let fixed = prefix.chars().count() + suffix.chars().count();
            let edit_line = if max_edit_line > fixed + 4 {
                format!(
                    "{prefix}{}{suffix}",
                    trim_path_tail(editing, max_edit_line - fixed)
                )
            } else {
                format!(
                    "{prefix}{}▏",
                    trim_path_tail(
                        editing,
                        max_edit_line.saturating_sub(prefix.chars().count() + 1)
                    )
                )
            };
            dl.text(
                edit_rect,
                edit_line,
                theme.font.small,
                true,
                theme.text.primary,
                TextAlign::Left,
            );
        } else if hub.active_tab.is_list_tab() {
            let search_w = 240.0_f32.min(ctx_row.w * 0.34);
            let dir_rect = Rect::new(
                ctx_row.x,
                ctx_row.y,
                (ctx_row.w - search_w - 8.0).max(80.0),
                ctx_row.h,
            );
            let search_rect = Rect::new(dir_rect.right() + 8.0, ctx_row.y, search_w, ctx_row.h);
            dl.rounded(dir_rect, theme.surface.recessed, theme.radii.badge);
            if hub.active_tab == cadence_app::FileHubTab::Quick {
                let max_info = ((dir_rect.w - 16.0) / cw) as usize;
                dl.text(
                    dir_rect.inset(8.0, 0.0),
                    trim_label(
                        "Quick Open  ·  New, Recent, Examples & Takes  ·  2 Browse folders",
                        max_info,
                    ),
                    theme.font.small,
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                );
            } else {
                let jump_hint = "~ home · . proj";
                let jump_w = jump_hint.chars().count() as f32
                    * theme.char_width(theme.font.small - 1.0)
                    + 12.0;
                let show_jump = dir_rect.w >= 460.0;
                let path_w = if show_jump {
                    (dir_rect.w - jump_w - 16.0).max(80.0)
                } else {
                    (dir_rect.w - 16.0).max(40.0)
                };
                let max_dir = (path_w / cw) as usize;
                let dir_prefix = "DIR: ";
                let dir_text = if max_dir > dir_prefix.len() + 2 {
                    format!(
                        "{dir_prefix}{}",
                        trim_path_tail(&hub.current_dir, max_dir - dir_prefix.len())
                    )
                } else {
                    trim_path_tail(&hub.current_dir, max_dir)
                };
                dl.text(
                    Rect::new(dir_rect.x + 8.0, dir_rect.y, path_w, dir_rect.h),
                    dir_text,
                    theme.font.small,
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                );
                if show_jump {
                    dl.text(
                        Rect::new(
                            dir_rect.right() - jump_w - 6.0,
                            dir_rect.y,
                            jump_w,
                            dir_rect.h,
                        ),
                        jump_hint,
                        theme.font.small - 1.0,
                        false,
                        theme.text.muted,
                        TextAlign::Right,
                    );
                }
            }
            let placeholder = match hub.active_tab {
                cadence_app::FileHubTab::Import => "/ filter · R reload",
                cadence_app::FileHubTab::Quick => "/ search all…",
                _ => "/ filter files…",
            };
            draw_search_bar(
                dl,
                search_rect,
                &SearchBarSpec {
                    query: &hub.query,
                    searching: hub.searching,
                    prefix: "/",
                    placeholder,
                    filter_suffix: None,
                    right_meta: None,
                    active_accent: theme.accent.focus,
                    filter_accent: theme.accent.focus,
                    body_font: false,
                    placeholder_when_empty_searching: false,
                },
                theme,
            );
        } else {
            dl.rounded(ctx_row, theme.surface.recessed, theme.radii.badge);
            let tip = match hub.active_tab {
                cadence_app::FileHubTab::Save => {
                    "Click row or press Enter to save  ·  F pick path/folder in Finder"
                }
                cadence_app::FileHubTab::Export => {
                    "Click row to cycle/render  ·  ←/→ adjust  ·  F pick destination in Finder"
                }
                _ => "",
            };
            dl.text(
                ctx_row.inset(10.0, 0.0),
                tip,
                theme.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
            );
        }

        let rest = Rect::new(rest.x, rest.y + 8.0, rest.w, (rest.h - 8.0).max(0.0));
        let footer_h =
            if hub.active_tab == cadence_app::FileHubTab::Export && hub.export_summary.is_some() {
                86.0
            } else {
                54.0
            };
        let (list_area, bottom) = rest.split_bottom(footer_h);
        let list_rect = Rect::new(
            list_area.x,
            list_area.y,
            list_area.w,
            (list_area.h - 8.0).max(40.0),
        );

        // 3. Main rows panel.
        dl.panel(
            list_rect,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.panel,
            1.0,
            0.0,
        );
        let list_inner = list_rect.inset(8.0, 6.0);

        enum DisplayItem<'a> {
            Section(&'static str),
            Row(usize, &'a cadence_app::view::FileHubRowView),
        }
        let mut items: Vec<DisplayItem<'_>> = Vec::with_capacity(hub.rows.len() + 6);
        let mut last_sec: Option<&'static str> = None;
        let mut sel_item_idx = 0usize;
        let mut override_item_idx: Option<usize> = None;
        let clamped_override = hub
            .scroll_offset
            .map(|r| r.min(hub.rows.len().saturating_sub(1)));
        for (row_idx, row) in hub.rows.iter().enumerate() {
            let mut sec_header_idx = None;
            if last_sec != Some(row.section) {
                sec_header_idx = Some(items.len());
                items.push(DisplayItem::Section(row.section));
                last_sec = Some(row.section);
            }
            if row.selected {
                sel_item_idx = items.len();
            }
            if clamped_override == Some(row_idx) {
                override_item_idx = Some(sec_header_idx.unwrap_or(items.len()));
            }
            items.push(DisplayItem::Row(row_idx, row));
        }

        let is_form = matches!(
            hub.active_tab,
            cadence_app::FileHubTab::Save | cadence_app::FileHubTab::Export
        );
        let row_h = if is_form { 44.0 } else { 25.0 };
        let visible = (list_inner.h / row_h).floor().max(1.0) as usize;
        let total_items = items.len();
        let overflows = total_items > visible;
        let row_w = if overflows {
            (list_inner.w - SCROLLBAR_RESERVE_PX).max(80.0)
        } else {
            list_inner.w
        };
        let first = override_item_idx.map_or_else(
            || centered_window_start(sel_item_idx, total_items, visible),
            |off| off.min(total_items.saturating_sub(visible)),
        );
        dl.with_clip(list_inner, |dl| {
            if items.is_empty() {
                let empty_msg = if hub.query.is_empty() {
                    if hub.active_tab == cadence_app::FileHubTab::Quick {
                        "No recent projects or examples yet · press 2 to Browse folders or F for Finder"
                            .into()
                    } else {
                        "No matching files in this directory · Backspace up · ~ home · . project · F Finder"
                            .into()
                    }
                } else {
                    format!(
                        "No files match '/{}' · press Esc to clear filter or F for Finder",
                        hub.query
                    )
                };
                dl.text(
                    list_inner,
                    empty_msg,
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            }

            for (vis_idx, item) in items.iter().skip(first).take(visible).enumerate() {
                let y = list_inner.y + vis_idx as f32 * row_h;
                match item {
                    DisplayItem::Section(sec) => {
                        let hr = Rect::new(
                            list_inner.x,
                            y + (row_h - 18.0).max(2.0),
                            row_w,
                            16.0,
                        );
                        dl.text(
                            hr,
                            *sec,
                            theme.font.small - 1.0,
                            true,
                            theme.accent.routing,
                            TextAlign::Left,
                        );
                    }
                    DisplayItem::Row(row_idx, row) => {
                        let r = Rect::new(list_inner.x, y + 1.0, row_w, row_h - 3.0);
                        dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::Row(*row_idx)));
                        let badge_col = match row.badge_tone {
                            cadence_app::view::FileHubBadgeTone::Playhead => theme.accent.playhead,
                            cadence_app::view::FileHubBadgeTone::ExternalImport => {
                                theme.accent.override_bar
                            }
                            cadence_app::view::FileHubBadgeTone::Focus => theme.accent.focus,
                            cadence_app::view::FileHubBadgeTone::Audition => theme.accent.audition,
                            cadence_app::view::FileHubBadgeTone::Modulation => {
                                theme.accent.modulation
                            }
                            cadence_app::view::FileHubBadgeTone::Warning => {
                                theme.accent.warning_key
                            }
                            cadence_app::view::FileHubBadgeTone::Routing => theme.accent.routing,
                        };
                        if row.selected {
                            let (bg, border) = if row.is_action {
                                let (pbg, pborder, _) = theme.pill_colors(badge_col, true);
                                (pbg, pborder)
                            } else {
                                let (rbg, rborder, _) = theme.row_colors(true, false);
                                (rbg, rborder)
                            };
                            dl.panel(
                                r,
                                bg,
                                border,
                                theme.radii.badge,
                                1.2,
                                if row.is_action { 0.25 } else { 0.10 },
                            );
                        } else {
                            let (rbg, _, _) = theme.row_colors(false, false);
                            dl.rounded(r, rbg, theme.radii.badge);
                        }

                        let bw = 60.0;
                        let br = Rect::new(r.x + 6.0, r.y + (r.h - 17.0) * 0.5, bw, 17.0);
                        let (bbg, bborder, bfg) = theme.pill_colors(badge_col, true);
                        dl.panel(br, bbg, bborder, theme.radii.badge, 1.0, 0.0);
                        dl.text(
                            br,
                            row.badge,
                            theme.font.small - 1.5,
                            true,
                            bfg,
                            TextAlign::Center,
                        );

                        let content_x = br.right() + 10.0;
                        let content_w = (r.right() - content_x - 8.0).max(60.0);
                        if is_form {
                            let top_r = Rect::new(content_x, r.y + 4.0, content_w, 18.0);
                            let sub_r = Rect::new(content_x, r.y + 22.0, content_w, 16.0);
                            let lbl_w = (content_w * 0.34).clamp(150.0, 260.0);
                            dl.text(
                                Rect::new(top_r.x, top_r.y, lbl_w, top_r.h),
                                &row.label,
                                theme.font.body,
                                row.selected || row.is_action,
                                theme.text.primary,
                                TextAlign::Left,
                            );
                            let val_w = (content_w - lbl_w - 8.0).max(80.0);
                            let max_val = (val_w / cw) as usize;
                            dl.text(
                                Rect::new(top_r.x + lbl_w + 8.0, top_r.y, val_w, top_r.h),
                                trim_path_or_label(&row.value, max_val),
                                theme.font.small,
                                row.selected,
                                if row.selected {
                                    theme.text.primary
                                } else {
                                    theme.accent.warning_key
                                },
                                TextAlign::Right,
                            );
                            let max_det =
                                (content_w / theme.char_width(theme.font.small - 1.0)) as usize;
                            dl.text(
                                sub_r,
                                trim_path_or_label(&row.detail, max_det),
                                theme.font.small - 1.0,
                                false,
                                if row.selected {
                                    theme.text.secondary
                                } else {
                                    theme.text.muted
                                },
                                TextAlign::Left,
                            );
                        } else {
                            let det_w = (content_w * 0.50).min(440.0);
                            let lbl_w = (content_w - det_w - 8.0).max(120.0);
                            dl.text(
                                Rect::new(content_x, r.y, lbl_w, r.h),
                                trim_label(&row.label, (lbl_w / cw) as usize),
                                theme.font.small,
                                row.selected,
                                if row.selected {
                                    theme.text.primary
                                } else if row.is_dir {
                                    theme.accent.warning_key
                                } else {
                                    theme.text.primary
                                },
                                TextAlign::Left,
                            );
                            let det_cw = theme.char_width(theme.font.small - 0.5);
                            dl.text(
                                Rect::new(r.right() - det_w - 8.0, r.y, det_w, r.h),
                                trim_path_or_label(&row.detail, (det_w / det_cw) as usize),
                                theme.font.small - 0.5,
                                false,
                                if row.selected {
                                    theme.text.secondary
                                } else {
                                    theme.text.muted
                                },
                                TextAlign::Right,
                            );
                        }
                    }
                }
            }
            if overflows {
                draw_vertical_scrollbar(
                    dl,
                    list_inner,
                    first as f32,
                    visible as f32,
                    total_items as f32,
                    theme.accent.focus,
                    theme,
                );
            }
        });

        // 4. Bottom Preview + optional Export Telemetry panel.
        dl.panel(
            bottom,
            theme.surface.elevated,
            theme.border.subtle,
            theme.radii.pill,
            1.0,
            0.0,
        );
        let b_inner = bottom.inset(10.0, 6.0);
        let max_p = (b_inner.w / cw) as usize;
        dl.text(
            Rect::new(b_inner.x, b_inner.y, b_inner.w, 18.0),
            trim_path_or_label(&hub.preview, max_p),
            theme.font.small,
            true,
            theme.accent.focus,
            TextAlign::Left,
        );

        if hub.active_tab == cadence_app::FileHubTab::Export {
            if let Some(sum) = &hub.export_summary {
                let clip_col = if sum.clips > 0 {
                    theme.accent.alert
                } else {
                    theme.accent.playhead
                };
                let meta_suffix = format!(
                    "  ·  {} file{}  ·  {:.1}s @ {} Hz",
                    sum.files_written,
                    if sum.files_written == 1 { "" } else { "s" },
                    sum.duration_sec,
                    sum.sample_rate
                );
                let export_prefix = "LAST EXPORT: ";
                let overhead = export_prefix.chars().count() + meta_suffix.chars().count();
                let export_line = if max_p > overhead + 6 {
                    format!(
                        "{export_prefix}{}{meta_suffix}",
                        trim_path_tail(&sum.target, max_p - overhead)
                    )
                } else {
                    trim_label(
                        &format!("{export_prefix}{}{meta_suffix}", sum.target),
                        max_p,
                    )
                };
                dl.text(
                    Rect::new(b_inner.x, b_inner.y + 22.0, b_inner.w, 18.0),
                    export_line,
                    theme.font.small,
                    false,
                    theme.text.primary,
                    TextAlign::Left,
                );
                dl.text(
                    Rect::new(b_inner.x, b_inner.y + 42.0, b_inner.w, 18.0),
                    format!(
                        "Peak L {:+.1} dBFS  ·  Peak R {:+.1} dBFS  ·  RMS {:+.1} dBFS  ·  {} clips",
                        sum.peak_left_db, sum.peak_right_db, sum.rms_db, sum.clips
                    ),
                    theme.font.small,
                    true,
                    clip_col,
                    TextAlign::Left,
                );
            }
        } else {
            let footer_text = if hub.searching {
                "type filter  ·  ↑/↓ select  ·  Enter apply filter  ·  Ctrl+u clear  ·  Esc clear search"
            } else if !hub.query.is_empty() {
                "←/→ Tab 1–5 tabs  ·  ↑/↓ select  ·  Enter open/run  ·  / filter  ·  F Finder  ·  Esc clear filter"
            } else {
                match hub.active_tab {
                    cadence_app::FileHubTab::Quick => {
                        "←/→ Tab 1–5 tabs  ·  ↑/↓ select  ·  Enter open  ·  / search all  ·  2 Browse  ·  F Finder  ·  Esc close"
                    }
                    cadence_app::FileHubTab::Browse => {
                        "←/→ Tab 1–5 tabs  ·  ↑/↓ select  ·  Enter open/dir  ·  Backspace up  ·  ~ home · . proj  ·  / filter  ·  F Finder"
                    }
                    cadence_app::FileHubTab::Import => {
                        "←/→ Tab 1–5 tabs  ·  ↑/↓ select  ·  Enter import/dir  ·  Backspace up  ·  ~ home · . proj  ·  R reload  ·  F Finder"
                    }
                    cadence_app::FileHubTab::Save => {
                        "Click or Enter save  ·  ←/→ Tab 1–5 tabs  ·  ↑/↓ select  ·  F Finder  ·  Esc close"
                    }
                    cadence_app::FileHubTab::Export => {
                        "Click row to cycle/render  ·  ←/→ Tab 1–5 tabs  ·  ↑/↓ row  ·  F Finder  ·  Esc close"
                    }
                }
            };
            dl.text(
                Rect::new(b_inner.x, b_inner.bottom() - 18.0, b_inner.w, 18.0),
                trim_label(
                    footer_text,
                    (b_inner.w / theme.char_width(theme.font.small - 0.5)) as usize,
                ),
                theme.font.small - 0.5,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        }
    });
}

fn looks_like_path(text: &str) -> bool {
    let s = text.trim();
    if s.is_empty() || s.contains(" / ") || s.contains("+/-") {
        return false;
    }
    if s.starts_with('/')
        || s.starts_with("~/")
        || s.starts_with("./")
        || s.starts_with("../")
        || s.starts_with('\\')
    {
        return true;
    }
    let bytes = s.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    if let Some((head, tail)) = s.split_once('/') {
        !head.is_empty()
            && !tail.is_empty()
            && !head.contains(' ')
            && !tail.starts_with(' ')
            && (tail.contains('/') || tail.contains('.') || head.len() >= 2)
    } else {
        s.contains('\\')
    }
}

/// Tail-truncate filesystem paths (including `"Quick Save (<path> · clean)"` and
/// `"Prefix · <path>"` wrappers) while preserving right-truncation for plain prose.
fn trim_path_or_label(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    if looks_like_path(text) {
        return trim_path_tail(text, max_chars);
    }
    for prefix in ["Quick Save (", "Save ("] {
        if let Some(rest) = text.strip_prefix(prefix).and_then(|s| s.strip_suffix(')')) {
            let (path_part, status_suffix) = if let Some((p, st)) = rest.rsplit_once(" · ") {
                (p, format!(" · {st})"))
            } else {
                (rest, ")".into())
            };
            if looks_like_path(path_part) {
                let overhead = prefix.chars().count() + status_suffix.chars().count();
                if max_chars > overhead + 6 {
                    return format!(
                        "{prefix}{}{status_suffix}",
                        trim_path_tail(path_part, max_chars - overhead)
                    );
                }
                return trim_path_tail(path_part, max_chars);
            }
        }
    }
    if let Some((head, tail)) = text.rsplit_once(" · ") {
        if looks_like_path(tail) {
            let overhead = head.chars().count() + 3;
            if max_chars > overhead + 8 {
                return format!("{head} · {}", trim_path_tail(tail, max_chars - overhead));
            }
            return trim_path_tail(tail, max_chars);
        }
    }
    trim_label(text, max_chars)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::{FileHubBadgeTone, FileHubRowView, FileHubView};
    use cadence_app::FileHubTab;

    #[test]
    fn trim_path_or_label_handles_prose_and_wrapped_paths() {
        // Prose labels still right-truncate; wrapped paths preserve their tail.
        assert_eq!(
            trim_path_or_label("Start a blank project with Settings defaults", 24),
            "Start a blank project w…"
        );
        assert_eq!(
            trim_path_or_label("Custom (8 bars · +/- adjusts)", 18),
            "Custom (8 bars · …"
        );
        assert_eq!(
            trim_path_or_label(
                "Quick Save (/Users/studio/projects/cadence/examples/midnight-pulse/project.json · clean)",
                52,
            ),
            "Quick Save (…/midnight-pulse/project.json · clean)"
        );
    }

    #[test]
    fn file_hub_quick_recent_and_export_output_path_tail_truncate_long_paths() {
        let theme = Theme::cadence_dark();
        let rect = Rect::new(20.0, 20.0, 720.0, 520.0);

        let quick = FileHubView {
            tabs: vec![("Quick Open", true), ("Browse", false)],
            active_tab: FileHubTab::Quick,
            current_dir: "/Users/studio/projects/cadence/workspace".into(),
            query: String::new(),
            searching: false,
            editing_field: None,
            rows: vec![
                FileHubRowView {
                    section: "PROJECT",
                    badge: "NEW",
                    badge_tone: FileHubBadgeTone::Focus,
                    label: "New Blank Project".into(),
                    value: String::new(),
                    detail: "Start a blank project with Settings defaults".into(),
                    selected: false,
                    is_action: true,
                    is_dir: false,
                },
                FileHubRowView {
                    section: "RECENT",
                    badge: "PROJ",
                    badge_tone: FileHubBadgeTone::Routing,
                    label: "project.json".into(),
                    value: String::new(),
                    detail: "/Users/studio/projects/cadence/workspace/examples/midnight-pulse"
                        .into(),
                    selected: true,
                    is_action: false,
                    is_dir: false,
                },
            ],
            cursor: 1,
            scroll_offset: None,
            preview: "Midnight Pulse · 124 BPM".into(),
            export_summary: None,
        };
        let mut dl_q = DisplayList::new(760.0, 560.0, 1.0);
        dl_q.begin_overlay();
        draw_file_hub(&mut dl_q, rect, &quick, &theme);
        assert_eq!(dl_q.current_clip(), dl_q.viewport);
        let recent_detail = dl_q
            .overlay
            .texts
            .iter()
            .find(|t| t.text.contains("midnight-pulse"))
            .expect("RECENT path must preserve trailing project folder name");
        assert!(
            recent_detail.text.starts_with("…/"),
            "expected left/tail-truncated path starting with `…/`, got: {}",
            recent_detail.text
        );
        assert!(
            !dl_q
                .overlay
                .texts
                .iter()
                .any(|t| t.text.starts_with("/Users/studio/projects") && t.text.ends_with('…')),
            "must not right-truncate RECENT path"
        );

        let export = FileHubView {
            tabs: vec![("Export Audio", true)],
            active_tab: FileHubTab::Export,
            current_dir: "/Users/studio/projects/cadence/workspace".into(),
            query: String::new(),
            searching: false,
            editing_field: None,
            rows: vec![FileHubRowView {
                section: "DESTINATION",
                badge: "WAV",
                badge_tone: FileHubBadgeTone::Playhead,
                label: "Output Path".into(),
                value: "/Users/studio/projects/cadence/workspace/examples/midnight-pulse/midnight-pulse.wav".into(),
                detail: "16-bit PCM stereo WAV · e edit path · F Finder Save".into(),
                selected: true,
                is_action: false,
                is_dir: false,
            }],
            cursor: 0,
            scroll_offset: None,
            preview: "Ready to render".into(),
            export_summary: None,
        };
        let mut dl_e = DisplayList::new(760.0, 560.0, 1.0);
        dl_e.begin_overlay();
        draw_file_hub(&mut dl_e, rect, &export, &theme);
        assert_eq!(dl_e.current_clip(), dl_e.viewport);
        let out_val = dl_e
            .overlay
            .texts
            .iter()
            .find(|t| t.text.contains("midnight-pulse.wav"))
            .expect("Export Output Path must preserve filename");
        assert!(
            out_val.text.starts_with("…/"),
            "expected tail-truncated Export Output Path, got: {}",
            out_val.text
        );
    }
}
