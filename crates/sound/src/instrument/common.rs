//! What an instrument does to every voice it sounds.

use super::RackParam;
use cadence_notation::spec::Refusal;

/// What an instrument does to every voice it sounds, on top of what the voice's zone
/// does: a level and a place in the stereo field, a tuning, and a low-pass filter. Each
/// is a value its parameter accepts.
///
/// It is small and copied freely: an instrument holds one, and so does a voice, which
/// keeps what its note was struck with while the instrument's own moves on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Common {
    gain_db: f32,
    pan: f32,
    tune_semitones: f32,
    cutoff_hz: f32,
    resonance: f32,
}

impl Default for Common {
    /// Each parameter where a new one rests.
    fn default() -> Self {
        let rest = |param: RackParam| param.spec().default();
        Self {
            gain_db: rest(RackParam::Gain),
            pan: rest(RackParam::Pan),
            tune_semitones: rest(RackParam::Tune),
            cutoff_hz: rest(RackParam::Cutoff),
            resonance: rest(RackParam::Resonance),
        }
    }
}

impl Common {
    #[inline]
    pub const fn gain_db(self) -> f32 {
        self.gain_db
    }

    #[inline]
    pub const fn pan(self) -> f32 {
        self.pan
    }

    #[inline]
    pub const fn tune_semitones(self) -> f32 {
        self.tune_semitones
    }

    #[inline]
    pub const fn cutoff_hz(self) -> f32 {
        self.cutoff_hz
    }

    #[inline]
    pub const fn resonance(self) -> f32 {
        self.resonance
    }

    /// The value of one of the parameters.
    #[inline]
    pub const fn param(self, param: RackParam) -> f32 {
        match param {
            RackParam::Gain => self.gain_db,
            RackParam::Pan => self.pan,
            RackParam::Tune => self.tune_semitones,
            RackParam::Cutoff => self.cutoff_hz,
            RackParam::Resonance => self.resonance,
        }
    }

    /// Sets one of the parameters to the value its specification holds for `value`.
    pub fn set_param(&mut self, param: RackParam, value: f32) -> Result<(), Refusal> {
        let held = param.spec().check(value)?;
        self.store(param, held);
        Ok(())
    }

    /// Moves one of the parameters to a place along its dial, from `0.0` to `1.0`.
    /// Nothing is allocated.
    #[inline]
    pub fn set_position(&mut self, param: RackParam, position: f32) {
        self.store(param, param.spec().denormalize(position));
    }

    /// Takes from `written` every parameter but those `held` names.
    #[inline]
    pub fn follow(&mut self, written: Self, held: impl Fn(RackParam) -> bool) {
        for param in RackParam::ALL {
            if !held(param) {
                self.store(param, written.param(param));
            }
        }
    }

    /// Stores a value that the parameter's specification has accepted.
    #[inline]
    pub(super) fn store(&mut self, param: RackParam, value: f32) {
        match param {
            RackParam::Gain => self.gain_db = value,
            RackParam::Pan => self.pan = value,
            RackParam::Tune => self.tune_semitones = value,
            RackParam::Cutoff => self.cutoff_hz = value,
            RackParam::Resonance => self.resonance = value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_notation::spec::Refusal;

    #[test]
    fn each_parameter_rests_moves_along_its_dial_and_takes_what_its_specification_accepts() {
        let rest = Common::default();
        for param in RackParam::ALL {
            let spec = param.spec();
            assert_eq!(rest.param(param), spec.default(), "{param:?}");

            // One parameter moves and the others stay.
            for position in [0.0, 0.25, 1.0] {
                let mut moved = rest;
                moved.set_position(param, position);
                assert_eq!(moved.param(param), spec.denormalize(position), "{param:?}");
                for other in RackParam::ALL.into_iter().filter(|&other| other != param) {
                    assert_eq!(moved.param(other), rest.param(other), "{param:?} {other:?}");
                }
            }

            let mut set = rest;
            let top = spec.denormalize(1.0);
            assert_eq!(set.set_param(param, top), Ok(()));
            assert_eq!(set.param(param), top);
            assert!(matches!(
                set.set_param(param, top + 1_000_000.0),
                Err(Refusal::OutOfRange(_))
            ));
            assert_eq!(set.param(param), top);
        }
    }

    #[test]
    fn it_follows_what_is_written_but_for_what_is_held() {
        let mut written = Common::default();
        for param in RackParam::ALL {
            written.set_position(param, 0.25);
        }
        for held in RackParam::ALL {
            let mut sounding = Common::default();
            sounding.set_position(held, 0.75);
            let kept = sounding.param(held);
            sounding.follow(written, |param| param == held);
            for param in RackParam::ALL {
                let expected = if param == held {
                    kept
                } else {
                    written.param(param)
                };
                assert_eq!(sounding.param(param), expected, "{held:?} {param:?}");
            }
        }
    }
}
