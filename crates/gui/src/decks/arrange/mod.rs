//! GPU Arrange deck: Placements, Evaluated Overview, and Evaluated Lane Roll,
//! with continuous zoom, smooth 60/120fps laser playhead, glowing override double-bars,
//! pending/staged beacons, loop bands, and Strudel-style live playhead note illumination.
mod overview;
mod placements;
mod roll;

use crate::chrome::{
    deck_frame_header_rect_scaled, draw_deck_frame, DeckFrameSpec, DeckHeaderGeometry,
};
use crate::display::{centered_window_start, trim_label, DisplayList, QuadStyle, Rect, TextAlign};
use crate::hit::{ArrangeHit, HitTarget};
use crate::theme::{Color, Theme};
use crate::widgets::primitives::{
    draw_dashed_polyline, draw_dashed_rect_outline, draw_dashed_segment, draw_glass_top_sheen,
    draw_vertical_scrollbar, eval_cubic_bezier,
};
use crate::widgets::studio::{MeterOrientation, StereoMeter};
use cadence_app::layout::TileId;
use cadence_app::view::{ArrangeDeckView, UiModeKind};
use cadence_app::ArrangeView;

/// Vertical scroll window state shared by Arrange's ruler header badge and row renderers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ArrangeScrollWindow {
    pub row_h: f32,
    pub total_rows: usize,
    pub visible_rows: usize,
    pub first_row: usize,
    pub above_lanes: usize,
    pub below_lanes: usize,
}

impl ArrangeScrollWindow {
    pub(super) fn overflows(self) -> bool {
        self.total_rows > self.visible_rows
    }

    pub(super) fn badge_label(self) -> Option<String> {
        match (self.above_lanes > 0, self.below_lanes > 0) {
            (true, true) => Some(format!("▲{} ▼{}", self.above_lanes, self.below_lanes)),
            (true, false) => Some(format!("▲{}", self.above_lanes)),
            (false, true) => Some(format!("▼{}", self.below_lanes)),
            (false, false) => None,
        }
    }
}

/// Build the visual row table for Arrange Placements: each lane plus an optional dimmed `arr.`
/// underlay row when a live override is active on that lane.
pub(super) fn placement_rows(view: &ArrangeDeckView) -> Vec<(usize, bool)> {
    let mut rows = Vec::with_capacity(view.lanes.len());
    for (i, lane) in view.lanes.iter().enumerate() {
        rows.push((i, false));
        if lane.override_info.is_some() {
            rows.push((i, true));
        }
    }
    rows
}

/// Normalize vertical zoom factor for Arrange rows (`0.5..=2.5`, falling back to `1.0`).
#[inline]
pub(super) fn normalize_arrange_v_zoom(v_zoom: f32) -> f32 {
    if v_zoom.is_finite() {
        v_zoom.clamp(0.5, 2.5)
    } else {
        1.0
    }
}

/// Compute the clamped vertical scroll window and hidden lane counts for Arrange Placements.
pub(super) fn compute_placements_scroll(
    view: &ArrangeDeckView,
    rows: &[(usize, bool)],
    body: Rect,
    v_zoom: f32,
    lane_scroll: Option<usize>,
) -> ArrangeScrollWindow {
    let total_rows = rows.len();
    if total_rows == 0 {
        return ArrangeScrollWindow {
            row_h: 24.0,
            total_rows: 0,
            visible_rows: 0,
            first_row: 0,
            above_lanes: 0,
            below_lanes: 0,
        };
    }
    let v_zoom = normalize_arrange_v_zoom(v_zoom);
    let base_row_h = (body.h / total_rows as f32).clamp(24.0, 42.0);
    let row_h = if (v_zoom - 1.0).abs() <= 1e-4 {
        base_row_h
    } else {
        (base_row_h * v_zoom).clamp(16.0, 96.0)
    };
    let visible_rows = ((body.h / row_h).floor().max(1.0) as usize).min(total_rows);
    let max_first = total_rows.saturating_sub(visible_rows);
    let first_row = if let Some(scroll_lane_idx) = lane_scroll {
        rows.iter()
            .position(|&(i, arr)| !arr && i >= scroll_lane_idx)
            .unwrap_or(max_first)
            .min(max_first)
    } else {
        let sel_row = rows
            .iter()
            .position(|&(i, arr)| !arr && view.lanes[i].selected)
            .unwrap_or(0);
        centered_window_start(sel_row, total_rows, visible_rows)
    };
    let end_row = (first_row + visible_rows).min(total_rows);
    let above_lanes = rows[..first_row].iter().filter(|&&(_, arr)| !arr).count();
    let below_lanes = rows[end_row..].iter().filter(|&&(_, arr)| !arr).count();
    ArrangeScrollWindow {
        row_h,
        total_rows,
        visible_rows,
        first_row,
        above_lanes,
        below_lanes,
    }
}

/// Compute the clamped vertical scroll window and hidden lane counts for Arrange Overview.
pub(super) fn compute_overview_scroll(
    view: &ArrangeDeckView,
    body: Rect,
    v_zoom: f32,
    lane_scroll: Option<usize>,
) -> ArrangeScrollWindow {
    let total_rows = view.lanes.len();
    if total_rows == 0 {
        return ArrangeScrollWindow {
            row_h: 24.0,
            total_rows: 0,
            visible_rows: 0,
            first_row: 0,
            above_lanes: 0,
            below_lanes: 0,
        };
    }
    let v_zoom = normalize_arrange_v_zoom(v_zoom);
    let base_row_h = (body.h / total_rows as f32).clamp(24.0, 72.0);
    let row_h = if (v_zoom - 1.0).abs() <= 1e-4 {
        base_row_h
    } else {
        (base_row_h * v_zoom).clamp(16.0, 96.0)
    };
    let visible_rows = ((body.h / row_h).floor().max(1.0) as usize).min(total_rows);
    let max_first = total_rows.saturating_sub(visible_rows);
    let first_row = if let Some(scroll_lane_idx) = lane_scroll {
        scroll_lane_idx.min(max_first)
    } else {
        let sel_row = view.lanes.iter().position(|l| l.selected).unwrap_or(0);
        centered_window_start(sel_row, total_rows, visible_rows)
    };
    let end_row = (first_row + visible_rows).min(total_rows);
    ArrangeScrollWindow {
        row_h,
        total_rows,
        visible_rows,
        first_row,
        above_lanes: first_row,
        below_lanes: total_rows.saturating_sub(end_row),
    }
}

/// Draw a subtle vertical scrollbar track and thumb along the right edge of the Arrange lane
/// gutter whenever rows overflow the viewport vertically.
pub(super) fn draw_gutter_scrollbar(
    dl: &mut DisplayList,
    body: Rect,
    geom: TimelineGeom,
    scroll: ArrangeScrollWindow,
    focused: bool,
    theme: &Theme,
) {
    if !scroll.overflows() || body.h < 12.0 {
        return;
    }
    let track = Rect::new(
        body.x + geom.gutter_w - 2.5,
        body.y + 2.0,
        3.0,
        (body.h - 4.0).max(8.0),
    );
    let thumb_col = if focused {
        theme.dimmed(theme.accent.focus, theme.opacity.prominent)
    } else {
        theme.dimmed(theme.text.secondary, theme.opacity.muted)
    };
    draw_vertical_scrollbar(
        dl,
        track,
        scroll.first_row,
        scroll.visible_rows,
        scroll.total_rows,
        thumb_col,
        theme,
    );
}

/// Shared horizontal timeline geometry passed to the Arrange sub-views.
#[derive(Clone, Copy, Debug)]
pub(super) struct TimelineGeom {
    pub gutter_w: f32,
    pub timeline_x: f32,
    pub timeline_w: f32,
    pub start_step: f64,
    pub span_steps: f64,
}

impl TimelineGeom {
    pub(super) fn step_to_x(self, step: f64) -> f32 {
        self.timeline_x + ((step - self.start_step) / self.span_steps) as f32 * self.timeline_w
    }

    /// Clamp a timeline block's horizontal label box to `[timeline_x, timeline_x + timeline_w]`
    /// so partially scrolled placement and section titles remain cleanly visible inside the timeline.
    pub(super) fn visible_label_rect(self, block: Rect, pad_x: f32) -> Option<Rect> {
        let vis_x0 = block.x.max(self.timeline_x);
        let vis_x1 = block.right().min(self.timeline_x + self.timeline_w);
        let vis_w = vis_x1 - vis_x0;
        (vis_w >= 26.0).then(|| {
            Rect::new(
                vis_x0 + pad_x,
                block.y,
                (vis_w - pad_x * 2.0).max(0.0),
                block.h,
            )
        })
    }
}

/// Draw a left-edge gutter bracket joining adjacent Arrange lanes that share an instrument.
pub(super) fn draw_shared_instrument_bracket(
    dl: &mut DisplayList,
    x: f32,
    y: f32,
    row_h: f32,
    shares_above: bool,
    shares_below: bool,
    theme: &Theme,
) {
    if !shares_above && !shares_below {
        return;
    }
    let top = if shares_above { y } else { y + 5.0 };
    let bottom = if shares_below {
        y + row_h
    } else {
        y + row_h - 5.0
    };
    let bracket = theme.text.secondary;
    dl.fill(
        Rect::new(x + 1.0, top, 2.0, (bottom - top).max(1.0)),
        bracket,
    );
    if !shares_above {
        dl.fill(Rect::new(x + 1.0, top, 5.0, 2.0), bracket);
    }
    if !shares_below {
        dl.fill(Rect::new(x + 1.0, bottom - 2.0, 5.0, 2.0), bracket);
    }
}

/// Draw a lane's name and optional non-default `VoiceSlots` hint (`+12st · 80% · swing 18%`)
/// cleanly inside the gutter column without colliding with M/S, meter, or fold badges (SPOT).
pub(super) fn draw_lane_name_and_voice_hint(
    dl: &mut DisplayList,
    rect: Rect,
    name: &str,
    voice_hint: Option<&str>,
    selected: bool,
    name_color: Color,
    theme: &Theme,
) {
    if rect.w < 12.0 || rect.h < 10.0 {
        return;
    }
    if let Some(hint) = voice_hint.filter(|h| !h.is_empty()) {
        if rect.h >= 30.0 {
            let top_h = (rect.h * 0.54).floor();
            let bot_h = (rect.h - top_h).max(10.0);
            let max_c = (rect.w / theme.char_width(theme.font.small)) as usize;
            dl.text(
                Rect::new(rect.x, rect.y + 1.0, rect.w, top_h),
                trim_label(name, max_c),
                theme.font.small,
                selected,
                name_color,
                TextAlign::Left,
            );
            let hint_font = theme.font.micro;
            let max_h = (rect.w / theme.char_width(hint_font)) as usize;
            dl.text(
                Rect::new(rect.x, rect.y + top_h - 1.0, rect.w, bot_h),
                trim_label(hint, max_h),
                hint_font,
                false,
                theme.badges.conductor,
                TextAlign::Left,
            );
            return;
        }
        // Single-line compact row: fit name + muted voice hint inline if space allows.
        let name_cw = theme.char_width(theme.font.small);
        let hint_font = theme.font.micro;
        let hint_cw = theme.char_width(hint_font);
        let raw_name_w = (name.chars().count() as f32 * name_cw + 4.0).min(rect.w * 0.62);
        let avail_hint_w = rect.w - raw_name_w - 3.0;
        if avail_hint_w >= 34.0 {
            let max_c = (raw_name_w / name_cw).floor().max(2.0) as usize;
            dl.text(
                Rect::new(rect.x, rect.y, raw_name_w, rect.h),
                trim_label(name, max_c),
                theme.font.small,
                selected,
                name_color,
                TextAlign::Left,
            );
            let compact_hint = hint.replace(" · ", "·");
            let max_h = ((avail_hint_w - 4.0) / hint_cw).floor().max(3.0) as usize;
            let trimmed_h = trim_label(&compact_hint, max_h);
            let pw = (trimmed_h.chars().count() as f32 * hint_cw + 5.0).min(avail_hint_w);
            let ph = 13.0_f32.min((rect.h - 4.0).max(10.0));
            let pr = Rect::new(
                rect.x + raw_name_w + 2.0,
                rect.y + (rect.h - ph) * 0.5,
                pw,
                ph,
            );
            let (hint_bg, hint_border, hint_fg) = theme.pill_colors(theme.badges.conductor, false);
            dl.panel(
                pr,
                hint_bg,
                hint_border,
                theme.radii.badge,
                0.8,
                theme.glow.none,
            );
            dl.text(
                pr.inset(2.5, 0.0),
                trimmed_h,
                hint_font,
                false,
                hint_fg,
                TextAlign::Left,
            );
            return;
        }
    }
    let max_c = (rect.w / theme.char_width(theme.font.small)) as usize;
    dl.text(
        rect,
        trim_label(name, max_c),
        theme.font.small,
        selected,
        name_color,
        TextAlign::Left,
    );
}

/// Draw a compact `×N` badge pill on a folded shared-instrument Arrange row.
pub(super) fn draw_folded_badge(
    dl: &mut DisplayList,
    rect: Rect,
    count: usize,
    selected: bool,
    theme: &Theme,
) {
    let accent = if selected {
        theme.accent.focus
    } else {
        theme.text.secondary
    };
    let (bg, border, fg) = theme.pill_colors(accent, selected);
    dl.panel(
        rect,
        bg,
        border,
        theme.radii.badge,
        theme.stroke.hairline,
        theme.glow.none,
    );
    dl.text(
        rect,
        format!("×{count}"),
        theme.font.micro,
        true,
        fg,
        TextAlign::Center,
    );
}

/// Draw a compact calibrated vertical stereo (`L`/`R`) meter inside an Arrange lane gutter.
pub(super) fn draw_lane_meter_pill(
    dl: &mut DisplayList,
    rect: Rect,
    meter_norms: Option<cadence_app::view::StereoMeterNorms>,
    hot: bool,
    clipped: bool,
    muted: bool,
    theme: &Theme,
) {
    if rect.w < 6.0 || rect.h < 10.0 {
        return;
    }
    StereoMeter::from_norms(meter_norms.unwrap_or_default())
        .orientation(MeterOrientation::Vertical)
        .channel_gap(1.0)
        .show_graticules(false)
        .observed(meter_norms.is_some())
        .hot(hot)
        .clipped(clipped)
        .draw(dl, rect, theme);
    if muted {
        dl.rounded(
            rect,
            theme.dimmed(theme.surface.recessed, theme.opacity.muted),
            2.0,
        );
    }
}

#[cfg(test)]
pub(crate) fn draw_arrange(
    dl: &mut DisplayList,
    area: Rect,
    view: &ArrangeDeckView,
    mode: UiModeKind,
    theme: &Theme,
) {
    draw_arrange_with_zoom(dl, area, view, 1.0, mode, theme);
}

#[cfg(test)]
pub fn draw_arrange_with_zoom(
    dl: &mut DisplayList,
    area: Rect,
    view: &ArrangeDeckView,
    v_zoom: f32,
    mode: UiModeKind,
    theme: &Theme,
) {
    draw_arrange_with_zoom_and_scroll(dl, area, view, TileId(1), true, v_zoom, None, mode, theme);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_arrange_with_zoom_and_scroll(
    dl: &mut DisplayList,
    area: Rect,
    view: &ArrangeDeckView,
    tile_id: TileId,
    show_form: bool,
    v_zoom: f32,
    lane_scroll: Option<usize>,
    mode: UiModeKind,
    theme: &Theme,
) {
    let v_zoom = normalize_arrange_v_zoom(v_zoom);
    let clock = if view.solo_audition {
        "solo audition".into()
    } else if let Some((bar_num, beat, step_in_beat)) = view.playhead_clock {
        format!(
            "{} {:03}.{}.{}",
            if view.playing { "▶" } else { "∥" },
            bar_num,
            beat,
            step_in_beat
        )
    } else if let Some(pos) = view.playhead_step {
        let s = pos.floor().max(0.0) as u32;
        if let Some(b) = view
            .bars
            .iter()
            .find(|b| s >= b.start_step && s < b.start_step + b.length_steps)
        {
            let rel = s - b.start_step;
            let sp_beat = u32::from(b.steps_per_beat.max(1));
            format!(
                "{} {:03}.{}.{}",
                if view.playing { "▶" } else { "∥" },
                b.bar_number,
                rel / sp_beat + 1,
                rel % sp_beat + 1
            )
        } else {
            let sp_bar = u32::from(view.default_steps_per_bar.max(1));
            let sp_beat = u32::from(view.default_steps_per_beat.max(1));
            let bar_num = (s / sp_bar) as usize + 1;
            let rel = s % sp_bar;
            format!(
                "{} {:03}.{}.{}",
                if view.playing { "▶" } else { "∥" },
                bar_num,
                rel / sp_beat + 1,
                rel % sp_beat + 1
            )
        }
    } else {
        format!("{} end", if view.playing { "▶" } else { "∥" })
    };
    let badge = if (v_zoom - 1.0).abs() > 0.02 {
        format!(
            "{} · zoom {:.0}% · V {:.0}% · {clock}",
            view.mode.label(),
            view.zoom * 100.0,
            v_zoom * 100.0
        )
    } else {
        format!(
            "{} · zoom {:.0}% · {clock}",
            view.mode.label(),
            view.zoom * 100.0
        )
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: cadence_app::layout::DeckKind::Arrange.label(),
            right_badge: Some(&badge),
            accent: theme.accent.focus,
            focused: view.focused,
            mode,
        },
        theme,
    );
    draw_arrange_header_pills(dl, area, tile_id, show_form, view, &badge, theme);
    if inner.w < 160.0 || inner.h < 48.0 {
        return;
    }
    dl.with_clip(inner, |dl| {
        let gutter_w = if view.mode == ArrangeView::Roll {
            theme.scale_px(56.0)
        } else {
            (inner.w * 0.18)
                .clamp(theme.scale_px(124.0), theme.scale_px(192.0))
                .min(inner.w * 0.34)
        };
        let show_form_rail = show_form && !view.form_cards.is_empty() && inner.h >= 160.0;
        let form_h = if show_form_rail {
            if view.form_return_arcs.is_empty() {
                theme.scale_px(44.0)
            } else {
                theme.scale_px(50.0)
            }
        } else {
            0.0
        };
        let (form_row, rest_after_form) = inner.split_top(form_h);

        let has_sections = !view.sections.is_empty() && rest_after_form.h >= 110.0;
        let any_section_context = view.sections.iter().any(|s| s.context.is_some());
        let sec_h = if !has_sections {
            0.0
        } else if any_section_context && rest_after_form.h >= 120.0 {
            theme.scale_px(22.0)
        } else {
            theme.scale_px(20.0)
        };
        let ruler_h = theme.scale_px(22.0);

        let (sec_row, rest) = rest_after_form.split_top(sec_h);
        let (ruler_row, mut body) = rest.split_top(ruler_h);
        let inline_bar_rect = if view.inline_bar.is_some() && body.h >= theme.scale_px(92.0) {
            let bar_h = ScoreInlineBarGeometry::height(theme);
            let (rest_body, bar_r) = body.split_bottom(bar_h);
            let (rest_body, _) = rest_body.split_bottom(theme.scale_px(2.0));
            body = rest_body;
            Some(bar_r)
        } else {
            None
        };
        let timeline_x = inner.x + gutter_w + 4.0;
        let timeline_w = (inner.right() - timeline_x).max(1.0);
        let geom = TimelineGeom {
            gutter_w,
            timeline_x,
            timeline_w,
            start_step: view.page_start_step as f64,
            span_steps: view.page_steps.max(1) as f64,
        };

        let scroll = match view.mode {
            ArrangeView::Placements => {
                let rows = placement_rows(view);
                Some(compute_placements_scroll(
                    view,
                    &rows,
                    body,
                    v_zoom,
                    lane_scroll,
                ))
            }
            ArrangeView::Overview => Some(compute_overview_scroll(view, body, v_zoom, lane_scroll)),
            ArrangeView::Roll => None,
        };

        // 0. Optional collapsible nonlinear `§ FORM` rail above the unrolled section strip.
        if show_form_rail {
            draw_form_rail(dl, form_row, view, geom, theme);
        }

        // 1. Optional section bands strip.
        if has_sections {
            draw_section_strip(dl, sec_row, inner.right(), view, geom, theme);
        }

        // 2. Bar ruler + active/pending loop bands + pending edit markers + lane scroll badge.
        let show_header_add_lane = view.mode == ArrangeView::Placements
            && !view.lanes.is_empty()
            && scroll.is_some_and(|sw| {
                let shown = sw
                    .total_rows
                    .saturating_sub(sw.first_row)
                    .min(sw.visible_rows);
                let add_btn_h = theme.scale_px(22.0);
                sw.overflows() || body.h - (shown as f32 * sw.row_h) < add_btn_h + 6.0
            });
        draw_bar_ruler(
            dl,
            ruler_row,
            inner,
            view,
            geom,
            scroll,
            show_header_add_lane,
            theme,
        );

        // Co-emit TimelineBody hit BEFORE sub-view items so placements & controls sit on top.
        dl.push_hit_rect(
            Rect::new(geom.timeline_x, body.y, geom.timeline_w, body.h),
            HitTarget::Arrange(ArrangeHit::TimelineBody),
        );

        // 3. Body by mode (each view paints its row backgrounds, then vertical bar/beat/step grid,
        //    then foreground blocks/notes so opaque row fills never cover the time grid).
        if view.lanes.is_empty() {
            placements::draw_empty_arrange_prompt(dl, body, theme);
        } else {
            match view.mode {
                ArrangeView::Placements => {
                    placements::draw_placements_with_zoom_and_scroll(
                        dl,
                        body,
                        view,
                        geom,
                        v_zoom,
                        lane_scroll,
                        theme,
                    );
                }
                ArrangeView::Overview => {
                    if let Some(eval) = &view.evaluated {
                        overview::draw_overview_with_zoom_and_scroll(
                            dl,
                            body,
                            view,
                            eval,
                            geom,
                            v_zoom,
                            lane_scroll,
                            theme,
                        );
                    }
                }
                ArrangeView::Roll => {
                    if let Some(eval) = &view.evaluated {
                        roll::draw_roll(dl, body, view, eval, geom, v_zoom, theme);
                    }
                }
            }

            // 4. Full-height vertical user edit/cue cursor bar across ruler + body (consistent across
            //    Placements, Overview, and Roll; painted before playhead so live playback rides cleanly on top).
            draw_user_cursor_bar(dl, ruler_row, body, view, geom, theme);
        }

        // 5. Vertical dashed live staging boundary beacon when staging is active.
        if view.staging_active {
            if let Some(boundary) = view.staged_boundary_step {
                let bpos = boundary as f64;
                if bpos >= geom.start_step && bpos <= geom.start_step + geom.span_steps {
                    let bx = geom.step_to_x(bpos);
                    dl.rounded_glow(
                        Rect::new(bx - 3.5, ruler_row.y + 1.0, 7.0, 5.0),
                        theme.accent.modulation,
                        2.0,
                        0.35,
                    );
                    draw_dashed_segment(
                        dl,
                        [bx, ruler_row.y + 6.0],
                        [bx, body.bottom()],
                        1.5,
                        theme.dimmed(theme.accent.modulation, theme.opacity.prominent),
                        5.0,
                        4.0,
                        0.0,
                    );
                }
            }
        }

        // 6. Smooth 60/120fps phosphor laser playhead across ruler + body.
        if let Some(pos) = view.playhead_step {
            if pos >= geom.start_step && pos <= geom.start_step + geom.span_steps {
                let px = geom.step_to_x(pos);
                // Glowing cap beacon on ruler.
                dl.rounded_glow(
                    Rect::new(px - 4.0, ruler_row.y + 1.0, 8.0, 6.0),
                    theme.accent.playhead,
                    2.0,
                    theme.glow.playhead,
                );
                // Laser line spanning full height when lanes exist (so empty-state prompt text is never crossed).
                if !view.lanes.is_empty() {
                    dl.rounded_glow(
                        Rect::new(
                            px - 1.0,
                            ruler_row.y + 6.0,
                            2.0,
                            (body.bottom() - ruler_row.y - 6.0).max(0.0),
                        ),
                        theme.accent.playhead,
                        0.0,
                        theme.glow.playhead,
                    );
                }
            }
        }

        // 7. Sleek inline contextual bar (`Placement` | `Section` | `Lane`) anchored at Score bottom.
        if let (Some(bar_r), Some(inline)) = (inline_bar_rect, &view.inline_bar) {
            draw_score_inline_bar(dl, bar_r, inline, theme);
        }
    });
}

/// Full-height vertical user cursor bar spanning the Arrange bar ruler and lane/roll body.
///
/// Uses a bottom-anchored ruler cap so it stays distinct from the top-anchored green playhead
/// beacon even when both sit on the exact same step.
fn draw_user_cursor_bar(
    dl: &mut DisplayList,
    ruler_row: Rect,
    body: Rect,
    view: &ArrangeDeckView,
    geom: TimelineGeom,
    theme: &Theme,
) {
    let cpos = f64::from(view.cursor_step);
    if cpos < geom.start_step || cpos > geom.start_step + geom.span_steps {
        return;
    }
    let cx = geom.step_to_x(cpos);
    let tl_right = geom.timeline_x + geom.timeline_w;
    if cx < geom.timeline_x - 2.0 || cx > tl_right + 2.0 {
        return;
    }

    let line_alpha = if view.focused { 0.88 } else { 0.42 };
    let cap_alpha = if view.focused { 0.95 } else { 0.50 };
    let line_w = if view.focused { 1.5 } else { 1.0 };
    let glow = if view.focused {
        theme.glow.focus_border * 0.72
    } else {
        0.0
    };
    let cursor_col = theme.accent.edit_cursor;

    let clip = Rect::new(
        (geom.timeline_x - 2.0).max(ruler_row.x),
        ruler_row.y,
        (geom.timeline_w + 4.0).min(ruler_row.right() - (geom.timeline_x - 2.0).max(ruler_row.x)),
        (body.bottom() - ruler_row.y).max(0.0),
    );
    dl.with_clip(clip, |dl| {
        // Subtle ruler tick from top to bottom of ruler_row + crisp bottom-anchored cap.
        dl.fill(
            Rect::new(cx - 0.5, ruler_row.y, 1.0, ruler_row.h),
            theme.dimmed(cursor_col, line_alpha * 0.55),
        );
        dl.rounded_glow(
            Rect::new(cx - 3.5, ruler_row.bottom() - 4.5, 7.0, 4.5),
            theme.dimmed(cursor_col, cap_alpha),
            1.5,
            glow,
        );

        // Full-height vertical cursor line through the entire Arrange body.
        dl.rounded_glow(
            Rect::new(
                cx - line_w * 0.5,
                ruler_row.bottom() - 1.0,
                line_w,
                (body.bottom() - ruler_row.bottom() + 1.0).max(0.0),
            ),
            theme.dimmed(cursor_col, line_alpha),
            0.0,
            glow,
        );
    });
}

fn draw_arrange_header_pills(
    dl: &mut DisplayList,
    area: Rect,
    tile_id: TileId,
    show_form: bool,
    view: &ArrangeDeckView,
    right_badge: &str,
    theme: &Theme,
) {
    let hdr = deck_frame_header_rect_scaled(area, theme.ui_scale());
    if hdr.w < theme.scale_px(320.0) || hdr.h < 18.0 {
        return;
    }
    let actions = DeckHeaderGeometry::measure(
        hdr,
        cadence_app::layout::DeckKind::Arrange.label(),
        Some(right_badge),
        dl.tile_zoomed,
        theme,
    )
    .actions;
    let mut x = actions.x;
    let max_x = actions.right();
    let font = theme.font.caption;
    let cw = theme.char_width(font).max(1.0);
    let pill_h = actions.h;
    let py = actions.y;
    let gap = theme.scale_px(5.0).max(4.0);

    let form_lbl = "§ Form";
    let form_w =
        (form_lbl.chars().count() as f32 * cw + theme.scale_px(12.0)).max(theme.scale_px(50.0));
    if x + form_w <= max_x {
        let r = Rect::new(x, py, form_w, pill_h);
        let active = show_form && !view.form_cards.is_empty();
        let (bg, border, fg) = if active {
            let (bg, _, fg) = theme.pill_colors(theme.accent.focus, false);
            (bg, theme.subtle_border(theme.accent.focus), fg)
        } else {
            (
                theme.surface.recessed,
                theme.border.hairline,
                theme.text.secondary,
            )
        };
        dl.panel(
            r,
            bg,
            border,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(r, form_lbl, font, true, fg, TextAlign::Center);
        dl.push_hit_rect(r, HitTarget::Arrange(ArrangeHit::FormToggle(tile_id)));
        x += form_w + gap;
    }

    let add_lbl = "+ §";
    let add_w =
        (add_lbl.chars().count() as f32 * cw + theme.scale_px(10.0)).max(theme.scale_px(30.0));
    if x + add_w <= max_x {
        let r = Rect::new(x, py, add_w, pill_h);
        dl.panel(
            r,
            theme.surface.recessed,
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            r,
            add_lbl,
            font,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(r, HitTarget::Arrange(ArrangeHit::AddSectionButton));
        x += add_w + gap;
    }

    if view.compare_available {
        let cmp_lbl = if view.compare_active {
            "● Compare"
        } else {
            "Compare"
        };
        let cmp_w =
            (cmp_lbl.chars().count() as f32 * cw + theme.scale_px(12.0)).max(theme.scale_px(60.0));
        if x + cmp_w <= max_x {
            let r = Rect::new(x, py, cmp_w, pill_h);
            let (bg, border, fg) = if view.compare_active {
                theme.pill_colors(theme.accent.audition, true)
            } else {
                (
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.text.secondary,
                )
            };
            dl.panel(
                r,
                bg,
                border,
                theme.radii.badge,
                theme.stroke.hairline,
                if view.compare_active {
                    theme.glow.subtle
                } else {
                    theme.glow.none
                },
            );
            dl.text(r, cmp_lbl, font, true, fg, TextAlign::Center);
            dl.push_hit_rect(r, HitTarget::Arrange(ArrangeHit::CompareToggle));
        }
    }
}

/// Metrics for the Score selection bar, shared across all three domains.
/// Text measurement counts glyph cells, including non-ASCII names and symbols.
struct ScoreInlineBarGeometry {
    inner: Rect,
    gap: f32,
    cw: f32,
    pill_pad: f32,
    text_pad: f32,
}

impl ScoreInlineBarGeometry {
    fn height(theme: &Theme) -> f32 {
        theme
            .scale_px(26.0)
            .max(theme.line_height(theme.font.caption) + theme.space.sm)
    }

    fn new(bar: Rect, theme: &Theme) -> Self {
        Self {
            inner: bar.inset(theme.scale_px(5.), theme.scale_px(2.5)),
            gap: theme.space.xs,
            cw: theme.char_width(theme.font.caption),
            pill_pad: theme.space.md,
            text_pad: theme.space.sm,
        }
    }

    fn pill_width(&self, text: &str, min: f32) -> f32 {
        (text.chars().count() as f32 * self.cw + self.pill_pad).max(min)
    }

    fn text_width(&self, text: &str, max: f32) -> f32 {
        (text.chars().count() as f32 * self.cw + self.text_pad).min(max.max(0.))
    }
}

fn draw_score_inline_bar(
    dl: &mut DisplayList,
    bar: Rect,
    inline: &cadence_app::view::ScoreInlineBarView,
    theme: &Theme,
) {
    use cadence_app::layout::ScoreInlineFocus;
    use cadence_app::view::ScoreInlineBarKind;

    if bar.is_empty() {
        return;
    }
    dl.with_clip(bar, |dl| {
        dl.panel(
            bar,
            theme.surface.recessed,
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        let font = theme.font.caption;
        let geometry = ScoreInlineBarGeometry::new(bar,theme);
        let ScoreInlineBarGeometry { cw,inner,gap,.. } = geometry;
        let mut x = inner.x;

        let draw_pill = |dl: &mut DisplayList,
                         x: &mut f32,
                         max_r: f32,
                         label: &str,
                         accent: Option<Color>,
                         active: bool,
                         hit: ArrangeHit| {
            let w = geometry.pill_width(label, theme.scale_px(34.0));
            if *x + w > max_r {
                return;
            }
            let r = Rect::new(*x, inner.y, w, inner.h);
            match accent {
                Some(col) => {
                    let (bg, bdr, fg) = theme.pill_colors(col, active);
                    dl.panel(
                        r,
                        bg,
                        if active { bdr } else { theme.border.hairline },
                        theme.radii.badge,
                        theme.stroke.hairline,
                        if active { theme.glow.subtle } else { theme.glow.none },
                    );
                    dl.text(r, label, font, active, fg, TextAlign::Center);
                }
                None => {
                    dl.panel(
                        r,
                        theme.surface.elevated,
                        theme.border.hairline,
                        theme.radii.badge,
                        theme.stroke.hairline,
                        theme.glow.none,
                    );
                    dl.text(r, label, font, false, theme.text.secondary, TextAlign::Center);
                }
            }
            dl.push_hit_rect(r, HitTarget::Arrange(hit));
            *x += w + gap;
        };

        // Left segmented domain switch (`Placement | Section | Lane`).
        let is_pl = matches!(inline.active_tab, ScoreInlineFocus::Placement(_));
        let is_sec = matches!(inline.active_tab, ScoreInlineFocus::Section(_));
        let is_lane = matches!(
            inline.active_tab,
            ScoreInlineFocus::Lane(_) | ScoreInlineFocus::Auto
        );
        if inline.has_placement {
            draw_pill(
                dl,
                &mut x,
                inner.right(),
                "Placement",
                is_pl.then_some(theme.accent.focus),
                is_pl,
                ArrangeHit::InlineTab(ScoreInlineFocus::Placement(0)),
            );
        }
        if inline.has_section {
            draw_pill(
                dl,
                &mut x,
                inner.right(),
                "Section",
                is_sec.then_some(theme.accent.modulation),
                is_sec,
                ArrangeHit::InlineTab(ScoreInlineFocus::Section(0)),
            );
        }
        if inline.has_lane {
            draw_pill(
                dl,
                &mut x,
                inner.right(),
                "Lane",
                is_lane.then_some(theme.accent.edit),
                is_lane,
                ArrangeHit::InlineTab(ScoreInlineFocus::Lane(0)),
            );
        }

        // Subtle divider after domain tabs.
        if x + theme.scale_px(8.0) < inner.right() {
            dl.fill(
                Rect::new(x + 1.0, inner.y + 2.0, 1.0, (inner.h - 4.0).max(2.0)),
                theme.border.hairline,
            );
            x += theme.scale_px(7.0);
        }

        match &inline.kind {
            ScoreInlineBarKind::Placement {
                placement_id,
                lane_id,
                node_name,
                start_step,
                is_silence,
                start_label,
                length_label,
                phase_label,
                offset_label,
                scope_label,
                can_make_own,
                is_own_override,
                has_exceptions,
                ..
            } => {
                // Right-aligned primary jump button: `Material Rack ↗`
                let mut rx = inner.right();
                {
                    let jump_lbl = "Material Rack ↗";
                    let jw = geometry.pill_width(jump_lbl, theme.scale_px(96.0));
                    if rx - jw >= x + gap {
                        rx -= jw;
                        let jr = Rect::new(rx, inner.y, jw, inner.h);
                        let (bg, bdr, fg) = theme.pill_colors(theme.accent.focus, true);
                        dl.panel(jr, bg, bdr, theme.radii.badge, theme.stroke.hairline, theme.glow.subtle);
                        dl.text(jr, jump_lbl, font, true, fg, TextAlign::Center);
                        dl.push_hit_rect(
                            jr,
                            HitTarget::Arrange(ArrangeHit::InlinePlacementOpenRack {
                                lane_id: *lane_id,
                                placement_id: *placement_id,
                                start_step: *start_step,
                            }),
                        );
                        rx -= gap;
                    }
                }

                let meta = format!("{node_name}  @ {start_label} · {length_label}");
                let meta_w = geometry.text_width(&meta, (rx - x) * 0.48);
                if meta_w >= theme.scale_px(40.0) {
                    dl.text(
                        Rect::new(x, inner.y, meta_w, inner.h),
                        trim_label(&meta, (meta_w / cw).max(4.0) as usize),
                        font,
                        true,
                        theme.text.primary,
                        TextAlign::Left,
                    );
                    x += meta_w + gap;
                }

                if !is_silence {
                    let phase_btn = if offset_label == "0" {
                        format!("Phase: {phase_label}")
                    } else {
                        format!("Phase: {phase_label} {offset_label}")
                    };
                    draw_pill(
                        dl,
                        &mut x,
                        rx,
                        &phase_btn,
                        None,
                        false,
                        ArrangeHit::InlinePlacementPhase {
                            placement_id: *placement_id,
                        },
                    );
                    if *can_make_own || *is_own_override {
                        let own_lbl = if *is_own_override {
                            "‡ This visit"
                        } else {
                            "Make Own"
                        };
                        draw_pill(
                            dl,
                            &mut x,
                            rx,
                            own_lbl,
                            (*is_own_override).then_some(theme.accent.override_bar),
                            *is_own_override,
                            ArrangeHit::InlinePlacementOwn {
                                placement_id: *placement_id,
                            },
                        );
                    } else {
                        let sw = geometry.text_width(scope_label, rx - x);
                        if sw >= theme.scale_px(24.0) {
                            dl.text(
                                Rect::new(x, inner.y, sw, inner.h),
                                *scope_label,
                                font,
                                false,
                                theme.text.muted,
                                TextAlign::Left,
                            );
                            x += sw + gap;
                        }
                    }
                    draw_pill(
                        dl,
                        &mut x,
                        rx,
                        "Replace…",
                        None,
                        false,
                        ArrangeHit::InlinePlacementReplace {
                            placement_id: *placement_id,
                        },
                    );
                    draw_pill(
                        dl,
                        &mut x,
                        rx,
                        if *has_exceptions { "Local *" } else { "Local" },
                        (*has_exceptions).then_some(theme.accent.edit),
                        *has_exceptions,
                        ArrangeHit::InlinePlacementLocal {
                            placement_id: *placement_id,
                        },
                    );
                    draw_pill(
                        dl,
                        &mut x,
                        rx,
                        "Orbit",
                        Some(theme.accent.routing),
                        false,
                        ArrangeHit::InlineOpenOrbit { instance_id: None },
                    );
                }
            }
            ScoreInlineBarKind::Section {
                section_id,
                instance_id,
                name,
                bars_label,
                tempo_label,
                meter_label,
                key_label,
                feel_label,
                pass_count,
                ..
            } => {
                let mut rx = inner.right();
                let edit_lbl = "Edit…";
                let ew = geometry.pill_width(edit_lbl, theme.scale_px(48.0));
                if rx - ew >= x + gap {
                    rx -= ew;
                    let er = Rect::new(rx, inner.y, ew, inner.h);
                    let (bg, bdr, fg) = theme.pill_colors(theme.accent.modulation, false);
                    dl.panel(er, bg, bdr, theme.radii.badge, theme.stroke.hairline, theme.glow.none);
                    dl.text(er, edit_lbl, font, true, fg, TextAlign::Center);
                    dl.push_hit_rect(
                        er,
                        HitTarget::Arrange(ArrangeHit::InlineSectionEdit {
                            section_id: *section_id,
                        }),
                    );
                    rx -= gap;
                }

                let meta = format!(
                    "§ {name}  ·  {bars_label}  ·  {tempo_label}  ·  {meter_label}  ·  {key_label}  ·  {feel_label}  ·  ×{pass_count}"
                );
                let meta_w = geometry.text_width(&meta, (rx - x) * 0.65);
                if meta_w >= theme.scale_px(48.0) {
                    dl.text(
                        Rect::new(x, inner.y, meta_w, inner.h),
                        trim_label(&meta, (meta_w / cw).max(4.0) as usize),
                        font,
                        true,
                        theme.text.primary,
                        TextAlign::Left,
                    );
                    x += meta_w + gap;
                }
                draw_pill(
                    dl,
                    &mut x,
                    rx,
                    "Loop",
                    None,
                    false,
                    ArrangeHit::InlineSectionLoop {
                        section_id: *section_id,
                    },
                );
                draw_pill(
                    dl,
                    &mut x,
                    rx,
                    "+ Pass",
                    None,
                    false,
                    ArrangeHit::InlineSectionDup {
                        section_id: *section_id,
                    },
                );
                draw_pill(
                    dl,
                    &mut x,
                    rx,
                    "Orbit",
                    Some(theme.accent.routing),
                    false,
                    ArrangeHit::InlineOpenOrbit {
                        instance_id: Some(*instance_id),
                    },
                );
            }
            ScoreInlineBarKind::Lane {
                lane_id,
                name,
                rack_name,
                transpose_label,
                dynamics_label,
                feel_label,
                muted,
                solo,
                ..
            } => {
                let mut rx = inner.right();
                let rack_lbl = format!("Sound Rack: {rack_name} ↗");
                let rw = geometry.pill_width(&rack_lbl,theme.scale_px(92.)).min(theme.scale_px(190.));
                if rx - rw >= x + gap {
                    rx -= rw;
                    let rr = Rect::new(rx, inner.y, rw, inner.h);
                    let (bg, bdr, fg) = theme.pill_colors(theme.accent.focus, true);
                    dl.panel(rr, bg, bdr, theme.radii.badge, theme.stroke.hairline, theme.glow.subtle);
                    dl.text(
                        rr.inset(theme.scale_px(4.0), 0.0),
                        trim_label(&rack_lbl, ((rr.w - theme.scale_px(8.0)) / cw).max(6.0) as usize),
                        font,
                        true,
                        fg,
                        TextAlign::Center,
                    );
                    dl.push_hit_rect(
                        rr,
                        HitTarget::Arrange(ArrangeHit::InlineLaneOpenRack { lane_id: *lane_id }),
                    );
                    rx -= gap;
                }
                let swap_lbl = "Swap…";
                let sw = geometry.pill_width(swap_lbl, theme.scale_px(48.0));
                if rx - sw >= x + gap {
                    rx -= sw;
                    let sr = Rect::new(rx, inner.y, sw, inner.h);
                    let (bg, bdr, fg) = theme.pill_colors(theme.accent.focus, false);
                    dl.panel(sr, bg, bdr, theme.radii.badge, theme.stroke.hairline, theme.glow.none);
                    dl.text(sr, swap_lbl, font, true, fg, TextAlign::Center);
                    dl.push_hit_rect(
                        sr,
                        HitTarget::Arrange(ArrangeHit::InlineLaneReplaceRack { lane_id: *lane_id }),
                    );
                    rx -= gap;
                }

                let meta = format!("{name}  ·  Xpose {transpose_label}  ·  Dyn {dynamics_label}  ·  {feel_label}");
                let meta_w = geometry.text_width(&meta, (rx - x) * 0.56);
                if meta_w >= theme.scale_px(48.0) {
                    dl.text(
                        Rect::new(x, inner.y, meta_w, inner.h),
                        trim_label(&meta, (meta_w / cw).max(4.0) as usize),
                        font,
                        true,
                        theme.text.primary,
                        TextAlign::Left,
                    );
                    x += meta_w + gap;
                }
                draw_pill(
                    dl,
                    &mut x,
                    rx,
                    "-1st",
                    None,
                    false,
                    ArrangeHit::InlineLaneTranspose {
                        lane_id: *lane_id,
                        delta: -1,
                    },
                );
                draw_pill(
                    dl,
                    &mut x,
                    rx,
                    "+1st",
                    None,
                    false,
                    ArrangeHit::InlineLaneTranspose {
                        lane_id: *lane_id,
                        delta: 1,
                    },
                );
                draw_pill(
                    dl,
                    &mut x,
                    rx,
                    "M",
                    (*muted).then_some(theme.accent.alert),
                    *muted,
                    ArrangeHit::LaneMute { lane_id: *lane_id },
                );
                draw_pill(
                    dl,
                    &mut x,
                    rx,
                    "S",
                    (*solo).then_some(theme.accent.warning_key),
                    *solo,
                    ArrangeHit::LaneSolo { lane_id: *lane_id },
                );
            }
        }
    });
}

fn draw_form_rail(
    dl: &mut DisplayList,
    area: Rect,
    view: &ArrangeDeckView,
    geom: TimelineGeom,
    theme: &Theme,
) {
    if area.h < 24.0 || view.form_cards.is_empty() {
        return;
    }
    dl.fill(area, theme.surface.recessed);
    dl.fill(
        Rect::new(area.x, area.bottom() - 1.0, area.w, 1.0),
        theme.border.hairline,
    );

    // Left gutter: `§ FORM` heading + compact `+ Section` action pill.
    let gutter = Rect::new(area.x, area.y, geom.gutter_w, area.h - 1.0);
    dl.fill(
        Rect::new(geom.timeline_x - 3.0, area.y, 1.0, area.h - 1.0),
        theme.border.hairline,
    );
    let hdr_h = (gutter.h * 0.46).max(14.0);
    dl.text(
        Rect::new(
            gutter.x + 6.0,
            gutter.y + 2.0,
            (gutter.w - 10.0).max(8.0),
            hdr_h,
        ),
        "§ FORM",
        theme.font.caption,
        true,
        theme.text.muted,
        TextAlign::Left,
    );
    let btn_h = (gutter.h - hdr_h - 6.0).clamp(13.0, 18.0);
    let btn_w = (gutter.w - 14.0).clamp(48.0, theme.scale_px(76.0));
    if btn_h >= 13.0 && gutter.w >= 64.0 {
        let btn = Rect::new(gutter.x + 6.0, gutter.bottom() - btn_h - 3.0, btn_w, btn_h);
        dl.panel(
            btn,
            theme.surface.elevated,
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            btn,
            "+ Section",
            theme.font.micro,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(btn, HitTarget::Arrange(ArrangeHit::AddSectionButton));
    }

    // Right track: quiet return/repeat cubic Bézier arcs above flex-packed nonlinear section cards.
    let track = Rect::new(geom.timeline_x, area.y, geom.timeline_w, area.h - 1.0);
    let has_arcs = !view.form_return_arcs.is_empty();
    let arc_h = if has_arcs {
        theme.scale_px(15.0)
    } else {
        theme.scale_px(4.0)
    };
    let card_y = track.y + arc_h;
    let card_h = (track.bottom() - card_y - 3.0).max(18.0);
    let gap = theme.scale_px(6.0).max(4.0);
    let count = view.form_cards.len();
    let total_gaps = gap * count.saturating_sub(1) as f32;
    let card_w = ((track.w - 4.0 - total_gaps) / count.max(1) as f32)
        .clamp(theme.scale_px(84.0), theme.scale_px(164.0));

    let mut card_rects: Vec<Rect> = Vec::with_capacity(count);
    for idx in 0..count {
        let cx = track.x + 2.0 + idx as f32 * (card_w + gap);
        card_rects.push(Rect::new(cx, card_y, card_w, card_h));
    }

    dl.with_clip(track, |dl| {
        // Return/repeat arcs along the top headroom lane.
        if has_arcs {
            for (arc_i, &(from_idx, to_idx)) in view.form_return_arcs.iter().enumerate() {
                let (Some(from_r), Some(to_r)) = (card_rects.get(from_idx), card_rects.get(to_idx))
                else {
                    continue;
                };
                if from_r.x > track.right() && to_r.x > track.right() {
                    continue;
                }
                let highlighted = view
                    .form_cards
                    .get(from_idx)
                    .is_some_and(|c| c.active || c.under_cursor)
                    || view
                        .form_cards
                        .get(to_idx)
                        .is_some_and(|c| c.active || c.under_cursor);
                let x0 = from_r.center()[0];
                let x1 = to_r.center()[0];
                let y_base = card_y - 1.0;
                let apex_y = (track.y + 4.5 + (arc_i as f32 * 2.5)).min(y_base - 4.0);
                let p0 = [x0, y_base];
                let c1 = [x0, apex_y];
                let c2 = [x1, apex_y];
                let p3 = [x1, y_base];
                let mut pts = Vec::with_capacity(17);
                for s in 0..=16 {
                    let t = s as f32 / 16.0;
                    pts.push(eval_cubic_bezier(p0, c1, c2, p3, t));
                }
                let col = if highlighted {
                    theme.dimmed(theme.accent.warning_key, theme.opacity.solid)
                } else {
                    theme.dimmed(theme.accent.warning_key, theme.opacity.muted)
                };
                draw_dashed_polyline(
                    dl,
                    &pts,
                    if highlighted { 1.4 } else { 1.0 },
                    col,
                    4.0,
                    3.0,
                    if highlighted { 0.16 } else { 0.0 },
                );
                // Small destination dot on the returning section card top edge.
                dl.rounded(Rect::new(x1 - 2.0, y_base - 2.0, 4.0, 4.0), col, 2.0);
            }
        }

        // Section cards.
        let title_font = theme.font.caption;
        let title_cw = theme.char_width(title_font).max(1.0);
        let sub_font = theme.font.micro;
        let sub_cw = theme.char_width(sub_font).max(1.0);

        for (card, &r) in view.form_cards.iter().zip(&card_rects) {
            if r.x >= track.right() {
                break;
            }
            let (fill_top, fill_bot, border, fg) = if card.active {
                let (bg, border, fg) = theme.pill_colors(theme.accent.focus, true);
                (bg, theme.tint_surface(theme.accent.focus, 0.24), border, fg)
            } else if card.under_cursor {
                let (top, bot, _) = theme.card_surface(theme.accent.focus, true, true);
                (
                    top,
                    bot,
                    theme.subtle_border(theme.accent.focus),
                    theme.text.primary,
                )
            } else {
                (
                    theme.surface.elevated,
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.text.secondary,
                )
            };
            dl.quad_full(
                r,
                QuadStyle::gradient(fill_top, fill_bot)
                    .with_radius(theme.radii.badge)
                    .with_border(
                        border,
                        if card.active || card.under_cursor {
                            theme.stroke.focus
                        } else {
                            theme.stroke.hairline
                        },
                    )
                    .with_emissive(if card.active {
                        theme.glow.active
                    } else {
                        theme.glow.none
                    }),
            );
            dl.push_hit_rect(
                r,
                HitTarget::Arrange(ArrangeHit::FormSectionCard {
                    section_id: card.section_id,
                    instance_id: card.first_instance_id,
                }),
            );

            let pad = 6.0;
            let top_h = if r.h >= 26.0 {
                (r.h * 0.54).floor()
            } else {
                r.h
            };
            let mut right_edge = r.right() - pad;

            // Optional `Δ` instance-override indicator pill.
            if card.has_overrides && r.w >= 72.0 {
                let dw = (sub_cw * 1.5 + 8.0).max(15.0);
                let dh = (top_h - 3.0).clamp(11.0, 14.0);
                let dr = Rect::new(right_edge - dw, r.y + (top_h - dh) * 0.5 + 1.0, dw, dh);
                let (dbg, dbdr, dfg) = theme.pill_colors(theme.accent.warning_key, false);
                dl.panel(dr, dbg, dbdr, theme.radii.badge, 0.8, theme.glow.none);
                dl.text(dr, "Δ", sub_font, true, dfg, TextAlign::Center);
                right_edge = dr.x - 3.0;
            }

            // Optional `×N` repeat pass badge.
            if card.pass_count > 1 && r.w >= 64.0 {
                let plbl = format!("×{}", card.pass_count);
                let pw = (plbl.chars().count() as f32 * sub_cw + 8.0).max(20.0);
                let ph = (top_h - 3.0).clamp(11.0, 14.0);
                let pr = Rect::new(right_edge - pw, r.y + (top_h - ph) * 0.5 + 1.0, pw, ph);
                let (pbg, pbdr, pfg) = theme.pill_colors(theme.accent.focus, false);
                dl.panel(pr, pbg, pbdr, theme.radii.badge, 0.8, theme.glow.none);
                dl.text(pr, plbl, sub_font, true, pfg, TextAlign::Center);
                right_edge = pr.x - 4.0;
            }

            // Section title (`§ Name`).
            let title_w = (right_edge - (r.x + pad)).max(12.0);
            let title_str = format!("§ {}", card.name);
            let max_c = (title_w / title_cw).floor().max(2.0) as usize;
            dl.text(
                Rect::new(r.x + pad, r.y + 1.0, title_w, top_h),
                trim_label(&title_str, max_c),
                title_font,
                card.active || card.under_cursor,
                fg,
                TextAlign::Left,
            );

            // Second line: bar length + optional conductor summary (`8b · follows Lift`).
            if r.h >= 26.0 {
                let sub_y = r.y + top_h;
                let sub_h = (r.bottom() - sub_y - 1.0).max(9.0);
                let sub_w = (r.w - pad * 2.0).max(8.0);
                let sub_text = match &card.conductor_summary {
                    Some(summary) => format!("{} · {summary}", card.bars_label),
                    None => card.bars_label.clone(),
                };
                let max_sc = (sub_w / sub_cw).floor().max(2.0) as usize;
                dl.text(
                    Rect::new(r.x + pad, sub_y, sub_w, sub_h),
                    trim_label(&sub_text, max_sc),
                    sub_font,
                    false,
                    theme.text.muted,
                    TextAlign::Left,
                );
            }
        }
    });
}

fn draw_section_strip(
    dl: &mut DisplayList,
    sec_row: Rect,
    inner_right: f32,
    view: &ArrangeDeckView,
    geom: TimelineGeom,
    theme: &Theme,
) {
    dl.fill(
        Rect::new(geom.timeline_x, sec_row.y, geom.timeline_w, sec_row.h - 2.0),
        theme.surface.recessed,
    );
    let sec_clip = Rect::new(geom.timeline_x, sec_row.y, geom.timeline_w, sec_row.h);
    dl.with_clip(sec_clip, |dl| {
        for sec in &view.sections {
            let x0 = geom.step_to_x(f64::from(sec.start_step));
            let x1 = geom.step_to_x(f64::from(sec.start_step + sec.length_steps));
            if x1 <= geom.timeline_x || x0 >= inner_right {
                continue;
            }
            let r = Rect::new(
                x0 + 1.0,
                sec_row.y + 1.0,
                (x1 - x0 - 2.0).max(2.0),
                sec_row.h - 4.0,
            );
            let (fill_top, fill_bot, border, fg, emphasized) = if sec.staged {
                let (bg, border, fg) = theme.pill_colors(theme.accent.modulation, true);
                (
                    bg,
                    theme.tint_surface(theme.accent.modulation, 0.35),
                    border,
                    fg,
                    true,
                )
            } else if sec.queued {
                let (bg, border, fg) = theme.pill_colors(theme.accent.warning_key, true);
                (
                    bg,
                    theme.tint_surface(theme.accent.warning_key, 0.35),
                    border,
                    fg,
                    true,
                )
            } else if sec.active {
                let (bg, border, fg) = theme.pill_colors(theme.accent.focus, true);
                (
                    bg,
                    theme.tint_surface(theme.accent.focus, 0.32),
                    border,
                    fg,
                    true,
                )
            } else if sec.under_cursor {
                // The instance the cursor is in, outlined whole: `r`, `X` and `tl` act on it.
                let (top, bot, _) = theme.card_surface(theme.accent.focus, false, true);
                (
                    top,
                    bot,
                    theme.subtle_border(theme.accent.focus),
                    theme.text.primary,
                    true,
                )
            } else if sec.sibling_pass {
                // Sibling pass of the same `Section` definition as the cursor band: gently illuminated.
                let (top, bot, _) = theme.card_surface(theme.accent.focus, true, false);
                (
                    top,
                    bot,
                    theme.subtle_border(theme.accent.focus),
                    theme.text.primary,
                    false,
                )
            } else {
                let (top, bot, border) = theme.card_surface(theme.border.subtle, false, false);
                (top, bot, border, theme.text.secondary, false)
            };
            if sec.staged {
                dl.quad_full(
                    r,
                    QuadStyle::gradient(fill_top, fill_bot)
                        .with_radius(theme.radii.badge)
                        .with_emissive(theme.glow.focus_border),
                );
                draw_dashed_rect_outline(dl, r, 1.2, border, 5.0, 3.0);
            } else {
                dl.quad_full(
                    r,
                    QuadStyle::gradient(fill_top, fill_bot)
                        .with_radius(theme.radii.badge)
                        .with_border(
                            border,
                            if sec.sibling_pass {
                                theme.stroke.focus
                            } else {
                                theme.stroke.hairline
                            },
                        )
                        .with_emissive(if sec.queued {
                            theme.glow.focus_border
                        } else {
                            theme.glow.none
                        }),
                );
                if sec.sibling_pass && r.w >= 8.0 {
                    dl.fill(
                        Rect::new(r.x + 3.0, r.y + 1.0, (r.w - 6.0).max(0.0), 1.5),
                        theme.accent.focus,
                    );
                }
            }
            if emphasized {
                draw_glass_top_sheen(dl, r, 4.0, theme.glass.highlight);
            }
            dl.push_hit_rect(
                r,
                HitTarget::Arrange(ArrangeHit::SectionBand {
                    instance_id: sec.instance,
                }),
            );
            if let Some(lbl_rect) = geom.visible_label_rect(r, 4.0) {
                let prefix = if sec.staged { "◇ " } else { "" };
                let name_lbl = match sec.key_char {
                    Some(k) if view.jam_active => format!("{prefix}{k} {}", sec.name),
                    _ => format!("{prefix}{}", sec.name),
                };
                let title_font = theme.font.caption;
                let title_cw = theme.char_width(title_font);
                if !sec.conductor_badges.is_empty() {
                    let name_needed = name_lbl.chars().count() as f32 * title_cw + 6.0;
                    let max_name_w = if lbl_rect.w >= name_needed + 44.0 {
                        name_needed
                    } else {
                        lbl_rect.w
                    };
                    let max_name_c = (max_name_w / title_cw).floor().max(1.0) as usize;
                    dl.text(
                        Rect::new(lbl_rect.x, lbl_rect.y, max_name_w, lbl_rect.h),
                        trim_label(&name_lbl, max_name_c),
                        title_font,
                        sec.active || sec.queued || sec.staged,
                        fg,
                        TextAlign::Left,
                    );
                    let mut px = lbl_rect.x + max_name_w + 4.0;
                    if px + 36.0 <= lbl_rect.right() {
                        let pill_font = theme.font.micro;
                        let pill_cw = theme.char_width(pill_font);
                        let pill_h = (lbl_rect.h - 3.0).clamp(11.0, 15.0);
                        let pill_y = lbl_rect.y + (lbl_rect.h - pill_h) * 0.5;
                        let parts = &sec.conductor_badges;
                        for (idx, badge) in parts.iter().enumerate() {
                            let rem_after = parts.len().saturating_sub(idx + 1);
                            let reserve = if rem_after > 0 { 22.0 } else { 0.0 };
                            let avail = lbl_rect.right() - px - reserve;
                            if avail < 28.0 {
                                let rem = parts.len() - idx;
                                let more = format!("+{rem}");
                                let mw = (more.len() as f32 * pill_cw + 8.0)
                                    .min((lbl_rect.right() - px).max(0.0));
                                if mw >= 18.0 {
                                    let mr = Rect::new(px, pill_y, mw, pill_h);
                                    let (mbg, mborder, mfg) =
                                        theme.pill_colors(theme.badges.conductor, false);
                                    dl.panel(
                                        mr,
                                        mbg,
                                        mborder,
                                        theme.radii.badge,
                                        0.8,
                                        theme.glow.none,
                                    );
                                    dl.text(mr, more, pill_font, true, mfg, TextAlign::Center);
                                }
                                break;
                            }
                            let pcol = conductor_badge_color(badge.kind, theme);
                            let (pbg, pborder, pfg) = theme.pill_colors(pcol, false);
                            let max_c = ((avail - 8.0) / pill_cw).floor().max(3.0) as usize;
                            let trimmed = trim_label(&badge.label, max_c);
                            let pw = (trimmed.chars().count() as f32 * pill_cw + 8.0).min(avail);
                            let pr = Rect::new(px, pill_y, pw, pill_h);
                            dl.panel(pr, pbg, pborder, theme.radii.badge, 0.8, theme.glow.none);
                            dl.text(
                                pr.inset(4.0, 0.0),
                                trimmed,
                                pill_font,
                                true,
                                pfg,
                                TextAlign::Left,
                            );
                            px += pw + 4.0;
                        }
                    }
                } else {
                    let max_c = (lbl_rect.w / title_cw) as usize;
                    dl.text(
                        lbl_rect,
                        trim_label(&name_lbl, max_c),
                        title_font,
                        sec.active || sec.queued || sec.staged,
                        fg,
                        TextAlign::Left,
                    );
                }
            }
        }
    });
}

fn conductor_badge_color(
    kind: cadence_app::view::SectionConductorBadgeKind,
    theme: &Theme,
) -> Color {
    use cadence_app::view::SectionConductorBadgeKind;
    match kind {
        SectionConductorBadgeKind::Follows => theme.accent.audition,
        SectionConductorBadgeKind::Tempo => theme.badges.target_song,
        SectionConductorBadgeKind::Feel => theme.accent.routing,
        SectionConductorBadgeKind::Values => theme.accent.modulation,
        SectionConductorBadgeKind::Conductor => theme.badges.conductor,
    }
}

/// Draw vertical bar, beat, and (when zoomed in) 16th-step grid lines across `area`.
/// Called by each Arrange sub-view AFTER its row backgrounds and BEFORE foreground blocks/notes.
pub(super) fn draw_vertical_time_grid(
    dl: &mut DisplayList,
    area: Rect,
    view: &ArrangeDeckView,
    geom: TimelineGeom,
    theme: &Theme,
) {
    let right = geom.timeline_x + geom.timeline_w;
    let px_per_step = geom.timeline_w / (geom.span_steps.max(1.0) as f32);
    for bar in &view.bars {
        let bar_start = f64::from(bar.start_step);
        let bar_px = bar.length_steps as f32 * px_per_step;
        let x = geom.step_to_x(bar_start);
        if x >= geom.timeline_x - 1.0 && x <= right {
            let line_col = if bar.meter_change.is_some() {
                theme.dimmed(theme.accent.routing, theme.opacity.prominent)
            } else {
                theme.dimmed(theme.grid_line(true), theme.opacity.subdued)
            };
            dl.fill(Rect::new(x, area.y, 1.0, area.h), line_col);
        }
        let sp_beat = u32::from(bar.steps_per_beat.max(1));
        if bar_px >= 64.0 {
            let mut beat_off = sp_beat;
            while beat_off < bar.length_steps {
                let bx = geom.step_to_x(f64::from(bar.start_step + beat_off));
                if bx >= geom.timeline_x && bx < right {
                    dl.fill(
                        Rect::new(bx, area.y, 1.0, area.h),
                        theme.dimmed(theme.border.grid_beat, theme.opacity.muted),
                    );
                }
                beat_off += sp_beat;
            }
        }
        if bar_px >= 240.0 {
            for sub in 1..bar.length_steps {
                if sub % sp_beat == 0 {
                    continue;
                }
                let sx = geom.step_to_x(f64::from(bar.start_step + sub));
                if sx >= geom.timeline_x && sx < right {
                    dl.fill(
                        Rect::new(sx, area.y, 1.0, area.h),
                        theme.dimmed(theme.grid_line(false), theme.opacity.ghost),
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_bar_ruler(
    dl: &mut DisplayList,
    ruler_row: Rect,
    inner: Rect,
    view: &ArrangeDeckView,
    geom: TimelineGeom,
    scroll: Option<ArrangeScrollWindow>,
    show_header_add_lane: bool,
    theme: &Theme,
) {
    dl.fill(ruler_row, theme.surface.recessed);
    dl.push_hit_rect(
        Rect::new(geom.timeline_x, ruler_row.y, geom.timeline_w, ruler_row.h),
        HitTarget::Arrange(ArrangeHit::Ruler),
    );
    let badge_text = scroll.and_then(ArrangeScrollWindow::badge_label);
    let badge_font = theme.font.micro;
    let badge_w = badge_text.as_deref().map_or(0.0, |b| {
        (b.chars().count() as f32 * theme.char_width(badge_font) + 10.0)
            .clamp(24.0, (geom.gutter_w * 0.44).max(24.0))
    });
    let add_pill_w = if show_header_add_lane && geom.gutter_w >= 68.0 {
        theme.scale_px(18.0)
    } else {
        0.0
    };
    let right_controls_w = badge_w
        + add_pill_w
        + if badge_w > 0.0 && add_pill_w > 0.0 {
            4.0
        } else {
            0.0
        };
    let gutter_text_w = if right_controls_w > 0.0 {
        (geom.gutter_w - right_controls_w - 12.0).max(16.0)
    } else {
        (geom.gutter_w - 8.0).max(16.0)
    };
    let full_hdr = if view.mode == ArrangeView::Roll {
        "PITCH"
    } else if view.jam_active {
        "LANES · JAM"
    } else {
        "LANES"
    };
    let max_hdr_chars = (gutter_text_w / theme.char_width(theme.font.small)).floor() as usize;
    let hdr_label = if full_hdr.chars().count() <= max_hdr_chars {
        full_hdr.to_string()
    } else if view.mode != ArrangeView::Roll && max_hdr_chars >= 4 {
        "LANE".to_string()
    } else {
        trim_label(full_hdr, max_hdr_chars)
    };
    dl.text(
        Rect::new(inner.x + 6.0, ruler_row.y, gutter_text_w, ruler_row.h),
        hdr_label,
        theme.font.small,
        true,
        theme.text.muted,
        TextAlign::Left,
    );
    let mut right_edge = inner.x + geom.gutter_w - 2.0;
    let pill_h = (ruler_row.h - 6.0).max(12.0);
    let pill_y = ruler_row.y + (ruler_row.h - pill_h) * 0.5;
    if let Some(badge) = badge_text {
        let pill = Rect::new(right_edge - badge_w, pill_y, badge_w, pill_h);
        let accent = if view.focused {
            theme.accent.focus
        } else {
            theme.text.secondary
        };
        let (pbg, pborder, pfg) = theme.pill_colors(accent, false);
        dl.panel(
            pill,
            pbg,
            pborder,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(pill, badge, badge_font, true, pfg, TextAlign::Center);
        right_edge = pill.x - 4.0;
    }
    if add_pill_w > 0.0 {
        let add_pill = Rect::new(right_edge - add_pill_w, pill_y, add_pill_w, pill_h);
        dl.panel(
            add_pill,
            theme.surface.recessed,
            theme.border.hairline,
            theme.radii.badge,
            theme.stroke.hairline,
            theme.glow.none,
        );
        dl.text(
            add_pill,
            "+",
            theme.font.caption,
            true,
            theme.text.secondary,
            TextAlign::Center,
        );
        dl.push_hit_rect(add_pill, HitTarget::Arrange(ArrangeHit::AddLaneButton));
    }

    // Loop bands on ruler.
    if let Some((from, to)) = view.loop_region {
        let x0 = geom.step_to_x(f64::from(from)).max(geom.timeline_x);
        let x1 = geom.step_to_x(f64::from(to)).min(inner.right());
        if x1 > x0 {
            let active = view.playing_loop == Some((from, to));
            let r = Rect::new(x0, ruler_row.y + 1.0, x1 - x0, ruler_row.h - 2.0);
            if active {
                dl.rounded_glow(
                    r,
                    theme.translucent_tint(theme.accent.routing, 1.0),
                    2.0,
                    theme.glow.active,
                );
                dl.fill(Rect::new(r.x, r.y, r.w, 2.0), theme.accent.routing);
            } else {
                dl.hatched_band(
                    r,
                    theme.translucent_tint(theme.accent.routing, 0.68),
                    theme.subtle_border(theme.accent.routing),
                    2.0,
                    8.0,
                    0.0,
                );
            }
        }
    }

    // Bar ticks, numbers, and meter-change badges.
    let px_per_step = geom.timeline_w / (geom.span_steps.max(1.0) as f32);
    let avg_px_per_bar = if view.bars.is_empty() {
        16.0 * px_per_step
    } else {
        geom.timeline_w / view.bars.len() as f32
    };
    let label_stride = if avg_px_per_bar < 26.0 {
        4
    } else if avg_px_per_bar < 44.0 {
        2
    } else {
        1
    };
    let meter_font = theme.font.micro;
    let meter_cw = theme.char_width(meter_font);
    for bar in &view.bars {
        let bar_idx = bar.bar_number.saturating_sub(1);
        let x = geom.step_to_x(f64::from(bar.start_step));
        if x < geom.timeline_x - 1.0 || x > inner.right() {
            continue;
        }
        let bar_px = (bar.length_steps as f32 * px_per_step).max(1.0);
        let has_meter_change = bar.meter_change.is_some();
        dl.fill(
            Rect::new(
                x,
                ruler_row.y,
                if has_meter_change { 1.5 } else { 1.0 },
                ruler_row.h,
            ),
            if has_meter_change {
                theme.accent.routing
            } else {
                theme.border.grid_bar
            },
        );
        if bar_idx % label_stride == 0 || has_meter_change {
            let pending_edit = view.pending_edit_bars.contains(&(bar_idx as u64));
            let text = if pending_edit {
                format!("{:02}✶", bar.bar_number)
            } else {
                format!("{:02}", bar.bar_number)
            };
            let num_w = (text.chars().count() as f32 * theme.char_width(theme.font.small) + 4.0)
                .min((bar_px - 2.0).max(16.0));
            dl.text(
                Rect::new(x + 4.0, ruler_row.y, num_w.max(18.0), ruler_row.h),
                text,
                theme.font.small,
                pending_edit,
                if pending_edit {
                    theme.accent.warning_key
                } else {
                    theme.text.secondary
                },
                TextAlign::Left,
            );
            if let Some(meter_lbl) = &bar.meter_change {
                let pill_w = (meter_lbl.chars().count() as f32 * meter_cw + 8.0).max(24.0);
                let pill_x = x + 4.0 + num_w + 2.0;
                if pill_x + pill_w <= inner.right() && bar_px >= num_w + pill_w + 4.0 {
                    let pill = Rect::new(
                        pill_x,
                        ruler_row.y + 3.0,
                        pill_w,
                        (ruler_row.h - 6.0).max(12.0),
                    );
                    let (mbg, mborder, mfg) = theme.pill_colors(theme.accent.routing, false);
                    dl.panel(
                        pill,
                        mbg,
                        mborder,
                        theme.radii.badge,
                        theme.stroke.hairline,
                        theme.glow.none,
                    );
                    dl.text(pill, meter_lbl, meter_font, true, mfg, TextAlign::Center);
                }
            }
        }
    }
}
