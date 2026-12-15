//! The inputs and the output of a module, and the cable from one module's output to
//! another's input.

use cadence_id::{CableId, ModuleId};

cadence_notation::define_choice_enum! {
    /// An input of a [module](super::Module).
    pub enum InPort {
        /// Stereo audio input (multiple incoming cables sum).
        In => ("in", "Audio In", ["audio", "audio_in", "sig"]),
        /// Modulation / control CV (Filter cutoff octaves, VCA gain/RingMod, Drive CV, Out CV).
        Cv => ("cv", "CV", ["mod", "cutoff", "gain", "amp"]),
        /// Pitch modulation in semitones (VCO, Sampler).
        PitchCv => ("pitch_cv", "Pitch CV", ["pitch", "v_oct", "voct", "freq"]),
        /// Audio-rate through-zero linear FM (VCO).
        FmIn => ("fm_in", "FM In", ["fm", "lin_fm"]),
        /// Pulse-width modulation (VCO).
        PwCv => ("pw_cv", "PW CV", ["pw", "pwm"]),
        /// Gate / trigger input (Env, Sampler; defaults to voice gate if unpatched).
        TrigIn => ("trig_in", "Trig In", ["trig", "gate", "trigger"]),
    }
}

impl InPort {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Cv => "cv",
            Self::PitchCv => "pitch",
            Self::FmIn => "fm",
            Self::PwCv => "pw",
            Self::TrigIn => "trig",
        }
    }
}

cadence_notation::define_choice_enum! {
    /// An output of a [module](super::Module).
    #[derive(Default)]
    pub enum OutPort {
        /// Stereo `[f64; 2]` signal (mono modules write `[x, x]`).
        #[default]
        Out => ("out", "Out"),
    }
}

/// A cable from one module's output to an input of another, or of itself, carrying
/// the signal scaled by `amount`. A [graph](super::Graph) checks it on the way in: it
/// is plain data until then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cable {
    pub id: CableId,
    pub from_module: ModuleId,
    pub from_port: OutPort,
    pub to_module: ModuleId,
    pub to_port: InPort,
    /// How much of the signal arrives, and which way up: audio gain, semitones of
    /// pitch, octaves of cutoff, as the input it arrives at reads it.
    pub amount: f32,
}

impl Cable {
    pub const fn new(
        id: CableId,
        from_module: ModuleId,
        to_module: ModuleId,
        to_port: InPort,
        amount: f32,
    ) -> Self {
        Self {
            id,
            from_module,
            from_port: OutPort::Out,
            to_module,
            to_port,
            amount,
        }
    }

    /// Whether this cable runs between the same two ports as `other`.
    pub const fn runs_with(&self, other: &Self) -> bool {
        self.from_module.get() == other.from_module.get()
            && self.from_port as u8 == other.from_port as u8
            && self.to_module.get() == other.to_module.get()
            && self.to_port as u8 == other.to_port as u8
    }
}
