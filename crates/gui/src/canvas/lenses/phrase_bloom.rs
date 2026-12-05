//! `PhraseBloom` Lens (`Notes` — rational 960 PPQ polyphonic piano roll, velocity lane,
//! note-anchored `COMPOSE` continuation radial, and `/` tuplet subdivision prompt).

use super::chrome::{draw_dashed_line, draw_dashed_rect_outline};
use super::geometry::{
    bar_beat_grid, PhraseBloomLayout, LENS_HANDLE_NOTE_GATE, LENS_HANDLE_PHRASE_COMPOSE,
    LENS_HANDLE_PHRASE_GHOSTS, LENS_HANDLE_TUPLET_BACKDROP, LENS_HANDLE_TUPLET_OPTION,
    MIN_NOTE_VELOCITY, PHRASE_GUTTER_W_PX,
};
use super::LensAnchorRegistry;
use crate::display::{DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{eval_quad_bezier, HitShape, HitTarget};
use crate::metrics::UiMetrics;
use crate::theme::{Color, Theme};
use crate::widgets::primitives::eval_cubic_bezier;
use crate::widgets::primitives::{
    draw_mono_text_ui, draw_pill_ui, draw_safe_tag_ui, measure_pill_width_ui, mono_text_width_ui,
    PillStyle,
};
use cadence_app::lens::{LENS_HANDLE_HARMONY_OP, LENS_HANDLE_NOTE_EVENT};
use cadence_app::sheet::pluralize;
use cadence_app::view::{ComposeContinuationView, PhraseBloomLensView};
use std::f32::consts::TAU;

const PHRASE_VOICE_SPLINE_STEPS: usize = 20;
const PHRASE_TIE_ARC_STEPS: usize = 8;
const PHRASE_GATE_DOT_R_PX: f32 = 2.6;
const PHRASE_VEL_STEM_W_PX: f32 = 2.0;
const PHRASE_VEL_HEAD_R_PX: f32 = 4.0;
const PHRASE_VEL_HEAD_FOCUSED_R_PX: f32 = 5.2;
const COMPOSE_RADIAL_BASE_R_PX: f32 = 96.0;
const COMPOSE_RADIAL_DASH_COUNT: usize = 36;
const COMPOSE_PETAL_H_PX: f32 = 31.0;
const COMPOSE_PETAL_MIN_W_PX: f32 = 78.0;
const COMPOSE_PETAL_MAX_W_PX: f32 = 112.0;
const TUPLET_PROMPT_H_PX: f32 = 34.0;

#[inline]
fn is_black_key(midi: u8) -> bool {
    matches!(midi % 12, 1 | 3 | 6 | 8 | 10)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_phrase_bloom_lens(
    dl: &mut DisplayList,
    body: Rect,
    v: &PhraseBloomLensView,
    accent: Color,
    anchors: &mut LensAnchorRegistry,
    ui: &UiMetrics,
    theme: &Theme,
) -> [f32; 2] {
    let layout = PhraseBloomLayout::compute(body, v);
    let toolbar = layout.toolbar;
    let roll_area = layout.roll_area;
    let pitch_gutter = layout.pitch_gutter;
    let ruler_bar = layout.ruler_bar;
    let pitch_grid = layout.pitch_grid;
    let vel_area = layout.vel_area;
    let low_midi = layout.low_midi;
    let high_midi = layout.high_midi;
    let num_rows = layout.num_rows;
    let row_h = layout.row_h;

    // 1. Toolbar: right-aligned `[a] Compose` / `[Esc] Exit Compose`, `[B] Ghosts: ON/OFF`, and `P / L / R`.
    let ph = 20.0_f32.min(toolbar.h);
    let py = toolbar.y + (toolbar.h - ph) * 0.5;
    let mut rx = toolbar.right();

    for (idx, lbl) in [(2_u32, "R"), (1_u32, "L"), (0_u32, "P")] {
        let mut st = PillStyle::badge(theme.accent.modulation, theme);
        st.font_size = ui.font.caption;
        st.pad_x = 7.0;
        let w = measure_pill_width_ui(lbl, st, ui);
        rx -= w;
        let pr = Rect::new(rx, py, w, ph);
        draw_pill_ui(dl, pr, lbl, st, ui);
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_HARMONY_OP,
                index: idx,
            },
            HitShape::Rect(pr),
        );
        anchors.record_rect(LENS_HANDLE_HARMONY_OP, idx, pr);
        rx -= 4.0;
    }

    rx -= 4.0;
    let ghosts_lbl = if v.ghosts_visible {
        "[B] Ghosts: ON"
    } else {
        "[B] Ghosts: OFF"
    };
    let mut g_st = PillStyle::subtle(theme);
    g_st.font_size = ui.font.caption;
    g_st.pad_x = 8.0;
    g_st.radius = ph * 0.5;
    if v.ghosts_visible {
        g_st.fill = theme.badges.pointer.with_alpha(0.16);
        g_st.border = theme.badges.pointer.with_alpha(0.72);
        g_st.text_color = theme.badges.pointer;
        g_st.bold = true;
    } else {
        g_st.fill = theme.starfield.card_fill;
        g_st.border = theme.starfield.glass_border.with_alpha(0.55);
        g_st.text_color = theme.text.muted;
    }
    let gw = measure_pill_width_ui(ghosts_lbl, g_st, ui);
    rx -= gw;
    let ghosts_rect = Rect::new(rx, py, gw, ph);
    draw_pill_ui(dl, ghosts_rect, ghosts_lbl, g_st, ui);
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_PHRASE_GHOSTS,
            index: 0,
        },
        HitShape::Rect(ghosts_rect),
    );
    anchors.record_rect(LENS_HANDLE_PHRASE_GHOSTS, 0, ghosts_rect);
    rx -= 6.0;

    let compose_lbl = if v.compose_mode {
        "[Esc] Exit Compose"
    } else {
        "[a] Compose"
    };
    let mut c_st = PillStyle::subtle(theme);
    c_st.font_size = ui.font.caption;
    c_st.pad_x = 9.0;
    c_st.radius = ph * 0.5;
    if v.compose_mode {
        c_st.fill = theme.accent.edit.with_alpha(0.22);
        c_st.border = theme.accent.edit;
        c_st.border_width = 1.4;
        c_st.text_color = if theme.is_light() {
            theme.accent.edit
        } else {
            theme.accent.warning_key
        };
        c_st.bold = true;
        c_st.emissive = theme.glow.edit_border * 0.45;
    } else {
        c_st.fill = theme.starfield.card_fill;
        c_st.border = theme.accent.edit.with_alpha(0.58);
        c_st.text_color = theme.accent.warning_key;
        c_st.bold = true;
    }
    let cw_pill = measure_pill_width_ui(compose_lbl, c_st, ui);
    rx -= cw_pill;
    let compose_rect = Rect::new(rx, py, cw_pill, ph);
    draw_pill_ui(dl, compose_rect, compose_lbl, c_st, ui);
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_PHRASE_COMPOSE,
            index: 0,
        },
        HitShape::Rect(compose_rect),
    );
    anchors.record_rect(LENS_HANDLE_PHRASE_COMPOSE, 0, compose_rect);
    let left_max_x = (rx - 8.0).max(toolbar.x + 120.0);

    // Left-aligned Scale, Grid, Bar count, and Cursor Pitch/Tick capsules.
    let mut lx = toolbar.x;
    for (txt, col) in [
        (v.scale_label.clone(), accent),
        (format!("Grid {}", v.grid_label), theme.accent.routing),
        (
            format!(
                "{} · 960 PPQ",
                pluralize(usize::from(v.length_bars), "Bar", "Bars")
            ),
            theme.badges.conductor,
        ),
        (
            format!("Cursor {} @ {}t", v.cursor_note_name, v.cursor_tick),
            theme.accent.edit,
        ),
    ] {
        let mut st = PillStyle::badge(col, theme);
        st.font_size = ui.font.caption;
        st.pad_x = 6.5;
        let w = measure_pill_width_ui(&txt, st, ui);
        if lx + w > left_max_x {
            break;
        }
        draw_pill_ui(dl, Rect::new(lx, py, w, ph), &txt, st, ui);
        lx += w + 6.0;
    }

    // 2. Main 960 PPQ Piano Roll grid.
    dl.panel(
        roll_area,
        theme.surface.recessed,
        theme.border.subtle,
        theme.radii.panel,
        1.0,
        0.0,
    );

    dl.fill(
        Rect::new(
            roll_area.x + 1.0,
            ruler_bar.y + 1.0,
            roll_area.w - 2.0,
            ruler_bar.h - 1.0,
        ),
        theme.surface.header.with_alpha(0.72),
    );
    dl.fill(
        Rect::new(
            roll_area.x + 1.0,
            ruler_bar.bottom() - 1.0,
            roll_area.w - 2.0,
            1.0,
        ),
        theme.border.grid_bar.with_alpha(0.75),
    );

    for r_idx in 0..num_rows {
        let midi = high_midi - r_idx as u8;
        let ry = pitch_grid.y + r_idx as f32 * row_h;
        let pc = usize::from(midi % 12);
        let is_root = pc == usize::from(v.root_pitch_class % 12);
        let in_scale = v.scale_pitch_classes[pc];
        let black = is_black_key(midi);
        let row_bg = if is_root {
            theme.surface.key_root
        } else if in_scale {
            theme.surface.key_scale
        } else if black {
            theme.surface.key_black
        } else {
            theme.surface.key_white
        };
        dl.fill(Rect::new(pitch_grid.x, ry, pitch_grid.w, row_h), row_bg);
        dl.fill(
            Rect::new(pitch_grid.x, ry + row_h - 1.0, pitch_grid.w, 1.0),
            theme.border.grid_step,
        );

        dl.fill(
            Rect::new(pitch_gutter.x + 1.0, ry, pitch_gutter.w - 2.0, row_h - 1.0),
            if is_root {
                theme.tint_surface(accent, 0.28)
            } else if black {
                theme.surface.recessed
            } else {
                theme.surface.elevated
            },
        );
        let note_lbl = v
            .pitch_labels
            .get(usize::from(midi))
            .map_or("", String::as_str);
        if is_root || midi == v.cursor_midi || r_idx.is_multiple_of(2) {
            draw_mono_text_ui(
                dl,
                Rect::new(pitch_gutter.x + 4.0, ry, pitch_gutter.w - 8.0, row_h),
                note_lbl,
                ui.font.micro,
                is_root || midi == v.cursor_midi,
                if midi == v.cursor_midi {
                    theme.accent.edit
                } else if is_root {
                    accent
                } else {
                    theme.text.muted
                },
                TextAlign::Right,
                ui,
            );
        }
    }

    // Vertical grid lines and musical Bar/Beat ruler (`BAR 1 | 1.2 | 1.3 | ...`).
    let total_ticks = layout.total_ticks as f32;
    let (bars, beats_per_bar, ticks_per_beat) =
        bar_beat_grid(v.total_ticks, v.length_bars, v.time_signature);
    let ticks_per_bar = (total_ticks / bars as f32).max(1.0);
    let grid_ticks = v.grid_ticks.max(1) as f32;
    let sub_divs = (total_ticks / grid_ticks).round().clamp(1.0, 128.0) as usize;

    for i in 0..=sub_divs {
        let tick = i as f32 * grid_ticks;
        let gx = layout.tick_to_x(tick);
        let is_bar = (tick % ticks_per_bar).abs() < 1.0 || i == 0;
        let is_beat = (tick % ticks_per_beat).abs() < 1.0;
        let col = if is_bar {
            theme.border.grid_bar
        } else if is_beat {
            theme.border.grid_beat
        } else {
            theme.border.grid_step
        };
        dl.fill(Rect::new(gx, pitch_grid.y, 1.0, pitch_grid.h), col);
    }

    let total_beats = bars * beats_per_bar;
    for b_idx in 0..total_beats {
        let bar_num = b_idx / beats_per_bar + 1;
        let beat_in_bar = b_idx % beats_per_bar + 1;
        let tick = b_idx as f32 * ticks_per_beat;
        let bx = ruler_bar.x + (tick / total_ticks) * ruler_bar.w;
        let is_bar_start = beat_in_bar == 1;
        dl.fill(
            Rect::new(
                bx,
                if is_bar_start {
                    ruler_bar.y + 3.0
                } else {
                    ruler_bar.bottom() - 6.0
                },
                1.0,
                if is_bar_start { ruler_bar.h - 3.0 } else { 6.0 },
            ),
            if is_bar_start {
                theme.border.grid_bar
            } else {
                theme.border.grid_beat
            },
        );
        let beat_w = (ruler_bar.w / total_beats.max(1) as f32 - 4.0).max(20.0);
        let lbl = if is_bar_start {
            format!("BAR {bar_num}")
        } else {
            format!("{bar_num}.{beat_in_bar}")
        };
        if is_bar_start || beat_w >= 28.0 {
            draw_mono_text_ui(
                dl,
                Rect::new(bx + 5.0, ruler_bar.y, beat_w, ruler_bar.h - 1.0),
                &lbl,
                ui.font.nano,
                is_bar_start,
                if is_bar_start {
                    theme.text.primary
                } else {
                    theme.text.muted
                },
                TextAlign::Left,
                ui,
            );
        }
    }

    // Pitched sibling ghost capsules softly behind active foreground spans.
    dl.with_clip(pitch_grid, |dl| {
        if v.ghosts_visible {
            let ghost_col = theme.badges.pointer;
            for gs in &v.ghost_spans {
                if gs.midi_pitch < low_midi || gs.midi_pitch > high_midi {
                    continue;
                }
                let gx = layout.tick_to_x(gs.start_tick as f32);
                let gw = ((gs.dur_tick.max(1) as f32 / total_ticks) * pitch_grid.w)
                    .max(6.0)
                    .min(pitch_grid.right() - gx);
                let gy = layout.midi_to_row_y(gs.midi_pitch) + 2.0;
                let gh = (row_h - 4.0).max(3.5);
                let grect = Rect::new(gx, gy, gw, gh);
                dl.quad(
                    grect,
                    QuadStyle::solid(ghost_col.with_alpha(0.11)).with_radius(gh * 0.45),
                );
                draw_dashed_rect_outline(dl, grect, ghost_col.with_alpha(0.36), 1.0, 4.0, 3.5);
            }
        }
    });

    // Cursor cell highlight.
    let mut focal = pitch_grid.center();
    let mut cursor_head = focal;
    if v.cursor_midi >= low_midi && v.cursor_midi <= high_midi {
        let cx = layout.tick_to_x(v.cursor_tick as f32);
        let cw = ((grid_ticks / total_ticks) * pitch_grid.w).max(12.0);
        let cy = layout.midi_to_row_y(v.cursor_midi);
        let cur_rect = Rect::new(cx, cy, cw, row_h);
        dl.panel(
            cur_rect,
            theme.translucent_tint(theme.accent.edit_cursor, 0.28),
            theme.accent.edit_cursor.with_alpha(0.75),
            theme.radii.note,
            1.2,
            0.0,
        );
        focal = cur_rect.center();
        cursor_head = focal;
    }

    let span_geoms: Vec<_> = v.spans.iter().map(|sp| layout.span_geometry(sp)).collect();

    dl.with_clip(pitch_grid, |dl| {
        // Cubic Bezier voice-leading splines connecting sequential note/chord heads across time.
        for idx in 1..v.spans.len() {
            let prev_g = &span_geoms[idx - 1];
            let curr_g = &span_geoms[idx];
            if !prev_g.has_visible || !curr_g.has_visible {
                continue;
            }
            let x0 = (prev_g.nx + prev_g.gate_w * 0.85).min(curr_g.nx);
            let y0 = prev_g.lead_cy;
            let x1 = curr_g.nx + 2.0;
            let y1 = curr_g.lead_cy;
            if x1 <= x0 + 2.0 && (y1 - y0).abs() < 1.5 {
                continue;
            }
            let mx = (x0 + x1) * 0.5;
            let p0 = [x0, y0];
            let c0 = [mx, y0];
            let c1 = [mx, y1];
            let p1 = [x1, y1];
            let mut curve = Vec::with_capacity(PHRASE_VOICE_SPLINE_STEPS + 1);
            for s in 0..=PHRASE_VOICE_SPLINE_STEPS {
                let t = s as f32 / PHRASE_VOICE_SPLINE_STEPS as f32;
                let [bx, by] = eval_cubic_bezier(p0, c0, c1, p1, t);
                curve.push((bx, by));
            }
            let is_slide = v.spans[idx].slide || v.spans[idx - 1].slide;
            if is_slide {
                dl.polyline(&curve, 5.2, theme.accent.edit.with_alpha(0.24), 0.0, None);
                dl.polyline(
                    &curve,
                    2.2,
                    theme.accent.edit,
                    theme.glow.active_note * 0.55,
                    None,
                );
            } else {
                dl.polyline(
                    &curve,
                    1.25,
                    theme.accent.routing.with_alpha(0.44),
                    0.0,
                    None,
                );
            }
        }

        // Foreground vertical chord pillars, dual-layer slot + gate capsules, chord symbols & tuplets.
        for (sp_idx, sp) in v.spans.iter().enumerate() {
            let g = &span_geoms[sp_idx];
            let pitches = if sp.midi_pitches.is_empty() {
                &sp.midi_notes
            } else {
                &sp.midi_pitches
            };
            let is_focused = v.focused_span_index == Some(sp_idx);
            let vel = sp.velocity.clamp(0.15, 1.0);
            let note_col = if is_focused {
                theme.accent.edit
            } else if !sp.locks.is_empty() {
                theme.accent.modulation
            } else if sp.tuplet_group.is_some() {
                theme.accent.routing.mix(theme.accent.edit, 0.38)
            } else {
                theme.accent.routing
            };

            if pitches.len() >= 2 && g.has_visible && g.bot_y > g.top_y + 4.0 {
                let wash_w = g.gate_w.min(g.slot_w).clamp(6.0, 22.0);
                dl.quad(
                    Rect::new(g.nx + 1.0, g.top_y + 2.0, wash_w, g.bot_y - g.top_y - 4.0),
                    QuadStyle::solid(note_col.with_alpha(0.10)).with_radius(3.0),
                );
                dl.quad(
                    Rect::new(g.nx + 2.0, g.top_y + 2.0, 3.0, g.bot_y - g.top_y - 4.0),
                    QuadStyle::solid(note_col.with_alpha(0.58)).with_radius(1.5),
                );
            }

            let mut recorded_span_anchor = false;

            for &midi in pitches.iter().rev() {
                if midi < low_midi || midi > high_midi {
                    continue;
                }
                let (slot_rect, gate_rect, hit_rect, gate_handle_rect) = layout.note_rects(g, midi);
                let rad = (gate_rect.h * 0.46).min(6.5);

                dl.quad_full(
                    slot_rect,
                    QuadStyle {
                        color_top: note_col.with_alpha(0.18),
                        color_bottom: note_col.with_alpha(0.12),
                        radius: rad,
                        border_color: note_col.with_alpha(0.40),
                        border_width: 1.0,
                        emissive: 0.0,
                        hatch_period: 0.0,
                    },
                );

                let fill_top = note_col
                    .brighten(if is_focused { 0.24 } else { 0.15 })
                    .with_alpha(0.76 + 0.22 * vel);
                let fill_bot = note_col.with_alpha(0.58 + 0.34 * vel);
                dl.quad_full(
                    gate_rect,
                    QuadStyle {
                        color_top: fill_top,
                        color_bottom: fill_bot,
                        radius: rad,
                        border_color: if is_focused {
                            theme.text.primary
                        } else {
                            note_col.brighten(0.25)
                        },
                        border_width: if is_focused { 1.45 } else { 1.0 },
                        emissive: if is_focused {
                            theme.glow.active_note * 0.55
                        } else if vel > 0.85 {
                            theme.glow.active_note * 0.28
                        } else {
                            0.0
                        },
                        hatch_period: 0.0,
                    },
                );

                dl.push_hit(
                    HitTarget::LensHandle {
                        kind: LENS_HANDLE_NOTE_EVENT,
                        index: sp_idx as u32,
                    },
                    HitShape::Rect(hit_rect),
                );

                // Right-edge gate handle dot (`r = 2.6 px`) + dedicated `LENS_HANDLE_NOTE_GATE` hit zone.
                if gate_rect.w >= 9.0 {
                    let dr = PHRASE_GATE_DOT_R_PX;
                    let dx = (gate_rect.right() - dr - 2.2).max(gate_rect.x + dr + 1.0);
                    let dy = gate_rect.center()[1];
                    dl.quad(
                        Rect::new(dx - dr, dy - dr, dr * 2.0, dr * 2.0),
                        QuadStyle::solid(theme.text.primary.with_alpha(0.92)).with_radius(dr),
                    );
                    dl.push_hit(
                        HitTarget::LensHandle {
                            kind: LENS_HANDLE_NOTE_GATE,
                            index: sp_idx as u32,
                        },
                        HitShape::Rect(gate_handle_rect),
                    );
                }

                if sp.ratchet > 1 && gate_rect.w >= 10.0 {
                    for r in 1..sp.ratchet {
                        let rx = gate_rect.x + gate_rect.w * (f32::from(r) / f32::from(sp.ratchet));
                        dl.fill(
                            Rect::new(rx, gate_rect.y + 1.5, 1.0, (gate_rect.h - 3.0).max(2.0)),
                            theme.text.inverted.with_alpha(0.75),
                        );
                    }
                }

                if sp.tie_next {
                    let ax0 = gate_rect.right() - 2.0;
                    let ax1 = (gate_rect.right() + 16.0).min(pitch_grid.right());
                    let ay = gate_rect.y;
                    let p0 = [ax0, ay + 2.0];
                    let p1 = [(ax0 + ax1) * 0.5, (ay - 6.5).max(pitch_grid.y + 1.0)];
                    let p2 = [ax1, ay + 2.0];
                    let mut arc_pts = Vec::with_capacity(PHRASE_TIE_ARC_STEPS + 1);
                    for step in 0..=PHRASE_TIE_ARC_STEPS {
                        let [qx, qy] =
                            eval_quad_bezier(p0, p1, p2, step as f32 / PHRASE_TIE_ARC_STEPS as f32);
                        arc_pts.push((qx, qy));
                    }
                    dl.polyline(&arc_pts, 1.5, theme.text.primary, 0.0, None);
                }

                if !recorded_span_anchor {
                    anchors.record_rect(LENS_HANDLE_NOTE_EVENT, sp_idx as u32, gate_rect);
                    if is_focused {
                        focal = gate_rect.center();
                        cursor_head = gate_rect.center();
                    }
                    recorded_span_anchor = true;
                }
            }

            if let Some(chord) = &sp.chord_label {
                if g.has_visible {
                    let cy = (g.top_y - 14.0).max(pitch_grid.y + 1.0);
                    draw_mono_text_ui(
                        dl,
                        Rect::new(g.nx, cy, g.slot_w.max(54.0), 13.0),
                        chord,
                        ui.font.nano,
                        true,
                        if is_focused {
                            theme.accent.warning_key
                        } else {
                            theme.accent.focus
                        },
                        TextAlign::Left,
                        ui,
                    );
                }
            }

            if let Some(tg) = sp.tuplet_group {
                if tg.index == 0 && g.has_visible {
                    let mut grp_end_x = g.nx + g.slot_w * f32::from(tg.actual);
                    let mut grp_top_y = g.top_y;
                    let mut any_chord_in_grp = sp.chord_label.is_some();
                    for k in 1..usize::from(tg.actual) {
                        let Some(next_sp) = v.spans.get(sp_idx + k) else {
                            break;
                        };
                        if next_sp
                            .tuplet_group
                            .is_some_and(|ntg| ntg.actual == tg.actual && ntg.index == k as u8)
                        {
                            let ng = &span_geoms[sp_idx + k];
                            grp_end_x = grp_end_x.max(ng.nx + ng.slot_w);
                            if ng.has_visible {
                                grp_top_y = grp_top_y.min(ng.top_y);
                            }
                            any_chord_in_grp |= next_sp.chord_label.is_some();
                        }
                    }
                    let grp_w = (grp_end_x - g.nx).max(24.0).min(pitch_grid.right() - g.nx);
                    let chord_lift = if any_chord_in_grp { 14.0 } else { 0.0 };
                    let by = (grp_top_y - 16.0 - chord_lift).max(pitch_grid.y + 2.0);
                    let tup_lbl = format!("╰{}╯", tg.actual);
                    let lbl_w = mono_text_width_ui(&tup_lbl, ui.font.nano, ui) + 6.0;
                    let mid_x = g.nx + grp_w * 0.5;
                    let arm_l_end = (mid_x - lbl_w * 0.5).max(g.nx + 3.0);
                    let arm_r_start = (mid_x + lbl_w * 0.5).min(g.nx + grp_w - 3.0);
                    if arm_l_end > g.nx + 3.0 {
                        dl.polyline(
                            &[(g.nx, by + 10.0), (g.nx, by + 6.0), (arm_l_end, by + 6.0)],
                            1.2,
                            theme.accent.edit,
                            0.0,
                            None,
                        );
                    }
                    if g.nx + grp_w > arm_r_start + 3.0 {
                        dl.polyline(
                            &[
                                (arm_r_start, by + 6.0),
                                (g.nx + grp_w, by + 6.0),
                                (g.nx + grp_w, by + 10.0),
                            ],
                            1.2,
                            theme.accent.edit,
                            0.0,
                            None,
                        );
                    }
                    draw_mono_text_ui(
                        dl,
                        Rect::new(mid_x - lbl_w * 0.5, by, lbl_w, 13.0),
                        &tup_lbl,
                        ui.font.nano,
                        true,
                        theme.accent.edit,
                        TextAlign::Center,
                        ui,
                    );
                }
            }
        }
    });

    if let Some(ptick) = v.playhead_tick {
        let px = pitch_grid.x + ((ptick / total_ticks).clamp(0.0, 1.0)) * pitch_grid.w;
        dl.rounded_glow(
            Rect::new(px - 1.0, pitch_grid.y, 2.0, pitch_grid.h),
            theme.accent.playhead,
            1.0,
            theme.glow.playhead,
        );
    }

    if let Some(comp) = &v.compose_radial {
        let anchor_pt = comp
            .anchor_span_index
            .and_then(|idx| anchors.get((LENS_HANDLE_NOTE_EVENT, idx as u32)))
            .map(|(_, c)| c)
            .unwrap_or(cursor_head);
        draw_phrase_compose_radial(dl, pitch_grid, comp, anchor_pt, ui, theme);
    }

    if v.tuplet_split_prompt {
        draw_tuplet_split_prompt_bar(dl, pitch_grid, ui, theme);
    }

    // 3. Bottom synced `VEL` lollipop velocity lane (`1:1` horizontal alignment with `pitch_grid`).
    dl.panel(
        vel_area,
        theme.surface.recessed,
        if v.velocity_lane_focused {
            theme.accent.edit
        } else {
            theme.border.subtle
        },
        theme.radii.panel,
        if v.velocity_lane_focused { 1.5 } else { 1.0 },
        0.0,
    );
    let (vel_gutter, _vel_right) = vel_area.split_left(PHRASE_GUTTER_W_PX);
    draw_mono_text_ui(
        dl,
        vel_gutter.inset(4.0, 4.0),
        "VEL",
        ui.font.caption,
        true,
        if v.velocity_lane_focused {
            theme.accent.edit
        } else {
            theme.text.muted
        },
        TextAlign::Center,
        ui,
    );

    let vi = layout.vel_inner;
    if !vi.is_empty() {
        for frac in [0.25_f32, 0.50, 0.75] {
            dl.fill(
                Rect::new(vi.x, vi.y + vi.h * frac, vi.w, 1.0),
                theme
                    .border
                    .grid_step
                    .with_alpha(if (frac - 0.5).abs() < 0.01 {
                        0.85
                    } else {
                        0.45
                    }),
            );
        }
        for b_idx in 0..=bars {
            let gx = vi.x + (b_idx as f32 / bars as f32) * vi.w;
            dl.fill(
                Rect::new(gx, vi.y, 1.0, vi.h),
                theme.border.grid_bar.with_alpha(0.45),
            );
        }
        for (sp_idx, sp) in v.spans.iter().enumerate() {
            let is_focused = v.focused_span_index == Some(sp_idx);
            let sx = layout.vel_stem_x(sp.start_tick);
            let (head_y, vh) = layout.vel_to_head_y(sp.velocity.max(MIN_NOTE_VELOCITY));
            let col = if is_focused {
                theme.accent.edit
            } else {
                theme.accent.routing
            };
            let head_r = if is_focused {
                PHRASE_VEL_HEAD_FOCUSED_R_PX
            } else {
                PHRASE_VEL_HEAD_R_PX
            };

            dl.rounded(
                Rect::new(
                    sx - PHRASE_VEL_STEM_W_PX * 0.5,
                    head_y,
                    PHRASE_VEL_STEM_W_PX,
                    vh,
                ),
                col.with_alpha(if is_focused { 0.96 } else { 0.76 }),
                1.0,
            );
            let glow_r = head_r * 2.1;
            dl.quad(
                Rect::new(sx - glow_r, head_y - glow_r, glow_r * 2.0, glow_r * 2.0),
                QuadStyle::radial_glow(
                    col.with_alpha(if is_focused { 0.36 } else { 0.18 }),
                    glow_r,
                    0.0,
                ),
            );
            dl.quad(
                Rect::new(sx - head_r, head_y - head_r, head_r * 2.0, head_r * 2.0),
                QuadStyle::solid(col)
                    .with_radius(head_r)
                    .with_border(
                        theme
                            .text
                            .primary
                            .with_alpha(if is_focused { 0.95 } else { 0.55 }),
                        1.1,
                    )
                    .with_emissive(if is_focused { 0.36 } else { 0.14 }),
            );
        }

        if let Some(ptick) = v.playhead_tick {
            let px = vi.x + ((ptick / total_ticks).clamp(0.0, 1.0)) * vi.w;
            dl.fill(
                Rect::new(px - 0.75, vi.y, 1.5, vi.h),
                theme.accent.playhead.with_alpha(0.75),
            );
        }
    }

    if let Some(comp) = &v.compose_radial {
        let dot_suffix = if comp.dotted && !comp.dur_label.ends_with('.') {
            "."
        } else {
            ""
        };
        let status_txt = format!(
            "COMPOSE: {}{} ({}t) · uiopymnbr write · 1..4 dur · . dot · /2..5 split · = tie · Esc browse",
            comp.dur_label, dot_suffix, comp.dur_ticks
        );
        draw_mono_text_ui(
            dl,
            Rect::new(
                vel_area.x + 12.0,
                vel_area.bottom() - 16.0,
                (vel_area.w - 24.0).max(40.0),
                14.0,
            ),
            &status_txt,
            ui.font.nano,
            true,
            theme.accent.warning_key,
            TextAlign::Center,
            ui,
        );
    }

    focal
}

/// Render the note-head anchored 9-petal `COMPOSE` continuation radial (`uiopymnbr`)
/// clamped cleanly inside `pitch_grid` with pairwise capsule relaxation.
fn draw_phrase_compose_radial(
    dl: &mut DisplayList,
    pitch_grid: Rect,
    comp: &ComposeContinuationView,
    note_head: [f32; 2],
    ui: &UiMetrics,
    theme: &Theme,
) {
    if pitch_grid.is_empty() || comp.petals.is_empty() {
        return;
    }
    let scale = ui.ui_scale;
    let ring_r = (COMPOSE_RADIAL_BASE_R_PX * scale)
        .min(pitch_grid.h * 0.35)
        .min(pitch_grid.w * 0.22)
        .max(66.0);
    let pad_x = ring_r + 52.0 * scale;
    let pad_y = ring_r + 22.0 * scale;
    let rcx = note_head[0].clamp(
        (pitch_grid.x + pad_x).min(pitch_grid.center()[0]),
        (pitch_grid.right() - pad_x).max(pitch_grid.center()[0]),
    );
    let rcy = note_head[1].clamp(
        (pitch_grid.y + pad_y).min(pitch_grid.center()[1]),
        (pitch_grid.bottom() - pad_y).max(pitch_grid.center()[1]),
    );

    dl.with_clip(pitch_grid, |dl| {
        let aura_r = ring_r * 1.18;
        dl.quad(
            Rect::new(rcx - aura_r, rcy - aura_r, aura_r * 2.0, aura_r * 2.0),
            QuadStyle::radial_glow(theme.accent.edit.with_alpha(0.09), aura_r, 0.0),
        );

        if (rcx - note_head[0]).hypot(rcy - note_head[1]) > 6.0 {
            draw_dashed_line(
                dl,
                note_head,
                [rcx, rcy],
                1.2,
                theme.accent.edit.with_alpha(0.65),
                4.0,
                3.5,
            );
        }

        let dash_step = TAU / COMPOSE_RADIAL_DASH_COUNT as f32;
        let dash_arc = dash_step * 0.45;
        for i in 0..COMPOSE_RADIAL_DASH_COUNT {
            let a0 = i as f32 * dash_step;
            let a1 = a0 + dash_arc;
            dl.polyline(
                &[
                    (rcx + ring_r * a0.cos(), rcy + ring_r * a0.sin()),
                    (rcx + ring_r * a1.cos(), rcy + ring_r * a1.sin()),
                ],
                1.1,
                theme.accent.edit.with_alpha(0.42),
                0.0,
                None,
            );
        }

        let safe_roll = pitch_grid.inset(4.0, 4.0);
        let ph = (COMPOSE_PETAL_H_PX * scale).round().max(28.0);
        let top_fz = ui.font.caption;
        let sub_fz = ui.font.nano;

        let mut rects: Vec<Rect> = Vec::with_capacity(comp.petals.len());
        let mut top_lines: Vec<String> = Vec::with_capacity(comp.petals.len());
        let mut colors: Vec<Color> = Vec::with_capacity(comp.petals.len());

        for petal in &comp.petals {
            let top_txt = format!("[{}] {}", petal.key, petal.preview_label);
            let pw = (mono_text_width_ui(&top_txt, top_fz, ui).max(mono_text_width_ui(
                petal.label,
                sub_fz,
                ui,
            )) + 16.0)
                .clamp(
                    COMPOSE_PETAL_MIN_W_PX * scale,
                    COMPOSE_PETAL_MAX_W_PX * scale,
                );
            let rad = petal.angle_deg.to_radians();
            let px = (rcx + (ring_r * 1.12) * rad.cos() - pw * 0.5)
                .clamp(safe_roll.x, (safe_roll.right() - pw).max(safe_roll.x));
            let py = (rcy + (ring_r * 1.05) * rad.sin() - ph * 0.5)
                .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));

            let pcol = match petal.degree_delta {
                None => theme.badges.bypass,
                Some(0) => theme.accent.focus,
                Some(1 | 2) => theme.accent.routing,
                Some(4 | -4) => theme.accent.playhead,
                Some(d) if d >= 7 => theme.accent.modulation,
                Some(_) => theme.accent.edit,
            };
            rects.push(Rect::new(px, py, pw, ph));
            top_lines.push(top_txt);
            colors.push(pcol);
        }

        let head_clear = Rect::new(note_head[0] - 20.0, note_head[1] - 10.0, 40.0, 20.0);
        for _ in 0..10 {
            for i in 0..rects.len() {
                let inter_h = rects[i].intersect(head_clear);
                if !inter_h.is_empty() {
                    let dy = if rects[i].center()[1] <= note_head[1] {
                        -(inter_h.h + 4.0)
                    } else {
                        inter_h.h + 4.0
                    };
                    rects[i].y = (rects[i].y + dy)
                        .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));
                }
                for j in (i + 1)..rects.len() {
                    let pad_a = rects[i].expand(4.5);
                    let pad_b = rects[j].expand(4.5);
                    let inter = pad_a.intersect(pad_b);
                    if !inter.is_empty() {
                        if inter.w < inter.h {
                            let push = inter.w * 0.52;
                            let sign = if rects[i].center()[0] <= rects[j].center()[0] {
                                -1.0
                            } else {
                                1.0
                            };
                            rects[i].x = (rects[i].x + sign * push).clamp(
                                safe_roll.x,
                                (safe_roll.right() - rects[i].w).max(safe_roll.x),
                            );
                            rects[j].x = (rects[j].x - sign * push).clamp(
                                safe_roll.x,
                                (safe_roll.right() - rects[j].w).max(safe_roll.x),
                            );
                        } else {
                            let push = inter.h * 0.52;
                            let sign = if rects[i].center()[1] <= rects[j].center()[1] {
                                -1.0
                            } else {
                                1.0
                            };
                            rects[i].y = (rects[i].y + sign * push)
                                .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));
                            rects[j].y = (rects[j].y - sign * push)
                                .clamp(safe_roll.y, (safe_roll.bottom() - ph).max(safe_roll.y));
                        }
                    }
                }
            }
        }

        for (idx, pr) in rects.iter().enumerate() {
            let [pcx, pcy] = pr.center();
            let dx = pcx - rcx;
            let dy = pcy - rcy;
            let len = dx.hypot(dy);
            if len > 20.0 {
                let ux = dx / len;
                let uy = dy / len;
                dl.polyline(
                    &[(rcx + ux * 16.0, rcy + uy * 16.0), (pcx, pcy)],
                    0.95,
                    colors[idx].with_alpha(0.24),
                    0.0,
                    None,
                );
            }
        }

        let top_line_h = (ph * 0.50).max(14.0);
        let sub_line_y_off = (ph * 0.50).max(14.0);
        let sub_line_h = (ph - sub_line_y_off - 2.0).max(11.0);
        for (idx, ((petal, pr), top_txt)) in comp
            .petals
            .iter()
            .zip(rects.iter())
            .zip(top_lines.iter())
            .enumerate()
        {
            let pcol = colors[idx];
            dl.quad_full(
                *pr,
                QuadStyle {
                    color_top: theme.surface.overlay.with_alpha(0.94),
                    color_bottom: theme.surface.recessed.with_alpha(0.95),
                    radius: 9.5,
                    border_color: pcol.with_alpha(0.78),
                    border_width: 1.2,
                    emissive: 0.08,
                    hatch_period: 0.0,
                },
            );
            draw_mono_text_ui(
                dl,
                Rect::new(pr.x + 5.0, pr.y + 2.0, pr.w - 10.0, top_line_h),
                top_txt,
                top_fz,
                true,
                theme.text.primary,
                TextAlign::Center,
                ui,
            );
            draw_mono_text_ui(
                dl,
                Rect::new(pr.x + 5.0, pr.y + sub_line_y_off, pr.w - 10.0, sub_line_h),
                petal.label,
                sub_fz,
                false,
                pcol,
                TextAlign::Center,
                ui,
            );
            dl.push_hit(HitTarget::RadialPetal(idx), HitShape::Rect(*pr));
        }
    });
}

/// Render the centered floating amber-rimmed `/` Tuplet Subdivision Prompt Bar inside `pitch_grid`,
/// co-emitting explicit [`HitTarget::LensHandle`] regions so clicks dispatch cleanly without leaking.
fn draw_tuplet_split_prompt_bar(
    dl: &mut DisplayList,
    pitch_grid: Rect,
    ui: &UiMetrics,
    theme: &Theme,
) {
    let entries: [(u32, &str, &str); 5] = [
        (2, "2", "÷2"),
        (3, "3", "÷3 ╰3╯"),
        (4, "4", "÷4"),
        (5, "5", "÷5 ╰5╯"),
        (0, "Esc", "Cancel"),
    ];
    let prefix = "Split Span into Tuplet:";
    let fz = ui.font.caption;
    let mut bar_w = mono_text_width_ui(prefix, fz, ui) + 28.0;
    for (_, key, desc) in entries {
        bar_w += mono_text_width_ui(key, ui.font.micro, ui)
            + 16.0
            + mono_text_width_ui(desc, fz, ui)
            + 16.0;
    }
    bar_w = bar_w.min((pitch_grid.w - 20.0).max(180.0));
    let bar_h = (TUPLET_PROMPT_H_PX * ui.ui_scale.max(1.0)).min(46.0);
    let bx = pitch_grid.x + (pitch_grid.w - bar_w) * 0.5;
    let by = (pitch_grid.bottom() - bar_h - 14.0).max(pitch_grid.y + 8.0);
    let bar_rect = Rect::new(bx, by, bar_w, bar_h);

    dl.quad_full(
        bar_rect,
        QuadStyle {
            color_top: theme.surface.overlay.with_alpha(0.96),
            color_bottom: theme.surface.recessed.with_alpha(0.96),
            radius: bar_h * 0.5,
            border_color: theme.accent.edit,
            border_width: 1.5,
            emissive: theme.glow.edit_border * 0.45,
            hatch_period: 0.0,
        },
    );
    dl.push_hit(
        HitTarget::LensHandle {
            kind: LENS_HANDLE_TUPLET_BACKDROP,
            index: 0,
        },
        HitShape::Rect(bar_rect),
    );

    let mut cx = bar_rect.x + 14.0;
    let pref_w = mono_text_width_ui(prefix, fz, ui);
    draw_mono_text_ui(
        dl,
        Rect::new(cx, bar_rect.y, pref_w, bar_rect.h),
        prefix,
        fz,
        true,
        theme.accent.warning_key,
        TextAlign::Left,
        ui,
    );
    cx += pref_w + 10.0;

    let tag_h = (ui.line_height(ui.font.micro) + 4.0).clamp(18.0, bar_rect.h - 6.0);
    let tag_y = bar_rect.y + (bar_rect.h - tag_h) * 0.5;
    for (idx, (option_idx, key, desc)) in entries.into_iter().enumerate() {
        let opt_start_x = cx;
        let is_cancel = option_idx == 0;
        let kcol = if is_cancel {
            theme.badges.bypass
        } else {
            theme.accent.edit
        };
        let kw = draw_safe_tag_ui(dl, cx, tag_y, tag_h, key, !is_cancel, kcol, ui, theme);
        cx += kw + 5.0;
        let dw = mono_text_width_ui(desc, fz, ui);
        if cx + dw > bar_rect.right() - 10.0 {
            let opt_rect = Rect::new(
                opt_start_x - 2.0,
                bar_rect.y + 2.0,
                kw + 4.0,
                bar_rect.h - 4.0,
            );
            dl.push_hit(
                HitTarget::LensHandle {
                    kind: LENS_HANDLE_TUPLET_OPTION,
                    index: option_idx,
                },
                HitShape::Rect(opt_rect),
            );
            break;
        }
        draw_mono_text_ui(
            dl,
            Rect::new(cx, bar_rect.y, dw + 2.0, bar_rect.h),
            desc,
            fz,
            !is_cancel,
            if is_cancel {
                theme.text.muted
            } else {
                theme.text.primary
            },
            TextAlign::Left,
            ui,
        );
        let opt_end_x = cx + dw + 2.0;
        let opt_rect = Rect::new(
            opt_start_x - 3.0,
            bar_rect.y + 2.0,
            (opt_end_x - opt_start_x + 6.0).max(16.0),
            bar_rect.h - 4.0,
        );
        dl.push_hit(
            HitTarget::LensHandle {
                kind: LENS_HANDLE_TUPLET_OPTION,
                index: option_idx,
            },
            HitShape::Rect(opt_rect),
        );
        cx += dw + if idx + 1 < entries.len() { 12.0 } else { 0.0 };
    }
}
