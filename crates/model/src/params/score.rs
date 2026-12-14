//! Musical units shared by transforms, voice slots and the conductor.
//! The address identifies the owner. The domain determines how a value is edited.
use super::ParamTaper;
use cadence_dsp::{math::{MAX_TEMPO_BPM, MIN_TEMPO_BPM}};
use crate::material::{
    ARP_RATE, CHANCE_PROBABILITY, DEFAULT_PROJECT_BPM, DEGREE_OFFSET, RATCHET_COUNT, SHIFT_STEPS,
    SWING_AMOUNT, TRANSPOSE_SEMITONES, VELOCITY_SCALE,
};
use cadence_music::event::DEFAULT_GATE;
use cadence_music::event::DEFAULT_VELOCITY;
use cadence_music::event::MAX_GATE_STEPS;
use cadence_music::event::MIN_GATE_STEPS;
use cadence_notation::note::note_name;
use anyhow::{ensure, Context, Result};
use cadence_notation::units::format_compact_semitones;
use cadence_notation::units::format_compact_steps;
use cadence_dsp::math::log_to_norm;
use cadence_dsp::math::norm_to_log;
use cadence_notation::units::parse_percent_or_unit;
use crate::params::ConductorSlotParam;
use crate::params::NodeParam;
use crate::params::VoiceSlotParam;

#[derive(Clone, Copy)]
enum Unit {
    Semitones,
    Percent,
    Swing,
    Multiplier,
    Shift,
    MidiNote,
    Degrees,
    Gate,
    Tempo,
}

#[derive(Clone, Copy)]
struct Domain {
    unit: Unit,
    bounds: (f32, f32),
    default: f32,
    fine: f32,
    coarse: f32,
    hint: &'static str,
}

impl Domain {
    const TRANSPOSE: Self = Self {
        unit: Unit::Semitones,
        bounds: (
            *TRANSPOSE_SEMITONES.start() as f32,
            *TRANSPOSE_SEMITONES.end() as f32,
        ),
        default: 0.0,
        fine: 1.0,
        coarse: 12.0,
        hint: "semitones (-96..+96, e.g. +12, -5st)",
    };
    const DYNAMICS: Self = Self {
        unit: Unit::Percent,
        bounds: (*VELOCITY_SCALE.start(), *VELOCITY_SCALE.end()),
        default: 1.0,
        fine: 5.0,
        coarse: 20.0,
        hint: "0.0..2.0 or 0%..200% (e.g. 80%, 1.2)",
    };
    const SWING: Self = Self {
        unit: Unit::Swing,
        bounds: (*SWING_AMOUNT.start(), *SWING_AMOUNT.end()),
        default: 0.0,
        fine: 1.0,
        coarse: 5.0,
        hint: "0..0.45 or 0%..45% (e.g. 18%)",
    };

    const fn taper(self) -> ParamTaper {
        match self.unit {
            Unit::Semitones | Unit::Multiplier | Unit::Shift | Unit::MidiNote | Unit::Degrees => {
                ParamTaper::Discrete
            }
            Unit::Percent | Unit::Swing | Unit::Tempo => ParamTaper::Linear,
            Unit::Gate => ParamTaper::Logarithmic,
        }
    }

    fn normalize(self, native: f32) -> f32 {
        if !native.is_finite() {
            return 0.0;
        }
        let (lo, hi) = self.bounds;
        if self.taper() == ParamTaper::Logarithmic {
            log_to_norm(native, lo, hi)
        } else {
            ((native - lo) / (hi - lo)).clamp(0.0, 1.0)
        }
    }

    fn denormalize(self, norm: f32) -> f32 {
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (lo, hi) = self.bounds;
        if self.taper() == ParamTaper::Logarithmic {
            return norm_to_log(n, lo, hi);
        }
        let native = lo + n * (hi - lo);
        if self.taper() == ParamTaper::Discrete {
            native.round()
        } else {
            native
        }
        .clamp(lo, hi)
    }

    fn validate(self, value: f32, label: &str) -> Result<()> {
        let (lo, hi) = self.bounds;
        ensure!(
            value.is_finite() && (lo..=hi).contains(&value),
            "{label} must be finite and within {lo}..={hi}"
        );
        if self.taper() == ParamTaper::Discrete {
            ensure!(
                (value - value.round()).abs() < 1e-4,
                "{label} expects a whole value"
            );
        }
        Ok(())
    }

    fn parse(self, raw: &str, label: &str) -> Result<f32> {
        let text = raw.trim();
        ensure!(!text.is_empty(), "{label} value cannot be empty");
        let number = |s: &str| {
            s.parse::<f32>()
                .with_context(|| format!("Invalid {label} value '{raw}'"))
        };
        let with_suffix = |suffixes: &[&str]| {
            let lower = text.to_ascii_lowercase();
            let value = suffixes
                .iter()
                .find_map(|s| lower.strip_suffix(s))
                .unwrap_or(&lower);
            number(value.trim())
        };
        let value = match self.unit {
            Unit::Semitones => with_suffix(&["semitones", "semi", "st"])?,
            Unit::Swing if text.eq_ignore_ascii_case("straight") => 0.0,
            Unit::Percent | Unit::Swing => parse_percent_or_unit(text)?,
            Unit::Multiplier => number(text.trim_start_matches(['×', 'x', 'X']).trim())?,
            Unit::Shift => with_suffix(&["steps", "step"])?,
            Unit::MidiNote => parse_midi_or_note(text)?,
            Unit::Degrees => with_suffix(&["degrees", "degree", "deg"])?,
            Unit::Gate => with_suffix(&["steps", "step", "stp"])?,
            Unit::Tempo => cadence_music::tempo::Bpm::parse(text)?.as_f32(),
        };
        self.validate(value, label)?;
        Ok(if self.taper() == ParamTaper::Discrete {
            value.round()
        } else {
            value
        })
    }

    fn format(self, value: f32, compact: bool) -> String {
        match self.unit {
            Unit::Semitones if compact => format_compact_semitones(value.round()),
            Unit::Semitones => format!("{:+} st", value.round() as i32),
            Unit::Percent | Unit::Swing => format!("{:.0}%", value * 100.0),
            Unit::Multiplier => {
                let (lo, hi) = self.bounds;
                format!("×{}", value.round().clamp(lo, hi) as u8)
            }
            Unit::Shift => format!("{:+}", value.round() as i32),
            Unit::MidiNote => {
                let (lo, hi) = self.bounds;
                let midi = value.round().clamp(lo, hi) as u8;
                let name = note_name(midi);
                if compact {
                    name
                } else {
                    format!("{name} ({midi})")
                }
            }
            Unit::Degrees => {
                let suffix = if compact { "d" } else { " deg" };
                format!("{:+}{suffix}", value.round() as i32)
            }
            Unit::Gate if compact => format_compact_steps(value),
            Unit::Gate if value >= 10.0 => format!("{value:.1} steps"),
            Unit::Gate => format!("{value:.2} steps"),
            Unit::Tempo => {
                let suffix = if compact { "" } else { " BPM" };
                if (value - value.round()).abs() < 0.05 {
                    format!("{:.0}{suffix}", value.round())
                } else {
                    format!("{value:.1}{suffix}")
                }
            }
        }
    }

    fn nudge(self, current: f32, dir: i8, coarse: bool) -> f32 {
        let (lo, hi) = self.bounds;
        let current = if current.is_finite() {
            current
        } else {
            self.default
        };
        if dir == 0 {
            return current.clamp(lo, hi);
        }
        let next = match self.unit {
            Unit::Gate => nudge_log(current, dir, self.fine, self.coarse, coarse),
            Unit::Percent | Unit::Swing => {
                nudge_quantized(current, dir, 100.0, self.fine, self.coarse, coarse)
            }
            Unit::Semitones
            | Unit::Multiplier
            | Unit::Shift
            | Unit::MidiNote
            | Unit::Degrees
            | Unit::Tempo => nudge_quantized(current, dir, 1.0, self.fine, self.coarse, coarse),
        };
        next.clamp(lo, hi)
    }
}

impl NodeParam {
    const fn domain(self) -> Domain {
        match self {
            Self::Transpose => Domain::TRANSPOSE,
            Self::Velocity => Domain::DYNAMICS,
            Self::SwingAmount => Domain::SWING,
            Self::RatchetCount => Domain {
                unit: Unit::Multiplier,
                bounds: (*RATCHET_COUNT.start() as f32, *RATCHET_COUNT.end() as f32),
                default: 1.0,
                fine: 1.0,
                coarse: 2.0,
                hint: "1..8 (e.g. 2, ×4)",
            },
            Self::ShiftSteps => Domain {
                unit: Unit::Shift,
                bounds: (*SHIFT_STEPS.start() as f32, *SHIFT_STEPS.end() as f32),
                default: 0.0,
                fine: 1.0,
                coarse: 4.0,
                hint: "steps (-64..+64, e.g. +1, -4)",
            },
            Self::ChanceProb => Domain {
                unit: Unit::Percent,
                bounds: (*CHANCE_PROBABILITY.start(), *CHANCE_PROBABILITY.end()),
                default: 1.0,
                fine: 5.0,
                coarse: 15.0,
                hint: "0.0..1.0 or 0%..100% (e.g. 50%)",
            },
            Self::ArpRate => Domain {
                unit: Unit::Multiplier,
                bounds: (*ARP_RATE.start() as f32, *ARP_RATE.end() as f32),
                default: 1.0,
                fine: 1.0,
                coarse: 1.0,
                hint: "1..4 (e.g. 1, ×2)",
            },
            Self::RangeLow | Self::RangeHigh => Domain {
                unit: Unit::MidiNote,
                bounds: (0.0, 127.0),
                default: if matches!(self, Self::RangeLow) {
                    36.0
                } else {
                    84.0
                },
                fine: 1.0,
                coarse: 12.0,
                hint: "MIDI 0–127 or note name (e.g. C3, F#4)",
            },
            Self::DegreeOffset => Domain {
                unit: Unit::Degrees,
                bounds: (*DEGREE_OFFSET.start() as f32, *DEGREE_OFFSET.end() as f32),
                default: 0.0,
                fine: 1.0,
                coarse: 7.0,
                hint: "scale degrees (-63..+63, e.g. -7, +2)",
            },
            Self::NotesVel => Domain {
                unit: Unit::Percent,
                bounds: (0.0, 1.0),
                default: DEFAULT_VELOCITY,
                fine: 5.0,
                coarse: 15.0,
                hint: "0.0..1.0 or 0%..100% (e.g. 80%)",
            },
            Self::NotesGate => Domain {
                unit: Unit::Gate,
                bounds: (MIN_GATE_STEPS, MAX_GATE_STEPS),
                default: DEFAULT_GATE,
                fine: 1.15,
                coarse: 1.5,
                hint: "16th-note steps (0.05..64, e.g. 0.75, 2)",
            },
        }
    }
}

impl VoiceSlotParam {
    const fn domain(self) -> Domain {
        match self {
            Self::Transpose => Domain::TRANSPOSE,
            Self::Dynamics => Domain::DYNAMICS,
            Self::Feel => Domain::SWING,
        }
    }
}

impl ConductorSlotParam {
    const fn domain(self) -> Domain {
        match self {
            Self::Tempo => Domain {
                unit: Unit::Tempo,
                bounds: (MIN_TEMPO_BPM as f32, MAX_TEMPO_BPM as f32),
                default: DEFAULT_PROJECT_BPM as f32,
                fine: 1.0,
                coarse: 10.0,
                hint: "BPM (20..300, e.g. 128, 128bpm)",
            },
            Self::Feel => Domain::SWING,
        }
    }
}

// Each address family exposes the same operations without allowing an implementation
// to override the domain's validation, stepping or unit conversion.
macro_rules! score_operations {
    ($($family:ty),+) => {$(
        impl $family {
            pub const fn bounds(self) -> (f32, f32) { self.domain().bounds }
            pub const fn default_native(self) -> f32 { self.domain().default }
            pub const fn units_hint(self) -> &'static str { self.domain().hint }
            pub(super) const fn taper(self) -> ParamTaper { self.domain().taper() }
            pub const fn is_integer(self) -> bool { matches!(self.taper(), ParamTaper::Discrete) }
            pub fn normalize(self, native: f32) -> f32 { self.domain().normalize(native) }
            pub fn denormalize(self, norm: f32) -> f32 { self.domain().denormalize(norm) }
            pub fn validate_native(self, value: f32) -> Result<()> {
                self.domain().validate(value, self.label())
            }
            pub fn parse_native(self, raw: &str) -> Result<f32> {
                self.domain().parse(raw, self.label())
            }
            pub fn format_native(self, native: f32) -> String { self.domain().format(native, false) }
            pub fn format_compact_dial(self, native: f32) -> String { self.domain().format(native, true) }
            pub fn format_normalized(self, norm: f32) -> String { self.format_native(self.denormalize(norm)) }
            pub fn nudge_native(self, current: f32, dir: i8, coarse: bool) -> f32 {
                self.domain().nudge(current, dir, coarse)
            }
        }
    )+};
}
score_operations!(NodeParam, VoiceSlotParam, ConductorSlotParam);
