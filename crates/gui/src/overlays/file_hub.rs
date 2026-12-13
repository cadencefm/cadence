//! 5-tab File Hub modal (`Cmd/Ctrl+F` / `Cmd/Ctrl+O`) for Quick Open, Browse, Save & Bundle, Import, and Export workflows.
use super::{
    draw_search_bar, draw_vertical_scrollbar, sheet::draw_tabs, OverlaySheet, SearchBarSpec,
};
use crate::display::{trim_label, trim_path_tail, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::Theme;
use crate::widgets::layout_stack::{layout_grouped_rows_custom_with_scroll, GroupedListItem};

pub(super) fn draw_file_hub(
    dl: &mut DisplayList,
    rect: Rect,
    hub: &cadence_app::view::FileHubView,
    theme: &Theme,
) {
    let inner = OverlaySheet::open(
        dl,
        rect,
        "PROJECT & FILE HUB  ·  SAVE · LOAD · BUNDLE · IMPORT · EXPORT",
        theme.accent.focus,
        theme,
    )
    .body;
    dl.with_clip(inner, |dl| {
        let cw = theme.char_width(theme.font.small);
        let (tabs_row, rest) = inner.split_top(theme.space.row_h);
        let narrow = inner.w < theme.scale_px(680.0);
        let action_labels: Vec<String> = hub
            .actions
            .iter()
            .map(|btn| {
                let base = if narrow {
                    btn.compact_label.unwrap_or(&btn.label)
                } else {
                    &btn.label
                };
                if btn.shortcut.is_empty() {
                    base.to_owned()
                } else {
                    format!("{base} · {}", btn.shortcut)
                }
            })
            .collect();
        let action_widths: Vec<f32> = action_labels
            .iter()
            .map(|lbl| lbl.chars().count() as f32 * cw + theme.space.lg)
            .collect();
        let action_gap = theme.space.xs;
        let total_action_w = if action_widths.is_empty() {
            0.0
        } else {
            (action_widths.iter().sum::<f32>()
                + action_gap * action_widths.len().saturating_sub(1) as f32)
                .min(tabs_row.w * 0.36)
        };
        let (tabs, action_area) = tabs_row.split_right(total_action_w);
        draw_tabs(
            dl,
            if total_action_w > 0.0 {
                tabs.split_right(theme.space.sm).0
            } else {
                tabs
            },
            &hub.tabs,
            false,
            theme,
        );
        let mut ax = action_area.right();
        for (idx, (btn, (lbl, desired_w))) in hub
            .actions
            .iter()
            .zip(action_labels.iter().zip(action_widths.iter()))
            .enumerate()
            .rev()
        {
            let bw = desired_w.min((ax - action_area.x).max(0.0));
            if bw <= 1.0 {
                continue;
            }
            let slot = Rect::new(ax - bw, action_area.y, bw, action_area.h);
            ax = slot.x - action_gap;
            let fr = slot.inset(0.0, ((slot.h - theme.space.pill_h) * 0.5).max(0.0));
            let accent = match btn.tone {
                cadence_app::view::OverlayButtonTone::Primary => theme.accent.playhead,
                cadence_app::view::OverlayButtonTone::Destructive => theme.accent.alert,
                cadence_app::view::OverlayButtonTone::Accent => theme.accent.warning_key,
                cadence_app::view::OverlayButtonTone::Neutral => theme.accent.focus,
            };
            let (fbg, fborder, ffg) = theme.pill_colors(accent, btn.emphasized);
            dl.panel(
                fr,
                fbg,
                fborder,
                theme.radii.pill,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(
                fr,
                trim_label(lbl, theme.fit_chars(fr.w - theme.space.xs, theme.font.small)),
                theme.font.small,
                true,
                ffg,
                TextAlign::Center,
            );
            dl.push_hit_rect(fr, HitTarget::Overlay(OverlayHit::ActionButton(idx)));
        }

        let rest = Rect::new(rest.x, rest.y + 6.0, rest.w, (rest.h - 6.0).max(0.0));

        // 2. Context bar: active inline path editor OR directory + shared search bar (28px).
        let (ctx_row, rest) = rest.split_top(theme.space.row_h);
        if let Some(editing) = &hub.editing_field {
            dl.panel(
                ctx_row,
                theme.tint_surface(theme.accent.focus, 0.58),
                theme.focus_ring(theme.accent.focus),
                theme.radii.badge,
                theme.stroke.focus,
                theme.glow.active,
            );
            let edit_rect = ctx_row.inset(10.0, 0.0);
            let max_edit_line = (edit_rect.w / cw) as usize;
            let prefix = "EDIT PATH: ";
            let suffix = "▏";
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
            let search_w = theme.scale_px(240.0).min(ctx_row.w * 0.34);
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
                        "Quick Open  ·  Recent, Examples & Takes",
                        max_info,
                    ),
                    theme.font.small,
                    false,
                    theme.text.secondary,
                    TextAlign::Left,
                );
            } else {
                let path=dir_rect.inset(theme.space.sm,0.);
                dl.text(path,trim_path_tail(&hub.current_dir,theme.fit_chars(path.w,theme.font.small)),theme.font.small,false,theme.text.secondary,TextAlign::Left);
            }
            let placeholder = match hub.active_tab {
                cadence_app::FileHubTab::Import => "Filter imports…",
                cadence_app::FileHubTab::Quick => "Search all…",
                _ => "Filter files…",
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
                    "Project file and bundle destinations"
                }
                cadence_app::FileHubTab::Export => {
                    "Render range and destination"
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
        let hint_line_h = if hub.hints.is_empty() {
            0.0
        } else {
            theme.line_height(theme.font.caption) + theme.space.xs
        };
        let footer_h =
            if hub.active_tab == cadence_app::FileHubTab::Export && hub.export_summary.is_some() {
                theme.scale_px(84.0) + hint_line_h
            } else {
                theme.space.row_h + theme.space.gap + hint_line_h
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
            theme.stroke.hairline,
            theme.glow.none,
        );
        let list_inner = list_rect.inset(8.0, 6.0);

        let is_form = matches!(hub.active_tab,cadence_app::FileHubTab::Save|cadence_app::FileHubTab::Export);
        let row_h=if is_form {theme.line_height(theme.font.body)+theme.line_height(theme.font.caption)+theme.space.md} else {theme.space.row_h};
        let rows=layout_grouped_rows_custom_with_scroll(&hub.rows,0.0,list_inner.h,theme.space.pill_h,0.,row_h,2.,theme.space.xs,hub.scroll_offset,|row|row.section,|row|row.selected);
        let overflows = rows.content_h>list_inner.h;
        let row_w = (list_inner.w-if overflows{theme.space.sm}else{0.}).max(0.);
        dl.with_clip(list_inner, |dl| {
            if hub.rows.is_empty() {
                let empty_msg = if hub.query.is_empty() {
                    if hub.active_tab == cadence_app::FileHubTab::Quick {
                        "No recent projects or examples yet"
                            .into()
                    } else {
                        "No matching files in this directory"
                            .into()
                    }
                } else {
                    format!(
                        "No files match ‘{}’",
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

            for (top,height,item) in rows.items {
                let y=list_inner.y+top-rows.scroll_y;
                if y+height<=list_inner.y || y>=list_inner.bottom(){continue;}
                let r=Rect::new(list_inner.x,y,row_w,height);
                match item {
                    GroupedListItem::Header(sec) => dl.text(r,sec,theme.font.caption,true,theme.accent.routing,TextAlign::Left),
                    GroupedListItem::Row(row_idx,row) => {
                        dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::Row(row_idx)));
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
                                theme.stroke.focus,
                                if row.is_action { theme.glow.focus_border } else { theme.glow.subtle },
                            );
                        } else {
                            let (rbg, _, _) = theme.row_colors(false, false);
                            dl.rounded(r, rbg, theme.radii.badge);
                        }

                        let bw = theme.scale_px(60.0).min(r.w*0.22);
                        let badge_h=theme.space.pill_h.min(r.h);
                        let br = Rect::new(r.x+theme.space.gap,r.y+(r.h-badge_h)*0.5,bw,badge_h);
                        let (bbg, bborder, bfg) = theme.pill_colors(badge_col, row.selected);
                        dl.panel(br, bbg, bborder, theme.radii.badge, theme.stroke.hairline, theme.glow.none);
                        dl.text(
                            br,
                            row.badge,
                            theme.font.micro,
                            true,
                            bfg,
                            TextAlign::Center,
                        );

                        let content_x = br.right() + 10.0;
                        let content_w = (r.right() - content_x - 8.0).max(60.0);
                        if is_form {
                            let (top_r,sub_r)=Rect::new(content_x,r.y,content_w,r.h).inset(0.,theme.space.xs).split_top(theme.line_height(theme.font.body));
                            let lbl_w = (content_w*0.4).min(theme.scale_px(260.0));
                            dl.text(
                                Rect::new(top_r.x, top_r.y, lbl_w, top_r.h),
                                trim_label(&row.label,theme.fit_chars(lbl_w,theme.font.body)),
                                theme.font.body,
                                row.selected || row.is_action,
                                theme.text.primary,
                                TextAlign::Left,
                            );
                            let val_w=(content_w-lbl_w-8.0).max(0.0);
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
                                (content_w / theme.char_width(theme.font.caption)) as usize;
                            dl.text(
                                sub_r,
                                trim_path_or_label(&row.detail, max_det),
                                theme.font.caption,
                                false,
                                if row.selected {
                                    theme.text.secondary
                                } else {
                                    theme.text.muted
                                },
                                TextAlign::Left,
                            );
                        } else {
                            let det_w = (content_w * 0.50).min(theme.scale_px(440.0));
                            let lbl_w = (content_w - det_w - 8.0).max(0.0);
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
                            let det_cw = theme.char_width(theme.font.caption);
                            dl.text(
                                Rect::new(r.right() - det_w - 8.0, r.y, det_w, r.h),
                                trim_path_or_label(&row.detail, (det_w / det_cw) as usize),
                                theme.font.caption,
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
                    rows.scroll_y,
                    list_inner.h,
                    rows.content_h,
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
            theme.stroke.hairline,
            theme.glow.none,
        );
        let b_inner = bottom.inset(theme.space.sm, theme.space.xs);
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
                    Rect::new(b_inner.x,b_inner.y+theme.space.pill_h,b_inner.w,theme.space.pill_h),
                    export_line,
                    theme.font.small,
                    false,
                    theme.text.primary,
                    TextAlign::Left,
                );
                dl.text(
                    Rect::new(b_inner.x,b_inner.y+theme.space.pill_h*2.,b_inner.w,theme.space.pill_h),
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
        }
        if !hub.hints.is_empty() {
            let hint_text = hub
                .hints
                .iter()
                .map(|(k, desc)| format!("{k} {desc}"))
                .collect::<Vec<_>>()
                .join("  ·  ");
            let hint_rect = Rect::new(
                b_inner.x,
                (b_inner.bottom() - theme.line_height(theme.font.caption)).max(b_inner.y),
                b_inner.w,
                theme.line_height(theme.font.caption),
            );
            dl.text(
                hint_rect,
                trim_label(&hint_text, theme.fit_chars(hint_rect.w, theme.font.caption)),
                theme.font.caption,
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
            actions: Vec::new(),
            hints: Vec::new(),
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
            actions: Vec::new(),
            hints: Vec::new(),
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
