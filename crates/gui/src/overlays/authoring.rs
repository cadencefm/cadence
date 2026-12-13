//! Create / Workflow / Pattern Authoring draft, Value Input, and Confirm modal overlays.
use super::{
    draw_vertical_scrollbar, sheet::draw_footer_hints, OverlaySheet, SCROLLBAR_RESERVE_PX,
};
use crate::display::{centered_window_start, trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::{Color, Theme};
use cadence_app::authoring::{DraftField, DraftInput, DraftView};
use cadence_app::ValueInputView;

pub(super) fn draw_authoring(dl: &mut DisplayList, rect: Rect, draft: &DraftView, theme: &Theme) {
    let inner = OverlaySheet::open(
        dl,
        rect,
        &format!("{}  ·  DRAFT", draft.title),
        theme.accent.focus,
        theme,
    )
    .body;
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
                theme.stroke.hairline,
                theme.glow.none,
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
                        dl.panel(
                            r,
                            row_bg,
                            row_border,
                            theme.radii.badge,
                            theme.stroke.hairline,
                            theme.glow.subtle,
                        );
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
                        (true, true) => {
                            format!("▲ {above} · {}/{total} · ▼ {below}", active_idx + 1)
                        }
                        (true, false) => format!("▲ {above} · {}/{total}", active_idx + 1),
                        (false, true) => format!("{}/{total} · ▼ {below}", active_idx + 1),
                        (false, false) => format!("{}/{total}", active_idx + 1),
                    };
                    dl.text(
                        foot.inset(6.0, 0.0),
                        indicator,
                        theme.font.micro,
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
                let (input_box, _) = body.split_top(theme.scale_px(34.0));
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
                    theme.stroke.hairline,
                    theme.glow.subtle,
                );
                dl.text(
                    input_box.inset(10.0, 0.0),
                    format!("> {}▏", draft.text),
                    theme.font.body,
                    true,
                    theme.text.primary,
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
                    "Sampler source".into()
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
                    format!("Choice {}/{}", (sel + 1).min(total_cands), total_cands)
                } else {
                    "Choices".into()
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
                        dl.panel(
                            row_rect,
                            row_bg,
                            row_border,
                            theme.radii.badge,
                            theme.stroke.hairline,
                            theme.glow.subtle,
                        );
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
        let primary = draft.can_commit.then_some(("Commit", theme.accent.focus));
        let hint_area = draw_sheet_footer_actions(dl, footer, primary, theme);
        draw_footer_hints(dl, hint_area, &draft.hints, theme);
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
    let inner = OverlaySheet::open(dl, rect, &input.title, frame_accent, theme).body;
    dl.with_clip(inner, |dl| {
        let (body, footer) = inner.split_bottom(theme.space.row_h);
        let (caption, rest) = body.split_top(theme.space.pill_h);
        let (units, rest) = rest.split_top(theme.space.pill_h);
        let (entry, status) = rest.split_top(theme.space.row_h + theme.space.md);
        let subtitle = format!("{}  ·  {}", input.subtitle, input.current_display);
        dl.text(
            caption,
            trim_label(&subtitle, theme.fit_chars(caption.w, theme.font.body)),
            theme.font.body,
            true,
            theme.text.primary,
            TextAlign::Left,
        );
        dl.text(
            units,
            trim_label(
                &input.units_hint,
                theme.fit_chars(units.w, theme.font.small),
            ),
            theme.font.small,
            false,
            theme.text.secondary,
            TextAlign::Left,
        );
        let field = entry.inset(0., theme.space.xs);
        dl.panel(
            field,
            theme.surface.recessed,
            theme.focus_ring(frame_accent),
            theme.radii.badge,
            theme.stroke.focus,
            theme.glow.active,
        );
        let text = field.inset(theme.space.sm, 0.);
        let max = theme.fit_chars(text.w, theme.font.body).saturating_sub(1);
        let drop_count = input.input.chars().count().saturating_sub(max);
        let visible: String = input.input.chars().skip(drop_count).collect();
        if input.select_all {
            let sel_w = visible.chars().count() as f32 * theme.char_width(theme.font.body);
            let selected = text.split_left(sel_w).0.inset(0., theme.stroke.accent);
            dl.rounded(selected, theme.surface.selection, theme.radii.badge);
        }
        dl.text(
            text,
            format!("{visible}▏"),
            theme.font.body,
            true,
            theme.text.primary,
            TextAlign::Left,
        );
        if let Some(message) = input.error.as_ref().or(input.live_preview.as_ref()) {
            let color = if input.error.is_some() {
                theme.accent.alert
            } else {
                theme.accent.playhead
            };
            dl.text(
                status,
                message,
                theme.font.small,
                true,
                color,
                TextAlign::Left,
            );
        }
        let hint_area =
            draw_sheet_footer_actions(dl, footer, Some(("Commit", theme.accent.edit)), theme);
        draw_footer_hints(dl, hint_area, &input.hints, theme);
    });
}

pub(super) fn draw_confirm(
    dl: &mut DisplayList,
    rect: Rect,
    title: &str,
    message: &str,
    buttons: &[cadence_app::view::OverlayButtonView],
    theme: &Theme,
) {
    use cadence_app::view::OverlayButtonTone;
    let inner = OverlaySheet::open(dl, rect, title, theme.accent.alert, theme).body;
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

        // Bottom action row projected directly from `Confirmation::Choices::button_views()`.
        if buttons.is_empty() {
            return;
        }
        let foot_h = theme.scale_px(24.0).max(22.0);
        let foot_y = inner.bottom() - foot_h;
        let cw = theme.char_width(theme.font.small);
        let kcw = theme.char_width(theme.font.caption);
        let side_pad = theme.scale_px(10.0).max(8.0);
        let key_pad = theme.scale_px(8.0).max(6.0);
        let key_gap = theme.scale_px(6.0).max(4.0);
        let gap = theme.scale_px(8.0).max(6.0);
        let min_btn_w = theme.scale_px(64.0);

        let desired: Vec<(f32, f32)> = buttons
            .iter()
            .map(|btn| {
                let lbl_w = btn.label.chars().count() as f32 * cw;
                let key_w = if btn.shortcut.is_empty() {
                    0.0
                } else {
                    btn.shortcut.chars().count() as f32 * kcw + key_pad
                };
                let content_w = if key_w > 0.0 {
                    lbl_w + key_gap + key_w
                } else {
                    lbl_w
                };
                ((content_w + side_pad * 2.0).max(min_btn_w), key_w)
            })
            .collect();
        let total_gaps = gap * buttons.len().saturating_sub(1) as f32;
        let sum_w: f32 = desired.iter().map(|(w, _)| *w).sum();
        let avail_w = (inner.w - total_gaps).max(min_btn_w);
        let shrink = if sum_w > avail_w && sum_w > 0.0 {
            avail_w / sum_w
        } else {
            1.0
        };
        let widths: Vec<f32> = desired.iter().map(|(w, _)| (*w * shrink).floor()).collect();
        let row_w: f32 = widths.iter().sum::<f32>() + total_gaps;
        let mut x = (inner.right() - row_w).max(inner.x);

        for (idx, (btn, (&w, &key_w))) in buttons
            .iter()
            .zip(widths.iter().zip(desired.iter().map(|(_, kw)| kw)))
            .enumerate()
        {
            let rect = Rect::new(x, foot_y, w, foot_h);
            x = rect.right() + gap;

            let (bg, bdr, fg, stroke, glow) = match btn.tone {
                OverlayButtonTone::Primary => {
                    let (bg, bdr, fg) = theme.pill_colors(theme.accent.playhead, btn.emphasized);
                    (
                        bg,
                        bdr,
                        fg,
                        if btn.emphasized {
                            theme.stroke.focus
                        } else {
                            theme.stroke.hairline
                        },
                        if btn.emphasized {
                            theme.glow.active
                        } else {
                            theme.glow.subtle
                        },
                    )
                }
                OverlayButtonTone::Destructive => {
                    let (bg, bdr, fg) = theme.pill_colors(theme.accent.alert, btn.emphasized);
                    (
                        bg,
                        bdr,
                        fg,
                        theme.stroke.hairline,
                        if btn.emphasized {
                            theme.glow.active
                        } else {
                            theme.glow.subtle
                        },
                    )
                }
                OverlayButtonTone::Accent => {
                    let (bg, bdr, fg) = theme.pill_colors(theme.accent.warning_key, btn.emphasized);
                    (bg, bdr, fg, theme.stroke.hairline, theme.glow.none)
                }
                OverlayButtonTone::Neutral => (
                    theme.surface.recessed,
                    theme.border.subtle,
                    theme.text.secondary,
                    theme.stroke.hairline,
                    theme.glow.none,
                ),
            };
            dl.panel(rect, bg, bdr, theme.radii.badge, stroke, glow);
            let show_key = key_w > 0.0 && rect.w >= key_w + side_pad * 2.0 + cw * 3.0;
            if show_key {
                let key_h = (rect.h - theme.scale_px(6.0)).max(14.0);
                let key_rect = Rect::new(
                    rect.right() - side_pad * 0.65 - key_w,
                    rect.y + (rect.h - key_h) * 0.5,
                    key_w,
                    key_h,
                );
                let lbl_rect = Rect::new(
                    rect.x + side_pad * 0.8,
                    rect.y,
                    (key_rect.x - rect.x - side_pad * 0.8 - key_gap).max(cw),
                    rect.h,
                );
                let max_lbl = theme.fit_chars(lbl_rect.w, theme.font.small);
                dl.text(
                    lbl_rect,
                    trim_label(&btn.label, max_lbl),
                    theme.font.small,
                    btn.tone != OverlayButtonTone::Neutral,
                    fg,
                    TextAlign::Center,
                );
                dl.rounded(
                    key_rect,
                    theme.translucent_tint(fg, 0.14),
                    theme.radii.badge * 0.75,
                );
                dl.text(
                    key_rect,
                    &btn.shortcut,
                    theme.font.caption,
                    true,
                    fg,
                    TextAlign::Center,
                );
            } else {
                let text_rect = rect.inset(theme.space.xs, 0.0);
                let max_lbl = theme.fit_chars(text_rect.w, theme.font.small);
                dl.text(
                    text_rect,
                    trim_label(&btn.label, max_lbl),
                    theme.font.small,
                    btn.tone != OverlayButtonTone::Neutral,
                    fg,
                    TextAlign::Center,
                );
            }
            dl.push_hit_rect(rect, HitTarget::Overlay(OverlayHit::ActionButton(idx)));
        }
    });
}

fn draw_sheet_footer_actions(
    dl: &mut DisplayList,
    area: Rect,
    primary_button: Option<(&str, Color)>,
    theme: &Theme,
) -> Rect {
    let foot_h = theme.scale_px(22.0).max(22.0);
    let foot_y = area.bottom() - foot_h;
    let cw = theme.char_width(theme.font.small);
    let cancel_w = (6.0 * cw + 24.0).max(68.0);
    let primary_w = primary_button
        .map(|(lbl, _)| (lbl.chars().count() as f32 * cw + 26.0).max(76.0))
        .unwrap_or(0.0);
    let cancel_rect = Rect::new(area.right() - cancel_w, foot_y, cancel_w, foot_h);
    let mut left_edge = cancel_rect.x;
    if let Some((label, accent)) = primary_button {
        let primary_rect = Rect::new(cancel_rect.x - primary_w - 8.0, foot_y, primary_w, foot_h);
        left_edge = primary_rect.x;
        let (ok_bg, ok_bdr, ok_fg) = theme.pill_colors(accent, true);
        dl.panel(
            primary_rect,
            ok_bg,
            ok_bdr,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.active,
        );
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
        theme.stroke.hairline,
        theme.glow.none,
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
    Rect::new(
        area.x,
        foot_y,
        (left_edge - area.x - theme.space.sm).max(0.0),
        foot_h,
    )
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
            hints: Vec::new(),
        }
    }

    #[test]
    fn authoring_footer_offers_commit_only_on_ready_forms() {
        let theme = Theme::cadence_dark();
        let rect = Rect::new(40.0, 40.0, 780.0, 440.0);

        // A complete form exposes both actions.
        let mut form_dl = DisplayList::new(1000.0, 600.0, 1.0);
        draw_authoring(&mut form_dl, rect, &sample_draft(true), &theme);
        assert_eq!(form_dl.current_clip(), form_dl.viewport);
        assert!(form_dl
            .base
            .texts
            .iter()
            .all(|t| !t.text.contains("Cmd/Ctrl+Enter")));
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
        assert!(chooser_dl.base.texts.iter().any(|t| t.text == "Cancel"));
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
