//! Multi-lane evaluated pitch-band overview for the GPU Arrange deck.
use super::{
    compute_overview_scroll, draw_folded_badge, draw_gutter_scrollbar, draw_lane_meter_pill,
    draw_lane_name_and_voice_hint, draw_shared_instrument_bracket, draw_vertical_time_grid,
    TimelineGeom,
};
use crate::display::{DisplayList, Rect, TextAlign};
use crate::hit::{ArrangeHit, HitTarget};
use crate::theme::Theme;
use cadence_app::view::{ArrangeDeckView, ArrangeEvaluatedView};

#[cfg(test)]
pub(super) fn draw_overview(
    dl: &mut DisplayList,
    body: Rect,
    view: &ArrangeDeckView,
    eval: &ArrangeEvaluatedView,
    geom: TimelineGeom,
    theme: &Theme,
) {
    draw_overview_with_zoom_and_scroll(dl, body, view, eval, geom, 1.0, None, theme);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_overview_with_zoom_and_scroll(
    dl: &mut DisplayList,
    body: Rect,
    view: &ArrangeDeckView,
    eval: &ArrangeEvaluatedView,
    geom: TimelineGeom,
    v_zoom: f32,
    lane_scroll: Option<usize>,
    theme: &Theme,
) {
    if view.lanes.is_empty() {
        super::placements::draw_empty_arrange_prompt(dl, body, theme);
        return;
    }
    let scroll = compute_overview_scroll(view, body, v_zoom, lane_scroll);
    let row_h = scroll.row_h;
    let visible = scroll.visible_rows;
    let first = scroll.first_row;

    let cx0 = geom.step_to_x(f64::from(view.cursor_step));
    let cx1 = geom.step_to_x(f64::from(view.cursor_step + 1));

    for (vis_idx, lane) in view.lanes.iter().skip(first).take(visible).enumerate() {
        let y = body.y + vis_idx as f32 * row_h;
        if y >= body.bottom() {
            break;
        }
        let lane_col = theme.track_color(lane.index);
        if lane.selected {
            dl.fill(
                Rect::new(body.x, y, body.w, row_h),
                theme.surface.active_row,
            );
        } else if vis_idx % 2 == 1 {
            dl.fill(
                Rect::new(body.x, y, body.w, row_h),
                theme.dimmed(theme.surface.recessed, theme.opacity.ghost),
            );
        }
        dl.fill(
            Rect::new(body.x, y + row_h - 1.0, body.w, 1.0),
            theme.border.subtle,
        );
        dl.fill(
            Rect::new(geom.timeline_x - 3.0, y, 1.0, row_h),
            theme.border.hairline,
        );

        // Shared-instrument bracket along the gutter's left edge (matching Placements view).
        dl.push_hit_rect(
            Rect::new(body.x, y, geom.gutter_w, row_h),
            HitTarget::Arrange(ArrangeHit::LaneHeader { lane_id: lane.id }),
        );
        draw_shared_instrument_bracket(
            dl,
            body.x,
            y,
            row_h,
            lane.shares_rack_above,
            lane.shares_rack_below,
            theme,
        );

        let meter_reserve = if view.show_lane_meters { 13.0 } else { 0.0 };
        let live_badge_w = if lane.override_info.is_some() {
            34.0
        } else {
            0.0
        };
        let fold_badge_w = lane
            .folded_count
            .map_or(0.0, |n| if n >= 10 { 28.0 } else { 24.0 });
        let fold_reserve = if fold_badge_w > 0.0 {
            fold_badge_w + 4.0
        } else {
            0.0
        };
        let name_w = (geom.gutter_w - 14.0 - live_badge_w - fold_reserve - meter_reserve).max(20.0);
        let name_col = if lane.selected {
            lane_col
        } else if lane.muted {
            theme.text.muted
        } else {
            theme.text.primary
        };
        draw_lane_name_and_voice_hint(
            dl,
            Rect::new(body.x + 8.0, y, name_w, row_h),
            &lane.name,
            lane.voice_hint.as_deref(),
            lane.selected,
            name_col,
            theme,
        );
        if let Some(count) = lane.folded_count {
            let fold_x = body.x + geom.gutter_w - 6.0 - meter_reserve - live_badge_w - fold_badge_w;
            if fold_x >= body.x + 24.0 {
                let fold_rect = Rect::new(fold_x, y + (row_h - 15.0) * 0.5, fold_badge_w, 15.0);
                draw_folded_badge(dl, fold_rect, count, lane.selected, theme);
            }
        }
        if lane.override_info.is_some() {
            let lr = Rect::new(
                body.x + geom.gutter_w - 36.0 - meter_reserve,
                y + (row_h - 15.0) * 0.5,
                30.0,
                15.0,
            );
            let (lbg, lborder, lfg) = theme.pill_colors(theme.accent.override_bar, false);
            dl.panel(
                lr,
                lbg,
                lborder,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.override_bar * 0.45,
            );
            dl.text(lr, "LIVE", theme.font.micro, true, lfg, TextAlign::Center);
        }
        if view.show_lane_meters {
            let meter_h = (row_h - 6.0).clamp(14.0, 28.0);
            let meter_rect = Rect::new(
                body.x + geom.gutter_w - 14.0,
                y + (row_h - meter_h) * 0.5,
                10.0,
                meter_h,
            );
            draw_lane_meter_pill(
                dl,
                meter_rect,
                lane.meter_norms,
                lane.meter_hot,
                lane.meter_clipped,
                lane.muted,
                theme,
            );
        }

        let lane_notes: Vec<_> = eval.notes.iter().filter(|n| n.lane_id == lane.id).collect();
        let lo = lane_notes
            .iter()
            .map(|n| n.midi)
            .min()
            .unwrap_or(48)
            .saturating_sub(2);
        let hi = lane_notes
            .iter()
            .map(|n| n.midi)
            .max()
            .unwrap_or(72)
            .saturating_add(2);
        let pitch_span = f32::from((hi - lo).max(4));

        let row_tl = Rect::new(geom.timeline_x, y, geom.timeline_w, row_h);
        dl.push_hit_rect(
            row_tl,
            HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id: lane.id }),
        );
        dl.with_clip(row_tl, |dl| {
            draw_vertical_time_grid(dl, row_tl, view, geom, theme);

            // Subtle cursor step highlight on selected lane (full-height edit cursor line is drawn in arrange/mod.rs).
            if lane.selected && cx1 > geom.timeline_x && cx0 < body.right() {
                dl.fill(
                    Rect::new(cx0, y + 1.0, (cx1 - cx0).max(2.0), (row_h - 2.0).max(1.0)),
                    theme.translucent_tint(theme.accent.focus, 0.55),
                );
            }

            // Subtle live override band across overridden span.
            if let Some(ov) = &lane.override_info {
                let ox0 = geom.step_to_x(ov.from_step as f64).max(geom.timeline_x);
                let ox1 = geom.step_to_x(ov.end_step as f64).min(body.right());
                if ox1 > ox0 + 1.0 {
                    let band = Rect::new(ox0, y + 1.0, ox1 - ox0, (row_h - 3.0).max(4.0));
                    dl.fill(
                        band,
                        theme.translucent_tint(theme.accent.override_bar, 0.35),
                    );
                    dl.rounded_glow(
                        Rect::new(band.x, band.y, band.w, 1.5),
                        theme.dimmed(theme.accent.override_bar, theme.opacity.strong),
                        0.5,
                        theme.glow.override_bar * 0.60,
                    );
                    dl.rounded_glow(
                        Rect::new(band.x, band.bottom() - 1.5, band.w, 1.5),
                        theme.dimmed(theme.accent.override_bar, theme.opacity.strong),
                        0.5,
                        theme.glow.override_bar * 0.60,
                    );
                }
            }

            // Draw static arrangement notes first, then live override notes on top.
            for draw_live_pass in [false, true] {
                for note in lane_notes
                    .iter()
                    .copied()
                    .filter(|n| n.live_override == draw_live_pass)
                {
                    let onset = f64::from(note.step) + f64::from(note.offset);
                    let x0 = geom.step_to_x(onset);
                    let x1 = geom.step_to_x(onset + f64::from(note.gate.max(0.18)));
                    if x1 <= geom.timeline_x || x0 >= body.right() {
                        continue;
                    }
                    let norm_y = 1.0 - f32::from(note.midi.saturating_sub(lo)) / pitch_span;
                    let nh = (row_h / (pitch_span * 0.55).max(3.0)).clamp(3.0, 8.0);
                    let ny = y + 3.0 + norm_y * (row_h - nh - 6.0).max(0.0);
                    let displaced = !note.live_override
                        && lane.override_info.as_ref().is_some_and(|ov| {
                            let s = u64::from(note.step);
                            s >= ov.from_step && s < ov.end_step
                        });
                    let base = if note.live_override {
                        theme.accent.override_bar
                    } else if note.local_exception {
                        theme.accent.modulation
                    } else {
                        lane_col
                    };
                    let mut vel_col =
                        theme.shaded_accent(base, 0.50 + 0.50 * note.velocity.clamp(0.0, 1.0));
                    if displaced {
                        vel_col = theme.dimmed(vel_col, theme.opacity.faint);
                    } else if note.rack_muted {
                        vel_col = theme.dimmed(vel_col, theme.opacity.muted);
                    }
                    let sounding = !displaced
                        && view.playing
                        && view
                            .playhead_step
                            .is_some_and(|ph| ph >= onset && ph <= onset + f64::from(note.gate));
                    let nr = Rect::new(x0, ny, (x1 - x0).max(2.5), nh);
                    if note.selected {
                        dl.panel(
                            nr,
                            vel_col,
                            theme.accent.warning_key,
                            2.0,
                            theme.stroke.focus,
                            0.45,
                        );
                    } else {
                        let glow = if sounding {
                            theme.glow.active_note
                        } else if note.live_override {
                            theme.glow.override_bar * 0.45
                        } else {
                            0.0
                        };
                        dl.rounded_glow(
                            nr,
                            if sounding {
                                theme.lit_accent(base, 0.24)
                            } else {
                                vel_col
                            },
                            2.0,
                            glow,
                        );
                    }
                }
            }
        });
    }

    draw_gutter_scrollbar(dl, body, geom, scroll, view.focused, theme);
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::{ArrangeEvalNote, ArrangeLaneRow};
    use cadence_app::ArrangeView;

    #[test]
    fn overview_renders_shared_instrument_bracket_and_folded_badge_with_balanced_clips() {
        let theme = Theme::cadence_dark();
        let body = Rect::new(0.0, 0.0, 960.0, 160.0);
        let geom = TimelineGeom {
            gutter_w: 168.0,
            timeline_x: 172.0,
            timeline_w: 788.0,
            start_step: 0.0,
            span_steps: 128.0,
        };
        let make_lane =
            |id: u64, index: usize, name: &str, above: bool, below: bool, folded: Option<usize>| {
                ArrangeLaneRow {
                    id,
                    index,
                    name: name.into(),
                    voice_hint: (index == 0).then(|| "swing 18%".into()),
                    key_char: None,
                    shares_rack_above: above,
                    shares_rack_below: below,
                    folded_count: folded,
                    selected: index == 0,
                    muted: false,
                    solo: false,
                    staged_mute: None,
                    staged_solo: None,
                    meter_peak: None,
                    meter_norms: None,
                    meter_hot: false,
                    meter_clipped: false,
                    placements: Vec::new(),
                    override_info: None,
                    pending: Vec::new(),
                    staged: Vec::new(),
                }
            };
        let view = ArrangeDeckView {
            vertical_zoom: 1.,
            lane_scroll: None,
            mode: ArrangeView::Overview,
            zoom: 1.0,
            song_bars: 8,
            page_start_step: 0,
            page_steps: 128,
            default_steps_per_bar: 16,
            default_steps_per_beat: 4,
            bars: (0..8)
                .map(|i| cadence_app::view::ArrangeBarView {
                    bar_number: i + 1,
                    start_step: (i * 16) as u32,
                    length_steps: 16,
                    steps_per_beat: 4,
                    meter_change: None,
                })
                .collect(),
            cursor_step: 0,
            selected_lane: Some(1),
            playhead_step: None,
            playhead_clock: None,
            solo_audition: false,
            playing: false,
            focused: true,
            jam_active: false,
            show_lane_meters: false,
            playing_loop: None,
            loop_region: None,
            staging_active: false,
            staged_boundary_step: None,
            sections: Vec::new(),
            form_cards: Vec::new(),
            form_return_arcs: Vec::new(),
            pending_edit_bars: Vec::new(),
            lanes: vec![
                make_lane(1, 0, "Kick", false, true, None),
                make_lane(2, 1, "Hats", true, false, None),
                make_lane(3, 2, "Synth", false, false, Some(2)),
            ],
            selected_box: None,
            selected_placements: Vec::new(),
            evaluated: None,
            compare_available: false,
            compare_active: false,
            compare_label: None,
            compare_overlay: None,
            inline_bar: None,
        };
        let eval = ArrangeEvaluatedView {
            notes: vec![ArrangeEvalNote {
                step: 0,
                offset: 0.0,
                gate: 0.75,
                midi: 60,
                note_name: "C4".into(),
                velocity: 0.8,
                lane_id: 3,
                lane_index: 2,
                local_exception: false,
                live_override: false,
                selected: false,
                rack_muted: false,
            }],
            pitch_range: (48, 72),
            root_pc: 0,
            prefers_flats: false,
            scale_pcs: [true; 12],
            provenance: None,
        };

        let mut dl = DisplayList::new(960.0, 200.0, 1.0);
        draw_overview(&mut dl, body, &view, &eval, geom, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);

        // Bracket quads along x = body.x + 1.0 (vertical bars + top/bottom caps).
        let expected_col = theme.text.secondary.to_linear();
        let bracket_quads = dl
            .base
            .quads
            .iter()
            .filter(|q| (q.rect[0] - (body.x + 1.0)).abs() < 0.01 && q.color_top == expected_col)
            .count();
        assert!(
            bracket_quads >= 4,
            "Overview must draw shared-instrument bracket vertical bars + caps, got {bracket_quads}"
        );
        assert!(
            dl.base.texts.iter().any(|t| t.text == "×2"),
            "Overview must draw folded `×2` badge on folded shared-instrument row"
        );
    }
}
