//! How a zone plays a note and turns notes into voices.

use super::range::TOP_KEY;
use super::ZoneParam;
use crate::param::Unfit;
use cadence_notation::spec::Refusal;

cadence_notation::define_choice_enum! {
    #[derive(Default)]
    pub enum VoiceMode {
        #[default]
        Poly => ("poly", "Poly", ["0", "polyphonic"]),
        Mono => ("mono", "Mono", ["1", "monophonic"]),
    }
}

cadence_notation::define_choice_enum! {
    #[derive(Default)]
    pub enum PitchTracking {
        #[default]
        Chromatic => ("chromatic", "Chromatic", ["0", "track", "key", "note"]),
        Fixed => ("fixed", "Fixed", ["1", "const", "constant"]),
    }
}

/// How a zone turns notes into voices: one at a time or many, tied or struck anew,
/// gliding or not, following the key or holding a pitch, restarting its oscillators
/// or letting them run. Its glide is always one the Glide parameter accepts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceSettings {
    pub voice_mode: VoiceMode,
    pub legato: bool,
    glide_ms: f32,
    pub pitch_tracking: PitchTracking,
    pub phase_reset: bool,
}

impl VoiceSettings {
    /// The settings a new zone plays with.
    pub(super) const DEFAULT: Self = Self {
        voice_mode: VoiceMode::Poly,
        legato: false,
        glide_ms: 0.0,
        pitch_tracking: PitchTracking::Chromatic,
        phase_reset: true,
    };
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl VoiceSettings {
    #[inline]
    pub const fn glide_ms(self) -> f32 {
        self.glide_ms
    }

    /// Sets how long a glide takes, to a time the Glide parameter accepts.
    pub fn set_glide_ms(&mut self, glide_ms: f32) -> Result<(), Refusal> {
        *self = self.with_glide_ms(glide_ms)?;
        Ok(())
    }

    /// Stores a glide that the Glide parameter's specification has accepted.
    pub(super) fn store_glide_ms(&mut self, glide_ms: f32) {
        self.glide_ms = glide_ms;
    }

    /// These settings gliding for `glide_ms`, a time the Glide parameter accepts.
    pub const fn with_glide_ms(mut self, glide_ms: f32) -> Result<Self, Refusal> {
        match ZoneParam::Glide.spec().check(glide_ms) {
            Ok(held) => {
                self.glide_ms = held;
                Ok(self)
            }
            Err(refusal) => Err(refusal),
        }
    }

    #[inline]
    pub const fn with_voice_mode(mut self, voice_mode: VoiceMode) -> Self {
        self.voice_mode = voice_mode;
        self
    }

    #[inline]
    pub const fn with_legato(mut self, legato: bool) -> Self {
        self.legato = legato;
        self
    }

    #[inline]
    pub const fn with_pitch_tracking(mut self, pitch_tracking: PitchTracking) -> Self {
        self.pitch_tracking = pitch_tracking;
        self
    }

    #[inline]
    pub const fn with_phase_reset(mut self, phase_reset: bool) -> Self {
        self.phase_reset = phase_reset;
        self
    }
}

/// How a zone plays a note: how loud and where in the stereo field, the root key its
/// graph is tuned against, and how it turns notes into voices. Each is a value its
/// parameter accepts.
///
/// It is small and copied freely: a zone holds one, and so does a voice, which keeps
/// what its note was struck with while the zone's own moves on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playing {
    gain_db: f32,
    pan: f32,
    root_midi: u8,
    voice: VoiceSettings,
}

impl Default for Playing {
    /// At unity and centred, rooted at middle C, with voices as a new zone makes them.
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            pan: 0.0,
            root_midi: 60,
            voice: VoiceSettings::default(),
        }
    }
}

impl Playing {
    /// How a zone is played with each of its parameters where `at` puts it, when every
    /// one is a value its parameter accepts.
    pub fn with(at: impl Fn(ZoneParam) -> f32) -> Result<Self, Unfit<ZoneParam>> {
        let mut playing = Self::default();
        for param in ZoneParam::ALL {
            let value = at(param);
            let held = param.spec().check(value);
            let held = held.map_err(|refusal| Unfit { param, refusal })?;
            playing.store(param, held);
        }
        Ok(playing)
    }

    #[inline]
    pub const fn gain_db(self) -> f32 {
        self.gain_db
    }

    #[inline]
    pub const fn pan(self) -> f32 {
        self.pan
    }

    /// The key the zone's graph is tuned against.
    #[inline]
    pub const fn root_midi(self) -> u8 {
        self.root_midi
    }

    /// How the zone turns notes into voices.
    #[inline]
    pub const fn voice(self) -> VoiceSettings {
        self.voice
    }

    /// The value of one of the zone's parameters.
    pub fn param(self, param: ZoneParam) -> f32 {
        match param {
            ZoneParam::Gain => self.gain_db,
            ZoneParam::Pan => self.pan,
            ZoneParam::VoiceMode => self.voice.voice_mode.to_index() as f32,
            ZoneParam::Legato => f32::from(u8::from(self.voice.legato)),
            ZoneParam::Glide => self.voice.glide_ms(),
            ZoneParam::PitchTracking => self.voice.pitch_tracking.to_index() as f32,
            ZoneParam::PhaseReset => f32::from(u8::from(self.voice.phase_reset)),
            ZoneParam::RootMidi => f32::from(self.root_midi),
        }
    }

    /// Moves one of the zone's parameters to a place along its dial, from `0.0` to
    /// `1.0`. Nothing is allocated.
    #[inline]
    pub fn set_position(&mut self, param: ZoneParam, position: f32) {
        self.store(param, param.spec().denormalize(position));
    }

    /// Takes from `written` every parameter that reaches a sounding voice at once (see
    /// [`UpdatePolicy::Continuous`](super::UpdatePolicy::Continuous)), but for those
    /// `held` names.
    #[inline]
    pub fn follow(&mut self, written: Self, held: impl Fn(ZoneParam) -> bool) {
        for param in ZoneParam::ALL {
            if param.policy() == super::UpdatePolicy::Continuous && !held(param) {
                self.store(param, written.param(param));
            }
        }
    }

    /// How the zone's voices are made, as the one who holds the zone says.
    pub(super) fn set_voice(&mut self, voice: VoiceSettings) {
        self.voice = voice;
    }

    /// Stores a value that the parameter's specification has accepted. A root past the
    /// top key is the top key.
    pub(super) fn store(&mut self, param: ZoneParam, value: f32) {
        let index = value.round().max(0.0) as usize;
        match param {
            ZoneParam::Gain => self.gain_db = value,
            ZoneParam::Pan => self.pan = value,
            ZoneParam::VoiceMode => self.voice.voice_mode = VoiceMode::from_index(index),
            ZoneParam::Legato => self.voice.legato = value >= 0.5,
            ZoneParam::Glide => self.voice.store_glide_ms(value),
            ZoneParam::PitchTracking => {
                self.voice.pitch_tracking = PitchTracking::from_index(index);
            }
            ZoneParam::PhaseReset => self.voice.phase_reset = value >= 0.5,
            ZoneParam::RootMidi => self.root_midi = (value.round() as u8).min(TOP_KEY),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_is_a_time_the_glide_parameter_accepts() {
        let voice = VoiceSettings::default();
        assert_eq!(
            voice.with_glide_ms(120.0).map(VoiceSettings::glide_ms),
            Ok(120.0)
        );
        for glide in [-1.0, 2_500.0] {
            assert!(
                matches!(voice.with_glide_ms(glide), Err(Refusal::OutOfRange(_))),
                "{glide}"
            );
        }
        assert_eq!(voice.with_glide_ms(f32::NAN), Err(Refusal::NotFinite));
        let mut voice = voice;
        assert_eq!(voice.set_glide_ms(f32::INFINITY), Err(Refusal::NotFinite));
        assert_eq!(voice.glide_ms(), 0.0);
    }
}
