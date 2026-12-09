//! Instrument `Panel` tab: scrollable horizontal module pill strip (`Quick` + zone modules),
//! Ableton/Polymer-style side-by-side Quick Strip module cards, and focused single-module
//! primary 2D visualizer + labeled bottom semantic pods + right-side `PATCH SENDS & ROUTING` pod.
use super::cards::{draw_focused_rack_module_stage, draw_rack_quick_strip};
use super::module_tag_accent;
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, RackHit};
use crate::theme::{Color, Theme};
use crate::widgets::{pill_scroll_window, HStack, VStack};
use cadence_app::view::{
    InstrumentDeckView, ModuleVisualView, RackDeckView, RackModulePillView, UiModeKind,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_panel_tab(
    dl: &mut DisplayList,
    body: Rect,
    view: &InstrumentDeckView,
    rack: &RackDeckView,
    rack_strip_scroll: usize,
    focused: bool,
    _mode: UiModeKind,
    theme: &Theme,
) {
    let mut stack = VStack::new(body, 0.0);
    let mod_row_h = theme.scale_px(26.0).clamp(22.0, 32.0);
    let is_quick = matches!(rack.visual, ModuleVisualView::PinnedOverview { .. })
        || !rack.quick_cards.is_empty();
    let pill_scroll = if is_quick { 0 } else { rack_strip_scroll };
    if !rack.modules.is_empty() && stack.fits(84.0) {
        let pr = stack.take(mod_row_h);
        draw_module_pill_strip(dl, pr, &rack.modules, pill_scroll, theme);
        stack.spacer(3.0);
    }

    let stage = stack.take_remaining();
    if is_quick {
        draw_rack_quick_strip(dl, stage, rack, rack_strip_scroll, focused, theme);
    } else {
        draw_focused_rack_module_stage(dl, stage, view, rack, focused, theme);
    }
}

fn draw_module_pill_strip(
    dl: &mut DisplayList,
    row: Rect,
    pills: &[RackModulePillView],
    rack_strip_scroll: usize,
    theme: &Theme,
) {
    if row.is_empty() || pills.is_empty() {
        return;
    }
    dl.with_clip(row, |dl| {
        let font = theme.font.small;
        let tag_font = theme.font.small - 2.0;
        let cw = theme.char_width(font);
        let tcw = theme.char_width(tag_font);
        let gap = 5.0;
        let pill_h = (row.h - 6.0).clamp(17.0, 22.0);
        let pill_y = row.y + 2.0;

        let widths: Vec<f32> = pills
            .iter()
            .map(|p| {
                let tag_w = p.tag.chars().count() as f32 * tcw + 8.0;
                let lbl_w = p.label.chars().count() as f32 * cw;
                (tag_w + lbl_w + 18.0).clamp(58.0, 180.0)
            })
            .collect();
        let active_idx = if rack_strip_scroll > 0 {
            rack_strip_scroll.min(pills.len().saturating_sub(1))
        } else {
            pills.iter().position(|p| p.active).unwrap_or(0)
        };
        let (start, end) = pill_scroll_window(&widths, active_idx, row.w, gap);

        let right_limit = if end < pills.len() {
            row.right() - 18.0
        } else {
            row.right()
        };
        let mut strip = HStack::new(
            Rect::new(row.x, pill_y, (right_limit - row.x).max(0.0), pill_h),
            gap,
        );
        if start > 0 {
            let r = strip.take_full(14.0);
            dl.text(r, "◀", tag_font, true, theme.text.muted, TextAlign::Center);
            strip.spacer((2.0 - gap).max(0.0));
        }

        for idx in start..end {
            let p = &pills[idx];
            let accent = pill_accent(p, theme);
            let pw = widths[idx].min(strip.remaining());
            if pw < 32.0 {
                break;
            }
            let pr = strip.take_full(pw);
            if p.active {
                let (bg, border, _) = theme.pill_colors(accent, true);
                dl.panel(pr, bg, border, theme.radii.badge, 1.3, 0.18);
            } else {
                dl.panel(
                    pr,
                    theme.surface.recessed,
                    theme.dimmed(accent, 0.34),
                    theme.radii.badge,
                    1.0,
                    0.0,
                );
                dl.rounded(
                    Rect::new(pr.x + 1.0, pr.y + 3.0, 2.5, (pr.h - 6.0).max(4.0)),
                    theme.dimmed(accent, 0.78),
                    1.0,
                );
            }

            let tag_w = (p.tag.chars().count() as f32 * tcw + 6.0).min(pw * 0.42);
            let tag_rect = Rect::new(pr.x + 6.0, pr.y + 3.0, tag_w, (pr.h - 6.0).max(10.0));
            let (tag_bg, _, tag_fg) = theme.pill_colors(accent, p.active);
            dl.rounded(
                tag_rect,
                if p.active {
                    theme.translucent_tint(accent, 0.95)
                } else {
                    tag_bg
                },
                theme.radii.badge,
            );
            dl.text(
                tag_rect,
                p.tag,
                tag_font,
                true,
                if p.active {
                    theme.focus_ring(accent)
                } else {
                    tag_fg
                },
                TextAlign::Center,
            );

            let lbl_x = tag_rect.right() + 5.0;
            let lbl_w = (pr.right() - lbl_x - 5.0).max(0.0);
            if lbl_w >= 14.0 {
                let max_c = (lbl_w / cw).floor().max(1.0) as usize;
                dl.text(
                    Rect::new(lbl_x, pr.y, lbl_w, pr.h),
                    trim_label(&p.label, max_c),
                    font,
                    p.active,
                    if p.active {
                        theme.text.primary
                    } else {
                        theme.text.secondary
                    },
                    TextAlign::Left,
                );
            }

            dl.push_hit_rect(pr, HitTarget::Rack(RackHit::ModulePill(idx)));
        }

        if end < pills.len() {
            let r = Rect::new(row.right() - 14.0, pill_y, 14.0, pill_h);
            dl.text(r, "▶", tag_font, true, theme.text.muted, TextAlign::Center);
        }
    });
}

fn pill_accent(pill: &RackModulePillView, theme: &Theme) -> Color {
    match pill.kind {
        Some(tag) => module_tag_accent(tag, theme),
        None if pill.module_id.is_none() => theme.accent.warning_key,
        None => match pill.column {
            0 => theme.accent.routing,
            1 => theme.accent.modulation,
            2 => theme.accent.warning_key,
            _ => theme.accent.focus,
        },
    }
}
