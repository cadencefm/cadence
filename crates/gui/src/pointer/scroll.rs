//! Wheel and trackpad pinch routing (`Wheel`, `Shift+Wheel`, `Cmd/Ctrl+Wheel`, `Alt+Wheel`, `Pinch`).
use super::*;

#[inline]
pub(super) fn sanitize_wheel_delta(delta: f32) -> f32 {
    if delta.is_finite() {
        delta.clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS)
    } else {
        0.0
    }
}

impl PointerController {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_wheel(
        &mut self,
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
        mods: PointerMods,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let dx = sanitize_wheel_delta(delta_x);
        let dy = sanitize_wheel_delta(delta_y);
        if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
            return self.idle_result(frame, false);
        }

        let overlay_open = frame.overlay.is_some();
        let deck = resolve_deck_at(x, y, frame, hits);
        let mut outcome = Outcome::default();
        let mut redraw = false;

        let op = if mods.ctrl || mods.meta {
            if overlay_open {
                return self.idle_result(frame, false);
            }
            let steps = if dy.abs() >= dx.abs() { dy } else { dx };
            let factor = WHEEL_ZOOM_BASE_FACTOR.powf(steps);
            PointerOp::ZoomDeckHorizontal { deck, factor }
        } else if mods.alt {
            if overlay_open {
                return self.idle_result(frame, false);
            }
            let steps = if dy.abs() >= dx.abs() { dy } else { dx };
            let factor = WHEEL_ZOOM_BASE_FACTOR.powf(steps);
            PointerOp::ZoomDeckVertical { deck, factor }
        } else if mods.shift {
            // `Shift+Wheel` remaps primary 1D wheel scroll into horizontal scroll across both
            // raw `dy` mice (Linux/Windows) and OS-swapped `dx` devices (macOS).
            let raw = if dx.abs() >= dy.abs() { dx } else { dy };
            let horiz = -raw;
            let over_rack_param_pills = hits
                .hit_test(x, y)
                .is_some_and(|e| matches!(e.target, HitTarget::Rack(RackHit::ControlRow(_))));
            if over_rack_param_pills {
                PointerOp::ScrollDeck {
                    deck,
                    delta_x: 0.0,
                    delta_y: horiz,
                }
            } else {
                PointerOp::ScrollDeck {
                    deck,
                    delta_x: horiz,
                    delta_y: 0.0,
                }
            }
        } else {
            PointerOp::ScrollDeck {
                deck,
                delta_x: -dx,
                delta_y: -dy,
            }
        };

        apply_op(app, op, &mut outcome, &mut redraw);
        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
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
        if (factor - 1.0).abs() < 1e-4 {
            return self.idle_result(frame, false);
        }
        let deck = resolve_deck_at(pos[0], pos[1], frame, hits);
        let mut outcome = Outcome::default();
        let mut redraw = false;
        let op = if mods.alt {
            PointerOp::ZoomDeckVertical { deck, factor }
        } else {
            PointerOp::ZoomDeckHorizontal { deck, factor }
        };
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
