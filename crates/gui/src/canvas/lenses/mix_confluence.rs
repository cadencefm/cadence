//! `SoundstageMacro` Lens (`Master Out` Spatial Soundstage Console, `Group` / `Return` Bus
//! Confluence Sub-Graph, `Macro` Fan-Out Topology, and `Split` Key-Range / Pad Matrix).

use super::chrome::{
    draw_dashed_line, draw_empty_state_card, draw_pill_tether, draw_y_axis_ticks,
    place_non_overlapping_pill,
};
use super::geometry::{
    BusHubArcLayout, MasterSoundstageLayout, LENS_COLUMN_GAP_PX, MAX_MIDI_PITCH,
};
use super::mix_primitives::{
    bus_channel_accent, draw_calibrated_lr_meters, draw_confluence_bezier_stream,
    draw_dashed_quad_filament, draw_dial_arc, draw_living_stereo_medallion, draw_ms_badges,
    draw_vertical_fader, format_pan_short, MEDALLION_CORE_BASE_R_PX, MEDALLION_CORE_SEL_R_PX,
    MEDALLION_MIN_SEP_PX,
};
use super::LensAnchorRegistry;
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::eval_cubic_bezier;
use crate::widgets::primitives::{
    draw_meter_bar, draw_mono_text_ui, draw_norm_gauge, draw_pill_ui, measure_pill_width_ui,
    mono_text_width_ui, MeterBarSpec, NormGaugeSpec, PillStyle,
};
use crate::widgets::studio::{GrMeter, MeterOrientation};
use cadence_app::sheet::pluralize;
use cadence_app::view::prelude::{BusRole, LensHandle, NodeId, CHANNEL_GAIN_UNITY_NORM};
use cadence_app::view::{
    meter_db_scale_ticks, BusFeederView, BusInsertBadgeView, BusSendView, BusStripMixView,
    MacroTargetView, MasterAuxSendArcView, SoundstageMacroLensView, SplitZoneView,
};
use std::collections::BTreeMap;
use std::f32::consts::PI;

const BUS_MULTI_COL_FEEDER_THRESHOLD: usize = 6;

struct BusLensParams<'a> {
    node_id: NodeId,
    role: BusRole,
    controls_hint: &'a str,
    gain_norm: f32,
    gain_label: &'a str,
    pan_norm: f32,
    width_norm: f32,
    muted: bool,
    solo: bool,
    peak_norm: [f32; 2],
    peak_hold_norm: [f32; 2],
    hot: bool,
    clipped: bool,
    gr_db: f32,
    gr_hold_db: f32,
    ceiling_db: f32,
    stereo_correlation: f32,
    master_selected: bool,
    destination_label: Option<&'a str>,
    sends: &'a [BusSendView],
    bus_strips: &'a [BusStripMixView],
    feeders: &'a [BusFeederView],
    inserts: &'a [BusInsertBadgeView],
    aux_send_arcs: &'a [MasterAuxSendArcView],
    bus_feeder_counts: &'a BTreeMap<NodeId, usize>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_soundstage_macro_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &SoundstageMacroLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    match v {
        SoundstageMacroLensView::Bus {
            node_id,
            role,
            controls_hint,
            gain_norm,
            gain_label,
            pan_norm,
            width_norm,
            muted,
            solo,
            peak_norm,
            peak_hold_norm,
            hot,
            clipped,
            gr_db,
            gr_hold_db,
            ceiling_db,
            stereo_correlation,
            master_selected,
            destination_label,
            sends,
            bus_strips,
            feeders,
            inserts,
            aux_send_arcs,
            bus_feeder_counts,
        } => {
            let p = BusLensParams {
                node_id: *node_id,
                role: *role,
                controls_hint,
                gain_norm: *gain_norm,
                gain_label,
                pan_norm: *pan_norm,
                width_norm: *width_norm,
                muted: *muted,
                solo: *solo,
                peak_norm: *peak_norm,
                peak_hold_norm: *peak_hold_norm,
                hot: *hot,
                clipped: *clipped,
                gr_db: *gr_db,
                gr_hold_db: *gr_hold_db,
                ceiling_db: *ceiling_db,
                stereo_correlation: *stereo_correlation,
                master_selected: *master_selected,
                destination_label: destination_label.as_deref(),
                sends,
                bus_strips,
                feeders,
                inserts,
                aux_send_arcs,
                bus_feeder_counts,
            };
            if *role == BusRole::Master {
                draw_master_soundstage_console(dl, body, &p, anchors, ui, theme)
            } else {
                draw_bus_confluence_strip(dl, body, &p, accent, anchors, ui, theme)
            }
        }
        SoundstageMacroLensView::Macro {
            base_norm,
            effective_norm,
            bipolar,
            value_label,
            upstream_sources,
            targets,
            ..
        } => draw_macro_topology(
            dl,
            body,
            *base_norm,
            *effective_norm,
            *bipolar,
            value_label,
            upstream_sources,
            targets,
            anchors,
            ui,
            theme,
        ),
        SoundstageMacroLensView::Split { zones, .. } => {
            draw_split_zone_matrix(dl, body, zones, accent, anchors, ui, theme)
        }
    }
}

fn draw_bus_top_readout_strip(
    dl: &mut DisplayList,
    top_strip: Rect,
    p: &BusLensParams<'_>,
    role_col: Color,
    extra_pill: Option<String>,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let pan_signed = (p.pan_norm * 2.0 - 1.0).clamp(-1.0, 1.0);
    let pan_str = format!("Pan {}", format_pan_short(pan_signed));
    let role_badge = match p.role {
        BusRole::Master => "MASTER SOUNDSTAGE & CONFLUENCE",
        BusRole::Group => "GROUP BUS CONFLUENCE",
        BusRole::Return => "FX RETURN CONFLUENCE",
    };

    let (status_lbl, status_col) = if p.clipped {
        ("!CLIP", theme.meter.clip)
    } else if p.hot {
        ("HOT (>0 dBFS)", theme.meter.hot)
    } else {
        ("HEADROOM OK", theme.meter.mid)
    };
    let mut s_st = PillStyle::solid_accent(status_col, 0.12, theme);
    s_st.font_size = ui.font.micro;
    s_st.pad_x = 8.0;
    s_st.radius = 10.0;
    let sw = measure_pill_width_ui(status_lbl, s_st, ui);
    let status_x = top_strip.right() - sw;
    draw_pill_ui(
        dl,
        Rect::new(status_x, top_strip.y + 3.0, sw, 19.0),
        status_lbl,
        s_st,
        ui,
    );

    let mut pills: Vec<(String, Color, bool)> = vec![
        (role_badge.to_string(), role_col, true),
        (format!("Gain {}", p.gain_label), theme.text.primary, false),
        (pan_str, theme.text.secondary, false),
        (
            format!("Width {:.0}%", p.width_norm * 200.0),
            theme.text.secondary,
            false,
        ),
        (p.controls_hint.to_string(), role_col, false),
    ];
    if let Some(extra) = extra_pill {
        pills.push((extra, theme.accent.edit, false));
    }

    let mut sx = top_strip.x;
    for (lbl, col, filled) in pills {
        let mut st = if filled {
            PillStyle::solid_accent(col, 0.14, theme)
        } else {
            PillStyle::subtle(theme)
        };
        st.font_size = ui.font.caption;
        st.pad_x = 8.0;
        st.radius = 10.5;
        if !filled {
            st.fill = theme.starfield.card_fill;
            st.border = theme.starfield.glass_border.with_alpha(0.55);
            st.text_color = col;
        }
        let pw = measure_pill_width_ui(&lbl, st, ui);
        if sx + pw > status_x - 8.0 {
            break;
        }
        draw_pill_ui(dl, Rect::new(sx, top_strip.y + 2.0, pw, 21.0), &lbl, st, ui);
        sx += pw + 6.0;
    }
}

/// `Master Out` Lens — full-height spatial soundstage & signal confluence console:
/// - Left (~66%): 2D `Pan × Gain dB` field with stereo medallions, curved Aux Send filaments,
///   inline insert pills, and Bezier confluence streams flowing into the `Master ∑` portal.
/// - Right (~34%): Calibrated `Master Out Core` (`+6..-48 dBFS` L/R meters, unity-detented fader,
///   stereo phase correlation `-1..+1`, Master Limiter GR/ceiling, and Master inline inserts).
fn draw_master_soundstage_console(
    dl: &mut DisplayList,
    body: Rect,
    p: &BusLensParams<'_>,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let role_col = theme.accent.playhead;
    let _master_node_id = p.node_id;
    let layout = MasterSoundstageLayout::compute(body);
    let stage_rect = layout.stage_rect;
    let field = layout.field;
    let corridor_rect = layout.corridor_rect;
    let confl_w = layout.confl_w;
    let portal_x = layout.portal_x;
    let portal_cy = layout.portal_cy;
    let master_panel = layout.master_panel;

    let sel_summary = p
        .bus_strips
        .iter()
        .find(|b| b.selected)
        .map(|b| format!("Selected: {}", b.name))
        .or_else(|| {
            p.bus_strips
                .iter()
                .flat_map(|b| b.inserts.iter())
                .chain(p.inserts.iter())
                .find(|ins| ins.selected)
                .map(|ins| format!("Selected: {}", ins.name))
        })
        .unwrap_or_else(|| "Selected: Master Out".to_string());
    draw_bus_top_readout_strip(
        dl,
        layout.top_strip,
        p,
        role_col,
        Some(sel_summary),
        ui,
        theme,
    );

    // 1. Left (~66%): 2D Spatial Soundstage & Signal Confluence Field.
    dl.quad_full(
        stage_rect,
        QuadStyle {
            color_top: theme.starfield.hero_plot_bg,
            color_bottom: theme.surface.recessed,
            radius: 11.0,
            border_color: theme.starfield.glass_border.with_alpha(0.58),
            border_width: 1.0,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );

    let stage_hdr = Rect::new(
        stage_rect.x + 14.0,
        stage_rect.y + 7.0,
        stage_rect.w - 28.0,
        15.0,
    );
    draw_mono_text_ui(
        dl,
        stage_hdr,
        &format!(
            "SPATIAL SOUNDSTAGE & CONFLUENCE ({} UPSTREAM BUSES)",
            p.bus_strips.len()
        ),
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    draw_mono_text_ui(
        dl,
        stage_hdr,
        "Pan L..R × Gain dB · Streams → Master ∑",
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Right,
        ui,
    );

    let center_x = field.center()[0];
    let portal_glow_r = (field.h * 0.34).clamp(64.0, 148.0);
    dl.with_clip(stage_rect.inset(1.0, 1.0), |dl| {
        dl.quad(
            Rect::new(
                portal_x - portal_glow_r,
                portal_cy - portal_glow_r,
                portal_glow_r * 2.0,
                portal_glow_r * 2.0,
            ),
            QuadStyle::radial_glow(role_col.with_alpha(0.12), portal_glow_r, 0.0),
        );
    });

    draw_y_axis_ticks(
        dl,
        field,
        stage_rect.x + 4.0,
        28.0,
        &meter_db_scale_ticks(),
        ui,
        theme,
    );
    for (frac, lbl) in [
        (0.0_f32, "L100"),
        (0.25, "L50"),
        (0.50, "C"),
        (0.75, "R50"),
        (1.00, "R100"),
    ] {
        let gx = field.x + field.w * frac;
        let is_center = (frac - 0.50).abs() < 0.01;
        if is_center {
            draw_dashed_line(
                dl,
                [gx, field.y],
                [gx, field.bottom()],
                1.0,
                theme.border.grid_bar.with_alpha(0.62),
                4.5,
                4.5,
            );
        } else {
            dl.fill(
                Rect::new(gx, field.y, 1.0, field.h),
                theme.border.grid_step.with_alpha(0.38),
            );
        }
        draw_mono_text_ui(
            dl,
            Rect::new(gx - 18.0, field.bottom() + 4.0, 36.0, 13.0),
            lbl,
            ui.font.nano,
            is_center,
            if is_center {
                theme.text.secondary
            } else {
                theme.text.muted
            },
            TextAlign::Center,
            ui,
        );
    }

    draw_dashed_line(
        dl,
        [corridor_rect.x, field.y + 6.0],
        [corridor_rect.x, field.bottom() - 6.0],
        0.9,
        theme.border.grid_step.with_alpha(0.45),
        3.0,
        5.0,
    );

    let n_buses = p.bus_strips.len();
    let mut focal = [center_x, portal_cy];

    if n_buses == 0 {
        draw_empty_state_card(
            dl,
            field,
            "No upstream Group or Return buses wired into Master Out yet",
            false,
            ui,
            theme,
        );
    }

    let min_ox = field.x + 22.0_f32.min(field.w * 0.10);
    let max_ox = (field.right() - 22.0_f32.min(field.w * 0.10)).max(min_ox);
    let min_oy = (stage_rect.y + 24.0).min(field.y);
    let max_oy = (stage_rect.bottom() - 22.0).max(field.bottom());

    let true_coords: Vec<[f32; 2]> = p
        .bus_strips
        .iter()
        .map(|strip| layout.pan_gain_to_xy(strip.pan, strip.gain_norm))
        .collect();

    let mut y_rank_order: Vec<usize> = (0..n_buses).collect();
    y_rank_order.sort_by(|&a, &b| {
        true_coords[a][1]
            .total_cmp(&true_coords[b][1])
            .then_with(|| a.cmp(&b))
    });
    let mut seed_dx = vec![0.0_f32; n_buses];
    for (rank, &idx) in y_rank_order.iter().enumerate() {
        if rank > 0 {
            let mag = rank.div_ceil(2) as f32 * 0.75;
            seed_dx[idx] = if rank % 2 == 1 { -mag } else { mag };
        }
    }

    let mut med_centers: Vec<[f32; 2]> = (0..n_buses)
        .map(|idx| {
            [
                (true_coords[idx][0] + seed_dx[idx]).clamp(min_ox, max_ox),
                true_coords[idx][1],
            ]
        })
        .collect();

    for iter in 0..24 {
        if iter < 12 {
            for idx in 0..n_buses {
                let target_x = true_coords[idx][0].clamp(min_ox, max_ox);
                med_centers[idx][0] += (target_x - med_centers[idx][0]) * 0.14;
            }
        }
        for pos_a in 0..n_buses {
            let i = y_rank_order[pos_a];
            for &j in &y_rank_order[(pos_a + 1)..] {
                let dy = med_centers[j][1] - med_centers[i][1];
                if dy.abs() >= MEDALLION_MIN_SEP_PX {
                    continue;
                }
                let req_dx = (MEDALLION_MIN_SEP_PX * MEDALLION_MIN_SEP_PX - dy * dy)
                    .max(0.0)
                    .sqrt();
                let dx = med_centers[j][0] - med_centers[i][0];
                if dx.abs() < req_dx {
                    let overlap = req_dx - dx.abs() + 0.5;
                    let dir = if dx.abs() > 1e-3 {
                        dx.signum()
                    } else if seed_dx[j] >= seed_dx[i] {
                        1.0
                    } else {
                        -1.0
                    };
                    let next_i = med_centers[i][0] - dir * overlap * 0.5;
                    let next_j = med_centers[j][0] + dir * overlap * 0.5;
                    let clamped_i = next_i.clamp(min_ox, max_ox);
                    let clamped_j = next_j.clamp(min_ox, max_ox);
                    let rem_i = next_i - clamped_i;
                    let rem_j = next_j - clamped_j;
                    med_centers[i][0] = (clamped_i - rem_j).clamp(min_ox, max_ox);
                    med_centers[j][0] = (clamped_j - rem_i).clamp(min_ox, max_ox);
                }
            }
        }
    }

    for pos_a in 0..n_buses {
        let i = y_rank_order[pos_a];
        for &j in &y_rank_order[(pos_a + 1)..] {
            let dx = med_centers[j][0] - med_centers[i][0];
            let dy = med_centers[j][1] - med_centers[i][1];
            if dx.hypot(dy) < MEDALLION_MIN_SEP_PX * 0.88 {
                let sign = if dy >= 0.0 { 1.0 } else { -1.0 };
                med_centers[i][1] = (med_centers[i][1] - sign * 1.5)
                    .clamp(true_coords[i][1] - 3.0, true_coords[i][1] + 3.0)
                    .clamp(min_oy, max_oy);
                med_centers[j][1] = (med_centers[j][1] + sign * 1.5)
                    .clamp(true_coords[j][1] - 3.0, true_coords[j][1] + 3.0)
                    .clamp(min_oy, max_oy);
            }
        }
    }

    let mut y_order: Vec<usize> = (0..n_buses).collect();
    y_order.sort_by(|&a, &b| {
        med_centers[a][1]
            .total_cmp(&med_centers[b][1])
            .then_with(|| med_centers[a][0].total_cmp(&med_centers[b][0]))
    });
    let portal_span_h = (field.h * 0.54).clamp(64.0, 210.0);
    let portal_top_y = portal_cy - portal_span_h * 0.5;
    let mut portal_targets = vec![[portal_x, portal_cy]; n_buses];
    for (rank, &b_idx) in y_order.iter().enumerate() {
        let frac = if n_buses <= 1 {
            0.5
        } else {
            rank as f32 / (n_buses - 1) as f32
        };
        portal_targets[b_idx] = [portal_x - 6.0, portal_top_y + portal_span_h * frac];
    }

    let obstacles: Vec<Rect> = med_centers
        .iter()
        .map(|&[ox, oy]| Rect::new(ox - 27.0, oy - 27.0, 54.0, 58.0))
        .collect();
    let mut placed_pills: Vec<Rect> = Vec::new();
    let pill_safe_bounds = Rect::new(
        field.x + 2.0,
        field.y + 2.0,
        (portal_x - field.x - 16.0).max(40.0),
        (field.h - 4.0).max(24.0),
    );

    struct PendingInsertPill {
        strip_idx: usize,
        ins_idx: usize,
        rect: Rect,
        stream_pt: [f32; 2],
        label: String,
        col: Color,
        selected: bool,
        bypassed: bool,
    }
    let mut pending_inserts: Vec<PendingInsertPill> = Vec::new();

    for (idx, (strip, &[ox, oy])) in p.bus_strips.iter().zip(med_centers.iter()).enumerate() {
        let col = bus_channel_accent(strip.role, idx, theme);
        let peak = strip.peak_l.max(strip.peak_r).clamp(0.0, 1.0);
        let core_r = if strip.selected {
            MEDALLION_CORE_SEL_R_PX
        } else {
            MEDALLION_CORE_BASE_R_PX
        };
        let p0 = [ox + core_r + 7.5, oy];
        let p1 = portal_targets[idx];
        let span_x = (p1[0] - p0[0]).max(32.0);
        let c0 = [p0[0] + span_x * 0.42, p0[1] + (p1[1] - p0[1]) * 0.22];
        let c1 = [p1[0] - span_x * 0.36, p1[1]];
        let any_ins_sel = strip.inserts.iter().any(|i| i.selected);
        draw_confluence_bezier_stream(
            dl,
            p0,
            c0,
            c1,
            p1,
            if strip.muted {
                theme.badges.bypass
            } else {
                col
            },
            peak,
            strip.selected || any_ins_sel,
            strip.muted,
        );

        for (ins_idx, ins) in strip.inserts.iter().take(2).enumerate() {
            let t = if strip.inserts.len() == 1 {
                0.68
            } else {
                0.52 + ins_idx as f32 * 0.24
            };
            let [sx, sy] = eval_cubic_bezier(p0, c0, c1, p1, t);
            let ins_txt = if ins.bypassed {
                format!("{} · BYP", trim_label(&ins.name, 12))
            } else if ins.gr_db > 0.1 {
                format!("{} · GR -{:.1}dB", trim_label(&ins.name, 11), ins.gr_db)
            } else {
                trim_label(&ins.name, 16)
            };
            let icol = if ins.bypassed {
                theme.badges.bypass
            } else if ins.gr_db > 0.25 {
                theme.meter.gr
            } else {
                col.mix(theme.accent.focus, 0.45)
            };
            let iw =
                (mono_text_width_ui(&ins_txt, ui.font.nano, ui) + 14.0).clamp(64.0, confl_w + 34.0);
            let ih = (ui.line_height(ui.font.nano) + 6.0).round().max(19.0);
            let min_ix = (field.x + 20.0).min(corridor_rect.x - 16.0);
            let ins_bounds = Rect::new(
                min_ix,
                field.y + 4.0,
                (portal_x - min_ix - 10.0).max(iw),
                (field.h - 8.0).max(ih),
            );
            let base_ix = sx - iw * 0.5;
            let base_iy = sy - ih * 0.5;
            let candidates: Vec<(f32, f32)> = (0..8_usize)
                .map(|step| {
                    let dy = if step == 0 {
                        0.0
                    } else if step % 2 == 1 {
                        -((step.div_ceil(2) as f32) * (ih + 4.0))
                    } else {
                        (step / 2) as f32 * (ih + 4.0)
                    };
                    (base_ix, base_iy + dy)
                })
                .collect();
            let irect = place_non_overlapping_pill(
                (iw, ih),
                [sx, sy],
                &candidates,
                ins_bounds,
                &obstacles,
                &placed_pills,
            );
            placed_pills.push(irect);
            pending_inserts.push(PendingInsertPill {
                strip_idx: idx,
                ins_idx,
                rect: irect,
                stream_pt: [sx, sy],
                label: ins_txt,
                col: icol,
                selected: ins.selected,
                bypassed: ins.bypassed,
            });
        }
    }

    let portal_pill_h = (portal_span_h + 26.0).clamp(78.0, field.h * 0.72);
    let portal_rect = Rect::new(
        portal_x - 12.0,
        portal_cy - portal_pill_h * 0.5,
        12.0,
        portal_pill_h,
    );
    dl.quad_full(
        portal_rect,
        QuadStyle {
            color_top: role_col.with_alpha(0.32),
            color_bottom: theme.tint_surface(role_col, 0.24),
            radius: 6.0,
            border_color: role_col.with_alpha(0.85),
            border_width: 1.25,
            emissive: 0.22,
            hatch_period: 0.0,
        },
    );
    for &[px_t, py_t] in &portal_targets {
        dl.quad(
            Rect::new(px_t - 2.5, py_t - 2.5, 5.0, 5.0),
            QuadStyle::solid(role_col.brighten(0.25)).with_radius(2.5),
        );
    }

    // Pre-solve Pass 4 medallion label pill positions BEFORE Pass 2 aux-send pills so bus names
    // always claim unobstructed prime positions and aux-send badges route cleanly into open sky!
    struct PendingMedallionLabel {
        idx: usize,
        origin: [f32; 2],
        outer_r: f32,
        rect: Rect,
        text: String,
        col: Color,
        style: PillStyle,
    }
    let mut pending_med_labels: Vec<PendingMedallionLabel> = Vec::with_capacity(p.bus_strips.len());
    for (idx, (strip, &[ox, oy])) in p.bus_strips.iter().zip(med_centers.iter()).enumerate() {
        let base_col = bus_channel_accent(strip.role, idx, theme);
        let col = if strip.muted {
            theme.badges.bypass
        } else {
            base_col
        };
        let outer_r = (if strip.selected {
            MEDALLION_CORE_SEL_R_PX
        } else {
            MEDALLION_CORE_BASE_R_PX
        }) + 8.5;
        let pill_txt = format!("{} · {}", trim_label(&strip.name, 13), strip.gain_label);
        let mut lbl_st = PillStyle::subtle(theme);
        lbl_st.font_size = ui.font.nano;
        lbl_st.pad_x = 6.5;
        lbl_st.radius = 8.5;
        lbl_st.fill = if strip.selected {
            theme.tint_surface(col, 0.34)
        } else {
            theme.starfield.card_fill
        };
        lbl_st.border = col.with_alpha(if strip.selected { 0.95 } else { 0.50 });
        lbl_st.border_width = if strip.selected { 1.3 } else { 1.0 };
        lbl_st.text_color = if strip.selected {
            theme.text.primary
        } else {
            theme.text.secondary
        };
        lbl_st.bold = strip.selected;
        let lw = measure_pill_width_ui(&pill_txt, lbl_st, ui);
        let lh = (ui.line_height(ui.font.nano) + 5.0).round().max(17.0);

        let gap_above = outer_r + 5.0;
        let gap_below = outer_r + 13.0;
        let gap_side = outer_r + 12.0;
        let candidates: [(f32, f32); 10] = [
            (ox - lw * 0.5, oy - gap_above - lh),
            (ox - lw * 0.5, oy + gap_below),
            (ox - lw - gap_side, oy - lh * 0.5),
            (ox + gap_side, oy - lh * 0.5),
            (ox - lw * 0.85, oy - gap_above - lh - 12.0),
            (ox - lw * 0.15, oy - gap_above - lh - 12.0),
            (ox - lw * 0.85, oy + gap_below + 12.0),
            (ox - lw * 0.15, oy + gap_below + 12.0),
            (ox - lw * 0.5, oy - gap_above - lh * 2.0 - 12.0),
            (ox - lw * 0.5, oy + gap_below + lh + 12.0),
        ];
        let best_lr = place_non_overlapping_pill(
            (lw, lh),
            [ox, oy],
            &candidates,
            pill_safe_bounds,
            &obstacles,
            &placed_pills,
        );
        placed_pills.push(best_lr);
        pending_med_labels.push(PendingMedallionLabel {
            idx,
            origin: [ox, oy],
            outer_r,
            rect: best_lr,
            text: pill_txt,
            col,
            style: lbl_st,
        });
    }

    // Pass 2: Curved dashed Aux Send filaments (`p.aux_send_arcs`) with non-overlapping percentage pills.
    for (arc_ord, arc) in p.aux_send_arcs.iter().enumerate() {
        let Some(from_idx) = p
            .bus_strips
            .iter()
            .position(|b| b.node_id == arc.from_bus_id)
        else {
            continue;
        };
        let Some(to_idx) = p
            .bus_strips
            .iter()
            .position(|b| b.node_id == arc.to_return_id)
        else {
            continue;
        };
        if from_idx == to_idx {
            continue;
        }
        let a = med_centers[from_idx];
        let b = med_centers[to_idx];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let dist = dx.hypot(dy).max(1.0);
        let ux = dx / dist;
        let uy = dy / dist;
        let p0 = [a[0] + ux * 23.0, a[1] + uy * 23.0];
        let p2 = [b[0] - ux * 23.0, b[1] - uy * 23.0];
        let mid = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5];
        let bow = (dist * 0.34 + 28.0 + (arc_ord as f32) * 16.0).clamp(34.0, 78.0);
        let normal_sign = if arc_ord % 2 == 0 { 1.0 } else { -1.0 };
        let ctrl = [
            mid[0] - uy * bow * normal_sign,
            (mid[1] + ux * bow * normal_sign).clamp(field.y + 8.0, field.bottom() - 8.0),
        ];
        let send_col = if arc.muted {
            theme.badges.bypass
        } else {
            theme.accent.modulation
        };
        let from_sel = p.bus_strips[from_idx].selected || p.bus_strips[to_idx].selected;
        draw_dashed_quad_filament(dl, p0, ctrl, p2, send_col, from_sel, arc.muted);

        let apex = [
            0.25 * p0[0] + 0.50 * ctrl[0] + 0.25 * p2[0],
            0.25 * p0[1] + 0.50 * ctrl[1] + 0.25 * p2[1],
        ];
        let mode_str = if arc.muted {
            "MUTE"
        } else if arc.pre_fader {
            "PRE"
        } else {
            "POST"
        };
        let send_txt = format!("{:.0}% {mode_str}", arc.amount_norm.clamp(0.0, 1.0) * 100.0);
        let mut sst = PillStyle::subtle(theme);
        sst.font_size = ui.font.nano;
        sst.pad_x = 5.5;
        sst.radius = 7.5;
        sst.fill = theme.surface.overlay.with_alpha(0.93);
        sst.border = send_col.with_alpha(0.75);
        sst.text_color = send_col;
        sst.bold = true;
        let sw = measure_pill_width_ui(&send_txt, sst, ui);
        let sh = (ui.line_height(ui.font.nano) + 4.0).round().max(15.0);
        let bx = apex[0] - sw * 0.5;
        let by = apex[1] - sh * 0.5;
        let arc_candidates: [(f32, f32); 12] = [
            (bx, by),
            (bx, by + normal_sign * 18.0),
            (bx, by + normal_sign * 34.0),
            (bx - 30.0, by + normal_sign * 18.0),
            (bx + 30.0, by + normal_sign * 18.0),
            (bx, by - normal_sign * 22.0),
            (bx - 42.0, by),
            (bx + 42.0, by),
            (bx - 48.0, by - normal_sign * 20.0),
            (bx + 48.0, by - normal_sign * 20.0),
            (bx, by + normal_sign * 52.0),
            (bx, by - normal_sign * 42.0),
        ];
        let best_srect = place_non_overlapping_pill(
            (sw, sh),
            apex,
            &arc_candidates,
            pill_safe_bounds,
            &obstacles,
            &placed_pills,
        );
        draw_pill_tether(
            dl,
            apex,
            0.0,
            best_srect,
            9.0,
            true,
            send_col.with_alpha(0.55),
        );
        draw_pill_ui(dl, best_srect, &send_txt, sst, ui);
        placed_pills.push(best_srect);
    }

    // Tethered inline insert pills (`LENS_HANDLE_BUS_INSERT`).
    for pi in pending_inserts {
        draw_pill_tether(
            dl,
            pi.stream_pt,
            0.0,
            pi.rect,
            10.0,
            false,
            pi.col.with_alpha(0.55),
        );
        dl.quad_full(
            pi.rect,
            QuadStyle {
                color_top: if pi.selected {
                    theme.tint_surface(pi.col, 0.40)
                } else {
                    theme.surface.overlay.with_alpha(0.94)
                },
                color_bottom: theme.surface.recessed.with_alpha(0.95),
                radius: 6.0,
                border_color: if pi.selected {
                    theme.focus_ring(pi.col)
                } else {
                    pi.col.with_alpha(0.72)
                },
                border_width: if pi.selected { 1.5 } else { 1.05 },
                emissive: if pi.selected { 0.28 } else { 0.06 },
                hatch_period: 0.0,
            },
        );
        draw_mono_text_ui(
            dl,
            pi.rect.inset(4.0, 0.0),
            &pi.label,
            ui.font.nano,
            true,
            if pi.bypassed {
                theme.text.muted
            } else if pi.selected {
                theme.text.primary
            } else {
                pi.col.brighten(0.18)
            },
            TextAlign::Center,
            ui,
        );
        let ins_handle = LensHandle::BusInsert {
            strip: Some(pi.strip_idx),
            insert: pi.ins_idx,
        };
        dl.push_hit(HitTarget::LensHandle(ins_handle), HitShape::Rect(pi.rect));
        anchors.record_rect(ins_handle, pi.rect);
        if pi.selected {
            focal = pi.rect.center();
        }
    }

    // Pass 3: True-coordinate pin dots + Stereo Mix Medallions (`0..n_buses`).
    for (idx, (strip, &[ox, oy])) in p.bus_strips.iter().zip(med_centers.iter()).enumerate() {
        let base_col = bus_channel_accent(strip.role, idx, theme);
        let pin_col = if strip.muted {
            theme.badges.bypass
        } else {
            base_col
        };
        let core_r = if strip.selected {
            MEDALLION_CORE_SEL_R_PX
        } else {
            MEDALLION_CORE_BASE_R_PX
        };
        let [true_x, true_y] = true_coords[idx];
        let pin_x = true_x.clamp(field.x, field.right());
        if (ox - pin_x).abs() > 6.0 {
            let outer_r = core_r + 8.5;
            let rim_x = if ox > pin_x {
                (ox - outer_r).max(pin_x)
            } else {
                (ox + outer_r).min(pin_x)
            };
            draw_dashed_line(
                dl,
                [pin_x, true_y],
                [rim_x, oy],
                1.15,
                pin_col.with_alpha(0.55),
                3.5,
                3.0,
            );
            dl.quad(
                Rect::new(pin_x - 5.5, true_y - 5.5, 11.0, 11.0),
                QuadStyle::radial_glow(pin_col.with_alpha(0.32), 5.5, 0.0),
            );
            dl.quad(
                Rect::new(pin_x - 2.5, true_y - 2.5, 5.0, 5.0),
                QuadStyle::solid(pin_col.with_alpha(0.94))
                    .with_radius(2.5)
                    .with_border(theme.starfield.hero_plot_bg, 0.85),
            );
        }

        let fcount = p
            .bus_feeder_counts
            .get(&strip.node_id)
            .copied()
            .unwrap_or(0);
        let center_tag = if strip.role == BusRole::Return && fcount == 0 {
            "RET".to_string()
        } else {
            format!("{fcount} ch")
        };

        draw_living_stereo_medallion(
            dl,
            [ox, oy],
            core_r,
            strip.width,
            field.w * 0.22,
            base_col,
            &center_tag,
            strip.muted,
            strip.solo,
            strip.selected,
            [strip.peak_l, strip.peak_r],
            Some([strip.rms_l, strip.rms_r]),
            [strip.peak_hold_l, strip.peak_hold_r],
            strip.hot,
            strip.clipped,
            ui,
            theme,
        );

        dl.push_hit(
            HitTarget::LensHandle(LensHandle::BusStrip(idx)),
            HitShape::Circle {
                center: [ox, oy],
                radius: core_r + 9.0,
            },
        );
        dl.push_hit(
            HitTarget::LensHandle(LensHandle::Point2d(idx)),
            HitShape::Circle {
                center: [ox, oy],
                radius: core_r + 1.0,
            },
        );
        anchors.record_circle(LensHandle::BusStrip(idx), [ox, oy], core_r + 8.0);
        anchors.record_circle(LensHandle::Point2d(idx), [ox, oy], core_r + 8.0);
        if strip.selected {
            focal = [ox, oy];
        }
    }

    // Pass 4: Non-overlapping leader-tethered medallion label pills (`Drums Bus · -2.9 dB`).
    for ml in pending_med_labels {
        draw_pill_tether(
            dl,
            ml.origin,
            ml.outer_r,
            ml.rect,
            ml.outer_r + 12.0,
            false,
            ml.col.with_alpha(0.48),
        );
        draw_pill_ui(dl, ml.rect, &ml.text, ml.style, ui);
        dl.push_hit(
            HitTarget::LensHandle(LensHandle::BusStrip(ml.idx)),
            HitShape::Rect(ml.rect),
        );
    }

    // 2. Right (~34%): Calibrated `Master Out Core`.
    dl.quad_full(
        master_panel,
        QuadStyle {
            color_top: theme.starfield.hero_plot_bg,
            color_bottom: theme.surface.recessed,
            radius: 11.0,
            border_color: if p.master_selected {
                theme.focus_ring(role_col)
            } else {
                theme.starfield.glass_border.with_alpha(0.58)
            },
            border_width: if p.master_selected { 1.45 } else { 1.0 },
            emissive: if p.master_selected { 0.14 } else { 0.0 },
            hatch_period: 0.0,
        },
    );
    let mi = master_panel.inset(12.0, 10.0);

    let mhdr_rect = Rect::new(mi.x, mi.y, mi.w, 20.0);
    dl.push_hit(
        HitTarget::LensHandle(LensHandle::BusStrip(n_buses)),
        HitShape::Rect(mhdr_rect),
    );
    anchors.record_rect(LensHandle::BusStrip(n_buses), mhdr_rect);

    draw_mono_text_ui(
        dl,
        Rect::new(mi.x, mi.y, mi.w * 0.62, 18.0),
        "MASTER OUT CORE",
        ui.font.caption,
        true,
        if p.master_selected {
            role_col
        } else {
            theme.text.primary
        },
        TextAlign::Left,
        ui,
    );
    draw_ms_badges(
        dl,
        mi.right() - 40.0,
        mi.y + 1.0,
        18.0,
        16.0,
        4.0,
        p.muted,
        p.solo,
        false,
        ui,
        theme,
    );

    let inner_body = Rect::new(mi.x, mi.y + 24.0, mi.w, (mi.h - 24.0).max(120.0));
    let meters_stage_h = (inner_body.h * 0.55).clamp(130.0, 290.0);
    let meters_stage = Rect::new(inner_body.x, inner_body.y, inner_body.w, meters_stage_h);
    let telem_stage = Rect::new(
        inner_body.x,
        meters_stage.bottom() + 10.0,
        inner_body.w,
        (inner_body.h - meters_stage_h - 10.0).max(88.0),
    );

    let lr_w = (meters_stage.w * 0.56).clamp(92.0, 176.0);
    draw_calibrated_lr_meters(
        dl,
        Rect::new(meters_stage.x, meters_stage.y, lr_w, meters_stage.h),
        p.peak_norm,
        p.peak_hold_norm,
        p.hot,
        p.clipped,
        true,
        ui,
        theme,
    );
    let fader_rect = Rect::new(
        meters_stage.x + lr_w + 12.0,
        meters_stage.y,
        (meters_stage.w - lr_w - 12.0).max(56.0),
        meters_stage.h,
    );
    let master_cap = draw_vertical_fader(
        dl,
        fader_rect,
        p.gain_norm,
        p.gain_label,
        role_col,
        p.master_selected,
        n_buses as u32,
        anchors,
        ui,
        theme,
    );
    if p.master_selected {
        focal = master_cap.center();
    }

    let corr_h = (telem_stage.h * 0.44).clamp(58.0, 86.0);
    let corr_card = Rect::new(telem_stage.x, telem_stage.y, telem_stage.w, corr_h);
    dl.quad(
        corr_card,
        QuadStyle::gradient(
            theme.starfield.card_fill_top,
            theme.starfield.card_fill_bottom,
        )
        .with_radius(8.0)
        .with_border(theme.starfield.glass_border.with_alpha(0.50), 1.0),
    );
    let ci = corr_card.inset(10.0, 7.0);
    draw_mono_text_ui(
        dl,
        Rect::new(ci.x, ci.y, ci.w * 0.62, 14.0),
        "PHASE CORRELATION",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    let corr = p.stereo_correlation.clamp(-1.0, 1.0);
    let corr_col = if corr >= 0.25 {
        theme.accent.playhead
    } else if corr >= -0.15 {
        theme.accent.warning_key
    } else {
        theme.accent.alert
    };
    draw_mono_text_ui(
        dl,
        Rect::new(ci.x + ci.w * 0.62, ci.y, ci.w * 0.38, 14.0),
        &format!("{corr:+.2}"),
        ui.font.caption,
        true,
        corr_col,
        TextAlign::Right,
        ui,
    );

    let bar_y = ci.y + 18.0;
    let bar_h = 9.0;
    let bar_r = Rect::new(ci.x, bar_y, ci.w, bar_h);
    dl.quad(
        bar_r,
        QuadStyle::solid(theme.meter.track_bg)
            .with_radius(4.0)
            .with_border(theme.border.subtle, 0.9),
    );
    let mid_x = bar_r.center()[0];
    let fill_x0 = if corr >= 0.0 {
        mid_x
    } else {
        mid_x + corr * (bar_r.w * 0.5)
    };
    let fill_w = (corr.abs() * (bar_r.w * 0.5)).max(2.0);
    dl.rounded(
        Rect::new(fill_x0, bar_r.y + 1.5, fill_w, bar_h - 3.0),
        corr_col,
        2.5,
    );
    dl.fill(
        Rect::new(mid_x - 0.5, bar_r.y, 1.0, bar_h),
        theme.meter.zero_db.with_alpha(0.65),
    );

    let tick_y = bar_r.bottom() + 2.0;
    for (lbl, align) in [
        ("-1", TextAlign::Left),
        ("0", TextAlign::Center),
        ("+1", TextAlign::Right),
    ] {
        draw_mono_text_ui(
            dl,
            Rect::new(ci.x, tick_y, ci.w, 12.0),
            lbl,
            ui.font.nano,
            false,
            theme.text.muted,
            align,
            ui,
        );
    }
    if ci.bottom() >= tick_y + 22.0 {
        draw_mono_text_ui(
            dl,
            Rect::new(ci.x, ci.bottom() - 13.0, ci.w, 13.0),
            &format!(
                "Pan {} · Width {:.0}% · 32f Float",
                format_pan_short((p.pan_norm * 2.0 - 1.0).clamp(-1.0, 1.0)),
                p.width_norm * 200.0
            ),
            ui.font.nano,
            false,
            theme.text.secondary,
            TextAlign::Left,
            ui,
        );
    }

    let dyn_y = corr_card.bottom() + 8.0;
    let dyn_card = Rect::new(
        telem_stage.x,
        dyn_y,
        telem_stage.w,
        (telem_stage.bottom() - dyn_y).max(58.0),
    );
    dl.quad(
        dyn_card,
        QuadStyle::gradient(
            theme.starfield.card_fill_top,
            theme.starfield.card_fill_bottom,
        )
        .with_radius(8.0)
        .with_border(theme.starfield.glass_border.with_alpha(0.50), 1.0),
    );
    let di = dyn_card.inset(10.0, 7.0);
    draw_mono_text_ui(
        dl,
        Rect::new(di.x, di.y, di.w * 0.56, 14.0),
        "MASTER LIMITER",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    draw_mono_text_ui(
        dl,
        Rect::new(di.x + di.w * 0.56, di.y, di.w * 0.44, 14.0),
        &format!("Ceil {:.1} dB", p.ceiling_db),
        ui.font.micro,
        true,
        theme.accent.warning_key,
        TextAlign::Right,
        ui,
    );
    GrMeter::new(p.gr_db, p.gr_hold_db)
        .orientation(MeterOrientation::Horizontal)
        .draw(dl, Rect::new(di.x, di.y + 18.0, di.w, 10.0), theme);
    draw_mono_text_ui(
        dl,
        Rect::new(di.x, di.y + 32.0, di.w, 14.0),
        &format!("GR -{:.1} dB  (pk -{:.1} dB)", p.gr_db, p.gr_hold_db),
        ui.font.micro,
        p.gr_db > 0.4,
        if p.gr_db > 0.4 {
            theme.meter.gr
        } else {
            theme.text.secondary
        },
        TextAlign::Left,
        ui,
    );

    if !p.inserts.is_empty() && di.bottom() >= di.y + 62.0 {
        let mut ix = di.x;
        let pill_h = (ui.line_height(ui.font.nano) + 5.0).round().max(17.0);
        let iy = di.bottom() - pill_h - 1.0;
        for (ins_idx, ins) in p.inserts.iter().take(3).enumerate() {
            let txt = if ins.gr_db > 0.1 {
                format!("{} -{:.1}dB", ins.name, ins.gr_db)
            } else {
                ins.name.clone()
            };
            let mut st = PillStyle::badge(theme.accent.edit, theme);
            st.font_size = ui.font.nano;
            st.pad_x = 5.5;
            if ins.selected {
                st.border = theme.focus_ring(theme.accent.edit);
                st.border_width = 1.4;
            }
            let iw = measure_pill_width_ui(&txt, st, ui).min(di.right() - ix);
            if iw < 32.0 {
                break;
            }
            let ir = Rect::new(ix, iy, iw, pill_h);
            draw_pill_ui(dl, ir, &txt, st, ui);
            let ins_handle = LensHandle::BusInsert {
                strip: Some(n_buses),
                insert: ins_idx,
            };
            dl.push_hit(HitTarget::LensHandle(ins_handle), HitShape::Rect(ir));
            anchors.record_rect(ins_handle, ir);
            if ins.selected {
                focal = ir.center();
            }
            ix += iw + 4.0;
        }
    }

    focal
}

/// `Group` / `Return` Bus Lens — three-zone confluence sub-graph:
/// - West (~34%): Incoming feeder node cards + Bezier streams.
/// - Center Hub (~36%): Semicircular Bus Soundstage Hub (`LensHandle::BusCore` / `LensHandle::Point2D`)
///   wired serially into inline insert cards (`LENS_HANDLE_BUS_INSERT`).
/// - East (~30%): Calibrated Bus Output Stage (`LENS_HANDLE_FADER` & `LENS_HANDLE_BUS_DESTINATION`)
///   + Aux FX Send cards (`LENS_HANDLE_SEND_BAR`).
#[allow(clippy::too_many_arguments)]
fn draw_bus_confluence_strip(
    dl: &mut DisplayList,
    body: Rect,
    p: &BusLensParams<'_>,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let role_col = match p.role {
        BusRole::Return => theme.accent.modulation,
        _ => accent,
    };
    let layout = BusHubArcLayout::compute(body, p.inserts.len());
    let console = layout.console;
    let west_rect = layout.west_rect;
    let center_rect = layout.center_rect;
    let east_rect = layout.east_rect;
    let hub_rect = layout.hub_rect;
    let has_inserts = !p.inserts.is_empty();
    let chain_count = p.inserts.len().min(3);
    let ins_card_h = layout.ins_card_h;
    let chain_top_y = layout.chain_top_y;

    let feeder_badge = pluralize(p.feeders.len(), "Feeder", "Feeders");
    draw_bus_top_readout_strip(
        dl,
        layout.top_strip,
        p,
        role_col,
        Some(feeder_badge),
        ui,
        theme,
    );

    dl.quad_full(
        console,
        QuadStyle {
            color_top: theme.starfield.hero_plot_bg.with_alpha(0.86),
            color_bottom: theme.surface.recessed.with_alpha(0.92),
            radius: 12.0,
            border_color: theme.starfield.glass_border.with_alpha(0.48),
            border_width: 1.0,
            emissive: 0.0,
            hatch_period: 0.0,
        },
    );

    let [stage_cx, stage_cy] = [
        center_rect.center()[0],
        center_rect.y + center_rect.h * 0.34,
    ];
    let stage_aura_r = (center_rect.w * 0.62).clamp(90.0, 210.0);
    dl.quad(
        Rect::new(
            stage_cx - stage_aura_r,
            stage_cy - stage_aura_r,
            stage_aura_r * 2.0,
            stage_aura_r * 2.0,
        ),
        QuadStyle::radial_glow(role_col.with_alpha(0.11), stage_aura_r, 0.0),
    );

    let mut focal = hub_rect.center();

    // 1. West (~34%): Incoming Feeder Node Cards.
    struct FeederCardPlacement {
        idx: usize,
        rect: Rect,
        port_out: [f32; 2],
        col: Color,
        peak: f32,
        selected: bool,
        muted: bool,
    }
    let mut feeder_cards: Vec<FeederCardPlacement> = Vec::with_capacity(p.feeders.len());

    if p.feeders.is_empty() {
        let empty_h = 44.0;
        let empty_w = (west_rect.w * 0.88).clamp(140.0, 280.0);
        let empty_r = Rect::new(
            west_rect.center()[0] - empty_w * 0.5,
            hub_rect.center()[1] - empty_h * 0.5,
            empty_w,
            empty_h,
        );
        dl.quad(
            empty_r,
            QuadStyle::gradient(
                theme.starfield.card_fill_top,
                theme.starfield.card_fill_bottom,
            )
            .with_radius(9.0)
            .with_border(theme.starfield.glass_border.with_alpha(0.45), 1.0),
        );
        let empty_msg = if p.role == BusRole::Return {
            "FX Return · Fed via Aux Send Filaments"
        } else {
            "No Direct Feeders · Patch Audio East"
        };
        draw_mono_text_ui(
            dl,
            empty_r.inset(10.0, 6.0),
            empty_msg,
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
        draw_dashed_line(
            dl,
            [empty_r.right() + 2.0, empty_r.center()[1]],
            [hub_rect.x - 2.0, hub_rect.center()[1]],
            1.1,
            role_col.with_alpha(0.35),
            5.0,
            4.0,
        );
    } else {
        let n_feed = p.feeders.len();
        let cols = if n_feed > BUS_MULTI_COL_FEEDER_THRESHOLD {
            2
        } else {
            1
        };
        let rows = n_feed.div_ceil(cols).max(1);
        let avail_h = (west_rect.h - 24.0).max(80.0);
        let row_gap = if rows > 5 { 6.0 } else { 9.0 };
        let stagger_drop = if cols == 2 { 12.0 } else { 0.0 };
        let card_h = ((avail_h - stagger_drop - row_gap * (rows.saturating_sub(1) as f32))
            / rows as f32)
            .clamp(38.0, 58.0);
        let cluster_h =
            rows as f32 * card_h + (rows.saturating_sub(1) as f32) * row_gap + stagger_drop;
        let cluster_top =
            (west_rect.y + 22.0 + (avail_h - cluster_h) * 0.5).max(west_rect.y + 20.0);

        let hdr_y = (cluster_top - 19.0).max(west_rect.y);
        draw_mono_text_ui(
            dl,
            Rect::new(west_rect.x + 2.0, hdr_y, west_rect.w * 0.68, 15.0),
            &format!("INCOMING FEEDERS · {n_feed}"),
            ui.font.micro,
            true,
            theme.text.muted,
            TextAlign::Left,
            ui,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                west_rect.x + west_rect.w * 0.68,
                hdr_y,
                west_rect.w * 0.32 - 2.0,
                15.0,
            ),
            "↵ Dive",
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Right,
            ui,
        );

        let col_gap = 8.0;
        let single_stagger_x = if cols == 1 && n_feed >= 2 { 10.0 } else { 0.0 };
        let col_w = if cols == 2 {
            ((west_rect.w - col_gap) * 0.5).max(88.0)
        } else {
            (west_rect.w - single_stagger_x).max(120.0)
        };

        for (idx, f) in p.feeders.iter().enumerate() {
            let c = if cols == 2 { idx % 2 } else { 0 };
            let r = if cols == 2 { idx / 2 } else { idx };
            let x_off = if cols == 2 {
                c as f32 * (col_w + col_gap)
            } else if idx % 2 == 1 {
                single_stagger_x
            } else {
                0.0
            };
            let y_off = r as f32 * (card_h + row_gap) + if c == 1 { stagger_drop } else { 0.0 };
            let fr = Rect::new(west_rect.x + x_off, cluster_top + y_off, col_w, card_h);
            let fcol = theme.domain_color(f.domain);
            let port_out = [fr.right(), fr.center()[1]];
            feeder_cards.push(FeederCardPlacement {
                idx,
                rect: fr,
                port_out,
                col: fcol,
                peak: if f.muted { 0.0 } else { f.peak },
                selected: f.selected,
                muted: f.muted,
            });
        }
    }

    let n_streams = feeder_cards.len();
    let mut hub_in_ports: Vec<[f32; 2]> = Vec::with_capacity(n_streams);
    let rim_span_h = ((n_streams.saturating_sub(1) as f32) * 16.0).min(hub_rect.h * 0.58);
    let rim_top_y = hub_rect.center()[1] - rim_span_h * 0.5;
    for (s_ord, fc) in feeder_cards.iter().enumerate() {
        let target_y = if n_streams <= 1 {
            hub_rect.center()[1]
        } else {
            rim_top_y + rim_span_h * (s_ord as f32 / (n_streams - 1) as f32)
        };
        let p0 = fc.port_out;
        let p1 = [hub_rect.x, target_y];
        let dx = (p1[0] - p0[0]).max(24.0);
        let c0 = [p0[0] + dx * 0.48, p0[1]];
        let c1 = [p1[0] - dx * 0.40, p1[1]];
        draw_confluence_bezier_stream(
            dl,
            p0,
            c0,
            c1,
            p1,
            if fc.muted {
                theme.badges.bypass
            } else {
                fc.col
            },
            fc.peak,
            fc.selected,
            fc.muted,
        );
        hub_in_ports.push(p1);
    }

    for fc in &feeder_cards {
        let f = &p.feeders[fc.idx];
        let fr = fc.rect;
        let fcol = fc.col;
        let compact = fr.w < 175.0 || fr.h < 44.0;
        dl.quad_full(
            fr,
            QuadStyle {
                color_top: if f.selected {
                    theme.tint_surface(fcol, 0.36)
                } else {
                    theme.starfield.card_fill_top
                },
                color_bottom: theme.starfield.card_fill_bottom,
                radius: 8.5,
                border_color: if f.selected {
                    theme.focus_ring(fcol)
                } else {
                    theme.starfield.glass_border.with_alpha(0.56)
                },
                border_width: if f.selected { 1.45 } else { 1.0 },
                emissive: if f.selected { 0.16 } else { 0.0 },
                hatch_period: 0.0,
            },
        );
        dl.rounded(
            Rect::new(fr.x + 2.5, fr.y + 5.5, 2.5, (fr.h - 11.0).max(8.0)),
            if f.muted { theme.badges.bypass } else { fcol },
            1.25,
        );
        dl.quad(
            Rect::new(fc.port_out[0] - 3.0, fc.port_out[1] - 3.0, 6.0, 6.0),
            QuadStyle::solid(if f.muted {
                theme.badges.bypass
            } else {
                fcol.brighten(0.20)
            })
            .with_radius(3.0)
            .with_border(theme.surface.canvas, 1.0),
        );

        let fi = fr.inset(9.0, 5.0);
        let jump_w = if compact { 18.0 } else { 22.0 };
        let ms_w = if compact { 14.0 } else { 17.0 };
        let ms_total_w = ms_w * 2.0 + 2.5;
        let right_ctrl_w = jump_w + ms_total_w + 5.5;
        let name_w = (fi.w - right_ctrl_w - 4.0).max(32.0);
        let title_str = if compact {
            f.name.clone()
        } else {
            format!("{} · {}", f.name, f.kind_label)
        };
        draw_mono_text_ui(
            dl,
            Rect::new(fi.x, fi.y, name_w, 15.0),
            &title_str,
            if compact {
                ui.font.micro
            } else {
                ui.font.small
            },
            true,
            if f.muted {
                theme.text.muted
            } else {
                theme.text.primary
            },
            TextAlign::Left,
            ui,
        );

        let jump_x = fi.right() - jump_w;
        let jump_r = Rect::new(jump_x, fi.y, jump_w, 15.0);
        dl.quad(
            jump_r,
            QuadStyle::solid(if f.selected {
                fcol.with_alpha(0.26)
            } else {
                theme.surface.recessed
            })
            .with_radius(3.5)
            .with_border(
                if f.selected {
                    fcol
                } else {
                    theme.border.subtle
                },
                0.9,
            ),
        );
        draw_mono_text_ui(
            dl,
            jump_r,
            "↵",
            ui.font.micro,
            true,
            if f.selected { fcol } else { theme.text.muted },
            TextAlign::Center,
            ui,
        );
        draw_ms_badges(
            dl,
            jump_x - ms_total_w - 2.5,
            fi.y,
            ms_w,
            15.0,
            2.5,
            f.muted,
            f.solo,
            false,
            ui,
            theme,
        );

        let meter_y = (fi.bottom() - 14.0).max(fi.y + 16.0);
        let trim_lbl_w = if compact { 40.0 } else { 48.0 };
        let bars_w = (fi.w - trim_lbl_w - 6.0).max(28.0);
        draw_meter_bar(
            dl,
            Rect::new(fi.x, meter_y, bars_w, 6.0),
            MeterBarSpec {
                level_norm: if f.muted { 0.0 } else { f.peak },
                hold_norm: if f.muted { 0.0 } else { f.peak },
                hot: f.peak > CHANNEL_GAIN_UNITY_NORM,
                clipped: false,
            },
            theme,
        );
        if fi.h >= 30.0 {
            draw_norm_gauge(
                dl,
                Rect::new(fi.x, meter_y + 8.0, bars_w, 5.0),
                NormGaugeSpec {
                    base_norm: f.trim_norm,
                    effective_norm: f.trim_norm,
                    default_norm: Some(1.0),
                    bipolar: false,
                    accent: fcol,
                    emissive: 0.0,
                },
                theme,
            );
        }
        draw_mono_text_ui(
            dl,
            Rect::new(fi.right() - trim_lbl_w, meter_y - 1.0, trim_lbl_w, 14.0),
            &f.trim_label,
            ui.font.nano,
            true,
            theme.text.secondary,
            TextAlign::Right,
            ui,
        );

        dl.push_hit(
            HitTarget::LensHandle(LensHandle::BusFeeder(fc.idx)),
            HitShape::Rect(fr),
        );
        anchors.record_rect(LensHandle::BusFeeder(fc.idx), fr);
        if f.selected {
            focal = fr.center();
        }
    }

    // 2. Center Hub (~36%): Semicircular Bus Soundstage Hub + Serial Inline Inserts.
    let east_out_h = if p.sends.is_empty() {
        (east_rect.h * 0.72).clamp(180.0, 320.0)
    } else {
        (east_rect.h * 0.56).clamp(164.0, 276.0)
    };
    let out_card = Rect::new(east_rect.x, east_rect.y, east_rect.w, east_out_h);
    let sends_area = Rect::new(
        east_rect.x,
        out_card.bottom() + 12.0,
        east_rect.w,
        (east_rect.bottom() - out_card.bottom() - 12.0).max(52.0),
    );

    let send_palette = [
        theme.accent.modulation,
        theme.accent.routing,
        theme.accent.focus,
    ];
    let mut send_cards: Vec<(usize, Rect, Color)> = Vec::new();
    if !p.sends.is_empty() {
        let sends_list_y = sends_area.y + 18.0;
        let sends_list_h = (sends_area.h - 18.0).max(28.0);
        let s_count = p.sends.len().min(4);
        let s_row_h = 38.0_f32.min(
            ((sends_list_h - 6.0 * (s_count.saturating_sub(1) as f32)) / s_count as f32)
                .clamp(28.0, 42.0),
        );
        for (idx, send) in p.sends.iter().take(s_count).enumerate() {
            let sy = sends_list_y + idx as f32 * (s_row_h + 6.0);
            let sr = Rect::new(sends_area.x, sy, sends_area.w, s_row_h);
            let scol = if send.muted {
                theme.badges.bypass
            } else {
                send_palette[idx % send_palette.len()]
            };
            send_cards.push((idx, sr, scol));
        }
    }

    for &(idx, sr, scol) in &send_cards {
        let send = &p.sends[idx];
        let tap_y = hub_rect.y + hub_rect.h * (0.62 + idx as f32 * 0.10).min(0.88);
        let p0 = [hub_rect.right(), tap_y];
        let p2 = [sr.x, sr.center()[1]];
        let mid = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5];
        let ctrl = [mid[0] + 10.0, p0[1].min(p2[1]) - 14.0];
        draw_dashed_quad_filament(dl, p0, ctrl, p2, scol, send.selected, send.muted);
    }

    let mut insert_rects: Vec<Rect> = Vec::new();
    let chain_out_port: [f32; 2] = if has_inserts {
        let list_y = chain_top_y + 18.0;
        for idx in 0..chain_count {
            let cy = list_y + idx as f32 * (ins_card_h + 8.0);
            insert_rects.push(Rect::new(
                center_rect.x + 8.0,
                cy,
                center_rect.w - 16.0,
                ins_card_h,
            ));
        }
        let last = insert_rects.last().copied().unwrap_or(hub_rect);
        [last.right(), last.center()[1]]
    } else {
        let thru_w = (center_rect.w * 0.78).clamp(150.0, 260.0);
        let thru_r = Rect::new(
            center_rect.center()[0] - thru_w * 0.5,
            chain_top_y,
            thru_w,
            ins_card_h,
        );
        insert_rects.push(thru_r);
        [thru_r.right(), thru_r.center()[1]]
    };

    let out_in_port = [out_card.x, out_card.y + out_card.h * 0.46];
    {
        let span_dx = (out_in_port[0] - chain_out_port[0]).max(22.0);
        let c0 = [chain_out_port[0] + span_dx * 0.50, chain_out_port[1]];
        let c1 = [out_in_port[0] - span_dx * 0.42, out_in_port[1]];
        let out_peak = p.peak_norm[0].max(p.peak_norm[1]);
        draw_confluence_bezier_stream(
            dl,
            chain_out_port,
            c0,
            c1,
            out_in_port,
            if p.muted {
                theme.badges.bypass
            } else {
                role_col
            },
            out_peak,
            p.master_selected,
            p.muted,
        );
    }

    let hub_cx = hub_rect.center()[0];
    if let Some(last_ins) = insert_rects.last() {
        dl.polyline(
            &[(hub_cx, hub_rect.bottom()), (hub_cx, last_ins.center()[1])],
            2.4,
            if p.muted {
                theme.badges.bypass.with_alpha(0.45)
            } else {
                role_col.with_alpha(0.75)
            },
            if p.muted { 0.0 } else { 0.18 },
            None,
        );
    }

    // 2a. Focused Bus Spatial Soundstage Hub (`LENS_HANDLE_BUS_CORE` + `LENS_HANDLE_2D_POINT`).
    dl.quad_full(
        hub_rect,
        QuadStyle {
            color_top: if p.master_selected {
                theme.tint_surface(role_col, 0.22)
            } else {
                theme.starfield.card_fill_top
            },
            color_bottom: theme.starfield.card_fill_bottom,
            radius: 13.0,
            border_color: if p.master_selected {
                theme.focus_ring(role_col)
            } else {
                role_col.with_alpha(0.55)
            },
            border_width: if p.master_selected { 1.55 } else { 1.1 },
            emissive: if p.master_selected { 0.16 } else { 0.04 },
            hatch_period: 0.0,
        },
    );
    for &[px_i, py_i] in &hub_in_ports {
        dl.quad(
            Rect::new(px_i - 2.5, py_i - 2.5, 5.0, 5.0),
            QuadStyle::solid(role_col.brighten(0.22)).with_radius(2.5),
        );
    }
    dl.quad(
        Rect::new(hub_cx - 3.0, hub_rect.bottom() - 3.0, 6.0, 6.0),
        QuadStyle::solid(role_col.brighten(0.22)).with_radius(3.0),
    );

    let hi = hub_rect.inset(12.0, 9.0);
    draw_mono_text_ui(
        dl,
        Rect::new(hi.x, hi.y, hi.w * 0.56, 15.0),
        "BUS SOUNDSTAGE HUB",
        ui.font.micro,
        true,
        if p.master_selected {
            role_col
        } else {
            theme.text.muted
        },
        TextAlign::Left,
        ui,
    );
    let pan_signed = (p.pan_norm * 2.0 - 1.0).clamp(-1.0, 1.0);
    draw_mono_text_ui(
        dl,
        Rect::new(hi.x + hi.w * 0.56, hi.y, hi.w * 0.44, 15.0),
        &format!(
            "{} · W{:.0}%",
            format_pan_short(pan_signed),
            p.width_norm * 200.0
        ),
        ui.font.micro,
        true,
        role_col,
        TextAlign::Right,
        ui,
    );

    let arc_area = layout.arc_area;
    let acx = layout.arc_cx;
    let base_y = layout.base_y;
    let arc_rx = layout.arc_rx;
    let arc_ry = layout.arc_ry;

    let semi: Vec<(f32, f32)> = (0..=36)
        .map(|i| {
            let a = PI + (i as f32 / 36.0) * PI;
            (acx + arc_rx * a.cos(), base_y + arc_ry * a.sin())
        })
        .collect();
    dl.polyline(
        &semi,
        1.25,
        theme.border.grid_bar.with_alpha(0.60),
        0.0,
        None,
    );
    let unity_arc: Vec<(f32, f32)> = (0..=32)
        .map(|i| {
            let a = PI + (i as f32 / 32.0) * PI;
            (
                acx + arc_rx * CHANNEL_GAIN_UNITY_NORM * a.cos(),
                base_y + arc_ry * CHANNEL_GAIN_UNITY_NORM * a.sin(),
            )
        })
        .collect();
    dl.polyline(
        &unity_arc,
        1.0,
        theme.meter.zero_db.with_alpha(0.32),
        0.0,
        None,
    );
    draw_dashed_line(
        dl,
        [acx, base_y],
        [acx, base_y - arc_ry],
        1.0,
        theme.border.grid_step.with_alpha(0.65),
        4.0,
        4.0,
    );
    for (lbl, lx, align) in [
        ("L100", arc_area.x, TextAlign::Left),
        ("C", acx - 12.0, TextAlign::Center),
        ("R100", arc_area.right() - 32.0, TextAlign::Right),
    ] {
        draw_mono_text_ui(
            dl,
            Rect::new(
                lx,
                base_y - 11.0,
                if lbl == "C" { 24.0 } else { 32.0 },
                12.0,
            ),
            lbl,
            ui.font.nano,
            false,
            theme.text.muted,
            align,
            ui,
        );
    }

    let [puck_x, puck_y] = layout.puck_center(p.pan_norm, p.gain_norm);
    let bus_core_tag = if p.role == BusRole::Return && p.feeders.is_empty() {
        "RET".to_string()
    } else {
        format!("{} ch", p.feeders.len())
    };
    let hub_med_r = if p.master_selected { 18.5 } else { 16.5 };
    draw_living_stereo_medallion(
        dl,
        [puck_x, puck_y],
        hub_med_r,
        p.width_norm * 2.0,
        arc_area.w * 0.38,
        role_col,
        &bus_core_tag,
        p.muted,
        p.solo,
        p.master_selected,
        p.peak_norm,
        None,
        p.peak_hold_norm,
        p.hot,
        p.clipped,
        ui,
        theme,
    );

    dl.push_hit(
        HitTarget::LensHandle(LensHandle::BusCore),
        HitShape::Rect(hub_rect),
    );
    dl.push_hit(
        HitTarget::LensHandle(LensHandle::Point2d(0)),
        HitShape::Circle {
            center: [puck_x, puck_y],
            radius: hub_med_r + 8.0,
        },
    );
    anchors.record_anchor(LensHandle::BusCore, hub_rect, [puck_x, puck_y]);
    anchors.record_circle(LensHandle::Point2d(0), [puck_x, puck_y], hub_med_r + 8.0);
    if p.master_selected {
        focal = [puck_x, puck_y];
    }

    // 2b. Serial Inline Insert Chain Cards (`LENS_HANDLE_BUS_INSERT`).
    if !has_inserts {
        if let Some(&thru_r) = insert_rects.first() {
            dl.quad(
                thru_r,
                QuadStyle::gradient(
                    theme.starfield.card_fill_top,
                    theme.starfield.card_fill_bottom,
                )
                .with_radius(8.5)
                .with_border(role_col.with_alpha(0.45), 1.0),
            );
            dl.quad(
                Rect::new(thru_r.right() - 3.0, thru_r.center()[1] - 3.0, 6.0, 6.0),
                QuadStyle::solid(role_col.brighten(0.20)).with_radius(3.0),
            );
            draw_mono_text_ui(
                dl,
                thru_r.inset(8.0, 4.0),
                "DIRECT THRU · Patch FX East to Insert",
                ui.font.micro,
                false,
                theme.text.secondary,
                TextAlign::Center,
                ui,
            );
        }
    } else {
        draw_mono_text_ui(
            dl,
            Rect::new(center_rect.x + 8.0, chain_top_y, center_rect.w * 0.66, 15.0),
            &format!("SERIAL INSERT CHAIN · {}", p.inserts.len()),
            ui.font.micro,
            true,
            theme.text.muted,
            TextAlign::Left,
            ui,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                center_rect.x + center_rect.w * 0.66,
                chain_top_y,
                center_rect.w * 0.34 - 8.0,
                15.0,
            ),
            "↵ Dive FX",
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Right,
            ui,
        );

        for (idx, (&cr, ins)) in insert_rects.iter().zip(p.inserts.iter()).enumerate() {
            let icol = if ins.bypassed {
                theme.badges.bypass
            } else if ins.gr_db > 0.2 {
                theme.meter.gr
            } else {
                theme.domain_color(ins.domain)
            };
            dl.quad_full(
                cr,
                QuadStyle {
                    color_top: if ins.selected {
                        theme.tint_surface(icol, 0.38)
                    } else {
                        theme.tint_surface(icol, 0.18)
                    },
                    color_bottom: theme.starfield.card_fill_bottom,
                    radius: 8.5,
                    border_color: if ins.selected {
                        theme.focus_ring(icol)
                    } else {
                        icol.with_alpha(0.62)
                    },
                    border_width: if ins.selected { 1.5 } else { 1.1 },
                    emissive: if ins.selected { 0.22 } else { 0.04 },
                    hatch_period: 0.0,
                },
            );
            dl.quad(
                Rect::new(hub_cx - 2.5, cr.y - 2.5, 5.0, 5.0),
                QuadStyle::solid(icol.brighten(0.22)).with_radius(2.5),
            );
            if idx + 1 == insert_rects.len() {
                dl.quad(
                    Rect::new(cr.right() - 3.0, cr.center()[1] - 3.0, 6.0, 6.0),
                    QuadStyle::solid(role_col.brighten(0.22)).with_radius(3.0),
                );
            }

            let ci = cr.inset(10.0, 6.0);
            draw_mono_text_ui(
                dl,
                Rect::new(ci.x, ci.y, ci.w * 0.62, 16.0),
                &ins.name,
                ui.font.small,
                true,
                if ins.bypassed {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                ui,
            );
            let badge_txt = if ins.bypassed {
                "BYP".to_string()
            } else if ins.gr_db > 0.1 {
                format!("GR -{:.1} dB", ins.gr_db)
            } else {
                ins.kind_label.clone()
            };
            draw_mono_text_ui(
                dl,
                Rect::new(ci.x + ci.w * 0.62, ci.y, ci.w * 0.38, 16.0),
                &badge_txt,
                ui.font.micro,
                true,
                icol,
                TextAlign::Right,
                ui,
            );

            let vis_y = ci.y + 20.0;
            let vis_h = (ci.bottom() - vis_y).max(7.0);
            if ins.gr_db > 0.05 || matches!(ins.kind_label.as_str(), "Compressor" | "Limiter") {
                GrMeter::new(ins.gr_db, ins.gr_db)
                    .orientation(MeterOrientation::Horizontal)
                    .draw(
                        dl,
                        Rect::new(ci.x, vis_y + 1.5, ci.w, vis_h.min(9.5)),
                        theme,
                    );
            } else {
                let bar_h = vis_h.min(6.0);
                let bar_y = vis_y + (vis_h - bar_h) * 0.5;
                let bus_peak = p.peak_norm[0].max(p.peak_norm[1]).clamp(0.0, 1.0);
                let active_lvl = if ins.bypassed || p.muted {
                    0.0
                } else {
                    bus_peak.max(0.22)
                };
                draw_norm_gauge(
                    dl,
                    Rect::new(ci.x, bar_y, ci.w, bar_h),
                    NormGaugeSpec {
                        base_norm: if ins.bypassed { 0.0 } else { 1.0 },
                        effective_norm: active_lvl,
                        default_norm: None,
                        bipolar: false,
                        accent: icol,
                        emissive: if ins.selected && !ins.bypassed {
                            0.18
                        } else {
                            0.0
                        },
                    },
                    theme,
                );
            }

            let ins_handle = LensHandle::BusInsert {
                strip: None,
                insert: idx,
            };
            dl.push_hit(HitTarget::LensHandle(ins_handle), HitShape::Rect(cr));
            anchors.record_rect(ins_handle, cr);
            if ins.selected {
                focal = cr.center();
            }
        }
    }

    // 3. East / South-East (~30%): Calibrated Output Stage + Return FX Send Satellites.
    dl.quad_full(
        out_card,
        QuadStyle {
            color_top: theme.starfield.card_fill_top,
            color_bottom: theme.starfield.card_fill_bottom,
            radius: 11.0,
            border_color: if p.master_selected {
                theme.focus_ring(role_col)
            } else {
                theme.starfield.glass_border.with_alpha(0.56)
            },
            border_width: if p.master_selected { 1.4 } else { 1.0 },
            emissive: if p.master_selected { 0.10 } else { 0.0 },
            hatch_period: 0.0,
        },
    );
    dl.quad(
        Rect::new(out_in_port[0] - 3.0, out_in_port[1] - 3.0, 6.0, 6.0),
        QuadStyle::solid(role_col.brighten(0.22)).with_radius(3.0),
    );

    let oi = out_card.inset(12.0, 9.0);
    draw_mono_text_ui(
        dl,
        Rect::new(oi.x, oi.y, oi.w * 0.66, 15.0),
        "BUS OUTPUT STAGE",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    draw_ms_badges(
        dl,
        oi.right() - 37.0,
        oi.y,
        17.0,
        15.0,
        3.0,
        p.muted,
        p.solo,
        false,
        ui,
        theme,
    );

    let dest_h = 24.0;
    let fader_zone = Rect::new(oi.x, oi.y + 20.0, oi.w, (oi.h - dest_h - 28.0).max(76.0));
    let m_w = (fader_zone.w * 0.52).clamp(68.0, 118.0);
    draw_calibrated_lr_meters(
        dl,
        Rect::new(fader_zone.x, fader_zone.y, m_w, fader_zone.h),
        p.peak_norm,
        p.peak_hold_norm,
        p.hot,
        p.clipped,
        true,
        ui,
        theme,
    );
    let f_x = fader_zone.x + m_w + 10.0;
    draw_vertical_fader(
        dl,
        Rect::new(
            f_x,
            fader_zone.y,
            (fader_zone.right() - f_x).max(48.0),
            fader_zone.h,
        ),
        p.gain_norm,
        p.gain_label,
        role_col,
        p.master_selected,
        0,
        anchors,
        ui,
        theme,
    );

    let dest_rect = Rect::new(oi.x, oi.bottom() - dest_h, oi.w, dest_h);
    let dest_lbl = format!("→ {}", p.destination_label.unwrap_or("Master Out"));
    let mut dest_st = PillStyle::subtle(theme);
    dest_st.font_size = ui.font.caption;
    dest_st.radius = dest_h * 0.5;
    dest_st.fill = theme.accent.playhead.with_alpha(0.16);
    dest_st.border = theme.accent.playhead.with_alpha(0.62);
    dest_st.text_color = theme.accent.playhead;
    dest_st.bold = true;
    draw_pill_ui(dl, dest_rect, &dest_lbl, dest_st, ui);
    dl.push_hit(
        HitTarget::LensHandle(LensHandle::BusDestination),
        HitShape::Rect(dest_rect),
    );
    anchors.record_rect(LensHandle::BusDestination, dest_rect);

    draw_mono_text_ui(
        dl,
        Rect::new(sends_area.x + 2.0, sends_area.y, sends_area.w - 4.0, 15.0),
        &format!("AUX FX SENDS · {}", p.sends.len()),
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    if send_cards.is_empty() {
        let empty_sr = Rect::new(sends_area.x, sends_area.y + 18.0, sends_area.w, 34.0);
        dl.quad(
            empty_sr,
            QuadStyle::gradient(
                theme.starfield.card_fill_top,
                theme.starfield.card_fill_bottom,
            )
            .with_radius(7.5)
            .with_border(theme.border.subtle, 0.9),
        );
        draw_mono_text_ui(
            dl,
            empty_sr.inset(8.0, 4.0),
            "No Aux FX Sends Patched",
            ui.font.micro,
            false,
            theme.text.muted,
            TextAlign::Center,
            ui,
        );
    } else {
        for &(idx, sr, scol) in &send_cards {
            let send = &p.sends[idx];
            dl.quad_full(
                sr,
                QuadStyle {
                    color_top: if send.selected {
                        theme.tint_surface(scol, 0.34)
                    } else {
                        theme.starfield.card_fill_top
                    },
                    color_bottom: theme.starfield.card_fill_bottom,
                    radius: 8.0,
                    border_color: if send.selected {
                        theme.focus_ring(scol)
                    } else {
                        scol.with_alpha(0.55)
                    },
                    border_width: if send.selected { 1.45 } else { 1.0 },
                    emissive: if send.selected { 0.18 } else { 0.0 },
                    hatch_period: 0.0,
                },
            );
            dl.quad(
                Rect::new(sr.x - 2.5, sr.center()[1] - 2.5, 5.0, 5.0),
                QuadStyle::solid(scol.brighten(0.20)).with_radius(2.5),
            );

            let s_in = sr.inset(8.0, 4.5);
            let tag_str = if send.muted {
                "MUTE"
            } else if send.post_fader {
                "POST"
            } else {
                "PRE"
            };
            let right_w = 76.0_f32.min(s_in.w * 0.48);
            draw_mono_text_ui(
                dl,
                Rect::new(s_in.x, s_in.y, (s_in.w - right_w - 4.0).max(24.0), 14.0),
                &send.target_name,
                ui.font.micro,
                true,
                if send.muted {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(s_in.right() - right_w, s_in.y, right_w, 14.0),
                &format!("{} {tag_str}", send.amount_label),
                ui.font.nano,
                true,
                scol,
                TextAlign::Right,
                ui,
            );
            draw_norm_gauge(
                dl,
                Rect::new(s_in.x, s_in.bottom() - 6.0, s_in.w, 5.5),
                NormGaugeSpec {
                    base_norm: send.amount_norm,
                    effective_norm: send.amount_norm,
                    default_norm: None,
                    bipolar: false,
                    accent: scol,
                    emissive: 0.0,
                },
                theme,
            );
            dl.push_hit(
                HitTarget::LensHandle(LensHandle::SendBar(idx)),
                HitShape::Rect(sr),
            );
            anchors.record_rect(LensHandle::SendBar(idx), sr);
            if send.selected {
                focal = sr.center();
            }
        }
    }

    focal
}

#[allow(clippy::too_many_arguments)]
fn draw_macro_topology(
    dl: &mut DisplayList,
    body: Rect,
    base_norm: f32,
    effective_norm: f32,
    bipolar: bool,
    value_label: &str,
    upstream_sources: &[String],
    targets: &[MacroTargetView],
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let accent = theme.accent.modulation;
    let left_w = (body.w * 0.34).clamp(210.0, 320.0);
    let left_rect = Rect::new(body.x, body.y, left_w, body.h);
    let right_rect = Rect::new(
        left_rect.right() + LENS_COLUMN_GAP_PX,
        body.y,
        (body.w - left_w - LENS_COLUMN_GAP_PX).max(200.0),
        body.h,
    );

    dl.panel(
        left_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );

    // Optional upstream modulator source pills (`Curve / LFO -> Macro`).
    if !upstream_sources.is_empty() {
        let mut sx = left_rect.x + 12.0;
        let sy = left_rect.y + 10.0;
        let ph = 20.0_f32;
        for src in upstream_sources.iter().take(3) {
            let lbl = format!("▸ {src}");
            let mut st = PillStyle::badge(theme.accent.modulation, theme);
            st.font_size = ui.font.micro;
            st.radius = ph * 0.5;
            let pw = measure_pill_width_ui(&lbl, st, ui);
            if sx + pw > left_rect.right() - 12.0 {
                break;
            }
            draw_pill_ui(dl, Rect::new(sx, sy, pw, ph), &lbl, st, ui);
            sx += pw + 5.0;
        }
    }

    let [cx, cy] = left_rect.center();
    let rad = (left_rect.w.min(left_rect.h) * 0.33).clamp(44.0, 108.0);
    let origin: f32 = if bipolar { 0.5 } else { 0.0 };
    let lo = origin.min(effective_norm.clamp(0.0, 1.0));
    let hi = origin.max(effective_norm.clamp(0.0, 1.0));
    draw_dial_arc(
        dl,
        [cx, cy],
        rad,
        lo,
        hi,
        7.0,
        theme.meter.track_bg,
        accent,
        theme.glow.override_bar * 0.7,
    );

    draw_mono_text_ui(
        dl,
        Rect::new(cx - 72.0, cy - 14.0, 144.0, 26.0),
        value_label,
        ui.font.title * 1.2,
        true,
        theme.text.primary,
        TextAlign::Center,
        ui,
    );
    draw_mono_text_ui(
        dl,
        Rect::new(cx - 72.0, cy + 16.0, 144.0, 16.0),
        if bipolar {
            "BIPOLAR MACRO"
        } else {
            "UNIPOLAR MACRO"
        },
        ui.font.micro,
        false,
        theme.text.muted,
        TextAlign::Center,
        ui,
    );
    dl.push_hit(
        HitTarget::LensHandle(LensHandle::Fader(0)),
        HitShape::Circle {
            center: [cx, cy],
            radius: rad + 10.0,
        },
    );
    anchors.record_circle(LensHandle::Fader(0), [cx, cy], rad + 8.0);

    draw_norm_gauge(
        dl,
        Rect::new(
            left_rect.x + 18.0,
            left_rect.bottom() - 28.0,
            left_rect.w - 36.0,
            10.0,
        ),
        NormGaugeSpec {
            base_norm,
            effective_norm,
            default_norm: Some(origin),
            bipolar,
            accent,
            emissive: 0.25,
        },
        theme,
    );

    dl.panel(
        right_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let ri = right_rect.inset(12.0, 10.0);
    draw_mono_text_ui(
        dl,
        Rect::new(ri.x, ri.y, ri.w, 18.0),
        &format!("QUALIFIED TARGET SWEEPS ({})", targets.len()),
        ui.font.caption,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    let list_y = ri.y + 26.0;
    if targets.is_empty() {
        draw_empty_state_card(
            dl,
            Rect::new(ri.x, list_y, ri.w, (ri.bottom() - list_y).max(48.0)),
            "No parameter targets bound yet — press [e] or [W] -> [m] on any parameter to bind.",
            false,
            ui,
            theme,
        );
    } else {
        let row_h = (52.0 * ui.ui_scale.min(1.18)).max(48.0);
        let gap = 7.0;
        for (idx, t) in targets.iter().enumerate() {
            let ry = list_y + idx as f32 * (row_h + gap);
            if ry + row_h > ri.bottom() {
                break;
            }
            let rr = Rect::new(ri.x, ry, ri.w, row_h);
            let col = if t.muted {
                theme.badges.bypass
            } else if t.amount < 0.0 {
                theme.accent.edit
            } else {
                accent
            };
            dl.panel(
                rr,
                theme.surface.elevated,
                theme.subtle_border(col),
                theme.radii.pill,
                1.0,
                0.0,
            );
            let ti = rr.inset(10.0, 6.0);
            let mut lx = ti.x;
            if let Some(vc) = &t.voice_context {
                let mut vst = PillStyle::subtle(theme);
                vst.font_size = ui.font.micro;
                vst.pad_x = 5.5;
                vst.radius = 8.0;
                let vw = measure_pill_width_ui(vc, vst, ui).min(ti.w * 0.28);
                draw_pill_ui(dl, Rect::new(lx, ti.y, vw, 17.0), vc, vst, ui);
                lx += vw + 6.0;
            }
            let right_w = 132.0_f32.min(ti.w * 0.42);
            let lbl_w = (ti.right() - right_w - lx - 6.0).max(40.0);
            draw_mono_text_ui(
                dl,
                Rect::new(lx, ti.y, lbl_w, 17.0),
                &t.target_label,
                ui.font.small,
                true,
                if t.muted {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(ti.right() - right_w, ti.y, right_w * 0.62, 17.0),
                &t.current_value_label,
                ui.font.caption,
                true,
                if t.muted {
                    theme.text.muted
                } else {
                    theme.text.primary
                },
                TextAlign::Right,
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(ti.right() - right_w * 0.36, ti.y, right_w * 0.36, 17.0),
                &format!("{:+.0}%", t.amount * 100.0),
                ui.font.micro,
                true,
                col,
                TextAlign::Right,
                ui,
            );

            // Visual native-unit sweep range bar: track + shaded `[sweep_lo..sweep_hi]` + base tick + live marker.
            let bar = Rect::new(ti.x, ti.bottom() - 10.0, ti.w, 8.0);
            dl.quad(bar, QuadStyle::solid(theme.meter.track_bg).with_radius(4.0));
            let s0 = bar.x + t.sweep_lo_norm.clamp(0.0, 1.0) * bar.w;
            let s1 = bar.x + t.sweep_hi_norm.clamp(0.0, 1.0) * bar.w;
            if s1 - s0 > 1.0 {
                dl.quad(
                    Rect::new(s0, bar.y, (s1 - s0).max(2.0), bar.h),
                    QuadStyle::solid(col.with_alpha(0.36)).with_radius(4.0),
                );
            }
            let base_x = bar.x + t.base_norm.clamp(0.0, 1.0) * bar.w;
            dl.quad(
                Rect::new(base_x - 1.0, bar.y - 1.0, 2.0, bar.h + 2.0),
                QuadStyle::solid(theme.text.muted).with_radius(1.0),
            );
            let eff_x = bar.x + t.effective_norm.clamp(0.0, 1.0) * bar.w;
            dl.quad(
                Rect::new(eff_x - 3.5, bar.y - 1.5, 7.0, bar.h + 3.0),
                QuadStyle::solid(col).with_radius(3.5).with_emissive(0.35),
            );

            dl.push_hit(
                HitTarget::LensHandle(LensHandle::MacroTarget(idx)),
                HitShape::Rect(rr),
            );
            anchors.record_rect(LensHandle::MacroTarget(idx), rr);
        }
    }

    [cx, cy]
}

fn draw_split_zone_matrix(
    dl: &mut DisplayList,
    body: Rect,
    zones: &[SplitZoneView],
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let (key_map_rect, pads_rest) = body.split_top(72.0);
    let pads_rect = Rect::new(
        pads_rest.x,
        pads_rest.y + 10.0,
        pads_rest.w,
        (pads_rest.h - 10.0).max(60.0),
    );

    dl.panel(
        key_map_rect,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );
    let ki = key_map_rect.inset(10.0, 8.0);
    draw_mono_text_ui(
        dl,
        Rect::new(ki.x, ki.y, ki.w, 15.0),
        "KEY-RANGE ZONE MAP (C-1 .. G9)",
        ui.font.micro,
        true,
        theme.text.muted,
        TextAlign::Left,
        ui,
    );
    let bar_area = Rect::new(ki.x, ki.y + 20.0, ki.w, (ki.h - 20.0).max(18.0));
    dl.rounded(bar_area, theme.meter.track_bg, 3.0);
    let max_pitch_f = f32::from(MAX_MIDI_PITCH);
    for (idx, z) in zones.iter().enumerate() {
        let x0 = bar_area.x + (f32::from(z.low_midi) / max_pitch_f) * bar_area.w;
        let x1 = bar_area.x + (f32::from(z.high_midi.max(z.low_midi)) / max_pitch_f) * bar_area.w;
        let w = (x1 - x0).max(10.0);
        let zcol = theme.track_color(idx);
        dl.panel(
            Rect::new(x0, bar_area.y + 2.0, w, (bar_area.h - 4.0).max(8.0)),
            theme.dimmed(zcol, if z.selected { 0.85 } else { 0.55 }),
            if z.selected { theme.accent.edit } else { zcol },
            3.0,
            if z.selected { 1.5 } else { 1.0 },
            0.0,
        );
    }

    let mut focal = pads_rect.center();
    if zones.is_empty() {
        draw_empty_state_card(
            dl,
            pads_rect,
            "No Split event routes patched — connect East to voice rigs to build drum pads / key zones.",
            true,
            ui,
            theme,
        );
        return focal;
    }

    let cols = zones.len().clamp(1, 4);
    let rows = zones.len().div_ceil(cols).max(1);
    let gap = 8.0;
    let pw = ((pads_rect.w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(80.0);
    let ph =
        ((pads_rect.h - gap * (rows.saturating_sub(1) as f32)) / rows as f32).clamp(64.0, 148.0);
    for (idx, z) in zones.iter().enumerate() {
        let c = idx % cols;
        let r = idx / cols;
        let pr = Rect::new(
            pads_rect.x + c as f32 * (pw + gap),
            pads_rect.y + r as f32 * (ph + gap),
            pw,
            ph,
        );
        let zcol = if z.muted {
            theme.badges.bypass
        } else {
            theme.track_color(idx)
        };
        let act = z.activity.clamp(0.0, 1.0);
        dl.panel(
            pr,
            theme.tint_surface(zcol, 0.18 + act * 0.45),
            if z.selected { theme.accent.edit } else { zcol },
            theme.radii.panel,
            if z.selected { 2.0 } else { 1.2 },
            act * theme.glow.active_note,
        );
        let pi = pr.inset(10.0, 8.0);
        draw_mono_text_ui(
            dl,
            Rect::new(pi.x, pi.y, pi.w, 18.0),
            &z.target_name,
            ui.font.body,
            true,
            if z.muted {
                theme.text.muted
            } else {
                theme.text.primary
            },
            TextAlign::Left,
            ui,
        );
        draw_mono_text_ui(
            dl,
            Rect::new(pi.x, pi.y + 20.0, pi.w, 16.0),
            &format!("{} · vel {}", z.key_range_label, z.vel_range_label),
            ui.font.caption,
            false,
            accent,
            TextAlign::Left,
            ui,
        );
        if let Some(choke) = z.choke_group {
            let lbl = format!("Choke {choke}");
            let st = PillStyle::badge(theme.accent.warning_key, theme);
            let cw = measure_pill_width_ui(&lbl, st, ui);
            let ch_h = (ui.line_height(ui.font.micro) + 4.0).round().max(18.0);
            draw_pill_ui(
                dl,
                Rect::new(pi.x, pi.bottom() - ch_h, cw, ch_h),
                &lbl,
                st,
                ui,
            );
        }
        dl.push_hit(
            HitTarget::LensHandle(LensHandle::PadZone(idx)),
            HitShape::Rect(pr),
        );
        anchors.record_rect(LensHandle::PadZone(idx), pr);
        if z.selected {
            focal = pr.center();
        }
    }

    focal
}
