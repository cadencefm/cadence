//! Single-lane evaluated chromatic/folded note roll for the GPU Arrange deck.
use super::{draw_vertical_time_grid, normalize_arrange_v_zoom, TimelineGeom};
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{ArrangeHit, HitTarget};
use crate::theme::Theme;
use crate::widgets::primitives::draw_glass_top_sheen;
use cadence_app::view::{midi_note_str_in_key, ArrangeDeckView, ArrangeEvaluatedView};

pub(super) fn draw_roll(
    dl: &mut DisplayList,
    body: Rect,
    view: &ArrangeDeckView,
    eval: &ArrangeEvaluatedView,
    geom: TimelineGeom,
    v_zoom: f32,
    theme: &Theme,
) {
    if view.lanes.is_empty() {
        super::placements::draw_empty_arrange_prompt(dl, body, theme);
        return;
    }
    let (lo, hi) = eval.pitch_range;
    let rows = (hi.saturating_sub(lo) as usize + 1).max(1);
    let v_zoom = normalize_arrange_v_zoom(v_zoom);
    let base_row_h = (body.h / rows as f32).max(4.0);
    let row_h = if (v_zoom - 1.0).abs() <= 1e-4 {
        base_row_h
    } else {
        (base_row_h * v_zoom).clamp(4.0, 48.0)
    };

    // Pitch rows with subtle scale-degree tinting & note names in gutter.
    for i in 0..rows {
        let midi = hi.saturating_sub(i as u8);
        let y = body.y + i as f32 * row_h;
        if y >= body.bottom() {
            break;
        }
        let pc = midi % 12;
        let bg = if pc == eval.root_pc {
            theme.surface.key_root
        } else if eval.scale_pcs[pc as usize] {
            theme.surface.key_scale
        } else if matches!(pc, 1 | 3 | 6 | 8 | 10) {
            theme.surface.key_black
        } else {
            theme.surface.key_white
        };
        dl.fill(Rect::new(geom.timeline_x, y, geom.timeline_w, row_h), bg);
        dl.fill(
            Rect::new(geom.timeline_x, y + row_h - 1.0, geom.timeline_w, 1.0),
            theme.dimmed(theme.grid_line(false), theme.opacity.subdued),
        );
        if row_h >= 12.0 || pc == eval.root_pc || pc == 0 {
            dl.text(
                Rect::new(body.x + 4.0, y, geom.gutter_w - 8.0, row_h.max(13.0)),
                midi_note_str_in_key(midi, eval.prefers_flats),
                theme.font.caption.min(row_h * 0.85).max(theme.font.nano),
                pc == eval.root_pc,
                if pc == eval.root_pc {
                    theme.accent.focus
                } else {
                    theme.text.muted
                },
                TextAlign::Right,
            );
        }
    }

    let tl_clip = Rect::new(geom.timeline_x, body.y, geom.timeline_w, body.h);
    if let Some(lane) = view
        .lanes
        .iter()
        .find(|l| l.selected)
        .or_else(|| view.lanes.first())
    {
        dl.push_hit_rect(
            Rect::new(body.x, body.y, geom.gutter_w, body.h),
            HitTarget::Arrange(ArrangeHit::LaneHeader { lane_id: lane.id }),
        );
        dl.push_hit_rect(
            tl_clip,
            HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id: lane.id }),
        );
    }
    dl.with_clip(tl_clip, |dl| {
        draw_vertical_time_grid(dl, body, view, geom, theme);

        // Subtle edit cursor step column wash (full-height edit cursor line is drawn in arrange/mod.rs).
        let cx0 = geom.step_to_x(f64::from(view.cursor_step));
        let cx1 = geom.step_to_x(f64::from(view.cursor_step + 1));
        if cx1 > geom.timeline_x && cx0 < body.right() {
            dl.fill(
                Rect::new(cx0, body.y, (cx1 - cx0).max(2.0), body.h),
                theme.translucent_tint(theme.accent.focus, 0.40),
            );
        }

        // Subtle live override background wash & top/bottom rails for the selected lane.
        let selected_ov = view
            .lanes
            .iter()
            .find(|l| l.selected)
            .and_then(|l| l.override_info.as_ref());
        if let Some(ov) = selected_ov {
            let ox0 = geom.step_to_x(ov.from_step as f64).max(geom.timeline_x);
            let ox1 = geom.step_to_x(ov.end_step as f64).min(body.right());
            if ox1 > ox0 + 2.0 {
                let band = Rect::new(ox0, body.y, ox1 - ox0, body.h);
                dl.fill(
                    band,
                    theme.translucent_tint(theme.accent.override_bar, 0.25),
                );
                dl.rounded_glow(
                    Rect::new(band.x, band.y, band.w, 2.0),
                    theme.accent.override_bar,
                    0.5,
                    theme.glow.override_bar * 0.70,
                );
                dl.rounded_glow(
                    Rect::new(band.x, band.bottom() - 2.0, band.w, 2.0),
                    theme.accent.override_bar,
                    0.5,
                    theme.glow.override_bar * 0.70,
                );
            }
        }

        // Draw arranged notes first, then live override notes cleanly on top.
        for draw_live_pass in [false, true] {
            for note in eval
                .notes
                .iter()
                .filter(|n| n.live_override == draw_live_pass)
            {
                if note.midi < lo || note.midi > hi {
                    continue;
                }
                let onset = f64::from(note.step) + f64::from(note.offset);
                let x0 = geom.step_to_x(onset);
                let x1 = geom.step_to_x(onset + f64::from(note.gate.max(0.15)));
                if x1 <= geom.timeline_x || x0 >= body.right() {
                    continue;
                }
                let row_idx = hi.saturating_sub(note.midi) as f32;
                let ny = body.y + row_idx * row_h + 1.0;
                let nr = Rect::new(
                    x0 + 0.5,
                    ny,
                    (x1 - x0 - 0.5).max(3.0),
                    (row_h - 2.0).max(3.0),
                );
                let displaced = !note.live_override
                    && selected_ov.is_some_and(|ov| {
                        let s = u64::from(note.step);
                        s >= ov.from_step && s < ov.end_step
                    });
                let base = if note.live_override {
                    theme.accent.override_bar
                } else if note.local_exception {
                    theme.accent.modulation
                } else {
                    theme.track_color(note.lane_index)
                };
                let sounding = !displaced
                    && view.playing
                    && view
                        .playhead_step
                        .is_some_and(|ph| ph >= onset && ph <= onset + f64::from(note.gate));
                let (mut fill_top, mut fill_bot, active_border, label_col) =
                    theme.note_bar_colors(base, note.velocity, sounding, false);
                let mut border = if note.selected {
                    theme.accent.warning_key
                } else {
                    active_border
                };
                if displaced {
                    fill_top = theme.dimmed(fill_top, theme.opacity.faint);
                    fill_bot = theme.dimmed(fill_bot, theme.opacity.faint);
                    border = theme.dimmed(border, theme.opacity.ghost);
                } else if note.rack_muted {
                    fill_top = theme.dimmed(fill_top, theme.opacity.muted);
                    fill_bot = theme.dimmed(fill_bot, theme.opacity.muted);
                    border = theme.dimmed(border, theme.opacity.subdued);
                }
                dl.quad_full(
                    nr,
                    QuadStyle::gradient(fill_top, fill_bot)
                        .with_radius(theme.radii.note)
                        .with_border(
                            border,
                            if note.selected {
                                1.5
                            } else if note.live_override {
                                1.1
                            } else {
                                0.8
                            },
                        )
                        .with_emissive(if sounding {
                            theme.glow.active_note
                        } else if note.selected {
                            0.25
                        } else if note.live_override {
                            theme.glow.override_bar * 0.45
                        } else {
                            0.0
                        }),
                );
                if !displaced && nr.w >= 10.0 && nr.h >= 8.0 {
                    draw_glass_top_sheen(dl, nr, 2.0, theme.glass.highlight);
                }
                if !displaced && nr.w >= 26.0 && nr.h >= 12.0 {
                    dl.text(
                        nr.inset(3.0, 0.0),
                        note.note_name.as_str(),
                        theme.font.micro,
                        true,
                        label_col,
                        TextAlign::Left,
                    );
                }
            }
        }

        // Crisp live override badge pinned cleanly at the top-left of the override span.
        if let Some(ov) = selected_ov {
            let ox0 = geom.step_to_x(ov.from_step as f64).max(geom.timeline_x);
            let ox1 = geom.step_to_x(ov.end_step as f64).min(body.right());
            let avail = ox1 - ox0 - 8.0;
            if avail >= 48.0 {
                let lbl = format!("▶ LIVE · {}", ov.node_name);
                let font_sz = theme.font.caption;
                let max_c = ((avail - 10.0) / theme.char_width(font_sz)) as usize;
                let text = trim_label(&lbl, max_c);
                let pill_w = (text.chars().count() as f32 * theme.char_width(font_sz) + 12.0)
                    .min(avail)
                    .max(40.0);
                let pill = Rect::new(ox0 + 4.0, body.y + 4.0, pill_w, 16.0);
                dl.panel(
                    pill,
                    theme.translucent_overlay(0.92),
                    theme.accent.override_bar,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.override_bar * 0.50,
                );
                dl.text(
                    pill.inset(5.0, 0.0),
                    text,
                    font_sz,
                    true,
                    theme.accent.override_bar,
                    TextAlign::Left,
                );
            }
        }
    });
}
