//! Horizontal Console Meter/Fader Strip drawer (`ConsoleStripView`, `g -> b`):
//! per-bus `PeakHold`, `hot`/`clipped` flags, fader throw, dynamics `GR` bar, pan, and width.

use crate::canvas::piano_roll::draw_drawer_shell;
use crate::display::{centered_window_start, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_norm_gauge, draw_pill, measure_pill_width, CardFrameSpec,
    NormGaugeSpec, PillStyle,
};
use crate::widgets::studio::{GrMeter, MeterOrientation, StereoMeter};
use cadence_app::view::prelude::{BusRole, CHANNEL_GAIN_UNITY_NORM};
use cadence_app::view::{BusStripView, ConsoleStripView};

fn role_badge(role: BusRole) -> &'static str {
    match role {
        BusRole::Group => "GRP",
        BusRole::Return => "RET",
        BusRole::Master => "MST",
    }
}

/// Render `ConsoleStripView` and return the screen-space `[x, y]` of the selected bus strip.
pub fn draw_console_strip_drawer(
    dl: &mut DisplayList,
    rect: Rect,
    cs: &ConsoleStripView,
    has_focus: bool,
    theme: &Theme,
) -> [f32; 2] {
    if rect.is_empty() {
        return rect.center();
    }
    dl.with_clip(rect, |dl| {
        let sel_name = cs
            .strips
            .get(cs.selected_bus)
            .map_or("None", |s| s.name.as_str());
        let meta = format!("{} buses · Selected: {}", cs.strips.len(), sel_name);
        let inner = draw_drawer_shell(
            dl,
            rect,
            "CONSOLE BRIDGE",
            "Bus Meter & Fader Strip",
            &meta,
            has_focus,
            theme,
        );
        if inner.is_empty() || cs.strips.is_empty() {
            return inner.center();
        }

        let min_strip_w = 148.0;
        let max_strip_w = 228.0;
        let gap = 10.0;
        let max_vis = (((inner.w + gap) / (min_strip_w + gap)).floor() as usize).max(1);
        let start = centered_window_start(cs.selected_bus, cs.strips.len(), max_vis);
        let vis_count = cs.strips.len().saturating_sub(start).min(max_vis).max(1);
        let strip_w = (((inner.w - gap * (vis_count - 1) as f32) / vis_count as f32)
            .min(max_strip_w))
        .max(112.0);

        let mut focal_anchor = inner.center();
        for (vi, strip) in cs.strips.iter().skip(start).take(vis_count).enumerate() {
            let sx = inner.x + vi as f32 * (strip_w + gap);
            let sr = Rect::new(sx, inner.y, strip_w, inner.h);
            if strip.selected {
                focal_anchor = sr.center();
            }
            draw_bus_strip_card(dl, sr, strip, theme);
        }

        focal_anchor
    })
}

fn draw_bus_strip_card(dl: &mut DisplayList, rect: Rect, strip: &BusStripView, theme: &Theme) {
    let is_master = strip.role == BusRole::Master;
    let role_col = match strip.role {
        BusRole::Master => theme.accent.focus,
        BusRole::Return => theme.accent.modulation,
        BusRole::Group => theme.accent.routing,
    };

    draw_card_frame(
        dl,
        rect,
        CardFrameSpec {
            fill_top: if strip.selected {
                theme.surface.selection
            } else {
                theme.surface.elevated
            },
            fill_bottom: theme.surface.recessed,
            border: if strip.clipped {
                theme.meter.clip
            } else if strip.selected {
                theme.focus_ring(theme.accent.edit)
            } else if is_master {
                theme.subtle_border(role_col)
            } else {
                theme.border.hairline
            },
            border_width: if strip.selected || strip.clipped {
                1.8
            } else {
                1.0
            },
            radius: theme.radii.panel,
            emissive: if strip.clipped {
                theme.glow.clip * 0.65
            } else if strip.selected {
                theme.glow.edit_border * 0.55
            } else {
                0.0
            },
            left_rail: Some(role_col),
            top_rail: None,
        },
        theme,
    );

    let inner = rect.inset(10.0, 7.0);
    if inner.is_empty() {
        return;
    }

    // 1. Header: Role pill + Name + M/S/CLIP badges.
    let hdr_h = 20.0;
    let mut rx = inner.right();
    let mut push_b = |txt: &str, mut st: PillStyle| {
        st.font_size = 9.5;
        st.pad_x = 4.0;
        let w = measure_pill_width(txt, st, theme);
        if rx - w > inner.x + 56.0 {
            rx -= w;
            draw_pill(
                dl,
                Rect::new(rx, inner.y + 1.0, w, hdr_h - 2.0),
                txt,
                st,
                theme,
            );
            rx -= 3.0;
        }
    };
    if strip.clipped {
        push_b(
            "CLIP",
            PillStyle::solid_accent(theme.meter.clip, theme.glow.clip * 0.5, theme),
        );
    } else if strip.hot {
        push_b("HOT", PillStyle::badge(theme.meter.hot, theme));
    }
    if strip.solo {
        push_b(
            "S",
            PillStyle::solid_accent(theme.accent.warning_key, 0.2, theme),
        );
    }
    if strip.muted {
        push_b("M", PillStyle::badge(theme.badges.bypass, theme));
    }
    let mut role_st = PillStyle::badge(role_col, theme);
    role_st.font_size = 9.5;
    role_st.pad_x = 4.5;
    let rw = measure_pill_width(role_badge(strip.role), role_st, theme);
    draw_pill(
        dl,
        Rect::new(inner.x, inner.y + 1.0, rw, hdr_h - 2.0),
        role_badge(strip.role),
        role_st,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(
            inner.x + rw + 5.0,
            inner.y,
            (rx - (inner.x + rw + 6.0)).max(20.0),
            hdr_h,
        ),
        &strip.name,
        theme.font.small,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );

    // 2. Vertical Input StereoMeter + Output StereoMeter + Fader + GR bridge in middle.
    let footer_h = 38.0;
    let col_lbl_h = 11.0;
    let bridge_y = inner.y + hdr_h + 4.0 + col_lbl_h;
    let bridge_h = (inner.bottom() - footer_h - bridge_y - 4.0).max(34.0);

    let in_meter_w = 15.0; // slim pre-fader L/R StereoMeter
    let out_meter_w = 24.0; // post-fader L/R StereoMeter with peak hold
    let fader_w = 18.0;
    let gr_w = 10.0;
    let cols_total = in_meter_w + out_meter_w + fader_w + gr_w + 18.0;
    let cx = inner.x + ((inner.w - cols_total) * 0.5).max(0.0);

    // Column micro-labels (`IN`, `OUT`, `FAD`, `GR`).
    let lbl_y = inner.y + hdr_h + 2.0;
    let in_x = cx;
    let out_x = in_x + in_meter_w + 5.0;
    let fx = out_x + out_meter_w + 7.0;
    let gx = fx + fader_w + 6.0;
    for (x, w, txt) in [
        (in_x, in_meter_w, "IN"),
        (out_x, out_meter_w, "OUT"),
        (fx, fader_w, "LVL"),
        (gx, gr_w + 4.0, "GR"),
    ] {
        draw_mono_text(
            dl,
            Rect::new(x - 2.0, lbl_y, w + 4.0, col_lbl_h),
            txt,
            8.5,
            false,
            theme.text.muted,
            TextAlign::Center,
            theme,
        );
    }

    // Pre-fader Input StereoMeter.
    StereoMeter::new(strip.input_peak_norm, strip.input_peak_hold_norm)
        .orientation(MeterOrientation::Vertical)
        .channel_gap(2.0)
        .draw(dl, Rect::new(in_x, bridge_y, in_meter_w, bridge_h), theme);

    // Post-fader Output StereoMeter with PeakHold, hot, and clip state.
    StereoMeter::new(strip.output_peak_norm, strip.peak_hold_norm)
        .hot(strip.hot)
        .clipped(strip.clipped)
        .orientation(MeterOrientation::Vertical)
        .channel_gap(3.0)
        .draw(dl, Rect::new(out_x, bridge_y, out_meter_w, bridge_h), theme);

    // Vertical Fader slot with unity `0 dB` (`0.75`) detent & fader cap.
    let f_rect = Rect::new(fx, bridge_y, fader_w, bridge_h);
    dl.panel(
        f_rect,
        theme.meter.track_bg,
        theme.border.subtle,
        3.0,
        1.0,
        0.0,
    );
    let unity_y = f_rect.bottom() - f_rect.h * CHANNEL_GAIN_UNITY_NORM;
    dl.fill(
        Rect::new(f_rect.x - 2.0, unity_y - 0.5, f_rect.w + 4.0, 1.0),
        theme.dimmed(theme.meter.zero_db, 0.55),
    );
    let cap_h = 8.0_f32.min(f_rect.h * 0.25);
    let cap_y = (f_rect.bottom() - f_rect.h * strip.gain_norm.clamp(0.0, 1.0) - cap_h * 0.5)
        .clamp(f_rect.y, f_rect.bottom() - cap_h);
    dl.panel(
        Rect::new(f_rect.x + 1.0, cap_y, f_rect.w - 2.0, cap_h),
        if strip.selected {
            theme.accent.edit
        } else {
            role_col
        },
        theme.text.primary,
        2.0,
        1.0,
        if strip.selected {
            theme.glow.edit_border * 0.4
        } else {
            0.0
        },
    );

    // Compressor / Limiter Gain-Reduction (`GR`) bar descending from top (`0..24 dB`).
    let gr_rect = Rect::new(gx, bridge_y, gr_w, bridge_h);
    GrMeter::new(strip.gr_db, strip.gr_hold_db)
        .orientation(MeterOrientation::Vertical)
        .draw(dl, gr_rect, theme);

    // 3. Footer: bipolar Pan & Width mini gauges + dB gain readout.
    let fy = inner.bottom() - footer_h;
    let half_w = ((inner.w - 8.0) * 0.5).max(20.0);
    draw_mono_text(
        dl,
        Rect::new(inner.x, fy - 2.0, half_w, 11.0),
        "PAN",
        9.0,
        false,
        theme.text.muted,
        TextAlign::Left,
        theme,
    );
    draw_mono_text(
        dl,
        Rect::new(inner.x + half_w + 8.0, fy - 2.0, half_w, 11.0),
        "WIDTH",
        9.0,
        false,
        theme.text.muted,
        TextAlign::Right,
        theme,
    );
    draw_norm_gauge(
        dl,
        Rect::new(inner.x, fy + 10.0, half_w, 5.5),
        NormGaugeSpec {
            base_norm: strip.pan_norm,
            effective_norm: strip.pan_norm,
            default_norm: Some(0.5),
            bipolar: true,
            accent: role_col,
            emissive: 0.0,
        },
        theme,
    );
    draw_norm_gauge(
        dl,
        Rect::new(inner.x + half_w + 8.0, fy + 10.0, half_w, 5.5),
        NormGaugeSpec {
            base_norm: strip.width_norm,
            effective_norm: strip.width_norm,
            default_norm: Some(0.5),
            bipolar: false,
            accent: theme.accent.modulation,
            emissive: 0.0,
        },
        theme,
    );

    draw_mono_text(
        dl,
        Rect::new(inner.x, fy + 18.0, inner.w, footer_h - 18.0),
        &strip.gain_label,
        theme.font.small,
        true,
        if strip.selected {
            theme.accent.edit
        } else {
            theme.text.primary
        },
        TextAlign::Center,
        theme,
    );
}
