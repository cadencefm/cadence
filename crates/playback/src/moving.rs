//! A value that moves over the steps of a score.

use cadence_dsp::finite::sanitize_unit;
use cadence_music::curve::ValueMode;
use cadence_sound::control::ramp_normalized;
use cadence_sound::instrument::FrameValue;

/// A kind of value a parameter takes while a score plays.
pub trait Ramp: Copy + Default {
    /// The value as a score may hold it: one that is not a number reads as the least.
    fn kept(self) -> Self;

    /// The value `frac` of the way from this one to `next`.
    fn ramp(self, next: Self, frac: f32) -> Self;
}

/// The position of a control, from 0 to 1.
impl Ramp for f32 {
    fn kept(self) -> Self {
        sanitize_unit(self)
    }

    fn ramp(self, next: Self, frac: f32) -> Self {
        ramp_normalized(self, next, frac)
    }
}

/// What a sampler marker follows. A pinned frame and the written window change at a
/// step; only a position glides.
impl Ramp for FrameValue {
    fn kept(self) -> Self {
        match self {
            Self::Normalized(position) => Self::Normalized(sanitize_unit(position)),
            Self::Written | Self::Native(_) => self,
        }
    }

    fn ramp(self, next: Self, frac: f32) -> Self {
        self.interpolate(next, frac)
    }
}

/// A value at each step of a score: held through the step, or ramped toward the value
/// at the next. Read past its last step it begins again, the last step ramping toward
/// the first.
#[derive(Clone, Debug, PartialEq)]
pub struct Moving<T = f32> {
    mode: ValueMode,
    /// One for each step, and at least one.
    values: Vec<T>,
}

impl<T: Ramp> Moving<T> {
    /// These values, one a step. Nothing moves over no steps.
    pub fn new(mode: ValueMode, values: impl IntoIterator<Item = T>) -> Option<Self> {
        let values: Vec<T> = values.into_iter().map(Ramp::kept).collect();
        (!values.is_empty()).then_some(Self { mode, values })
    }

    pub const fn mode(&self) -> ValueMode {
        self.mode
    }

    /// How many steps it is written over.
    pub fn steps(&self) -> usize {
        self.values.len()
    }

    pub fn values(&self) -> &[T] {
        &self.values
    }

    /// The value at a position in steps from the first, which may fall within a step.
    /// A position that is not a number reads as the first step.
    pub fn at(&self, position: f64) -> T {
        let Some(&first) = self.values.first() else {
            return T::default();
        };
        let steps = self.values.len();
        if !position.is_finite() || steps == 1 {
            return first;
        }
        let within = position.rem_euclid(steps as f64);
        let step = (within.floor() as usize) % steps;
        let held = self.values.get(step).copied().unwrap_or(first);
        if self.mode == ValueMode::Hold {
            return held;
        }
        let frac = ((within - within.floor()) as f32).clamp(0.0, 1.0);
        let next = self
            .values
            .get((step + 1) % steps)
            .copied()
            .unwrap_or(first);
        held.ramp(next, frac)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_held_through_its_step_or_ramped_toward_the_next() {
        let held = Moving::new(ValueMode::Hold, [0.0, 1.0, 0.5]).unwrap();
        assert_eq!((held.at(0.0), held.at(0.9), held.at(1.0)), (0.0, 0.0, 1.0));
        let ramped = Moving::new(ValueMode::Ramp, [0.0, 1.0, 0.5]).unwrap();
        assert_eq!(
            (ramped.at(0.5), ramped.at(1.0), ramped.at(1.5)),
            (0.5, 1.0, 0.75)
        );
        // The last step ramps toward the first, and a position past the end begins again.
        assert_eq!(ramped.at(2.5), 0.25);
        assert_eq!(ramped.at(3.5), ramped.at(0.5));
        assert_eq!(ramped.at(-0.5), ramped.at(2.5));
        assert_eq!(ramped.at(f64::NAN), 0.0);
        assert_eq!((ramped.steps(), ramped.mode()), (3, ValueMode::Ramp));
    }

    #[test]
    fn a_score_holds_only_values_a_control_can_take() {
        assert_eq!(Moving::<f32>::new(ValueMode::Hold, []), None);
        let kept = Moving::new(ValueMode::Hold, [f32::NAN, -1.0, 2.0, 0.25]).unwrap();
        assert_eq!(kept.values(), [0.0, 0.0, 1.0, 0.25]);
        let one = Moving::new(ValueMode::Ramp, [0.4]).unwrap();
        assert_eq!(one.at(0.5), 0.4);
    }

    #[test]
    fn a_sampler_marker_glides_only_between_positions() {
        let position = FrameValue::Normalized;
        let frames = [
            position(0.0),
            position(1.0),
            FrameValue::Native(480),
            position(2.0),
        ];
        let moving = Moving::new(ValueMode::Ramp, frames).unwrap();
        assert_eq!(moving.at(0.5), position(0.5));
        assert_eq!(moving.at(1.5), position(1.0));
        assert_eq!(moving.at(2.5), FrameValue::Native(480));
        assert_eq!(moving.values()[3], position(1.0));
    }
}
