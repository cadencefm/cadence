//! Step × pitch `PianoRollView` (`Notes` & `Euclidean` with scale-degree row shading,
//! smooth horizontal scrolling for >16-step patterns, synced `VEL` velocity lane, real
//! meter bar dividers, velocity opacity, gate width, ratchet subdivisions, probability
//! badges, slide ramps, and sibling Ghost Reference dots) plus `Section` synchronized
//! `EnsembleStaveView` with live playhead cursor.

use crate::display::{centered_window_start, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_pill, measure_pill_width, CardFrameSpec, PillStyle,
};
use cadence_app::view::{EnsembleStaveView, PianoRollView};

const HEADER_H: f32 = 32.0;
const GUTTER_W: f32 = 58.0;
const GHOST_RAIL_H: f32 = 16.0;
const VEL_LANE_H: f32 = 42.0;
const MIN_STEP_W: f32 = 28.0;

fn is_black_midi(midi: u8) -> bool {
    matches!(midi % 12, 1 | 3 | 6 | 8 | 10)
}

/// Draw the shared Leaf Drawer frame & header bar, returning the inner plot [`Rect`].
pub(crate) fn draw_drawer_shell(
    dl: &mut DisplayList,
    rect: Rect,
    kind_badge: &str,
    title: &str,
    meta_right: &str,
    has_focus: bool,
    theme: &Theme,
) -> Rect {
    let outer = rect.inset(8.0, 2.0);
    draw_card_frame(
        dl,
        outer,
        CardFrameSpec {
            fill_top: theme.surface.elevated,
            fill_bottom: theme.surface.recessed,
            border: if has_focus {
                theme.border.focused
            } else {
                theme.border.hairline
            },
            border_width: if has_focus { 1.6 } else { 1.0 },
            radius: theme.radii.panel,
            emissive: if has_focus {
                theme.glow.focus_border * 0.8
            } else {
                0.0
            },
            left_rail: None,
            top_rail: has_focus.then_some(theme.accent.focus),
        },
        theme,
    );

    let (hdr, body) = outer.split_top(HEADER_H);
    dl.fill(
        Rect::new(outer.x + 1.0, hdr.bottom() - 1.0, outer.w - 2.0, 1.0),
        theme.border.hairline,
    );

    let pill_h = 20.0;
    let pill_y = hdr.y + (hdr.h - pill_h) * 0.5;
    let k_st = if has_focus {
        PillStyle::solid_accent(theme.accent.focus, 0.25, theme)
    } else {
        PillStyle::subtle(theme)
    };
    let kw = measure_pill_width(kind_badge, k_st, theme);
    draw_pill(
        dl,
        Rect::new(hdr.x + 10.0, pill_y, kw, pill_h),
        kind_badge,
        k_st,
        theme,
    );

    let focus_lbl = if has_focus {
        "DRAWER FOCUS [Tab]"
    } else {
        "[Tab] Focus Drawer"
    };
    let fst = if has_focus {
        PillStyle::badge(theme.accent.focus, theme)
    } else {
        PillStyle::subtle(theme)
    };
    let fw = measure_pill_width(focus_lbl, fst, theme);
    draw_pill(
        dl,
        Rect::new(hdr.right() - fw - 10.0, pill_y, fw, pill_h),
        focus_lbl,
        fst,
        theme,
    );

    let meta_w = (hdr.w * 0.44).min(460.0);
    let meta_x = (hdr.right() - fw - 18.0 - meta_w).max(hdr.x + kw + 120.0);
    if meta_x + meta_w <= hdr.right() - fw - 14.0 {
        draw_mono_text(
            dl,
            Rect::new(meta_x, hdr.y, meta_w, hdr.h),
            meta_right,
            theme.font.small,
            false,
            theme.text.secondary,
            TextAlign::Right,
            theme,
        );
    }

    let title_x = hdr.x + 10.0 + kw + 8.0;
    let title_w = (meta_x - title_x - 8.0).max(40.0);
    draw_mono_text(
        dl,
        Rect::new(title_x, hdr.y, title_w, hdr.h),
        title,
        theme.font.body,
        true,
        theme.text.primary,
        TextAlign::Left,
        theme,
    );

    body.inset(10.0, 8.0)
}

/// Render the docked `PianoRollView` and return the `[x, y]` center of the active cursor cell.
pub fn draw_piano_roll_drawer(
    dl: &mut DisplayList,
    rect: Rect,
    pr: &PianoRollView,
    has_focus: bool,
    theme: &Theme,
) -> [f32; 2] {
    if rect.is_empty() {
        return rect.center();
    }
    dl.with_clip(rect, |dl| {
        let n_steps = pr.length_steps.max(1) as usize;
        let approx_grid_w = (rect.w - 36.0 - GUTTER_W).max(160.0);
        let max_vis_steps = ((approx_grid_w / MIN_STEP_W).floor() as usize).max(16);
        let vis_steps = if n_steps > 16 {
            n_steps.min(max_vis_steps.min(32))
        } else {
            n_steps
        };
        let step_start = centered_window_start(pr.cursor_step as usize, n_steps, vis_steps);
        let step_end = (step_start + vis_steps).min(n_steps);

        let scroll_tag = if vis_steps < n_steps {
            format!(" · View {}-{}", step_start + 1, step_end)
        } else {
            String::new()
        };
        let meta = format!(
            "{} · {}st (1/{} · {}/4){} · Step {} · {}",
            pr.scale_label,
            pr.length_steps,
            pr.step_div.max(1) as u16 * 4,
            pr.beats_per_bar.max(1),
            scroll_tag,
            pr.cursor_step + 1,
            pr.cursor_note_name,
        );
        let inner = draw_drawer_shell(dl, rect, "PIANO ROLL", &pr.title, &meta, has_focus, theme);
        if inner.is_empty() {
            return rect.center();
        }

        let (ghost_band, below_ghost) = inner.split_top(GHOST_RAIL_H);
        let vel_h = if below_ghost.h >= 150.0 {
            VEL_LANE_H
        } else {
            0.0
        };
        let vel_gap = if vel_h > 0.0 { 4.0 } else { 0.0 };
        let roll_band = Rect::new(
            below_ghost.x,
            below_ghost.y,
            below_ghost.w,
            (below_ghost.h - vel_h - vel_gap).max(48.0),
        );
        let vel_band = Rect::new(
            below_ghost.x,
            roll_band.bottom() + vel_gap,
            below_ghost.w,
            vel_h,
        );

        let vis_rows = (roll_band.h / 18.0).floor().clamp(8.0, 15.0) as usize;
        let lowest_midi = compute_pitch_window_low(pr, vis_rows);
        let highest_midi = lowest_midi.saturating_add((vis_rows - 1) as u8).min(127);

        let grid_rect = Rect::new(
            roll_band.x + GUTTER_W,
            roll_band.y,
            (roll_band.w - GUTTER_W).max(24.0),
            roll_band.h,
        );
        let vel_grid = Rect::new(
            vel_band.x + GUTTER_W,
            vel_band.y,
            (vel_band.w - GUTTER_W).max(24.0),
            vel_band.h,
        );

        let step_w = grid_rect.w / vis_steps as f32;
        let row_h = grid_rect.h / vis_rows as f32;
        let step_per_beat = pr.step_div.max(1) as usize;
        let bar_steps = (step_per_beat * usize::from(pr.beats_per_bar.max(1))).max(1);

        // 1. Top Ghost Reference & step/bar ruler rail.
        draw_mono_text(
            dl,
            Rect::new(ghost_band.x, ghost_band.y, GUTTER_W - 4.0, ghost_band.h),
            "GHOST",
            10.0,
            true,
            theme.text.muted,
            TextAlign::Right,
            theme,
        );
        for st in step_start..step_end {
            let local_st = st - step_start;
            let sx = grid_rect.x + local_st as f32 * step_w;
            if st.is_multiple_of(bar_steps) {
                let bar_num = (st / bar_steps) + 1;
                draw_mono_text(
                    dl,
                    Rect::new(sx + 2.0, ghost_band.y, step_w * 2.5, ghost_band.h),
                    &format!("B{bar_num}"),
                    10.0,
                    true,
                    theme.text.secondary,
                    TextAlign::Left,
                    theme,
                );
            } else if st.is_multiple_of(step_per_beat) && step_w * (step_per_beat as f32) >= 24.0 {
                draw_mono_text(
                    dl,
                    Rect::new(sx + 2.0, ghost_band.y, step_w * 2.0, ghost_band.h),
                    &format!("{}", st + 1),
                    9.5,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                    theme,
                );
            }
        }
        for &(g_step, _) in &pr.ghost_steps {
            let gs = g_step as usize;
            if gs >= step_start && gs < step_end {
                let gx = grid_rect.x + ((gs - step_start) as f32 + 0.5) * step_w;
                let gy = ghost_band.y + ghost_band.h * 0.5;
                dl.rounded_glow(
                    Rect::new(gx - 3.0, gy - 3.0, 6.0, 6.0),
                    theme.badges.variation,
                    3.0,
                    theme.glow.override_bar * 0.5,
                );
                dl.fill(
                    Rect::new(gx - 0.5, grid_rect.y, 1.0, grid_rect.h),
                    theme.translucent_tint(theme.badges.variation, 0.55),
                );
            }
        }

        // 2. Pitch rows + scale-degree shaded left keyboard gutter.
        for row_idx in 0..vis_rows {
            let midi = highest_midi.saturating_sub(row_idx as u8);
            let ry = grid_rect.y + row_idx as f32 * row_h;
            let is_black = is_black_midi(midi);
            let is_c = midi.is_multiple_of(12);
            let is_cur_row = midi == pr.cursor_midi;
            let is_root = pr.is_scale_root(midi);
            let in_scale = pr.is_in_scale(midi);

            let gutter_fill = if is_cur_row {
                theme.surface.selection
            } else if is_root {
                theme.surface.key_root
            } else if in_scale {
                theme.surface.key_scale
            } else if is_black {
                theme.surface.key_black
            } else {
                theme.surface.key_white
            };
            dl.panel(
                Rect::new(roll_band.x, ry, GUTTER_W - 2.0, row_h),
                gutter_fill,
                theme.border.subtle,
                2.0,
                0.5,
                0.0,
            );
            // Left accent pip on scale tonic rows.
            if is_root {
                dl.fill(
                    Rect::new(roll_band.x + 1.0, ry + 2.0, 3.0, (row_h - 4.0).max(2.0)),
                    theme.accent.focus,
                );
            }
            if is_c || is_root || is_cur_row || row_h >= 15.0 {
                draw_mono_text(
                    dl,
                    Rect::new(roll_band.x + 5.0, ry, GUTTER_W - 11.0, row_h),
                    pr.pitch_label(midi),
                    10.0,
                    is_root || is_cur_row || is_c,
                    if is_cur_row {
                        theme.accent.edit
                    } else if is_root {
                        theme.accent.focus
                    } else if in_scale {
                        theme.text.primary
                    } else {
                        theme.text.muted
                    },
                    TextAlign::Right,
                    theme,
                );
            }

            let row_bg = if is_cur_row {
                theme.surface.active_row
            } else if is_root {
                theme.surface.key_root
            } else if in_scale {
                theme.surface.key_scale
            } else if is_black {
                theme.surface.recessed
            } else {
                theme.surface.canvas
            };
            dl.fill(Rect::new(grid_rect.x, ry, grid_rect.w, row_h), row_bg);
            dl.fill(
                Rect::new(grid_rect.x, ry + row_h - 0.75, grid_rect.w, 0.75),
                if is_root {
                    theme.border.grid_bar
                } else if is_c {
                    theme.border.grid_beat
                } else {
                    theme.grid_line(false)
                },
            );
        }

        // 3. Vertical step / beat / real-meter bar grid lines.
        for local_st in 0..=vis_steps {
            let st = step_start + local_st;
            let sx = grid_rect.x + local_st as f32 * step_w;
            let col = if st.is_multiple_of(bar_steps) {
                theme.grid_line(true)
            } else if st.is_multiple_of(step_per_beat) {
                theme.border.grid_beat
            } else {
                theme.grid_line(false)
            };
            let line_w = if st.is_multiple_of(bar_steps) {
                1.5
            } else {
                1.0
            };
            dl.fill(Rect::new(sx, grid_rect.y, line_w, grid_rect.h), col);
        }

        // 4. Note spans (`velocity` alpha, `gate` width, `micro` shift, `ratchet` subdivisions, `prob` badge, `slide`).
        dl.with_clip(grid_rect, |dl| {
            for note in &pr.notes {
                if note.midi_pitch < lowest_midi || note.midi_pitch > highest_midi {
                    continue;
                }
                let st = note.step as usize;
                let end_approx = st + (note.gate.ceil().max(1.0) as usize);
                if end_approx < step_start || st >= step_end {
                    continue;
                }
                let row_idx = (highest_midi - note.midi_pitch) as usize;
                let ny = grid_rect.y + row_idx as f32 * row_h + 1.5;
                let nh = (row_h - 3.0).max(4.0);
                let micro_off = (f32::from(note.micro) / 100.0) * step_w;
                let nx = grid_rect.x + (st as f32 - step_start as f32) * step_w + micro_off + 1.0;
                let nw = (note.gate.max(0.12) * step_w - 2.0).max(5.0);

                let vel = note.velocity.clamp(0.1, 1.0);
                let base_col = if vel >= 0.95 {
                    theme.accent.edit
                } else {
                    theme.accent.focus
                };
                let fill = theme.dimmed(base_col, 0.36 + 0.62 * vel);
                let glow = theme.glow.active_note * vel * 0.7;

                let r_count = note.ratchet.max(1) as usize;
                if r_count > 1 {
                    let sub_gap = 1.5;
                    let sub_w = ((nw - sub_gap * (r_count - 1) as f32) / r_count as f32).max(2.0);
                    for ri in 0..r_count {
                        let rx = nx + ri as f32 * (sub_w + sub_gap);
                        dl.panel(
                            Rect::new(rx, ny, sub_w, nh),
                            fill,
                            base_col,
                            theme.radii.note,
                            1.0,
                            glow,
                        );
                    }
                } else if note.probability < 0.995 {
                    dl.hatched_band(
                        Rect::new(nx, ny, nw, nh),
                        fill,
                        theme.badges.variation,
                        theme.radii.note,
                        8.0,
                        glow * 0.5,
                    );
                } else {
                    dl.panel(
                        Rect::new(nx, ny, nw, nh),
                        fill,
                        base_col,
                        theme.radii.note,
                        1.0,
                        glow,
                    );
                }

                if note.slide {
                    let sx0 = nx + nw - 4.0;
                    let sx1 = nx + nw + step_w * 0.35;
                    dl.polyline(
                        &[(sx0, ny + nh * 0.7), (sx1, ny + nh * 0.2)],
                        2.0,
                        theme.accent.edit,
                        theme.glow.active_note * 0.5,
                        None,
                    );
                }

                if (r_count > 1 || note.probability < 0.995) && nw >= 22.0 && nh >= 11.0 {
                    let badge_txt = if r_count > 1 && note.probability < 0.995 {
                        format!("×{r_count} {}%", (note.probability * 100.0).round() as u32)
                    } else if r_count > 1 {
                        format!("×{r_count}")
                    } else {
                        format!("?{}%", (note.probability * 100.0).round() as u32)
                    };
                    draw_mono_text(
                        dl,
                        Rect::new(nx + 3.0, ny, nw - 4.0, nh),
                        &badge_txt,
                        9.5,
                        true,
                        theme.text.inverted,
                        TextAlign::Left,
                        theme,
                    );
                }
            }
        });

        // 5. Synced bottom `VEL` velocity lane aligned 1:1 with visible steps.
        if vel_h > 0.0 {
            dl.panel(
                Rect::new(vel_band.x, vel_band.y, GUTTER_W - 2.0, vel_band.h),
                theme.surface.recessed,
                theme.border.subtle,
                2.0,
                0.75,
                0.0,
            );
            draw_mono_text(
                dl,
                Rect::new(vel_band.x + 4.0, vel_band.y, GUTTER_W - 10.0, vel_band.h),
                "VEL",
                10.0,
                true,
                theme.text.secondary,
                TextAlign::Right,
                theme,
            );
            dl.panel(
                vel_grid,
                theme.surface.recessed,
                theme.border.subtle,
                2.0,
                0.75,
                0.0,
            );
            // 50% horizontal guide + matching beat/bar dividers.
            dl.fill(
                Rect::new(vel_grid.x, vel_grid.y + vel_grid.h * 0.5, vel_grid.w, 1.0),
                theme.grid_line(false),
            );
            for local_st in 0..=vis_steps {
                let st = step_start + local_st;
                let sx = vel_grid.x + local_st as f32 * step_w;
                let col = if st.is_multiple_of(bar_steps) {
                    theme.grid_line(true)
                } else if st.is_multiple_of(step_per_beat) {
                    theme.border.grid_beat
                } else {
                    theme.grid_line(false)
                };
                dl.fill(Rect::new(sx, vel_grid.y, 1.0, vel_grid.h), col);
            }
            // Highlight cursor step column in VEL lane.
            let cur_local = (pr.cursor_step as usize).saturating_sub(step_start);
            if cur_local < vis_steps {
                dl.fill(
                    Rect::new(
                        vel_grid.x + cur_local as f32 * step_w,
                        vel_grid.y + 1.0,
                        step_w,
                        (vel_grid.h - 2.0).max(1.0),
                    ),
                    theme.translucent_tint(theme.accent.edit_cursor, 0.35),
                );
            }
            dl.with_clip(vel_grid, |dl| {
                let pad_y = 3.0;
                let usable_h = (vel_grid.h - pad_y * 2.0).max(4.0);
                for note in &pr.notes {
                    let st = note.step as usize;
                    if st < step_start || st >= step_end {
                        continue;
                    }
                    let local = st - step_start;
                    let vel = note.velocity.clamp(0.05, 1.0);
                    let bar_w = (step_w * 0.42).clamp(4.0, 12.0);
                    let bx = vel_grid.x + (local as f32 + 0.5) * step_w - bar_w * 0.5;
                    let bh = (usable_h * vel).max(3.0);
                    let by = vel_grid.bottom() - pad_y - bh;
                    let is_cur = note.step == pr.cursor_step && note.midi_pitch == pr.cursor_midi;
                    let col = if is_cur || vel >= 0.95 {
                        theme.accent.edit
                    } else {
                        theme.accent.focus
                    };
                    dl.rounded_glow(
                        Rect::new(bx, by, bar_w, bh),
                        col,
                        1.5,
                        if is_cur {
                            theme.glow.edit_border * 0.4
                        } else {
                            0.0
                        },
                    );
                }
            });
        }

        // 6. Step × Pitch edit cursor cell & focal radial anchor.
        let cur_row =
            highest_midi.saturating_sub(pr.cursor_midi.clamp(lowest_midi, highest_midi)) as usize;
        let cur_local_step = (pr.cursor_step as usize)
            .saturating_sub(step_start)
            .min(vis_steps.saturating_sub(1));
        let cur_rect = Rect::new(
            grid_rect.x + cur_local_step as f32 * step_w,
            grid_rect.y + cur_row as f32 * row_h,
            step_w.max(6.0),
            row_h.max(6.0),
        );
        dl.panel(
            cur_rect,
            theme.translucent_tint(theme.accent.edit_cursor, 0.42),
            if has_focus {
                theme.focus_ring(theme.accent.edit)
            } else {
                theme.accent.edit_cursor
            },
            theme.radii.note,
            1.8,
            if has_focus {
                theme.glow.edit_border * 0.65
            } else {
                0.0
            },
        );

        // 7. Live playhead bar spanning both pitch grid and VEL lane when inside visible window.
        if let Some(ph_step) = pr.playhead_step {
            let ph_local = ph_step - step_start as f32;
            if ph_local >= 0.0 && ph_local <= vis_steps as f32 {
                let px =
                    (grid_rect.x + ph_local * step_w).clamp(grid_rect.x, grid_rect.right() - 2.0);
                let ph_bottom = if vel_h > 0.0 {
                    vel_grid.bottom()
                } else {
                    grid_rect.bottom()
                };
                dl.rounded_glow(
                    Rect::new(
                        px - 1.0,
                        grid_rect.y,
                        2.0,
                        (ph_bottom - grid_rect.y).max(2.0),
                    ),
                    theme.accent.playhead,
                    1.0,
                    theme.glow.playhead,
                );
            }
        }

        cur_rect.center()
    })
}

fn compute_pitch_window_low(pr: &PianoRollView, vis_rows: usize) -> u8 {
    let half = (vis_rows / 2) as i16;
    let mut low = (i16::from(pr.cursor_midi) - half).clamp(0, 127 - vis_rows as i16 + 1) as u8;
    if let (Some(min_n), Some(max_n)) = (
        pr.notes.iter().map(|n| n.midi_pitch).min(),
        pr.notes.iter().map(|n| n.midi_pitch).max(),
    ) {
        let lo_all = min_n.min(pr.cursor_midi);
        let hi_all = max_n.max(pr.cursor_midi);
        if usize::from(hi_all - lo_all) + 2 <= vis_rows {
            let mid = (i16::from(lo_all) + i16::from(hi_all)) / 2;
            low = (mid - half).clamp(0, 127 - vis_rows as i16 + 1) as u8;
        }
    }
    low
}

/// Render the `Section` synchronized multi-generator `EnsembleStaveView`.
pub fn draw_ensemble_stave_drawer(
    dl: &mut DisplayList,
    rect: Rect,
    stave: &EnsembleStaveView,
    has_focus: bool,
    theme: &Theme,
) -> [f32; 2] {
    if rect.is_empty() {
        return rect.center();
    }
    dl.with_clip(rect, |dl| {
        let meta = format!(
            "{} active generators · Step {}",
            stave.lanes.len(),
            stave.cursor_step + 1
        );
        let inner = draw_drawer_shell(
            dl,
            rect,
            "ENSEMBLE STAVE",
            &stave.section_name,
            &meta,
            has_focus,
            theme,
        );
        if inner.is_empty() || stave.lanes.is_empty() {
            draw_mono_text(
                dl,
                inner,
                "No active pattern generators in this Section.",
                theme.font.body,
                false,
                theme.text.muted,
                TextAlign::Center,
                theme,
            );
            return inner.center();
        }

        let lane_gutter = 148.0_f32.min(inner.w * 0.28);
        let max_vis = ((inner.h / 32.0).floor() as usize).max(1);
        let start = centered_window_start(stave.cursor_lane, stave.lanes.len(), max_vis);
        let vis_count = stave.lanes.len().saturating_sub(start).min(max_vis).max(1);
        let lane_h = (inner.h / vis_count as f32).min(42.0);
        let mut anchor = inner.center();

        for (vi, lane) in stave.lanes.iter().skip(start).take(vis_count).enumerate() {
            let ly = inner.y + vi as f32 * lane_h;
            let lr = Rect::new(inner.x, ly, inner.w, lane_h - 3.0);
            if lane.selected {
                dl.rounded(lr, theme.surface.selection, theme.radii.pill);
            } else {
                dl.rounded(lr, theme.surface.recessed, theme.radii.pill);
            }
            draw_mono_text(
                dl,
                Rect::new(lr.x + 8.0, lr.y, lane_gutter - 14.0, lr.h),
                &lane.name,
                theme.font.small,
                lane.selected,
                if lane.selected {
                    theme.accent.focus
                } else {
                    theme.text.primary
                },
                TextAlign::Left,
                theme,
            );

            let steps = lane.length_steps.max(1) as usize;
            let gx = lr.x + lane_gutter;
            let gw = (lr.w - lane_gutter - 8.0).max(24.0);
            let sw = gw / steps as f32;
            let track_col = theme.track_color(start + vi);

            for st in 0..steps {
                let cell = Rect::new(
                    gx + st as f32 * sw + 1.0,
                    lr.y + 4.0,
                    (sw - 2.0).max(3.0),
                    lr.h - 8.0,
                );
                let active = lane.active_steps.contains(&(st as u16));
                let is_cur = lane.selected && st as u16 == stave.cursor_step;
                if active {
                    dl.panel(
                        cell,
                        theme.dimmed(track_col, 0.78),
                        track_col,
                        theme.radii.note,
                        1.0,
                        theme.glow.active_note * 0.5,
                    );
                } else {
                    dl.rounded(
                        cell,
                        if st.is_multiple_of(4) {
                            theme.surface.elevated
                        } else {
                            theme.surface.canvas
                        },
                        theme.radii.note,
                    );
                }
                if is_cur {
                    dl.panel(
                        cell,
                        theme.translucent_tint(theme.accent.edit, 0.58),
                        theme.focus_ring(theme.accent.edit),
                        theme.radii.note,
                        1.6,
                        theme.glow.edit_border * 0.5,
                    );
                    anchor = cell.center();
                }
            }

            // Live polymetric playhead cursor inside each lane.
            if let Some(ph) = stave.playhead_step {
                let wrapped = ph.rem_euclid(steps as f32);
                let px = (gx + wrapped * sw).clamp(gx, gx + gw - 2.0);
                dl.rounded_glow(
                    Rect::new(px - 1.0, lr.y + 2.0, 2.0, (lr.h - 4.0).max(2.0)),
                    theme.accent.playhead,
                    1.0,
                    theme.glow.playhead,
                );
            }
        }

        anchor
    })
}
