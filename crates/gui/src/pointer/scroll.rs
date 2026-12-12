//! Wheel and trackpad pinch routing (`Wheel`, `Shift+Wheel`, `Cmd/Ctrl+Wheel`, `Alt+Wheel`, `Pinch`)
//! with fractional delta accumulation and a `2.2:1` dominant-axis trackpad deadzone.
use super::*;
use cadence_app::pointer::{HoveredContext, TimeAnchor};

pub(super) fn pan_op(
    hits: &HitMap,
    tile: Option<TileId>,
    deck: DeckKind,
    delta_x: f32,
    delta_y: f32,
) -> ViewportOp {
    if let Some((tile, window)) = tile.and_then(|id| Some((id, hits.graph_window(id)?))) {
        ViewportOp::ScrollGraph {
            tile,
            deck,
            window,
            delta_x,
            delta_y,
        }
    } else {
        ViewportOp::ScrollDeck {
            deck,
            delta_x,
            delta_y,
        }
    }
}

fn horizontal_zoom(
    deck: DeckKind,
    factor: f32,
    context: &HoveredContext,
    frame: &FrameView,
    hits: &HitMap,
) -> ViewportOp {
    let anchor = context.tile.and_then(|tile| {
        let pattern = find_pattern_view_for_tile(frame, Some(tile))?;
        let area = hits
            .find_target(HitTarget::Chrome(ChromeHit::DeckBody { tile, kind: deck }))?
            .bounds;
        let axis = hits
            .entries()
            .iter()
            .find(|entry| {
                matches!(
                    entry.target,
                    HitTarget::Pattern(
                        PatternHit::StepRuler | PatternHit::PianoRollBody | PatternHit::ValueCanvas
                    )
                ) && !area.intersect(entry.bounds).is_empty()
            })?
            .bounds;
        let fraction = (context.cursor_pos[0] - axis.x) / axis.w;
        TimeAnchor::on_page(pattern.page_start, pattern.page_steps, fraction)
    });
    ViewportOp::ZoomDeckHorizontal {
        deck,
        factor,
        anchor,
    }
}

/// Dominant-axis ratio deadzone (`|dx| > 2.2 * |dy|` zeroes `dy` micro-jitter and vice versa)
/// so horizontal trackpad swipes stay locked on rails without accidental vertical bleed.
pub const WHEEL_DOMINANT_AXIS_RATIO: f32 = 2.2;

/// Idle gap after which stale fractional trackpad/wheel remainders reset (`220 ms`).
const WHEEL_ACCUM_RESET_GAP: Duration = Duration::from_millis(220);

#[inline]
pub(super) fn sanitize_wheel_delta(delta: f32) -> f32 {
    if delta.is_finite() {
        delta.clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS)
    } else {
        0.0
    }
}

#[inline]
pub fn apply_dominant_axis_deadzone(dx: f32, dy: f32) -> (f32, f32) {
    if dx.abs() > 0.0 && dy.abs() > 0.0 {
        if dx.abs() > WHEEL_DOMINANT_AXIS_RATIO * dy.abs() {
            return (dx, 0.0);
        }
        if dy.abs() > WHEEL_DOMINANT_AXIS_RATIO * dx.abs() {
            return (0.0, dy);
        }
    }
    (dx, dy)
}

impl PointerController {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_wheel(
        &mut self,
        now: Instant,
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
        mods: PointerMods,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let was_suppressed = frame.interaction.hover_suppressed;
        let wheel_ctx = self.viewport_context([x, y], frame, hits);
        if !was_suppressed {
            app.set_hovered_context(Some(wheel_ctx.clone()));
        }

        let apply_wheel_op =
            |app: &mut App, op: ViewportOp, outcome: &mut Outcome, redraw: &mut bool| {
                if was_suppressed {
                    app.set_hovered_context(Some(wheel_ctx.clone()));
                }
                apply_op(app, op, outcome, redraw);
                if was_suppressed {
                    app.suppress_cross_deck_hover_on_focus();
                }
            };

        // Open Capsule Radials absorb wheel/trackpad scroll 100% as a no-op.
        if matches!(frame.overlay, Some(OverlayView::Radial(_))) {
            self.reset_wheel_accum();
            return self.idle_result(frame, false);
        }

        let raw_dx = sanitize_wheel_delta(delta_x);
        let raw_dy = sanitize_wheel_delta(delta_y);
        if raw_dx.abs() < MOTION_EPSILON && raw_dy.abs() < MOTION_EPSILON {
            return self.idle_result(frame, false);
        }
        self.last_click = None;

        let (dx, dy) = apply_dominant_axis_deadzone(raw_dx, raw_dy);

        let overlay_open = frame.overlay.is_some() || frame.interaction.blocking_overlay;
        let deck = resolve_deck_at(x, y, frame, hits);
        let mut outcome = Outcome::default();
        let mut redraw = false;

        if mods.ctrl || mods.meta {
            if overlay_open {
                return self.idle_result(frame, false);
            }
            let steps = if dy.abs() >= dx.abs() { dy } else { dx };
            let factor = WHEEL_ZOOM_BASE_FACTOR.powf(steps);
            apply_wheel_op(
                app,
                horizontal_zoom(deck, factor, &wheel_ctx, frame, hits),
                &mut outcome,
                &mut redraw,
            );
            return PointerResult {
                outcome,
                redraw,
                cursor: self.current_cursor(frame),
                radial: None,
                hovered: self.hovered.map(|h| h.target),
            };
        }

        if mods.alt {
            if overlay_open {
                return self.idle_result(frame, false);
            }
            let steps = if dy.abs() >= dx.abs() { dy } else { dx };
            let factor = WHEEL_ZOOM_BASE_FACTOR.powf(steps);
            apply_wheel_op(
                app,
                ViewportOp::ZoomDeckVertical { deck, factor },
                &mut outcome,
                &mut redraw,
            );
            return PointerResult {
                outcome,
                redraw,
                cursor: self.current_cursor(frame),
                radial: None,
                hovered: self.hovered.map(|h| h.target),
            };
        }

        if self
            .last_wheel_at
            .is_some_and(|prev| now.saturating_duration_since(prev) > WHEEL_ACCUM_RESET_GAP)
        {
            self.wheel_accum = [0.0, 0.0];
        }
        self.last_wheel_at = Some(now);

        let (pan_x, pan_y) = if mods.shift {
            // `Shift+Wheel` remaps primary 1D wheel scroll into horizontal scroll across both
            // raw `dy` mice (Linux/Windows) and OS-swapped `dx` devices (macOS).
            let raw = if dx.abs() >= dy.abs() { dx } else { dy };
            (-raw, 0.0)
        } else {
            (-dx, -dy)
        };

        // Sample waveform pans continuously in frames even on sub-line trackpad deltas.
        if !overlay_open && deck == DeckKind::Sample {
            self.wheel_accum = [0.0, 0.0];
            apply_wheel_op(
                app,
                ViewportOp::ScrollDeck {
                    deck,
                    delta_x: pan_x,
                    delta_y: pan_y,
                },
                &mut outcome,
                &mut redraw,
            );
            return PointerResult {
                outcome,
                redraw,
                cursor: self.current_cursor(frame),
                radial: None,
                hovered: self.hovered.map(|h| h.target),
            };
        }

        // Instantaneous axis reversal clears opposing fractional remainder so direction flips feel crisp.
        if pan_x * self.wheel_accum[0] < 0.0 {
            self.wheel_accum[0] = 0.0;
        }
        if pan_y * self.wheel_accum[1] < 0.0 {
            self.wheel_accum[1] = 0.0;
        }

        self.wheel_accum[0] += pan_x;
        self.wheel_accum[1] += pan_y;
        let sx = self.wheel_accum[0].trunc();
        let sy = self.wheel_accum[1].trunc();
        self.wheel_accum[0] -= sx;
        self.wheel_accum[1] -= sy;

        if sx.abs() >= 1.0 || sy.abs() >= 1.0 {
            apply_wheel_op(
                app,
                pan_op(hits, wheel_ctx.tile.filter(|_| !overlay_open), deck, sx, sy),
                &mut outcome,
                &mut redraw,
            );
        }

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    fn viewport_context(
        &self,
        [x, y]: [f32; 2],
        frame: &FrameView,
        hits: &HitMap,
    ) -> cadence_app::pointer::HoveredContext {
        let hover = hits.hit_test(x, y).copied().or(self.hovered);
        build_hovered_context([x, y], hover, frame, hits)
    }

    pub(super) fn handle_pinch(
        &mut self,
        pos: [f32; 2],
        delta: f32,
        mods: PointerMods,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        if frame.overlay.is_some() {
            return self.idle_result(frame, false);
        }
        let factor = (1.0 + delta).clamp(PINCH_MIN_FACTOR, PINCH_MAX_FACTOR);
        if (factor - 1.0).abs() < MOTION_EPSILON {
            return self.idle_result(frame, false);
        }
        self.last_click = None;
        let context = self.viewport_context(pos, frame, hits);
        let deck = resolve_deck_at(pos[0], pos[1], frame, hits);
        let mut outcome = Outcome::default();
        let mut redraw = false;
        let op = if mods.alt {
            ViewportOp::ZoomDeckVertical { deck, factor }
        } else {
            horizontal_zoom(deck, factor, &context, frame, hits)
        };
        app.set_hovered_context(Some(context));
        apply_op(app, op, &mut outcome, &mut redraw);
        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }
}
