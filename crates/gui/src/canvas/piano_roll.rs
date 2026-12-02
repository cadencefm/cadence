//! Step × pitch `PianoRollView` (`Notes` & `Euclidean` with velocity opacity, gate width,
//! ratchet subdivisions, probability badges, slide ramps, and sibling Ghost Reference dots)
//! plus `Section` synchronized `EnsembleStaveView`.

use crate::display::{centered_window_start, DisplayList, Rect, TextAlign};
use crate::theme::Theme;
use crate::widgets::primitives::{
    draw_card_frame, draw_mono_text, draw_pill, measure_pill_width, CardFrameSpec, PillStyle,
};
use cadence_app::view::{EnsembleStaveView, PianoRollView};
use cadence_core::music::note_name;

const HEADER_H: f32 = 32.0;
const GUTTER_W: f32 = 58.0;
const GHOST_RAIL_H: f32 = 16.0;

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

    let meta_w = (hdr.w * 0.34).min(280.0);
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
        let meta = format!(
            "{} steps (1/{}) · Step {} · {} ({})",
            pr.length_steps,
            pr.step_div.max(1) as u16 * 4,
            pr.cursor_step + 1,
            note_name(pr.cursor_midi),
            pr.cursor_midi
        );
        let inner = draw_drawer_shell(dl, rect, "PIANO ROLL", &pr.title, &meta, has_focus, theme);
        if inner.is_empty() {
            return rect.center();
        }

        // Choose visible pitch rows (`12..15` rows) centered on `cursor_midi` while keeping nearby notes visible.
        let vis_rows = ((inner.h - GHOST_RAIL_H) / 18.0).floor().clamp(8.0, 15.0) as usize;
        let lowest_midi = compute_pitch_window_low(pr, vis_rows);
        let highest_midi = lowest_midi.saturating_add((vis_rows - 1) as u8).min(127);

        let (ghost_band, roll_band) = inner.split_top(GHOST_RAIL_H);
        let grid_rect = Rect::new(
            roll_band.x + GUTTER_W,
            roll_band.y,
            (roll_band.w - GUTTER_W).max(24.0),
            roll_band.h,
        );
        let n_steps = pr.length_steps.max(1) as usize;
        let step_w = grid_rect.w / n_steps as f32;
        let row_h = grid_rect.h / vis_rows as f32;

        // 1. Top Ghost Reference & step-number ruler rail.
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
        let step_per_beat = pr.step_div.max(1) as usize;
        for st in 0..n_steps {
            let sx = grid_rect.x + st as f32 * step_w;
            if st.is_multiple_of(step_per_beat) && step_w * (step_per_beat as f32) >= 24.0 {
                draw_mono_text(
                    dl,
                    Rect::new(sx + 2.0, ghost_band.y, step_w * 2.0, ghost_band.h),
                    &format!("{}", st + 1),
                    10.0,
                    st.is_multiple_of(step_per_beat * 4),
                    theme.text.muted,
                    TextAlign::Left,
                    theme,
                );
            }
        }
        for &(g_step, _) in &pr.ghost_steps {
            if (g_step as usize) < n_steps {
                let gx = grid_rect.x + (g_step as f32 + 0.5) * step_w;
                let gy = ghost_band.y + ghost_band.h * 0.5;
                dl.rounded_glow(
                    Rect::new(gx - 3.0, gy - 3.0, 6.0, 6.0),
                    theme.badges.variation,
                    3.0,
                    theme.glow.override_bar * 0.5,
                );
                // Faint vertical pocket guide down the roll.
                dl.fill(
                    Rect::new(gx - 0.5, grid_rect.y, 1.0, grid_rect.h),
                    theme.translucent_tint(theme.badges.variation, 0.55),
                );
            }
        }

        // 2. Pitch rows + left keyboard gutter.
        for row_idx in 0..vis_rows {
            let midi = highest_midi.saturating_sub(row_idx as u8);
            let ry = grid_rect.y + row_idx as f32 * row_h;
            let is_black = is_black_midi(midi);
            let is_c = midi.is_multiple_of(12);
            let is_cur_row = midi == pr.cursor_midi;

            let gutter_fill = if is_cur_row {
                theme.surface.selection
            } else if is_c {
                theme.surface.key_root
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
            if is_c || is_cur_row || row_h >= 15.0 {
                draw_mono_text(
                    dl,
                    Rect::new(roll_band.x + 4.0, ry, GUTTER_W - 10.0, row_h),
                    &note_name(midi),
                    10.0,
                    is_c || is_cur_row,
                    if is_cur_row {
                        theme.accent.edit
                    } else if is_c {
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
            } else if is_black {
                theme.surface.recessed
            } else {
                theme.surface.canvas
            };
            dl.fill(Rect::new(grid_rect.x, ry, grid_rect.w, row_h), row_bg);
            dl.fill(
                Rect::new(grid_rect.x, ry + row_h - 0.75, grid_rect.w, 0.75),
                if is_c {
                    theme.border.grid_beat
                } else {
                    theme.grid_line(false)
                },
            );
        }

        // 3. Vertical step / beat / bar grid lines.
        let bar_steps = (step_per_beat * 4).max(1);
        for st in 0..=n_steps {
            let sx = grid_rect.x + st as f32 * step_w;
            let col = if st.is_multiple_of(bar_steps) {
                theme.grid_line(true)
            } else if st.is_multiple_of(step_per_beat) {
                theme.border.grid_beat
            } else {
                theme.grid_line(false)
            };
            dl.fill(Rect::new(sx, grid_rect.y, 1.0, grid_rect.h), col);
        }

        // 4. Note spans (`velocity` alpha, `gate` width, `micro` shift, `ratchet` subdivisions, `prob` badge, `slide`).
        dl.with_clip(grid_rect, |dl| {
            for note in &pr.notes {
                if note.midi_pitch < lowest_midi || note.midi_pitch > highest_midi {
                    continue;
                }
                let row_idx = (highest_midi - note.midi_pitch) as usize;
                let ny = grid_rect.y + row_idx as f32 * row_h + 1.5;
                let nh = (row_h - 3.0).max(4.0);
                let micro_off = (f32::from(note.micro) / 100.0) * step_w;
                let nx = grid_rect.x + note.step as f32 * step_w + micro_off + 1.0;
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

                // Slide glide ramp at note tail.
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

                // Compact inline ratchet / probability badge when cell is wide enough.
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

        // 5. Step × Pitch edit cursor cell & focal radial anchor.
        let cur_row =
            highest_midi.saturating_sub(pr.cursor_midi.clamp(lowest_midi, highest_midi)) as usize;
        let cur_rect = Rect::new(
            grid_rect.x + pr.cursor_step as f32 * step_w,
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

        // 6. Live playhead bar.
        if let Some(ph_step) = pr.playhead_step {
            let px = (grid_rect.x + ph_step.clamp(0.0, n_steps as f32) * step_w)
                .clamp(grid_rect.x, grid_rect.right() - 2.0);
            dl.rounded_glow(
                Rect::new(px - 1.0, grid_rect.y, 2.0, grid_rect.h),
                theme.accent.playhead,
                1.0,
                theme.glow.playhead,
            );
        }

        cur_rect.center()
    })
}

fn compute_pitch_window_low(pr: &PianoRollView, vis_rows: usize) -> u8 {
    let half = (vis_rows / 2) as i16;
    let mut low = (i16::from(pr.cursor_midi) - half).clamp(0, 127 - vis_rows as i16 + 1) as u8;
    // If all notes fit inside `vis_rows` alongside `cursor_midi`, center the span nicely.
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
        }

        anchor
    })
}
