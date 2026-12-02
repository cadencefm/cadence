//! Adaptive Zone / Drum Pad Strip Dock for `NodeBody::Split` (`SplitStripView`, `o` on `Split`):
//! renders each outgoing `WirePayload::Events(EventRoute)` pad/zone route with key range,
//! velocity window bar, choke group badge, transpose badge, mute state, and live hit LED.

use crate::canvas::piano_roll::draw_drawer_shell;
use crate::display::{centered_window_start, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_pill, measure_pill_width, CardFrameSpec, PillStyle,
};
use cadence_app::view::{SplitStripView, SplitZoneView};

/// Render `SplitStripView` and return the screen-space `[x, y]` of the selected zone pad.
pub fn draw_split_strip_drawer(
    dl: &mut DisplayList,
    rect: Rect,
    ss: &SplitStripView,
    has_focus: bool,
    theme: &Theme,
) -> [f32; 2] {
    if rect.is_empty() {
        return rect.center();
    }
    dl.with_clip(rect, |dl| {
        let sel_lbl = ss
            .zones
            .get(ss.selected_zone)
            .map(|z| format!("{} ({})", z.target_name, z.key_range_label))
            .unwrap_or_else(|| "No zones".into());
        let meta = format!("{} zones · Selected: {}", ss.zones.len(), sel_lbl);
        let inner = draw_drawer_shell(
            dl,
            rect,
            "SPLIT STRIP",
            &ss.title,
            &meta,
            has_focus,
            theme,
        );
        if inner.is_empty() {
            return rect.center();
        }

        if ss.zones.is_empty() {
            draw_mono_text(
                dl,
                inner,
                "No outgoing EventRoute zone wires connected — press [a] -> [l] on Cluster to attach pads",
                theme.font.body,
                false,
                theme.text.muted,
                TextAlign::Center,
                theme,
            );
            return inner.center();
        }

        let min_pad_w = 164.0;
        let max_pad_w = 240.0;
        let gap = 10.0;
        let max_vis = (((inner.w + gap) / (min_pad_w + gap)).floor() as usize).max(1);
        let start = centered_window_start(ss.selected_zone, ss.zones.len(), max_vis);
        let vis_count = ss.zones.len().saturating_sub(start).min(max_vis).max(1);
        let pad_w = (((inner.w - gap * (vis_count - 1) as f32) / vis_count as f32)
            .min(max_pad_w))
        .max(126.0);

        let mut focal_anchor = inner.center();
        for (vi, zone) in ss.zones.iter().skip(start).take(vis_count).enumerate() {
            let zx = inner.x + vi as f32 * (pad_w + gap);
            let zr = Rect::new(zx, inner.y, pad_w, inner.h);
            if zone.selected {
                focal_anchor = zr.center();
            }
            draw_split_zone_card(dl, zr, start + vi, zone, has_focus, theme);
        }

        focal_anchor
    })
}

fn draw_split_zone_card(
    dl: &mut DisplayList,
    rect: Rect,
    index: usize,
    zone: &SplitZoneView,
    has_focus: bool,
    theme: &Theme,
) {
    let base_col = if zone.muted {
        theme.badges.bypass
    } else {
        theme.track_color(index)
    };
    let hit_lit = !zone.muted && zone.activity > 0.02;
    let (fill_top, fill_bottom, default_border) =
        theme.card_surface(base_col, zone.selected, zone.selected && has_focus);
    let fill_top = if hit_lit {
        fill_top.mix(
            theme.accent.playhead,
            (zone.activity * 0.25).clamp(0.0, 0.28),
        )
    } else {
        fill_top
    };

    draw_card_frame(
        dl,
        rect,
        CardFrameSpec {
            fill_top,
            fill_bottom,
            border: if zone.selected {
                theme.focus_ring(if has_focus {
                    theme.accent.edit
                } else {
                    theme.accent.focus
                })
            } else if hit_lit {
                theme.accent.playhead
            } else {
                default_border
            },
            border_width: if zone.selected || hit_lit { 1.7 } else { 1.0 },
            radius: theme.radii.panel,
            emissive: if hit_lit {
                theme.glow.active_note * zone.activity * 0.75
            } else if zone.selected && has_focus {
                theme.glow.edit_border * 0.45
            } else {
                0.0
            },
            left_rail: Some(base_col),
            top_rail: None,
        },
        theme,
    );

    let inner = rect.inset(11.0, 8.0);
    if inner.is_empty() {
        return;
    }

    // 1. Header: Live hit LED + Key Range pill + Choke/Mute badges.
    let hdr_h = 20.0;
    let led_r = 9.0;
    let led_rect = Rect::new(inner.x, inner.y + (hdr_h - led_r) * 0.5, led_r, led_r);
    if hit_lit {
        dl.rounded_glow(
            led_rect,
            theme.accent.playhead,
            led_r * 0.5,
            theme.glow.playhead * (0.45 + 0.55 * zone.activity),
        );
    } else {
        dl.panel(
            led_rect,
            theme.surface.recessed,
            theme.border.hairline,
            led_r * 0.5,
            1.0,
            0.0,
        );
    }

    let mut key_st = if zone.muted {
        PillStyle::badge(theme.badges.bypass, theme)
    } else {
        PillStyle::badge(base_col, theme)
    };
    key_st.font_size = 10.0;
    key_st.pad_x = 5.5;
    let kw = measure_pill_width(&zone.key_range_label, key_st, theme);
    draw_pill(
        dl,
        Rect::new(inner.x + led_r + 6.0, inner.y + 1.0, kw, hdr_h - 2.0),
        &zone.key_range_label,
        key_st,
        theme,
    );

    let mut rx = inner.right();
    if zone.muted {
        let mut mst = PillStyle::solid_accent(theme.badges.bypass, 0.0, theme);
        mst.font_size = 9.0;
        mst.pad_x = 4.0;
        let mw = measure_pill_width("MUTE", mst, theme);
        rx -= mw;
        draw_pill(
            dl,
            Rect::new(rx, inner.y + 1.0, mw, hdr_h - 2.0),
            "MUTE",
            mst,
            theme,
        );
        rx -= 4.0;
    }
    if let Some(choke) = zone.choke_group {
        let lbl = format!("C{choke}");
        let mut cst = PillStyle::badge(theme.accent.warning_key, theme);
        cst.font_size = 9.0;
        cst.pad_x = 4.0;
        let cw = measure_pill_width(&lbl, cst, theme);
        if rx - cw > inner.x + led_r + kw + 12.0 {
            rx -= cw;
            draw_pill(
                dl,
                Rect::new(rx, inner.y + 1.0, cw, hdr_h - 2.0),
                &lbl,
                cst,
                theme,
            );
        }
    }

    // 2. Target name & kind subtitle.
    let title_y = inner.y + hdr_h + 7.0;
    draw_mono_text(
        dl,
        Rect::new(inner.x, title_y, inner.w, 18.0),
        &zone.target_name,
        theme.font.body,
        true,
        if zone.muted {
            theme.text.muted
        } else {
            theme.text.primary
        },
        TextAlign::Left,
        theme,
    );

    let sub_y = title_y + 18.0;
    let kind_line = if let Some(tr) = &zone.transpose_label {
        format!("{} · {tr}", zone.target_kind)
    } else {
        zone.target_kind.clone()
    };
    draw_mono_text(
        dl,
        Rect::new(inner.x, sub_y, inner.w, 15.0),
        &kind_line,
        10.5,
        false,
        theme.text.secondary,
        TextAlign::Left,
        theme,
    );

    // 3. Velocity window range bar (`low_vel .. high_vel`) + text label.
    let vel_y = (inner.bottom() - 28.0).max(sub_y + 18.0);
    draw_mono_text(
        dl,
        Rect::new(inner.x, vel_y, inner.w * 0.42, 12.0),
        "VEL",
        9.5,
        true,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(inner.x + inner.w * 0.42, vel_y, inner.w * 0.58, 12.0),
        &zone.vel_range_label,
        9.5,
        false,
        theme.text.secondary,
        TextAlign::Right,
        theme,
    );

    let bar_rect = Rect::new(inner.x, vel_y + 15.0, inner.w, 8.0);
    dl.panel(
        bar_rect,
        theme.meter.track_bg,
        theme.border.subtle,
        3.0,
        1.0,
        0.0,
    );
    let inner_bar = bar_rect.inset(1.0, 1.0);
    let lo = zone.low_vel.clamp(0.0, 1.0);
    let hi = zone.high_vel.clamp(lo, 1.0);
    let vx = inner_bar.x + inner_bar.w * lo;
    let vw = (inner_bar.w * (hi - lo)).max(3.0);
    dl.rounded_glow(
        Rect::new(vx, inner_bar.y, vw.min(inner_bar.right() - vx), inner_bar.h),
        if zone.muted {
            theme.dimmed(theme.badges.bypass, 0.55)
        } else {
            base_col
        },
        2.0,
        if hit_lit {
            theme.glow.active_note * 0.45
        } else {
            0.0
        },
    );
}
