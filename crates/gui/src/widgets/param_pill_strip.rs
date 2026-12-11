//! Shared responsive multi-column wrapping **Rotary Knob & Stepped Selector Switch Grid**
//! composed across Sound Rack (`Panel`, `Zones`) and Insert `Effects` decks.
//!
//! Continuous parameters and patch-cable attenuverters render tactile 270° vector rotary arc knobs
//! via [`crate::widgets::rotary_dial::draw_rotary_dial`] (matching `Deck::Macros` visual craft,
//! including bipolar `12 o'clock` center detents and live glowing modulation sweep arcs), while
//! discrete/enum parameters render crisp stepped selector switch cells in the same grid rhythm
//! with zero horizontal `<` / `>` scrolling.

use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{EffectHit, HitTarget, RackHit};
use crate::theme::{Color, Theme};
use crate::widgets::rotary_dial::{draw_rotary_dial, RotaryDialSpec};
use cadence_app::view::{ControlView, UiModeKind};

/// Target domain for co-emitted control hits inside [`draw_param_pill_strip`]
/// and [`draw_pod_control_grid`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlHitDomain {
    Rack,
    RackParam,
    Effect,
}

impl ControlHitDomain {
    pub(crate) fn hit_target(self, idx: usize) -> HitTarget {
        match self {
            Self::Rack | Self::RackParam => HitTarget::Rack(RackHit::ControlRow(idx)),
            Self::Effect => HitTarget::Effect(EffectHit::ControlRow(idx)),
        }
    }

    pub(crate) fn hit_target_for(self, ctrl: &ControlView) -> HitTarget {
        if self == Self::RackParam {
            if let Some(addr) = ctrl.address {
                return HitTarget::Rack(RackHit::ParamDial(addr));
            }
        }
        self.hit_target(ctrl.control_index)
    }
}

/// Single-row height of the compact rotary knob & switch grid for `theme`.
#[inline]
pub fn param_pill_strip_height(theme: &Theme) -> f32 {
    theme.scale_px(54.0).clamp(46.0, 68.0)
}

/// Minimum column width of one compact rotary knob / stepped switch cell.
#[inline]
pub fn param_knob_min_col_width(theme: &Theme) -> f32 {
    theme.scale_px(86.0).clamp(74.0, 118.0)
}

/// Compute the responsive wrapping height for `control_count` cells across `avail_w`,
/// reserving at least ~64% of `avail_h` for the deck's primary 2D visual stage.
pub fn param_knob_grid_height(
    control_count: usize,
    avail_w: f32,
    avail_h: f32,
    theme: &Theme,
) -> f32 {
    if control_count == 0 || avail_w < 64.0 || avail_h < 72.0 {
        return 0.0;
    }
    let s = theme.ui_scale().clamp(0.85, 1.50);
    let gap_x = (5.0 * s).round().max(4.0);
    let gap_y = (4.0 * s).round().max(3.0);
    let min_col_w = param_knob_min_col_width(theme);
    let cols = (((avail_w + gap_x) / (min_col_w + gap_x)).floor() as usize).clamp(1, control_count);
    let rows = control_count.div_ceil(cols).max(1);
    let ideal_cell_h = param_pill_strip_height(theme);
    let ideal_h = rows as f32 * ideal_cell_h + rows.saturating_sub(1) as f32 * gap_y;
    let max_budget = (avail_h * 0.36).max(ideal_cell_h);
    ideal_h.min(max_budget)
}

/// Window horizontally around `active_idx` for 1D module / zone header tab strips.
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

/// Draw the responsive multi-column wrapping Rotary Knob & Stepped Switch Grid for `controls`.
#[allow(clippy::too_many_arguments)]
pub fn draw_param_pill_strip(
    dl: &mut DisplayList,
    area: Rect,
    controls: &[ControlView],
    _cursor: usize,
    domain: ControlHitDomain,
    focused: bool,
    _mode: UiModeKind,
    theme: &Theme,
) {
    draw_pod_control_grid(dl, area, controls, domain, None, focused, theme);
}

/// Resolved responsive grid layout metrics for [`draw_pod_control_grid`] and Quick Strip cards
/// (SPOT so card height budgeting and grid rendering always agree on column and row counts).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PodGridMetrics {
    pub cols: usize,
    pub rows: usize,
    pub gap_x: f32,
    pub gap_y: f32,
    pub min_col_w: f32,
    pub cell_w: f32,
}

/// Compute responsive column/row counts and cell width for `count` controls inside `area_w`.
pub fn pod_control_grid_metrics(
    area_w: f32,
    count: usize,
    max_cols: Option<usize>,
    theme: &Theme,
) -> PodGridMetrics {
    let s = theme.ui_scale().clamp(0.85, 1.50);
    let gap_x = (4.5 * s).round().max(3.0);
    let gap_y = (3.5 * s).round().max(3.0);
    let min_col_w = if max_cols.is_some() {
        theme.scale_px(54.0).clamp(48.0, 82.0)
    } else {
        param_knob_min_col_width(theme)
    };
    let count = count.max(1);
    let fit_cols = (((area_w + gap_x) / (min_col_w + gap_x)).floor() as usize).clamp(1, count);
    let cols = max_cols
        .map_or(fit_cols, |mc| fit_cols.min(mc.max(1)))
        .clamp(1, count);
    let rows = count.div_ceil(cols).max(1);
    let max_col_w = theme.scale_px(136.0);
    let cell_w = ((area_w - gap_x * cols.saturating_sub(1) as f32) / cols as f32)
        .clamp(42.0, max_col_w.max(min_col_w));
    PodGridMetrics {
        cols,
        rows,
        gap_x,
        gap_y,
        min_col_w,
        cell_w,
    }
}

/// Draw a responsive wrapping grid of rotary dials & discrete selector switches inside a semantic
/// pod or Quick Strip module card (highlighting cells strictly during active exact value entry or
/// MIDI Learn — never drawing a passive idle `control_cursor == 0` focus box).
#[allow(clippy::too_many_arguments)]
pub fn draw_pod_control_grid(
    dl: &mut DisplayList,
    area: Rect,
    controls: &[ControlView],
    domain: ControlHitDomain,
    max_cols: Option<usize>,
    focused: bool,
    theme: &Theme,
) {
    if area.is_empty() || controls.is_empty() {
        return;
    }
    dl.with_clip(area, |dl| {
        let s = theme.ui_scale().clamp(0.85, 1.50);
        let m = pod_control_grid_metrics(area.w, controls.len(), max_cols, theme);
        let cols = m.cols;
        let rows = m.rows;
        let gap_x = m.gap_x;
        let gap_y = m.gap_y;
        let cell_w = m.cell_w;

        let raw_cell_h = (area.h - gap_y * rows.saturating_sub(1) as f32) / rows as f32;
        let cell_h = raw_cell_h.clamp(28.0, param_pill_strip_height(theme) + 6.0);

        let label_font = (theme.font.small - 1.0).max(9.0);
        let val_font = (theme.font.small - 0.5).max(9.5);
        let badge_font = (theme.font.small - 2.2).max(8.0);
        let lcw = theme.char_width(label_font);
        let vcw = theme.char_width(val_font);

        for (slot_idx, ctrl) in controls.iter().enumerate() {
            let r = slot_idx / cols;
            let c = slot_idx % cols;
            let cy = area.y + r as f32 * (cell_h + gap_y);
            if cy + 24.0 > area.bottom() + 0.5 {
                break;
            }
            let cx = area.x + c as f32 * (cell_w + gap_x);
            let rect = Rect::new(cx, cy, cell_w, cell_h.min((area.bottom() - cy).max(24.0)));
            let active_highlight = ctrl.active_edit || ctrl.midi_learning;

            draw_param_grid_cell(
                dl,
                rect,
                ctrl,
                active_highlight,
                focused,
                s,
                label_font,
                val_font,
                badge_font,
                lcw,
                vcw,
                theme,
            );
            dl.push_hit_rect(rect, domain.hit_target_for(ctrl));
        }
    });
}

fn compact_value_readout(display: &str) -> &str {
    // When modulated (`"1.20 kHz → 2.40 kHz"`), display the live effective readout cleanly
    // while the rotary arc shows both authored base angle and live modulation sweep.
    if let Some((_, live)) = display.rsplit_once(" → ") {
        live.trim()
    } else {
        display
    }
}

/// Compact numeric readout SPOT tailored for centered display inside a 270° rotary dial ring
/// across Rack, Zones, and all Insert Effect decks.
pub fn compact_dial_center_value(display: &str) -> String {
    let raw = compact_value_readout(display).trim();
    if raw.eq_ignore_ascii_case("center") {
        return "C".into();
    }
    if raw.eq_ignore_ascii_case("24 bit (off)") {
        return "Off".into();
    }
    if raw.eq_ignore_ascii_case("-inf db") {
        return "-inf".into();
    }
    // MIDI note display `"C#2 (37)"`, `"G9 (127)"`, `"Db4 (61)"` → bare note name (`"C#2"`, `"G9"`).
    if let Some((note, rest)) = raw.split_once(" (") {
        if let Some(midi_digits) = rest.strip_suffix(')') {
            let first = note.as_bytes().first().copied().unwrap_or(0);
            if !note.is_empty()
                && (b'A'..=b'G').contains(&first)
                && !midi_digits.is_empty()
                && midi_digits.bytes().all(|b| b.is_ascii_digit())
            {
                return note.to_string();
            }
        }
    }
    if let Some(num) = raw.strip_suffix(" kHz") {
        if let Ok(v) = num.trim().parse::<f32>() {
            return if v.abs() >= 10.0 {
                format!("{v:.0}k")
            } else {
                format!("{v:.1}k")
            };
        }
        return format!("{}k", num.trim());
    }
    if let Some(num) = raw.strip_suffix(" Hz") {
        if let Ok(v) = num.trim().parse::<f32>() {
            let abs = v.abs();
            return if abs >= 1_000.0 {
                format!("{:.1}k", v / 1_000.0)
            } else if abs >= 10.0 {
                format!("{v:.0}")
            } else if abs >= 1.0 {
                format!("{v:.1}")
            } else if abs >= 0.005 {
                format!("{v:.2}")
            } else {
                "0".into()
            };
        }
        return num.trim().to_string();
    }
    if let Some(num) = raw.strip_suffix(" ms") {
        if let Ok(v) = num.trim().parse::<f32>() {
            return if v >= 1_000.0 {
                format!("{:.1}s", v / 1_000.0)
            } else if v >= 10.0 {
                format!("{v:.0}ms")
            } else {
                format!("{v:.1}ms")
            };
        }
        return format!("{}ms", num.trim());
    }
    if let Some(num) = raw.strip_suffix(" s") {
        if let Ok(v) = num.trim().parse::<f32>() {
            return if v >= 10.0 {
                format!("{v:.0}s")
            } else {
                format!("{v:.1}s")
            };
        }
        return format!("{}s", num.trim());
    }
    if let Some(num) = raw.strip_suffix(" dB") {
        if let Ok(v) = num.trim().parse::<f32>() {
            return if v.abs() < 0.05 {
                "0.0".into()
            } else if (v - v.round()).abs() < 0.05 {
                format!("{v:+.0}")
            } else {
                format!("{v:+.1}")
            };
        }
        return num.trim().to_string();
    }
    if let Some(num) = raw
        .strip_suffix(" steps")
        .or_else(|| raw.strip_suffix(" step"))
    {
        if let Ok(v) = num.trim().parse::<f32>() {
            return if v.abs() >= 10.0 {
                if (v - v.round()).abs() < 0.05 {
                    format!("{v:.0}st")
                } else {
                    format!("{v:.1}")
                }
            } else {
                format!("{v:.1}st")
            };
        }
        return format!("{}st", num.trim());
    }
    if let Some(num) = raw.strip_suffix(" st") {
        if let Ok(v) = num.trim().parse::<f32>() {
            return if v.abs() < 0.05 {
                "0st".into()
            } else if (v - v.round()).abs() < 0.05 {
                format!("{v:+.0}st")
            } else {
                format!("{v:+.1}")
            };
        }
        return format!("{}st", num.trim());
    }
    if let Some(num) = raw.strip_suffix(" oct") {
        if let Ok(v) = num.trim().parse::<f32>() {
            return if v.abs() < 0.05 {
                "0.0".into()
            } else {
                format!("{v:+.1}")
            };
        }
        return num.trim().to_string();
    }
    if let Some(num) = raw.strip_suffix(" bits") {
        if let Ok(v) = num.trim().parse::<f32>() {
            return if (v - v.round()).abs() < 0.05 {
                format!("{v:.0}b")
            } else {
                format!("{v:.1}b")
            };
        }
        return format!("{}b", num.trim());
    }
    if let Some(num) = raw.strip_suffix(" bit") {
        if let Ok(v) = num.trim().parse::<f32>() {
            return if (v - v.round()).abs() < 0.05 {
                format!("{v:.0}b")
            } else {
                format!("{v:.1}b")
            };
        }
        return format!("{}b", num.trim());
    }
    if let Some(num) = raw.strip_suffix(" ct") {
        return format!("{}c", num.trim());
    }
    if let Some(num) = raw.strip_suffix(":1") {
        if let Ok(v) = num.trim().parse::<f32>() {
            return if (v - v.round()).abs() < 0.05 {
                format!("{v:.0}:1")
            } else {
                format!("{v:.1}:1")
            };
        }
    }
    // Compact 5+ digit integer sample frame counts (`15972` → `16.0k`, `142800` → `143k`).
    if raw.len() >= 5 && raw.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(n) = raw.parse::<u64>() {
            return if n >= 100_000 {
                format!("{:.0}k", n as f64 / 1_000.0)
            } else {
                format!("{:.1}k", n as f64 / 1_000.0)
            };
        }
    }
    raw.to_string()
}

#[allow(clippy::too_many_arguments)]
fn draw_param_grid_cell(
    dl: &mut DisplayList,
    rect: Rect,
    ctrl: &ControlView,
    selected: bool,
    deck_focused: bool,
    s: f32,
    label_font: f32,
    val_font: f32,
    badge_font: f32,
    lcw: f32,
    vcw: f32,
    theme: &Theme,
) {
    let is_bypassed = ctrl.driver_bypassed;
    let is_knob = ctrl.normalized.is_some() && !ctrl.discrete;
    let accent: Color = if ctrl.midi_learning {
        theme.accent.warning_key
    } else if ctrl.disabled || is_bypassed {
        theme.badges.bypass
    } else if ctrl.controlled {
        theme.accent.modulation
    } else if selected && deck_focused {
        theme.accent.focus
    } else if ctrl.bipolar {
        theme.accent.playhead
    } else {
        theme.accent.routing
    };

    // Quiet resting structure: neutral hairline border unless actively edited/learning.
    let (fill_top, fill_bot, border) = if selected && deck_focused && !ctrl.disabled {
        (
            theme.tint_surface(accent, 0.20),
            theme.surface.elevated,
            theme.focus_ring(accent),
        )
    } else {
        (
            theme.surface.elevated,
            theme.surface.recessed,
            theme.border.hairline,
        )
    };
    let border_w = if selected && deck_focused { 1.4 } else { 1.0 };
    let glow = if selected && deck_focused && !ctrl.disabled {
        theme.glow.focus_border * 0.20
    } else {
        0.0
    };

    dl.quad_full(
        rect,
        QuadStyle::gradient(fill_top, fill_bot)
            .with_radius(theme.radii.panel.min(6.0))
            .with_border(border, border_w)
            .with_emissive(glow),
    );

    // Subtle 4px corner indicators (zero collision with dial label or centered readout).
    let dot_sz = theme.scale_px(4.5).clamp(4.0, 6.5);
    if ctrl.pinned {
        dl.rounded(
            Rect::new(rect.x + 4.0, rect.y + 4.0, dot_sz, dot_sz),
            theme.accent.warning_key,
            dot_sz * 0.5,
        );
    }
    if ctrl.midi_learning {
        let lrn_w = (3.0 * theme.char_width(badge_font) + 6.0).min(rect.w * 0.45);
        let lrn_h = (11.0 * s).clamp(9.0, 14.0);
        let lrn_r = Rect::new(rect.right() - lrn_w - 3.0, rect.y + 2.5, lrn_w, lrn_h);
        dl.text(
            lrn_r,
            "LRN",
            badge_font,
            true,
            theme.accent.warning_key,
            TextAlign::Right,
        );
    } else if ctrl.controlled || !ctrl.driver_pills.is_empty() || ctrl.midi_badge.is_some() {
        let dot_col = if ctrl.controlled || !ctrl.driver_pills.is_empty() {
            theme.accent.modulation
        } else {
            theme.accent.warning_key
        };
        dl.rounded(
            Rect::new(rect.right() - dot_sz - 4.0, rect.y + 4.0, dot_sz, dot_sz),
            dot_col,
            dot_sz * 0.5,
        );
    }

    let pad_x = (4.0 * s).round().max(3.0);
    let pad_y = (2.5 * s).floor().max(2.0);
    let inner = rect.inset(pad_x, pad_y);
    if inner.is_empty() {
        return;
    }

    let lbl_col = if ctrl.disabled || is_bypassed {
        theme.text.muted
    } else if selected && deck_focused {
        theme.text.primary
    } else {
        theme.text.secondary
    };
    let val_str = compact_value_readout(&ctrl.display);
    let val_col = if ctrl.disabled || is_bypassed {
        theme.text.muted
    } else if ctrl.controlled {
        theme.accent.modulation
    } else {
        theme.text.primary
    };

    if is_knob {
        let cur_norm = ctrl.normalized.unwrap_or(0.0).clamp(0.0, 1.0);
        let base_norm = ctrl.base_normalized.unwrap_or(cur_norm).clamp(0.0, 1.0);
        let eff_norm =
            (ctrl.controlled && (cur_norm - base_norm).abs() > 0.003).then_some(cur_norm);

        let bot_h = (12.5 * s).clamp(11.0, 16.0);
        let dial_stage_h = (inner.h - bot_h - 1.0).max(0.0);

        if dial_stage_h >= 24.0 * s && inner.w >= 44.0 * s {
            // Centered-value 270° Rotary Dial above full-width short parameter label.
            let radius = (dial_stage_h.min(inner.w * 0.72) * 0.45).clamp(11.0 * s, 18.0 * s);
            let stroke = (radius * 0.17).clamp(2.0, 3.0 * s);
            let dial_cx = inner.x + inner.w * 0.5;
            let dial_cy = inner.y + dial_stage_h * 0.50;

            draw_rotary_dial(
                dl,
                &RotaryDialSpec {
                    cx: dial_cx,
                    cy: dial_cy,
                    radius,
                    stroke,
                    base_norm,
                    effective_norm: eff_norm,
                    bipolar: ctrl.bipolar,
                    show_inner_cap: true,
                    mod_from_origin: false,
                    rim_dot_only: true,
                    disabled: ctrl.disabled,
                    active: selected && deck_focused,
                    accent,
                },
                theme,
            );

            // Compact numeric value centered inside the dial cap, scaled to stay strictly inside
            // the 270° stroke clearance so 5-char strings (`210ms`, `16.0k`, `3.0st`) never touch
            // the ring or truncate.
            let compact_val = compact_dial_center_value(&ctrl.display);
            let char_count = compact_val.chars().count().max(1) as f32;
            let inner_diam = (2.0 * (radius - stroke * 0.5) - 1.5 * s).max(16.0 * s);
            let cap_inner_w = inner_diam.min((inner.w - 3.0).max(16.0 * s));
            let base_font = if radius >= 15.0 * s {
                theme.font.micro
            } else {
                theme.font.nano
            };
            let char_ratio = (theme.char_width(base_font) / base_font.max(1.0)).max(0.45);
            let center_font = (cap_inner_w / (char_count * char_ratio)).clamp(6.8 * s, base_font);
            let ccw = theme.char_width(center_font).max(1.0);
            let max_c = ((cap_inner_w + 0.6) / ccw).floor().max(2.0) as usize;
            let box_w = (cap_inner_w + 1.5 * s).min((inner.w - 2.0).max(cap_inner_w));
            let val_r = Rect::new(
                dial_cx - box_w * 0.5,
                dial_cy - center_font * 0.65,
                box_w,
                center_font * 1.30,
            );
            dl.text(
                val_r,
                trim_label(&compact_val, max_c),
                center_font,
                true,
                val_col,
                TextAlign::Center,
            );

            // Clean unobstructed parameter label centered below dial.
            let lbl_row = Rect::new(inner.x, inner.bottom() - bot_h, inner.w, bot_h);
            let max_lbl_chars = (lbl_row.w / lcw).floor().max(3.0) as usize;
            dl.text(
                lbl_row,
                trim_label(&ctrl.label, max_lbl_chars),
                label_font,
                selected,
                lbl_col,
                TextAlign::Center,
            );
        } else {
            // Ultra-compact split-pane fallback: label top + left mini dial + right value.
            let top_h = (11.5 * s).clamp(10.0, 14.0);
            let top_row = Rect::new(inner.x, inner.y, inner.w, top_h);
            let max_lbl_chars = (top_row.w / lcw).floor().max(3.0) as usize;
            dl.text(
                top_row,
                trim_label(&ctrl.label, max_lbl_chars),
                label_font,
                selected,
                lbl_col,
                TextAlign::Center,
            );

            let low_row = Rect::new(
                inner.x,
                top_row.bottom() + 1.0,
                inner.w,
                (inner.bottom() - top_row.bottom() - 1.0).max(10.0),
            );
            let radius = (low_row.h * 0.42).clamp(5.5, 9.5);
            let dial_cx = low_row.x + radius + 2.0;
            let dial_cy = low_row.y + low_row.h * 0.52;
            draw_rotary_dial(
                dl,
                &RotaryDialSpec {
                    cx: dial_cx,
                    cy: dial_cy,
                    radius,
                    stroke: 1.8,
                    base_norm,
                    effective_norm: eff_norm,
                    bipolar: ctrl.bipolar,
                    show_inner_cap: false,
                    mod_from_origin: false,
                    rim_dot_only: false,
                    disabled: ctrl.disabled,
                    active: selected && deck_focused,
                    accent,
                },
                theme,
            );
            let txt_x = dial_cx + radius + 4.0;
            let txt_r = Rect::new(
                txt_x,
                low_row.y,
                (low_row.right() - txt_x).max(12.0),
                low_row.h,
            );
            let max_val_chars = (txt_r.w / vcw).floor().max(2.0) as usize;
            let shown_val = if val_str.chars().count() <= max_val_chars {
                val_str.to_string()
            } else {
                compact_dial_center_value(&ctrl.display)
            };
            dl.text(
                txt_r,
                trim_label(&shown_val, max_val_chars),
                val_font,
                true,
                val_col,
                TextAlign::Right,
            );
        }
    } else {
        // Discrete / Enum / Switch Selector Cell: recessed tactile switch capsule above clean label.
        let top_h = (12.0 * s).clamp(10.0, 15.0);
        let top_row = Rect::new(inner.x, inner.y, inner.w, top_h);
        let max_lbl_chars = (top_row.w / lcw).floor().max(3.0) as usize;
        dl.text(
            top_row,
            trim_label(&ctrl.label, max_lbl_chars),
            label_font,
            selected,
            lbl_col,
            TextAlign::Center,
        );

        let sw_top = top_row.bottom() + (2.0 * s).max(1.5);
        let sw_h = (inner.bottom() - sw_top).clamp(14.0, 26.0 * s);
        let sw_rect = Rect::new(inner.x, inner.bottom() - sw_h, inner.w, sw_h);
        let sw_border = if selected && deck_focused && !ctrl.disabled {
            theme.subtle_border(accent)
        } else {
            theme.border.hairline
        };
        dl.quad_full(
            sw_rect,
            QuadStyle::solid(theme.surface.recessed)
                .with_radius(theme.radii.badge)
                .with_border(sw_border, 1.0),
        );

        let chev_w = if ctrl.steppable && !ctrl.disabled && sw_rect.w >= 54.0 {
            (10.0 * s).clamp(8.0, 13.0)
        } else {
            0.0
        };
        if chev_w > 0.0 {
            let chev_col = theme.dimmed(accent, if selected { 0.90 } else { 0.62 });
            dl.text(
                Rect::new(sw_rect.x + 1.5, sw_rect.y, chev_w, sw_rect.h),
                "◂",
                badge_font,
                false,
                chev_col,
                TextAlign::Center,
            );
            dl.text(
                Rect::new(sw_rect.right() - chev_w - 1.5, sw_rect.y, chev_w, sw_rect.h),
                "▸",
                badge_font,
                false,
                chev_col,
                TextAlign::Center,
            );
        }

        let txt_rect = Rect::new(
            sw_rect.x + chev_w + 2.0,
            sw_rect.y,
            (sw_rect.w - chev_w * 2.0 - 4.0).max(12.0),
            sw_rect.h,
        );
        let max_val_chars = (txt_rect.w / vcw).floor().max(2.0) as usize;
        let shown_val = if val_str.chars().count() <= max_val_chars {
            val_str.to_string()
        } else {
            compact_dial_center_value(&ctrl.display)
        };
        dl.text(
            txt_rect,
            trim_label(&shown_val, max_val_chars),
            val_font,
            true,
            val_col,
            TextAlign::Center,
        );

        // Subtle bottom segmented indicator bar when discrete normalized position is known.
        if let Some(norm) = ctrl.normalized.filter(|_| !ctrl.disabled) {
            let bar_w = ((sw_rect.w - 6.0) * norm.clamp(0.08, 1.0)).max(4.0);
            dl.rounded(
                Rect::new(sw_rect.x + 3.0, sw_rect.bottom() - 2.2, bar_w, 1.6),
                theme.dimmed(accent, 0.80),
                0.8,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_dial_center_value_preserves_units_and_precision() {
        assert_eq!(compact_dial_center_value("Center"), "C");
        assert_eq!(compact_dial_center_value("24 bit (Off)"), "Off");
        assert_eq!(compact_dial_center_value("-inf dB"), "-inf");

        // Milliseconds preserve `ms` (or promote to `s` at >= 1000ms).
        assert_eq!(compact_dial_center_value("26.0 ms"), "26ms");
        assert_eq!(compact_dial_center_value("210.0 ms"), "210ms");
        assert_eq!(compact_dial_center_value("165.0 ms"), "165ms");
        assert_eq!(compact_dial_center_value("4.0 ms"), "4.0ms");
        assert_eq!(compact_dial_center_value("0.2 ms"), "0.2ms");
        assert_eq!(compact_dial_center_value("1250.0 ms"), "1.2s");

        // Sub-1 Hz rates retain two decimals instead of rounding to `0`.
        assert_eq!(compact_dial_center_value("0.30 Hz"), "0.30");
        assert_eq!(compact_dial_center_value("0.05 Hz"), "0.05");
        assert_eq!(compact_dial_center_value("1.50 Hz"), "1.5");
        assert_eq!(compact_dial_center_value("420 Hz"), "420");
        assert_eq!(compact_dial_center_value("1.43 kHz"), "1.4k");
        assert_eq!(compact_dial_center_value("12.40 kHz"), "12k");

        // Modulated arrow readouts compact the live effective value.
        assert_eq!(compact_dial_center_value("4.20 kHz → 1.43 kHz"), "1.4k");

        // Octaves omit the ambiguous `o` suffix cleanly.
        assert_eq!(compact_dial_center_value("+1.90 oct"), "+1.9");
        assert_eq!(compact_dial_center_value("-0.50 oct"), "-0.5");
        assert_eq!(compact_dial_center_value("+0.00 oct"), "0.0");

        // Step delays format cleanly without `3.00…` ellipsis.
        assert_eq!(compact_dial_center_value("3.00 steps"), "3.0st");
        assert_eq!(compact_dial_center_value("0.50 steps"), "0.5st");
        assert_eq!(compact_dial_center_value("16.00 steps"), "16st");

        // MIDI note names strip the redundant `(midi)` suffix inside dials.
        assert_eq!(compact_dial_center_value("C#2 (37)"), "C#2");
        assert_eq!(compact_dial_center_value("G9 (127)"), "G9");
        assert_eq!(compact_dial_center_value("Db4 (61)"), "Db4");

        // 5+ digit sample frame counts compact to `k` instead of touching the ring.
        assert_eq!(compact_dial_center_value("15972"), "16.0k");
        assert_eq!(compact_dial_center_value("48000"), "48.0k");
        assert_eq!(compact_dial_center_value("142800"), "143k");
        assert_eq!(compact_dial_center_value("9600"), "9600");

        // Ratios, dB, semitones, and bits stay crisp.
        assert_eq!(compact_dial_center_value("4.0:1"), "4:1");
        assert_eq!(compact_dial_center_value("4.5:1"), "4.5:1");
        assert_eq!(compact_dial_center_value("0.0 dB"), "0.0");
        assert_eq!(compact_dial_center_value("-3.2 dB"), "-3.2");
        assert_eq!(compact_dial_center_value("+6.0 dB"), "+6");
        assert_eq!(compact_dial_center_value("+0.0 st"), "0st");
        assert_eq!(compact_dial_center_value("-12.0 st"), "-12st");
        assert_eq!(compact_dial_center_value("8.0 bit"), "8b");
    }

    #[test]
    fn pod_grid_metrics_wraps_three_controls_into_two_rows_on_narrow_cards() {
        let theme = Theme::cadence_dark();
        let narrow = pod_control_grid_metrics(136.0, 3, Some(3), &theme);
        assert_eq!(narrow.cols, 2);
        assert_eq!(narrow.rows, 2);

        let wide = pod_control_grid_metrics(186.0, 3, Some(3), &theme);
        assert_eq!(wide.cols, 3);
        assert_eq!(wide.rows, 1);
    }
}
