//! Every addressable parameter of a project: what it is, where it lives, and how its value is described.
use cadence_sound::mixer::CompiledMixerTarget;
use cadence_sound::filter_patterns::FilterGrooveCatalog;
use cadence_sound::rack::types::InPort;
use cadence_sound::control::InstrumentParam;
use cadence_dsp::gain::MAX_CHANNEL_GAIN;
use cadence_sound::mixer::MixerParamTarget;
use cadence_sound::rack::modules::ModuleKindTag;
use cadence_sound::mixer::OutParam;
use cadence_sound::mixer::OutStrip;
use cadence_sound::mixer::RackModLink;
use cadence_sound::mixer::RackRef;
use anyhow::Result;
use cadence_sound::rack::modules::SamplerModule;
use anyhow::bail;
use cadence_sound::rack::modules::cable_amount_range;
use cadence_sound::rack::modules::cable_default_amount;
use cadence_sound::rack::modules::cable_units_hint;
use cadence_sound::rack::modules::denormalize_cable_amount;
use anyhow::ensure;
use cadence_sound::rack::modules::format_cable_amount;
use cadence_sound::rack::modules::format_compact_cable_amount;
use cadence_notation::units::format_compact_db;
use cadence_notation::units::format_compact_pan;
use cadence_notation::units::format_pan;
use cadence_dsp::math::lin_to_db;
use cadence_sound::rack::modules::normalize_cable_amount;
use cadence_sound::rack::modules::nudge_cable_amount;
use cadence_sound::rack::modules::parse_cable_amount;
use cadence_notation::units::parse_channel_gain;
use cadence_notation::units::parse_pan;
use cadence_notation::units::parse_percent;
use crate::params::ConductorSlotParam;
use crate::params::NodeParam;
use crate::params::VoiceSlotParam;
use cadence_sound::mixer::EffectParam;
use cadence_sound::rack::params::ModuleParam;
use cadence_sound::rack::params::RackParam;
use cadence_sound::rack::params::ZoneParam;

mod score;

/// Dispatch and persistence class of a [`ParamRef`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AddressClass {
    /// Sound-only parameter (rack, mixer, effect): heard at once without score recompilation.
    Sound,
    /// Score-level parameter (node transform parameter, lane voice slot, conductor tempo/feel):
    /// alters evaluated events and recompiles on the edit boundary.
    Score,
    /// Structural parameter (changes voice topology, node period, or node type): edit-only.
    Structural,
}

cadence_notation::define_choice_enum! {
    /// Addressable scalar parameters on musical transform [`crate::material::Node`]s.
    pub enum NodeParam {
        Transpose => ("transpose", "Transpose", ["semitones", "semi", "st"]),
        Velocity => ("velocity", "Velocity", ["vel", "scale", "velocity_scale"]),
        SwingAmount => ("swing_amount", "Swing", ["swing", "amount"]),
        RatchetCount => ("ratchet_count", "Ratchet", ["ratchet", "count"]),
        ShiftSteps => ("shift_steps", "Shift", ["shift", "steps"]),
        ChanceProb => ("chance_prob", "Chance", ["chance", "probability", "prob"]),
        ArpRate => ("arp_rate", "Arp Rate", ["arp", "rate"]),
        RangeLow => ("range_low", "Range Low", ["low", "low_midi"]),
        RangeHigh => ("range_high", "Range High", ["high", "high_midi"]),
        DegreeOffset => ("degree_offset", "Degree Offset", ["degree", "offset"]),
        NotesVel => ("notes_vel", "Notes Velocity", ["note_vel", "notes_velocity"]),
        NotesGate => ("notes_gate", "Notes Gate", ["note_gate", "gate"]),
    }
}

cadence_notation::define_choice_enum! {
    /// Addressable voice-level context slots on a [`crate::material::Lane`] (or placement).
    pub enum VoiceSlotParam {
        Transpose => ("transpose", "Transpose", ["semitones", "semi", "st"]),
        Dynamics => ("dynamics", "Dynamics", ["dyn", "velocity", "vel", "scale", "velocity_scale"]),
        Feel => ("feel", "Feel", ["swing"]),
    }
}

cadence_notation::define_choice_enum! {
    /// Addressable conductor-level context slots on the Song or a [`crate::material::Section`].
    pub enum ConductorSlotParam {
        Tempo => ("tempo", "Tempo", ["bpm"]),
        Feel => ("feel", "Feel", ["swing"]),
    }
}

/// Closed universal identifier for every addressable domain entity in a Cadence [`crate::material::Project`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntityRef {
    Song,
    Section(u64),
    Instance(u64),
    Node(u64),
    Lane(u64),
    Placement(u64),
    Rack(RackRef),
    Zone { rack: u64, zone: u16 },
    Module { rack: u64, zone: u16, module: u16 },
    Cable { rack: u64, zone: u16, cable: u16 },
    Effect(u64),
    RackMod { rack: RackRef, modulator: u16 },
    RackModLink { rack: RackRef, link: u16 },
    Send { rack: RackRef, target: u64 },
    Duck(u64),
    Modulation(u64),
    Macro(u8),
}

impl EntityRef {
    /// Short uppercase category badge for this entity.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Song => "SONG",
            Self::Section(_) => "SEC",
            Self::Instance(_) => "INST",
            Self::Node(_) => "NODE",
            Self::Lane(_) => "LANE",
            Self::Placement(_) => "PL",
            Self::Rack(_) => "RACK",
            Self::Zone { .. } => "ZONE",
            Self::Module { .. } | Self::RackMod { .. } => "MOD",
            Self::Cable { .. } => "CABLE",
            Self::Effect(_) => "FX",
            Self::RackModLink { .. } => "LINK",
            Self::Send { .. } => "SEND",
            Self::Duck(_) => "DUCK",
            Self::Modulation(_) => "LNK",
            Self::Macro(_) => "MACRO",
        }
    }
}

/// Semantic target category for any [`ParamRef`] (parameter badges, macro target accents,
/// and bind-target prompts).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParamTargetKind {
    Rack,
    Zone,
    Module,
    Cable,
    Effect,
    Out,
    Send,
    Macro,
    Node,
    Lane,
    Placement,
    Song,
    Section,
}

impl ParamTargetKind {
    /// All parameter target kinds in canonical display order.
    pub const ALL: [Self; 13] = [
        Self::Rack,
        Self::Zone,
        Self::Module,
        Self::Cable,
        Self::Effect,
        Self::Out,
        Self::Send,
        Self::Macro,
        Self::Node,
        Self::Lane,
        Self::Placement,
        Self::Song,
        Self::Section,
    ];

    /// Short uppercase badge label rendered in Macro strips and parameter prompts.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Rack => "RACK",
            Self::Zone => "ZONE",
            Self::Module => "MOD",
            Self::Cable => "CABLE",
            Self::Effect => "FX",
            Self::Out => "OUT",
            Self::Send => "SEND",
            Self::Macro => "MACRO",
            Self::Node => "NODE",
            Self::Lane => "LANE",
            Self::Placement => "PL",
            Self::Song => "SONG",
            Self::Section => "SEC",
        }
    }
}

/// Parameter taper / mapping law between native and normalized (`0.0..=1.0`) space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParamTaper {
    Linear,
    Logarithmic,
    Fader,
    Discrete,
    Division,
    Frame,
}

/// Orthogonal capability flags for any [`ParamSpec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ParamCaps {
    pub automatable: bool,
    pub discrete: bool,
    pub bipolar: bool,
    pub frame_based: bool,
    pub clearable: bool,
    pub multiplicative_mod: bool,
}

/// The extra information a parameter needs from its enclosing patch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ParamContext<'a> {
    Cable(ModuleKindTag, InPort),
    Sampler(&'a SamplerModule),
}

/// Authoritative single-point-of-truth parameter descriptor covering bounds, taper,
/// default value, capabilities, accepted text hints, normalization, formatting, compact
/// dial readouts, parsing, and native nudging across every [`ParamRef`] variant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamSpec<'a> {
    address: ParamRef,
    context: Option<ParamContext<'a>>,
    pub label: &'static str,
    pub badge: &'static str,
    min: f32,
    max: f32,
    pub default_native: f32,
    pub taper: ParamTaper,
    pub caps: ParamCaps,
    pub units_hint: &'static str,
}

impl<'a> ParamSpec<'a> {
    fn cable_target(self) -> Option<(ModuleKindTag, InPort)> {
        match self.context {
            Some(ParamContext::Cable(kind, port)) => Some((kind, port)),
            _ => None,
        }
    }

    fn sampler(self) -> Option<(ModuleParam, cadence_sound::rack::SamplerParams)> {
        match (self.address, self.context) {
            (ParamRef::Module { param, .. }, Some(ParamContext::Sampler(smp))) => {
                Some((param, smp.params()))
            }
            _ => None,
        }
    }

    pub const fn address(self) -> ParamRef {
        self.address
    }

    pub const fn bounds(self) -> (f32, f32) {
        (self.min, self.max)
    }

    /// Construct a [`ParamSpec`] from an address and optional resolved context
    /// and native default. Prefer [`crate::material::Project::param_spec`]
    /// when a [`crate::material::Project`] is available.
    pub(crate) fn from_address(
        address: ParamRef,
        context: Option<ParamContext<'a>>,
        default_override: Option<f32>,
    ) -> Self {
        let label = address.short_label();
        let badge = address.badge();
        let caps = ParamCaps {
            automatable: address.is_automatable(),
            discrete: address.is_discrete(),
            bipolar: address.is_bipolar(),
            frame_based: address.is_frame_based(),
            clearable: address.is_clearable(),
            multiplicative_mod: address.is_out_gain(),
        };

        let ((min, max), base_default, taper, units_hint) = match address {
            ParamRef::Rack { param, .. } => (
                param.range(),
                param.default_native(),
                if param == RackParam::Cutoff {
                    ParamTaper::Logarithmic
                } else {
                    ParamTaper::Linear
                },
                param.units_hint(),
            ),
            ParamRef::Zone { param, .. } => (
                param.range(),
                param.default_native(),
                if param.is_discrete() {
                    ParamTaper::Discrete
                } else {
                    ParamTaper::Linear
                },
                param.units_hint(),
            ),
            ParamRef::Module { param, .. } | ParamRef::RackMod { param, .. } => (
                param.range(),
                0.0,
                module_param_taper(param),
                param.units_hint(),
            ),
            ParamRef::Cable { .. } => {
                if let Some(ParamContext::Cable(to_kind, to_port)) = context {
                    let (lo, hi) = cable_amount_range(to_kind, to_port);
                    (
                        (lo, hi),
                        cable_default_amount(to_kind, to_port),
                        ParamTaper::Linear,
                        cable_units_hint(to_kind, to_port),
                    )
                } else {
                    (
                        (-2.0, 2.0),
                        0.0,
                        ParamTaper::Linear,
                        "cable attenuverter amount (e.g. 100%, +50%, -0.5)",
                    )
                }
            }
            ParamRef::Out { param, .. } => {
                let def = OutStrip::default();
                match param {
                    OutParam::Gain => (
                        (0.0, MAX_CHANNEL_GAIN),
                        def.gain(),
                        ParamTaper::Fader,
                        "dB (-inf..+6.0 dB, e.g. 0, -3, -inf) or % (0%..200%)",
                    ),
                    OutParam::Pan => (
                        (-1.0, 1.0),
                        def.pan(),
                        ParamTaper::Linear,
                        "L50 / C / R50, -1..+1, or -100%..+100%",
                    ),
                }
            }
            ParamRef::Send { .. } | ParamRef::Macro { .. } => {
                ((0.0, 1.0), 0.0, ParamTaper::Linear, "0–100%")
            }
            ParamRef::Effect { param, .. } => (
                param.range(),
                param.range().0,
                if param.is_logarithmic() {
                    ParamTaper::Logarithmic
                } else if param.is_discrete() {
                    ParamTaper::Discrete
                } else {
                    ParamTaper::Linear
                },
                param.units_hint(),
            ),
            ParamRef::RackModLink { .. } => (
                (-1.0, 1.0),
                0.0,
                ParamTaper::Linear,
                "-100%..+100% or -1..+1 (e.g. +50%, -0.25)",
            ),
            ParamRef::Node { param, .. } => (
                param.bounds(),
                param.default_native(),
                param.taper(),
                param.units_hint(),
            ),
            ParamRef::Lane { slot, .. } | ParamRef::Placement { slot, .. } => (
                slot.bounds(),
                slot.default_native(),
                slot.taper(),
                slot.units_hint(),
            ),
            ParamRef::Song { slot } | ParamRef::Section { slot, .. } => (
                slot.bounds(),
                slot.default_native(),
                slot.taper(),
                slot.units_hint(),
            ),
        };

        Self {
            address,
            context,
            label,
            badge,
            min,
            max,
            default_native: default_override.unwrap_or(base_default),
            taper,
            caps,
            units_hint,
        }
    }

    /// Normalize a native-unit value into `0.0..=1.0`, returning `None` for frame-based
    /// `Sampler` parameters when `total_frames == 0` or `native` is non-finite.
    pub fn normalize(self, native: f32, total_frames: usize) -> Option<f32> {
        if let Some((param, mut sampler)) = self.sampler() {
            sampler.write_native(param, native).ok()?;
            return sampler.read_normalized(param, total_frames);
        }
        match self.address {
            ParamRef::Rack { param, .. } => Some(param.normalize(native)),
            ParamRef::Zone { param, .. } => Some(param.normalize(native)),
            ParamRef::Module { param, .. } => param.normalize_with_frames(native, total_frames),
            ParamRef::RackMod { param, .. } => param.normalize_with_frames(native, 0),
            ParamRef::Cable { .. } => match self.cable_target() {
                Some((kind, port)) => Some(normalize_cable_amount(kind, port, native)),
                None => Some(if native.is_finite() {
                    ((native - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
                } else {
                    0.5
                }),
            },
            ParamRef::Out { param, .. } => Some(param.normalize(native)),
            ParamRef::Send { .. } | ParamRef::Macro { .. } => Some(if native.is_finite() {
                native.clamp(0.0, 1.0)
            } else {
                0.0
            }),
            ParamRef::Effect { param, .. } => Some(param.normalize(native)),
            ParamRef::RackModLink { .. } => Some(RackModLink::normalize_amount(native)),
            ParamRef::Node { param, .. } => Some(param.normalize(native)),
            ParamRef::Lane { slot, .. } | ParamRef::Placement { slot, .. } => {
                Some(slot.normalize(native))
            }
            ParamRef::Song { slot } | ParamRef::Section { slot, .. } => {
                Some(slot.normalize(native))
            }
        }
    }

    /// Denormalize a `0.0..=1.0` value into native units, returning `None` for frame-based
    /// `Sampler` parameters when `total_frames == 0`.
    pub fn denormalize(self, norm: f32, total_frames: usize) -> Option<f32> {
        if let Some((param, mut sampler)) = self.sampler() {
            if !sampler.write_normalized(param, norm, total_frames) {
                return None;
            }
            return sampler.read_native(param);
        }
        match self.address {
            ParamRef::Rack { param, .. } => Some(param.denormalize(norm)),
            ParamRef::Zone { param, .. } => Some(param.denormalize(norm)),
            ParamRef::Module { param, .. } => param.denormalize_with_frames(norm, total_frames),
            ParamRef::RackMod { param, .. } => param.denormalize_with_frames(norm, 0),
            ParamRef::Cable { .. } => match self.cable_target() {
                Some((kind, port)) => Some(denormalize_cable_amount(kind, port, norm)),
                None => {
                    let n = if norm.is_finite() {
                        norm.clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    Some((self.min + n * (self.max - self.min)).clamp(self.min, self.max))
                }
            },
            ParamRef::Out { param, .. } => Some(param.denormalize(norm)),
            ParamRef::Send { .. } | ParamRef::Macro { .. } => Some(if norm.is_finite() {
                norm.clamp(0.0, 1.0)
            } else {
                0.0
            }),
            ParamRef::Effect { param, .. } => Some(param.denormalize(norm)),
            ParamRef::RackModLink { .. } => Some(RackModLink::denormalize_amount(norm)),
            ParamRef::Node { param, .. } => Some(param.denormalize(norm)),
            ParamRef::Lane { slot, .. } | ParamRef::Placement { slot, .. } => {
                Some(slot.denormalize(norm))
            }
            ParamRef::Song { slot } | ParamRef::Section { slot, .. } => {
                Some(slot.denormalize(norm))
            }
        }
    }

    /// Validate that `native` is finite and legal in this parameter's domain.
    pub fn validate_native(self, native: f32) -> Result<()> {
        match self.address {
            ParamRef::Rack { param, .. } => param.validate_native(native),
            ParamRef::Zone { param, .. } => param.validate_native(native),
            ParamRef::Module { param, .. } | ParamRef::RackMod { param, .. } => {
                param.validate_native(native)
            }
            ParamRef::Cable { .. }
            | ParamRef::Out { .. }
            | ParamRef::Send { .. }
            | ParamRef::RackModLink { .. }
            | ParamRef::Macro { .. } => {
                ensure!(
                    native.is_finite() && (self.min..=self.max).contains(&native),
                    "{} must be finite and within {}..={}",
                    self.label,
                    self.min,
                    self.max
                );
                Ok(())
            }
            ParamRef::Effect { param, .. } => param.validate_native(native),
            ParamRef::Node { param, .. } => param.validate_native(native),
            ParamRef::Lane { slot, .. } | ParamRef::Placement { slot, .. } => {
                slot.validate_native(native)
            }
            ParamRef::Song { slot } | ParamRef::Section { slot, .. } => {
                slot.validate_native(native)
            }
        }
    }

    /// Parse human-entered text into a validated native-unit value.
    pub fn parse(self, raw: &str, grooves: &FilterGrooveCatalog) -> Result<f32> {
        match self.address {
            ParamRef::Rack { param, .. } => param.parse_value_native(raw),
            ParamRef::Zone { param, .. } => param.parse_value_native(raw),
            ParamRef::Module { param, .. } | ParamRef::RackMod { param, .. } => {
                param.parse_value_native(raw)
            }
            ParamRef::Cable { .. } => match self.cable_target() {
                Some((kind, port)) => parse_cable_amount(kind, port, raw),
                None => bail!("Cable target not found"),
            },
            ParamRef::Out {
                param: OutParam::Gain,
                ..
            } => parse_channel_gain(raw),
            ParamRef::Out {
                param: OutParam::Pan,
                ..
            } => parse_pan(raw),
            ParamRef::Send { .. } | ParamRef::Macro { .. } => parse_percent(raw),
            ParamRef::Effect { param, .. } => param.parse_value_native(raw, grooves),
            ParamRef::RackModLink { .. } => RackModLink::parse_amount(raw),
            ParamRef::Node { param, .. } => param.parse_native(raw),
            ParamRef::Lane { slot, .. } | ParamRef::Placement { slot, .. } => {
                slot.parse_native(raw)
            }
            ParamRef::Song { slot } | ParamRef::Section { slot, .. } => slot.parse_native(raw),
        }
    }

    /// Format a native-unit value for human display (inspectors, status bar, exact-entry headers).
    pub fn format(self, native: f32, total_frames: usize, grooves: &FilterGrooveCatalog) -> String {
        if let Some((param, mut sampler)) = self.sampler() {
            if sampler.write_native(param, native).is_ok() {
                if let Some(text) = sampler.format_param(param, total_frames) {
                    return text;
                }
            }
        }
        match self.address {
            ParamRef::Rack { param, .. } => param.format_native(native),
            ParamRef::Zone { param, .. } => param.format_native(native),
            ParamRef::Module { param, .. } => param.format_native(native, total_frames),
            ParamRef::RackMod { param, .. } => param.format_native(native, 0),
            ParamRef::Cable { .. } => match self.cable_target() {
                Some((kind, port)) => format_cable_amount(kind, port, native),
                None => format!("{:+.0}%", native * 100.0),
            },
            ParamRef::Out {
                param: OutParam::Gain,
                ..
            } => cadence_dsp::gain::format_gain_db(native),
            ParamRef::Out {
                param: OutParam::Pan,
                ..
            } => format_pan(native),
            ParamRef::Send { .. } | ParamRef::Macro { .. } => {
                format!("{:.0}%", native.clamp(self.min, self.max) * 100.0)
            }
            ParamRef::Effect { param, .. } => param.format_native(native, grooves),
            ParamRef::RackModLink { .. } => {
                format!("{:+.0}%", native.clamp(self.min, self.max) * 100.0)
            }
            ParamRef::Node { param, .. } => param.format_native(native),
            ParamRef::Lane { slot, .. } | ParamRef::Placement { slot, .. } => {
                slot.format_native(native)
            }
            ParamRef::Song { slot } | ParamRef::Section { slot, .. } => slot.format_native(native),
        }
    }

    /// Format a normalized `0.0..=1.0` value in native display units.
    pub fn format_normalized(
        self,
        norm: f32,
        total_frames: usize,
        grooves: &FilterGrooveCatalog,
    ) -> String {
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if let ParamRef::Module { param, .. } = self.address {
            if param.is_frame_based() && total_frames == 0 {
                return param.format_normalized(n, 0);
            }
        }
        match self.denormalize(n, total_frames) {
            Some(native) => self.format(native, total_frames, grooves),
            None => format!("{:.0}%", n * 100.0),
        }
    }

    /// Format a compact centered readout directly from native units for 270° rotary dials
    /// without re-parsing formatted strings.
    pub fn format_compact_dial(
        self,
        native: f32,
        total_frames: usize,
        grooves: &FilterGrooveCatalog,
    ) -> String {
        match self.address {
            ParamRef::Rack { param, .. } => param.format_compact_dial(native),
            ParamRef::Zone { param, .. } => param.format_compact_dial(native),
            ParamRef::Module { param, .. } => param.format_compact_dial(native, total_frames),
            ParamRef::RackMod { param, .. } => param.format_compact_dial(native, 0),
            ParamRef::Cable { .. } => match self.cable_target() {
                Some((kind, port)) => format_compact_cable_amount(kind, port, native),
                None => format!("{:+.0}%", native * 100.0),
            },
            ParamRef::Out {
                param: OutParam::Gain,
                ..
            } => {
                if !native.is_finite() || native <= LIN_FLOOR_F32 {
                    "-inf".into()
                } else {
                    format_compact_db(lin_to_db(native))
                }
            }
            ParamRef::Out {
                param: OutParam::Pan,
                ..
            } => format_compact_pan(native),
            ParamRef::Send { .. } | ParamRef::Macro { .. } | ParamRef::RackModLink { .. } => {
                self.format(native, total_frames, grooves)
            }
            ParamRef::Effect { param, .. } => param.format_compact_dial_with(native, grooves),
            ParamRef::Node { param, .. } => param.format_compact_dial(native),
            ParamRef::Lane { slot, .. } | ParamRef::Placement { slot, .. } => {
                slot.format_compact_dial(native)
            }
            ParamRef::Song { slot } | ParamRef::Section { slot, .. } => {
                slot.format_compact_dial(native)
            }
        }
    }

    /// Step a native value by one fine/coarse parameter-native increment.
    pub fn nudge_native(
        self,
        current: f32,
        dir: i8,
        coarse: bool,
        total_frames: usize,
        grooves: &FilterGrooveCatalog,
    ) -> f32 {
        if let Some((param, mut sampler)) = self.sampler() {
            return sampler
                .write_native(param, current)
                .and_then(|_| sampler.nudge_param(param, dir, coarse, total_frames))
                .unwrap_or(current);
        }
        match self.address {
            ParamRef::Rack { param, .. } => param.nudge_native(current, dir, coarse),
            ParamRef::Zone { param, .. } => param.nudge_native(current, dir, coarse),
            ParamRef::Module { param, .. } | ParamRef::RackMod { param, .. } => {
                param.nudge_native(current, dir, coarse)
            }
            ParamRef::Cable { .. } => match self.cable_target() {
                Some((kind, port)) => nudge_cable_amount(kind, port, current, dir, coarse),
                None => {
                    let step = if coarse { 0.1 } else { 0.02 };
                    (current + f32::from(dir) * step).clamp(self.min, self.max)
                }
            },
            ParamRef::Out {
                param: OutParam::Gain,
                ..
            } => {
                let delta_db = f32::from(dir) * if coarse { 3.0 } else { 1.0 };
                cadence_dsp::gain::nudge_channel_gain_db(current, delta_db)
            }
            ParamRef::Out {
                param: OutParam::Pan,
                ..
            } => nudge_quantized(current, dir, 100.0, 1.0, 10.0, coarse).clamp(self.min, self.max),
            ParamRef::Effect { param, .. } => param.nudge_native(current, dir, coarse, grooves),
            ParamRef::Send { .. } | ParamRef::Macro { .. } | ParamRef::RackModLink { .. } => {
                nudge_quantized(current, dir, 100.0, 1.0, 5.0, coarse).clamp(self.min, self.max)
            }
            ParamRef::Node { param, .. } => param.nudge_native(current, dir, coarse),
            ParamRef::Lane { slot, .. } | ParamRef::Placement { slot, .. } => {
                slot.nudge_native(current, dir, coarse)
            }
            ParamRef::Song { slot } | ParamRef::Section { slot, .. } => {
                slot.nudge_native(current, dir, coarse)
            }
        }
    }

    /// Step a normalized `0.0..=1.0` value by `dir` fine/coarse parameter-native increments.
    pub fn nudge_normalized(
        self,
        current_norm: f32,
        dir: i32,
        coarse: bool,
        total_frames: usize,
        grooves: &FilterGrooveCatalog,
    ) -> f32 {
        let mut norm = if current_norm.is_finite() {
            current_norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if dir == 0 {
            return norm;
        }
        let step_dir: i8 = if dir > 0 { 1 } else { -1 };
        let steps = dir.unsigned_abs().min(64);
        if let Some((param, mut sampler)) = self.sampler() {
            if sampler.write_normalized(param, norm, total_frames) {
                for _ in 0..steps {
                    if sampler
                        .nudge_param(param, step_dir, coarse, total_frames)
                        .is_err()
                    {
                        break;
                    }
                }
                return sampler.read_normalized(param, total_frames).unwrap_or(norm);
            }
        }
        for _ in 0..steps {
            let Some(cur_native) = self.denormalize(norm, total_frames) else {
                let delta = if coarse { 0.10 } else { 0.02 };
                return (norm + dir as f32 * delta).clamp(0.0, 1.0);
            };
            let next_native =
                self.nudge_native(cur_native, step_dir, coarse, total_frames, grooves);
            let Some(next_norm) = self.normalize(next_native, total_frames) else {
                break;
            };
            norm = next_norm.clamp(0.0, 1.0);
        }
        norm
    }
}

fn module_param_taper(param: ModuleParam) -> ParamTaper {
    if param.is_frame_based() {
        ParamTaper::Frame
    } else if param.is_division() {
        ParamTaper::Division
    } else if param.is_logarithmic() {
        ParamTaper::Logarithmic
    } else if param.is_discrete() {
        ParamTaper::Discrete
    } else {
        ParamTaper::Linear
    }
}

/// Unified native-value parameter address for `Edit::SetParam`, `Modulation`s,
/// Macros, section values, MIDI Learn, live values, and UI controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParamRef {
    Rack {
        rack: u64,
        param: RackParam,
    },
    Zone {
        rack: u64,
        zone: u16,
        param: ZoneParam,
    },
    Module {
        rack: u64,
        zone: u16,
        module: u16,
        param: ModuleParam,
    },
    Cable {
        rack: u64,
        zone: u16,
        cable: u16,
    },
    Out {
        rack: RackRef,
        param: OutParam,
    },
    Send {
        rack: RackRef,
        target: u64,
    },
    Effect {
        device: u64,
        param: EffectParam,
    },
    RackMod {
        rack: RackRef,
        modulator: u16,
        param: ModuleParam,
    },
    RackModLink {
        rack: RackRef,
        link: u16,
    },
    Macro {
        index: u8,
    },
    Node {
        node: u64,
        param: NodeParam,
    },
    Lane {
        lane: u64,
        slot: VoiceSlotParam,
    },
    Placement {
        placement: u64,
        slot: VoiceSlotParam,
    },
    Song {
        slot: ConductorSlotParam,
    },
    Section {
        section: u64,
        slot: ConductorSlotParam,
    },
}

impl ParamRef {
    #[inline]
    pub fn from_voice(rack: u64, param: InstrumentParam) -> Self {
        match param {
            InstrumentParam::Rack { param } => Self::Rack { rack, param },
            InstrumentParam::Zone { zone, param } => Self::Zone { rack, zone, param },
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => Self::Module {
                rack,
                zone,
                module,
                param,
            },
            InstrumentParam::Cable { zone, cable } => Self::Cable { rack, zone, cable },
        }
    }

    #[inline]
    pub fn as_voice(self) -> Option<(u64, InstrumentParam)> {
        match self {
            Self::Rack { rack, param } => Some((rack, InstrumentParam::Rack { param })),
            Self::Zone { rack, zone, param } => Some((rack, InstrumentParam::Zone { zone, param })),
            Self::Module {
                rack,
                zone,
                module,
                param,
            } => Some((
                rack,
                InstrumentParam::Module {
                    zone,
                    module,
                    param,
                },
            )),
            Self::Cable { rack, zone, cable } => {
                Some((rack, InstrumentParam::Cable { zone, cable }))
            }
            Self::Out { .. }
            | Self::Send { .. }
            | Self::Effect { .. }
            | Self::RackMod { .. }
            | Self::RackModLink { .. }
            | Self::Macro { .. }
            | Self::Node { .. }
            | Self::Lane { .. }
            | Self::Placement { .. }
            | Self::Song { .. }
            | Self::Section { .. } => None,
        }
    }

    /// Static dispatch class of this address without inspecting macro bindings.
    /// For `ParamRef::Macro`, call `Project::address_class` so macros bound to
    /// score addresses classify as `AddressClass::Score`.
    #[inline]
    pub fn static_class(self) -> AddressClass {
        match self {
            Self::Rack { .. } | Self::Zone { .. } | Self::Module { .. } | Self::Cable { .. } => {
                if self.is_automatable() {
                    AddressClass::Sound
                } else {
                    AddressClass::Structural
                }
            }
            Self::Out { .. }
            | Self::Send { .. }
            | Self::Effect { .. }
            | Self::RackMod { .. }
            | Self::RackModLink { .. }
            | Self::Macro { .. } => AddressClass::Sound,
            Self::Node { .. }
            | Self::Lane { .. }
            | Self::Placement { .. }
            | Self::Song { .. }
            | Self::Section { .. } => AddressClass::Score,
        }
    }

    /// True for `ParamRef::Out { param: OutParam::Gain, .. }`.
    /// Direct modulations targeting Out gain multiply with the fader and duck
    /// (`CompiledMixerTarget::OutGainScale`) rather than replacing the fader trim.
    #[inline]
    pub fn is_out_gain(self) -> bool {
        matches!(
            self,
            Self::Out {
                param: OutParam::Gain,
                ..
            }
        )
    }

    /// Whether this parameter can be modulated, bound to Macros, or recorded via MIDI CC/Learn.
    pub fn is_automatable(self) -> bool {
        match self.as_voice() {
            Some((_, p)) => p.is_automatable(),
            None => true,
        }
    }

    /// Short human-readable parameter name without parent entity prefix.
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Rack { param, .. } => param.label(),
            Self::Zone { param, .. } => param.label(),
            Self::Module { param, .. } => param.label(),
            Self::Cable { .. } => "Cable Amount",
            Self::Out { param, .. } => param.label(),
            Self::Send { .. } => "Send",
            Self::Effect { param, .. } => param.label(),
            Self::RackMod { param, .. } => param.label(),
            Self::RackModLink { .. } => "Mod Depth",
            Self::Macro { .. } => "Macro",
            Self::Node { param, .. } => param.label(),
            Self::Lane { slot, .. } | Self::Placement { slot, .. } => slot.label(),
            Self::Song { slot } | Self::Section { slot, .. } => slot.label(),
        }
    }

    /// Whether exact entry can clear the written slot to its inherited or default state.
    pub const fn is_clearable(self) -> bool {
        matches!(
            self,
            Self::Lane {
                slot: VoiceSlotParam::Feel,
                ..
            } | Self::Placement { .. }
                | Self::Section { .. }
                | Self::Song {
                    slot: ConductorSlotParam::Feel
                }
        )
    }

    /// True when this parameter quantizes to discrete integer/choice/boolean/division steps.
    pub fn is_discrete(self) -> bool {
        match self {
            Self::Rack { .. } => false,
            Self::Zone { param, .. } => param.is_discrete(),
            Self::Module { param, .. } => param.is_discrete(),
            Self::Cable { .. } | Self::Out { .. } | Self::Send { .. } | Self::Macro { .. } => false,
            Self::Song { slot } | Self::Section { slot, .. } => slot.is_integer(),
            Self::Effect { param, .. } => param.is_discrete(),
            Self::RackMod { param, .. } => param.is_discrete(),
            Self::RackModLink { .. } => false,
            Self::Node { param, .. } => param.is_integer(),
            Self::Lane { slot, .. } | Self::Placement { slot, .. } => slot.is_integer(),
        }
    }

    /// True when this parameter's domain is sample-frame-indexed (`SampleStart`, `SampleEnd`, `LoopStart`, `LoopEnd`).
    pub fn is_frame_based(self) -> bool {
        matches!(self, Self::Module { param, .. } if param.is_frame_based())
    }

    /// Owning [`EntityRef`] targeted by this parameter address.
    #[inline]
    pub const fn entity(self) -> EntityRef {
        match self {
            Self::Rack { rack, .. } => EntityRef::Rack(RackRef::Rack(rack)),
            Self::Zone { rack, zone, .. } => EntityRef::Zone { rack, zone },
            Self::Module {
                rack, zone, module, ..
            } => EntityRef::Module { rack, zone, module },
            Self::Cable { rack, zone, cable } => EntityRef::Cable { rack, zone, cable },
            Self::Out { rack, .. } => EntityRef::Rack(rack),
            Self::Send { rack, target } => EntityRef::Send { rack, target },
            Self::Effect { device, .. } => EntityRef::Effect(device),
            Self::RackMod {
                rack, modulator, ..
            } => EntityRef::RackMod { rack, modulator },
            Self::RackModLink { rack, link } => EntityRef::RackModLink { rack, link },
            Self::Macro { index } => EntityRef::Macro(index),
            Self::Node { node, .. } => EntityRef::Node(node),
            Self::Lane { lane, .. } => EntityRef::Lane(lane),
            Self::Placement { placement, .. } => EntityRef::Placement(placement),
            Self::Song { .. } => EntityRef::Song,
            Self::Section { section, .. } => EntityRef::Section(section),
        }
    }

    /// Semantic parameter target category for this address.
    #[inline]
    pub const fn target_kind(self) -> ParamTargetKind {
        match self {
            Self::Rack { .. } => ParamTargetKind::Rack,
            Self::Zone { .. } => ParamTargetKind::Zone,
            Self::Module { .. } | Self::RackMod { .. } => ParamTargetKind::Module,
            Self::Cable { .. } | Self::RackModLink { .. } => ParamTargetKind::Cable,
            Self::Effect { .. } => ParamTargetKind::Effect,
            Self::Out { .. } => ParamTargetKind::Out,
            Self::Send { .. } => ParamTargetKind::Send,
            Self::Macro { .. } => ParamTargetKind::Macro,
            Self::Node { .. } => ParamTargetKind::Node,
            Self::Lane { .. } => ParamTargetKind::Lane,
            Self::Placement { .. } => ParamTargetKind::Placement,
            Self::Song { .. } => ParamTargetKind::Song,
            Self::Section { .. } => ParamTargetKind::Section,
        }
    }

    /// Short uppercase category badge for this parameter address.
    #[inline]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Out { .. } => "OUT",
            _ => self.entity().badge(),
        }
    }

    /// True when this parameter's domain is symmetric around `0.0` (`norm == 0.5`),
    /// such as stereo pan, bipolar cable attenuverter, transpose, fine tune, asymmetry, or EQ band gain.
    pub fn is_bipolar(self) -> bool {
        let is_sym = |(lo, hi): (f32, f32)| lo < 0.0 && (lo + hi).abs() < 1e-4;
        match self {
            Self::Rack { param, .. } => is_sym(param.range()),
            Self::Zone { param, .. } => is_sym(param.range()),
            Self::Module { param, .. } => !param.is_frame_based() && is_sym(param.range()),
            Self::Cable { .. } => true,
            Self::Out { param, .. } => matches!(param, OutParam::Pan),
            Self::Send { .. } | Self::Macro { .. } => false,
            Self::Effect { param, .. } => !param.is_discrete() && is_sym(param.range()),
            Self::RackMod { param, .. } => !param.is_frame_based() && is_sym(param.range()),
            Self::RackModLink { .. } => true,
            Self::Node { param, .. } => is_sym(param.bounds()),
            Self::Lane { slot, .. } | Self::Placement { slot, .. } => is_sym(slot.bounds()),
            Self::Song { slot } | Self::Section { slot, .. } => is_sym(slot.bounds()),
        }
    }
}

impl From<MixerParamTarget> for ParamRef {
    #[inline]
    fn from(target: MixerParamTarget) -> Self {
        match target {
            MixerParamTarget::Out { rack, param } => Self::Out { rack, param },
            MixerParamTarget::Send { rack, target } => Self::Send { rack, target },
            MixerParamTarget::Device { device_id, param } => Self::Effect {
                device: device_id,
                param,
            },
            MixerParamTarget::RackMod {
                rack,
                modulator,
                param,
            } => Self::RackMod {
                rack,
                modulator,
                param,
            },
            MixerParamTarget::RackModLink { rack, link } => Self::RackModLink { rack, link },
        }
    }
}

/// A compiled automation target's normalized value, written the way its parameter is read.
pub fn format_compiled_target_normalized(
    target: CompiledMixerTarget,
    value: f32,
    grooves: &FilterGrooveCatalog,
) -> String {
    match target {
        CompiledMixerTarget::Param(target) => ParamSpec::from_address(ParamRef::from(target), None, None)
            .format_normalized(value, 0, grooves),
        CompiledMixerTarget::OutGainScale { .. } => {
            let sanitized = if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            };
            format!("{:.0}%", sanitized * 100.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_for_rack_resolves_explicit_paths_cables_pins_and_shorthand() {
        let synth = RackPatch::default_synth();
        let acid = RackPatch::acid_303();
        let sampler = RackPatch::default_sampler();

        // 1. Unambiguous single-zone shorthand resolves cleanly.
        assert_eq!(
            InstrumentParam::parse_for_rack("cutoff", &synth, true),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff
            })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("res", &synth, true),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Resonance
            })
        );
        // `decay` resolves to Amp Env (#4) via PanelPin / lifetime_envs.
        assert_eq!(
            InstrumentParam::parse_for_rack("decay", &synth, true),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 4,
                param: ModuleParam::Decay
            })
        );
        // Curated cable pin label (`env_mod`) resolves straight to cable #5!
        assert_eq!(
            InstrumentParam::parse_for_rack("env_mod", &acid, true),
            Some(InstrumentParam::Cable { zone: 1, cable: 5 })
        );
        // Explicit cable ref (`c5`, `z1.c5`, `z1.cable.5`) resolves cleanly.
        assert_eq!(
            InstrumentParam::parse_for_rack("c5", &acid, true),
            Some(InstrumentParam::Cable { zone: 1, cable: 5 })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("z1.cable.5", &acid, true),
            Some(InstrumentParam::Cable { zone: 1, cable: 5 })
        );
        // Explicit 2-part `<module>.<param>` and 3-part `<zone>.<module>.<param>`.
        assert_eq!(
            InstrumentParam::parse_for_rack("filter_env.decay", &synth, true),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 5,
                param: ModuleParam::Decay
            })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("z1.filter.cutoff", &synth, true),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff
            })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("rack.cutoff", &synth, true),
            Some(InstrumentParam::Rack {
                param: RackParam::Cutoff
            })
        );

        // 2. Non-automatable structural parameters are rejected when `require_automatable = true`,
        //    and accepted when `require_automatable = false`.
        assert_eq!(
            InstrumentParam::parse_for_rack("voice_mode", &synth, true),
            None
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("voice_mode", &synth, false),
            Some(InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::VoiceMode
            })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("sampler.loop_mode", &sampler, true),
            None
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("sampler.loop_mode", &sampler, false),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 1,
                param: ModuleParam::LoopMode
            })
        );

        // 3. ParamRef roundtrip & automatability parity.
        let addr = ParamRef::from_voice(7, InstrumentParam::Cable { zone: 1, cable: 5 });
        assert_eq!(
            addr.as_voice(),
            Some((7, InstrumentParam::Cable { zone: 1, cable: 5 }))
        );
        assert!(addr.is_automatable());
        assert!(!ParamRef::Zone {
            rack: 7,
            zone: 1,
            param: ZoneParam::VoiceMode,
        }
        .is_automatable());
    }

    #[test]
    fn parse_channel_gain_accepts_db_percent_and_rejects_out_of_range() {
        assert_eq!(parse_channel_gain("-inf").unwrap(), 0.0);
        assert_eq!(parse_channel_gain("-infdb").unwrap(), 0.0);
        assert_eq!(parse_channel_gain("-INF dB").unwrap(), 0.0);
        assert_eq!(parse_channel_gain("0").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("0.0").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("+0").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("-0.0").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("0dB").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("+0.0 dB").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("-0.0 dB").unwrap(), 1.0);
        assert!((parse_channel_gain("-3").unwrap() - db_to_lin(-3.0)).abs() < 1e-6);
        assert!((parse_channel_gain("-6").unwrap() - db_to_lin(-6.0)).abs() < 1e-6);
        assert!((parse_channel_gain("-60").unwrap() - 0.001).abs() < 1e-6);
        assert!((parse_channel_gain("+3.5").unwrap() - db_to_lin(3.5)).abs() < 1e-6);
        assert!((parse_channel_gain("+6").unwrap() - db_to_lin(6.0)).abs() < 1e-6);
        assert!((parse_channel_gain("6.0").unwrap() - db_to_lin(6.0)).abs() < 1e-6);
        assert!((parse_channel_gain("+6dB").unwrap() - db_to_lin(6.0)).abs() < 1e-6);
        assert!((parse_channel_gain("+6.02 dB").unwrap() - db_to_lin(6.02)).abs() < 1e-6);
        assert!((parse_channel_gain("+6.0206 dB").unwrap() - MAX_CHANNEL_GAIN).abs() < 1e-6);
        assert!((parse_channel_gain("+3.5 dB").unwrap() - db_to_lin(3.5)).abs() < 1e-6);
        assert!((parse_channel_gain("-6dB").unwrap() - db_to_lin(-6.0)).abs() < 1e-6);
        assert!((parse_channel_gain("-60 dB").unwrap() - 0.001).abs() < 1e-6);
        assert_eq!(parse_channel_gain("0%").unwrap(), 0.0);
        assert!((parse_channel_gain("50%").unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(parse_channel_gain("100%").unwrap(), 1.0);
        assert!((parse_channel_gain("150%").unwrap() - 1.5).abs() < 1e-6);
        assert_eq!(parse_channel_gain("200%").unwrap(), 2.0);

        for bad in [
            "", "abc", "db", "6.021", "+6.1", "+6.1dB", "+6.5 dB", "+7", "+7dB", "-5%", "201%",
            "NaN", "inf", "+inf", "inf dB", "NaN dB", "NaN%", "-inf%",
        ] {
            let err = parse_channel_gain(bad).unwrap_err().to_string();
            assert!(
                err.contains("-inf..+6.0 dB"),
                "expected clear range error for '{bad}', got: {err}"
            );
        }
    }

    #[test]
    fn parse_pan_accepts_center_lr_percent_and_decimal_and_rejects_invalid() {
        assert_eq!(parse_pan("C").unwrap(), 0.0);
        assert_eq!(parse_pan("center").unwrap(), 0.0);
        assert_eq!(parse_pan("CENTER").unwrap(), 0.0);
        assert_eq!(parse_pan("L0").unwrap(), 0.0);
        assert_eq!(parse_pan("R0%").unwrap(), 0.0);
        assert_eq!(parse_pan("0").unwrap(), 0.0);
        assert_eq!(parse_pan("-0.0").unwrap(), 0.0);
        assert!((parse_pan("L50").unwrap() + 0.5).abs() < 1e-6);
        assert!((parse_pan("R50").unwrap() - 0.5).abs() < 1e-6);
        assert!((parse_pan("l25%").unwrap() + 0.25).abs() < 1e-6);
        assert!((parse_pan("R100%").unwrap() - 1.0).abs() < 1e-6);
        assert!((parse_pan("-0.5").unwrap() + 0.5).abs() < 1e-6);
        assert!((parse_pan("+0.5").unwrap() - 0.5).abs() < 1e-6);
        assert!((parse_pan("-50%").unwrap() + 0.5).abs() < 1e-6);
        assert!((parse_pan("+75%").unwrap() - 0.75).abs() < 1e-6);

        for bad in [
            "", "abc", "1.5", "-1.1", "105%", "-101%", "L150", "R120%", "L-10", "R-5", "NaN",
            "inf", "-inf", "LNaN", "Rinf",
        ] {
            assert!(
                parse_pan(bad).is_err(),
                "expected parse_pan to reject '{bad}'"
            );
        }
    }

    #[test]
    fn choice_enum_contract_covers_slug_label_aliases_clamping_and_wrapping_cycle() {
        fn assert_choice_contract<T: ChoiceEnum + std::fmt::Debug>() {
            let n = T::ALL.len();
            assert!(n > 0);
            for (i, &v) in T::ALL.iter().enumerate() {
                assert_eq!(v.to_index(), i);
                assert_eq!(T::from_index(i), v);
                assert_eq!(T::parse(v.slug()), Some(v));
                assert_eq!(T::parse(&v.slug().to_ascii_uppercase()), Some(v));
                assert_eq!(T::parse(v.label()), Some(v));
                assert_eq!(v.cycle(n as i32), v);
                assert_eq!(v.cycle(-(n as i32)), v);
                assert_eq!(v.cycle(1).cycle(-1), v);
            }
            // Clamping semantics on out-of-range index.
            assert_eq!(T::from_index(n + 99), T::ALL[n - 1]);
            // Wrapping semantics at boundaries.
            assert_eq!(T::ALL[0].cycle(-1), T::ALL[n - 1]);
            assert_eq!(T::ALL[n - 1].cycle(1), T::ALL[0]);
            assert_eq!(T::parse("___nonexistent_choice___"), None);
        }

        assert_choice_contract::<ValueMode>();
        assert_choice_contract::<NodeParam>();
        assert_choice_contract::<VoiceSlotParam>();
        assert_choice_contract::<ConductorSlotParam>();
        assert_choice_contract::<cadence_sound::mixer::RackRole>();
        assert_choice_contract::<cadence_sound::mixer::OutParam>();
        assert_choice_contract::<cadence_dsp::delay::DelayMode>();
        assert_choice_contract::<cadence_dsp::saturate::DriveMode>();
        assert_choice_contract::<cadence_sound::mixer::EffectKindTag>();
        assert_choice_contract::<cadence_dsp::osc::Waveform>();
        assert_choice_contract::<cadence_dsp::filter::FilterMode>();
        assert_choice_contract::<cadence_dsp::resonator::ResonatorMode>();
        assert_choice_contract::<cadence_sound::rack::LfoShape>();
        assert_choice_contract::<cadence_sound::rack::VoiceMode>();
        assert_choice_contract::<cadence_sound::rack::PitchTracking>();
        assert_choice_contract::<cadence_dsp::env::TriggerMode>();
        assert_choice_contract::<cadence_dsp::noise::NoiseColor>();
        assert_choice_contract::<cadence_sound::rack::RackTemplate>();
        assert_choice_contract::<cadence_sound::rack::InPort>();
        assert_choice_contract::<cadence_sound::rack::OutPort>();
        assert_eq!(ValueMode::Hold.toggle(), ValueMode::Ramp);
        assert_eq!(ValueMode::Ramp.toggle(), ValueMode::Hold);
        assert_eq!(ValueMode::Hold.slug(), "hold");
        assert_eq!(ValueMode::Ramp.slug(), "ramp");
    }

    #[test]
    fn ratio_fields_distinguish_unit_literals_and_percent_dials() {
        assert_eq!(parse_normalized("1").unwrap(), 1.0);
        assert_eq!(parse_percent("1").unwrap(), 0.01);
        assert_eq!(parse_percent("1.0").unwrap(), 1.0);
        assert!(parse_normalized("1.5").is_err());
        assert_eq!(parse_percent_or_unit("1.5").unwrap(), 1.5);
        for parse in [parse_percent, parse_percent_or_unit, parse_normalized] {
            assert_eq!(parse(" 1 % ").unwrap(), 0.01);
            for text in ["NaN", "inf%", "-inf", "1%%"] {
                assert!(parse(text).is_err());
            }
        }
    }

    #[test]
    fn shared_score_units_have_identical_entry_display_and_step_sizes() {
        for (node, slot, text) in [
            (NodeParam::Transpose, VoiceSlotParam::Transpose, "-5 st"),
            (NodeParam::Velocity, VoiceSlotParam::Dynamics, "150%"),
            (NodeParam::SwingAmount, VoiceSlotParam::Feel, "18%"),
        ] {
            let native = node.parse_native(text).unwrap();
            assert_eq!(slot.parse_native(text).unwrap(), native);
            assert_eq!(node.bounds(), slot.bounds());
            assert_eq!(node.default_native(), slot.default_native());
            assert_eq!(node.format_native(native), slot.format_native(native));
            assert_eq!(
                node.format_compact_dial(native),
                slot.format_compact_dial(native)
            );
            assert_eq!(node.normalize(native), slot.normalize(native));
            for coarse in [false, true] {
                assert_eq!(
                    node.nudge_native(native, 1, coarse),
                    slot.nudge_native(native, 1, coarse)
                );
            }
        }
        for &node in NodeParam::ALL {
            let default = node.default_native();
            assert_eq!(node.nudge_native(default, 0, false), default);
            assert!(node
                .validate_native(node.nudge_native(f32::NAN, 1, false))
                .is_ok());
        }
        assert_eq!(
            NodeParam::SwingAmount.parse_native("straight").unwrap(),
            0.0
        );
        assert_eq!(
            ConductorSlotParam::Feel.nudge_native(0.1, 1, true),
            VoiceSlotParam::Feel.nudge_native(0.1, 1, true)
        );
    }

    #[test]
    fn score_param_domains_normalize_format_and_parse_cleanly() {
        for &param in NodeParam::ALL {
            let (lo, hi) = param.bounds();
            assert!((param.normalize(lo) - 0.0).abs() < 1e-6);
            assert!((param.normalize(hi) - 1.0).abs() < 1e-6);
            let mid = param.denormalize(0.5);
            assert!(mid >= lo && mid <= hi);
            assert!(param.validate_native(mid).is_ok());
            assert!(!param.format_native(mid).is_empty());
        }
        assert_eq!(NodeParam::Transpose.parse_native("+12 st").unwrap(), 12.0);
        assert_eq!(NodeParam::Velocity.parse_native("150%").unwrap(), 1.5);
        assert_eq!(NodeParam::SwingAmount.parse_native("20%").unwrap(), 0.2);
        assert_eq!(NodeParam::RatchetCount.parse_native("×4").unwrap(), 4.0);
        assert_eq!(NodeParam::ShiftSteps.parse_native("-8").unwrap(), -8.0);
        assert_eq!(NodeParam::ChanceProb.parse_native("75%").unwrap(), 0.75);
        assert_eq!(NodeParam::ArpRate.parse_native("x2").unwrap(), 2.0);
        assert_eq!(NodeParam::RangeLow.parse_native("C2").unwrap(), 36.0);
        assert_eq!(NodeParam::RangeHigh.parse_native("72").unwrap(), 72.0);
        assert_eq!(
            NodeParam::DegreeOffset.parse_native("-3 deg").unwrap(),
            -3.0
        );
        assert_eq!(NodeParam::NotesVel.parse_native("80%").unwrap(), 0.8);
        assert_eq!(NodeParam::NotesGate.parse_native("1.5 steps").unwrap(), 1.5);
        assert!(NodeParam::SwingAmount.parse_native("60%").is_err());
        assert!(NodeParam::ArpRate.parse_native("5").is_err());

        assert_eq!(
            VoiceSlotParam::Transpose.parse_native("-5 st").unwrap(),
            -5.0
        );
        assert_eq!(VoiceSlotParam::Dynamics.parse_native("80%").unwrap(), 0.8);
        assert_eq!(VoiceSlotParam::Feel.parse_native("18%").unwrap(), 0.18);
        assert_eq!(
            ConductorSlotParam::Tempo.parse_native("128 bpm").unwrap(),
            128.0
        );
        assert_eq!(ConductorSlotParam::Tempo.format_native(128.0), "128 BPM");
        assert_eq!(ConductorSlotParam::Tempo.format_native(124.5), "124.5 BPM");
        assert_eq!(ConductorSlotParam::Feel.parse_native("0%").unwrap(), 0.0);
        assert!(ConductorSlotParam::Tempo.parse_native("350").is_err());

        // ParamRef classification & multiplicative channel gain helper.
        assert_eq!(
            ParamRef::Node {
                node: 1,
                param: NodeParam::ArpRate,
            }
            .static_class(),
            AddressClass::Score
        );
        assert_eq!(
            ParamRef::Lane {
                lane: 2,
                slot: VoiceSlotParam::Dynamics,
            }
            .static_class(),
            AddressClass::Score
        );
        assert_eq!(
            ParamRef::Song {
                slot: ConductorSlotParam::Tempo,
            }
            .static_class(),
            AddressClass::Score
        );
        assert_eq!(
            ParamRef::Section {
                section: 3,
                slot: ConductorSlotParam::Feel,
            }
            .static_class(),
            AddressClass::Score
        );
        assert_eq!(
            ParamRef::Macro { index: 0 }.static_class(),
            AddressClass::Sound
        );
        assert_eq!(
            ParamRef::Zone {
                rack: 1,
                zone: 1,
                param: ZoneParam::VoiceMode,
            }
            .static_class(),
            AddressClass::Structural
        );
        let out_gain = ParamRef::Out {
            rack: RackRef::Master,
            param: OutParam::Gain,
        };
        assert!(out_gain.is_out_gain());
        assert!(!ParamRef::Out {
            rack: RackRef::Master,
            param: OutParam::Pan,
        }
        .is_out_gain());
    }

    #[test]
    fn resolve_control_for_rack_enforces_four_tier_precedence_and_ambiguity() {
        let synth = RackPatch::default_synth();
        let kit = RackPatch::default_kit();

        // Tier 1: matching panel_pins label (case/separator-insensitive).
        assert_eq!(
            resolve_control_for_rack("cutoff", &synth),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            })
        );
        assert_eq!(
            resolve_control_for_rack("env_mod", &synth),
            Ok(InstrumentParam::Cable { zone: 1, cable: 5 })
        );

        // Tier 2: RackParam when no panel_pin shadows it.
        assert_eq!(
            resolve_control_for_rack("cutoff", &kit),
            Ok(InstrumentParam::Rack {
                param: RackParam::Cutoff,
            })
        );
        assert_eq!(
            resolve_control_for_rack("tune", &synth),
            Ok(InstrumentParam::Rack {
                param: RackParam::Tune,
            })
        );

        // Tier 3: unique automatable ModuleParam across all zones; >1 returns Ambiguous.
        assert_eq!(
            resolve_control_for_rack("pulse_width", &synth),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 1,
                param: ModuleParam::PulseWidth,
            })
        );
        assert_eq!(
            resolve_control_for_rack("hold", &synth),
            Err(ControlResolveError::Ambiguous(vec![
                "Amp Env.hold".into(),
                "Filter Env.hold".into(),
            ]))
        );

        // Tier 4: qualified "ModuleName.param" and "zN.ModuleName.param".
        assert_eq!(
            resolve_control_for_rack("Filter Env.hold", &synth),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 5,
                param: ModuleParam::Hold,
            })
        );
        assert_eq!(
            resolve_control_for_rack("z1.filter_env.decay", &synth),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 5,
                param: ModuleParam::Decay,
            })
        );

        // Multi-zone ambiguity resolved with zN prefix.
        let mut two_zone = RackPatch::default_kit();
        two_zone
            .add_zone(cadence_sound::rack::RackZone::blank_sample(2, "Zone 2"))
            .unwrap();
        assert!(matches!(
            resolve_control_for_rack("Sampler.coarse", &two_zone),
            Err(ControlResolveError::Ambiguous(ref m)) if m.len() == 2
        ));
        assert_eq!(
            resolve_control_for_rack("z2.Sampler.coarse", &two_zone),
            Ok(InstrumentParam::Module {
                zone: 2,
                module: 1,
                param: ModuleParam::CoarseTune,
            })
        );

        // Structural (non-automatable) and unknown targets return NotFound.
        assert_eq!(
            resolve_control_for_rack("loop_mode", &kit),
            Err(ControlResolveError::NotFound)
        );
        assert_eq!(
            resolve_control_for_rack("nonexistent", &synth),
            Err(ControlResolveError::NotFound)
        );

        // 2-part `<zone>.<zone_param>` (by zone name or `zN`), respecting automatability,
        // alongside `rack.<param>` / `bus.<param>` and module-vs-zone ambiguity.
        let mut kit_rack = RackPatch::default_kit();
        kit_rack.try_edit_zone_at(0, |z| z.set_name("BD")).unwrap();
        let rs_zone = cadence_sound::rack::RackZone::blank_sample(9, "RS");
        kit_rack.add_zone(rs_zone).unwrap();
        kit_rack
            .add_zone(cadence_sound::rack::RackZone::blank_sample(3, "Tom Low"))
            .unwrap();
        kit_rack
            .add_zone(cadence_sound::rack::RackZone::blank_sample(4, "Tom High"))
            .unwrap();

        assert_eq!(
            resolve_control_for_rack("RS.pan", &kit_rack),
            Ok(InstrumentParam::Zone {
                zone: 9,
                param: ZoneParam::Pan,
            })
        );
        assert_eq!(
            resolve_control_for_rack("z9.pan", &kit_rack),
            Ok(InstrumentParam::Zone {
                zone: 9,
                param: ZoneParam::Pan,
            })
        );
        assert_eq!(
            resolve_control_for_rack("BD.gain", &kit_rack),
            Ok(InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::Gain,
            })
        );
        assert_eq!(
            resolve_control_for_rack("rack.pan", &kit_rack),
            Ok(InstrumentParam::Rack {
                param: RackParam::Pan,
            })
        );
        assert_eq!(
            resolve_control_for_rack("bus.gain", &kit_rack),
            Ok(InstrumentParam::Rack {
                param: RackParam::Gain,
            })
        );
        // Non-automatable structural ZoneParam is rejected.
        assert_eq!(
            resolve_control_for_rack("BD.voice_mode", &kit_rack),
            Err(ControlResolveError::NotFound)
        );
        assert_eq!(
            resolve_control_for_rack("z9.legato", &kit_rack),
            Err(ControlResolveError::NotFound)
        );
        // Ambiguous substring across two zones returns Ambiguous with disambiguating `zN` labels.
        assert_eq!(
            resolve_control_for_rack("Tom.pan", &kit_rack),
            Err(ControlResolveError::Ambiguous(vec![
                "z3.pan".into(),
                "z4.pan".into(),
            ]))
        );
        assert_eq!(
            resolve_control_for_rack("Tom Low.pan", &kit_rack),
            Ok(InstrumentParam::Zone {
                zone: 3,
                param: ZoneParam::Pan,
            })
        );
        // Module-vs-zone collision on the same 2-part token returns Ambiguous cleanly.
        let mut colliding = RackPatch::default_synth();
        colliding
            .try_edit_zone_at(0, |z| z.set_name("Out"))
            .unwrap();
        assert_eq!(
            resolve_control_for_rack("Out.pan", &colliding),
            Err(ControlResolveError::Ambiguous(vec![
                "Out.pan".into(),
                "z1.pan".into(),
            ]))
        );
        assert_eq!(
            resolve_control_for_rack("z1.pan", &colliding),
            Ok(InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::Pan,
            })
        );
        assert_eq!(
            resolve_control_for_rack("z1.Out.pan", &colliding),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 6,
                param: ModuleParam::Pan,
            })
        );
    }

    #[test]
    fn cable_specs_follow_each_destination_across_parse_display_and_nudge() {
        let address = ParamRef::Cable {
            rack: 1,
            zone: 1,
            cable: 1,
        };
        let grooves = FilterGrooveCatalog::default();
        for &kind in ModuleKindTag::ALL {
            for &port in kind.in_ports() {
                let spec =
                    ParamSpec::from_address(address, Some(ParamContext::Cable(kind, port)), None);
                let (lo, hi) = spec.bounds();
                assert!(spec.validate_native(spec.default_native).is_ok());
                assert!(spec.validate_native(hi + 1.0).is_err());
                assert!(spec.validate_native(f32::NAN).is_err());
                for limit in [lo, hi] {
                    let text = spec.format(limit, 0, &grooves);
                    assert!((spec.parse(&text, &grooves).unwrap() - limit).abs() < 1e-6);
                }
                assert_eq!(spec.nudge_native(hi, 1, true, 0, &grooves), hi);
                assert_eq!(spec.nudge_native(lo, -1, true, 0, &grooves), lo);
            }
        }
        let detached = ParamSpec::from_address(address, None, None);
        assert!(detached.parse("0.2", &grooves).is_err());
    }

    #[test]
    fn rack_path_resolver_parity_cable_formatting_and_non_finite_parser_guards() {
        let synth = RackPatch::default_synth();
        let acid = RackPatch::acid_303();

        // Colon and dot separators resolve identically across parse_for_rack and resolve_control_for_rack.
        assert_eq!(
            resolve_control_for_rack("z1:filter:cutoff", &synth),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            })
        );
        assert_eq!(
            resolve_control_for_rack("glide", &synth),
            Ok(InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::Glide,
            })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("glide", &synth, true),
            Some(InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::Glide,
            })
        );

        // Cable formatting resolves destination port physical units (`±6.00 oct` for Acid Filter Cv).
        let env_mod = InstrumentParam::Cable { zone: 1, cable: 5 };
        assert_eq!(env_mod.format_normalized(&acid, 1.0, 0), "+6.00 oct");

        // Numeric parsers reject non-finite inputs cleanly.
        for bad in ["nan", "NaN", "inf", "-inf", "+inf", "1e38khz", "1e38s"] {
            assert!(parse_db(bad).is_err(), "parse_db must reject {bad}");
            assert!(parse_hz(bad).is_err(), "parse_hz must reject {bad}");
            assert!(parse_ms(bad).is_err(), "parse_ms must reject {bad}");
        }

        // EffectParam and EffectDevice explicit-groove APIs work independently of process globals.
        let groove = cadence_sound::filter_patterns::FilterEnvPreset {
            id: 9,
            name: "09 Acid Pulse".into(),
            category: "Test".into(),
            resolution: 16,
            length: 4,
            smooth_attack: false,
            steps: vec![127, 0, 100, 0],
        };
        let cat = cadence_sound::filter_patterns::FilterGrooveCatalog::from_grooves(vec![groove]).unwrap();
        assert_eq!(
            EffectParam::EnvPattern.format_native(9.0, &cat),
            "09 Acid Pulse"
        );
        assert_eq!(
            EffectParam::EnvPattern
                .parse_value_native("acid pulse", &cat)
                .unwrap(),
            9.0
        );
        assert!(EffectParam::Cutoff.normalize(f32::NAN).is_finite());
        assert!(EffectParam::Cutoff.denormalize(f32::NAN).is_finite());

        // Sub-10 Hz rates preserve 2-decimal precision across all Hz formatters.
        assert_eq!(format_hz(0.35), "0.35 Hz");
        assert_eq!(format_hz(2.6667), "2.67 Hz");
        assert_eq!(format_hz(12.5), "12.5 Hz");
        assert_eq!(format_hz(20.0), "20 Hz");
        assert_eq!(format_hz(840.0), "840 Hz");
        assert_eq!(format_hz(1_430.0), "1.43 kHz");
        assert_eq!(EffectParam::Rate.format_native(0.35, &cat), "0.35 Hz");
        assert_eq!(ModuleParam::LfoRate.format_native(0.35, 0), "0.35 Hz");
    }

    #[test]
    fn entity_ref_and_param_spec_cover_all_param_variants_with_roundtrip_and_compact_dial() {
        use crate::material::{Node, NodeBody, Project, TransformOp};
        use cadence_sound::mixer::{EffectDevice, Rack, RackModLink, RackModTarget, RackModulator, RackSend};

        let mut project = Project::demo();
        let voice_rack_id = project
            .voice_racks()
            .find(|r| {
                r.voice_patch().is_some_and(|p| {
                    p.first_zone()
                        .modules()
                        .iter()
                        .any(|m| m.kind.supports_param(ModuleParam::Cutoff))
                })
            })
            .unwrap()
            .id;
        let ret_id = project.max_id() + 1;
        project.racks.push(Rack::return_rack(ret_id, "Verb"));
        let fx_id = project.max_id() + 1;
        let mut comp = EffectDevice::compressor(fx_id);
        comp.name = "Glue".into();
        let mod_id;
        let link_id;
        let zone_id;
        let module_id;
        let cable_id;
        {
            let rack = project.rack_mut(voice_rack_id).unwrap();
            rack.add_send(RackSend::new(ret_id, 0.35).unwrap()).unwrap();
            rack.chain.push(comp);
            mod_id = rack.next_modulator_id();
            rack.modulators.push(RackModulator::lfo(mod_id, "RackLfo"));
            link_id = rack.next_mod_link_id();
            rack.mod_links.push(
                RackModLink::new(
                    link_id,
                    mod_id,
                    RackModTarget::Effect {
                        device: fx_id,
                        param: EffectParam::Threshold,
                    },
                    0.25,
                )
                .unwrap(),
            );
            let patch = rack.voice_patch().unwrap();
            zone_id = patch.first_zone().id();
            module_id = patch
                .first_zone()
                .modules()
                .iter()
                .find(|m| m.kind.supports_param(ModuleParam::Cutoff))
                .unwrap()
                .id;
            cable_id = patch.first_zone().cables()[0].id;
        }
        let lane_id = project.lanes[0].id;
        let sec_id = project.sections[0].id;
        let pl_id = project.lanes[0].placements[0].id;
        let tr_node_id = project.max_id() + 1;
        let src_node = project.lanes[0].placements[0].node;
        project.nodes.push(Node::named(
            tr_node_id,
            "Lift",
            NodeBody::Apply {
                op: TransformOp::Transpose { semitones: 5 },
                bypassed: false,
                main: src_node,
                side: Vec::new(),
            },
        ));
        project
            .macros
            .push(crate::macros::MacroControl::new(0, "Sweep"));
        let grooves = FilterGrooveCatalog::default();

        let all_variants: [(ParamRef, EntityRef, &str); 15] = [
            (
                ParamRef::Rack {
                    rack: voice_rack_id,
                    param: RackParam::Cutoff,
                },
                EntityRef::Rack(RackRef::Rack(voice_rack_id)),
                "RACK",
            ),
            (
                ParamRef::Zone {
                    rack: voice_rack_id,
                    zone: zone_id,
                    param: ZoneParam::RootMidi,
                },
                EntityRef::Zone {
                    rack: voice_rack_id,
                    zone: zone_id,
                },
                "ZONE",
            ),
            (
                ParamRef::Module {
                    rack: voice_rack_id,
                    zone: zone_id,
                    module: module_id,
                    param: ModuleParam::Cutoff,
                },
                EntityRef::Module {
                    rack: voice_rack_id,
                    zone: zone_id,
                    module: module_id,
                },
                "MOD",
            ),
            (
                ParamRef::Cable {
                    rack: voice_rack_id,
                    zone: zone_id,
                    cable: cable_id,
                },
                EntityRef::Cable {
                    rack: voice_rack_id,
                    zone: zone_id,
                    cable: cable_id,
                },
                "CABLE",
            ),
            (
                ParamRef::Out {
                    rack: RackRef::Rack(voice_rack_id),
                    param: OutParam::Gain,
                },
                EntityRef::Rack(RackRef::Rack(voice_rack_id)),
                "OUT",
            ),
            (
                ParamRef::Send {
                    rack: RackRef::Rack(voice_rack_id),
                    target: ret_id,
                },
                EntityRef::Send {
                    rack: RackRef::Rack(voice_rack_id),
                    target: ret_id,
                },
                "SEND",
            ),
            (
                ParamRef::Effect {
                    device: fx_id,
                    param: EffectParam::Ratio,
                },
                EntityRef::Effect(fx_id),
                "FX",
            ),
            (
                ParamRef::RackMod {
                    rack: RackRef::Rack(voice_rack_id),
                    modulator: mod_id,
                    param: ModuleParam::LfoRate,
                },
                EntityRef::RackMod {
                    rack: RackRef::Rack(voice_rack_id),
                    modulator: mod_id,
                },
                "MOD",
            ),
            (
                ParamRef::RackModLink {
                    rack: RackRef::Rack(voice_rack_id),
                    link: link_id,
                },
                EntityRef::RackModLink {
                    rack: RackRef::Rack(voice_rack_id),
                    link: link_id,
                },
                "LINK",
            ),
            (ParamRef::Macro { index: 0 }, EntityRef::Macro(0), "MACRO"),
            (
                ParamRef::Node {
                    node: tr_node_id,
                    param: NodeParam::Transpose,
                },
                EntityRef::Node(tr_node_id),
                "NODE",
            ),
            (
                ParamRef::Lane {
                    lane: lane_id,
                    slot: VoiceSlotParam::Dynamics,
                },
                EntityRef::Lane(lane_id),
                "LANE",
            ),
            (
                ParamRef::Placement {
                    placement: pl_id,
                    slot: VoiceSlotParam::Feel,
                },
                EntityRef::Placement(pl_id),
                "PL",
            ),
            (
                ParamRef::Song {
                    slot: ConductorSlotParam::Tempo,
                },
                EntityRef::Song,
                "SONG",
            ),
            (
                ParamRef::Section {
                    section: sec_id,
                    slot: ConductorSlotParam::Feel,
                },
                EntityRef::Section(sec_id),
                "SEC",
            ),
        ];

        for (addr, expected_entity, expected_badge) in all_variants {
            assert_eq!(addr.entity(), expected_entity);
            assert_eq!(addr.badge(), expected_badge);
            let spec = project
                .param_spec(addr)
                .unwrap_or_else(|| panic!("expected ParamSpec for {addr:?}"));
            assert_eq!(spec.address(), addr);
            assert_eq!(spec.badge, expected_badge);
            assert!(spec.min <= spec.max && spec.default_native.is_finite());
            assert!(
                (spec.min..=spec.max).contains(&spec.default_native),
                "default {} outside {}..={} for {addr:?}",
                spec.default_native,
                spec.min,
                spec.max
            );
            spec.validate_native(spec.default_native).unwrap();
            let norm = spec.normalize(spec.default_native, 0).unwrap();
            assert!((0.0..=1.0).contains(&norm));
            let round = spec.denormalize(norm, 0).unwrap();
            assert!(
                (round - spec.default_native).abs() < 1e-2,
                "normalize/denormalize drift for {addr:?}: {} vs {}",
                round,
                spec.default_native
            );
            let nudged = spec.nudge_native(spec.default_native, 1, false, 0, &grooves);
            assert!((spec.min..=spec.max).contains(&nudged));
            assert!(!spec.units_hint.is_empty());
            assert!(!project.entity_name(expected_entity).is_empty());
            assert!(!project.param_label(addr).is_empty());
            assert!(!project.param_target_label(addr).is_empty());
            assert!(!spec.format(spec.default_native, 0, &grooves).is_empty());
            assert!(!spec
                .format_compact_dial(spec.default_native, 0, &grooves)
                .is_empty());
        }

        // Native-direct compact dial readouts match rotary ring rules without string re-parsing.
        assert_eq!(
            ParamSpec::from_address(
                ParamRef::Out {
                    rack: RackRef::Master,
                    param: OutParam::Pan
                },
                None,
                None
            )
            .format_compact_dial(0.0, 0, &grooves),
            "C"
        );
        assert_eq!(
            ParamSpec::from_address(
                ParamRef::Out {
                    rack: RackRef::Master,
                    param: OutParam::Gain
                },
                None,
                None
            )
            .format_compact_dial(0.0, 0, &grooves),
            "-inf"
        );
        assert_eq!(
            ParamSpec::from_address(
                ParamRef::Effect {
                    device: fx_id,
                    param: EffectParam::Cutoff
                },
                None,
                None
            )
            .format_compact_dial(1_800.0, 0, &grooves),
            "1.8k"
        );
        assert_eq!(
            ParamSpec::from_address(
                ParamRef::Effect {
                    device: fx_id,
                    param: EffectParam::Ratio
                },
                None,
                None
            )
            .format_compact_dial(4.0, 0, &grooves),
            "4:1"
        );
        assert_eq!(
            ParamSpec::from_address(
                ParamRef::Zone {
                    rack: voice_rack_id,
                    zone: zone_id,
                    param: ZoneParam::RootMidi
                },
                None,
                None
            )
            .format_compact_dial(60.0, 0, &grooves),
            "C4"
        );
        assert_eq!(
            ParamSpec::from_address(
                ParamRef::Module {
                    rack: voice_rack_id,
                    zone: zone_id,
                    module: module_id,
                    param: ModuleParam::Bits
                },
                None,
                None
            )
            .format_compact_dial(24.0, 0, &grooves),
            "Off"
        );
    }

    #[test]
    fn canonical_midi_percent_feel_parsers_and_scoped_note_control_detection() {
        use crate::material::{Node, NodeBody, Project, TransformOp};

        assert_eq!(parse_midi_note("60").unwrap(), 60);
        assert_eq!(parse_midi_note("C4").unwrap(), 60);
        assert_eq!(parse_midi_note("F#3").unwrap(), 54);
        assert_eq!(parse_midi_note("Bb2").unwrap(), 46);
        assert!(parse_midi_note("128").is_err());
        assert!(parse_midi_note("").is_err());
        assert!(parse_midi_note("H4").is_err());

        assert!((parse_percent_in("80", &(0.0..=2.0), "Dyn").unwrap() - 0.80).abs() < 1e-6);
        assert!((parse_percent_in("150%", &(0.0..=2.0), "Dyn").unwrap() - 1.50).abs() < 1e-6);
        assert!((parse_percent_in("1.5", &(0.0..=2.0), "Dyn").unwrap() - 1.50).abs() < 1e-6);
        assert!(parse_percent_in("250%", &(0.0..=2.0), "Dyn").is_err());
        assert_eq!(
            ConductorSlotParam::Feel.parse_native("straight").unwrap(),
            0.0
        );
        assert_eq!(VoiceSlotParam::Feel.parse_native("straight").unwrap(), 0.0);

        // `Project::param_has_note_control` discovers per-note `TransformOp::Control`
        // introduced strictly through a scoped section `node_overrides` entry.
        let mut project = Project::demo();
        let (lane, base_node) = project
            .lanes
            .iter()
            .find_map(|lane| {
                let base = lane.placements.first().map(|p| p.node)?;
                let has_res = project
                    .voice_rack(lane.rack)
                    .and_then(cadence_sound::mixer::Rack::voice_patch)
                    .is_some_and(|p| {
                        p.first_zone()
                            .modules()
                            .iter()
                            .any(|m| m.kind.supports_param(ModuleParam::Resonance))
                    });
                has_res.then(|| (lane.clone(), base))
            })
            .unwrap();
        let sec_idx = 0;
        let voice_rack_id = lane.rack;
        let patch = project
            .voice_rack(voice_rack_id)
            .unwrap()
            .voice_patch()
            .unwrap();
        let zone_id = patch.first_zone().id();
        let filter_mod_id = patch
            .first_zone()
            .modules()
            .iter()
            .find(|m| m.kind.supports_param(ModuleParam::Resonance))
            .unwrap()
            .id;
        let res_addr = ParamRef::Module {
            rack: voice_rack_id,
            zone: zone_id,
            module: filter_mod_id,
            param: ModuleParam::Resonance,
        };
        assert!(!project.param_has_note_control(res_addr));

        let curve_id = project.max_id() + 1;
        let ctrl_id = curve_id + 1;
        project.nodes.push(Node::named(
            curve_id,
            "ResCurve",
            NodeBody::Values {
                unit: crate::material::ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![crate::material::ValuePoint {
                    step: 0,
                    value: 0.7,
                }],
            },
        ));
        project.nodes.push(Node::named(
            ctrl_id,
            "ResCtrl",
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "res".into(),
                },
                bypassed: false,
                main: base_node,
                side: vec![curve_id],
            },
        ));
        project.sections[sec_idx]
            .node_overrides
            .push((base_node, ctrl_id));
        assert!(project.param_has_note_control(res_addr));
    }
}
