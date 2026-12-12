//! GPU Assignable Project Macros Deck:
//! 8-slot studio Macro console (`M1..M8`) with tactile 270° rotary arc gauges,
//! glowing live modulated ghost arcs when automated via `ParamRef::Macro`,
//! MIDI CC badges, and a bottom multi-target bindings matrix highlighting inverted `↓` ranges.
use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitTarget, MacroHit};
use crate::theme::{Color, Theme};
use crate::widgets::layout_stack::CardShell;
use crate::widgets::primitives::{draw_glass_top_sheen, draw_vertical_scrollbar};
use crate::widgets::rotary_dial::{draw_rotary_dial, RotaryDialSpec};
use cadence_app::view::{
    macro_window_start, ListZoom, MacroBindingView, MacroSlotView, MacrosDeckView, ParamTargetKind,
    UiModeKind,
};

fn macro_glass_shell(radius: f32, pad_x: f32, pad_y: f32) -> CardShell {
    let mut shell = CardShell::stage_glass(radius, pad_x, pad_y);
    shell.shadow_offset_y = 2.0;
    shell.shadow_expand = 0.5;
    shell.shadow_alpha = 0.16;
    shell.sheen_inset_x = (radius + 4.0).max(8.0);
    shell
}

const BINDING_GAP: f32 = crate::metrics::LAYOUT_GAP;
const PANEL_PAD_Y: f32 = 5.0;
const PANEL_HEADER: f32 = 20.0;
const ROWS_INSET: f32 = 4.0;
const ROW_HEIGHT: f32 = 26.0;
const SUMMARY_HEIGHT: f32 = 15.0;
const GUTTER_W: f32 = 18.0;
const CARD_PAD_Y: f32 = 6.0;
const CARD_HEADER: f32 = 16.0;
const NAME_HEIGHT: f32 = 17.0;
const MIN_DIAL: f32 = 56.0;
const MIN_STRIP: f32 = 2.0 * CARD_PAD_Y + CARD_HEADER + NAME_HEIGHT + 16.0;
const NORMAL_STRIP: f32 =
    2.0 * CARD_PAD_Y + CARD_HEADER + 2.0 * NAME_HEIGHT + MIN_DIAL + BINDING_GAP;

/// All distances are measured inside the lens's normalized design bounds.
#[derive(Clone, Copy)]
struct MacroGeometry {
    console_h: f32,
    panel: Option<BindingGeometry>,
    gap: f32,
    slots: usize,
}

#[derive(Clone, Copy)]
struct BindingGeometry {
    header: bool,
    row_h: f32,
    visible: usize,
    footer: bool,
}

impl MacroGeometry {
    fn new(w: f32, h: f32, total: usize, bindings: usize, zoom: ListZoom) -> Self {
        // Reserve a complete binding row before spending height on the dial.
        // The card's name and percentage remain available for a headerless list.
        let requested_h = ROW_HEIGHT * zoom.vertical();
        let available = h - BINDING_GAP - PANEL_PAD_Y * 2.0;
        let min_row = requested_h.min(ROW_HEIGHT);
        let (console_h, panel) = if available >= MIN_STRIP + min_row {
            let heading_h = PANEL_HEADER + ROWS_INSET;
            let header = available >= MIN_STRIP + min_row + heading_h;
            let content_h = available - if header { heading_h } else { 0.0 };
            let row_h = requested_h.min(content_h - MIN_STRIP);
            let console_h = (h * 0.44).clamp(NORMAL_STRIP, 224.0).min(content_h - row_h);
            let list_h = content_h - console_h;
            let capacity = |height: f32| (height / row_h).floor().max(1.0) as usize;
            let footer = bindings > capacity(list_h) && list_h >= 3.0 * row_h + SUMMARY_HEIGHT;
            let visible = capacity(list_h - if footer { SUMMARY_HEIGHT } else { 0.0 });
            (
                console_h,
                Some(BindingGeometry {
                    header,
                    row_h,
                    visible,
                    footer,
                }),
            )
        } else {
            (h, None)
        };
        let gap = if w >= 900.0 { 8.0 } else { 6.0 };
        let min_card_w = 100.0 * zoom.horizontal();
        let all_fit_w = total as f32 * min_card_w + total.saturating_sub(1) as f32 * gap;
        let slots = if w >= all_fit_w {
            total
        } else {
            let inner_w = (w - GUTTER_W * 2.0).max(min_card_w);
            (((inner_w + gap) / (min_card_w + gap)).floor() as usize)
                .max(1)
                .min(total)
        };
        Self {
            console_h,
            panel,
            gap,
            slots,
        }
    }
}

pub(crate) fn update_macros_viewport(
    app: &mut cadence_app::App,
    tile: cadence_app::layout::TileId,
    w: f32,
    h: f32,
) {
    let Some((zoom, bindings)) = app.macro_viewport_context(tile) else {
        return;
    };
    let geometry = MacroGeometry::new(w, h, cadence_app::view::MAX_PROJECT_MACROS, bindings, zoom);
    let rows = geometry.panel.map_or(1, |p| p.visible);
    app.set_macros_viewport(tile, geometry.slots, rows);
}

pub fn draw_macros(
    dl: &mut DisplayList,
    area: Rect,
    view: &MacrosDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let subtitle = format!(
        "{}/{} active  ·  {} binding{}{}",
        view.active_count,
        view.slots.len(),
        view.total_bindings,
        if view.total_bindings == 1 { "" } else { "s" },
        if view.recording { "  ·  ● REC" } else { "" }
    );
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: "PROJECT MACROS",
            right_badge: Some(&subtitle),
            accent: theme.accent.modulation,
            focused,
            mode,
        },
        theme,
    );
    dl.with_lens_geometry(inner, theme, |dl, body, theme| {
        if body.w < 120.0 || body.h < MIN_STRIP {
            return;
        }
        let selected = view.slots.get(view.selected_index);
        let geometry = MacroGeometry::new(
            body.w,
            body.h,
            view.slots.len(),
            selected.map_or(0, |slot| slot.bindings.len()),
            view.zoom,
        );
        let (console, lower) = body.split_top(geometry.console_h);
        draw_macro_console(dl, console, view, geometry, focused, theme);
        if let (Some(panel), Some(slot)) = (geometry.panel, selected) {
            let (_, list) = lower.split_top(BINDING_GAP);
            draw_bindings_panel(dl, list, slot, view.binding_scroll, panel, theme);
        }
    });
}

fn draw_macro_console(
    dl: &mut DisplayList,
    area: Rect,
    view: &MacrosDeckView,
    geometry: MacroGeometry,
    deck_focused: bool,
    theme: &Theme,
) {
    let total = view.slots.len();
    if total == 0 {
        return;
    }
    let visible = geometry.slots;
    let scrollable = visible < total;
    let gap = geometry.gap;
    let first = macro_window_start(total, Some(view.selected_index), view.strip_scroll, visible);
    let strip = if scrollable {
        Rect::new(
            area.x + GUTTER_W,
            area.y,
            (area.w - GUTTER_W * 2.0).max(40.0),
            area.h,
        )
    } else {
        area
    };

    if scrollable {
        let has_left = first > 0;
        let has_right = first + visible < total;
        let left_r = Rect::new(area.x, area.y, GUTTER_W - 2.0, area.h);
        let right_r = Rect::new(
            area.right() - GUTTER_W + 2.0,
            area.y,
            GUTTER_W - 2.0,
            area.h,
        );
        if has_left {
            dl.push_hit_rect(
                left_r,
                HitTarget::Macros(MacroHit::ScrollStrip {
                    target_first: first.saturating_sub(1),
                }),
            );
        }
        if has_right {
            dl.push_hit_rect(
                right_r,
                HitTarget::Macros(MacroHit::ScrollStrip {
                    target_first: (first + 1).min(total.saturating_sub(visible)),
                }),
            );
        }
        dl.text(
            left_r,
            "◀",
            theme.font.small,
            has_left,
            if has_left {
                theme.accent.focus
            } else {
                theme.dimmed(theme.text.muted, theme.opacity.ghost)
            },
            TextAlign::Center,
        );
        dl.text(
            right_r,
            "▶",
            theme.font.small,
            has_right,
            if has_right {
                theme.accent.focus
            } else {
                theme.dimmed(theme.text.muted, theme.opacity.ghost)
            },
            TextAlign::Center,
        );
    }

    let card_w = ((strip.w - gap * (visible.saturating_sub(1)) as f32) / visible as f32).max(40.0);
    let card_h = strip.h;

    for (vis_col, slot) in view
        .slots
        .iter()
        .take(total)
        .skip(first)
        .take(visible)
        .enumerate()
    {
        let rect = Rect::new(
            strip.x + vis_col as f32 * (card_w + gap),
            strip.y,
            card_w,
            card_h,
        );
        draw_macro_card(dl, rect, slot, slot.active_edit && deck_focused, theme);
    }
}

fn draw_macro_card(
    dl: &mut DisplayList,
    rect: Rect,
    slot: &MacroSlotView,
    active_edit: bool,
    theme: &Theme,
) {
    let accent = theme.track_color(usize::from(slot.index));
    let automated = slot.effective_value.is_some();
    let border_col = if slot.learning {
        theme.focus_ring(theme.accent.warning_key)
    } else if active_edit {
        theme.focus_ring(theme.accent.focus)
    } else if slot.selected {
        theme.subtle_border(accent)
    } else {
        theme.border.hairline
    };
    let border_w = if active_edit || slot.learning {
        1.8
    } else if slot.selected {
        1.2
    } else {
        1.0
    };
    let glow = if slot.learning {
        0.34
    } else if active_edit {
        0.26
    } else if slot.selected {
        0.08
    } else if automated {
        0.12
    } else {
        0.0
    };

    let inner = if slot.learning || slot.selected || active_edit || automated {
        let tint_accent = if slot.learning {
            theme.accent.warning_key
        } else if automated && !slot.selected {
            theme.accent.modulation
        } else {
            accent
        };
        let (fill_top, fill_bot, _) =
            theme.card_surface(tint_accent, true, active_edit || slot.learning);
        let shadow = Rect::new(rect.x - 0.5, rect.y + 2.0, rect.w + 1.0, rect.h + 0.25);
        dl.rounded(shadow, theme.scrim(0.18), theme.radii.panel + 0.5);
        dl.quad_full(
            rect,
            QuadStyle::gradient(fill_top, fill_bot)
                .with_radius(theme.radii.panel)
                .with_border(border_col, border_w)
                .with_emissive(glow),
        );
        draw_glass_top_sheen(dl, rect, theme.radii.panel + 2.0, theme.glass.highlight);
        rect.inset(7.0, CARD_PAD_Y)
    } else {
        let mut shell =
            macro_glass_shell(theme.radii.panel, 7.0, CARD_PAD_Y).with_border(border_col);
        if !slot.configured {
            shell.opacity = 0.72;
            shell.shadow_alpha = 0.10;
        }
        shell.draw(dl, rect, theme)
    };
    dl.push_hit_rect(rect, HitTarget::Macros(MacroHit::Dial(slot.index)));
    if inner.w < 24.0 || inner.h < 34.0 {
        return;
    }

    // 1. Top row: M1..M8 index pill + clickable/draggable `⊕` mod-assign handle on left,
    // LEARN / CC / MOD badge on right.
    let (top_row, rest) = inner.split_top(CARD_HEADER);
    let idx_label = format!("M{}", usize::from(slot.index) + 1);
    let idx_w =
        (idx_label.chars().count() as f32 * theme.char_width(theme.font.small)).ceil() + 2.0;
    dl.text(
        Rect::new(top_row.x, top_row.y, idx_w, top_row.h),
        idx_label,
        theme.font.small,
        true,
        if slot.configured || slot.selected {
            accent
        } else {
            theme.text.muted
        },
        TextAlign::Left,
    );
    let assign_w = theme.scale_px(16.0);
    let assign_h = (top_row.h - 1.0).clamp(12.0, 16.0);
    let assign_x = top_row.x + idx_w + 6.0;
    let badge_reserve_left = if assign_x + assign_w <= top_row.right() - 2.0 {
        let ar = Rect::new(
            assign_x,
            top_row.y + (top_row.h - assign_h) * 0.5,
            assign_w,
            assign_h,
        );
        let has_bindings = !slot.bindings.is_empty();
        let (abg, abdr, afg) = if has_bindings || slot.selected {
            theme.pill_colors(theme.accent.modulation, slot.selected)
        } else {
            (
                theme.surface.recessed,
                theme.border.hairline,
                theme.text.muted,
            )
        };
        dl.panel(
            ar,
            abg,
            abdr,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(ar, "⊕", theme.font.micro, true, afg, TextAlign::Center);
        dl.push_hit_rect(ar, HitTarget::Macros(MacroHit::AssignHandle(slot.index)));
        ar.right() + 4.0
    } else {
        top_row.x + idx_w + 4.0
    };
    let badge_rect = Rect::new(
        badge_reserve_left,
        top_row.y,
        (top_row.right() - badge_reserve_left).max(0.0),
        top_row.h,
    );
    let badge_cw = theme.char_width(theme.font.micro).max(1.0);
    let max_badge = (badge_rect.w / badge_cw).floor() as usize;
    if max_badge >= 2 {
        if slot.learning {
            dl.text(
                badge_rect,
                trim_label("◉ LEARN", max_badge),
                theme.font.micro,
                true,
                theme.accent.warning_key,
                TextAlign::Right,
            );
        } else if let Some(cc) = &slot.midi_badge {
            dl.text(
                badge_rect,
                trim_label(cc, max_badge),
                theme.font.micro,
                false,
                theme.accent.warning_key,
                TextAlign::Right,
            );
        } else if automated {
            dl.text(
                badge_rect,
                if slot.live_value { "LIVE" } else { "MOD" },
                theme.font.micro,
                true,
                if slot.live_value {
                    theme.accent.warning_key
                } else {
                    theme.accent.modulation
                },
                TextAlign::Right,
            );
        }
    }

    // 2. Bottom text block: custom name + target count / mod badge.
    let footer_h = if rest.h >= MIN_DIAL + 2.0 * NAME_HEIGHT {
        2.0 * NAME_HEIGHT
    } else {
        NAME_HEIGHT
    };
    let (dial_area, footer) = rest.split_bottom(footer_h);

    // 3. Center tactile 270° rotary arc gauge (falls back cleanly to horizontal bar if very short).
    let display_val = slot.effective_value.unwrap_or(slot.value);
    if dial_area.h >= MIN_DIAL && dial_area.w >= 54.0 {
        let cx = dial_area.x + dial_area.w * 0.5;
        let cy = dial_area.y + dial_area.h * 0.52;
        let radius = ((dial_area.w.min(dial_area.h)) * 0.40).clamp(18.0, 44.0);
        let stroke = (radius * 0.14).clamp(3.2, 5.4);

        draw_rotary_dial(
            dl,
            &RotaryDialSpec {
                cx,
                cy,
                radius,
                stroke,
                base_norm: slot.value,
                effective_norm: slot.effective_value,
                bipolar: false,
                show_inner_cap: false,
                mod_from_origin: true,
                rim_dot_only: true,
                disabled: false,
                active: slot.configured || slot.selected,
                accent,
            },
            theme,
        );

        // Centered live percentage readout inside the dial.
        let pct_h = 16.0;
        let pct_rect = Rect::new(
            dial_area.x,
            cy - pct_h * 0.5 - if automated { 3.0 } else { 0.0 },
            dial_area.w,
            pct_h,
        );
        dl.text(
            pct_rect,
            format!("{:.0}%", display_val * 100.0),
            if radius >= 30.0 {
                theme.font.body
            } else {
                theme.font.small
            },
            true,
            if automated {
                theme.accent.modulation
            } else if slot.configured {
                theme.text.primary
            } else {
                theme.text.muted
            },
            TextAlign::Center,
        );
        if automated {
            dl.text(
                Rect::new(dial_area.x, cy + 7.0, dial_area.w, 12.0),
                if slot.live_value { "LIVE" } else { "MOD" },
                theme.font.micro,
                true,
                if slot.live_value {
                    theme.accent.warning_key
                } else {
                    theme.accent.modulation
                },
                TextAlign::Center,
            );
        }
    } else {
        // Even the shortest split keeps the current percentage alongside the rail.
        let (meter, value) = dial_area.split_right(theme.char_width(theme.font.small) * 5.0);
        dl.text(
            value,
            format!("{:.0}%", display_val * 100.0),
            theme.font.small,
            true,
            if automated {
                theme.accent.modulation
            } else {
                theme.text.primary
            },
            TextAlign::Right,
        );
        let bar_y = dial_area.y + (dial_area.h - 8.0).max(0.0) * 0.5;
        let rail = Rect::new(meter.x, bar_y, meter.w, 6.0);
        dl.rounded(rail, theme.meter.track_bg, 3.0);
        let fw = rail.w * slot.value.clamp(0.0, 1.0);
        if fw > 0.5 {
            dl.rounded_glow(
                Rect::new(rail.x, rail.y, fw, rail.h),
                accent,
                3.0,
                theme.glow.active,
            );
        }
        if let Some(eff) = slot.effective_value {
            let gx = rail.x + rail.w * eff.clamp(0.0, 1.0);
            dl.rounded_glow(
                Rect::new(gx - 2.5, rail.y - 2.0, 5.0, rail.h + 4.0),
                theme.accent.modulation,
                2.5,
                theme.glow.active,
            );
        }
    }

    // 4. Footer: Custom Macro Name + binding/mod summary.
    let name_cw = theme.char_width(theme.font.small);
    let max_name = (footer.w / name_cw).max(3.0) as usize;
    let (name_row, sub_row) = footer.split_top(NAME_HEIGHT);
    dl.text(
        name_row,
        trim_label(&slot.name, max_name),
        theme.font.small,
        slot.configured || slot.selected,
        if slot.configured || slot.selected {
            theme.text.primary
        } else {
            theme.text.muted
        },
        TextAlign::Center,
    );
    if sub_row.h >= 12.0 {
        let sub_text = if let Some(pat) = &slot.driver_label {
            if slot.live_value {
                format!("◆ live · {pat}")
            } else {
                format!("∾ {} · {}t", pat, slot.bindings.len())
            }
        } else if !slot.bindings.is_empty() {
            format!(
                "{} target{}",
                slot.bindings.len(),
                if slot.bindings.len() == 1 { "" } else { "s" }
            )
        } else if slot.configured {
            "0 targets".into()
        } else {
            "empty".into()
        };
        let sub_cw = theme.char_width(theme.font.micro);
        let max_sub = (sub_row.w / sub_cw).max(4.0) as usize;
        dl.text(
            sub_row,
            trim_label(&sub_text, max_sub),
            theme.font.micro,
            automated,
            if automated {
                theme.accent.modulation
            } else if !slot.bindings.is_empty() {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Center,
        );
    }
}

fn target_kind_color(kind: ParamTargetKind, theme: &Theme) -> Color {
    theme.macro_target_color(kind)
}

fn draw_bindings_panel(
    dl: &mut DisplayList,
    area: Rect,
    slot: &MacroSlotView,
    binding_scroll: Option<usize>,
    geometry: BindingGeometry,
    theme: &Theme,
) {
    let accent = theme.track_color(usize::from(slot.index));
    let inner = macro_glass_shell(theme.radii.panel, 10.0, PANEL_PAD_Y).draw(dl, area, theme);
    let rows_rect = if geometry.header {
        draw_binding_header(dl, inner, slot, theme)
    } else {
        inner
    };
    if slot.bindings.is_empty() {
        let idx1 = usize::from(slot.index) + 1;
        dl.text(
            rows_rect,
            format!("M{idx1} has no parameter bindings."),
            theme.font.small,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
        return;
    }

    let row_h = geometry.row_h;
    let total = slot.bindings.len();
    let visible = geometry.visible;
    let (mut list_rect, footer_rect) = if geometry.footer {
        let (top, bottom) = rows_rect.split_bottom(SUMMARY_HEIGHT);
        (top, Some(bottom))
    } else {
        (rows_rect, None)
    };
    let selected_idx = slot.bindings.iter().position(|b| b.selected);
    let first = macro_window_start(total, selected_idx, binding_scroll, visible);
    let automated = slot.effective_value.is_some();

    if total > visible {
        let (rows, gutter) = list_rect.split_right(theme.space.sm);
        let (_, track) = gutter.split_right(theme.space.xs);
        draw_vertical_scrollbar(dl, track, first, visible, total, accent, theme);
        list_rect = rows;
    }
    dl.with_clip(list_rect, |dl| {
        for (vis_i, b) in slot.bindings.iter().skip(first).take(visible).enumerate() {
            let r = Rect::new(
                list_rect.x,
                list_rect.y + vis_i as f32 * row_h,
                list_rect.w,
                row_h - 3.0,
            );
            draw_binding_row(
                dl,
                r,
                b,
                BindingRowStyle {
                    vis_index: first + vis_i,
                    accent,
                    automated,
                },
                theme,
            );
            dl.push_hit_rect(
                r,
                HitTarget::Macros(MacroHit::BindingRow {
                    macro_index: slot.index,
                    binding_index: first + vis_i,
                }),
            );
        }
    });

    if let Some(foot) = footer_rect {
        let shown_end = (first + visible).min(total);
        let up = if first > 0 { "▲ " } else { "" };
        let dn = if shown_end < total { " ▼" } else { "" };
        dl.text(
            foot,
            format!("{up}showing #{}–#{shown_end} of {total}{dn}", first + 1),
            theme.font.micro,
            false,
            theme.text.muted,
            TextAlign::Right,
        );
    }
}

fn draw_binding_header(
    dl: &mut DisplayList,
    inner: Rect,
    slot: &MacroSlotView,
    theme: &Theme,
) -> Rect {
    let accent = theme.track_color(usize::from(slot.index));
    // Header row inside bindings matrix.
    let (hdr, list_area) = inner.split_top(PANEL_HEADER);
    let hdr_left = format!(
        "M{}  ·  {}   ({} BINDING{})",
        usize::from(slot.index) + 1,
        slot.name.to_uppercase(),
        slot.bindings.len(),
        if slot.bindings.len() == 1 { "" } else { "S" }
    );
    let (hdr_l, hdr_r) = hdr.split_left(hdr.w * 0.62);
    let cw = theme.char_width(theme.font.small);
    dl.text(
        hdr_l,
        trim_label(&hdr_left, (hdr_l.w / cw) as usize),
        theme.font.small,
        true,
        accent,
        TextAlign::Left,
    );

    let right_info =
        if let Some((eff, pat)) = slot.effective_value.zip(slot.driver_label.as_deref()) {
            if slot.live_value {
                format!("LIVE VALUE {:.0}%  ·  OVER {}", eff * 100.0, pat)
            } else {
                format!(
                    "MOD: {}  ·  NOW {:.0}% (BASE {:.0}%)",
                    pat,
                    eff * 100.0,
                    slot.value * 100.0
                )
            }
        } else {
            format!("STATIC VALUE  ·  {:.0}%", slot.value * 100.0)
        };
    dl.text(
        hdr_r,
        trim_label(
            &right_info,
            (hdr_r.w / theme.char_width(theme.font.caption)) as usize,
        ),
        theme.font.caption,
        slot.effective_value.is_some(),
        if slot.effective_value.is_some() {
            theme.accent.modulation
        } else {
            theme.text.secondary
        },
        TextAlign::Right,
    );

    // Subtle hairline separator under header.
    dl.fill(
        Rect::new(inner.x, hdr.bottom() + 1.0, inner.w, 1.0),
        theme.border.subtle,
    );

    list_area.split_top(ROWS_INSET).1
}

#[derive(Clone, Copy)]
struct BindingRowStyle {
    vis_index: usize,
    accent: Color,
    automated: bool,
}

fn draw_binding_row(
    dl: &mut DisplayList,
    r: Rect,
    b: &MacroBindingView,
    style: BindingRowStyle,
    theme: &Theme,
) {
    let BindingRowStyle {
        vis_index: vis_i,
        accent,
        automated,
    } = style;
    if b.selected {
        let (sbg, _, _) = theme.row_colors(true, false);
        dl.panel(
            r,
            sbg,
            theme.focus_ring(theme.accent.focus),
            theme.radii.badge,
            theme.stroke.focus,
            theme.glow.focus_border,
        );
    } else if vis_i % 2 == 1 {
        dl.rounded(
            r,
            theme.dimmed(theme.surface.elevated, theme.opacity.muted),
            theme.radii.badge,
        );
    } else {
        dl.rounded(
            r,
            theme.dimmed(theme.surface.elevated, theme.opacity.faint),
            theme.radii.badge,
        );
    }

    let cw = theme.char_width(theme.font.small);
    let idx_w = 30.0;
    let kind_w = 64.0;
    let val_w = 88.0;
    let range_w = if r.w >= 720.0 { 196.0 } else { 164.0 };
    let bar_w = if r.w >= 640.0 {
        (r.w * 0.20).clamp(110.0, 210.0)
    } else {
        0.0
    };
    let name_x = r.x + idx_w + kind_w + 14.0;
    let right_block_w = range_w + bar_w + val_w + if bar_w > 0.0 { 28.0 } else { 18.0 };
    let name_w = r.right() - name_x - right_block_w;
    // A narrow vertical split gives the target and current value priority
    // over the kind badge and range trace. Keep the inversion direction.
    let (label, value) = r
        .inset(theme.space.xs, 0.0)
        .split_right(val_w.min(r.w * 0.38));
    dl.text(
        value,
        trim_label(&b.current_display, (value.w / cw).floor() as usize),
        theme.font.small,
        true,
        if automated {
            theme.accent.modulation
        } else {
            theme.text.primary
        },
        TextAlign::Right,
    );
    if name_w < cw * 9.0 {
        let direction = if b.inverted { " ↓" } else { "" };
        let name = format!("#{}{}  {}", b.index + 1, direction, b.target_name);
        dl.text(
            label,
            trim_label(&name, (label.w / cw).floor() as usize),
            theme.font.small,
            true,
            if b.inverted {
                theme.accent.warning_key
            } else {
                theme.text.primary
            },
            TextAlign::Left,
        );
        return;
    }

    // 1. 1-based binding index (`#1`).
    dl.text(
        Rect::new(r.x + 6.0, r.y, idx_w, r.h),
        format!("#{}", b.index + 1),
        theme.font.caption,
        false,
        theme.text.muted,
        TextAlign::Left,
    );

    // 2. Kind badge pill (`RACK`, `MOD`, `CABLE`, `ZONE`, `FX`, `CH`, `SEND`).
    let kcol = target_kind_color(b.target_kind, theme);
    let krect = Rect::new(r.x + idx_w + 4.0, r.y + 3.0, kind_w, r.h - 6.0);
    let (kbg, kbdr, kfg) = theme.pill_colors(kcol, false);
    dl.panel(
        krect,
        kbg,
        kbdr,
        theme.radii.badge,
        theme.stroke.hairline,
        theme.glow.none,
    );
    dl.text(
        krect,
        b.target_kind.badge(),
        theme.font.micro,
        true,
        kfg,
        TextAlign::Center,
    );

    // 3. Target parameter label (`Saw · Cutoff`).
    dl.text(
        Rect::new(name_x, r.y, name_w, r.h),
        trim_label(&b.target_name, (name_w / cw).max(6.0) as usize),
        theme.font.small,
        true,
        theme.text.primary,
        TextAlign::Left,
    );

    // 4. Native-unit range readout (`45.82 Hz → 14.16 kHz` or inverted `R84 ↓ L84  INV`).
    let mut rx = r.right() - right_block_w + 4.0;
    let range_text = if b.inverted {
        format!("{} ↓ {}  INV", b.min_display, b.max_display)
    } else {
        format!("{} → {}", b.min_display, b.max_display)
    };
    let range_font = theme.font.caption;
    let range_cw = theme.char_width(range_font);
    if b.inverted {
        let pill_w = (range_text.chars().count() as f32 * range_cw + 16.0).clamp(112.0, range_w);
        let inv_pill = Rect::new(rx + range_w - pill_w, r.y + 2.5, pill_w, r.h - 5.0);
        let max_chars = ((pill_w - 8.0) / range_cw).max(6.0) as usize;
        let (ibg, ibdr, ifg) = theme.pill_colors(theme.accent.warning_key, false);
        dl.panel(
            inv_pill,
            ibg,
            ibdr,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.subtle,
        );
        dl.text(
            inv_pill.inset(4.0, 0.0),
            trim_label(&range_text, max_chars),
            range_font,
            true,
            ifg,
            TextAlign::Center,
        );
    } else {
        let max_chars = (range_w / range_cw).max(6.0) as usize;
        dl.text(
            Rect::new(rx, r.y, range_w, r.h),
            trim_label(&range_text, max_chars),
            range_font,
            false,
            theme.accent.focus,
            TextAlign::Right,
        );
    }
    rx += range_w + 10.0;

    // 5. Mini horizontal range sweep rail showing `[min..max]` span + live evaluated tick.
    if bar_w > 0.0 {
        let track = Rect::new(rx, r.y + r.h * 0.5 - 3.5, bar_w, 7.0);
        dl.rounded(track, theme.meter.track_bg, 3.5);
        let lo = b.min_norm.min(b.max_norm).clamp(0.0, 1.0);
        let hi = b.min_norm.max(b.max_norm).clamp(0.0, 1.0);
        let sx = track.x + track.w * lo;
        let sw = (track.w * (hi - lo)).max(2.0);
        let span_col = if b.inverted {
            theme.dimmed(theme.accent.warning_key, theme.opacity.muted)
        } else {
            theme.dimmed(accent, theme.opacity.ghost)
        };
        dl.rounded(Rect::new(sx, track.y, sw, track.h), span_col, 3.5);

        let cur_x = track.x + track.w * b.current_norm.clamp(0.0, 1.0);
        let dot_col = if automated {
            theme.accent.modulation
        } else if b.inverted {
            theme.accent.warning_key
        } else {
            accent
        };
        dl.rounded_glow(
            Rect::new(cur_x - 3.5, track.y - 2.0, 7.0, track.h + 4.0),
            dot_col,
            3.5,
            if automated {
                theme.glow.active
            } else {
                theme.glow.subtle
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_kind_color_maps_all_binding_kinds() {
        for theme in [
            Theme::cadence_dark(),
            Theme::midnight_neon(),
            Theme::studio_light(),
        ] {
            assert_eq!(
                target_kind_color(ParamTargetKind::Rack, &theme),
                theme.accent.routing
            );
            assert_eq!(
                target_kind_color(ParamTargetKind::Module, &theme),
                theme.accent.routing
            );
            assert_eq!(
                target_kind_color(ParamTargetKind::Cable, &theme),
                theme.accent.jam
            );
            assert_eq!(
                target_kind_color(ParamTargetKind::Zone, &theme),
                theme.accent.focus
            );
            assert_eq!(
                target_kind_color(ParamTargetKind::Effect, &theme),
                theme.accent.modulation
            );
            assert_eq!(
                target_kind_color(ParamTargetKind::Out, &theme),
                theme.accent.playhead
            );
            assert_eq!(
                target_kind_color(ParamTargetKind::Send, &theme),
                theme.accent.warning_key
            );
            // Every ParamTargetKind maps to a semantic accent color and non-empty badge.
            for kind in ParamTargetKind::ALL {
                assert!(!kind.badge().is_empty());
                assert_ne!(
                    target_kind_color(kind, &theme),
                    theme.text.secondary,
                    "{kind:?} must map to a semantic accent color in {}",
                    theme.name
                );
            }
        }
    }

    fn sample_macros_view(selected_slot: usize, selected_binding: Option<usize>) -> MacrosDeckView {
        let slots = (0..8u8)
            .map(|i| {
                let bindings = if usize::from(i) == selected_slot {
                    (0..12)
                        .map(|b| MacroBindingView {
                            index: b,
                            target_kind: ParamTargetKind::Module,
                            target_name: format!("TargetParam{b:02}"),
                            min_norm: 0.1,
                            max_norm: 0.9,
                            inverted: false,
                            current_norm: 0.5,
                            current_display: "50%".into(),
                            min_display: "10%".into(),
                            max_display: "90%".into(),
                            selected: selected_binding == Some(b),
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                MacroSlotView {
                    index: i,
                    configured: true,
                    name: format!("Slot{}", i + 1),
                    value: 0.5,
                    effective_value: None,
                    driver_label: None,
                    live_value: false,
                    midi_badge: None,
                    learning: false,
                    active_edit: false,
                    selected: usize::from(i) == selected_slot,
                    bindings,
                }
            })
            .collect();
        MacrosDeckView {
            zoom: ListZoom::default(),
            strip_scroll: None,
            binding_scroll: None,
            slots,
            selected_index: selected_slot,
            selected_binding,
            active_count: 8,
            total_bindings: 12,
            recording: false,
        }
    }

    #[test]
    fn narrow_macros_deck_stays_single_horizontal_row_and_scrolls_to_selected_slot() {
        let theme = Theme::cadence_dark();
        let view = sample_macros_view(6, None); // M7 selected
        let mut dl = DisplayList::new(560.0, 420.0, 1.0);
        draw_macros(
            &mut dl,
            Rect::new(0.0, 0.0, 560.0, 420.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        // Visible M-slot labels must all share the exact same top Y coordinate (single 1D row!).
        let m_labels: Vec<_> = dl
            .base
            .texts
            .iter()
            .filter(|t| {
                t.text.starts_with('M')
                    && t.text.len() == 2
                    && t.text[1..].chars().all(|c| c.is_ascii_digit())
            })
            .collect();
        assert!(
            m_labels.len() >= 3 && m_labels.len() < 8,
            "expected horizontally scrolled subset of 8 slots at 560px, got {:?}",
            m_labels.iter().map(|t| &t.text).collect::<Vec<_>>()
        );
        assert!(
            m_labels.iter().any(|t| t.text == "M7"),
            "selected slot M7 must be scrolled into view"
        );
        let y0 = m_labels[0].rect.y;
        for lbl in &m_labels {
            assert!(
                (lbl.rect.y - y0).abs() < 0.5,
                "slot {} wrapped vertically (y={} vs y0={y0}); Macros strip must remain 1D horizontal",
                lbl.text,
                lbl.rect.y
            );
        }
        assert!(
            dl.base.texts.iter().any(|t| t.text == "◀")
                && dl.base.texts.iter().any(|t| t.text == "▶"),
            "horizontal scroll indicators must render when < 8 slots fit"
        );
    }

    #[test]
    fn compact_binding_retains_the_selected_target_and_its_value_without_overlap() {
        let mut view = sample_macros_view(0, Some(9));
        view.slots[0].bindings[9].inverted = true;
        for height in [148.0, 196.0] {
            let mut dl = DisplayList::new(320.0, height, 1.0);
            draw_macros(
                &mut dl,
                Rect::new(0.0, 0.0, 320.0, height),
                &view,
                true,
                UiModeKind::Normal,
                &Theme::cadence_dark(),
            );
            let selected = dl
                .hits()
                .find_target(HitTarget::Macros(MacroHit::BindingRow {
                    macro_index: 0,
                    binding_index: 9,
                }))
                .expect("selected binding");
            let in_row = dl
                .base
                .texts
                .iter()
                .filter(|text| !text.rect.intersect(selected.bounds).is_empty());
            let target = in_row
                .clone()
                .find(|t| t.text.contains("TargetParam09"))
                .expect("visible target");
            let value = in_row
                .clone()
                .find(|t| t.text == "50%")
                .expect("visible value");
            assert!(target.text.contains('↓'));
            assert!(target.rect.right() <= value.rect.x);
            assert!(selected.bounds.h >= 18.0);
        }
    }

    #[test]
    fn bindings_panel_scrolls_vertically_to_keep_selected_binding_visible() {
        let theme = Theme::cadence_dark();
        let view = sample_macros_view(0, Some(9)); // binding #10 selected out of 12
        let mut dl = DisplayList::new(980.0, 360.0, 1.0);
        draw_macros(
            &mut dl,
            Rect::new(0.0, 0.0, 980.0, 360.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(
            texts.iter().any(|t| t.contains("TargetParam09")),
            "selected binding #10 (TargetParam09) must be scrolled into view: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("TargetParam00")),
            "binding #1 (TargetParam00) should have scrolled above viewport: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("▲") && t.contains("of 12")),
            "vertical scroll status footer must render when bindings exceed viewport: {texts:?}"
        );
    }
}
