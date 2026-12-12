//! Arrangement placement grid with live staging badges, override double-bars, and M/S pills.
use super::{
    compute_placements_scroll, draw_folded_badge, draw_gutter_scrollbar, draw_lane_meter_pill,
    draw_lane_name_and_voice_hint, draw_shared_instrument_bracket, draw_vertical_time_grid,
    placement_rows, TimelineGeom,
};
use crate::display::{trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{ArrangeHit, HitTarget};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{draw_dashed_rect_outline, draw_glass_top_sheen};
use cadence_app::view::ArrangeDeckView;

#[cfg(test)]
pub(super) fn draw_placements(
    dl: &mut DisplayList,
    body: Rect,
    view: &ArrangeDeckView,
    geom: TimelineGeom,
    theme: &Theme,
) {
    draw_placements_with_zoom_and_scroll(dl, body, view, geom, 1.0, None, theme);
}

pub(super) fn draw_empty_arrange_prompt(dl: &mut DisplayList, body: Rect, theme: &Theme) {
    let inner = body.inset(12.0, 12.0);
    if inner.is_empty() {
        return;
    }
    let pill_h = theme.scale_px(22.0).min(inner.h);
    let lane_w = theme.scale_px(76.0).min(inner.w);
    let lane_pill = Rect::new(inner.x, inner.y, lane_w, pill_h);
    let (lbg, lbdr, lfg) = theme.pill_colors(theme.accent.focus, true);
    dl.panel(
        lane_pill,
        lbg,
        lbdr,
        theme.radii.pill,
        theme.stroke.hairline,
        theme.glow.active,
    );
    dl.text(
        lane_pill,
        "+ Lane",
        theme.font.small,
        true,
        lfg,
        TextAlign::Center,
    );
    dl.push_hit_rect(lane_pill, HitTarget::Arrange(ArrangeHit::AddLaneButton));

    let next_x = lane_pill.right() + theme.space.sm;
    if next_x < inner.right() {
        dl.text(
            Rect::new(next_x, inner.y, inner.right() - next_x, pill_h),
            "No lanes yet",
            theme.font.body,
            false,
            theme.text.muted,
            TextAlign::Left,
        );
    }
}

pub(super) fn draw_placements_with_zoom_and_scroll(
    dl: &mut DisplayList,
    body: Rect,
    view: &ArrangeDeckView,
    geom: TimelineGeom,
    v_zoom: f32,
    lane_scroll: Option<usize>,
    theme: &Theme,
) {
    if view.lanes.is_empty() {
        draw_empty_arrange_prompt(dl, body, theme);
        return;
    }

    let rows = placement_rows(view);
    let scroll = compute_placements_scroll(view, &rows, body, v_zoom, lane_scroll);
    let row_h = scroll.row_h;
    let visible = scroll.visible_rows;
    let first = scroll.first_row;

    // Edit cursor column highlight (honors variable per-bar step lengths).
    let (cur_bar_start, cur_bar_len) = view
        .bars
        .iter()
        .find(|b| {
            view.cursor_step >= b.start_step && view.cursor_step < b.start_step + b.length_steps
        })
        .map(|b| (b.start_step, b.length_steps))
        .unwrap_or_else(|| {
            if let Some(last) = view.bars.last() {
                let sp_bar = last.length_steps.max(1);
                let after = view.cursor_step.saturating_sub(last.start_step);
                (last.start_step + (after / sp_bar) * sp_bar, sp_bar)
            } else {
                let sp_bar = u32::from(view.default_steps_per_bar.max(1));
                ((view.cursor_step / sp_bar) * sp_bar, sp_bar)
            }
        });
    let cx0 = geom.step_to_x(f64::from(cur_bar_start));
    let cx1 = geom.step_to_x(f64::from(cur_bar_start + cur_bar_len));

    for (vis_idx, &(lane_idx, is_arr)) in rows.iter().skip(first).take(visible).enumerate() {
        let lane = &view.lanes[lane_idx];
        let y = body.y + vis_idx as f32 * row_h;
        let row_rect = Rect::new(body.x, y, body.w, row_h);
        let lane_col = theme.track_color(lane.index);

        let has_staged = !is_arr
            && (!lane.staged.is_empty()
                || lane.staged_mute.is_some()
                || lane.staged_solo.is_some());

        if lane.selected && !is_arr {
            dl.fill(row_rect, theme.surface.active_row);
        } else if vis_idx % 2 == 1 {
            dl.fill(
                row_rect,
                theme.dimmed(theme.surface.recessed, theme.opacity.ghost),
            );
        }
        if has_staged {
            dl.fill(
                row_rect,
                theme.translucent_tint(theme.accent.modulation, 0.32),
            );
            dl.fill(
                Rect::new(body.x, y + 1.0, 3.0, (row_h - 2.0).max(1.0)),
                theme.accent.modulation,
            );
        }
        dl.fill(
            Rect::new(body.x, row_rect.bottom() - 1.0, body.w, 1.0),
            theme.dimmed(theme.border.subtle, theme.opacity.secondary),
        );

        // A bracket down the gutter's left edge joins adjacent lanes that play one instrument.
        if !is_arr {
            draw_shared_instrument_bracket(
                dl,
                body.x,
                y,
                row_h,
                lane.shares_rack_above,
                lane.shares_rack_below,
                theme,
            );
        }

        // Gutter: key + lane name + M/S pills (or dimmed `arr.`).
        if is_arr {
            dl.text(
                Rect::new(body.x + 26.0, y, geom.gutter_w - 30.0, row_h),
                "↪ arr.",
                theme.font.small,
                false,
                theme.text.muted,
                TextAlign::Left,
            );
        } else {
            dl.push_hit_rect(
                Rect::new(body.x, y, geom.gutter_w, row_h),
                HitTarget::Arrange(ArrangeHit::LaneHeader { lane_id: lane.id }),
            );
            let mut gx = body.x + 6.0;
            if let (true, Some(k)) = (view.jam_active, lane.key_char) {
                let badge_w = 18.0;
                let kr = Rect::new(gx, y + (row_h - 18.0) * 0.5, badge_w, 18.0);
                let (kbg, kborder, kfg) = theme.pill_colors(lane_col, true);
                dl.panel(
                    kr,
                    kbg,
                    kborder,
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.focus_border,
                );
                dl.text(
                    kr,
                    k.to_string(),
                    theme.font.small,
                    true,
                    kfg,
                    TextAlign::Center,
                );
                gx += badge_w + 5.0;
            } else {
                let bar_col = if lane.muted {
                    theme.text.muted
                } else {
                    lane_col
                };
                dl.rounded(
                    Rect::new(gx, y + 4.0, 3.0, (row_h - 8.0).max(4.0)),
                    bar_col,
                    1.5,
                );
                gx += 8.0;
            }
            let meter_reserve = if view.show_lane_meters { 13.0 } else { 0.0 };
            let fold_badge_w = lane
                .folded_count
                .map_or(0.0, |n| if n >= 10 { 28.0 } else { 24.0 });
            let fold_reserve = if fold_badge_w > 0.0 {
                fold_badge_w + 4.0
            } else {
                0.0
            };
            let ms_w = 40.0 + meter_reserve;
            let name_w = (geom.gutter_w - (gx - body.x) - ms_w - fold_reserve - 4.0).max(20.0);
            let name_col = if lane.selected {
                theme.accent.focus
            } else if lane.muted {
                theme.text.muted
            } else {
                theme.text.primary
            };
            draw_lane_name_and_voice_hint(
                dl,
                Rect::new(gx, y, name_w, row_h),
                &lane.name,
                lane.voice_hint.as_deref(),
                lane.selected,
                name_col,
                theme,
            );
            if let Some(count) = lane.folded_count {
                let fold_x = body.x + geom.gutter_w - ms_w - fold_badge_w - 2.0;
                if fold_x >= gx + 16.0 {
                    let fold_rect = Rect::new(fold_x, y + (row_h - 15.0) * 0.5, fold_badge_w, 15.0);
                    draw_folded_badge(dl, fold_rect, count, lane.selected, theme);
                }
            }
            if view.show_lane_meters {
                let meter_h = (row_h - 8.0).clamp(14.0, 26.0);
                let meter_rect = Rect::new(
                    body.x + geom.gutter_w - 50.0,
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
            // M / S pill badges (with dashed modulation outline when mute/solo is staged).
            let m_rect = Rect::new(
                body.x + geom.gutter_w - 38.0,
                y + (row_h - 16.0) * 0.5,
                16.0,
                16.0,
            );
            let s_rect = Rect::new(
                body.x + geom.gutter_w - 20.0,
                y + (row_h - 16.0) * 0.5,
                16.0,
                16.0,
            );
            draw_ms_pill(
                dl,
                m_rect,
                "M",
                lane.muted,
                lane.staged_mute,
                theme.accent.alert,
                theme,
            );
            dl.push_hit_rect(
                m_rect,
                HitTarget::Arrange(ArrangeHit::LaneMute { lane_id: lane.id }),
            );
            draw_ms_pill(
                dl,
                s_rect,
                "S",
                lane.solo,
                lane.staged_solo,
                theme.accent.warning_key,
                theme,
            );
            dl.push_hit_rect(
                s_rect,
                HitTarget::Arrange(ArrangeHit::LaneSolo { lane_id: lane.id }),
            );
        }

        // Gutter divider.
        dl.fill(
            Rect::new(geom.timeline_x - 3.0, y, 1.0, row_h),
            theme.border.hairline,
        );

        // Timeline clip region for blocks.
        let lane_tl = Rect::new(geom.timeline_x, y, geom.timeline_w, row_h);
        dl.with_clip(lane_tl, |dl| {
            if !is_arr {
                dl.push_hit_rect(
                    lane_tl,
                    HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id: lane.id }),
                );
            }
            draw_vertical_time_grid(dl, lane_tl, view, geom, theme);

            if !is_arr {
                if let Some(((r0, r1), (s0, s1))) = view.selected_box {
                    if lane_idx >= r0 && lane_idx <= r1 {
                        let bx0 = geom.step_to_x(f64::from(s0)).max(lane_tl.x);
                        let bx1 = geom
                            .step_to_x(f64::from(s1.saturating_add(1)))
                            .min(lane_tl.right());
                        if bx1 > bx0 + 1.0 {
                            dl.panel(
                                Rect::new(bx0, y + 1.0, bx1 - bx0, (row_h - 2.0).max(2.0)),
                                theme.translucent_tint(theme.accent.focus, 0.14),
                                theme.subtle_border(theme.accent.focus),
                                2.0,
                                theme.stroke.hairline,
                                theme.glow.subtle,
                            );
                        }
                    }
                }
            }

            // Cursor bar cell reticle on the selected lane, where the cursor is on no block. On a
            // block the whole block is what is selected, and it is drawn selected instead.
            let cursor_on_block = lane.placements.iter().any(|pl| {
                pl.selected
                    && (pl.start_step..pl.start_step + pl.length_steps).contains(&view.cursor_step)
            });
            if lane.selected
                && !is_arr
                && !cursor_on_block
                && cx1 > geom.timeline_x
                && cx0 < lane_tl.right()
            {
                dl.panel(
                    Rect::new(cx0 + 1.0, y + 2.0, (cx1 - cx0 - 2.0).max(4.0), row_h - 5.0),
                    theme.translucent_tint(theme.accent.focus, 0.32),
                    theme.subtle_border(theme.accent.focus),
                    theme.radii.badge,
                    theme.stroke.hairline,
                    theme.glow.subtle,
                );
            }

            // Placement & silence blocks (pack overlapping merged blocks on folded rows into sub-strips).
            let (slot_ids, slot_count) = if lane.folded_count.is_some() && lane.placements.len() > 1
            {
                pack_folded_block_slots(&lane.placements)
            } else {
                (vec![0usize; lane.placements.len()], 1usize)
            };
            let slot_h = ((row_h - 7.0).max(8.0)) / slot_count.max(1) as f32;

            for (pl_idx, pl) in lane.placements.iter().enumerate() {
                let x0 = geom.step_to_x(f64::from(pl.start_step));
                let x1 = geom.step_to_x(f64::from(pl.start_step + pl.length_steps));
                if x1 <= geom.timeline_x || x0 >= lane_tl.right() {
                    continue;
                }
                let slot = slot_ids.get(pl_idx).copied().unwrap_or(0);
                let block_y = y + 3.0 + slot as f32 * slot_h;
                let block_h = if slot_count > 1 {
                    (slot_h - 1.0).max(4.0)
                } else {
                    (row_h - 7.0).max(8.0)
                };
                let r = Rect::new(x0 + 1.5, block_y, (x1 - x0 - 3.0).max(4.0), block_h);
                let pcol = theme.track_color(pl.node_id as usize);
                let pl_sel = pl.selected || view.selected_placements.binary_search(&pl.id).is_ok();
                let text_col = if pl.is_silence {
                    let (fill_top, fill_bot, border, fg) = if is_arr {
                        (
                            theme.dimmed(theme.surface.recessed, theme.opacity.muted),
                            theme.dimmed(theme.surface.recessed, theme.opacity.faint),
                            theme.dimmed(theme.border.subtle, theme.opacity.secondary),
                            theme.text.muted,
                        )
                    } else if pl_sel {
                        (
                            theme.tint_surface(theme.accent.focus, 0.45),
                            theme.tint_surface(theme.accent.focus, 0.18),
                            theme.focus_ring(theme.accent.focus),
                            theme.text.primary,
                        )
                    } else if pl.linked {
                        (
                            theme.tint_surface(theme.accent.focus, 0.26),
                            theme.surface.recessed,
                            theme.subtle_border(theme.accent.focus),
                            theme.text.secondary,
                        )
                    } else if lane.muted {
                        (
                            theme.dimmed(theme.surface.recessed, theme.opacity.secondary),
                            theme.dimmed(theme.surface.recessed, theme.opacity.ghost),
                            theme.dimmed(theme.border.subtle, theme.opacity.subdued),
                            theme.text.muted,
                        )
                    } else {
                        (
                            theme.dimmed(theme.surface.elevated, theme.opacity.strong),
                            theme.dimmed(theme.surface.recessed, theme.opacity.strong),
                            theme.dimmed(theme.text.muted, theme.opacity.strong),
                            theme.text.secondary,
                        )
                    };
                    dl.quad_full(
                        r,
                        QuadStyle::gradient(fill_top, fill_bot)
                            .with_radius(theme.radii.pill)
                            .with_emissive(if pl_sel && !is_arr {
                                theme.glow.subtle
                            } else {
                                theme.glow.none
                            }),
                    );
                    draw_dashed_rect_outline(
                        dl,
                        r,
                        if pl_sel && !is_arr { 1.5 } else { 1.1 },
                        border,
                        5.0,
                        3.0,
                    );
                    if (pl_sel || pl.section.is_some()) && !is_arr && r.h >= 12.0 {
                        draw_glass_top_sheen(dl, r, 4.0, theme.glass.highlight);
                    }
                    fg
                } else {
                    let fully_linked = matches!(pl.material_ranges.as_slice(),[span] if span.start==pl.start_step && span.end==pl.start_step.saturating_add(pl.length_steps));
                    let (fill_top, fill_bot, border, fg) = if is_arr {
                        (
                            theme.dimmed(theme.tint_surface(pcol, 0.34), theme.opacity.prominent),
                            theme.dimmed(theme.surface.recessed, theme.opacity.subdued),
                            theme.border.subtle,
                            theme.text.muted,
                        )
                    } else if lane.muted {
                        (
                            theme.dimmed(theme.tint_surface(pcol, 0.40), theme.opacity.prominent),
                            theme.dimmed(theme.surface.recessed, theme.opacity.prominent),
                            theme.dimmed(theme.border.hairline, theme.opacity.secondary),
                            theme.text.muted,
                        )
                    } else {
                        let (top_emph, bot_emph) = if pl_sel {
                            (0.96, 0.42)
                        } else if pl.linked {
                            (0.78, 0.30)
                        } else {
                            (0.62, 0.20)
                        };
                        let border = if pl_sel {
                            theme.focus_ring(theme.accent.focus)
                        } else if fully_linked {
                            theme.focus_ring(theme.accent.warning_key)
                        } else if pl.linked {
                            // The same block in the section's other instances.
                            theme.subtle_border(theme.accent.focus)
                        } else {
                            theme.border.hairline
                        };
                        (
                            theme.tint_surface(pcol, top_emph),
                            theme.tint_surface(pcol, bot_emph),
                            border,
                            theme.text.primary,
                        )
                    };
                    let hi_mat = fully_linked && !is_arr && !lane.muted;
                    dl.quad_full(
                        r,
                        QuadStyle::gradient(fill_top, fill_bot)
                            .with_radius(theme.radii.pill)
                            .with_border(
                                border,
                                if pl_sel && !is_arr {
                                    1.6
                                } else if hi_mat {
                                    1.4
                                } else {
                                    1.0
                                },
                            )
                            .with_emissive(if pl_sel && !is_arr {
                                0.18
                            } else if hi_mat {
                                0.10
                            } else {
                                0.0
                            }),
                    );
                    if !fully_linked && !is_arr && !lane.muted {
                        for range in &pl.material_ranges {
                            let left = geom.step_to_x(f64::from(range.start)).max(r.x);
                            let right = geom.step_to_x(f64::from(range.end)).min(r.right());
                            let h = theme.scale_px(2.5);
                            if right > left {
                                dl.fill(
                                    Rect::new(left, r.bottom() - h, right - left, h),
                                    theme.accent.warning_key,
                                );
                            }
                        }
                    }
                    if hi_mat && !pl_sel && r.w >= 14.0 && r.h >= 10.0 {
                        let dot_s = theme.scale_px(4.5);
                        dl.rounded_glow(
                            Rect::new(r.right() - dot_s - 3.5, r.y + 4.0, dot_s, dot_s),
                            theme.accent.warning_key,
                            dot_s * 0.5,
                            theme.glow.focus_border,
                        );
                    }
                    // Crisp bright top edge rail on active placements.
                    if !is_arr && !lane.muted && r.h >= 8.0 {
                        dl.fill(
                            Rect::new(r.x + 2.0, r.y + 1.0, (r.w - 4.0).max(0.0), 2.0),
                            pcol,
                        );
                    }
                    // Subtle glass top-edge specular sheen on selected and section-backed blocks.
                    if (pl.selected || pl.section.is_some()) && !is_arr && r.h >= 12.0 {
                        let sheen_rect = if !lane.muted && r.h >= 8.0 {
                            Rect::new(r.x, r.y + 2.0, r.w, (r.h - 2.0).max(0.0))
                        } else {
                            r
                        };
                        draw_glass_top_sheen(dl, sheen_rect, 4.0, theme.glass.highlight);
                    }
                    fg
                };

                let pl_start = u64::from(pl.start_step);
                let pl_end = pl_start + u64::from(pl.length_steps);
                let occluded_by_override = !is_arr
                    && lane
                        .override_info
                        .as_ref()
                        .is_some_and(|ov| ov.from_step < pl_end && ov.end_step > pl_start);

                // Micro-density activity preview tucked along the lower half of qualifying blocks,
                // or `Compare` ghosted input vs luminous output overlay when Score Compare is active.
                let compare_match = view.compare_overlay.as_ref().filter(|cmp| {
                    !is_arr
                        && cmp.lane_id == lane.id
                        && cmp.placement_id == pl.id
                        && cmp.start_step == pl.start_step
                });
                let density_band_top = if let Some(cmp) = compare_match {
                    let band_h = (r.h * 0.44).clamp(6.0, 18.0);
                    let band_top = r.bottom() - band_h - 2.0;
                    let step_w = (r.w / cmp.length_steps.max(1) as f32).max(2.0);
                    for &(rel_s, norm) in &cmp.input_steps {
                        let sx = geom.step_to_x(f64::from(cmp.start_step + rel_s));
                        if sx >= lane_tl.x && sx <= lane_tl.right() {
                            let bh = (band_h * norm).clamp(2.0, band_h);
                            dl.fill(
                                Rect::new(
                                    sx + 0.5,
                                    r.bottom() - 2.0 - bh,
                                    (step_w * 0.55).max(1.5),
                                    bh,
                                ),
                                theme.dimmed(theme.text.muted, theme.opacity.prominent),
                            );
                        }
                    }
                    for &(rel_s, norm) in &cmp.output_steps {
                        let sx = geom.step_to_x(f64::from(cmp.start_step + rel_s));
                        if sx >= lane_tl.x && sx <= lane_tl.right() {
                            let bh = (band_h * norm).clamp(2.0, band_h);
                            dl.rounded_glow(
                                Rect::new(
                                    sx + step_w * 0.35,
                                    r.bottom() - 2.0 - bh,
                                    (step_w * 0.55).max(2.0),
                                    bh,
                                ),
                                theme.accent.audition,
                                1.0,
                                theme.glow.active,
                            );
                        }
                    }
                    Some(band_top)
                } else if !pl.is_silence && !occluded_by_override {
                    draw_placement_density_bars(
                        dl,
                        r,
                        lane_tl,
                        &pl.density_bins,
                        pcol,
                        is_arr,
                        lane.muted,
                        pl.selected,
                        pl.linked,
                        theme,
                    )
                } else {
                    None
                };

                if !occluded_by_override && r.h >= 11.0 {
                    if let Some(lbl_rect) = geom.visible_label_rect(r, 5.0) {
                        // A section's item carries the section sign: it is edited in the section,
                        // and an instance's own block carries the double dagger. Silence blocks add ⊘.
                        let mut lbl = if pl.is_silence {
                            if pl.own {
                                format!("‡ ⊘ {}", pl.node_name)
                            } else if pl.section.is_some() {
                                format!("§ ⊘ {}", pl.node_name)
                            } else {
                                format!("⊘ {}", pl.node_name)
                            }
                        } else if pl.own {
                            format!("‡ {}", pl.node_name)
                        } else if pl.section.is_some() {
                            format!("§ {}", pl.node_name)
                        } else {
                            pl.node_name.clone()
                        };
                        if pl.has_exceptions {
                            lbl.push_str(" *");
                        }
                        if pl.phase_restart {
                            lbl.push_str(" ↩");
                        }
                        let title_rect = match density_band_top {
                            Some(band_top) => {
                                let top_y = r.y + 2.5;
                                Rect::new(
                                    lbl_rect.x,
                                    top_y,
                                    lbl_rect.w,
                                    (band_top - top_y).max(10.5),
                                )
                            }
                            None => lbl_rect,
                        };
                        let max_c = (title_rect.w / theme.char_width(theme.font.small)) as usize;
                        dl.text(
                            title_rect,
                            trim_label(&lbl, max_c),
                            theme.font.small,
                            pl.selected && !is_arr,
                            text_col,
                            TextAlign::Left,
                        );
                    }
                }

                if !is_arr {
                    dl.push_hit_rect(
                        Rect::new(x0, r.y, (x1 - x0).max(1.0), r.h),
                        HitTarget::Arrange(ArrangeHit::Placement {
                            lane_id: lane.id,
                            placement_id: pl.id,
                            start_step: pl.start_step,
                            length_steps: pl.length_steps,
                        }),
                    );
                    if r.w >= 24.0 {
                        dl.push_hit_rect(
                            Rect::new(r.right() - 8.0, r.y, 8.0, r.h),
                            HitTarget::Arrange(ArrangeHit::PlacementResizeRight {
                                lane_id: lane.id,
                                placement_id: pl.id,
                                start_step: pl.start_step,
                                length_steps: pl.length_steps,
                            }),
                        );
                    }
                }
            }

            // Glowing live override double-bar drawn over the lane when active.
            if !is_arr {
                if let Some(ov) = &lane.override_info {
                    let x0 = geom.step_to_x(ov.from_step as f64).max(geom.timeline_x);
                    let x1 = geom.step_to_x(ov.end_step as f64).min(lane_tl.right());
                    if x1 > x0 + 2.0 {
                        let r = Rect::new(x0, y + 2.0, x1 - x0, (row_h - 5.0).max(8.0));
                        dl.hatched_band(
                            r,
                            theme.translucent_tint(theme.accent.override_bar, 1.0),
                            theme.accent.override_bar,
                            theme.radii.pill,
                            10.0,
                            theme.glow.override_bar,
                        );
                        dl.rounded_glow(
                            Rect::new(r.x, r.y, r.w, 2.5),
                            theme.accent.override_bar,
                            1.0,
                            theme.glow.override_bar,
                        );
                        dl.rounded_glow(
                            Rect::new(r.x, r.bottom() - 2.5, r.w, 2.5),
                            theme.accent.override_bar,
                            1.0,
                            theme.glow.override_bar,
                        );
                        if r.w >= 34.0 {
                            // Stop the live override label before any pending/staged mark on this lane so text never collides.
                            let next_mark_x = lane
                                .pending
                                .iter()
                                .chain(&lane.staged)
                                .map(|m| geom.step_to_x(m.step as f64))
                                .filter(|&mx| mx > r.x + 28.0 && mx < r.right())
                                .fold(r.right(), f32::min);
                            let lbl_w = (next_mark_x - r.x - 6.0).max(0.0);
                            if lbl_w >= 28.0 {
                                let max_c =
                                    ((lbl_w - 6.0) / theme.char_width(theme.font.small)) as usize;
                                let lbl = format!("▶ LIVE: {}", ov.node_name);
                                dl.text(
                                    Rect::new(r.x + 6.0, r.y, lbl_w - 6.0, r.h),
                                    trim_label(&lbl, max_c),
                                    theme.font.small,
                                    true,
                                    theme.text.primary,
                                    TextAlign::Left,
                                );
                            }
                        }
                    }
                }

                // Pending (`◆`/`■`) & Staged (`◇`/`□`) launch/release preview bands & beacons.
                for (marks, is_staged) in [(&lane.pending, false), (&lane.staged, true)] {
                    for mark in marks {
                        let mx = geom.step_to_x(mark.step as f64);
                        if mx < geom.timeline_x - 4.0 || mx > lane_tl.right() {
                            continue;
                        }
                        let col = if mark.is_release {
                            theme.accent.alert
                        } else if is_staged {
                            theme.accent.modulation
                        } else {
                            theme.accent.warning_key
                        };
                        if is_staged {
                            let span_w = (lane_tl.right() - mx).max(24.0);
                            let preview_band =
                                Rect::new(mx, y + 3.0, span_w, (row_h - 7.0).max(12.0));
                            dl.rounded(
                                preview_band,
                                theme.translucent_tint(col, 0.50),
                                theme.radii.badge,
                            );
                            draw_dashed_rect_outline(
                                dl,
                                preview_band,
                                1.2,
                                theme.subtle_border(col),
                                6.0,
                                4.0,
                            );
                        }
                        let badge_w = (mark.label.chars().count() as f32
                            * theme.char_width(theme.font.caption)
                            + 12.0)
                            .clamp(48.0, 108.0)
                            .min((lane_tl.right() - mx).max(20.0));
                        let pill = Rect::new(mx + 2.0, y + 5.0, badge_w, (row_h - 11.0).max(14.0));
                        let (pill_bg, pill_border, pill_fg) = theme.pill_colors(col, true);
                        if is_staged {
                            dl.rounded_glow(pill, pill_bg, theme.radii.badge, theme.glow.active);
                            draw_dashed_rect_outline(dl, pill, 1.0, pill_border, 4.0, 2.5);
                        } else {
                            dl.panel(
                                pill,
                                pill_bg,
                                pill_border,
                                theme.radii.badge,
                                theme.stroke.hairline,
                                0.48,
                            );
                        }
                        let max_c =
                            ((pill.w - 6.0) / theme.char_width(theme.font.caption)) as usize;
                        dl.text(
                            pill.inset(3.0, 0.0),
                            trim_label(&mark.label, max_c),
                            theme.font.caption,
                            true,
                            pill_fg,
                            TextAlign::Left,
                        );
                    }
                }
            }
        });
    }

    // Inline `+ Lane` button docked cleanly in the lane gutter below the last visible row.
    let shown_rows = rows.len().saturating_sub(first).min(visible);
    let add_btn_h = theme.scale_px(22.0);
    let after_rows_y = body.y + shown_rows as f32 * row_h;
    if body.bottom() - after_rows_y >= add_btn_h + 6.0 && geom.gutter_w >= 64.0 {
        let btn_w = (geom.gutter_w - 14.0).max(52.0);
        let btn_r = Rect::new(body.x + 6.0, after_rows_y + 5.0, btn_w, add_btn_h);
        dl.panel(
            btn_r,
            theme.surface.recessed,
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            btn_r,
            "+ Lane",
            theme.font.caption,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(btn_r, HitTarget::Arrange(ArrangeHit::AddLaneButton));
    }

    draw_gutter_scrollbar(dl, body, geom, scroll, view.focused, theme);
}

/// Render crisp micro-density activity preview bars along the lower half of a placement block
/// when `block.w >= 28 px` and `block.h >= 20 px`. Returns the top Y coordinate of the bar band
/// so callers can tuck the placement title cleanly above it.
#[allow(clippy::too_many_arguments)]
fn draw_placement_density_bars(
    dl: &mut DisplayList,
    block: Rect,
    timeline_clip: Rect,
    bins: &[u8],
    accent: Color,
    is_arr: bool,
    muted: bool,
    selected: bool,
    linked: bool,
    theme: &Theme,
) -> Option<f32> {
    if block.w < 28.0 || block.h < 20.0 || bins.is_empty() || !bins.iter().any(|&v| v > 0) {
        return None;
    }
    let band_top = (block.y + (block.h * 0.52).max(12.5)).min(block.bottom() - 5.0);
    let band_bottom = block.bottom() - 2.5;
    let band_h = (band_bottom - band_top).max(3.0);
    let inner_x = block.x + 3.0;
    let inner_w = (block.w - 6.0).max(1.0);
    let slot_w = inner_w / bins.len() as f32;
    let gap = if slot_w >= 4.0 {
        1.0
    } else if slot_w >= 2.5 {
        0.5
    } else {
        0.0
    };
    let bar_w = (slot_w - gap).max(1.0);
    let base_alpha = if is_arr || muted {
        0.24
    } else if selected {
        0.56
    } else if linked {
        0.46
    } else {
        0.40
    };

    for (i, &raw) in bins.iter().enumerate() {
        if raw == 0 {
            continue;
        }
        let bx = inner_x + i as f32 * slot_w;
        if bx + bar_w < timeline_clip.x || bx > timeline_clip.right() {
            continue;
        }
        let norm = f32::from(raw) / 255.0;
        let bh = (band_h * (0.22 + 0.78 * norm)).clamp(1.5, band_h);
        let alpha = base_alpha * (0.72 + 0.28 * norm);
        dl.rounded(
            Rect::new(bx, band_bottom - bh, bar_w, bh),
            theme.dimmed(accent, alpha),
            1.0,
        );
    }

    Some(band_top)
}

/// Greedily pack overlapping merged blocks inside a folded shared-instrument row into
/// non-overlapping horizontal sub-strips (returns `(slot_per_block, total_slots)`).
fn pack_folded_block_slots(
    blocks: &[cadence_app::view::ArrangePlacementBlock],
) -> (Vec<usize>, usize) {
    let mut slot_ends: Vec<u64> = Vec::new();
    let mut assigned = Vec::with_capacity(blocks.len());
    for block in blocks {
        let start = u64::from(block.start_step);
        let end = start + u64::from(block.length_steps);
        if let Some(slot) = slot_ends.iter().position(|&e| e <= start) {
            slot_ends[slot] = end;
            assigned.push(slot);
        } else {
            assigned.push(slot_ends.len());
            slot_ends.push(end);
        }
    }
    (assigned, slot_ends.len().max(1))
}

fn draw_ms_pill(
    dl: &mut DisplayList,
    rect: Rect,
    label: &str,
    active: bool,
    staged: Option<bool>,
    active_col: Color,
    theme: &Theme,
) {
    let (fill, text_col) = if let Some(next_on) = staged {
        let accent = if next_on {
            active_col
        } else {
            theme.accent.modulation
        };
        let (bg, _, fg) = theme.pill_colors(accent, false);
        (bg, fg)
    } else if active {
        let (bg, _, fg) = theme.pill_colors(active_col, false);
        (bg, fg)
    } else {
        (theme.surface.recessed, theme.text.muted)
    };
    dl.rounded(rect, fill, theme.radii.badge);
    if staged.is_some() {
        draw_dashed_rect_outline(dl, rect, 1.0, theme.accent.modulation, 3.0, 2.0);
    }
    dl.text(
        rect,
        label,
        theme.font.caption,
        active || staged.is_some(),
        text_col,
        TextAlign::Center,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::{ArrangeLaneRow, ArrangeOverrideRow, ArrangePlacementBlock};
    use cadence_app::ArrangeView;

    fn sample_view(override_info: Option<ArrangeOverrideRow>) -> ArrangeDeckView {
        ArrangeDeckView {
            vertical_zoom: 1.,
            lane_scroll: None,
            mode: ArrangeView::Placements,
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
            playhead_step: Some(32.0),
            playhead_clock: Some((3, 1, 1)),
            solo_audition: false,
            playing: true,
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
            lanes: vec![ArrangeLaneRow {
                id: 1,
                index: 0,
                name: "Arp".into(),
                voice_hint: None,
                key_char: Some('e'),
                shares_rack_above: false,
                shares_rack_below: false,
                folded_count: None,
                selected: true,
                muted: false,
                solo: false,
                staged_mute: None,
                staged_solo: None,
                meter_peak: None,
                meter_norms: None,
                meter_hot: false,
                meter_clipped: false,
                placements: vec![
                    ArrangePlacementBlock {
                        id: 10,
                        node_id: 100,
                        node_name: "Intro Hook".into(),
                        start_step: 0,
                        length_steps: 16,
                        section: None,
                        own: false,
                        phase_restart: false,
                        has_exceptions: false,
                        is_silence: false,
                        selected: false,
                        linked: false,
                        material_ranges: Vec::new(),
                        density_bins: cadence_app::view::PlacementDensityBins::empty(),
                    },
                    ArrangePlacementBlock {
                        id: 11,
                        node_id: 101,
                        node_name: "Arp 16th".into(),
                        start_step: 16,
                        length_steps: 48,
                        section: None,
                        own: false,
                        phase_restart: false,
                        has_exceptions: false,
                        is_silence: false,
                        selected: false,
                        linked: false,
                        material_ranges: Vec::new(),
                        density_bins: cadence_app::view::PlacementDensityBins::empty(),
                    },
                ],
                override_info,
                pending: Vec::new(),
                staged: Vec::new(),
            }],
            selected_box: None,
            selected_placements: Vec::new(),
            evaluated: None,
            compare_available: false,
            compare_active: false,
            compare_label: None,
            compare_overlay: None,
            inline_bar: None,
        }
    }

    #[test]
    fn active_live_override_suppresses_occluded_main_row_placement_text_but_keeps_underlay() {
        let theme = Theme::cadence_dark();
        let body = Rect::new(0.0, 0.0, 960.0, 84.0);
        let geom = TimelineGeom {
            gutter_w: 160.0,
            timeline_x: 164.0,
            timeline_w: 796.0,
            start_step: 0.0,
            span_steps: 128.0,
        };
        let row_h = (body.h / 2.0).clamp(24.0, 42.0);

        // Full and partial overlap both suppress main-row label on "Arp 16th" while retaining
        // the dimmed `↪ arr.` underlay label and the non-overlapped "Intro Hook" main-row label.
        for (from_step, end_step) in [(16, 64), (32, 80)] {
            let view = sample_view(Some(ArrangeOverrideRow {
                node_id: 200,
                node_name: "Arp 32nd Lift".into(),
                from_step,
                end_step,
            }));
            let mut dl = DisplayList::new(960.0, 200.0, 1.0);
            draw_placements(&mut dl, body, &view, geom, &theme);

            let main_row_texts: Vec<&str> = dl
                .base
                .texts
                .iter()
                .filter(|t| t.rect.y < body.y + row_h - 0.5)
                .map(|t| t.text.as_str())
                .collect();
            let arr_row_texts: Vec<&str> = dl
                .base
                .texts
                .iter()
                .filter(|t| t.rect.y >= body.y + row_h - 0.5)
                .map(|t| t.text.as_str())
                .collect();

            assert!(
                main_row_texts
                    .iter()
                    .any(|s| s.contains("LIVE: Arp 32nd Lift")),
                "expected LIVE override label on main row, got {main_row_texts:?}"
            );
            assert!(
                !main_row_texts.iter().any(|s| s.contains("Arp 16th")),
                "occluded placement label must be suppressed on main row ({from_step}..{end_step}), got {main_row_texts:?}"
            );
            assert!(
                main_row_texts.iter().any(|s| s.contains("Intro Hook")),
                "non-overlapped placement label must remain visible on main row, got {main_row_texts:?}"
            );
            assert!(
                arr_row_texts.iter().any(|s| s.contains("arr.")),
                "expected arr. underlay gutter label, got {arr_row_texts:?}"
            );
            assert!(
                arr_row_texts.iter().any(|s| s.contains("Arp 16th")),
                "overridden placement label must remain visible on arr. underlay row, got {arr_row_texts:?}"
            );
            assert!(
                arr_row_texts.iter().any(|s| s.contains("Intro Hook")),
                "earlier placement label must remain visible on arr. underlay row, got {arr_row_texts:?}"
            );
        }

        // Without an override, "Arp 16th" renders normally on the main row.
        let view_no_ov = sample_view(None);
        let mut dl_no_ov = DisplayList::new(960.0, 200.0, 1.0);
        draw_placements(&mut dl_no_ov, body, &view_no_ov, geom, &theme);
        assert!(
            dl_no_ov
                .base
                .texts
                .iter()
                .any(|t| t.text.contains("Arp 16th")),
            "placement label must render normally when no live override is active"
        );
    }

    #[test]
    fn left_clipped_placement_label_clamps_to_timeline_left_edge() {
        let theme = Theme::cadence_dark();
        let body = Rect::new(0.0, 0.0, 960.0, 84.0);
        // Viewport starts at step 32, so placement 0..96 is scrolled partially off the left edge
        // (x0 < timeline_x, visible span 32..96), while 0..33 leaves only a tiny < 26 px sliver.
        let geom = TimelineGeom {
            gutter_w: 160.0,
            timeline_x: 164.0,
            timeline_w: 796.0,
            start_step: 32.0,
            span_steps: 128.0,
        };
        let mut view = sample_view(None);
        view.page_start_step = 32;
        view.lanes[0].placements = vec![
            ArrangePlacementBlock {
                id: 20,
                node_id: 200,
                node_name: "Tiny Sliver".into(),
                start_step: 0,
                length_steps: 33,
                section: None,
                own: false,
                phase_restart: false,
                has_exceptions: false,
                is_silence: false,
                selected: false,
                linked: false,
                material_ranges: Vec::new(),
                density_bins: cadence_app::view::PlacementDensityBins::empty(),
            },
            ArrangePlacementBlock {
                id: 21,
                node_id: 201,
                node_name: "Long Verse Pad".into(),
                start_step: 0,
                length_steps: 96,
                section: None,
                own: false,
                phase_restart: false,
                has_exceptions: true,
                is_silence: false,
                selected: true,
                linked: false,
                material_ranges: Vec::new(),
                density_bins: cadence_app::view::PlacementDensityBins::empty(),
            },
        ];

        let mut dl = DisplayList::new(960.0, 200.0, 1.0);
        draw_placements(&mut dl, body, &view, geom, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);

        let long_lbl = dl
            .base
            .texts
            .iter()
            .find(|t| t.text.contains("Long Verse Pad *"))
            .expect("left-clipped placement must keep its label visible inside the timeline");
        assert!(
            long_lbl.rect.x >= geom.timeline_x,
            "clamped label x ({}) must stay >= timeline_x ({})",
            long_lbl.rect.x,
            geom.timeline_x
        );
        assert!(
            (long_lbl.rect.x - (geom.timeline_x + 5.0)).abs() < 0.01,
            "left-clipped placement label should sit cleanly at timeline_x + 5.0, got {}",
            long_lbl.rect.x
        );
        assert!(
            !dl.base.texts.iter().any(|t| t.text.contains("Tiny Sliver")),
            "narrow left-clipped sliver (< 26 px visible) must omit cramped label"
        );
    }

    #[test]
    fn live_override_bar_identifies_the_playing_part_without_shortcut_instructions() {
        let theme = Theme::cadence_dark();
        let body = Rect::new(0.0, 0.0, 1200.0, 84.0);
        let geom = TimelineGeom {
            gutter_w: 160.0,
            timeline_x: 164.0,
            timeline_w: 1036.0,
            start_step: 0.0,
            span_steps: 128.0,
        };
        let view = sample_view(Some(ArrangeOverrideRow {
            node_id: 200,
            node_name: "Arp Lift".into(),
            from_step: 0,
            end_step: 128,
        }));
        let mut dl = DisplayList::new(1200.0, 200.0, 1.0);
        draw_placements(&mut dl, body, &view, geom, &theme);
        assert!(dl.base.texts.iter().any(|t| t.text == "▶ LIVE: Arp Lift"));
        assert!(!dl.base.texts.iter().any(|t| t.text.contains("Alt+")));
    }

    #[test]
    fn silence_blocks_and_folded_shared_instrument_badge_render_with_balanced_clips() {
        let theme = Theme::cadence_dark();
        let body = Rect::new(0.0, 0.0, 960.0, 120.0);
        let geom = TimelineGeom {
            gutter_w: 168.0,
            timeline_x: 172.0,
            timeline_w: 788.0,
            start_step: 0.0,
            span_steps: 128.0,
        };
        let mut view = sample_view(None);
        view.lanes[0].name = "Kit".into();
        view.lanes[0].folded_count = Some(3);
        view.lanes[0].placements = vec![
            ArrangePlacementBlock {
                id: 30,
                node_id: 0,
                node_name: "Silence".into(),
                start_step: 0,
                length_steps: 32,
                section: Some("Verse".into()),
                own: false,
                phase_restart: false,
                has_exceptions: false,
                is_silence: true,
                selected: true,
                linked: false,
                material_ranges: Vec::new(),
                density_bins: cadence_app::view::PlacementDensityBins::empty(),
            },
            ArrangePlacementBlock {
                id: 31,
                node_id: 0,
                node_name: "Silence".into(),
                start_step: 64,
                length_steps: 32,
                section: Some("Chorus".into()),
                own: true,
                phase_restart: false,
                has_exceptions: false,
                is_silence: true,
                selected: false,
                linked: false,
                material_ranges: Vec::new(),
                density_bins: cadence_app::view::PlacementDensityBins::empty(),
            },
        ];

        let mut dl = DisplayList::new(960.0, 200.0, 1.0);
        draw_placements(&mut dl, body, &view, geom, &theme);
        assert_eq!(dl.current_clip(), dl.viewport);

        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(
            texts.iter().any(|t| t.contains("§ ⊘ Silence")),
            "section silence block must render `§ ⊘ Silence`, got {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("‡ ⊘ Silence")),
            "instance silence block must render `‡ ⊘ Silence`, got {texts:?}"
        );
        assert!(
            texts.contains(&"×3"),
            "folded shared-instrument row must render `×3` badge, got {texts:?}"
        );
        assert!(
            dl.base.curve_vertices.len() > 20,
            "dashed silence outlines should emit dashed border strokes"
        );
    }

    #[test]
    fn arrange_vertical_overflow_renders_header_scroll_badge_and_gutter_scrollbar() {
        use super::super::draw_arrange;
        use cadence_app::view::UiModeKind;

        let theme = Theme::cadence_dark();
        let make_five_lane_view = |selected_idx: usize| {
            let mut view = sample_view(None);
            view.lanes = ["Kick", "Hats", "Bass", "Arp", "Lead"]
                .iter()
                .enumerate()
                .map(|(idx, name)| ArrangeLaneRow {
                    id: (idx + 1) as u64,
                    index: idx,
                    name: (*name).into(),
                    voice_hint: None,
                    key_char: Some(match idx {
                        0 => 'q',
                        1 => 'w',
                        2 => 'e',
                        3 => 'r',
                        _ => 't',
                    }),
                    shares_rack_above: false,
                    shares_rack_below: false,
                    folded_count: None,
                    selected: idx == selected_idx,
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
                })
                .collect();
            view.selected_lane = Some((selected_idx + 1) as u64);
            view
        };

        // 136px tall outer Arrange deck -> inner ~99px -> minus 22px ruler = ~77px body -> 3 rows at 24px.
        let compact = Rect::new(0.0, 0.0, 920.0, 136.0);
        let expected_track_col = theme.meter.track_bg.to_linear();
        let expected_thumb_col = theme.glow_tint(theme.accent.focus, 0.75).to_linear();

        for (selected_idx, expected_badge, expected_visible) in [
            (0, "▼2", ["Kick", "Hats", "Bass"]),
            (2, "▲1 ▼1", ["Hats", "Bass", "Arp"]),
            (4, "▲2", ["Bass", "Arp", "Lead"]),
        ] {
            let view = make_five_lane_view(selected_idx);
            let mut dl = DisplayList::new(920.0, 300.0, 1.0);
            draw_arrange(&mut dl, compact, &view, UiModeKind::Normal, &theme);
            assert_eq!(dl.current_clip(), dl.viewport);

            let badge = dl
                .base
                .texts
                .iter()
                .find(|t| t.text == expected_badge)
                .unwrap_or_else(|| {
                    panic!(
                        "expected scroll badge {expected_badge:?} for selected_idx={selected_idx}, got {:?}",
                        dl.base.texts.iter().map(|t| t.text.as_str()).collect::<Vec<_>>()
                    )
                });
            let lane_hdr = dl
                .base
                .texts
                .iter()
                .find(|t| t.text.starts_with("LANE"))
                .expect("LANE gutter header");
            assert!(
                lane_hdr.rect.right() < badge.rect.x,
                "LANE header ({:?}) must not overlap scroll badge ({:?})",
                lane_hdr.rect,
                badge.rect
            );
            for lane_name in expected_visible {
                assert!(
                    dl.base.texts.iter().any(|t| t.text == lane_name),
                    "expected visible lane {lane_name:?} for selected_idx={selected_idx}"
                );
            }
            assert!(
                dl.base
                    .quads
                    .iter()
                    .any(|q| (q.rect[2] - 3.0).abs() < 0.01 && q.color_top == expected_track_col),
                "overflowing Arrange must emit 3px gutter scrollbar track"
            );
            assert!(
                dl.base
                    .quads
                    .iter()
                    .any(|q| (q.rect[2] - 3.0).abs() < 0.01 && q.color_top == expected_thumb_col),
                "overflowing Arrange must emit 3px gutter scrollbar thumb"
            );
        }

        // Tall viewport where all 5 lanes fit omits both badge and scrollbar.
        let tall = Rect::new(0.0, 0.0, 920.0, 260.0);
        let view = make_five_lane_view(2);
        let mut dl_tall = DisplayList::new(920.0, 300.0, 1.0);
        draw_arrange(&mut dl_tall, tall, &view, UiModeKind::Normal, &theme);
        assert_eq!(dl_tall.current_clip(), dl_tall.viewport);
        assert!(
            !dl_tall
                .base
                .texts
                .iter()
                .any(|t| t.text.contains('▲') || t.text.contains('▼')),
            "non-overflowing Arrange must omit scroll count badge"
        );
        assert!(
            !dl_tall
                .base
                .quads
                .iter()
                .any(|q| (q.rect[2] - 3.0).abs() < 0.01 && q.color_top == expected_track_col),
            "non-overflowing Arrange must omit gutter scrollbar track"
        );
    }

    #[test]
    fn arrange_renders_section_conductor_badges_and_lane_voice_hint() {
        use super::super::draw_arrange;
        use cadence_app::view::{
            SectionBand, SectionConductorBadge, SectionConductorBadgeKind, UiModeKind,
        };

        let theme = Theme::cadence_dark();
        let mut view = sample_view(None);
        view.lanes[0].voice_hint = Some("+12st · 80%".into());
        view.sections = vec![SectionBand {
            id: 1,
            instance: 10,
            name: "Chorus".into(),
            context: Some(
                "F4 Major · follows Chorus chords · 128 BPM · straight · 2 values".into(),
            ),
            conductor_badges: vec![
                SectionConductorBadge {
                    label: "F4 Major".into(),
                    kind: SectionConductorBadgeKind::Conductor,
                },
                SectionConductorBadge {
                    label: "follows Chorus chords".into(),
                    kind: SectionConductorBadgeKind::Follows,
                },
                SectionConductorBadge {
                    label: "128 BPM".into(),
                    kind: SectionConductorBadgeKind::Tempo,
                },
                SectionConductorBadge {
                    label: "straight".into(),
                    kind: SectionConductorBadgeKind::Feel,
                },
                SectionConductorBadge {
                    label: "2 values".into(),
                    kind: SectionConductorBadgeKind::Values,
                },
            ],
            start_step: 0,
            length_steps: 128,
            key_char: Some('1'),
            active: true,
            queued: false,
            staged: false,
            under_cursor: false,
            sibling_pass: false,
        }];
        let mut dl = DisplayList::new(1120.0, 220.0, 1.0);
        draw_arrange(
            &mut dl,
            Rect::new(0.0, 0.0, 1120.0, 220.0),
            &view,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);
        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.iter().any(|t| t.contains("Chorus")));
        assert!(texts.iter().any(|t| t.contains("F4 Major")));
        assert!(texts.iter().any(|t| t.contains("128 BPM")));
        assert!(texts.iter().any(|t| t.contains("straight")));
        assert!(texts.iter().any(|t| t.contains("2 values")));
        assert!(texts.iter().any(|t| t.contains("+12st")));
    }

    #[test]
    fn placement_micro_density_bars_render_below_title_and_skip_tiny_or_silent_blocks() {
        let theme = Theme::cadence_dark();
        let body = Rect::new(0.0, 0.0, 960.0, 42.0);
        let geom = TimelineGeom {
            gutter_w: 160.0,
            timeline_x: 164.0,
            timeline_w: 796.0,
            start_step: 0.0,
            span_steps: 128.0,
        };

        let mut view = sample_view(None);
        view.show_lane_meters = true;
        view.lanes[0].meter_peak = Some([0.62, 0.54]);
        view.lanes[0].meter_norms = Some(cadence_app::view::StereoMeterNorms::from_peaks([
            0.62, 0.54,
        ]));
        let bins: cadence_app::view::PlacementDensityBins =
            (0..16).map(|i| if i % 2 == 0 { 220 } else { 0 }).collect();
        view.lanes[0].placements = vec![ArrangePlacementBlock {
            id: 40,
            node_id: 100,
            node_name: "Lead Arp".into(),
            start_step: 0,
            length_steps: 32,
            section: Some("Verse".into()),
            own: false,
            phase_restart: false,
            has_exceptions: false,
            is_silence: false,
            selected: true,
            linked: false,
            material_ranges: Vec::new(),
            density_bins: bins,
        }];

        let mut dl_with_bins = DisplayList::new(960.0, 120.0, 1.0);
        draw_placements(&mut dl_with_bins, body, &view, geom, &theme);
        assert_eq!(dl_with_bins.current_clip(), dl_with_bins.viewport);

        let mut view_empty_bins = view.clone();
        view_empty_bins.lanes[0].placements[0].density_bins.clear();
        let mut dl_no_bins = DisplayList::new(960.0, 120.0, 1.0);
        draw_placements(&mut dl_no_bins, body, &view_empty_bins, geom, &theme);

        // Exactly 8 non-zero bins emit 8 miniature density bar quads.
        assert_eq!(
            dl_with_bins.base.quads.len() - dl_no_bins.base.quads.len(),
            8,
            "expected 8 micro-density bar quads for 8 non-zero bins"
        );

        let title = dl_with_bins
            .base
            .texts
            .iter()
            .find(|t| t.text.contains("Lead Arp"))
            .expect("placement title");
        let block_top = body.y + 3.0;
        let block_h = body.h - 7.0;
        let expected_band_top =
            (block_top + (block_h * 0.52).max(12.5)).min(block_top + block_h - 5.0);
        assert!(
            title.rect.bottom() <= expected_band_top + 0.5,
            "title ({:?}) must sit strictly above micro-density bar band ({expected_band_top})",
            title.rect
        );

        // Narrow block (< 28 px wide) omits density bars cleanly.
        let mut narrow = view.clone();
        narrow.lanes[0].placements[0].length_steps = 2; // ~12 px wide
        let mut narrow_empty = narrow.clone();
        narrow_empty.lanes[0].placements[0].density_bins.clear();
        let mut dl_narrow = DisplayList::new(960.0, 120.0, 1.0);
        let mut dl_narrow_empty = DisplayList::new(960.0, 120.0, 1.0);
        draw_placements(&mut dl_narrow, body, &narrow, geom, &theme);
        draw_placements(&mut dl_narrow_empty, body, &narrow_empty, geom, &theme);
        assert_eq!(
            dl_narrow.base.quads.len(),
            dl_narrow_empty.base.quads.len(),
            "narrow block (< 28 px) must omit micro-density bars"
        );
    }
}
