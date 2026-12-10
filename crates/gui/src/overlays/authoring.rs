//! Create / Workflow / Pattern Authoring draft, Value Input, and Confirm modal overlays.
use super::{draw_modal_sheet, draw_vertical_scrollbar, SCROLLBAR_RESERVE_PX};
use crate::display::{centered_window_start, trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::{Color, Theme};
use cadence_app::authoring::{DraftField, DraftInput, DraftView};
use cadence_app::ValueInputView;

pub(super) fn draw_authoring(dl: &mut DisplayList, rect: Rect, draft: &DraftView, theme: &Theme) {
    let inner = draw_modal_sheet(
        dl,
        rect,
        &format!("{}  ·  DRAFT", draft.title),
        theme.accent.focus,
        theme,
    );
    dl.with_clip(inner, |dl| {
        let footer_h = theme.scale_px(80.0).max(78.0);
        let (top, footer) = inner.split_bottom(footer_h);
        let (left, right) = if draft.fields.is_empty() {
            (Rect::default(), top)
        } else {
            let (l, r) = top.split_left((top.w * 0.34).clamp(180.0, 260.0));
            (l, Rect::new(r.x + 12.0, r.y, (r.w - 12.0).max(0.0), r.h))
        };

        // Left field list (vertically scrolled around the active field so deep nested PlacedLane drafts never clip).
        if !left.is_empty() {
            dl.panel(
                left,
                theme.surface.recessed,
                theme.border.subtle,
                theme.radii.pill,
                1.0,
                0.0,
            );
            dl.with_clip(left, |dl| {
                let row_h = 24.0;
                let total = draft.fields.len();
                let active_idx = draft.fields.iter().position(|f| f.active).unwrap_or(0);
                let full_visible = ((left.h - 8.0) / row_h).floor().max(1.0) as usize;
                let needs_scroll = total > full_visible;
                let (list_rect, scroll_foot) = if needs_scroll && left.h > 48.0 {
                    let (body, foot) = left.split_bottom(18.0);
                    (body, Some(foot))
                } else {
                    (left, None)
                };
                let visible = ((list_rect.h - 8.0) / row_h).floor().max(1.0) as usize;
                let overflows = total > visible;
                let row_w = if overflows {
                    (list_rect.w - 8.0 - SCROLLBAR_RESERVE_PX).max(40.0)
                } else {
                    list_rect.w - 8.0
                };
                let first = if draft.candidates.is_empty() {
                    draft.scroll_offset.map_or_else(
                        || centered_window_start(active_idx, total, visible),
                        |off| off.min(total.saturating_sub(visible)),
                    )
                } else {
                    centered_window_start(active_idx, total, visible)
                };
                for (vis_i, field) in draft.fields.iter().skip(first).take(visible).enumerate() {
                    let field_idx = first + vis_i;
                    let y = list_rect.y + 4.0 + vis_i as f32 * row_h;
                    let r = Rect::new(list_rect.x + 4.0, y, row_w, row_h - 2.0);
                    dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::FieldRow(field_idx)));
                    let (row_bg, row_border, row_fg) = theme.row_colors(field.active, false);
                    if field.active {
                        dl.panel(r, row_bg, row_border, theme.radii.badge, 1.0, 0.10);
                    }
                    let val = if field.value.is_empty() {
                        "—"
                    } else {
                        field.value.as_str()
                    };
                    let max_chars = ((r.w - 10.0) / theme.char_width(theme.font.small)) as usize;
                    dl.text(
                        r.inset(6.0, 0.0),
                        trim_label(
                            &format!(
                                "{} {}: {val}",
                                if field.active { "›" } else { " " },
                                field.label
                            ),
                            max_chars,
                        ),
                        theme.font.small,
                        field.active,
                        if field.active {
                            row_fg
                        } else {
                            theme.text.secondary
                        },
                        TextAlign::Left,
                    );
                }
                if overflows {
                    draw_vertical_scrollbar(
                        dl,
                        list_rect.inset(2.0, 4.0),
                        first as f32,
                        visible as f32,
                        total as f32,
                        theme.accent.focus,
                        theme,
                    );
                }
                if let Some(foot) = scroll_foot {
                    let above = first;
                    let below = total.saturating_sub(first + visible);
                    let indicator = match (above > 0, below > 0) {
                        (true, true) => format!("▲ {above} · {}/{total} · ▼ {below}", active_idx + 1),
                        (true, false) => format!("▲ {above} · {}/{total}", active_idx + 1),
                        (false, true) => format!("{}/{total} · ▼ {below}", active_idx + 1),
                        (false, false) => format!("{}/{total}", active_idx + 1),
                    };
                    dl.text(
                        foot.inset(6.0, 0.0),
                        indicator,
                        theme.font.small - 1.5,
                        false,
                        theme.text.muted,
                        TextAlign::Center,
                    );
                }
            });
        }

        // Right active field input / candidates.
        let (label_row, body) = right.split_top(24.0);
        dl.text(
            label_row,
            draft.field_label.as_str(),
            theme.font.body,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );

        match draft.input {
            DraftInput::Text | DraftInput::Number => {
                let (input_box, hint_area) = body.split_top(34.0);
                let bg = if draft.replace_on_type {
                    theme.tint_surface(theme.accent.warning_key, 0.68)
                } else {
                    theme.surface.recessed
                };
                dl.panel(
                    input_box,
                    bg,
                    theme.focus_ring(theme.accent.focus),
                    theme.radii.badge,
                    1.0,
                    0.10,
                );
                dl.text(
                    input_box.inset(10.0, 0.0),
                    format!("> {}▏", draft.text),
                    theme.font.body,
                    true,
                    theme.text.primary,
                    TextAlign::Left,
                );
                let help = if draft.field == DraftField::SampleFolder {
                    "Type folder path · F (when empty) or Ctrl+f opens folder picker · Enter accepts"
                } else if draft.replace_on_type {
                    "Type to replace the selected default · Enter keeps it"
                } else {
                    "Type value · Backspace edits · Ctrl+u clears"
                };
                dl.text(
                    Rect::new(hint_area.x, hint_area.y + 8.0, hint_area.w, 22.0),
                    help,
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            }
            DraftInput::Choice | DraftInput::Reference => {
                let (hdr_row, list_area) = body.split_top(22.0);
                let row_h = 24.0;
                let visible = (list_area.h / row_h).floor().max(1.0) as usize;
                let total_cands = draft.candidates.len();
                let overflows = total_cands > visible;
                let row_w = if overflows {
                    (list_area.w - SCROLLBAR_RESERVE_PX).max(60.0)
                } else {
                    list_area.w
                };
                let sel = draft.selected.unwrap_or(0);
                let hdr = if draft.field == DraftField::Sample {
                    "Enter/b opens sample browser · s leaves Sampler blank".into()
                } else if draft.input == DraftInput::Reference {
                    format!(
                        "/{}{} · {} compatible ({}/{})",
                        draft.query,
                        if draft.searching { "▏" } else { "" },
                        total_cands,
                        (sel + 1).min(total_cands),
                        total_cands
                    )
                } else if overflows {
                    format!(
                        "Click choice, press shortcut, or ↑/↓ + Enter  ({}/{})",
                        (sel + 1).min(total_cands),
                        total_cands
                    )
                } else {
                    "Click choice, press shortcut, or ↑/↓ + Enter".into()
                };
                dl.text(
                    hdr_row,
                    hdr,
                    theme.font.small,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );

                let first = draft.scroll_offset.map_or_else(
                    || centered_window_start(sel, total_cands, visible),
                    |off| off.min(total_cands.saturating_sub(visible)),
                );
                let small_cw = theme.char_width(theme.font.small);
                for (idx, cand) in draft
                    .candidates
                    .iter()
                    .enumerate()
                    .skip(first)
                    .take(visible)
                {
                    let y = list_area.y + (idx - first) as f32 * row_h;
                    let row_rect = Rect::new(list_area.x, y, row_w, row_h - 2.0);
                    dl.push_hit_rect(row_rect, HitTarget::Overlay(OverlayHit::Row(idx)));
                    let active = draft.selected == Some(idx);
                    let (row_bg, row_border, row_fg) = theme.row_colors(active, false);
                    if active {
                        dl.panel(row_rect, row_bg, row_border, theme.radii.badge, 1.0, 0.10);
                    }
                    let key = cand.key.map_or_else(|| " ".into(), |k| k.to_string());
                    dl.text(
                        Rect::new(row_rect.x + 6.0, row_rect.y, 26.0, row_rect.h),
                        key,
                        theme.font.small,
                        true,
                        theme.accent.warning_key,
                        TextAlign::Left,
                    );
                    let name_w = (row_rect.w * 0.34).clamp(104.0, 168.0);
                    let max_name = ((name_w - 4.0) / small_cw).max(6.0) as usize;
                    dl.text(
                        Rect::new(row_rect.x + 32.0, row_rect.y, name_w, row_rect.h),
                        trim_label(&cand.label, max_name),
                        theme.font.small,
                        active,
                        if active { row_fg } else { theme.text.primary },
                        TextAlign::Left,
                    );
                    let detail_w = (row_rect.w - 40.0 - name_w).max(0.0);
                    let max_detail = ((detail_w - 4.0) / small_cw).max(6.0) as usize;
                    dl.text(
                        Rect::new(row_rect.x + 36.0 + name_w, row_rect.y, detail_w, row_rect.h),
                        trim_label(&cand.detail, max_detail),
                        theme.font.small,
                        false,
                        if active {
                            theme.text.secondary
                        } else {
                            theme.text.muted
                        },
                        TextAlign::Left,
                    );
                }
                if overflows {
                    draw_vertical_scrollbar(
                        dl,
                        list_area,
                        first as f32,
                        visible as f32,
                        total_cands as f32,
                        theme.accent.focus,
                        theme,
                    );
                }
            }
        }

        // Footer summary + error + action legend.
        dl.fill(
            Rect::new(footer.x, footer.y, footer.w, 1.0),
            theme.border.subtle,
        );
        dl.text(
            Rect::new(footer.x, footer.y + 6.0, footer.w, 20.0),
            draft.summary.as_str(),
            theme.font.small,
            false,
            theme.accent.routing,
            TextAlign::Left,
        );
        if let Some(err) = &draft.error {
            dl.text(
                Rect::new(footer.x, footer.y + 28.0, footer.w, 22.0),
                format!("! {err}"),
                theme.font.small,
                true,
                theme.accent.alert,
                TextAlign::Left,
            );
        } else if let Some(prev) = draft.preview.first() {
            dl.text(
                Rect::new(footer.x, footer.y + 28.0, footer.w, 22.0),
                prev.as_str(),
                theme.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
            );
        }
        let (footer_legend, primary_btn) = if draft.can_commit {
            (
                "Enter accept · Cmd/Ctrl+Enter commit · Shift+Tab back · Esc cancel",
                Some(("Commit", theme.accent.focus)),
            )
        } else {
            ("Enter open  ·  Esc cancel", None)
        };
        draw_sheet_footer_actions(dl, footer, footer_legend, primary_btn, theme);
    });
}

pub(super) fn draw_value_input(
    dl: &mut DisplayList,
    rect: Rect,
    input: &ValueInputView,
    theme: &Theme,
) {
    let frame_accent = if input.error.is_some() {
        theme.accent.alert
    } else {
        theme.accent.edit
    };
    let inner = draw_modal_sheet(
        dl,
        rect,
        &format!("EXACT VALUE  ·  {}", input.title),
        frame_accent,
        theme,
    );
    dl.with_clip(inner, |dl| {
        let cw = theme.char_width(theme.font.small);
        let max_chars = ((inner.w - 4.0) / cw).max(16.0) as usize;
        dl.text(
            Rect::new(inner.x, inner.y, inner.w, 20.0),
            trim_label(
                &format!("{}  ·  Current: {}", input.subtitle, input.current_display),
                max_chars,
            ),
            theme.font.body,
            true,
            theme.text.primary,
            TextAlign::Left,
        );
        dl.text(
            Rect::new(inner.x, inner.y + 24.0, inner.w, 18.0),
            trim_label(&format!("Accepted: {}", input.units_hint), max_chars),
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
        );

        let box_rect = Rect::new(inner.x, inner.y + 52.0, inner.w, 36.0);
        let box_border = if input.error.is_some() {
            theme.accent.alert
        } else if input.live_preview.is_some() {
            theme.accent.playhead
        } else {
            theme.accent.edit
        };
        dl.panel(
            box_rect,
            theme.surface.recessed,
            theme.focus_ring(box_border),
            theme.radii.pill,
            1.5,
            if input.error.is_some() {
                0.25
            } else {
                theme.glow.edit_border * 0.40
            },
        );
        dl.text(
            box_rect.inset(10.0, 0.0),
            format!("> {}▏", input.input),
            theme.font.body,
            true,
            theme.text.primary,
            TextAlign::Left,
        );

        let status_y = box_rect.bottom() + 12.0;
        if let Some(err) = &input.error {
            dl.text(
                Rect::new(inner.x, status_y, inner.w, 22.0),
                trim_label(&format!("! {err}"), max_chars),
                theme.font.small,
                true,
                theme.accent.alert,
                TextAlign::Left,
            );
        } else if let Some(preview) = &input.live_preview {
            dl.text(
                Rect::new(inner.x, status_y, inner.w, 22.0),
                trim_label(&format!("✓ Will apply:  {preview}"), max_chars),
                theme.font.small,
                true,
                theme.accent.playhead,
                TextAlign::Left,
            );
        } else {
            dl.text(
                Rect::new(inner.x, status_y, inner.w, 22.0),
                "Type an exact value or press Enter to keep current",
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        }

        draw_sheet_footer_actions(
            dl,
            inner,
            "Enter commit  ·  Cmd/Ctrl+u clear  ·  Esc cancel",
            Some(("Commit", theme.accent.edit)),
            theme,
        );
    });
}

pub(super) fn draw_confirm(
    dl: &mut DisplayList,
    rect: Rect,
    title: &str,
    message: &str,
    confirm_label: &str,
    save_label: Option<&str>,
    theme: &Theme,
) {
    let inner = draw_modal_sheet(dl, rect, title, theme.accent.alert, theme);
    dl.with_clip(inner, |dl| {
        let max_body_chars = ((inner.w - 4.0) / theme.char_width(theme.font.body))
            .floor()
            .max(16.0) as usize;
        let max_small_chars = ((inner.w - 4.0) / theme.char_width(theme.font.small))
            .floor()
            .max(20.0) as usize;
        let line0_h = theme.scale_px(24.0).max(20.0);
        let line_step = theme.scale_px(20.0).max(16.0);
        let lines: Vec<&str> = message.lines().collect();
        if let Some(first) = lines.first() {
            dl.text(
                Rect::new(inner.x, inner.y + 4.0, inner.w, line0_h),
                trim_label(first, max_body_chars),
                theme.font.body,
                lines.len() > 1,
                theme.text.primary,
                TextAlign::Left,
            );
        }
        for (idx, line) in lines.iter().skip(1).take(2).enumerate() {
            dl.text(
                Rect::new(
                    inner.x,
                    inner.y + 8.0 + line0_h + idx as f32 * line_step,
                    inner.w,
                    line_step,
                ),
                trim_label(line, max_small_chars),
                theme.font.small,
                false,
                theme.text.secondary,
                TextAlign::Left,
            );
        }

        // Bottom action row: [Save & …] (optional emerald primary), [Discard / Delete] (alert), [Cancel] (neutral).
        let foot_h = theme.scale_px(24.0).max(22.0);
        let foot_y = inner.bottom() - foot_h;
        let cw = theme.char_width(theme.font.small);
        let btn_pad = theme.scale_px(22.0).max(18.0);
        let gap = theme.scale_px(8.0).max(6.0);

        let cancel_w = ("Cancel".len() as f32 * cw + btn_pad).max(theme.scale_px(68.0));
        let confirm_w =
            (confirm_label.chars().count() as f32 * cw + btn_pad).max(theme.scale_px(76.0));
        let save_w = save_label
            .map(|lbl| (lbl.chars().count() as f32 * cw + btn_pad).max(theme.scale_px(82.0)))
            .unwrap_or(0.0);

        let mut right_x = inner.right();

        // 1. Cancel (far right, ActionButton(1))
        let cancel_rect = Rect::new(right_x - cancel_w, foot_y, cancel_w, foot_h);
        dl.panel(
            cancel_rect,
            theme.surface.recessed,
            theme.border.subtle,
            theme.radii.badge,
            1.0,
            0.0,
        );
        dl.text(
            cancel_rect,
            "Cancel",
            theme.font.small,
            false,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(cancel_rect, HitTarget::Overlay(OverlayHit::ActionButton(1)));
        right_x = cancel_rect.x - gap;

        // 2. Destructive / confirm button (ActionButton(0))
        let confirm_rect = Rect::new(right_x - confirm_w, foot_y, confirm_w, foot_h);
        let (ok_bg, ok_bdr, ok_fg) = theme.pill_colors(theme.accent.alert, save_label.is_none());
        dl.panel(
            confirm_rect,
            ok_bg,
            ok_bdr,
            theme.radii.badge,
            1.1,
            if save_label.is_none() { 0.16 } else { 0.08 },
        );
        dl.text(
            confirm_rect,
            confirm_label,
            theme.font.small,
            true,
            ok_fg,
            TextAlign::Center,
        );
        dl.push_hit_rect(
            confirm_rect,
            HitTarget::Overlay(OverlayHit::ActionButton(0)),
        );
        right_x = confirm_rect.x - gap;

        // 3. Optional Save & Continue button (ActionButton(2), emerald recommended primary)
        if let Some(lbl) = save_label {
            let save_rect = Rect::new(right_x - save_w, foot_y, save_w, foot_h);
            let (s_bg, s_bdr, s_fg) = theme.pill_colors(theme.accent.playhead, true);
            dl.panel(save_rect, s_bg, s_bdr, theme.radii.badge, 1.2, 0.18);
            dl.text(
                save_rect,
                lbl,
                theme.font.small,
                true,
                s_fg,
                TextAlign::Center,
            );
            dl.push_hit_rect(save_rect, HitTarget::Overlay(OverlayHit::ActionButton(2)));
            right_x = save_rect.x - gap;
        }

        // Left key hint if enough room remains
        let hint = if save_label.is_some() {
            "S save · Y discard · Esc cancel"
        } else {
            "Y/Enter confirm · Esc cancel"
        };
        let hint_w = (right_x - inner.x).max(0.0);
        if hint_w >= theme.scale_px(96.0) {
            let max_hint = (hint_w / cw).floor().max(8.0) as usize;
            dl.text(
                Rect::new(inner.x, foot_y, hint_w, foot_h),
                trim_label(hint, max_hint),
                theme.font.small,
                true,
                theme.accent.warning_key,
                TextAlign::Left,
            );
        }
    });
}

fn draw_sheet_footer_actions(
    dl: &mut DisplayList,
    area: Rect,
    hint: &str,
    primary_button: Option<(&str, Color)>,
    theme: &Theme,
) {
    let foot_h = theme.scale_px(22.0).max(22.0);
    let foot_y = area.bottom() - foot_h;
    let cw = theme.char_width(theme.font.small);
    let cancel_w = (6.0 * cw + 24.0).max(68.0);
    let primary_w = primary_button
        .map(|(lbl, _)| (lbl.chars().count() as f32 * cw + 26.0).max(76.0))
        .unwrap_or(0.0);
    let btns_w = if primary_w > 0.0 {
        primary_w + cancel_w + 8.0
    } else {
        cancel_w
    };
    let hint_w = (area.w - btns_w - 8.0).max(0.0);
    if hint_w >= 80.0 {
        let max_hint = (hint_w / cw).floor().max(8.0) as usize;
        dl.text(
            Rect::new(area.x, foot_y, hint_w, foot_h),
            trim_label(hint, max_hint),
            theme.font.small,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );
    }
    let cancel_rect = Rect::new(area.right() - cancel_w, foot_y, cancel_w, foot_h);
    if let Some((label, accent)) = primary_button {
        let primary_rect = Rect::new(cancel_rect.x - primary_w - 8.0, foot_y, primary_w, foot_h);
        let (ok_bg, ok_bdr, ok_fg) = theme.pill_colors(accent, true);
        dl.panel(primary_rect, ok_bg, ok_bdr, theme.radii.badge, 1.1, 0.16);
        dl.text(
            primary_rect,
            label,
            theme.font.small,
            true,
            ok_fg,
            TextAlign::Center,
        );
        dl.push_hit_rect(
            primary_rect,
            HitTarget::Overlay(OverlayHit::ActionButton(0)),
        );
    }

    dl.panel(
        cancel_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.badge,
        1.0,
        0.0,
    );
    dl.text(
        cancel_rect,
        "Cancel",
        theme.font.small,
        false,
        theme.text.secondary,
        TextAlign::Center,
    );
    dl.push_hit_rect(cancel_rect, HitTarget::Overlay(OverlayHit::ActionButton(1)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::authoring::{DraftCandidate, DraftFieldView};

    fn sample_draft(with_fields: bool) -> DraftView {
        DraftView {
            title: if with_fields {
                "NEW PLACED LANE".into()
            } else {
                "NEW · choose an object".into()
            },
            fields: if with_fields {
                vec![DraftFieldView {
                    label: "Name".into(),
                    value: "Lead".into(),
                    active: true,
                }]
            } else {
                Vec::new()
            },
            field: DraftField::Name,
            field_label: if with_fields {
                "Name".into()
            } else {
                "Create".into()
            },
            input: if with_fields {
                DraftInput::Text
            } else {
                DraftInput::Choice
            },
            text: "Lead".into(),
            replace_on_type: true,
            query: String::new(),
            searching: false,
            candidates: vec![DraftCandidate {
                id: None,
                key: Some('p'),
                label: "Placed lane".into(),
                detail: "Node + Instrument + Lane".into(),
            }],
            selected: Some(0),
            scroll_offset: None,
            summary: "Summary".into(),
            preview: Vec::new(),
            error: None,
            can_commit: with_fields,
            hints: if with_fields {
                vec![
                    ("Enter", "accept"),
                    ("Cmd/Ctrl+Enter", "commit"),
                    ("Shift+Tab", "back"),
                    ("Esc", "cancel"),
                ]
            } else {
                vec![("Enter", "open"), ("Esc", "cancel")]
            },
        }
    }

    #[test]
    fn authoring_modal_footer_includes_cmd_ctrl_enter_commit_and_action_pills_for_forms() {
        let theme = Theme::cadence_dark();
        let rect = Rect::new(40.0, 40.0, 780.0, 440.0);

        // Workflow / Authoring draft shows `Cmd/Ctrl+Enter commit` plus clickable `[Commit]` & `[Cancel]` pills.
        let mut form_dl = DisplayList::new(1000.0, 600.0, 1.0);
        draw_authoring(&mut form_dl, rect, &sample_draft(true), &theme);
        assert_eq!(form_dl.current_clip(), form_dl.viewport);
        assert!(
            form_dl.base.texts.iter().any(|t| {
                t.color == theme.accent.warning_key && t.text.contains("Cmd/Ctrl+Enter commit")
            }),
            "form footer must advertise Cmd/Ctrl+Enter commit"
        );
        assert!(form_dl.base.texts.iter().any(|t| t.text == "Commit"));
        assert!(form_dl.base.texts.iter().any(|t| t.text == "Cancel"));
        assert!(form_dl
            .hits()
            .find_target(HitTarget::Overlay(OverlayHit::ActionButton(0)))
            .is_some());
        assert!(form_dl
            .hits()
            .find_target(HitTarget::Overlay(OverlayHit::ActionButton(1)))
            .is_some());

        // Initial `NEW · choose an object` chooser omits `Commit` / `Cmd/Ctrl+Enter` while keeping `[Cancel]`.
        let mut chooser_dl = DisplayList::new(1000.0, 600.0, 1.0);
        draw_authoring(&mut chooser_dl, rect, &sample_draft(false), &theme);
        assert_eq!(chooser_dl.current_clip(), chooser_dl.viewport);
        assert!(
            !chooser_dl
                .base
                .texts
                .iter()
                .any(|t| t.text.contains("Ctrl+Enter") || t.text == "Commit"),
            "initial object chooser must not advertise commit"
        );
        assert!(
            chooser_dl.base.texts.iter().any(|t| {
                t.color == theme.accent.warning_key && t.text == "Enter open  ·  Esc cancel"
            }),
            "initial object chooser footer must list Enter open · Esc cancel"
        );
        assert!(chooser_dl
            .hits()
            .find_target(HitTarget::Overlay(OverlayHit::ActionButton(0)))
            .is_none());
        assert!(chooser_dl
            .hits()
            .find_target(HitTarget::Overlay(OverlayHit::ActionButton(1)))
            .is_some());
    }
}
