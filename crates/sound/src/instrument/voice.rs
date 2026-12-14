//! How a zone turns notes into voices.

use super::ZoneParam;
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

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            voice_mode: VoiceMode::Poly,
            legato: false,
            glide_ms: 0.0,
            pitch_tracking: PitchTracking::Chromatic,
            phase_reset: true,
        }
    }
}

impl VoiceSettings {
    #[inline]
    pub const fn glide_ms(self) -> f32 {
        self.glide_ms
    }

    /// Sets how long a glide takes, to a time the Glide parameter accepts.
    pub fn set_glide_ms(&mut self, glide_ms: f32) -> Result<(), Refusal> {
        ZoneParam::Glide.spec().check(glide_ms)?;
        self.glide_ms = glide_ms;
        Ok(())
    }

    /// Stores a glide that the Glide parameter's specification has accepted.
    pub(super) fn store_glide_ms(&mut self, glide_ms: f32) {
        self.glide_ms = glide_ms;
    }

    /// These settings gliding for `glide_ms`, a time the Glide parameter accepts.
    pub fn with_glide_ms(mut self, glide_ms: f32) -> Result<Self, Refusal> {
        self.set_glide_ms(glide_ms)?;
        Ok(self)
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
