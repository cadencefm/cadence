//! Wheel and trackpad pinch routing (`Wheel`, `Shift+Wheel`, `Cmd/Ctrl+Wheel`, `Alt+Wheel`, `Pinch`)
//! with fractional delta accumulation and a `2.2:1` dominant-axis trackpad deadzone.
use super::*;
use cadence_app::pointer::TimeAnchor;

/// Resolve the event coordinates independently of keyboard focus or cached hover.
pub(super) fn target_at(pos: [f32; 2], frame: &FrameView, hits: &HitMap) -> Option<ViewportTarget> {
    let hit = hits.hit_test(pos[0], pos[1]).copied()?;
    let context = build_hovered_context(pos, Some(hit), frame, hits);
    ViewportTarget::at(&context)
}

pub(super) fn pan_op(
    hits: &HitMap,
    target: ViewportTarget,
    delta_x: f32,
    delta_y: f32,
) -> ViewportOp {
    if let Some(window) = target.tile_id().and_then(|id| hits.graph_window(id)) {
        ViewportOp::ScrollGraph {
            target,
            window,
            delta_x,
            delta_y,
        }
    } else {
        ViewportOp::ScrollDeck {
            target,
            delta_x,
            delta_y,
        }
    }
}

fn horizontal_zoom(
    target: ViewportTarget,
    factor: f32,
    x: f32,
    frame: &FrameView,
    hits: &HitMap,
) -> ViewportOp {
    let anchor = target.tile_id().and_then(|tile| {
        let pattern = find_pattern_view_for_tile(frame, Some(tile))?;
        let deck = target.deck();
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
        let fraction = (x - axis.x) / axis.w;
        TimeAnchor::on_page(pattern.page_start, pattern.page_steps, fraction)
    });
    ViewportOp::ZoomDeckHorizontal {
        target,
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

#[derive(Debug, PartialEq, Eq)]
enum Recipient {
    Lens(ViewportTarget),
    Overlay(OverlayStamp),
}

/// Only a continuous gesture on the same viewport owns the fractional remainder.
#[derive(Debug)]
pub(super) struct WheelCarry {
    recipient: Recipient,
    at: Instant,
    remainder: [f32; 2],
}

impl WheelCarry {
    fn accumulate(
        slot: &mut Option<Self>,
        now: Instant,
        recipient: Recipient,
        pan: [f32; 2],
        hits: &HitMap,
    ) -> Option<PointerOp> {
        if slot.as_ref().is_some_and(|previous| {
            previous.recipient != recipient
                || now.saturating_duration_since(previous.at) > WHEEL_ACCUM_RESET_GAP
        }) {
            *slot = None;
        }
        let carry = slot.get_or_insert(Self {
            recipient,
            at: now,
            remainder: [0.0; 2],
        });
        carry.at = now;
        for (amount, remainder) in pan.into_iter().zip(&mut carry.remainder) {
            if amount * *remainder < 0.0 {
                *remainder = 0.0;
            }
            *remainder += amount;
        }
        let [delta_x, delta_y] = carry.remainder.map(f32::trunc);
        carry.remainder = carry.remainder.map(f32::fract);
        if delta_x == 0.0 && delta_y == 0.0 {
            return None;
        }
        Some(match &carry.recipient {
            Recipient::Lens(target) => pan_op(hits, *target, delta_x, delta_y).into(),
            Recipient::Overlay(stamp) => {
                let delta = if delta_y != 0.0 { delta_y } else { delta_x };
                stamp
                    .respond(cadence_app::pointer::SheetOp::Scroll(delta as isize))
                    .into()
            }
        })
    }
}

pub(super) struct WheelInput {
    pub(super) now: Instant,
    pub(super) pos: [f32; 2],
    pub(super) delta: [f32; 2],
    pub(super) mods: PointerMods,
}

impl PointerController {
    fn apply_viewport(
        &self,
        op: impl Into<cadence_app::Command>,
        app: &mut App,
        frame: &FrameView,
    ) -> PointerResult {
        let mut result = self.idle_result(frame, false);
        apply_op(app, op, &mut result.outcome, &mut result.redraw);
        result
    }

    pub(super) fn handle_wheel(
        &mut self,
        input: WheelInput,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let WheelInput {
            now,
            pos,
            delta,
            mods,
        } = input;
        let overlay = frame.overlay.is_some() || frame.interaction.blocking_overlay;
        let zoom = mods.ctrl || mods.meta || mods.alt;
        if matches!(frame.overlay, Some(OverlayView::Radial(_))) || (overlay && zoom) {
            self.reset_wheel_accum();
            return self.idle_result(frame, false);
        }

        let [dx, dy] = delta.map(sanitize_wheel_delta);
        if dx.abs() < MOTION_EPSILON && dy.abs() < MOTION_EPSILON {
            return self.idle_result(frame, false);
        }
        self.last_click = None;
        let (dx, dy) = apply_dominant_axis_deadzone(dx, dy);
        let pan = if mods.shift {
            // Shift maps either a vertical wheel or OS-swapped horizontal motion to time.
            let primary = if dx.abs() >= dy.abs() { dx } else { dy };
            [-primary, 0.0]
        } else {
            [-dx, -dy]
        };

        let recipient = if overlay {
            let Some(stamp) = frame.overlay_stamp.clone() else {
                self.reset_wheel_accum();
                return self.idle_result(frame, false);
            };
            Recipient::Overlay(stamp)
        } else {
            let Some(target) = target_at(pos, frame, hits) else {
                self.reset_wheel_accum();
                return self.idle_result(frame, false);
            };
            if zoom {
                self.reset_wheel_accum();
                let steps = if dy.abs() >= dx.abs() { dy } else { dx };
                let factor = WHEEL_ZOOM_BASE_FACTOR.powf(steps);
                let op = if mods.ctrl || mods.meta {
                    horizontal_zoom(target, factor, pos[0], frame, hits)
                } else {
                    ViewportOp::ZoomDeckVertical { target, factor }
                };
                return self.apply_viewport(op, app, frame);
            }
            if target.deck() == DeckKind::Sample {
                // The waveform is continuous, including sub-line trackpad deltas.
                self.reset_wheel_accum();
                return self.apply_viewport(pan_op(hits, target, pan[0], pan[1]), app, frame);
            }
            Recipient::Lens(target)
        };
        match WheelCarry::accumulate(&mut self.wheel_accum, now, recipient, pan, hits) {
            Some(op) => self.apply_viewport(op, app, frame),
            None => self.idle_result(frame, false),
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
        self.reset_wheel_accum();
        if frame.overlay.is_some() || frame.interaction.blocking_overlay {
            return self.idle_result(frame, false);
        }
        let factor = (1.0 + delta).clamp(PINCH_MIN_FACTOR, PINCH_MAX_FACTOR);
        if (factor - 1.0).abs() < MOTION_EPSILON {
            return self.idle_result(frame, false);
        }
        let Some(target) = target_at(pos, frame, hits) else {
            return self.idle_result(frame, false);
        };
        self.last_click = None;
        let op = if mods.alt {
            ViewportOp::ZoomDeckVertical { target, factor }
        } else {
            horizontal_zoom(target, factor, pos[0], frame, hits)
        };
        self.apply_viewport(op, app, frame)
    }
}
