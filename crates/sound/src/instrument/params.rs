//! The parameters of a rack, a zone and a module: what each is called and
//! what its value may be.

use super::modules::LfoShape;
use super::voice::{PitchTracking, VoiceMode};
use crate::instrument::modules::{ModuleKindTag, OUT_MAX_GAIN_DB, OUT_MIN_GAIN_DB};
use crate::steps::{FIFTIETHS, HALVES};
use cadence_dsp::env::{EnvMode, TriggerMode};
use cadence_dsp::filter::FilterMode;
use cadence_dsp::lofi::{LOFI_MAX_BITS, LOFI_MAX_RATE_HZ, LOFI_MIN_BITS, LOFI_MIN_RATE_HZ};
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;
use cadence_dsp::resonator::{ResonatorMode, RESONATOR_MAX_DECAY_MS, RESONATOR_MIN_DECAY_MS};
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_dsp::saturate::{
    DriveMode, DRIVE_MAX_OUTPUT_DB, DRIVE_MAX_TONE_HZ, DRIVE_MIN_OUTPUT_DB, DRIVE_MIN_TONE_HZ,
};
use cadence_notation::choice::normalize_choice_token;
use cadence_notation::spec::{Param, Spec, Step};
use cadence_notation::unit::{self, Listed};

/// When a changed value reaches a voice that is already sounding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdatePolicy {
    /// At once.
    Continuous,
    /// At the voice's next trigger.
    OnTrigger,
    /// When the voice is rebuilt.
    Structural,
}

impl UpdatePolicy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Continuous => "LIVE",
            Self::OnTrigger => "TRIG",
            Self::Structural => "VOICE",
        }
    }

    /// Whether a value under this policy can follow a source while a voice sounds.
    pub fn is_automatable(self) -> bool {
        self != Self::Structural
    }
}

/// The note lengths an LFO can lock to, in sixteenth-note steps.
pub static LFO_DIVISION: Listed = Listed::new(
    &[
        0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 32.0, 64.0,
    ],
    &[
        "1/64", "1/32", "1/16", "1/8", "3/16", "1/4", "3/8", "1/2", "3/4", "1/1", "2/1", "4/1",
    ],
);

/// One whole number at either stride.
const ONE: Step<'static> = Step::whole(1.0);
/// One semitone, or an octave at a coarse step.
const SEMITONE: Step<'static> = Step::whole(12.0);
/// One cent, or ten at a coarse step.
const CENT: Step<'static> = Step::whole(10.0);
/// A tenth more or less, or half as much again at a coarse step.
const TENTH_MORE: Step<'static> = Step::ratio(1.10, 1.5);

cadence_notation::define_choice_enum! {
    /// A parameter of a whole rack, applied on top of every zone.
    pub enum RackParam [array] {
        Gain => ("gain", "Gain", ["rack_gain", "kit_gain", "level"]),
        Pan => ("pan", "Pan", ["rack_pan", "kit_pan"]),
        Tune => ("tune", "Tune", ["rack_tune", "kit_tune", "pitch"]),
        Cutoff => ("cutoff", "Cutoff", ["rack_cutoff", "kit_cutoff", "filter"]),
        Resonance => ("resonance", "Resonance", ["res", "reso", "rack_res", "kit_res"]),
    }
}

impl Param for RackParam {
    fn spec(self) -> &'static Spec<'static> {
        RackParam::spec(self)
    }
}

impl RackParam {
    /// What the parameter's value may be.
    pub const fn spec(self) -> &'static Spec<'static> {
        match self {
            Self::Gain => {
                const { &Spec::linear(-24.0, 12.0, &unit::Decibels, HALVES).resting_at(0.0) }
            }
            Self::Pan => const { &Spec::linear(-1.0, 1.0, &unit::Pan, FIFTIETHS).resting_at(0.0) },
            Self::Tune => {
                const {
                    &Spec::linear(-24.0, 24.0, &unit::Semitones::FRACTIONAL, SEMITONE)
                        .resting_at(0.0)
                }
            }
            Self::Cutoff => {
                const {
                    &Spec::logarithmic(30.0, 20_000.0, &unit::Hertz, Step::ratio(1.1, 1.4))
                        .resting_at(20_000.0)
                }
            }
            Self::Resonance => {
                const { &Spec::linear(0.0, 0.92, &unit::Percent::PLAIN, Step::HUNDREDTHS) }
            }
        }
    }

    /// The part of the rack's panel the parameter sits in.
    pub const fn section(self) -> &'static str {
        match self {
            Self::Gain | Self::Pan => "OUTPUT",
            Self::Tune => "PITCH",
            Self::Cutoff | Self::Resonance => "FILTER",
        }
    }

    pub const fn policy(self) -> UpdatePolicy {
        UpdatePolicy::Continuous
    }
}

cadence_notation::define_choice_enum! {
    /// A parameter of one zone: its place in the mix and how its voices are played.
    pub enum ZoneParam [array] {
        Gain => ("gain", "Zone Gain", ["zone_gain", "gain_db", "level"]),
        Pan => ("pan", "Zone Pan", ["zone_pan"]),
        VoiceMode => ("voice_mode", "Voice Mode", ["voice", "poly", "mono"]),
        Legato => ("legato", "Legato"),
        Glide => ("glide", "Glide", ["glide_ms", "portamento", "slide"]),
        PitchTracking => ("pitch_tracking", "Pitch Track", ["pitch_track", "tracking"]),
        PhaseReset => ("phase_reset", "Phase Reset", ["retrig_phase"]),
        RootMidi => ("root_midi", "Root Note", ["root", "root_note", "reference_pitch", "reference"]),
    }
}

impl Param for ZoneParam {
    fn spec(self) -> &'static Spec<'static> {
        ZoneParam::spec(self)
    }
}

impl ZoneParam {
    /// What the parameter's value may be.
    pub const fn spec(self) -> &'static Spec<'static> {
        match self {
            Self::Gain => {
                const { &Spec::linear(-36.0, 12.0, &unit::Decibels, HALVES).resting_at(0.0) }
            }
            Self::Pan => const { &Spec::linear(-1.0, 1.0, &unit::Pan, FIFTIETHS).resting_at(0.0) },
            Self::VoiceMode => const { &Spec::choice::<VoiceMode>() },
            Self::Legato => const { &Spec::toggle() },
            Self::PhaseReset => const { &Spec::toggle().resting_at(1.0) },
            Self::Glide => {
                const {
                    &Spec::linear(
                        0.0,
                        2_000.0,
                        &unit::Milliseconds,
                        Step::quanta(1.0, 5.0, 50.0),
                    )
                }
            }
            Self::PitchTracking => const { &Spec::choice::<PitchTracking>() },
            Self::RootMidi => {
                const { &Spec::whole(0.0, 127.0, &unit::Note, SEMITONE).resting_at(60.0) }
            }
        }
    }

    pub const fn policy(self) -> UpdatePolicy {
        match self {
            Self::Gain | Self::Pan => UpdatePolicy::Continuous,
            Self::VoiceMode | Self::Legato => UpdatePolicy::Structural,
            Self::Glide | Self::PitchTracking | Self::PhaseReset | Self::RootMidi => {
                UpdatePolicy::OnTrigger
            }
        }
    }
}

cadence_notation::define_choice_enum! {
    /// An edge of the part of a sample a sampler plays, or of the part it
    /// loops: a position in the sample, counted in frames. What a marker may
    /// be depends on the sample and on the marker opposite, so the sampler
    /// answers for it; see [`SamplerParams::marker`](super::modules::SamplerParams::marker).
    pub enum SampleMarker [array] {
        Start => ("sample_start", "Start", ["start"]),
        End => ("sample_end", "End", ["end"]),
        LoopStart => ("loop_start", "Loop Start", ["lpstart"]),
        LoopEnd => ("loop_end", "Loop End", ["lpend"]),
    }
}

impl SampleMarker {
    /// Whether this is the far edge of its pair.
    pub const fn is_end(self) -> bool {
        matches!(self, Self::End | Self::LoopEnd)
    }

    /// The marker at the other edge of the same pair.
    pub const fn partner(self) -> Self {
        match self {
            Self::Start => Self::End,
            Self::End => Self::Start,
            Self::LoopStart => Self::LoopEnd,
            Self::LoopEnd => Self::LoopStart,
        }
    }

    pub const fn policy(self) -> UpdatePolicy {
        UpdatePolicy::OnTrigger
    }
}

cadence_notation::define_choice_enum! {
    /// A parameter of a module. Each kind of module has some of these on its faceplate.
    pub enum ModuleParam [array] {
        // Oscillator
        Waveform => ("waveform", "Wave"),
        Tune => ("tune", "Tune"),
        Fine => ("fine", "Fine"),
        PulseWidth => ("pulse_width", "Pulse Width"),
        Phase => ("phase", "Phase"),
        Level => ("level", "Level"),
        VcoPitchTrack => ("vco_pitch_track", "Pitch Track"),
        FixedHz => ("fixed_hz", "Fixed Freq"),
        UnisonVoices => ("unison_voices", "Unison"),
        UnisonDetune => ("unison_detune", "Detune"),
        UnisonWidth => ("unison_width", "Width"),
        // Sampler
        RootMidi => ("root_midi", "Root"),
        CoarseTune => ("coarse_tune", "Coarse"),
        LoopMode => ("loop_mode", "Loop"),
        LoopXfade => ("loop_xfade", "Loop XFade"),
        OneShot => ("one_shot", "One-Shot"),
        // Noise
        NoiseColor => ("noise_color", "Color"),
        HighpassHz => ("highpass_hz", "Highpass"),
        LowpassHz => ("lowpass_hz", "Lowpass"),
        // Envelope
        EnvMode => ("env_mode", "Env Mode"),
        Attack => ("attack", "Attack"),
        Hold => ("hold", "Hold"),
        Decay => ("decay", "Decay"),
        Sustain => ("sustain", "Sustain"),
        Release => ("release", "Release"),
        TriggerMode => ("trigger_mode", "Trigger"),
        DelayMs => ("delay_ms", "Pre-Delay"),
        Bursts => ("bursts", "Bursts"),
        BurstSpacingMs => ("burst_spacing_ms", "Burst Spacing"),
        // LFO
        LfoShape => ("lfo_shape", "Shape"),
        LfoRate => ("lfo_rate", "Rate"),
        LfoSync => ("lfo_sync", "Sync"),
        LfoDivision => ("lfo_division", "Division"),
        LfoRetrigger => ("lfo_retrigger", "Retrigger"),
        LfoBipolar => ("lfo_bipolar", "Bipolar"),
        // Filter
        FilterMode => ("filter_mode", "Mode"),
        Cutoff => ("cutoff", "Cutoff"),
        Resonance => ("resonance", "Resonance"),
        Drive => ("drive", "Drive"),
        KeyTrack => ("key_track", "Key Track"),
        VelAmount => ("vel_amount", "Vel Mod"),
        Mix => ("mix", "Mix"),
        // Amplifier
        VcaGain => ("vca_gain", "Gain"),
        VcaBias => ("vca_bias", "Bias"),
        // Drive
        DriveMode => ("drive_mode", "Mode"),
        Asymmetry => ("asymmetry", "Asymmetry"),
        ToneHz => ("tone_hz", "Tone"),
        OutputDb => ("output_db", "Output"),
        BlockDc => ("dc_block", "DC Block"),
        // Lo-fi
        Bits => ("bits", "Bits"),
        SampleRateHz => ("sample_rate_hz", "Clock"),
        // Output
        GainDb => ("gain_db", "Gain"),
        Pan => ("pan", "Pan"),
        Spread => ("spread", "Spread"),
        // Resonator
        ResonatorMode => ("resonator_mode", "Mode"),
        Structure => ("structure", "Structure"),
        ResonatorDecay => ("resonator_decay", "Decay"),
        Brightness => ("brightness", "Brightness"),
        Position => ("position", "Position"),
    }
}

/// One line of the module parameter table.
struct Row {
    policy: UpdatePolicy,
    spec: Spec<'static>,
}

const fn live(spec: Spec<'static>) -> Row {
    Row {
        policy: UpdatePolicy::Continuous,
        spec,
    }
}

const fn on_trigger(spec: Spec<'static>) -> Row {
    Row {
        policy: UpdatePolicy::OnTrigger,
        spec,
    }
}

const fn structural(spec: Spec<'static>) -> Row {
    Row {
        policy: UpdatePolicy::Structural,
        spec,
    }
}

/// A frequency spread by ratio.
const fn frequency(low: f32, high: f32) -> Spec<'static> {
    Spec::logarithmic(low, high, &unit::Hertz, TENTH_MORE)
}

/// A time spread by ratio.
const fn time(low: f32, high: f32) -> Spec<'static> {
    Spec::logarithmic(low, high, &unit::Milliseconds, TENTH_MORE)
}

/// A count.
const fn count(low: f32, high: f32) -> Spec<'static> {
    Spec::whole(low, high, &unit::Plain::COUNT, ONE)
}

macro_rules! match_module_param_aliases {
    ($kind:expr, $key:expr, {
        $(
            $tag:ident => {
                $( $param:ident : $($alias:literal)|+ ),+ $(,)?
            }
        ),+ $(,)?
    }) => {
        match ($kind, $key) {
            $(
                $(
                    (ModuleKindTag::$tag, $($alias)|+) => Some(Self::$param),
                )+
            )+
            _ => None,
        }
    };
}

impl Param for ModuleParam {
    fn spec(self) -> &'static Spec<'static> {
        ModuleParam::spec(self)
    }
}

impl ModuleParam {
    const fn row(self) -> &'static Row {
        match self {
            Self::Waveform => const { &on_trigger(Spec::choice::<Waveform>()) },
            Self::Tune => {
                const {
                    &live(Spec::linear(
                        -48.0,
                        48.0,
                        &unit::Semitones::FRACTIONAL,
                        SEMITONE,
                    ))
                }
            }
            Self::Fine => const { &live(Spec::linear(-100.0, 100.0, &unit::Cents, CENT)) },
            Self::PulseWidth => {
                const {
                    &live(Spec::linear(
                        0.05,
                        0.95,
                        &unit::Percent::PLAIN,
                        Step::HUNDREDTHS,
                    ))
                }
            }
            Self::Phase => {
                const {
                    &on_trigger(Spec::linear(
                        0.0,
                        360.0,
                        &unit::Angle,
                        Step::grid(5.0, 45.0),
                    ))
                }
            }
            Self::Level => const { &live(Spec::SHARE) },
            Self::VcoPitchTrack => const { &on_trigger(Spec::choice::<PitchTracking>()) },
            Self::FixedHz => const { &live(frequency(20.0, 20_000.0)) },
            Self::UnisonVoices => const { &on_trigger(count(1.0, 7.0)) },
            Self::UnisonDetune => const { &live(Spec::linear(0.0, 50.0, &unit::Cents, CENT)) },
            Self::UnisonWidth => const { &live(Spec::SHARE) },

            Self::RootMidi => const { &on_trigger(Spec::whole(0.0, 127.0, &unit::Note, SEMITONE)) },
            Self::CoarseTune => {
                const { &live(Spec::whole(-48.0, 48.0, &unit::Semitones::WHOLE, SEMITONE)) }
            }
            Self::LoopMode => const { &structural(Spec::choice::<SampleLoopMode>()) },
            Self::LoopXfade => {
                const {
                    &structural(Spec::linear(
                        0.0,
                        100.0,
                        &unit::Milliseconds,
                        Step::add(1.0, 5.0),
                    ))
                }
            }
            Self::OneShot => const { &structural(Spec::toggle()) },

            Self::NoiseColor => const { &on_trigger(Spec::choice::<NoiseColor>()) },
            Self::HighpassHz => const { &live(frequency(20.0, 18_000.0)) },
            Self::LowpassHz => const { &live(frequency(20.0, 20_000.0)) },

            Self::EnvMode => const { &on_trigger(Spec::choice::<EnvMode>()) },
            Self::Attack => const { &on_trigger(time(0.1, 10_000.0)) },
            Self::Hold => {
                const {
                    &on_trigger(Spec::linear(
                        0.0,
                        500.0,
                        &unit::Milliseconds,
                        Step::quanta(2.0, 1.0, 10.0),
                    ))
                }
            }
            Self::Decay | Self::Release => const { &on_trigger(time(1.0, 20_000.0)) },
            Self::Sustain => const { &live(Spec::SHARE) },
            Self::TriggerMode => const { &on_trigger(Spec::choice::<TriggerMode>()) },
            Self::DelayMs => {
                const {
                    &on_trigger(Spec::linear(
                        0.0,
                        500.0,
                        &unit::Milliseconds,
                        Step::quanta(1.0, 5.0, 50.0),
                    ))
                }
            }
            Self::Bursts => const { &on_trigger(count(1.0, 8.0)) },
            Self::BurstSpacingMs => {
                const {
                    &on_trigger(Spec::linear(
                        2.0,
                        50.0,
                        &unit::Milliseconds,
                        Step::quanta(2.0, 1.0, 10.0),
                    ))
                }
            }

            Self::LfoShape => const { &on_trigger(Spec::choice::<LfoShape>()) },
            Self::LfoRate => const { &live(frequency(0.01, 40.0)) },
            Self::LfoSync | Self::LfoRetrigger | Self::LfoBipolar => {
                const { &on_trigger(Spec::toggle()) }
            }
            Self::LfoDivision => const { &on_trigger(Spec::listed(&LFO_DIVISION)) },

            Self::FilterMode => const { &on_trigger(Spec::choice::<FilterMode>()) },
            Self::Cutoff => const { &live(frequency(20.0, 20_000.0)) },
            Self::Resonance => {
                const {
                    &live(Spec::linear(
                        0.0,
                        0.95,
                        &unit::Percent::PLAIN,
                        Step::HUNDREDTHS,
                    ))
                }
            }
            Self::Drive | Self::KeyTrack | Self::Mix => const { &live(Spec::SHARE) },
            Self::VelAmount => {
                const {
                    &live(Spec::linear(
                        0.0,
                        4.0,
                        &unit::Octaves::PLAIN,
                        Step::quanta(20.0, 1.0, 10.0),
                    ))
                }
            }

            Self::VcaGain => {
                const {
                    &live(Spec::linear(
                        0.0,
                        2.0,
                        &unit::Percent::PLAIN,
                        Step::HUNDREDTHS,
                    ))
                }
            }
            Self::VcaBias => const { &live(Spec::SHARE) },

            Self::DriveMode => const { &on_trigger(Spec::choice::<DriveMode>()) },
            Self::Asymmetry => {
                const {
                    &live(Spec::linear(
                        -1.0,
                        1.0,
                        &unit::Percent::BIPOLAR,
                        Step::fraction(0.01, 0.05),
                    ))
                }
            }
            Self::BlockDc => const { &live(Spec::toggle()) },
            Self::ToneHz => const { &live(frequency(DRIVE_MIN_TONE_HZ, DRIVE_MAX_TONE_HZ)) },
            Self::OutputDb => {
                const {
                    &live(Spec::linear(
                        DRIVE_MIN_OUTPUT_DB,
                        DRIVE_MAX_OUTPUT_DB,
                        &unit::Decibels,
                        HALVES,
                    ))
                }
            }

            Self::Bits => {
                const {
                    &live(Spec::linear(
                        LOFI_MIN_BITS,
                        LOFI_MAX_BITS,
                        &unit::Bits,
                        HALVES,
                    ))
                }
            }
            Self::SampleRateHz => const { &live(frequency(LOFI_MIN_RATE_HZ, LOFI_MAX_RATE_HZ)) },

            Self::GainDb => {
                const {
                    &live(Spec::linear(
                        OUT_MIN_GAIN_DB,
                        OUT_MAX_GAIN_DB,
                        &unit::Decibels,
                        HALVES,
                    ))
                }
            }
            Self::Pan => const { &live(Spec::linear(-1.0, 1.0, &unit::Pan, FIFTIETHS)) },
            Self::Spread => const { &live(Spec::SHARE) },

            Self::ResonatorMode => const { &on_trigger(Spec::choice::<ResonatorMode>()) },
            Self::Structure | Self::Brightness | Self::Position => const { &live(Spec::SHARE) },
            Self::ResonatorDecay => {
                const { &live(time(RESONATOR_MIN_DECAY_MS, RESONATOR_MAX_DECAY_MS)) }
            }
        }
    }

    /// What the parameter's value may be, whichever kind of module has it. It
    /// rests at the bottom of its range here;
    /// [`ModuleKindTag::spec`] knows where a new module has it.
    pub const fn spec(self) -> &'static Spec<'static> {
        &self.row().spec
    }

    pub const fn policy(self) -> UpdatePolicy {
        self.row().policy
    }

    /// Resolve a user-friendly parameter name in the context of a specific module kind.
    pub fn parse_for_kind(input: &str, kind: ModuleKindTag) -> Option<Self> {
        let key = normalize_choice_token(input);
        let candidate = match_module_param_aliases!(kind, key.as_str(), {
            Vco => {
                Waveform:      "wave" | "shape" | "waveform",
                Tune:          "tune" | "pitch" | "semi" | "semitones",
                Fine:          "fine" | "cents",
                PulseWidth:    "pw" | "pulse_width" | "width",
                Phase:         "phase" | "phase_deg",
                Level:         "level" | "gain" | "amp",
                VcoPitchTrack: "pitch_track" | "pitch_tracking" | "track",
                FixedHz:       "fixed" | "fixed_hz" | "freq" | "hz",
                UnisonVoices:  "unison" | "unison_voices" | "voices",
                UnisonDetune:  "detune" | "unison_detune",
                UnisonWidth:   "unison_width" | "spread",
            },
            Sampler => {
                RootMidi:    "root" | "root_midi" | "root_note",
                CoarseTune:  "coarse" | "coarse_tune" | "tune",
                Fine:        "fine" | "fine_tune" | "cents",
                LoopMode:    "loop" | "loop_mode",
                LoopXfade:   "xfade" | "loop_xfade",
                OneShot:     "one_shot" | "oneshot" | "trigger" | "trig",
                Level:       "level" | "gain",
            },
            Noise => {
                NoiseColor: "color" | "noise_color" | "type",
                HighpassHz: "hp" | "hpf" | "highpass" | "highpass_hz",
                LowpassHz:  "lp" | "lpf" | "lowpass" | "lowpass_hz",
                Level:      "level" | "gain",
            },
            Env => {
                EnvMode:        "mode" | "env_mode",
                Attack:         "attack" | "atk" | "attack_ms",
                Hold:           "hold" | "hold_ms",
                Decay:          "decay" | "dec" | "decay_ms",
                Sustain:        "sustain" | "sus",
                Release:        "release" | "rel" | "release_ms",
                TriggerMode:    "trigger" | "trig" | "trigger_mode",
                DelayMs:        "delay" | "pre_delay" | "predelay" | "delay_ms",
                Bursts:         "bursts" | "burst" | "count",
                BurstSpacingMs: "spacing" | "burst_spacing" | "burst_spacing_ms",
            },
            Lfo => {
                LfoShape:     "shape" | "wave" | "lfo_shape",
                LfoRate:      "rate" | "freq" | "hz" | "lfo_rate",
                LfoSync:      "sync" | "lfo_sync",
                LfoDivision:  "div" | "division" | "lfo_division",
                LfoRetrigger: "retrig" | "retrigger" | "lfo_retrigger",
                LfoBipolar:   "bipolar" | "lfo_bipolar",
            },
            Filter => {
                FilterMode: "mode" | "filter_mode" | "type",
                Cutoff:     "cutoff" | "freq" | "hz" | "cutoff_hz",
                Resonance:  "res" | "reso" | "resonance",
                Drive:      "drive" | "sat",
                KeyTrack:   "key" | "key_track" | "key_tracking" | "keytrack",
                VelAmount:  "vel" | "vel_amount" | "vel_mod" | "accent",
                Mix:        "mix" | "wet",
            },
            Vca => {
                VcaGain: "gain" | "level" | "vca_gain",
                VcaBias: "bias" | "offset" | "vca_bias",
            },
            Drive => {
                DriveMode: "mode" | "drive_mode" | "type",
                Drive:     "drive" | "amount",
                Asymmetry: "asym" | "asymmetry" | "bias",
                BlockDc:   "dc" | "dc_block" | "block_dc",
                ToneHz:    "tone" | "tone_hz",
                OutputDb:  "out" | "output" | "output_db" | "gain",
                Mix:       "mix" | "wet",
            },
            LoFi => {
                Bits:         "bits" | "depth" | "bit_depth" | "crush",
                SampleRateHz: "rate" | "rate_hz" | "sample_rate" | "sample_rate_hz" | "clock" | "sr",
                Mix:          "mix" | "wet",
            },
            Resonator => {
                ResonatorMode:  "mode" | "resonator_mode" | "type" | "body",
                VcoPitchTrack:  "track" | "tracking" | "pitch_track" | "pitch_tracking" | "vco_pitch_track",
                Tune:           "tune" | "semi" | "semitones" | "pitch",
                Fine:           "fine" | "cents",
                FixedHz:        "freq" | "hz" | "fixed" | "fixed_hz",
                Structure:      "structure" | "struc" | "inharm" | "stiffness",
                ResonatorDecay: "decay" | "decay_ms" | "resonator_decay" | "rt60",
                Brightness:     "bright" | "brightness" | "damp" | "damping" | "tone",
                Position:       "pos" | "position" | "strike" | "pluck",
                Mix:            "mix" | "wet",
            },
            Out => {
                GainDb: "gain" | "gain_db" | "level",
                Pan:    "pan",
                Spread: "spread" | "width",
            },
        });
        if candidate.is_some() {
            return candidate;
        }
        kind.params()
            .iter()
            .copied()
            .find(|p| p.slug() == key || normalize_choice_token(p.label()) == key)
    }
}
