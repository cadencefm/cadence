//! Anchored rectangular glass popover renderer for [`ContextMenuView`].
//!
//! Renders right-click or keyboard-summoned contextual action & inline sculpt menus using
//! strictly `&Theme` tokens, `CardShell::stage_glass`, balanced `dl.with_clip(...)` scopes,
//! and co-emitted [`ContextMenuHit`] regions (`Backdrop`, `Card`, `Item`, `ParamBar`).
use super::{draw_vertical_scrollbar, SCROLLBAR_RESERVE_PX};
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{ContextMenuHit, HitTarget};
use crate::theme::{Color, Theme};
use crate::widgets::layout_stack::CardShell;
use cadence_app::view::{ContextMenuItemKindView, ContextMenuView};

const ACTION_ROW_H: f32 = 28.0;
const PARAM_ROW_H: f32 = 34.0;
const ROW_GAP: f32 = 2.0;
const FOOTER_H: f32 = 24.0;
const CARD_PAD_X: f32 = 8.0;
const CARD_PAD_Y: f32 = 6.0;
const VIEWPORT_MARGIN: f32 = 10.0;
const POINTER_OFFSET_X: f32 = 8.0;
const POINTER_OFFSET_Y: f32 = 6.0;
const FLIP_MARGIN: f32 = 12.0;

#[inline]
fn row_height(kind: &ContextMenuItemKindView, theme: &Theme) -> f32 {
    match kind {
        ContextMenuItemKindView::ParamBar { .. } => theme.scale_px(PARAM_ROW_H).max(30.0),
        ContextMenuItemKindView::Action { .. } | ContextMenuItemKindView::SubMenu { .. } => {
            theme.scale_px(ACTION_ROW_H).max(24.0)
        }
    }
}

/// Compute viewport-safe anchored popover bounds from `anchor` (`Some((x, y))` for right-click,
/// `None` for keyboard `;`), flipping across the pointer when near viewport edges.
pub(crate) fn compute_anchored_rect(
    viewport: Rect,
    anchor: Option<(f32, f32)>,
    card_w: f32,
    card_h: f32,
) -> Rect {
    let safe = viewport.inset(VIEWPORT_MARGIN, VIEWPORT_MARGIN);
    let w = card_w.min(safe.w.max(200.0)).max(180.0);
    let h = card_h.min(safe.h.max(100.0)).max(96.0);
    let max_x = (safe.right() - w).max(safe.x);
    let max_y = (safe.bottom() - h).max(safe.y);

    let (raw_x, raw_y) = match anchor {
        Some((ax, ay)) if ax.is_finite() && ay.is_finite() => {
            let x = if ax + POINTER_OFFSET_X + w > viewport.right() - FLIP_MARGIN {
                ax - w - POINTER_OFFSET_X
            } else {
                ax + POINTER_OFFSET_X
            };
            let y = if ay + POINTER_OFFSET_Y + h > viewport.bottom() - FLIP_MARGIN {
                ay - h - POINTER_OFFSET_Y
            } else {
                ay + POINTER_OFFSET_Y
            };
            (x, y)
        }
        _ => {
            // Keyboard `;`: anchor cleanly in upper-center-right below top chrome and above footer.
            let x = viewport.x + (viewport.w - w) * 0.52;
            let preferred_y = viewport.y + 68.0;
            let bottom_guard = (viewport.bottom() - h - 46.0).max(safe.y);
            let y = preferred_y.min(bottom_guard);
            (x, y)
        }
    };

    Rect::new(raw_x.clamp(safe.x, max_x), raw_y.clamp(safe.y, max_y), w, h)
}

/// Render an anchored glass contextual & sculpt popover overlay with co-emitted [`ContextMenuHit`]s.
pub(super) fn draw_context_menu(
    dl: &mut DisplayList,
    viewport: Rect,
    view: &ContextMenuView,
    theme: &Theme,
) {
    // 1. Light scrim + full-viewport backdrop hit target.
    dl.fill(viewport, theme.scrim(0.28));
    dl.push_hit_rect(viewport, HitTarget::ContextMenu(ContextMenuHit::Backdrop));

    let has_param_bars = view
        .entries
        .iter()
        .any(|e| matches!(e.kind, ContextMenuItemKindView::ParamBar { .. }));
    let any_driver_badge = view.entries.iter().any(|e| {
        matches!(
            &e.kind,
            ContextMenuItemKindView::ParamBar {
                driver_badge: Some(_),
                ..
            }
        )
    });
    let preferred_w = theme.scale_px(if has_param_bars { 472.0 } else { 346.0 });
    let header_h = theme.scale_px(if view.subtitle.is_some() { 44.0 } else { 30.0 });
    let footer_h = theme.scale_px(FOOTER_H).max(22.0);
    let min_row_h = theme.scale_px(ACTION_ROW_H).max(24.0);

    // Precompute vertical row layout offsets for exact sizing & scroll centering.
    let mut row_offsets: Vec<(f32, f32)> = Vec::with_capacity(view.entries.len());
    let mut content_h = 0.0_f32;
    for (idx, entry) in view.entries.iter().enumerate() {
        if idx > 0 {
            content_h += ROW_GAP;
        }
        let rh = row_height(&entry.kind, theme);
        row_offsets.push((content_h, rh));
        content_h += rh;
    }

    let natural_h = header_h + CARD_PAD_Y * 2.0 + content_h.max(min_row_h) + footer_h + 4.0;
    let max_card_h = (viewport.h - 100.0).max(120.0);
    let card_h = natural_h.min(max_card_h);
    let card_rect = compute_anchored_rect(viewport, view.anchor, preferred_w, card_h);

    // 2. High-opacity floating frosted-glass card shell (occludes busy timelines cleanly).
    let accent = if has_param_bars || view.can_go_back {
        theme.accent.edit
    } else {
        theme.accent.focus
    };
    let card_radius = theme.radii.panel + 2.0;
    dl.rounded(card_rect, theme.translucent_overlay(0.97), card_radius);
    let mut shell =
        CardShell::stage_glass(card_radius, 1.5, 1.5).with_border(theme.focus_ring(accent));
    shell.opacity = 1.0;
    let frame_inner = shell.draw(dl, card_rect, theme);
    dl.push_hit_rect(card_rect, HitTarget::ContextMenu(ContextMenuHit::Card));

    // 3. Header ribbon with breadcrumb & right-aligned `; / Esc` badge.
    let (hdr, rest) = frame_inner.split_top(header_h);
    dl.quad_full(
        hdr,
        QuadStyle::gradient(
            theme.translucent_tint(accent, 0.72),
            theme.translucent_tint(accent, 0.16),
        )
        .with_radius((theme.radii.panel - 0.5).max(2.0)),
    );
    dl.fill(
        Rect::new(hdr.x, hdr.bottom() - 1.0, hdr.w, 1.0),
        theme.border.hairline,
    );

    let (title_line, subtitle_line) = if view.subtitle.is_some() {
        let (t, s) = hdr.split_top(theme.scale_px(24.0).max(20.0));
        (t, Some(s))
    } else {
        (hdr, None)
    };

    let hint_pill_text = if view.can_go_back {
        "← h · Esc"
    } else {
        "; / Esc"
    };
    let pill_font = (theme.font.small - 0.5).max(9.0);
    let pill_w = (hint_pill_text.chars().count() as f32 * theme.char_width(pill_font)
        + theme.scale_px(14.0))
    .clamp(theme.scale_px(48.0), theme.scale_px(96.0));
    let title_inner = title_line.inset(10.0, 0.0);
    let (crumb_area, pill_area) = title_inner.split_right(pill_w);
    let hint_pill_h = theme.scale_px(18.0).clamp(16.0, pill_area.h);
    let pill_rect = Rect::new(
        pill_area.x,
        pill_area.y + (pill_area.h - hint_pill_h).max(0.0) * 0.5,
        pill_area.w,
        hint_pill_h,
    );
    let (pbg, pborder, pfg) = theme.pill_colors(accent, false);
    dl.panel(pill_rect, pbg, pborder, theme.radii.badge, 0.8, 0.0);
    dl.text(
        pill_rect,
        hint_pill_text,
        pill_font,
        true,
        pfg,
        TextAlign::Center,
    );

    let crumb_text = if view.breadcrumb.is_empty() {
        view.title.clone()
    } else {
        view.breadcrumb.join("  ›  ")
    };
    let crumb_w = (crumb_area.w - 8.0).max(24.0);
    let max_crumb = (crumb_w / theme.char_width(theme.font.small))
        .floor()
        .max(8.0) as usize;
    dl.text(
        Rect::new(crumb_area.x, crumb_area.y, crumb_w, crumb_area.h),
        trim_label(&crumb_text, max_crumb),
        theme.font.small,
        true,
        theme.focus_ring(accent),
        TextAlign::Left,
    );

    if let (Some(sub_rect), Some(sub)) = (subtitle_line, view.subtitle.as_deref()) {
        let sub_in = sub_rect.inset(10.0, 0.0);
        let max_sub = (sub_in.w / theme.char_width(pill_font)).floor().max(8.0) as usize;
        dl.text(
            Rect::new(sub_in.x, sub_in.y - 1.0, sub_in.w, sub_in.h),
            trim_label(sub, max_sub),
            pill_font,
            false,
            theme.text.secondary,
            TextAlign::Left,
        );
    }

    // 4. Body list + compact footer strip.
    let (body_outer, footer_outer) = rest.split_bottom(footer_h);
    let list_rect = body_outer.inset(CARD_PAD_X, CARD_PAD_Y);
    let overflows = content_h > list_rect.h + 0.5;
    let row_w = if overflows {
        (list_rect.w - SCROLLBAR_RESERVE_PX).max(80.0)
    } else {
        list_rect.w
    };

    // Keep the focused row centered cleanly when the list overflows vertically.
    let max_scroll = (content_h - list_rect.h).max(0.0);
    let scroll_y = if max_scroll <= 0.0 || row_offsets.is_empty() {
        0.0
    } else {
        let cur = view.cursor.min(row_offsets.len() - 1);
        let (sel_top, sel_h) = row_offsets[cur];
        let sel_bot = sel_top + sel_h;
        let desired = ((sel_top + sel_bot) * 0.5 - list_rect.h * 0.5).clamp(0.0, max_scroll);
        if sel_bot - desired > list_rect.h {
            (sel_bot - list_rect.h + 2.0).clamp(0.0, max_scroll)
        } else if sel_top < desired {
            sel_top.clamp(0.0, max_scroll)
        } else {
            desired
        }
    };

    dl.with_clip(list_rect, |dl| {
        let cw_small = theme.char_width(theme.font.small);
        for (idx, entry) in view.entries.iter().enumerate() {
            let (off_y, rh) = row_offsets[idx];
            let y = list_rect.y + off_y - scroll_y;
            if y + rh < list_rect.y - 1.0 || y > list_rect.bottom() + 1.0 {
                continue;
            }
            let row = Rect::new(list_rect.x, y, row_w, rh);
            let selected = idx == view.cursor;
            let is_destructive = matches!(
                entry.kind,
                ContextMenuItemKindView::Action {
                    destructive: true,
                    ..
                }
            );

            // Row background + hover/selection highlight.
            let (row_bg, row_border, row_fg) = if selected && is_destructive {
                (
                    theme.tint_surface(theme.accent.alert, 0.36),
                    theme.focus_ring(theme.accent.alert),
                    theme.text.primary,
                )
            } else {
                theme.row_colors(selected, false)
            };

            if selected {
                dl.panel(
                    row,
                    row_bg,
                    row_border,
                    theme.radii.badge,
                    1.2,
                    if is_destructive { 0.14 } else { 0.16 },
                );
            } else if idx % 2 == 1 {
                dl.rounded(
                    row,
                    theme.dimmed(theme.surface.recessed, 0.34),
                    theme.radii.badge,
                );
            }

            // Emit full row hit first; ParamBar hit emitted after overrides within bar bounds.
            dl.push_hit_rect(row, HitTarget::ContextMenu(ContextMenuHit::Item(idx)));

            let inner = row.inset(6.0, 2.0);
            let keycap_w = 22.0;
            let keycap_h = 20.0_f32.min(inner.h);
            let keycap_rect = Rect::new(
                inner.x,
                inner.y + (inner.h - keycap_h) * 0.5,
                keycap_w,
                keycap_h,
            );
            if let Some(tag_char) = entry.tag {
                let tag_accent = match &entry.kind {
                    ContextMenuItemKindView::Action {
                        destructive: true, ..
                    } => theme.accent.alert,
                    ContextMenuItemKindView::ParamBar { automated, .. } => {
                        if *automated {
                            theme.accent.modulation
                        } else {
                            theme.accent.edit
                        }
                    }
                    ContextMenuItemKindView::SubMenu { .. } => theme.accent.focus,
                    ContextMenuItemKindView::Action { .. } => theme.accent.warning_key,
                };
                draw_keycap_tag(dl, keycap_rect, tag_char, tag_accent, selected, theme);
            }

            let content = Rect::new(
                keycap_rect.right() + 8.0,
                inner.y,
                (inner.right() - (keycap_rect.right() + 8.0)).max(24.0),
                inner.h,
            );

            match &entry.kind {
                ContextMenuItemKindView::Action { badge, destructive } => {
                    let right_w = if let Some(b) = badge.as_deref() {
                        (b.chars().count() as f32 * theme.char_width(pill_font) + 14.0)
                            .clamp(34.0, 88.0)
                    } else {
                        0.0
                    };
                    let label_w = if right_w > 0.0 {
                        (content.w - right_w - 6.0).max(24.0)
                    } else {
                        content.w
                    };
                    let max_lbl = (label_w / cw_small).floor().max(4.0) as usize;
                    let label_col = if *destructive {
                        theme.accent.alert
                    } else if selected {
                        row_fg
                    } else {
                        theme.text.primary
                    };
                    dl.text(
                        Rect::new(content.x, content.y, label_w, content.h),
                        trim_label(&entry.label, max_lbl),
                        theme.font.small,
                        selected || *destructive,
                        label_col,
                        TextAlign::Left,
                    );
                    if let Some(b) = badge.as_deref() {
                        let b_h = 17.0_f32.min(content.h);
                        let b_rect = Rect::new(
                            content.right() - right_w,
                            content.y + (content.h - b_h) * 0.5,
                            right_w,
                            b_h,
                        );
                        let b_accent = badge_accent_color(b, *destructive, theme);
                        let (bbg, bborder, bfg) = theme.pill_colors(b_accent, selected);
                        dl.panel(b_rect, bbg, bborder, theme.radii.badge, 0.8, 0.0);
                        dl.text(b_rect, b, pill_font, true, bfg, TextAlign::Center);
                    }
                }
                ContextMenuItemKindView::SubMenu { count } => {
                    let chev_w = 14.0;
                    let count_str = format!("{count}");
                    let count_w = (count_str.len() as f32 * theme.char_width(pill_font) + 12.0)
                        .clamp(22.0, 40.0);
                    let label_w = (content.w - chev_w - count_w - 10.0).max(24.0);
                    let max_lbl = (label_w / cw_small).floor().max(4.0) as usize;
                    dl.text(
                        Rect::new(content.x, content.y, label_w, content.h),
                        trim_label(&entry.label, max_lbl),
                        theme.font.small,
                        selected,
                        if selected { row_fg } else { theme.text.primary },
                        TextAlign::Left,
                    );
                    let count_h = 16.0_f32.min(content.h);
                    let count_rect = Rect::new(
                        content.right() - chev_w - count_w - 4.0,
                        content.y + (content.h - count_h) * 0.5,
                        count_w,
                        count_h,
                    );
                    let (cbg, cborder, cfg) = theme.pill_colors(theme.accent.focus, false);
                    dl.panel(count_rect, cbg, cborder, theme.radii.badge, 0.8, 0.0);
                    dl.text(
                        count_rect,
                        count_str,
                        pill_font,
                        true,
                        cfg,
                        TextAlign::Center,
                    );

                    let chev_rect =
                        Rect::new(content.right() - chev_w, content.y, chev_w, content.h);
                    dl.text(
                        chev_rect,
                        "›",
                        theme.font.body,
                        true,
                        theme.focus_ring(theme.accent.focus),
                        TextAlign::Center,
                    );
                }
                ContextMenuItemKindView::ParamBar {
                    norm,
                    value_label,
                    driver_badge,
                    automated,
                } => {
                    draw_param_bar_content(
                        dl,
                        content,
                        idx,
                        &entry.label,
                        *norm,
                        value_label,
                        driver_badge.as_deref(),
                        any_driver_badge,
                        *automated,
                        selected,
                        theme,
                    );
                }
            }
        }

        if overflows {
            draw_vertical_scrollbar(
                dl,
                list_rect,
                scroll_y,
                list_rect.h,
                content_h,
                accent,
                theme,
            );
        }
    });

    // 5. Compact footer hints strip.
    dl.fill(
        Rect::new(footer_outer.x, footer_outer.y, footer_outer.w, 1.0),
        theme.border.hairline,
    );
    let foot_in = footer_outer.inset(10.0, 0.0);
    let focused_is_param = view
        .entries
        .get(view.cursor)
        .is_some_and(|e| matches!(e.kind, ContextMenuItemKindView::ParamBar { .. }));
    let hint_text = if focused_is_param {
        "h/l scrub · H/L coarse · Alt fine · Enter exact · Bksp reset"
    } else if view.can_go_back {
        "j/k move · h back · Enter run · Esc/; close"
    } else {
        "j/k move · l/Enter open · key jump · Esc/; close"
    };
    let pos_w = if overflows { 48.0 } else { 0.0 };
    let hint_w = (foot_in.w - pos_w).max(40.0);
    let max_hint = (hint_w / theme.char_width(pill_font)).floor().max(8.0) as usize;
    dl.text(
        Rect::new(foot_in.x, foot_in.y + 1.0, hint_w, foot_in.h - 1.0),
        trim_label(hint_text, max_hint),
        pill_font,
        true,
        theme.text.secondary,
        TextAlign::Left,
    );
    if overflows {
        dl.text(
            Rect::new(
                foot_in.right() - pos_w,
                foot_in.y + 1.0,
                pos_w,
                foot_in.h - 1.0,
            ),
            format!("{}/{}", view.cursor + 1, view.entries.len()),
            pill_font,
            false,
            theme.text.muted,
            TextAlign::Right,
        );
    }
}

fn draw_keycap_tag(
    dl: &mut DisplayList,
    rect: Rect,
    ch: char,
    accent: Color,
    active: bool,
    theme: &Theme,
) {
    let (fill_top, fill_bot, border, bevel, text_col) = theme.keycap_colors(accent, active);
    dl.quad_full(
        rect,
        QuadStyle::gradient(fill_top, fill_bot)
            .with_radius(theme.radii.badge)
            .with_border(border, if active { 1.1 } else { 0.85 }),
    );
    dl.fill(
        Rect::new(
            rect.x + 2.0,
            rect.bottom() - 1.5,
            (rect.w - 4.0).max(0.0),
            1.0,
        ),
        bevel,
    );
    dl.text(
        rect,
        ch.to_string(),
        theme.font.small,
        true,
        text_col,
        TextAlign::Center,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_param_bar_content(
    dl: &mut DisplayList,
    area: Rect,
    index: usize,
    label: &str,
    norm: f32,
    value_label: &str,
    driver_badge: Option<&str>,
    reserve_driver_col: bool,
    automated: bool,
    selected: bool,
    theme: &Theme,
) {
    let pill_font = (theme.font.small - 0.5).max(9.0);
    let cw_small = theme.char_width(theme.font.small);
    let cw_pill = theme.char_width(pill_font);

    let driver_col_w = if reserve_driver_col {
        driver_badge
            .map(|d| (d.chars().count() as f32 * cw_pill + 12.0).clamp(38.0, 62.0))
            .unwrap_or(38.0)
    } else {
        0.0
    };
    let val_w = 68.0_f32.min((area.w * 0.24).max(52.0));
    let label_w = 112.0_f32.min((area.w * 0.30).max(76.0));
    let right_reserved = val_w
        + if driver_col_w > 0.0 {
            driver_col_w + 6.0
        } else {
            0.0
        };

    // Left parameter label.
    let max_lbl = (label_w / cw_small).floor().max(4.0) as usize;
    dl.text(
        Rect::new(area.x, area.y, label_w, area.h),
        trim_label(label, max_lbl),
        theme.font.small,
        selected,
        if selected {
            theme.text.primary
        } else {
            theme.text.secondary
        },
        TextAlign::Left,
    );

    // Center inline horizontal scrub bar (with co-emitted `ContextMenuHit::ParamBar(index)`).
    let bar_x = area.x + label_w + 6.0;
    let bar_w = (area.right() - right_reserved - 8.0 - bar_x).max(48.0);
    let bar_h = 14.0_f32.min(area.h - 4.0).max(8.0);
    let bar_y = area.y + (area.h - bar_h) * 0.5;
    let bar_rect = Rect::new(bar_x, bar_y, bar_w, bar_h);
    let bar_hit_rect = Rect::new(bar_x, area.y, bar_w, area.h);

    let bar_accent = if automated {
        theme.accent.modulation
    } else {
        theme.accent.edit
    };
    let track_border = if selected {
        theme.focus_ring(bar_accent)
    } else {
        theme.border.subtle
    };
    dl.panel(
        bar_rect,
        theme.surface.recessed,
        track_border,
        theme.radii.badge,
        if selected { 1.1 } else { 0.8 },
        0.0,
    );

    let clamped = if norm.is_finite() {
        norm.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let fill_inner = bar_rect.inset(1.5, 1.5);
    let fill_w = (fill_inner.w * clamped).max(0.0);
    if fill_w > 0.5 {
        dl.quad_full(
            Rect::new(fill_inner.x, fill_inner.y, fill_w, fill_inner.h),
            QuadStyle::gradient(bar_accent, theme.dimmed(bar_accent, 0.72))
                .with_radius((theme.radii.badge - 1.0).max(1.5))
                .with_emissive(if selected { 0.24 } else { 0.12 }),
        );
    }

    // Crisp thumb marker cap.
    let thumb_w = 2.5;
    let thumb_x = (fill_inner.x + fill_w - thumb_w * 0.5).clamp(
        fill_inner.x,
        (fill_inner.right() - thumb_w).max(fill_inner.x),
    );
    dl.rounded(
        Rect::new(
            thumb_x,
            bar_rect.y + 1.0,
            thumb_w,
            (bar_rect.h - 2.0).max(4.0),
        ),
        theme.text.primary,
        1.0,
    );

    dl.push_hit_rect(
        bar_hit_rect,
        HitTarget::ContextMenu(ContextMenuHit::ParamBar(index)),
    );

    // Right live value readout + optional driver pill.
    let val_x = area.right() - right_reserved;
    let max_val = (val_w / cw_small).floor().max(4.0) as usize;
    dl.text(
        Rect::new(val_x, area.y, val_w, area.h),
        trim_label(value_label, max_val),
        theme.font.small,
        true,
        if selected || automated {
            bar_accent
        } else {
            theme.text.primary
        },
        TextAlign::Right,
    );

    if let Some(driver) = driver_badge {
        let d_h = 16.0_f32.min(area.h);
        let d_rect = Rect::new(
            area.right() - driver_col_w,
            area.y + (area.h - d_h) * 0.5,
            driver_col_w,
            d_h,
        );
        let d_accent = if driver == "LIVE" {
            theme.accent.playhead
        } else {
            theme.accent.modulation
        };
        let (dbg, dborder, dfg) = theme.pill_colors(d_accent, true);
        dl.panel(d_rect, dbg, dborder, theme.radii.badge, 0.8, 0.08);
        let max_d = ((d_rect.w - 6.0) / cw_pill).floor().max(2.0) as usize;
        dl.text(
            d_rect,
            trim_label(driver, max_d),
            pill_font,
            true,
            dfg,
            TextAlign::Center,
        );
    }
}

fn badge_accent_color(badge: &str, destructive: bool, theme: &Theme) -> Color {
    if destructive {
        return theme.accent.alert;
    }
    match badge {
        "MUTED" | "BYP" => theme.badges.bypass,
        "SOLO" | "EDIT" | "PINNED" => theme.accent.edit,
        "ACTIVE" | "ON" | "WAV" | "KIT" => theme.accent.playhead,
        "CC" | "GROOVE" | "PROB" => theme.accent.modulation,
        _ => theme.accent.focus,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchored_rect_flips_cleanly_near_right_and_bottom_edges_and_stays_inside_viewport() {
        let vp = Rect::new(0.0, 0.0, 1280.0, 800.0);

        // Near top-left: places right and below cursor.
        let r_tl = compute_anchored_rect(vp, Some((100.0, 120.0)), 340.0, 260.0);
        assert!((r_tl.x - 108.0).abs() < 0.01);
        assert!((r_tl.y - 126.0).abs() < 0.01);

        // Near bottom-right: flips left and above cursor while staying inside safe inset.
        let r_br = compute_anchored_rect(vp, Some((1240.0, 760.0)), 340.0, 260.0);
        assert!(r_br.right() <= vp.right() - VIEWPORT_MARGIN + 0.01);
        assert!(r_br.bottom() <= vp.bottom() - VIEWPORT_MARGIN + 0.01);
        assert!(r_br.x < 1240.0 - 340.0);
        assert!(r_br.y < 760.0 - 260.0);

        // Keyboard anchor (`None`): centered-right cleanly inside viewport.
        let r_kb = compute_anchored_rect(vp, None, 340.0, 260.0);
        assert!(r_kb.x >= VIEWPORT_MARGIN);
        assert!(r_kb.y >= VIEWPORT_MARGIN);
        assert!(r_kb.right() <= vp.right() - VIEWPORT_MARGIN + 0.01);
        assert!(r_kb.bottom() <= vp.bottom() - VIEWPORT_MARGIN + 0.01);
    }
}
