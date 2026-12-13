//! Multi-selection bounds and drag projections.
use super::*;
fn union_rect_opt(acc: Option<Rect>, r: Rect) -> Option<Rect> {
    if r.is_empty() {
        return acc;
    }
    match acc {
        None => Some(r),
        Some(a) => {
            let x0 = a.x.min(r.x);
            let y0 = a.y.min(r.y);
            let x1 = a.right().max(r.right());
            let y1 = a.bottom().max(r.bottom());
            Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
        }
    }
}

pub(super) fn promote_marquee_drag(
    target: HitTarget,
    bounds: Rect,
    origin: [f32; 2],
    current: [f32; 2],
    frame: &FrameView,
    hits: &HitMap,
) -> Option<ActiveDrag> {
    match target {
        HitTarget::Pattern(_) => {
            let tile = resolve_tile_at(origin[0], origin[1], target, frame, hits);
            let pat = find_pattern_view_for_tile(frame, tile)?;
            let (kind, canvas_bounds) = match &pat.content {
                PatternContentView::Notes { .. } => {
                    let b = pattern_canvas_at(hits, origin, PatternHit::PianoRollBody)
                        .unwrap_or(bounds);
                    (MarqueeKind::PatternNotes(tile), b)
                }
                PatternContentView::Rhythm { .. } => {
                    let HitTarget::Pattern(PatternHit::RhythmPad { step }) = target else {
                        return None;
                    };
                    // Each pad spans exactly one step of its tile's strip, even
                    // where the painted mark is wider than its hit rectangle.
                    let relative = step.checked_sub(pat.page_start)?;
                    let strip = Rect::new(
                        bounds.x - relative as f32 * bounds.w,
                        bounds.y,
                        pat.page_steps as f32 * bounds.w,
                        bounds.h,
                    );
                    (
                        MarqueeKind::PatternSteps {
                            tile,
                            origin_step: step,
                        },
                        strip,
                    )
                }
                PatternContentView::Values { .. } => {
                    let (origin_step, canvas) = match target {
                        HitTarget::Pattern(PatternHit::ValuePoint { index }) => (
                            index,
                            pattern_canvas_at(hits, bounds.center(), PatternHit::ValueCanvas)?,
                        ),
                        _ => (pattern_step_at_x(bounds, origin[0], pat), bounds),
                    };
                    (MarqueeKind::PatternSteps { tile, origin_step }, canvas)
                }
                PatternContentView::Empty => return None,
            };
            Some(ActiveDrag::MarqueeSelect {
                kind,
                canvas_bounds,
                origin,
                current,
                last_box: None,
            })
        }
        HitTarget::Arrange(_) => {
            let tile = resolve_tile_at(origin[0], origin[1], target, frame, hits)?;
            let b = score_bounds(hits, tile, ArrangeHit::TimelineBody)?;
            Some(ActiveDrag::MarqueeSelect {
                kind: MarqueeKind::Arrange(tile),
                canvas_bounds: b,
                origin,
                current,
                last_box: None,
            })
        }
        HitTarget::Take(_) => {
            let mut union = None;
            for entry in hits.entries() {
                if matches!(entry.target, HitTarget::Take(TakeHit::BarCard(_))) {
                    union = union_rect_opt(union, entry.bounds);
                }
            }
            Some(ActiveDrag::MarqueeSelect {
                kind: MarqueeKind::Take,
                canvas_bounds: union.unwrap_or(bounds).expand(6.0),
                origin,
                current,
                last_box: None,
            })
        }
        _ => None,
    }
}

pub(super) fn resolve_arrange_row_at_y(
    y: f32,
    tile: TileId,
    frame: &FrameView,
    hits: &HitMap,
) -> Option<usize> {
    let arr = find_arrange_view_for_tile(frame, Some(tile))?;
    let closest = tile_hits(hits, tile, DeckKind::Arrange)
        .filter_map(|entry| {
            let HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) = entry.target else {
                return None;
            };
            let bounds = entry.bounds;
            let distance = (bounds.y - y).max(y - bounds.bottom()).max(0.0);
            Some((lane_id, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    arr.lanes.iter().position(|lane| lane.id == closest.0)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn step_marquee_drag(
    kind: MarqueeKind,
    canvas_bounds: Rect,
    origin: [f32; 2],
    pos: [f32; 2],
    last_box: &mut Option<(usize, usize, usize, usize)>,
    app: &mut App,
    frame: &FrameView,
    hits: &HitMap,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    let min_x = origin[0].min(pos[0]);
    let max_x = origin[0].max(pos[0]);
    let min_y = origin[1].min(pos[1]);
    let max_y = origin[1].max(pos[1]);
    let box_rect = Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(1.0),
        (max_y - min_y).max(1.0),
    );

    match kind {
        MarqueeKind::PatternNotes(tile) => {
            let Some(pat) = find_pattern_view_for_tile(frame, tile) else {
                return;
            };
            let s0 = pattern_step_at_x(canvas_bounds, min_x, pat);
            let s1 = pattern_step_at_x(canvas_bounds, max_x, pat);
            let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
            let m_top =
                pattern_midi_at_y(canvas_bounds, min_y, pat, v_zoom, pitch_scroll).unwrap_or(127);
            let m_bot =
                pattern_midi_at_y(canvas_bounds, max_y, pat, v_zoom, pitch_scroll).unwrap_or(0);
            let m0 = m_top.min(m_bot);
            let m1 = m_top.max(m_bot);
            let key = (s0.min(s1), s0.max(s1), usize::from(m0), usize::from(m1));
            if *last_box != Some(key) {
                *last_box = Some(key);
                record_outcome(
                    app.pointer_material(MaterialOp::MarqueeSelectPatternNotes {
                        start_step: key.0,
                        end_step: key.1,
                        min_midi: m0,
                        max_midi: m1,
                    }),
                    outcome,
                    redraw,
                );
            }
        }
        MarqueeKind::PatternSteps { tile, origin_step } => {
            let Some(pat) = find_pattern_view_for_tile(frame, tile) else {
                return;
            };
            let end_step = match hits.hit_test(pos[0], pos[1]).map(|hit| hit.target) {
                Some(
                    target @ HitTarget::Pattern(
                        PatternHit::ValuePoint { index } | PatternHit::RhythmPad { step: index },
                    ),
                ) if resolve_tile_at(pos[0], pos[1], target, frame, hits) == tile => index,
                _ => pattern_step_at_x(canvas_bounds, pos[0], pat),
            };
            let key = (origin_step.min(end_step), origin_step.max(end_step), 0, 0);
            if *last_box != Some(key) {
                *last_box = Some(key);
                record_outcome(
                    app.pointer_material(MaterialOp::MarqueeSelectPatternSteps {
                        start_step: key.0,
                        end_step: key.1,
                    }),
                    outcome,
                    redraw,
                );
            }
        }
        MarqueeKind::Arrange(tile) => {
            let Some(arr) = find_arrange_view_for_tile(frame, Some(tile)) else {
                return;
            };
            let s0 = arrange_step_at_x(canvas_bounds, min_x, arr);
            let s1 = arrange_step_at_x(canvas_bounds, max_x, arr);
            let Some(r0) = resolve_arrange_row_at_y(min_y, tile, frame, hits) else {
                return;
            };
            let r1 = resolve_arrange_row_at_y(max_y, tile, frame, hits).unwrap_or(r0);
            let key = (
                r0.min(r1),
                r0.max(r1),
                s0.min(s1) as usize,
                s0.max(s1) as usize,
            );
            if *last_box != Some(key) {
                *last_box = Some(key);
                record_outcome(
                    app.pointer_score(ScoreOp::MarqueeSelectArrange {
                        start_row: key.0,
                        end_row: key.1,
                        start_step: s0.min(s1),
                        end_step: s0.max(s1),
                    }),
                    outcome,
                    redraw,
                );
            }
        }
        MarqueeKind::Take => {
            let mut min_bar = usize::MAX;
            let mut max_bar = 0usize;
            for entry in hits.entries() {
                if let HitTarget::Take(TakeHit::BarCard(idx)) = entry.target {
                    if !entry.bounds.intersect(box_rect).is_empty() {
                        min_bar = min_bar.min(idx);
                        max_bar = max_bar.max(idx);
                    }
                }
            }
            if min_bar <= max_bar {
                let key = (min_bar, max_bar, 0, 0);
                if *last_box != Some(key) {
                    *last_box = Some(key);
                    record_outcome(
                        app.pointer_performance(PerformanceOp::MarqueeSelectTakeBars {
                            start_bar: min_bar,
                            end_bar: max_bar,
                        }),
                        outcome,
                        redraw,
                    );
                }
            }
        }
    }
}
