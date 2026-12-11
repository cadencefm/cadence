//! Instrument `Panel` tab: scrollable horizontal module pill strip (`Quick` + zone modules),
//! optional multi-zone Kit Zone Bar + Zone Macro Card Grid, connected Macro Circuit with
//! border-pin jacks & cubic Bézier patch wires, and focused single-module Drill-In stage.
use super::bus::{draw_chain_inline_chips, draw_inline_effect_stage, draw_inline_modulator_stage};
use super::cards::{
    draw_focused_rack_module_stage, draw_kit_zone_macro_grid, draw_rack_quick_strip,
};
use super::module_tag_accent;
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{HitTarget, RackHit};
use crate::theme::{Color, Theme};
use crate::widgets::{pill_scroll_window, HStack, VStack};
use cadence_app::view::{
    ModuleVisualView, RackLensView, RackModulePillView, RackZoneView, UiModeKind, VoiceRackView,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_panel_tab(
    dl: &mut DisplayList,
    body: Rect,
    view: &RackLensView,
    rack: &VoiceRackView,
    rack_strip_scroll: usize,
    focused: bool,
    _mode: UiModeKind,
    theme: &Theme,
) {
    let mut stack = VStack::new(body, 0.0);
    let bar_h = theme.scale_px(26.0);
    let is_quick = matches!(rack.visual, ModuleVisualView::PinnedOverview { .. })
        || !rack.quick_cards.is_empty();

    // Multi-zone Kits (808/909/EDM): 1-click Zone selector bar + `Grid` toggle right inside Panel.
    if rack.zone_count > 1 && !rack.zones.is_empty() && stack.fits(112.0) {
        let zr = stack.take(bar_h);
        draw_kit_zone_bar(dl, zr, &rack.zones, rack.kit_grid, theme);
        stack.spacer(3.0);
    }

    if rack.kit_grid && rack.zone_count > 1 && !rack.zones.is_empty() {
        let stage = stack.take_remaining();
        draw_kit_zone_macro_grid(dl, stage, rack, theme);
        return;
    }

    if !rack.modules.is_empty() && stack.fits(84.0) {
        let pr = stack.take(bar_h);
        draw_module_pill_strip(dl, pr, view, &rack.modules, rack_strip_scroll, theme);
        stack.spacer(3.0);
    }

    let stage = stack.take_remaining();
    if let Some(fx_view) = view.focused_effect.as_deref() {
        draw_inline_effect_stage(dl, stage, view, fx_view, focused, _mode, theme);
    } else if let Some(mod_card) = view.focused_modulator.as_deref() {
        draw_inline_modulator_stage(dl, stage, view, mod_card, focused, theme);
    } else if is_quick {
        draw_rack_quick_strip(
            dl,
            stage,
            rack,
            &view.chain_effects,
            rack_strip_scroll,
            focused,
            theme,
        );
    } else {
        draw_focused_rack_module_stage(dl, stage, view, rack, focused, theme);
    }
}

fn draw_kit_zone_bar(
    dl: &mut DisplayList,
    row: Rect,
    zones: &[RackZoneView],
    kit_grid: bool,
    theme: &Theme,
) {
    if row.is_empty() || zones.is_empty() {
        return;
    }
    dl.with_clip(row, |dl| {
        let font = theme.font.caption;
        let cw = theme.char_width(font).max(1.0);
        let pill_h = (row.h - 6.0).clamp(17.0, 22.0);
        let pill_y = row.y + (row.h - pill_h) * 0.5;
        let gap = 5.0;

        // Leftmost `[Grid]` toggle pill to flip between Kit Zone Macro Grid and active Zone Circuit.
        let grid_lbl = if kit_grid {
            "◉ Kit Grid"
        } else {
            "⊞ Kit Grid"
        };
        let grid_w = (grid_lbl.chars().count() as f32 * cw + theme.scale_px(14.0))
            .clamp(theme.scale_px(68.0), theme.scale_px(110.0));
        let grid_rect = Rect::new(row.x, pill_y, grid_w.min(row.w), pill_h);
        if kit_grid {
            let (bg, border, fg) = theme.pill_colors(theme.accent.focus, true);
            dl.panel(
                grid_rect,
                bg,
                border,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.active,
            );
            dl.text(grid_rect, grid_lbl, font, true, fg, TextAlign::Center);
        } else {
            dl.panel(
                grid_rect,
                theme.surface.recessed,
                theme.border.hairline,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(
                grid_rect,
                grid_lbl,
                font,
                false,
                theme.text.secondary,
                TextAlign::Center,
            );
        }
        dl.push_hit_rect(grid_rect, HitTarget::Rack(RackHit::ToggleKitGrid));

        let pills_x = grid_rect.right() + gap + 2.0;
        let pills_w = (row.right() - pills_x).max(0.0);
        if pills_w < 48.0 {
            return;
        }
        let widths: Vec<f32> = zones
            .iter()
            .map(|z| {
                let lbl = format!("{} {}", z.note_range, z.name);
                (lbl.chars().count() as f32 * cw + 14.0).clamp(52.0, 148.0)
            })
            .collect();
        let active_idx = zones.iter().position(|z| z.selected).unwrap_or(0);
        let (start, end) = pill_scroll_window(&widths, active_idx, pills_w, gap);
        let right_limit = if end < zones.len() {
            row.right() - 16.0
        } else {
            row.right()
        };
        let mut strip = HStack::new(
            Rect::new(pills_x, pill_y, (right_limit - pills_x).max(0.0), pill_h),
            gap,
        );
        if start > 0 {
            let r = strip.take_full(12.0);
            dl.push_hit_rect(r, HitTarget::Rack(RackHit::ZonePill(start - 1)));
            dl.text(r, "◀", font, true, theme.text.muted, TextAlign::Center);
        }
        for idx in start..end {
            let z = &zones[idx];
            let pw = widths[idx].min(strip.remaining());
            if pw < 36.0 {
                break;
            }
            let pr = strip.take_full(pw);
            let accent = super::zones::zone_source_accent(z, theme);
            if z.selected && !kit_grid {
                let (bg, border, fg) = theme.pill_colors(accent, true);
                dl.panel(
                    pr,
                    bg,
                    border,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.active,
                );
                let max_c = ((pr.w - 8.0) / cw).floor().max(3.0) as usize;
                dl.text(
                    pr.inset(4.0, 0.0),
                    trim_label(&format!("{} {}", z.note_range, z.name), max_c),
                    font,
                    true,
                    fg,
                    TextAlign::Center,
                );
            } else {
                dl.panel(
                    pr,
                    theme.surface.elevated,
                    theme.border.hairline,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.rounded(
                    Rect::new(pr.x + 1.0, pr.y + 3.0, 2.0, (pr.h - 6.0).max(4.0)),
                    theme.dimmed(accent, theme.opacity.prominent),
                    1.0,
                );
                let max_c = ((pr.w - 10.0) / cw).floor().max(3.0) as usize;
                dl.text(
                    pr.inset(5.0, 0.0),
                    trim_label(&format!("{} {}", z.note_range, z.name), max_c),
                    font,
                    z.selected,
                    if z.selected {
                        theme.text.primary
                    } else {
                        theme.text.secondary
                    },
                    TextAlign::Center,
                );
            }
            dl.push_hit_rect(pr, HitTarget::Rack(RackHit::ZonePill(idx)));
        }
        if end < zones.len() {
            let r = Rect::new(row.right() - 14.0, pill_y, 14.0, pill_h);
            dl.push_hit_rect(r, HitTarget::Rack(RackHit::ZonePill(end)));
            dl.text(r, "▶", font, true, theme.text.muted, TextAlign::Center);
        }
    });
}

fn draw_module_pill_strip(
    dl: &mut DisplayList,
    row: Rect,
    view: &RackLensView,
    pills: &[RackModulePillView],
    rack_strip_scroll: usize,
    theme: &Theme,
) {
    if row.is_empty() || pills.is_empty() {
        return;
    }
    let chain_focused = view.focused_effect.is_some() || view.focused_modulator.is_some();
    dl.with_clip(row, |dl| {
        let font = theme.font.small;
        let tag_font = theme.font.caption;
        let cw = theme.char_width(font);
        let tcw = theme.char_width(tag_font);
        let gap = theme.scale_px(5.0).max(4.0);
        let pill_h = (row.h - theme.scale_px(6.0)).clamp(17.0, 24.0);
        let pill_y = row.y + (row.h - pill_h) * 0.5;

        // Reserve compact right-hand tail for inline rack Modulator & Stereo FX chips when room permits.
        let tail_reserve = if row.w >= theme.scale_px(460.0) {
            let mod_count = view.chain_modulators.len();
            let fx_count = view.chain_effects.len();
            let est = theme.scale_px(148.0) + (mod_count + fx_count) as f32 * theme.scale_px(76.0);
            est.min(row.w * 0.42)
        } else {
            0.0
        };
        let voice_avail_w = (row.w - tail_reserve).max(theme.scale_px(180.0));

        let widths: Vec<f32> = pills
            .iter()
            .map(|p| {
                let tag_w = p.tag.chars().count() as f32 * tcw + theme.scale_px(8.0);
                let lbl_w = p.label.chars().count() as f32 * cw;
                (tag_w + lbl_w + theme.scale_px(18.0))
                    .clamp(theme.scale_px(56.0), theme.scale_px(176.0))
            })
            .collect();
        let active_idx = if rack_strip_scroll > 0 {
            rack_strip_scroll.min(pills.len().saturating_sub(1))
        } else {
            pills.iter().position(|p| p.active).unwrap_or(0)
        };
        let (start, end) = pill_scroll_window(&widths, active_idx, voice_avail_w, gap);

        let voice_right = row.x + voice_avail_w;
        let right_limit = if end < pills.len() {
            voice_right - theme.scale_px(18.0)
        } else {
            voice_right
        };
        let mut strip = HStack::new(
            Rect::new(row.x, pill_y, (right_limit - row.x).max(0.0), pill_h),
            gap,
        );
        if start > 0 {
            let r = strip.take_full(14.0);
            dl.push_hit_rect(
                r,
                HitTarget::Rack(RackHit::ScrollQuickStrip {
                    target_first: start - 1,
                }),
            );
            dl.text(r, "◀", tag_font, true, theme.text.muted, TextAlign::Center);
            strip.spacer((2.0 - gap).max(0.0));
        }

        for idx in start..end {
            let p = &pills[idx];
            let is_active = p.active && !chain_focused;
            let accent = if p.bypassed {
                theme.badges.bypass
            } else {
                pill_accent(p, theme)
            };
            let pw = widths[idx].min(strip.remaining());
            if pw < 32.0 {
                break;
            }
            let pr = strip.take_full(pw);
            if is_active {
                let (bg, border, _) = theme.pill_colors(accent, true);
                dl.panel(
                    pr,
                    bg,
                    border,
                    theme.radii.badge,
                    theme.stroke.focus,
                    if p.bypassed {
                        theme.glow.none
                    } else {
                        theme.glow.active
                    },
                );
            } else {
                dl.panel(
                    pr,
                    theme.surface.elevated,
                    theme.border.hairline,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.none,
                );
                dl.rounded(
                    Rect::new(pr.x + 1.0, pr.y + 3.0, 2.5, (pr.h - 6.0).max(4.0)),
                    theme.dimmed(
                        accent,
                        if p.bypassed {
                            theme.opacity.ghost
                        } else {
                            theme.opacity.prominent
                        },
                    ),
                    1.0,
                );
            }

            let tag_text = if p.bypassed { "BYP" } else { p.tag };
            let tag_w = (tag_text.chars().count() as f32 * tcw + 6.0).min(pw * 0.42);
            let tag_rect = Rect::new(pr.x + 6.0, pr.y + 3.0, tag_w, (pr.h - 6.0).max(10.0));
            let (tag_bg, _, tag_fg) = theme.pill_colors(accent, is_active);
            if is_active {
                dl.rounded(tag_rect, tag_bg, theme.radii.badge);
            }
            dl.text(
                tag_rect,
                tag_text,
                tag_font,
                true,
                if p.bypassed { theme.text.muted } else { tag_fg },
                TextAlign::Center,
            );

            let lbl_x = tag_rect.right() + 5.0;
            let reserve = if matches!(
                p.kind,
                Some(cadence_app::view::ModuleKindTag::Lfo | cadence_app::view::ModuleKindTag::Env)
            ) {
                crate::widgets::primitives::modulation_jack(dl, pr, theme)
            } else {
                0.0
            };
            let lbl_w = (pr.right() - lbl_x - 5.0 - reserve).max(0.0);
            if lbl_w >= 14.0 {
                let max_c = (lbl_w / cw).floor().max(1.0) as usize;
                dl.text(
                    Rect::new(lbl_x, pr.y, lbl_w, pr.h),
                    trim_label(&p.label, max_c),
                    font,
                    is_active && !p.bypassed,
                    if p.bypassed {
                        theme.text.muted
                    } else if is_active {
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
            let r = Rect::new(voice_right - 14.0, pill_y, 14.0, pill_h);
            dl.push_hit_rect(
                r,
                HitTarget::Rack(RackHit::ScrollQuickStrip { target_first: end }),
            );
            dl.text(r, "▶", tag_font, true, theme.text.muted, TextAlign::Center);
        }

        // Inline stereo chain tail (`[LFO/ENV]` `[+ Mod]` | `[FX1..]` `[+ FX]`) unified with Bus/Master.
        let tail_start_x = if end < pills.len() {
            voice_right + gap
        } else {
            strip.cursor_x()
        };
        let tail_w = (row.right() - tail_start_x).max(0.0);
        if tail_w >= theme.scale_px(96.0) {
            let mut tail_strip = HStack::new(Rect::new(tail_start_x, pill_y, tail_w, pill_h), gap);
            let div = tail_strip.take_full(theme.scale_px(6.0));
            dl.fill(
                Rect::new(
                    div.x + div.w * 0.5 - 0.5,
                    div.y + theme.scale_px(3.0),
                    1.0,
                    (div.h - theme.scale_px(6.0)).max(6.0),
                ),
                theme.border.hairline,
            );
            draw_chain_inline_chips(dl, &mut tail_strip, view, theme);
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
