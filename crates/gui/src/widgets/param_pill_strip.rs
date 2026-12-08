//! Shared compact horizontal Live Parameter Pill Strip composed across Rack (`Panel`, `Zones`)
//! and Insert Effect decks.
//!
//! Replaces sprawling multi-row bottom parameter tables with a single scrollable top row of
//! tactile capsule parameter pills featuring recessed `0%` slider tracks, bipolar center-outward
//! fills, discrete `STEP` badges, live modulation driver pills (`LIVE`, `M1`, `§Sec`), `✶` Quick
//! Pin badges, disabled frame-slider states (`total_frames == 0`), and `ControlHitDomain` hits.

use crate::decks::object::ControlHitDomain;
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::theme::{Color, Theme};
use crate::widgets::layout_stack::HStack;
use crate::widgets::primitives::{draw_norm_gauge, NormGaugeSpec};
use cadence_app::view::{ControlView, UiModeKind};

/// Scaled height of a Live Parameter Pill Strip row for `theme`.
#[inline]
pub fn param_pill_strip_height(theme: &Theme) -> f32 {
    theme.scale_px(38.0).clamp(32.0, 48.0)
}

/// Window horizontally around `active_idx` when total pill width exceeds `row_w`.
pub fn pill_scroll_window(
    widths: &[f32],
    active_idx: usize,
    row_w: f32,
    gap: f32,
) -> (usize, usize) {
    if widths.is_empty() {
        return (0, 0);
    }
    let active = active_idx.min(widths.len() - 1);
    let total_w: f32 = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    if total_w <= row_w {
        return (0, widths.len());
    }
    let reserve = 34.0;
    let avail = (row_w - reserve).max(64.0);
    let mut start = active;
    let mut end = active + 1;
    let mut used = widths[active];
    loop {
        let mut grew = false;
        if end < widths.len() && used + gap + widths[end] <= avail {
            used += gap + widths[end];
            end += 1;
            grew = true;
        }
        if start > 0 && used + gap + widths[start - 1] <= avail {
            start -= 1;
            used += gap + widths[start];
            grew = true;
        }
        if !grew {
            break;
        }
    }
    (start, end)
}

/// Draw the compact horizontal Live Parameter Pill Strip for `controls`.
#[allow(clippy::too_many_arguments)]
pub fn draw_param_pill_strip(
    dl: &mut DisplayList,
    row: Rect,
    controls: &[ControlView],
    cursor: usize,
    domain: ControlHitDomain,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    if row.is_empty() || controls.is_empty() {
        return;
    }
    dl.with_clip(row, |dl| {
        let s = theme.ui_scale().clamp(0.85, 1.50);
        let font = theme.font.small;
        let badge_font = (theme.font.small - 2.0).max(8.5);
        let cw = theme.char_width(font);
        let bcw = theme.char_width(badge_font);
        let gap = (5.0 * s).round().max(4.0);
        let pill_h = (row.h - 4.0).clamp(28.0, 44.0);
        let pill_y = row.y + (row.h - pill_h) * 0.5;
        let edit_active = focused && mode == UiModeKind::Edit;

        let widths: Vec<f32> = controls
            .iter()
            .map(|c| {
                let pin_w = if c.pinned { 14.0 * s } else { 0.0 };
                let drv_w = primary_badge_text(c)
                    .map_or(0.0, |b| b.chars().count() as f32 * bcw + 12.0 * s);
                let top_chars = c.label.chars().count().min(14) + c.display.chars().count().min(16);
                let natural = top_chars as f32 * cw + pin_w + drv_w + 26.0 * s;
                natural.clamp(108.0 * s, 212.0 * s)
            })
            .collect();

        let active_idx = cursor.min(controls.len() - 1);
        let (start, end) = pill_scroll_window(&widths, active_idx, row.w, gap);

        let right_limit = if end < controls.len() {
            row.right() - 16.0
        } else {
            row.right()
        };
        let mut strip = HStack::new(
            Rect::new(row.x, pill_y, (right_limit - row.x).max(0.0), pill_h),
            gap,
        );
        if start > 0 {
            let r = strip.take_full(14.0);
            dl.text(
                r,
                "◀",
                badge_font,
                true,
                theme.text.muted,
                TextAlign::Center,
            );
            strip.spacer((2.0 - gap).max(0.0));
        }

        for idx in start..end {
            let ctrl = &controls[idx];
            let pw = widths[idx].min(strip.remaining());
            if pw < 68.0 {
                break;
            }
            let pr = strip.take_full(pw);
            draw_single_param_pill(
                dl,
                pr,
                ctrl,
                idx == active_idx,
                focused,
                edit_active,
                s,
                font,
                badge_font,
                cw,
                bcw,
                theme,
            );
            dl.push_hit_rect(pr, domain.hit_target(idx));
        }

        if end < controls.len() {
            let r = Rect::new(row.right() - 14.0, pill_y, 14.0, pill_h);
            dl.text(
                r,
                "▶",
                badge_font,
                true,
                theme.text.muted,
                TextAlign::Center,
            );
        }
    });
}

fn primary_badge_text(ctrl: &ControlView) -> Option<&str> {
    if ctrl.midi_learning {
        Some("LEARN…")
    } else if let Some(drv) = ctrl.driver_pills.first() {
        Some(drv.as_str())
    } else if let Some(midi) = ctrl.midi_badge.as_deref() {
        Some(midi)
    } else if ctrl.discrete && !ctrl.disabled && ctrl.normalized.is_some() {
        Some("STEP")
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_single_param_pill(
    dl: &mut DisplayList,
    rect: Rect,
    ctrl: &ControlView,
    selected: bool,
    deck_focused: bool,
    edit_active: bool,
    s: f32,
    font: f32,
    badge_font: f32,
    cw: f32,
    bcw: f32,
    theme: &Theme,
) {
    let is_bypassed = ctrl.driver_bypassed;
    let accent = if ctrl.midi_learning {
        theme.accent.warning_key
    } else if ctrl.disabled || is_bypassed {
        theme.badges.bypass
    } else if selected && edit_active {
        theme.accent.edit
    } else if ctrl.controlled {
        theme.accent.modulation
    } else if selected && deck_focused {
        theme.accent.focus
    } else {
        theme.accent.routing
    };

    let (fill_top, fill_bot, border) = if selected && deck_focused && !ctrl.disabled {
        (
            theme.tint_surface(accent, if edit_active { 0.34 } else { 0.24 }),
            theme.surface.elevated,
            theme.focus_ring(accent),
        )
    } else {
        (
            theme.surface.elevated,
            theme.surface.recessed,
            if selected {
                theme.subtle_border(accent)
            } else {
                theme.border.subtle
            },
        )
    };
    let border_w = if selected && deck_focused { 1.4 } else { 1.0 };
    let glow = if selected && edit_active && !ctrl.disabled {
        theme.glow.edit_border * 0.28
    } else if selected && deck_focused && !ctrl.disabled {
        theme.glow.focus_border * 0.20
    } else {
        0.0
    };

    dl.quad_full(
        rect,
        QuadStyle::gradient(fill_top, fill_bot)
            .with_radius(theme.radii.pill)
            .with_border(border, border_w)
            .with_emissive(glow),
    );

    let pad_x = (6.0 * s).round().max(5.0);
    let pad_y = (3.5 * s).floor().max(3.0);
    let inner = rect.inset(pad_x, pad_y);
    if inner.is_empty() {
        return;
    }

    let gauge_h = (5.5 * s).clamp(4.5, 7.5);
    let top_h = (inner.h - gauge_h - 2.5 * s).max(12.0);
    let mut top_row = Rect::new(inner.x, inner.y, inner.w, top_h);
    let gauge_rect = Rect::new(
        inner.x,
        (inner.bottom() - gauge_h).max(inner.y + top_h),
        inner.w,
        gauge_h,
    );

    if ctrl.pinned {
        let pw = (12.0 * s).max(10.0);
        let prect = Rect::new(top_row.x, top_row.y, pw, top_row.h);
        dl.text(
            prect,
            "✶",
            badge_font,
            true,
            theme.accent.warning_key,
            TextAlign::Left,
        );
        top_row = Rect::new(
            top_row.x + pw + 2.0,
            top_row.y,
            (top_row.w - pw - 2.0).max(0.0),
            top_row.h,
        );
    }

    let min_name_w = (ctrl.label.chars().count().min(6) as f32 * cw + 6.0).min(top_row.w * 0.46);
    let val_max_w = (top_row.w - min_name_w).max(28.0);
    let val_w = (ctrl.display.chars().count() as f32 * cw + 3.0).min(val_max_w);
    let (mut name_rect, val_rect) = top_row.split_right(val_w);
    let val_max_chars = ((val_rect.w - 1.0) / cw).round().max(2.0) as usize;
    let val_col = if ctrl.disabled || is_bypassed {
        theme.text.muted
    } else if selected && edit_active {
        theme.accent.edit
    } else if ctrl.controlled {
        theme.accent.modulation
    } else if selected {
        theme.text.primary
    } else {
        theme.text.secondary
    };
    dl.text(
        val_rect,
        trim_label(&ctrl.display, val_max_chars),
        font,
        selected || ctrl.controlled,
        val_col,
        TextAlign::Right,
    );

    if let Some(btxt) = primary_badge_text(ctrl) {
        let max_bw = (name_rect.w - 28.0).min(name_rect.w * 0.52);
        let fit_chars = ((max_bw - 6.0) / bcw).floor().max(0.0) as usize;
        if fit_chars >= 3 {
            let trimmed = trim_label(btxt, fit_chars.min(9));
            let bw = (trimmed.chars().count() as f32 * bcw + 7.0).min(max_bw);
            let bh = (top_row.h - 1.0).clamp(11.0, 15.0);
            let (nl, nr) = name_rect.split_right(bw + 3.0);
            let br = Rect::new(nr.x, top_row.y + (top_row.h - bh) * 0.5, bw, bh);
            let bcol: Color = if ctrl.midi_learning {
                theme.accent.warning_key
            } else if !ctrl.driver_pills.is_empty() {
                theme.accent.modulation
            } else if ctrl.midi_badge.is_some() {
                theme.accent.routing
            } else {
                theme.text.muted
            };
            let (bbg, bbdr, bfg) = theme.pill_colors(bcol, ctrl.midi_learning);
            dl.panel(br, bbg, bbdr, theme.radii.badge, 1.0, 0.0);
            dl.text(br, trimmed, badge_font, true, bfg, TextAlign::Center);
            name_rect = nl;
        }
    }

    let name_max_chars = (name_rect.w / cw).floor().max(2.0) as usize;
    let name_col = if ctrl.disabled || is_bypassed {
        theme.text.muted
    } else if selected {
        theme.text.primary
    } else {
        theme.text.secondary
    };
    dl.text(
        name_rect,
        trim_label(&ctrl.label, name_max_chars),
        font,
        selected,
        name_col,
        TextAlign::Left,
    );

    // Bottom capsule slider track (`NormGaugeSpec`) or discrete action underline.
    let r = (gauge_rect.h * 0.45).clamp(1.5, 3.5);
    if ctrl.disabled {
        dl.panel(
            gauge_rect,
            theme.surface.recessed,
            theme.border.hairline,
            r,
            1.0,
            0.0,
        );
    } else if let Some(eff_norm) = ctrl.normalized {
        let base_norm = ctrl.base_normalized.unwrap_or(eff_norm);
        let bar_col = if ctrl.midi_learning {
            theme.accent.warning_key
        } else if is_bypassed {
            theme.badges.bypass
        } else if selected && edit_active {
            theme.accent.edit
        } else if ctrl.controlled {
            theme.accent.modulation
        } else if selected {
            theme.accent.focus
        } else {
            theme.accent.routing
        };
        draw_norm_gauge(
            dl,
            gauge_rect,
            NormGaugeSpec {
                base_norm,
                effective_norm: eff_norm,
                default_norm: ctrl.default_normalized,
                bipolar: ctrl.bipolar,
                accent: bar_col,
                emissive: if selected && edit_active {
                    0.26
                } else if selected {
                    0.14
                } else {
                    0.0
                },
            },
            theme,
        );
    } else {
        // Non-numeric toggle/choice/action pill gets a calm subtle rail.
        dl.panel(
            gauge_rect,
            theme.tint_surface(accent, if selected { 0.28 } else { 0.12 }),
            theme.border.hairline,
            r,
            1.0,
            0.0,
        );
    }
}
