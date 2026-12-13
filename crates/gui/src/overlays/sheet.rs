//! Geometry shared by studio overlays. The same row bounds feed paint and hits.
use super::draw_vertical_scrollbar;
use crate::display::{
    centered_window_start, count_wrapped_mono_lines, trim_label, trim_path_tail, DisplayList,
    QuadStyle, Rect, TextAlign,
};
use crate::hit::{HitTarget, OverlayHit};
use crate::theme::{Color, Theme};
use crate::widgets::layout_stack::{
    layout_grouped_rows_custom_with_scroll, CardShell, GroupedListItem,
};
use cadence_app::BrowserAction;

pub(super) struct OverlaySheet {
    pub body: Rect,
}

impl OverlaySheet {
    fn shell(theme: &Theme) -> CardShell {
        CardShell::stage_glass(theme.radii.panel, 1.5, 1.5).with_border(theme.border.subtle)
    }

    fn split_frame(frame: Rect, theme: &Theme) -> (Rect, Self) {
        let (header, body) = frame.split_top(theme.space.row_h + theme.space.xs);
        (
            header,
            Self {
                body: body.inset(theme.space.md, theme.space.sm),
            },
        )
    }

    pub(super) fn measure(rect: Rect, theme: &Theme) -> Self {
        let shell = Self::shell(theme);
        Self::split_frame(rect.inset(shell.pad_x, shell.pad_y), theme).1
    }

    pub fn open(
        dl: &mut DisplayList,
        rect: Rect,
        title: &str,
        accent: Color,
        theme: &Theme,
    ) -> Self {
        let frame = Self::shell(theme).draw_sheet(dl, rect, theme);
        dl.push_hit_rect(rect, HitTarget::Overlay(OverlayHit::Card));
        let (header, sheet) = Self::split_frame(frame, theme);
        dl.quad_full(
            header,
            QuadStyle::gradient(
                theme.translucent_tint(accent, 0.72),
                theme.translucent_tint(accent, 0.18),
            )
            .with_radius(theme.radii.panel),
        );
        dl.fill(
            Rect::new(
                header.x,
                header.bottom() - theme.stroke.hairline,
                header.w,
                theme.stroke.hairline,
            ),
            theme.border.hairline,
        );
        let (caption, close) = header
            .inset(theme.space.sm, 0.0)
            .split_right(theme.space.row_h);
        let font = theme.font.body;
        dl.text(
            caption,
            trim_label(title, theme.fit_chars(caption.w, font)),
            font,
            true,
            theme.text.primary,
            TextAlign::Left,
        );
        dl.text(
            close,
            "×",
            theme.font.title,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(close, HitTarget::Overlay(OverlayHit::Backdrop));
        sheet
    }

    /// Give the inspector its desired width while leaving at least half of a
    /// narrow sheet available for selection and scrolling.
    pub fn split(body: Rect, ratio: f32, min_w: f32, max_w: f32, theme: &Theme) -> (Rect, Rect) {
        let desired = (body.w * ratio).clamp(theme.scale_px(min_w), theme.scale_px(max_w));
        let (list, inspector) = body.split_right(desired.min(body.w * 0.50));
        let (list, _) = list.split_right(theme.space.sm);
        (list, inspector)
    }
}

pub(super) struct SheetRows {
    pub first: usize,
    pub visible: usize,
    pub row_w: f32,
    pub row_h: f32,
    area: Rect,
    total: usize,
}

impl SheetRows {
    pub fn new(
        area: Rect,
        total: usize,
        selected: usize,
        offset: Option<usize>,
        row_h: f32,
        theme: &Theme,
    ) -> Self {
        let visible = (area.h / row_h).floor().max(1.0) as usize;
        let first = offset.map_or_else(
            || centered_window_start(selected, total, visible),
            |n| n.min(total.saturating_sub(visible)),
        );
        let gutter = if total > visible { theme.space.sm } else { 0.0 };
        Self {
            first,
            visible,
            row_w: (area.w - gutter).max(0.0),
            row_h,
            area,
            total,
        }
    }

    pub fn row(&self, idx: usize) -> Rect {
        Rect::new(
            self.area.x,
            self.area.y + (idx - self.first) as f32 * self.row_h,
            self.row_w,
            (self.row_h - 2.0).max(0.0),
        )
    }

    pub fn draw_scrollbar(&self, dl: &mut DisplayList, theme: &Theme) {
        if self.total > self.visible {
            draw_vertical_scrollbar(
                dl,
                self.area,
                self.first as f32,
                self.visible as f32,
                self.total as f32,
                theme.accent.focus,
                theme,
            );
        }
    }
}

/// Keep the active tab in view and let either edge indicator select the
/// adjacent hidden tab rather than dropping the tail of a narrow strip.
pub(super) fn draw_tabs(
    dl: &mut DisplayList,
    area: Rect,
    tabs: &[(&str, bool)],
    filtering: bool,
    theme: &Theme,
) {
    if tabs.is_empty() || area.is_empty() {
        return;
    }
    let gap = theme.space.xs;
    let font = theme.font.small;
    let step = theme.space.pill_h;
    let pad = theme.space.md;
    let widths: Vec<_> = tabs
        .iter()
        .map(|(label, _)| label.chars().count() as f32 * theme.char_width(font) + pad)
        .collect();
    let full = widths.iter().sum::<f32>() + gap * (widths.len() - 1) as f32;
    let paged = full > area.w;
    let edge = if paged { step.min(area.w / 4.0) } else { 0.0 };
    let budget = (area.w - edge * 2.0).max(0.0);
    let mut start = tabs.iter().position(|(_, active)| *active).unwrap_or(0);
    let mut used = widths[start];
    while start > 0 && used + gap + widths[start - 1] <= budget {
        start -= 1;
        used += widths[start] + gap;
    }
    let h = step.min(area.h);
    let y = area.y + (area.h - h) * 0.5;
    let mut x = area.x + edge;
    let mut end = start;
    for (idx, &(label, on)) in tabs.iter().enumerate().skip(start) {
        let w = widths[idx].min(budget);
        if x + w > area.right() - edge + 0.01 {
            break;
        }
        let pill = Rect::new(x, y, w, h);
        let active = on && !filtering;
        let (bg, border, fg) = if active {
            theme.pill_colors(theme.accent.focus, true)
        } else {
            (
                theme.surface.recessed,
                theme.border.hairline,
                theme.text.secondary,
            )
        };
        dl.panel(
            pill,
            bg,
            border,
            theme.radii.badge,
            if active {
                theme.stroke.focus
            } else {
                theme.stroke.hairline
            },
            if active {
                theme.glow.active
            } else {
                theme.glow.none
            },
        );
        dl.text(
            pill,
            trim_label(label, theme.fit_chars(w - gap, font)),
            font,
            active,
            fg,
            TextAlign::Center,
        );
        dl.push_hit_rect(pill, HitTarget::Overlay(OverlayHit::Tab(idx)));
        x += w + gap;
        end = idx + 1;
    }
    for (left, idx, arrow) in [
        (area.x, start.checked_sub(1), "◀"),
        (area.right() - edge, (end < tabs.len()).then_some(end), "▶"),
    ] {
        if let Some(idx) = idx {
            let r = Rect::new(left, y, edge, h);
            dl.text(
                r,
                arrow,
                theme.font.caption,
                true,
                theme.accent.focus,
                TextAlign::Center,
            );
            dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::Tab(idx)));
        }
    }
}

/// Returns free space to the left of the action group for dynamic status.
pub(super) fn draw_browser_actions(
    dl: &mut DisplayList,
    area: Rect,
    actions: &[BrowserAction],
    theme: &Theme,
) -> Rect {
    let mut available = area;
    let font = theme.font.small;
    let max_w = area.w / actions.len().max(1) as f32 - theme.space.xs;
    for &action in actions.iter().rev() {
        let label = action.label();
        let w = (label.chars().count() as f32 * theme.char_width(font) + theme.space.lg)
            .max(theme.scale_px(62.0))
            .min(max_w.max(0.0));
        let (rest, slot) = available.split_right(w);
        available = rest.split_right(theme.space.xs).0;
        let r = slot.inset(0.0, ((slot.h - theme.space.pill_h) * 0.5).max(0.0));
        let active = action == BrowserAction::Load;
        let (bg, border, fg) = theme.pill_colors(theme.accent.focus, active);
        dl.panel(
            r,
            bg,
            border,
            theme.radii.badge,
            theme.stroke.hairline,
            if active {
                theme.glow.active
            } else {
                theme.glow.none
            },
        );
        dl.text(
            r,
            trim_label(label, theme.fit_chars(r.w, font)),
            font,
            true,
            fg,
            TextAlign::Center,
        );
        dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::BrowserAction(action)));
    }
    available
}

pub(super) struct PropertyRow<'a> {
    pub group: &'static str,
    pub label: &'a str,
    pub value: &'a str,
    pub detail: &'a str,
    pub path: bool,
    pub selected: bool,
}

pub(super) fn draw_property_rows(
    dl: &mut DisplayList,
    body: Rect,
    rows: &[PropertyRow<'_>],
    scroll: Option<usize>,
    editing: bool,
    theme: &Theme,
) {
    let space = theme.space;
    let usable = (body.w - space.sm * 3.0).max(0.);
    let value_w = (usable * 0.40).min(theme.scale_px(260.));
    let detail_w = (usable - value_w - space.sm).max(0.);
    let detail_chars = theme.fit_chars(detail_w, theme.font.caption).max(1);
    let detail_lines = rows
        .iter()
        .map(|r| count_wrapped_mono_lines(r.detail, detail_chars, 3))
        .max()
        .unwrap_or(1)
        .max(1);
    let label_h = theme.line_height(theme.font.body);
    let line_h = theme.line_height(theme.font.caption);
    let row_h = label_h + line_h * detail_lines as f32 + space.sm;
    let layout = layout_grouped_rows_custom_with_scroll(
        rows,
        0.,
        body.h,
        space.pill_h,
        0.,
        row_h,
        space.xs,
        space.gap,
        scroll,
        |r| r.group,
        |r| r.selected,
    );
    let row_w = body.w
        - if layout.content_h > body.h {
            space.sm
        } else {
            0.
        };
    dl.with_clip(body, |dl| {
        for (top, height, item) in layout.items {
            let r = Rect::new(body.x, body.y + top - layout.scroll_y, row_w, height);
            if r.bottom() <= body.y || r.y >= body.bottom() {
                continue;
            }
            // Omit a partial final row or orphan group label instead of drawing
            // a clipped description directly against the fixed status footer.
            let needed = match item {
                GroupedListItem::Header(_) => height + row_h,
                GroupedListItem::Row(..) => height,
            };
            if needed <= body.h && (r.y < body.y - 0.01 || r.y + needed > body.bottom() + 0.01) {
                continue;
            }
            match item {
                GroupedListItem::Header(title) => dl.text(
                    r,
                    title,
                    theme.font.caption,
                    true,
                    theme.accent.routing,
                    TextAlign::Left,
                ),
                GroupedListItem::Row(index, row) => {
                    let active = editing && row.selected;
                    let (bg, border, fg) = theme.row_colors(row.selected, active);
                    dl.push_hit_rect(r, HitTarget::Overlay(OverlayHit::Row(index)));
                    dl.panel(
                        r,
                        bg,
                        border,
                        theme.radii.badge,
                        if row.selected {
                            theme.stroke.focus
                        } else {
                            theme.stroke.hairline
                        },
                        if active {
                            theme.glow.active
                        } else {
                            theme.glow.none
                        },
                    );
                    let (left, right) = r.inset(space.sm, space.xs).split_right(value_w);
                    let (label, detail) = left.split_right(space.sm).0.split_top(label_h);
                    dl.text(
                        label,
                        trim_label(row.label, theme.fit_chars(label.w, theme.font.body)),
                        theme.font.body,
                        row.selected,
                        fg,
                        TextAlign::Left,
                    );
                    dl.text(
                        detail,
                        row.detail,
                        theme.font.caption,
                        false,
                        theme.text.secondary,
                        TextAlign::Left,
                    );
                    let pill = right.inset(0., ((right.h - space.row_h) * 0.5).max(0.));
                    let accent = if active {
                        theme.accent.edit
                    } else {
                        theme.accent.focus
                    };
                    let (bg, border, ink) = if row.selected {
                        theme.pill_colors(accent, true)
                    } else {
                        (
                            theme.surface.elevated,
                            theme.border.hairline,
                            theme.text.primary,
                        )
                    };
                    dl.panel(
                        pill,
                        bg,
                        border,
                        theme.radii.badge,
                        theme.stroke.hairline,
                        theme.glow.none,
                    );
                    let text = pill.inset(space.xs, 0.);
                    let limit = theme.fit_chars(text.w, theme.font.small);
                    let value = if row.path {
                        trim_path_tail(row.value, limit)
                    } else {
                        trim_label(row.value, limit)
                    };
                    dl.text(text, value, theme.font.small, true, ink, TextAlign::Center);
                }
            }
        }
        if layout.content_h > body.h {
            draw_vertical_scrollbar(
                dl,
                body,
                layout.scroll_y,
                body.h,
                layout.content_h,
                theme.accent.focus,
                theme,
            );
        }
    });
}

pub(super) fn draw_entry(
    dl: &mut DisplayList,
    area: Rect,
    prompt: &str,
    buffer: &str,
    theme: &Theme,
) {
    let r = area.inset(0., theme.space.xs);
    dl.panel(
        r,
        theme.surface.recessed,
        theme.focus_ring(theme.accent.edit),
        theme.radii.badge,
        theme.stroke.focus,
        theme.glow.active,
    );
    let inner = r.inset(theme.space.sm, 0.);
    let max = theme
        .fit_chars(inner.w, theme.font.small)
        .saturating_sub(prompt.chars().count() + 3);
    dl.text(
        inner,
        format!("{prompt}  {}▏", trim_path_tail(buffer, max)),
        theme.font.small,
        true,
        theme.text.primary,
        TextAlign::Left,
    );
}

pub(super) fn footer_hints_height(hints: &[(String, String)], theme: &Theme) -> f32 {
    if hints.is_empty() {
        0.0
    } else {
        theme.line_height(theme.font.caption) + theme.space.xs
    }
}

pub(super) fn draw_footer_hints(
    dl: &mut DisplayList,
    area: Rect,
    hints: &[(String, String)],
    theme: &Theme,
) {
    if hints.is_empty() || area.w < theme.scale_px(24.0) || area.h <= 1.0 {
        return;
    }
    let text = hints
        .iter()
        .map(|(k, desc)| format!("{k} {desc}"))
        .collect::<Vec<_>>()
        .join("  ·  ");
    dl.text(
        area,
        trim_label(&text, theme.fit_chars(area.w, theme.font.caption)),
        theme.font.caption,
        false,
        theme.text.muted,
        TextAlign::Left,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::FontTokens;

    #[test]
    fn narrow_category_strip_keeps_current_tab_and_both_neighbor_actions_visible() {
        let mut dl = DisplayList::new(600., 300., 2.);
        let tabs = [
            ("Instruments", false),
            ("Effects", true),
            ("Envelopes", false),
        ];
        for scale in [0.85, 1., 1.5] {
            dl.reset(600., 300., 2.);
            let theme = Theme::studio_light().with_font_tokens(FontTokens::from_metrics(
                crate::font::global_slug_atlas().metrics(false),
                scale,
            ));
            let strip = Rect::new(20., 20., theme.scale_px(120.), theme.space.row_h);
            draw_tabs(&mut dl, strip, &tabs, false, &theme);
            for (label, idx) in [("◀", 0), ("Effects", 1), ("▶", 2)] {
                let run = dl
                    .text_runs()
                    .find(|run| run.text == label)
                    .expect("visible tab or neighbor");
                let [x, y] = run.rect.center();
                assert_eq!(
                    dl.hit_test(x, y).unwrap().target,
                    HitTarget::Overlay(OverlayHit::Tab(idx))
                );
                assert!(run.rect.x >= strip.x && run.rect.right() <= strip.right());
            }
        }
    }
}
