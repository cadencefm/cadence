//! What a stretch of the song is played in: the conductor's settings, which hold for
//! everything sounding at a time, and a voice's, which hold for one lane or one item.
//!
//! Each setting is either set or left to what lies beneath: an instance over its
//! section over the song, an item over its lane.

use crate::measures;
use cadence_dsp::tempo::Bpm;
use cadence_id::NodeId;
use cadence_music::key::Key;
use cadence_music::time::TimeSignature;
use cadence_notation::spec::{Param, Refusal, Spec, Step};
use cadence_notation::unit;

cadence_notation::define_choice_enum! {
    /// A voice setting that is a number.
    #[derive(PartialOrd, Ord)]
    pub enum VoiceParam [array] {
        Transpose => ("transpose", "Transpose", ["semitones", "semi", "st"]),
        Dynamics => ("dynamics", "Dynamics", ["dyn", "velocity", "vel", "scale", "velocity_scale"]),
        Feel => ("feel", "Feel", ["swing"]),
    }
}

impl Param for VoiceParam {
    fn spec(self) -> &'static Spec<'static> {
        VoiceParam::spec(self)
    }
}

impl VoiceParam {
    /// What its value may be.
    pub const fn spec(self) -> &'static Spec<'static> {
        match self {
            Self::Transpose => const { &measures::TRANSPOSE },
            Self::Dynamics => const { &measures::DYNAMICS },
            Self::Feel => const { &measures::SWING },
        }
    }
}

/// What a lane or an item sets for its own notes. A lane's and an item's transpose add,
/// their dynamics multiply, and the feel nearest the notes is the one they play with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceContext {
    transpose: Option<i16>,
    dynamics: Option<f32>,
    feel: Option<f32>,
}

impl VoiceContext {
    /// Whether nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// A setting's value, when it is set.
    pub fn get(&self, param: VoiceParam) -> Option<f32> {
        match param {
            VoiceParam::Transpose => self.transpose.map(f32::from),
            VoiceParam::Dynamics => self.dynamics,
            VoiceParam::Feel => self.feel,
        }
    }

    /// Sets a setting to a value its specification accepts, or clears it.
    pub fn set(&mut self, param: VoiceParam, value: Option<f32>) -> Result<(), Refusal> {
        let value = value.map(|value| param.spec().check(value)).transpose()?;
        match param {
            VoiceParam::Transpose => self.transpose = value.map(|value| value.round() as i16),
            VoiceParam::Dynamics => self.dynamics = value,
            VoiceParam::Feel => self.feel = value,
        }
        Ok(())
    }

    /// This context with one setting set or cleared.
    pub fn with(mut self, param: VoiceParam, value: Option<f32>) -> Result<Self, Refusal> {
        self.set(param, value)?;
        Ok(self)
    }
}

cadence_notation::define_choice_enum! {
    /// A conductor setting that is a number.
    #[derive(PartialOrd, Ord)]
    pub enum ConductorParam [array] {
        Tempo => ("tempo", "Tempo", ["bpm"]),
        Feel => ("feel", "Feel", ["swing"]),
    }
}

impl Param for ConductorParam {
    fn spec(self) -> &'static Spec<'static> {
        ConductorParam::spec(self)
    }
}

impl ConductorParam {
    /// What its value may be.
    pub const fn spec(self) -> &'static Spec<'static> {
        match self {
            Self::Tempo => {
                const {
                    &Spec::linear(
                        Bpm::MIN.as_f32(),
                        Bpm::MAX.as_f32(),
                        &unit::Tempo,
                        Step::quanta(1.0, 1.0, 10.0),
                    )
                    .resting_at(measures::SONG_TEMPO)
                }
            }
            Self::Feel => const { &measures::SWING },
        }
    }
}

/// What a section or one instance of it sets for everything sounding in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConductorContext {
    /// The key degree notes are read in.
    pub key: Option<Key>,
    /// The degree curve degree notes follow.
    pub harmony: Option<NodeId>,
    /// The meter bars are counted in.
    pub time_signature: Option<TimeSignature>,
    tempo: Option<Bpm>,
    feel: Option<f32>,
}

impl ConductorContext {
    /// Whether nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn tempo(&self) -> Option<Bpm> {
        self.tempo
    }

    pub fn feel(&self) -> Option<f32> {
        self.feel
    }

    /// A setting's value, when it is set.
    pub fn get(&self, param: ConductorParam) -> Option<f32> {
        match param {
            ConductorParam::Tempo => self.tempo.map(Bpm::as_f32),
            ConductorParam::Feel => self.feel,
        }
    }

    /// Sets a setting to a value its specification accepts, or clears it.
    pub fn set(&mut self, param: ConductorParam, value: Option<f32>) -> Result<(), Refusal> {
        let value = value.map(|value| param.spec().check(value)).transpose()?;
        match param {
            ConductorParam::Tempo => {
                self.tempo = value.map(|value| Bpm::clamped(f64::from(value)));
            }
            ConductorParam::Feel => self.feel = value,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_setting_is_set_to_what_its_specification_accepts_or_cleared() {
        let mut voice = VoiceContext::default();
        assert!(voice.is_empty());
        assert_eq!(voice.set(VoiceParam::Transpose, Some(-12.0)), Ok(()));
        assert_eq!(voice.set(VoiceParam::Dynamics, Some(1.5)), Ok(()));
        assert_eq!(voice.get(VoiceParam::Transpose), Some(-12.0));
        assert_eq!(voice.get(VoiceParam::Dynamics), Some(1.5));
        assert_eq!(voice.get(VoiceParam::Feel), None);
        let before = voice;
        assert!(voice.set(VoiceParam::Transpose, Some(97.0)).is_err());
        assert!(voice.set(VoiceParam::Transpose, Some(0.5)).is_err());
        assert!(voice.set(VoiceParam::Feel, Some(f32::NAN)).is_err());
        assert_eq!(voice, before);
        for param in VoiceParam::ALL {
            voice.set(param, None).unwrap();
        }
        assert!(voice.is_empty());
    }

    #[test]
    fn a_setting_holds_the_value_its_specification_holds() {
        let nought = Some(0.0_f32.to_bits());
        let mut voice = VoiceContext::default();
        for param in VoiceParam::ALL {
            assert_eq!(voice.set(param, Some(-0.0)), Ok(()), "{param:?}");
            assert_eq!(voice.get(param).map(f32::to_bits), nought, "{param:?}");
        }
        let mut conductor = ConductorContext::default();
        assert_eq!(conductor.set(ConductorParam::Feel, Some(-0.0)), Ok(()));
        assert_eq!(conductor.feel().map(f32::to_bits), nought);
    }

    #[test]
    fn a_conductor_setting_is_set_to_what_its_specification_accepts_or_cleared() {
        let mut conductor = ConductorContext::default();
        assert!(conductor.is_empty());
        assert_eq!(conductor.set(ConductorParam::Tempo, Some(174.0)), Ok(()));
        assert_eq!(conductor.tempo().map(Bpm::as_f64), Some(174.0));
        assert_eq!(conductor.get(ConductorParam::Tempo), Some(174.0));
        assert!(conductor.set(ConductorParam::Tempo, Some(301.0)).is_err());
        assert!(conductor.set(ConductorParam::Feel, Some(0.5)).is_err());
        assert_eq!(conductor.set(ConductorParam::Feel, Some(0.2)), Ok(()));
        assert_eq!(conductor.feel(), Some(0.2));
        assert!(!conductor.is_empty());
        conductor.set(ConductorParam::Tempo, None).unwrap();
        conductor.set(ConductorParam::Feel, None).unwrap();
        assert!(conductor.is_empty());
    }
}
