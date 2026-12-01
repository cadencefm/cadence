//! Parameter identifiers, domains, and `[0.0, 1.0]` normalization for lowered
//! execution-plan Racks (`InstrumentParam`, `RackParam`, `ZoneParam`, `ModuleParam`).

use crate::dsp::env::EnvMode;
use crate::dsp::lofi::{LOFI_MAX_BITS, LOFI_MAX_RATE_HZ, LOFI_MIN_BITS, LOFI_MIN_RATE_HZ};
use crate::dsp::math::{log_to_norm, norm_to_log};
use crate::dsp::resonator::{RESONATOR_MAX_DECAY_MS, RESONATOR_MIN_DECAY_MS};
use crate::dsp::saturate::{
    DRIVE_MAX_OUTPUT_DB, DRIVE_MAX_TONE_HZ, DRIVE_MIN_OUTPUT_DB, DRIVE_MIN_TONE_HZ,
};
use crate::mixer::DriveMode;
use crate::rack::modules::{OUT_MAX_GAIN_DB, OUT_MIN_GAIN_DB};
use crate::rack::types::{
    FilterMode, LfoShape, NoiseColor, PitchTracking, RackPatch, RackZone, ResonatorMode,
    TriggerMode, UpdatePolicy, VoiceMode, VoiceSettings, Waveform,
};
use crate::sampler::SampleLoopMode;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub const LFO_DIVISIONS: &[f32] = &[
    0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 32.0, 64.0,
];
pub const LFO_DIVISION_LABELS: &[&str] = &[
    "1/64", "1/32", "1/16", "1/8", "3/16", "1/4", "3/8", "1/2", "3/4", "1/1", "2/1", "4/1",
];

/// Instrument-local parameter target inside a compiled [`crate::score::ScoreWindow`]
/// (`ParamLock` and `ModLane`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum InstrumentParam {
    Rack {
        param: RackParam,
    },
    Zone {
        zone: u16,
        param: ZoneParam,
    },
    Module {
        zone: u16,
        module: u16,
        param: ModuleParam,
    },
    Cable {
        zone: u16,
        cable: u16,
    },
}

impl InstrumentParam {
    #[inline]
    pub fn is_automatable(self) -> bool {
        match self {
            Self::Rack { param } => param.is_automatable(),
            Self::Zone { param, .. } => param.is_automatable(),
            Self::Module { param, .. } => param.is_automatable(),
            Self::Cable { .. } => true,
        }
    }

    #[inline]
    pub fn is_frame_based(self) -> bool {
        matches!(self, Self::Module { param, .. } if param.is_frame_based())
    }
}

macro_rules! define_rack_params {
    (
        $(
            $variant:ident => (
                $name:literal,
                $label:literal,
                $field:ident,
                ($lo:expr, $hi:expr)
            )
        ),+ $(,)?
    ) => {
        /// Rack-wide output bus parameters shared across all zones of a [`RackPatch`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[repr(u8)]
        pub enum RackParam {
            $( $variant, )+
        }

        impl RackParam {
            pub const ALL: [Self; [ $( Self::$variant ),+ ].len()] = [ $( Self::$variant, )+ ];

            pub fn name(self) -> &'static str {
                match self {
                    $( Self::$variant => $name, )+
                }
            }

            pub fn label(self) -> &'static str {
                match self {
                    $( Self::$variant => $label, )+
                }
            }

            pub fn range(self) -> (f32, f32) {
                match self {
                    $( Self::$variant => ($lo, $hi), )+
                }
            }

            pub fn read_native(self, rack: &RackPatch) -> f32 {
                match self {
                    $( Self::$variant => rack.$field, )+
                }
            }

            pub fn write_native(self, rack: &mut RackPatch, value: f32) -> Result<()> {
                let (lo, hi) = self.range();
                ensure!(
                    value.is_finite() && (lo..=hi).contains(&value),
                    "Rack {} must be finite and within {lo}..={hi}",
                    self.label()
                );
                match self {
                    $( Self::$variant => rack.$field = value, )+
                }
                Ok(())
            }
        }
    };
}

define_rack_params! {
    Gain      => ("gain",      "Gain",      gain_db,        (-24.0, 12.0)),
    Pan       => ("pan",       "Pan",       pan,            (-1.0, 1.0)),
    Tune      => ("tune",      "Tune",      tune_semitones, (-24.0, 24.0)),
    Cutoff    => ("cutoff",    "Cutoff",    cutoff_hz,      (30.0, 20_000.0)),
    Resonance => ("resonance", "Resonance", resonance,      (0.0, 0.92)),
}

impl RackParam {
    pub fn id(self) -> usize {
        self as usize
    }

    pub fn from_slot(id: usize) -> Option<Self> {
        Self::ALL.get(id).copied()
    }

    pub fn policy(self) -> UpdatePolicy {
        UpdatePolicy::Continuous
    }

    pub fn is_automatable(self) -> bool {
        true
    }

    pub fn normalize(self, native: f32) -> f32 {
        let (lo, hi) = self.range();
        if self == Self::Cutoff {
            log_to_norm(native, lo, hi)
        } else {
            ((native - lo) / (hi - lo)).clamp(0.0, 1.0)
        }
    }

    pub fn read_normalized(self, rack: &RackPatch) -> f32 {
        self.normalize(self.read_native(rack))
    }

    pub fn denormalize(self, norm: f32) -> f32 {
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (lo, hi) = self.range();
        if self == Self::Cutoff {
            norm_to_log(n, lo, hi)
        } else {
            (lo + n * (hi - lo)).clamp(lo, hi)
        }
    }

    pub fn write_normalized(self, rack: &mut RackPatch, norm: f32) {
        let _ = self.write_native(rack, self.denormalize(norm));
    }
}

macro_rules! define_zone_params {
    (
        $(
            $variant:ident => (
                $name:literal,
                $label:literal,
                $policy:ident,
                ($lo:expr, $hi:expr)
            )
        ),+ $(,)?
    ) => {
        /// Zone-level mix and voice-allocation parameters on a [`RackZone`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[repr(u8)]
        pub enum ZoneParam {
            $( $variant, )+
        }

        impl ZoneParam {
            pub const ALL: [Self; [ $( Self::$variant ),+ ].len()] = [ $( Self::$variant, )+ ];

            pub fn name(self) -> &'static str {
                match self {
                    $( Self::$variant => $name, )+
                }
            }

            pub fn label(self) -> &'static str {
                match self {
                    $( Self::$variant => $label, )+
                }
            }

            pub fn policy(self) -> UpdatePolicy {
                match self {
                    $( Self::$variant => UpdatePolicy::$policy, )+
                }
            }

            pub fn range(self) -> (f32, f32) {
                match self {
                    $( Self::$variant => ($lo, $hi), )+
                }
            }
        }
    };
}

define_zone_params! {
    Gain          => ("gain",           "Zone Gain",   Continuous, (RackZone::MIN_GAIN_DB, RackZone::MAX_GAIN_DB)),
    Pan           => ("pan",            "Zone Pan",    Continuous, (RackZone::MIN_PAN, RackZone::MAX_PAN)),
    VoiceMode     => ("voice_mode",     "Voice Mode",  Structural, (0.0, (VoiceMode::ALL.len() - 1) as f32)),
    Legato        => ("legato",         "Legato",      Structural, (0.0, 1.0)),
    Glide         => ("glide",          "Glide",       OnTrigger,  (VoiceSettings::MIN_GLIDE_MS, VoiceSettings::MAX_GLIDE_MS)),
    PitchTracking => ("pitch_tracking", "Pitch Track", OnTrigger,  (0.0, (PitchTracking::ALL.len() - 1) as f32)),
    PhaseReset    => ("phase_reset",    "Phase Reset", OnTrigger,  (0.0, 1.0)),
    RootMidi      => ("root_midi",      "Root Note",   OnTrigger,  (0.0, 127.0)),
}

impl ZoneParam {
    pub fn is_automatable(self) -> bool {
        self.policy() != UpdatePolicy::Structural
    }

    pub fn read_native(self, zone: &RackZone) -> f32 {
        match self {
            Self::Gain => zone.gain_db,
            Self::Pan => zone.pan,
            Self::VoiceMode => zone.voice.voice_mode.to_index() as f32,
            Self::Legato => f32::from(u8::from(zone.voice.legato)),
            Self::Glide => zone.voice.glide_ms,
            Self::PitchTracking => zone.voice.pitch_tracking.to_index() as f32,
            Self::PhaseReset => f32::from(u8::from(zone.voice.phase_reset)),
            Self::RootMidi => f32::from(zone.root_midi),
        }
    }

    pub fn write_native(self, zone: &mut RackZone, value: f32) -> Result<()> {
        let (lo, hi) = self.range();
        ensure!(
            value.is_finite() && (lo..=hi).contains(&value),
            "{} must be finite and within {lo}..={hi}",
            self.label()
        );
        match self {
            Self::Gain => zone.gain_db = value,
            Self::Pan => zone.pan = value,
            Self::VoiceMode => {
                zone.voice.voice_mode = VoiceMode::from_index(value.round().max(0.0) as usize);
            }
            Self::Legato => zone.voice.legato = value >= 0.5,
            Self::Glide => zone.voice.glide_ms = value,
            Self::PitchTracking => {
                zone.voice.pitch_tracking =
                    PitchTracking::from_index(value.round().max(0.0) as usize);
            }
            Self::PhaseReset => zone.voice.phase_reset = value >= 0.5,
            Self::RootMidi => zone.set_root_midi(value.round() as u8),
        }
        Ok(())
    }

    pub fn normalize(self, native: f32) -> f32 {
        let (lo, hi) = self.range();
        ((native - lo) / (hi - lo)).clamp(0.0, 1.0)
    }

    pub fn read_normalized(self, zone: &RackZone) -> f32 {
        self.normalize(self.read_native(zone))
    }

    pub fn denormalize(self, norm: f32) -> f32 {
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (lo, hi) = self.range();
        let raw = lo + n * (hi - lo);
        match self {
            Self::VoiceMode
            | Self::Legato
            | Self::PitchTracking
            | Self::PhaseReset
            | Self::RootMidi => raw.round().clamp(lo, hi),
            Self::Gain | Self::Pan | Self::Glide => raw.clamp(lo, hi),
        }
    }

    pub fn write_normalized(self, zone: &mut RackZone, norm: f32) {
        let _ = self.write_native(zone, self.denormalize(norm));
    }
}

macro_rules! define_choice_kinds {
    ($( $kind:ident ),+ $(,)?) => {
        #[derive(Clone, Copy)]
        enum ChoiceKind {
            $( $kind, )+
        }

        impl ChoiceKind {
            fn count(self) -> usize {
                match self {
                    $( Self::$kind => $kind::ALL.len(), )+
                }
            }
        }
    };
}

define_choice_kinds!(
    Waveform,
    PitchTracking,
    SampleLoopMode,
    NoiseColor,
    EnvMode,
    TriggerMode,
    LfoShape,
    FilterMode,
    DriveMode,
    ResonatorMode,
);

#[derive(Clone, Copy)]
enum ParamDomain {
    Linear(f32, f32),
    Log(f32, f32),
    Integer(i32, i32),
    Boolean,
    Choice(ChoiceKind),
    Division,
    Frame,
}

impl ParamDomain {
    fn range(self) -> (f32, f32) {
        match self {
            Self::Linear(a, b) | Self::Log(a, b) => (a, b),
            Self::Integer(a, b) => (a as f32, b as f32),
            Self::Boolean => (0.0, 1.0),
            Self::Choice(c) => (0.0, (c.count() - 1) as f32),
            Self::Division => (0.25, 64.0),
            Self::Frame => (0.0, f32::MAX),
        }
    }

    fn normalize(self, value: f32) -> f32 {
        if !value.is_finite() {
            return 0.0;
        }
        let (a, b) = self.range();
        match self {
            Self::Log(_, _) => log_to_norm(value, a, b),
            Self::Division => {
                let i = LFO_DIVISIONS
                    .iter()
                    .position(|&v| (v - value).abs() < 1e-6)
                    .unwrap_or(0);
                i as f32 / (LFO_DIVISIONS.len() - 1) as f32
            }
            Self::Frame => 0.0,
            _ => ((value - a) / (b - a)).clamp(0.0, 1.0),
        }
    }

    fn denormalize(self, norm: f32, sample_frames: usize) -> f32 {
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (a, b) = self.range();
        match self {
            Self::Log(_, _) => norm_to_log(n, a, b),
            Self::Division => {
                LFO_DIVISIONS[(n * (LFO_DIVISIONS.len() - 1) as f32).round() as usize]
            }
            Self::Integer(_, _) | Self::Boolean | Self::Choice(_) => {
                (a + (b - a) * n).round().clamp(a, b)
            }
            Self::Frame => (n * sample_frames as f32).round(),
            Self::Linear(_, _) => (a + (b - a) * n).clamp(a, b),
        }
    }
}

#[derive(Clone, Copy)]
struct ModuleParamSpec {
    name: &'static str,
    label: &'static str,
    policy: UpdatePolicy,
    domain: ParamDomain,
}

macro_rules! define_module_params {
    (
        $(
            $variant:ident => ($name:literal, $label:literal, $policy:ident, $domain:tt)
        ),+ $(,)?
    ) => {
        /// Self-describing parameter identifier across all 11 Eurorack [`crate::rack::ModuleKind`]s.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[repr(u8)]
        pub enum ModuleParam {
            $( $variant, )+
        }

        const MODULE_SPECS: [ModuleParamSpec; [ $( ModuleParam::$variant ),+ ].len()] = [
            $(
                ModuleParamSpec {
                    name: $name,
                    label: $label,
                    policy: UpdatePolicy::$policy,
                    domain: define_module_params!(@domain $domain),
                },
            )+
        ];

        impl ModuleParam {
            pub const ALL: [Self; [ $( Self::$variant ),+ ].len()] = [ $( Self::$variant, )+ ];
        }
    };
    (@domain (Linear $lo:expr, $hi:expr)) => { ParamDomain::Linear($lo, $hi) };
    (@domain (Log $lo:expr, $hi:expr)) => { ParamDomain::Log($lo, $hi) };
    (@domain (Int $lo:expr, $hi:expr)) => { ParamDomain::Integer($lo, $hi) };
    (@domain (Choice $kind:ident)) => { ParamDomain::Choice(ChoiceKind::$kind) };
    (@domain Boolean) => { ParamDomain::Boolean };
    (@domain Division) => { ParamDomain::Division };
    (@domain Frame) => { ParamDomain::Frame };
}

define_module_params! {
    // VCO (0..11)
    Waveform       => ("waveform",         "Wave",          OnTrigger,  (Choice Waveform)),
    Tune           => ("tune",             "Tune",          Continuous, (Linear -48.0, 48.0)),
    Fine           => ("fine",             "Fine",          Continuous, (Linear -100.0, 100.0)),
    PulseWidth     => ("pulse_width",      "Pulse Width",   Continuous, (Linear 0.05, 0.95)),
    Phase          => ("phase",            "Phase",         OnTrigger,  (Linear 0.0, 360.0)),
    Level          => ("level",            "Level",         Continuous, (Linear 0.0, 1.0)),
    VcoPitchTrack  => ("vco_pitch_track",  "Pitch Track",   OnTrigger,  (Choice PitchTracking)),
    FixedHz        => ("fixed_hz",         "Fixed Freq",    Continuous, (Log 20.0, 20_000.0)),
    UnisonVoices   => ("unison_voices",    "Unison",        OnTrigger,  (Int 1, 7)),
    UnisonDetune   => ("unison_detune",    "Detune",        Continuous, (Linear 0.0, 50.0)),
    UnisonWidth    => ("unison_width",     "Width",         Continuous, (Linear 0.0, 1.0)),
    // Sampler (11..20)
    RootMidi       => ("root_midi",        "Root",          OnTrigger,  (Int 0, 127)),
    CoarseTune     => ("coarse_tune",      "Coarse",        Continuous, (Int -48, 48)),
    SampleStart    => ("sample_start",     "Start",         OnTrigger,  Frame),
    SampleEnd      => ("sample_end",       "End",           OnTrigger,  Frame),
    LoopMode       => ("loop_mode",        "Loop",          Structural, (Choice SampleLoopMode)),
    LoopStart      => ("loop_start",       "Loop Start",    OnTrigger,  Frame),
    LoopEnd        => ("loop_end",         "Loop End",      OnTrigger,  Frame),
    LoopXfade      => ("loop_xfade",       "Loop XFade",    Structural, (Linear 0.0, 100.0)),
    OneShot        => ("one_shot",         "One-Shot",      Structural, Boolean),
    // Noise (20..23)
    NoiseColor     => ("noise_color",      "Color",         OnTrigger,  (Choice NoiseColor)),
    HighpassHz     => ("highpass_hz",      "Highpass",      Continuous, (Log 20.0, 18_000.0)),
    LowpassHz      => ("lowpass_hz",       "Lowpass",       Continuous, (Log 20.0, 20_000.0)),
    // Env (23..33)
    EnvMode        => ("env_mode",         "Env Mode",      OnTrigger,  (Choice EnvMode)),
    Attack         => ("attack",           "Attack",        OnTrigger,  (Log 0.1, 10_000.0)),
    Hold           => ("hold",             "Hold",          OnTrigger,  (Linear 0.0, 500.0)),
    Decay          => ("decay",            "Decay",         OnTrigger,  (Log 1.0, 20_000.0)),
    Sustain        => ("sustain",          "Sustain",       Continuous, (Linear 0.0, 1.0)),
    Release        => ("release",          "Release",       OnTrigger,  (Log 1.0, 20_000.0)),
    TriggerMode    => ("trigger_mode",     "Trigger",       OnTrigger,  (Choice TriggerMode)),
    DelayMs        => ("delay_ms",         "Pre-Delay",     OnTrigger,  (Linear 0.0, 500.0)),
    Bursts         => ("bursts",           "Bursts",        OnTrigger,  (Int 1, 8)),
    BurstSpacingMs => ("burst_spacing_ms", "Burst Spacing", OnTrigger,  (Linear 2.0, 50.0)),
    // LFO (33..39)
    LfoShape       => ("lfo_shape",        "Shape",         OnTrigger,  (Choice LfoShape)),
    LfoRate        => ("lfo_rate",         "Rate",          Continuous, (Log 0.01, 40.0)),
    LfoSync        => ("lfo_sync",         "Sync",          OnTrigger,  Boolean),
    LfoDivision    => ("lfo_division",     "Division",      OnTrigger,  Division),
    LfoRetrigger   => ("lfo_retrigger",    "Retrigger",     OnTrigger,  Boolean),
    LfoBipolar     => ("lfo_bipolar",      "Bipolar",       OnTrigger,  Boolean),
    // Filter (39..46)
    FilterMode     => ("filter_mode",      "Mode",          OnTrigger,  (Choice FilterMode)),
    Cutoff         => ("cutoff",           "Cutoff",        Continuous, (Log 20.0, 20_000.0)),
    Resonance      => ("resonance",        "Resonance",     Continuous, (Linear 0.0, 0.95)),
    Drive          => ("drive",            "Drive",         Continuous, (Linear 0.0, 1.0)),
    KeyTrack       => ("key_track",        "Key Track",     Continuous, (Linear 0.0, 1.0)),
    VelAmount      => ("vel_amount",       "Vel Mod",       Continuous, (Linear 0.0, 4.0)),
    Mix            => ("mix",              "Mix",           Continuous, (Linear 0.0, 1.0)),
    // VCA (46..48)
    VcaGain        => ("vca_gain",         "Gain",          Continuous, (Linear 0.0, 2.0)),
    VcaBias        => ("vca_bias",         "Bias",          Continuous, (Linear 0.0, 1.0)),
    // Drive (48..52)
    DriveMode      => ("drive_mode",       "Mode",          OnTrigger,  (Choice DriveMode)),
    Asymmetry      => ("asymmetry",        "Asymmetry",     Continuous, (Linear -1.0, 1.0)),
    ToneHz         => ("tone_hz",          "Tone",          Continuous, (Log DRIVE_MIN_TONE_HZ, DRIVE_MAX_TONE_HZ)),
    OutputDb       => ("output_db",        "Output",        Continuous, (Linear DRIVE_MIN_OUTPUT_DB, DRIVE_MAX_OUTPUT_DB)),
    // LoFi (52..54)
    Bits           => ("bits",             "Bits",          Continuous, (Linear LOFI_MIN_BITS, LOFI_MAX_BITS)),
    SampleRateHz   => ("sample_rate_hz",   "Clock",         Continuous, (Log LOFI_MIN_RATE_HZ, LOFI_MAX_RATE_HZ)),
    // Out (54..57)
    GainDb         => ("gain_db",          "Gain",          Continuous, (Linear OUT_MIN_GAIN_DB, OUT_MAX_GAIN_DB)),
    Pan            => ("pan",              "Pan",           Continuous, (Linear -1.0, 1.0)),
    Spread         => ("spread",           "Spread",        Continuous, (Linear 0.0, 1.0)),
    // Resonator (57..62)
    ResonatorMode  => ("resonator_mode",   "Mode",          OnTrigger,  (Choice ResonatorMode)),
    Structure      => ("structure",        "Structure",     Continuous, (Linear 0.0, 1.0)),
    ResonatorDecay => ("resonator_decay",  "Decay",         Continuous, (Log RESONATOR_MIN_DECAY_MS, RESONATOR_MAX_DECAY_MS)),
    Brightness     => ("brightness",       "Brightness",    Continuous, (Linear 0.0, 1.0)),
    Position       => ("position",         "Position",      Continuous, (Linear 0.0, 1.0)),
}

impl ModuleParam {
    #[inline]
    fn spec(self) -> &'static ModuleParamSpec {
        &MODULE_SPECS[self as usize]
    }

    #[inline]
    pub fn id(self) -> usize {
        self as usize
    }

    pub fn from_slot(id: usize) -> Option<Self> {
        Self::ALL.get(id).copied()
    }

    pub fn name(self) -> &'static str {
        self.spec().name
    }

    pub fn label(self) -> &'static str {
        self.spec().label
    }

    pub fn policy(self) -> UpdatePolicy {
        self.spec().policy
    }

    pub fn is_automatable(self) -> bool {
        self.policy() != UpdatePolicy::Structural
    }

    pub fn is_frame_based(self) -> bool {
        matches!(self.spec().domain, ParamDomain::Frame)
    }

    pub fn is_discrete(self) -> bool {
        matches!(
            self.spec().domain,
            ParamDomain::Integer(..)
                | ParamDomain::Boolean
                | ParamDomain::Choice(_)
                | ParamDomain::Division
        )
    }

    pub fn range(self) -> (f32, f32) {
        self.spec().domain.range()
    }

    pub fn validate_native(self, value: f32) -> Result<()> {
        let (min, max) = self.range();
        ensure!(
            value.is_finite() && value >= min && value <= max,
            "{} must be finite and within {min}..={max}",
            self.label()
        );
        match self.spec().domain {
            ParamDomain::Integer(..) | ParamDomain::Boolean | ParamDomain::Choice(_) => {
                ensure!(
                    (value - value.round()).abs() < 1e-4,
                    "{} expects a whole value",
                    self.label()
                );
            }
            ParamDomain::Division => {
                ensure!(
                    LFO_DIVISIONS.iter().any(|&d| (d - value).abs() < 1e-4),
                    "LFO division is not a supported musical fraction"
                );
            }
            _ => {}
        }
        Ok(())
    }

    pub fn normalize(self, native: f32) -> f32 {
        self.spec().domain.normalize(native)
    }

    pub fn denormalize(self, norm: f32, sample_frames: usize) -> f32 {
        self.spec().domain.denormalize(norm, sample_frames)
    }
}
