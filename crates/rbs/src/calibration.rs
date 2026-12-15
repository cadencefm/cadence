//! Declarative hardware calibration tables and pure `cadence-sound` instrument and
//! effect builders for TB-303, TR-808, TR-909, Mixer, Delay, Distortion, PCF, and Compressor.
//!
//! Every parameter value is checked, clamped, or normalized through its authoritative
//! `Spec` in `cadence-sound` / `cadence-notation`.

use crate::song::{
    Channel, DelayGrid, DelaySteps, Knob, PcfMode, Selector808, Tb303Knob, Tr808Knob, Tr909Knob,
    Waveform303,
};
use cadence_id::{CableId, EffectId, ModuleId, RackId, ZoneId};
use cadence_model::address::Address;
use cadence_model::project::{Draft, Edit};
use cadence_music::curve::ValueMode;
use cadence_notation::name;
use cadence_notation::spec::{Scale, Spec};
use cadence_notation::unit::Kept;
use cadence_sound::control::InstrumentParam;
use cadence_sound::instrument::{
    self, cable_amount_spec, drum_keys, Cable, ChokeGroup, Graph, GraphEdit, InPort, Instrument,
    KitName, Module, ModuleKindTag, ModuleParam, PartName, RackParam, Zone, ZoneEdit, ZoneParam,
    MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE,
};
use cadence_sound::mixer::{
    self, EffectDevice, EffectKindTag, EffectParam, MixerName, RackSend, StripParam,
};

// ---------------------------------------------------------------------------
// Shared calibration math & Spec helpers
// ---------------------------------------------------------------------------

#[inline]
fn norm_to_log(t: f32, low: f32, high: f32) -> f32 {
    low * (high / low).powf(t.clamp(0.0, 1.0))
}

#[inline]
fn lin_to_db(ratio: f32) -> f32 {
    20.0 * ratio.log10()
}

/// Clamp or snap a physical value into the exact domain accepted by `spec`.
///
/// For `Scale::Listed(values)` (such as `EffectParam::Time`), snaps to the nearest listed
/// entry in `values` so callers never hit `Refusal::NotListed` or index-0 fallback.
pub(crate) fn clamp_spec(spec: &Spec<'_>, value: f32) -> f32 {
    let finite = if value.is_finite() {
        value
    } else {
        spec.default()
    };
    let clamped = spec.span().clamp(finite);
    match spec.scale() {
        Scale::Linear | Scale::Logarithmic | Scale::Fader => clamped,
        Scale::Whole => spec.span().clamp(clamped.round()),
        Scale::Listed(values) => {
            let mut best = spec.default();
            let mut best_dist = f32::INFINITY;
            for &entry in values {
                let dist = (entry - clamped).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best = entry;
                }
            }
            best
        }
    }
}

/// Resolve a choice enum parameter's canonical index value from its `Spec` slug.
#[inline]
pub(crate) fn choice_value(spec: &Spec<'_>, slug: &str) -> f32 {
    spec.kept(Kept::Name(slug)).unwrap_or(spec.default())
}

// ---------------------------------------------------------------------------
// TB-303 Calibration Table & Instrument Builder
// ---------------------------------------------------------------------------

/// Normal TB-303 step velocity (below the acid accent threshold).
pub(crate) const TB303_NORMAL_VEL: f32 = 0.64;

/// Accented TB-303 step velocity (full acid accent decay snap & filter sweep).
pub(crate) const TB303_ACCENT_VEL: f32 = 1.0;

/// Subtle analog drive for TB-303 voices.
const TB303_DRIVE: f32 = 0.30;

/// Vintage ReBirth mode shortens TB-303 filter envelope decay relative to ReBirth 2.0 mode.
const TB303_VINTAGE_DECAY_SCALE: f32 = 0.72;

/// Source headroom trim (dB) on TB-303 racks so dual-303 mixes stay clean at unity faders.
const TB303_RACK_GAIN_DB: f32 = -6.0;

/// Classic TB-303 legato portamento time (ms).
const TB303_GLIDE_MS: f32 = 60.0;

/// ReBirth TB-303 Tune quantizes `0..=127` via `v >> 2` into 32 integer-semitone slots
/// with a 6-bucket zero deadzone at center (`52..=75` -> exact `0` st).
const TB303_TUNE_TABLE: [i8; 32] = [
    -12, -12, -11, -10, -9, -8, -7, -6, -5, -4, -3, -2, -1, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7,
    8, 9, 10, 11, 12, 12,
];

pub(crate) fn tb303_tune(knob: Knob) -> f32 {
    let idx = usize::from(knob.get() >> 2);
    let semi = TB303_TUNE_TABLE.get(idx).copied().unwrap_or(0);
    clamp_spec(ModuleParam::Tune.spec(), f32::from(semi))
}

pub(crate) fn tb303_cutoff_hz(knob: Knob) -> f32 {
    clamp_spec(
        ModuleParam::Cutoff.spec(),
        norm_to_log(knob.unit(), 220.0, 5600.0),
    )
}

pub(crate) fn tb303_resonance(knob: Knob) -> f32 {
    clamp_spec(ModuleParam::Resonance.spec(), knob.unit() * 0.92)
}

pub(crate) fn tb303_env_mod(knob: Knob) -> f32 {
    clamp_spec(
        cable_amount_spec(ModuleKindTag::Filter, InPort::Cv),
        0.75 + knob.unit() * 4.45,
    )
}

pub(crate) fn tb303_decay_ms(knob: Knob, vintage: bool) -> f32 {
    let base = norm_to_log(knob.unit(), 65.0, 1200.0);
    let scaled = if vintage {
        base * TB303_VINTAGE_DECAY_SCALE
    } else {
        base
    };
    clamp_spec(ModuleParam::Decay.spec(), scaled)
}

pub(crate) fn tb303_accent(knob: Knob) -> f32 {
    clamp_spec(ModuleParam::VelAmount.spec(), knob.unit() * 3.2)
}

pub(crate) fn tb303_waveform_value(waveform: Waveform303) -> f32 {
    let slug = match waveform {
        Waveform303::Saw => "saw",
        Waveform303::Pulse => "pulse",
    };
    choice_value(ModuleParam::Waveform.spec(), slug)
}

/// Snapshot of effective tick-0 TB-303 front-panel parameters.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tb303PanelState {
    pub tune: Knob,
    pub cutoff: Knob,
    pub resonance: Knob,
    pub env_mod: Knob,
    pub decay: Knob,
    pub accent: Knob,
    pub waveform: Waveform303,
}

impl Tb303PanelState {
    pub(crate) const fn knob(&self, knob: Tb303Knob) -> Knob {
        match knob {
            Tb303Knob::Tune => self.tune,
            Tb303Knob::Cutoff => self.cutoff,
            Tb303Knob::Resonance => self.resonance,
            Tb303Knob::EnvMod => self.env_mod,
            Tb303Knob::Decay => self.decay,
            Tb303Knob::Accent => self.accent,
        }
    }
}

/// Resolved module and cable identities on an Acid 303 [`Instrument`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tb303Targets {
    pub zone: ZoneId,
    pub vco: ModuleId,
    pub filter: ModuleId,
    pub filter_env: ModuleId,
    pub env_to_filter: CableId,
}

pub(crate) fn resolve_tb303_targets(inst: &Instrument) -> Option<Tb303Targets> {
    let (zone_id, zone) = inst.first();
    let graph = zone.graph();
    let vco = graph
        .modules()
        .iter()
        .find(|m| m.kind.tag() == ModuleKindTag::Vco)?
        .id;
    let filter = graph
        .modules()
        .iter()
        .find(|m| m.kind.tag() == ModuleKindTag::Filter)?
        .id;
    let (filter_env, env_to_filter) = graph.cables().iter().find_map(|c| {
        if c.to_module == filter && c.to_port == InPort::Cv {
            let is_env = graph
                .module(c.from_module)
                .is_some_and(|m| m.kind.tag() == ModuleKindTag::Env);
            if is_env {
                return Some((c.from_module, c.id));
            }
        }
        None
    })?;
    Some(Tb303Targets {
        zone: zone_id,
        vco,
        filter,
        filter_env,
        env_to_filter,
    })
}

/// Which TB-303 front-panel control a table row describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tb303Control {
    Knob(Tb303Knob),
    Waveform,
}

#[derive(Clone, Copy)]
pub(crate) struct Tb303ControlSpec {
    pub control: Tb303Control,
    pub label: &'static str,
    pub mode: ValueMode,
}

impl Tb303ControlSpec {
    pub(crate) fn param(self, targets: Tb303Targets) -> InstrumentParam {
        match self.control {
            Tb303Control::Knob(Tb303Knob::Cutoff) => InstrumentParam::Module {
                zone: targets.zone,
                module: targets.filter,
                param: ModuleParam::Cutoff,
            },
            Tb303Control::Knob(Tb303Knob::Resonance) => InstrumentParam::Module {
                zone: targets.zone,
                module: targets.filter,
                param: ModuleParam::Resonance,
            },
            Tb303Control::Knob(Tb303Knob::EnvMod) => InstrumentParam::Cable {
                zone: targets.zone,
                cable: targets.env_to_filter,
            },
            Tb303Control::Knob(Tb303Knob::Decay) => InstrumentParam::Module {
                zone: targets.zone,
                module: targets.filter_env,
                param: ModuleParam::Decay,
            },
            Tb303Control::Knob(Tb303Knob::Accent) => InstrumentParam::Module {
                zone: targets.zone,
                module: targets.filter,
                param: ModuleParam::VelAmount,
            },
            Tb303Control::Knob(Tb303Knob::Tune) => InstrumentParam::Module {
                zone: targets.zone,
                module: targets.vco,
                param: ModuleParam::Tune,
            },
            Tb303Control::Waveform => InstrumentParam::Module {
                zone: targets.zone,
                module: targets.vco,
                param: ModuleParam::Waveform,
            },
        }
    }

    pub(crate) fn native_knob(knob: Tb303Knob, value: Knob, vintage: bool) -> f32 {
        match knob {
            Tb303Knob::Cutoff => tb303_cutoff_hz(value),
            Tb303Knob::Resonance => tb303_resonance(value),
            Tb303Knob::EnvMod => tb303_env_mod(value),
            Tb303Knob::Decay => tb303_decay_ms(value, vintage),
            Tb303Knob::Accent => tb303_accent(value),
            Tb303Knob::Tune => tb303_tune(value),
        }
    }
}

/// Authoritative TB-303 control table in Song-Mode automation priority order.
pub(crate) const TB303_CONTROLS: [Tb303ControlSpec; 7] = [
    Tb303ControlSpec {
        control: Tb303Control::Knob(Tb303Knob::Cutoff),
        label: "Cutoff",
        mode: ValueMode::Ramp,
    },
    Tb303ControlSpec {
        control: Tb303Control::Knob(Tb303Knob::Resonance),
        label: "Res",
        mode: ValueMode::Ramp,
    },
    Tb303ControlSpec {
        control: Tb303Control::Knob(Tb303Knob::EnvMod),
        label: "EnvMod",
        mode: ValueMode::Ramp,
    },
    Tb303ControlSpec {
        control: Tb303Control::Knob(Tb303Knob::Decay),
        label: "Decay",
        mode: ValueMode::Ramp,
    },
    Tb303ControlSpec {
        control: Tb303Control::Knob(Tb303Knob::Accent),
        label: "Accent",
        mode: ValueMode::Ramp,
    },
    Tb303ControlSpec {
        control: Tb303Control::Knob(Tb303Knob::Tune),
        label: "Tune",
        mode: ValueMode::Hold,
    },
    Tb303ControlSpec {
        control: Tb303Control::Waveform,
        label: "Wave",
        mode: ValueMode::Hold,
    },
];

/// Build a calibrated Acid TB-303 [`Instrument`] from its tick-0 panel state.
pub(crate) fn build_tb303_instrument(state: &Tb303PanelState, vintage: bool) -> Instrument {
    let mut inst = Instrument::acid_303();
    let _ = inst.set_param(
        InstrumentParam::Rack {
            param: RackParam::Gain,
        },
        clamp_spec(RackParam::Gain.spec(), TB303_RACK_GAIN_DB),
    );
    let Some(t) = resolve_tb303_targets(&inst) else {
        return inst;
    };
    let mono = choice_value(ZoneParam::VoiceMode.spec(), "mono");
    let _ = inst.set_param(
        InstrumentParam::Zone {
            zone: t.zone,
            param: ZoneParam::VoiceMode,
        },
        mono,
    );
    let _ = inst.set_param(
        InstrumentParam::Zone {
            zone: t.zone,
            param: ZoneParam::Legato,
        },
        1.0,
    );
    let _ = inst.set_param(
        InstrumentParam::Zone {
            zone: t.zone,
            param: ZoneParam::Glide,
        },
        clamp_spec(ZoneParam::Glide.spec(), TB303_GLIDE_MS),
    );
    let _ = inst.set_param(
        InstrumentParam::Module {
            zone: t.zone,
            module: t.vco,
            param: ModuleParam::Level,
        },
        1.0,
    );
    let _ = inst.set_param(
        InstrumentParam::Module {
            zone: t.zone,
            module: t.vco,
            param: ModuleParam::PulseWidth,
        },
        0.50,
    );
    let acid_lp = choice_value(ModuleParam::FilterMode.spec(), "acid_low_pass");
    let _ = inst.set_param(
        InstrumentParam::Module {
            zone: t.zone,
            module: t.filter,
            param: ModuleParam::FilterMode,
        },
        acid_lp,
    );
    let _ = inst.set_param(
        InstrumentParam::Module {
            zone: t.zone,
            module: t.filter,
            param: ModuleParam::Drive,
        },
        clamp_spec(ModuleParam::Drive.spec(), TB303_DRIVE),
    );
    for spec in TB303_CONTROLS {
        let native = match spec.control {
            Tb303Control::Knob(k) => Tb303ControlSpec::native_knob(k, state.knob(k), vintage),
            Tb303Control::Waveform => tb303_waveform_value(state.waveform),
        };
        let target = spec.param(t);
        if let Some(pspec) = inst.spec(target) {
            let _ = inst.set_param(target, clamp_spec(&pspec, native));
        }
    }
    inst
}

// ---------------------------------------------------------------------------
// Mixer & Shared FX Calibration Tables & Builders
// ---------------------------------------------------------------------------

pub(crate) const SYNTH_CHANNEL_GAIN_SCALE: f32 = 1.0;
pub(crate) const DRUM_CHANNEL_GAIN_SCALE: f32 = 0.94;
pub(crate) const ECHO_RETURN_GAIN: f32 = 1.0;
const ECHO_SEND_SCALE: f32 = 0.76;
pub(crate) const MASTER_GAIN_SCALE: f32 = 0.88;
pub(crate) const MASTER_GAIN_MAX: f32 = 0.96;

/// Factory TR-808 / TR-909 kit base gain (-6.0 dB) plus ReBirth drum mix trim (-2.0 dB).
const DRUM_KIT_RACK_GAIN_DB: f32 = -8.0;

/// ReBirth PCF selects one of 32 built-in rhythmic groove slots (`0..=31`).
const RBS_PCF_PATTERN_MAX: u8 = 31;

pub(crate) fn mixer_pan(knob: Knob) -> f32 {
    clamp_spec(
        StripParam::Pan.spec(),
        (f32::from(knob.get()) - 64.0) / 63.0,
    )
}

fn mixer_level(knob: Knob) -> f32 {
    knob.unit()
}

const fn channel_gain_scale(ch: Channel) -> f32 {
    if ch.is_synth() {
        SYNTH_CHANNEL_GAIN_SCALE
    } else {
        DRUM_CHANNEL_GAIN_SCALE
    }
}

pub(crate) fn channel_gain(ch: Channel, level: Knob, enabled: bool) -> f32 {
    if !enabled {
        return 0.0;
    }
    clamp_spec(
        StripParam::Gain.spec(),
        mixer_level(level) * channel_gain_scale(ch),
    )
}

pub(crate) fn master_gain(level: Knob) -> f32 {
    clamp_spec(
        StripParam::Gain.spec(),
        (mixer_level(level) * MASTER_GAIN_SCALE).min(MASTER_GAIN_MAX),
    )
}

pub(crate) fn echo_send(level: Knob) -> f32 {
    clamp_spec(&RackSend::LEVEL, mixer_level(level) * ECHO_SEND_SCALE)
}

/// Convert ReBirth Delay `(steps, grid)` into the nearest listed Cadence `EffectParam::Time`
/// value (in 16th-note steps).
///
/// Straight 16th-note mode (`1..=32`) lands identically on listed entries. Eighth-note
/// triplet mode (`steps * 4/3`) lands identically on every listed triplet value and snaps
/// any unlisted triplet count (e.g. `5`, `7`, `10`, `25..=32`) to the nearest listed length.
pub(crate) fn delay_steps(steps: DelaySteps, grid: DelayGrid) -> f32 {
    let s = f32::from(steps.get());
    let raw = match grid {
        DelayGrid::EighthTriplet => s * (4.0 / 3.0),
        DelayGrid::Sixteenth => s,
    };
    clamp_spec(EffectParam::Time.spec(), raw)
}

pub(crate) fn delay_feedback(knob: Knob) -> f32 {
    clamp_spec(EffectParam::Feedback.spec(), knob.unit() * 0.85)
}

pub(crate) fn dist_drive(amount: Knob, shape: Knob) -> f32 {
    let amt = amount.unit();
    let shp = shape.unit();
    clamp_spec(
        EffectParam::Drive.spec(),
        amt * (0.72 + 0.28 * shp.powf(0.55)),
    )
}

pub(crate) fn dist_tone_hz(shape: Knob) -> f32 {
    clamp_spec(
        EffectParam::Tone.spec(),
        norm_to_log(shape.unit().powf(0.6), 9_500.0, 18_000.0),
    )
}

pub(crate) fn dist_output_db(drive: f32) -> f32 {
    let normalized = EffectParam::Drive
        .spec()
        .normalize(clamp_spec(EffectParam::Drive.spec(), drive));
    clamp_spec(
        EffectParam::Output.spec(),
        (-11.0 * normalized.powf(0.65)).min(0.0),
    )
}

pub(crate) fn pcf_cutoff_hz(knob: Knob) -> f32 {
    clamp_spec(
        EffectParam::Cutoff.spec(),
        norm_to_log(knob.unit(), 22.0, 4400.0),
    )
}

pub(crate) fn pcf_resonance(knob: Knob) -> f32 {
    clamp_spec(EffectParam::Resonance.spec(), knob.unit() * 0.82)
}

pub(crate) fn pcf_env_amount(knob: Knob) -> f32 {
    clamp_spec(EffectParam::EnvAmount.spec(), (knob.unit() * 3.8).max(0.0))
}

pub(crate) fn pcf_env_pattern(knob: Knob) -> f32 {
    clamp_spec(
        EffectParam::EnvPattern.spec(),
        f32::from(knob.get().min(RBS_PCF_PATTERN_MAX)),
    )
}

pub(crate) fn pcf_decay_ms(knob: Knob) -> f32 {
    clamp_spec(
        EffectParam::EnvDecay.spec(),
        norm_to_log(knob.unit(), 25.0, 1200.0),
    )
}

pub(crate) fn pcf_filter_mode_value(mode: PcfMode) -> f32 {
    let slug = match mode {
        PcfMode::BandPass => "band_pass",
        PcfMode::LowPass => "low_pass",
    };
    choice_value(EffectParam::FilterMode.spec(), slug)
}

pub(crate) fn comp_threshold_db(knob: Knob) -> f32 {
    clamp_spec(EffectParam::Threshold.spec(), -36.0 + knob.unit() * 26.0)
}

pub(crate) fn comp_ratio(knob: Knob) -> f32 {
    clamp_spec(EffectParam::Ratio.spec(), 1.5 + knob.unit() * 10.5)
}

/// Which PCF knob a declarative row describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PcfControl {
    Cutoff,
    Resonance,
    EnvAmount,
    EnvPattern,
    EnvDecay,
    Mode,
}

#[derive(Clone, Copy)]
pub(crate) struct PcfControlSpec {
    pub control: PcfControl,
    pub label: &'static str,
    pub param: EffectParam,
    pub mode: ValueMode,
}

pub(crate) const PCF_CONTROLS: [PcfControlSpec; 6] = [
    PcfControlSpec {
        control: PcfControl::Cutoff,
        label: "PCF Freq",
        param: EffectParam::Cutoff,
        mode: ValueMode::Ramp,
    },
    PcfControlSpec {
        control: PcfControl::Resonance,
        label: "PCF Res",
        param: EffectParam::Resonance,
        mode: ValueMode::Ramp,
    },
    PcfControlSpec {
        control: PcfControl::EnvAmount,
        label: "PCF Amt",
        param: EffectParam::EnvAmount,
        mode: ValueMode::Ramp,
    },
    PcfControlSpec {
        control: PcfControl::EnvPattern,
        label: "PCF Pat",
        param: EffectParam::EnvPattern,
        mode: ValueMode::Hold,
    },
    PcfControlSpec {
        control: PcfControl::EnvDecay,
        label: "PCF Decay",
        param: EffectParam::EnvDecay,
        mode: ValueMode::Ramp,
    },
    PcfControlSpec {
        control: PcfControl::Mode,
        label: "PCF Mode",
        param: EffectParam::FilterMode,
        mode: ValueMode::Hold,
    },
];

/// Which Compressor knob a declarative row describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompControl {
    Amount,
    Threshold,
}

#[derive(Clone, Copy)]
pub(crate) struct CompControlSpec {
    pub control: CompControl,
    pub label: &'static str,
    pub param: EffectParam,
    pub mode: ValueMode,
    pub to_native: fn(Knob) -> f32,
}

pub(crate) const COMP_CONTROLS: [CompControlSpec; 2] = [
    CompControlSpec {
        control: CompControl::Amount,
        label: "Comp Ratio",
        param: EffectParam::Ratio,
        mode: ValueMode::Ramp,
        to_native: comp_ratio,
    },
    CompControlSpec {
        control: CompControl::Threshold,
        label: "Comp Thresh",
        param: EffectParam::Threshold,
        mode: ValueMode::Ramp,
        to_native: comp_threshold_db,
    },
];

pub(crate) fn build_delay_effect(
    id: EffectId,
    steps: DelaySteps,
    grid: DelayGrid,
    feedback: Knob,
) -> EffectDevice {
    let mut dev = EffectDevice::of(id, name!("Delay"), EffectKindTag::Delay);
    let stereo = choice_value(EffectParam::DelayMode.spec(), "stereo");
    let _ = dev.set_param(EffectParam::DelayMode, stereo);
    let _ = dev.set_param(EffectParam::Time, delay_steps(steps, grid));
    let _ = dev.set_param(EffectParam::Feedback, delay_feedback(feedback));
    let _ = dev.set_param(EffectParam::Mix, 1.0);
    dev
}

pub(crate) fn build_drive_effect(
    id: EffectId,
    amount: Knob,
    shape: Knob,
    active_at_0: bool,
) -> EffectDevice {
    let mut dev = EffectDevice::of(id, name!("Dist"), EffectKindTag::Drive);
    let hard_clip = choice_value(EffectParam::DriveMode.spec(), "hard_clip");
    let drive = dist_drive(amount, shape);
    let _ = dev.set_param(EffectParam::DriveMode, hard_clip);
    let _ = dev.set_param(EffectParam::Drive, drive);
    let _ = dev.set_param(EffectParam::Asymmetry, 0.0);
    let _ = dev.set_param(EffectParam::Tone, dist_tone_hz(shape));
    let _ = dev.set_param(EffectParam::Output, dist_output_db(drive));
    let _ = dev.set_param(EffectParam::Mix, if active_at_0 { 1.0 } else { 0.0 });
    dev
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_pcf_effect(
    id: EffectId,
    cutoff: Knob,
    resonance: Knob,
    env_amount: Knob,
    env_pattern: Knob,
    env_decay: Knob,
    mode: PcfMode,
    active_at_0: bool,
) -> EffectDevice {
    let mut dev = EffectDevice::of(id, name!("PCF"), EffectKindTag::Filter);
    let _ = dev.set_param(EffectParam::Drive, 0.12);
    let _ = dev.set_param(EffectParam::Mix, if active_at_0 { 1.0 } else { 0.0 });
    let _ = dev.set_param(EffectParam::Cutoff, pcf_cutoff_hz(cutoff));
    let _ = dev.set_param(EffectParam::Resonance, pcf_resonance(resonance));
    let _ = dev.set_param(EffectParam::EnvAmount, pcf_env_amount(env_amount));
    let _ = dev.set_param(EffectParam::EnvPattern, pcf_env_pattern(env_pattern));
    let _ = dev.set_param(EffectParam::EnvDecay, pcf_decay_ms(env_decay));
    let _ = dev.set_param(EffectParam::FilterMode, pcf_filter_mode_value(mode));
    dev
}

pub(crate) fn build_comp_effect(
    id: EffectId,
    amount: Knob,
    threshold: Knob,
    active_at_0: bool,
    attack_ms: f32,
    release_ms: f32,
) -> EffectDevice {
    let mut dev = EffectDevice::of(id, name!("Compressor"), EffectKindTag::Compressor);
    // ReBirth's Compressor has zero auto makeup gain (level reduction only).
    let _ = dev.set_param(EffectParam::Threshold, comp_threshold_db(threshold));
    let _ = dev.set_param(EffectParam::Ratio, comp_ratio(amount));
    let _ = dev.set_param(
        EffectParam::Attack,
        clamp_spec(EffectParam::Attack.spec(), attack_ms),
    );
    let _ = dev.set_param(
        EffectParam::Release,
        clamp_spec(EffectParam::Release.spec(), release_ms),
    );
    let _ = dev.set_param(EffectParam::Makeup, 0.0);
    let _ = dev.set_param(EffectParam::Mix, if active_at_0 { 1.0 } else { 0.0 });
    dev
}

pub(crate) fn mixer_name(label: &'static str) -> MixerName {
    MixerName::fixed(label)
}

// ---------------------------------------------------------------------------
// TR-808 & TR-909 Velocities, Flams, Voice Calibration Tables & Kit Builders
// ---------------------------------------------------------------------------

/// Calibrated TR-808 / TR-909 step velocities derived from the Global Accent knob.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DrumVelocities {
    pub normal: f32,
    pub accent: f32,
    pub flam_grace_normal: f32,
    pub flam_grace_accent: f32,
}

pub(crate) fn drum_velocities(accent_knob: Knob) -> DrumVelocities {
    let normal = 0.66_f32;
    let accent = (normal + accent_knob.unit() * 0.34).clamp(normal, 1.0);
    DrumVelocities {
        normal,
        accent,
        flam_grace_normal: (normal * 0.86).clamp(0.30, 0.95),
        flam_grace_accent: (accent * 0.86).clamp(0.30, 0.98),
    }
}

/// TR-909 flam micro-offset as a fraction of one 16th-note step at `song_bpm`.
///
/// Hardware TR-909 flam interval spans `10..=42 ms` (`0..=127`). Dividing by
/// `step_ms = 15_000 / bpm` preserves millisecond spacing across tempos inside safe bounds.
pub(crate) fn tr909_flam_offset(flam_knob: Knob, song_bpm: f64) -> f32 {
    let flam_ms = 10.0 + flam_knob.unit() * 32.0;
    let step_ms = (15_000.0 / song_bpm.max(1.0)) as f32;
    (flam_ms / step_ms).clamp(0.035, 0.48)
}

/// Sampled drum pads already contain their natural decay; only shape shorter tails below
/// `0.72` and scale ADSR `decay_ms` by `2.6x` to avoid double-enveloping recorded hits.
const SAMPLE_DECAY_SUSTAIN_THRESHOLD: f32 = 0.72;
const SAMPLE_DECAY_SCALE: f32 = 2.6;
const SAMPLE_DECAY_MIN_MS: f32 = 35.0;
const SAMPLE_DECAY_MAX_MS: f32 = 10_000.0;

pub(crate) fn sample_decay_ms(raw_decay_ms: f32) -> f32 {
    let scaled = if raw_decay_ms.is_finite() {
        (raw_decay_ms * SAMPLE_DECAY_SCALE).clamp(SAMPLE_DECAY_MIN_MS, SAMPLE_DECAY_MAX_MS)
    } else {
        400.0
    };
    clamp_spec(ModuleParam::Decay.spec(), scaled)
}

pub(crate) fn zone_level_db(knob: Knob, trim_db: f32) -> f32 {
    let span = ZoneParam::Gain.spec().span();
    if knob.get() == 0 {
        return span.low;
    }
    let ratio = f32::from(knob.get()) / 100.0;
    let base = lin_to_db(ratio).clamp(span.low, 6.0);
    clamp_spec(ZoneParam::Gain.spec(), base + trim_db)
}

pub(crate) fn presence_cutoff_hz(knob: Knob) -> f32 {
    let max_hz = ModuleParam::Cutoff.spec().span().high;
    let t = knob.unit();
    let hz = if t < 0.85 {
        norm_to_log(t / 0.85, 3600.0, max_hz)
    } else {
        max_hz
    };
    clamp_spec(ModuleParam::Cutoff.spec(), hz)
}

pub(crate) fn tr808_bd_cutoff_hz(knob: Knob) -> f32 {
    clamp_spec(
        ModuleParam::Cutoff.spec(),
        norm_to_log(knob.unit(), 320.0, 20_000.0),
    )
}

pub(crate) fn tr808_bd_decay_ms(knob: Knob) -> f32 {
    140.0 + knob.unit() * 780.0
}

pub(crate) fn tr808_sd_cutoff_hz(knob: Knob) -> f32 {
    clamp_spec(
        ModuleParam::Cutoff.spec(),
        norm_to_log(knob.unit(), 2800.0, 20_000.0),
    )
}

pub(crate) fn tr808_tom_tune(knob: Knob) -> f32 {
    ((f32::from(knob.get()) - 64.0) / 16.0).clamp(-4.0, 4.0)
}

pub(crate) fn tr808_cy_cutoff_hz(knob: Knob) -> f32 {
    clamp_spec(
        ModuleParam::Cutoff.spec(),
        norm_to_log(knob.unit(), 3600.0, 20_000.0),
    )
}

pub(crate) fn tr808_cy_decay_ms(knob: Knob) -> f32 {
    240.0 + knob.unit() * 1050.0
}

pub(crate) fn tr808_oh_decay_ms(knob: Knob) -> f32 {
    90.0 + knob.unit() * 480.0
}

pub(crate) fn tr909_bd_tune(knob: Knob) -> f32 {
    ((f32::from(knob.get()) - 64.0) / 64.0) * 3.0
}

pub(crate) fn tr909_bd_decay_ms(knob: Knob) -> f32 {
    110.0 + knob.unit() * 320.0
}

pub(crate) fn tr909_sd_tune(knob: Knob) -> f32 {
    ((f32::from(knob.get()) - 64.0) / 64.0) * 5.0
}

pub(crate) fn tr909_sd_cutoff_hz(knob: Knob) -> f32 {
    clamp_spec(
        ModuleParam::Cutoff.spec(),
        norm_to_log(knob.unit(), 3200.0, 20_000.0),
    )
}

pub(crate) fn tr909_pitch_tune(knob: Knob) -> f32 {
    ((f32::from(knob.get()) - 64.0) / 12.0).clamp(-5.33, 5.33)
}

pub(crate) fn tr909_tom_decay_ms(knob: Knob) -> f32 {
    75.0 + knob.unit() * 260.0
}

pub(crate) fn tr909_ch_decay_ms(knob: Knob) -> f32 {
    20.0 + knob.unit() * 95.0
}

pub(crate) fn tr909_oh_decay_ms(knob: Knob) -> f32 {
    90.0 + knob.unit() * 420.0
}

/// How one TR-808 alternate-voice selector behaves across a song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectorMode808 {
    /// Always primary voice (`LT/MT/HT/RS/CP`) on its standard MIDI note.
    PrimaryOnly,
    /// Always alternate voice (`LC/MC/HC/CL/MA`) replacing the primary pad in place.
    AltOnly,
    /// Switches mid-song: keep primary pad on standard MIDI and add alt pad on `LC..=MA`.
    Dynamic,
}

#[derive(Clone, Copy)]
pub(crate) struct SelectorSpec808 {
    pub selector: Selector808,
    pub primary_key: u8,
    pub alt_key: u8,
    pub alt_label: &'static str,
    pub alt_sample: &'static str,
    pub tune_knob: Option<Tr808Knob>,
}

pub(crate) const TR808_SELECTORS: [SelectorSpec808; 5] = [
    SelectorSpec808 {
        selector: Selector808::LowTom,
        primary_key: drum_keys::LT,
        alt_key: drum_keys::LC,
        alt_label: "LC",
        alt_sample: "factory-samples/tr-808/12-lc.wav",
        tune_knob: Some(Tr808Knob::LtTune),
    },
    SelectorSpec808 {
        selector: Selector808::MidTom,
        primary_key: drum_keys::MT,
        alt_key: drum_keys::MC,
        alt_label: "MC",
        alt_sample: "factory-samples/tr-808/13-mc.wav",
        tune_knob: Some(Tr808Knob::MtTune),
    },
    SelectorSpec808 {
        selector: Selector808::HighTom,
        primary_key: drum_keys::HT,
        alt_key: drum_keys::HC,
        alt_label: "HC",
        alt_sample: "factory-samples/tr-808/14-hc.wav",
        tune_knob: Some(Tr808Knob::HtTune),
    },
    SelectorSpec808 {
        selector: Selector808::Rimshot,
        primary_key: drum_keys::RS,
        alt_key: drum_keys::CL,
        alt_label: "CL",
        alt_sample: "factory-samples/tr-808/15-cl.wav",
        tune_knob: None,
    },
    SelectorSpec808 {
        selector: Selector808::Clap,
        primary_key: drum_keys::CP,
        alt_key: drum_keys::MA,
        alt_label: "MA",
        alt_sample: "factory-samples/tr-808/16-ma.wav",
        tune_knob: None,
    },
];

#[derive(Clone, Copy)]
struct DrumPadSpec {
    label: &'static str,
    key: u8,
    sample: &'static str,
    choke: bool,
    selector: Option<Selector808>,
}

const TR808_PRIMARY_PADS: [DrumPadSpec; 11] = [
    DrumPadSpec {
        label: "BD",
        key: drum_keys::BD,
        sample: "factory-samples/tr-808/01-bd.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "SD",
        key: drum_keys::SD,
        sample: "factory-samples/tr-808/02-sd.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "LT",
        key: drum_keys::LT,
        sample: "factory-samples/tr-808/03-lt.wav",
        choke: false,
        selector: Some(Selector808::LowTom),
    },
    DrumPadSpec {
        label: "MT",
        key: drum_keys::MT,
        sample: "factory-samples/tr-808/04-mt.wav",
        choke: false,
        selector: Some(Selector808::MidTom),
    },
    DrumPadSpec {
        label: "HT",
        key: drum_keys::HT,
        sample: "factory-samples/tr-808/05-ht.wav",
        choke: false,
        selector: Some(Selector808::HighTom),
    },
    DrumPadSpec {
        label: "RS",
        key: drum_keys::RS,
        sample: "factory-samples/tr-808/06-rs.wav",
        choke: false,
        selector: Some(Selector808::Rimshot),
    },
    DrumPadSpec {
        label: "CH",
        key: drum_keys::CH,
        sample: "factory-samples/tr-808/07-ch.wav",
        choke: true,
        selector: None,
    },
    DrumPadSpec {
        label: "CP",
        key: drum_keys::CP,
        sample: "factory-samples/tr-808/08-cp.wav",
        choke: false,
        selector: Some(Selector808::Clap),
    },
    DrumPadSpec {
        label: "CB",
        key: drum_keys::CB_OR_CR,
        sample: "factory-samples/tr-808/09-cb.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "CY",
        key: drum_keys::CY_OR_RD,
        sample: "factory-samples/tr-808/10-cy.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "OH",
        key: drum_keys::OH,
        sample: "factory-samples/tr-808/11-oh.wav",
        choke: true,
        selector: None,
    },
];

const TR909_PADS: [DrumPadSpec; 11] = [
    DrumPadSpec {
        label: "BD",
        key: drum_keys::BD,
        sample: "factory-samples/tr-909/01-bd.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "SD",
        key: drum_keys::SD,
        sample: "factory-samples/tr-909/02-sd.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "LT",
        key: drum_keys::LT,
        sample: "factory-samples/tr-909/03-lt.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "MT",
        key: drum_keys::MT,
        sample: "factory-samples/tr-909/04-mt.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "HT",
        key: drum_keys::HT,
        sample: "factory-samples/tr-909/05-ht.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "RS",
        key: drum_keys::RS,
        sample: "factory-samples/tr-909/06-rs.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "CH",
        key: drum_keys::CH,
        sample: "factory-samples/tr-909/07-ch.wav",
        choke: true,
        selector: None,
    },
    DrumPadSpec {
        label: "CP",
        key: drum_keys::CP,
        sample: "factory-samples/tr-909/08-cp.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "CR",
        key: drum_keys::CB_OR_CR,
        sample: "factory-samples/tr-909/09-cr.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "RD",
        key: drum_keys::CY_OR_RD,
        sample: "factory-samples/tr-909/10-rd.wav",
        choke: false,
        selector: None,
    },
    DrumPadSpec {
        label: "OH",
        key: drum_keys::OH,
        sample: "factory-samples/tr-909/11-oh.wav",
        choke: true,
        selector: None,
    },
];

/// Parameter mapping kind for a per-zone sampled drum voice control.
#[derive(Clone, Copy)]
pub(crate) enum DrumZoneParamKind {
    Gain { trim_db: f32 },
    Cutoff { curve: fn(Knob) -> f32 },
    Decay { curve: fn(Knob) -> f32 },
    Tune { curve: fn(Knob) -> f32 },
    Presence,
}

#[derive(Clone, Copy)]
pub(crate) struct DrumZoneControlSpec<K: Copy> {
    pub key: u8,
    pub alt_key: Option<u8>,
    pub label: &'static str,
    pub alt_label: Option<&'static str>,
    pub knob: K,
    pub param_tag: &'static str,
    pub kind: DrumZoneParamKind,
}

impl<K: Copy> DrumZoneControlSpec<K> {
    pub(crate) const fn param_spec(self) -> &'static Spec<'static> {
        match self.kind {
            DrumZoneParamKind::Gain { .. } => ZoneParam::Gain.spec(),
            DrumZoneParamKind::Cutoff { .. } | DrumZoneParamKind::Presence => {
                ModuleParam::Cutoff.spec()
            }
            DrumZoneParamKind::Decay { .. } => ModuleParam::Decay.spec(),
            DrumZoneParamKind::Tune { .. } => ModuleParam::CoarseTune.spec(),
        }
    }

    pub(crate) fn native_value(self, raw: Knob) -> f32 {
        match self.kind {
            DrumZoneParamKind::Gain { trim_db } => zone_level_db(raw, trim_db),
            DrumZoneParamKind::Cutoff { curve } => curve(raw),
            DrumZoneParamKind::Decay { curve } => sample_decay_ms(curve(raw)),
            DrumZoneParamKind::Tune { curve } => curve(raw),
            DrumZoneParamKind::Presence => presence_cutoff_hz(raw),
        }
    }
}

/// Coupled Snare Tone + Snappy descriptor (both knobs govern the spliced `Filter.Cutoff`
/// via `min` on sampled snares).
#[derive(Clone, Copy)]
pub(crate) struct DrumSdPairSpec<K: Copy> {
    pub tone: K,
    pub snappy: K,
    pub cutoff_fn: fn(Knob) -> f32,
    pub static_tone_tune_range: Option<f32>,
}

pub(crate) const TR808_SD_PAIR: DrumSdPairSpec<Tr808Knob> = DrumSdPairSpec {
    tone: Tr808Knob::SdTone,
    snappy: Tr808Knob::SdSnappy,
    cutoff_fn: tr808_sd_cutoff_hz,
    static_tone_tune_range: Some(4.0),
};

pub(crate) const TR909_SD_PAIR: DrumSdPairSpec<Tr909Knob> = DrumSdPairSpec {
    tone: Tr909Knob::SdTone,
    snappy: Tr909Knob::SdSnappy,
    cutoff_fn: tr909_sd_cutoff_hz,
    static_tone_tune_range: None,
};

/// Authoritative TR-808 per-zone controls ordered by Song-Mode automation priority
/// (Tone -> Decay -> Tune -> Level; SD Tone/Snappy handled via [`TR808_SD_PAIR`]).
pub(crate) const TR808_ZONE_CONTROLS: &[DrumZoneControlSpec<Tr808Knob>] = &[
    // 1. Tone / Cutoff
    DrumZoneControlSpec {
        key: drum_keys::BD,
        alt_key: None,
        label: "BD",
        alt_label: None,
        knob: Tr808Knob::BdTone,
        param_tag: "Cutoff",
        kind: DrumZoneParamKind::Cutoff {
            curve: tr808_bd_cutoff_hz,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::CY_OR_RD,
        alt_key: None,
        label: "CY",
        alt_label: None,
        knob: Tr808Knob::CyTone,
        param_tag: "Cutoff",
        kind: DrumZoneParamKind::Cutoff {
            curve: tr808_cy_cutoff_hz,
        },
    },
    // 2. Decay
    DrumZoneControlSpec {
        key: drum_keys::BD,
        alt_key: None,
        label: "BD",
        alt_label: None,
        knob: Tr808Knob::BdDecay,
        param_tag: "Decay",
        kind: DrumZoneParamKind::Decay {
            curve: tr808_bd_decay_ms,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::OH,
        alt_key: None,
        label: "OH",
        alt_label: None,
        knob: Tr808Knob::OhDecay,
        param_tag: "Decay",
        kind: DrumZoneParamKind::Decay {
            curve: tr808_oh_decay_ms,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::CY_OR_RD,
        alt_key: None,
        label: "CY",
        alt_label: None,
        knob: Tr808Knob::CyDecay,
        param_tag: "Decay",
        kind: DrumZoneParamKind::Decay {
            curve: tr808_cy_decay_ms,
        },
    },
    // 3. Tune (shared by Toms and dynamic Conga alt zones)
    DrumZoneControlSpec {
        key: drum_keys::LT,
        alt_key: Some(drum_keys::LC),
        label: "LT",
        alt_label: Some("LC"),
        knob: Tr808Knob::LtTune,
        param_tag: "Tune",
        kind: DrumZoneParamKind::Tune {
            curve: tr808_tom_tune,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::MT,
        alt_key: Some(drum_keys::MC),
        label: "MT",
        alt_label: Some("MC"),
        knob: Tr808Knob::MtTune,
        param_tag: "Tune",
        kind: DrumZoneParamKind::Tune {
            curve: tr808_tom_tune,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::HT,
        alt_key: Some(drum_keys::HC),
        label: "HT",
        alt_label: Some("HC"),
        knob: Tr808Knob::HtTune,
        param_tag: "Tune",
        kind: DrumZoneParamKind::Tune {
            curve: tr808_tom_tune,
        },
    },
    // 4. Per-voice Level (shared with dynamic alt zones)
    DrumZoneControlSpec {
        key: drum_keys::BD,
        alt_key: None,
        label: "BD",
        alt_label: None,
        knob: Tr808Knob::BdLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 2.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::SD,
        alt_key: None,
        label: "SD",
        alt_label: None,
        knob: Tr808Knob::SdLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 1.0 },
    },
    DrumZoneControlSpec {
        key: drum_keys::LT,
        alt_key: Some(drum_keys::LC),
        label: "LT",
        alt_label: Some("LC"),
        knob: Tr808Knob::LtLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 0.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::MT,
        alt_key: Some(drum_keys::MC),
        label: "MT",
        alt_label: Some("MC"),
        knob: Tr808Knob::MtLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 0.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::HT,
        alt_key: Some(drum_keys::HC),
        label: "HT",
        alt_label: Some("HC"),
        knob: Tr808Knob::HtLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 0.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::RS,
        alt_key: Some(drum_keys::CL),
        label: "RS",
        alt_label: Some("CL"),
        knob: Tr808Knob::RsLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: -1.0 },
    },
    DrumZoneControlSpec {
        key: drum_keys::CH,
        alt_key: None,
        label: "CH",
        alt_label: None,
        knob: Tr808Knob::ChLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: -1.8 },
    },
    DrumZoneControlSpec {
        key: drum_keys::CP,
        alt_key: Some(drum_keys::MA),
        label: "CP",
        alt_label: Some("MA"),
        knob: Tr808Knob::CpLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 0.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::CB_OR_CR,
        alt_key: None,
        label: "CB",
        alt_label: None,
        knob: Tr808Knob::CbLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: -1.0 },
    },
    DrumZoneControlSpec {
        key: drum_keys::CY_OR_RD,
        alt_key: None,
        label: "CY",
        alt_label: None,
        knob: Tr808Knob::CyLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: -1.8 },
    },
    DrumZoneControlSpec {
        key: drum_keys::OH,
        alt_key: None,
        label: "OH",
        alt_label: None,
        knob: Tr808Knob::OhLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: -1.5 },
    },
];

/// Authoritative TR-909 per-zone controls ordered by Song-Mode automation priority
/// (Attack -> Decay -> Tune -> Level; SD Tone/Snappy handled via [`TR909_SD_PAIR`]).
pub(crate) const TR909_ZONE_CONTROLS: &[DrumZoneControlSpec<Tr909Knob>] = &[
    // 1. Attack / Presence
    DrumZoneControlSpec {
        key: drum_keys::BD,
        alt_key: None,
        label: "BD",
        alt_label: None,
        knob: Tr909Knob::BdAttack,
        param_tag: "Attack",
        kind: DrumZoneParamKind::Presence,
    },
    // 2. Decay
    DrumZoneControlSpec {
        key: drum_keys::BD,
        alt_key: None,
        label: "BD",
        alt_label: None,
        knob: Tr909Knob::BdDecay,
        param_tag: "Decay",
        kind: DrumZoneParamKind::Decay {
            curve: tr909_bd_decay_ms,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::OH,
        alt_key: None,
        label: "OH",
        alt_label: None,
        knob: Tr909Knob::OhDecay,
        param_tag: "Decay",
        kind: DrumZoneParamKind::Decay {
            curve: tr909_oh_decay_ms,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::CH,
        alt_key: None,
        label: "CH",
        alt_label: None,
        knob: Tr909Knob::ChDecay,
        param_tag: "Decay",
        kind: DrumZoneParamKind::Decay {
            curve: tr909_ch_decay_ms,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::LT,
        alt_key: None,
        label: "LT",
        alt_label: None,
        knob: Tr909Knob::LtDecay,
        param_tag: "Decay",
        kind: DrumZoneParamKind::Decay {
            curve: tr909_tom_decay_ms,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::MT,
        alt_key: None,
        label: "MT",
        alt_label: None,
        knob: Tr909Knob::MtDecay,
        param_tag: "Decay",
        kind: DrumZoneParamKind::Decay {
            curve: tr909_tom_decay_ms,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::HT,
        alt_key: None,
        label: "HT",
        alt_label: None,
        knob: Tr909Knob::HtDecay,
        param_tag: "Decay",
        kind: DrumZoneParamKind::Decay {
            curve: tr909_tom_decay_ms,
        },
    },
    // 3. Tune
    DrumZoneControlSpec {
        key: drum_keys::BD,
        alt_key: None,
        label: "BD",
        alt_label: None,
        knob: Tr909Knob::BdTune,
        param_tag: "Tune",
        kind: DrumZoneParamKind::Tune {
            curve: tr909_bd_tune,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::SD,
        alt_key: None,
        label: "SD",
        alt_label: None,
        knob: Tr909Knob::SdTune,
        param_tag: "Tune",
        kind: DrumZoneParamKind::Tune {
            curve: tr909_sd_tune,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::LT,
        alt_key: None,
        label: "LT",
        alt_label: None,
        knob: Tr909Knob::LtTune,
        param_tag: "Tune",
        kind: DrumZoneParamKind::Tune {
            curve: tr909_pitch_tune,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::MT,
        alt_key: None,
        label: "MT",
        alt_label: None,
        knob: Tr909Knob::MtTune,
        param_tag: "Tune",
        kind: DrumZoneParamKind::Tune {
            curve: tr909_pitch_tune,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::HT,
        alt_key: None,
        label: "HT",
        alt_label: None,
        knob: Tr909Knob::HtTune,
        param_tag: "Tune",
        kind: DrumZoneParamKind::Tune {
            curve: tr909_pitch_tune,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::CB_OR_CR,
        alt_key: None,
        label: "CR",
        alt_label: None,
        knob: Tr909Knob::CrTune,
        param_tag: "Tune",
        kind: DrumZoneParamKind::Tune {
            curve: tr909_pitch_tune,
        },
    },
    DrumZoneControlSpec {
        key: drum_keys::CY_OR_RD,
        alt_key: None,
        label: "RD",
        alt_label: None,
        knob: Tr909Knob::RdTune,
        param_tag: "Tune",
        kind: DrumZoneParamKind::Tune {
            curve: tr909_pitch_tune,
        },
    },
    // 4. Per-voice Level (including shared HH knob on CH & OH)
    DrumZoneControlSpec {
        key: drum_keys::BD,
        alt_key: None,
        label: "BD",
        alt_label: None,
        knob: Tr909Knob::BdLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 2.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::SD,
        alt_key: None,
        label: "SD",
        alt_label: None,
        knob: Tr909Knob::SdLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 1.0 },
    },
    DrumZoneControlSpec {
        key: drum_keys::LT,
        alt_key: None,
        label: "LT",
        alt_label: None,
        knob: Tr909Knob::LtLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 0.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::MT,
        alt_key: None,
        label: "MT",
        alt_label: None,
        knob: Tr909Knob::MtLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 0.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::HT,
        alt_key: None,
        label: "HT",
        alt_label: None,
        knob: Tr909Knob::HtLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 0.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::RS,
        alt_key: None,
        label: "RS",
        alt_label: None,
        knob: Tr909Knob::RsLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: -1.0 },
    },
    DrumZoneControlSpec {
        key: drum_keys::CH,
        alt_key: None,
        label: "CH",
        alt_label: None,
        knob: Tr909Knob::HhLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: -1.8 },
    },
    DrumZoneControlSpec {
        key: drum_keys::CP,
        alt_key: None,
        label: "CP",
        alt_label: None,
        knob: Tr909Knob::CpLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: 0.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::CB_OR_CR,
        alt_key: None,
        label: "CR",
        alt_label: None,
        knob: Tr909Knob::CrLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: -1.5 },
    },
    DrumZoneControlSpec {
        key: drum_keys::CY_OR_RD,
        alt_key: None,
        label: "RD",
        alt_label: None,
        knob: Tr909Knob::RdLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: -1.8 },
    },
    DrumZoneControlSpec {
        key: drum_keys::OH,
        alt_key: None,
        label: "OH",
        alt_label: None,
        knob: Tr909Knob::HhLevel,
        param_tag: "Gain",
        kind: DrumZoneParamKind::Gain { trim_db: -1.5 },
    },
];

// ---------------------------------------------------------------------------
// Sampled drum zone graph helpers & inline module splicing
// ---------------------------------------------------------------------------

pub(crate) fn find_drum_zone_id(kit: &Instrument, key: u8) -> Option<ZoneId> {
    kit.zones()
        .iter()
        .find(|(_, z)| z.keys().low() == key && z.keys().high() == key)
        .or_else(|| kit.zones().iter().find(|(_, z)| z.keys().contains(key)))
        .map(|(id, _)| *id)
}

pub(crate) fn find_zone_sampler(zone: &Zone) -> Option<ModuleId> {
    find_zone_module(zone, ModuleKindTag::Sampler)
}

fn find_zone_module(zone: &Zone, tag: ModuleKindTag) -> Option<ModuleId> {
    zone.graph()
        .modules()
        .iter()
        .find(|m| m.kind.tag() == tag)
        .map(|m| m.id)
}

fn find_zone_vca_env(zone: &Zone) -> Option<ModuleId> {
    let graph = zone.graph();
    graph.cables().iter().find_map(|c| {
        if c.to_port != InPort::Cv {
            return None;
        }
        let to_vca = graph
            .module(c.to_module)
            .is_some_and(|m| m.kind.tag() == ModuleKindTag::Vca);
        let from_env = graph
            .module(c.from_module)
            .is_some_and(|m| m.kind.tag() == ModuleKindTag::Env);
        (to_vca && from_env).then_some(c.from_module)
    })
}

/// Splice a new default module of `tag` inline immediately before `Out` on `zone`.
fn splice_before_out(zone: &mut Zone, name: PartName, tag: ModuleKindTag) -> Option<ModuleId> {
    let graph = zone.graph_mut();
    if graph.modules().len() >= MAX_MODULES_PER_ZONE || graph.cables().len() >= MAX_CABLES_PER_ZONE
    {
        return None;
    }
    let out_id = graph.out().id;
    let new_id = graph.next_module_id()?;
    let incoming: Vec<Cable> = graph
        .cables()
        .iter()
        .filter(|c| c.to_module == out_id && c.to_port == InPort::In)
        .copied()
        .collect();
    graph
        .add_module(Module::new(new_id, name, tag.default_kind()))
        .ok()?;
    for cable in &incoming {
        let _ = graph.remove_cable(cable.id);
    }
    for cable in &incoming {
        let mut rerouted = *cable;
        rerouted.to_module = new_id;
        graph.add_cable(rerouted).ok()?;
    }
    let out_cable_id = graph.next_cable_id()?;
    graph
        .add_cable(Cable::new(out_cable_id, new_id, out_id, InPort::In, 1.0))
        .ok()?;
    Some(new_id)
}

const FILTER_SPLICE_PARAMS: [(ModuleParam, f32); 6] = [
    (ModuleParam::Cutoff, 20_000.0),
    (ModuleParam::Resonance, 0.0),
    (ModuleParam::Drive, 0.0),
    (ModuleParam::KeyTrack, 0.0),
    (ModuleParam::VelAmount, 0.0),
    (ModuleParam::Mix, 1.0),
];

const DECAY_ENV_SPLICE_PARAMS: [(ModuleParam, f32); 8] = [
    (ModuleParam::Attack, 0.1),
    (ModuleParam::Hold, 0.0),
    (ModuleParam::Decay, 1000.0),
    (ModuleParam::Sustain, 0.0),
    (ModuleParam::Release, 15.0),
    (ModuleParam::DelayMs, 0.0),
    (ModuleParam::Bursts, 1.0),
    (ModuleParam::BurstSpacingMs, 10.0),
];

/// Splice a module inline immediately before `Out` directly through `Draft` edits (zero clone).
fn splice_before_out_in_draft(
    draft: &mut Draft,
    rack: RackId,
    zone: ZoneId,
    name: PartName,
    tag: ModuleKindTag,
) -> Option<ModuleId> {
    let (out_id, new_id, incoming) = {
        let graph = draft.parts().mixer.instrument(rack)?.zone(zone)?.graph();
        if graph.modules().len() >= MAX_MODULES_PER_ZONE
            || graph.cables().len() >= MAX_CABLES_PER_ZONE
        {
            return None;
        }
        let out_id = graph.out().id;
        let new_id = graph.next_module_id()?;
        let incoming: Vec<Cable> = graph
            .cables()
            .iter()
            .filter(|c| c.to_module == out_id && c.to_port == InPort::In)
            .copied()
            .collect();
        (out_id, new_id, incoming)
    };
    let graph_edit = |edit: GraphEdit| {
        Edit::Mixer(mixer::Edit::Instrument {
            rack,
            edit: instrument::Edit::Zone {
                zone,
                edit: ZoneEdit::Graph(edit),
            },
        })
    };
    draft
        .apply(graph_edit(GraphEdit::AddModule(Module::new(
            new_id,
            name,
            tag.default_kind(),
        ))))
        .ok()?;
    for cable in &incoming {
        let _ = draft.apply(graph_edit(GraphEdit::Disconnect(cable.id)));
    }
    for cable in &incoming {
        let mut rerouted = *cable;
        rerouted.to_module = new_id;
        draft.apply(graph_edit(GraphEdit::Connect(rerouted))).ok()?;
    }
    let out_cable_id = draft
        .parts()
        .mixer
        .instrument(rack)?
        .zone(zone)?
        .graph()
        .next_cable_id()?;
    draft
        .apply(graph_edit(GraphEdit::Connect(Cable::new(
            out_cable_id,
            new_id,
            out_id,
            InPort::In,
            1.0,
        ))))
        .ok()?;
    Some(new_id)
}

/// Return an existing `Filter` or splice a neutral wide-open `LowPass` `Filter` through `Draft`.
pub(crate) fn ensure_zone_filter_in_draft(
    draft: &mut Draft,
    rack: RackId,
    zone: ZoneId,
) -> Option<ModuleId> {
    if let Some(existing) = draft
        .parts()
        .mixer
        .instrument(rack)
        .and_then(|kit| kit.zone(zone))
        .and_then(|z| find_zone_module(z, ModuleKindTag::Filter))
    {
        return Some(existing);
    }
    let flt_id = splice_before_out_in_draft(
        draft,
        rack,
        zone,
        name!("Tone Filter"),
        ModuleKindTag::Filter,
    )?;
    let lp = choice_value(ModuleParam::FilterMode.spec(), "low_pass");
    let _ = draft.apply(Edit::set(
        Address::Instrument {
            rack,
            param: InstrumentParam::Module {
                zone,
                module: flt_id,
                param: ModuleParam::FilterMode,
            },
        },
        lp,
    ));
    for (param, value) in FILTER_SPLICE_PARAMS {
        let _ = draft.apply(Edit::set(
            Address::Instrument {
                rack,
                param: InstrumentParam::Module {
                    zone,
                    module: flt_id,
                    param,
                },
            },
            value,
        ));
    }
    Some(flt_id)
}

/// Return an existing `Env -> Vca.Cv` decay envelope or splice a OneShot `Env -> Vca` through `Draft`.
pub(crate) fn ensure_zone_decay_env_in_draft(
    draft: &mut Draft,
    rack: RackId,
    zone: ZoneId,
) -> Option<ModuleId> {
    if let Some(existing) = draft
        .parts()
        .mixer
        .instrument(rack)
        .and_then(|kit| kit.zone(zone))
        .and_then(find_zone_vca_env)
    {
        return Some(existing);
    }
    {
        let graph = draft.parts().mixer.instrument(rack)?.zone(zone)?.graph();
        if graph.modules().len() + 2 > MAX_MODULES_PER_ZONE
            || graph.cables().len() + 2 > MAX_CABLES_PER_ZONE
        {
            return None;
        }
    }
    let vca_id =
        splice_before_out_in_draft(draft, rack, zone, name!("Decay VCA"), ModuleKindTag::Vca)?;
    let env_id = draft
        .parts()
        .mixer
        .instrument(rack)?
        .zone(zone)?
        .graph()
        .next_module_id()?;
    let graph_edit = |edit: GraphEdit| {
        Edit::Mixer(mixer::Edit::Instrument {
            rack,
            edit: instrument::Edit::Zone {
                zone,
                edit: ZoneEdit::Graph(edit),
            },
        })
    };
    draft
        .apply(graph_edit(GraphEdit::AddModule(Module::new(
            env_id,
            name!("Decay Env"),
            ModuleKindTag::Env.default_kind(),
        ))))
        .ok()?;
    let cv_id = draft
        .parts()
        .mixer
        .instrument(rack)?
        .zone(zone)?
        .graph()
        .next_cable_id()?;
    draft
        .apply(graph_edit(GraphEdit::Connect(Cable::new(
            cv_id,
            env_id,
            vca_id,
            InPort::Cv,
            1.0,
        ))))
        .ok()?;
    let adsr = choice_value(ModuleParam::EnvMode.spec(), "adsr");
    let one_shot = choice_value(ModuleParam::TriggerMode.spec(), "one_shot");
    for (param, value) in [
        (ModuleParam::EnvMode, adsr),
        (ModuleParam::TriggerMode, one_shot),
    ]
    .into_iter()
    .chain(DECAY_ENV_SPLICE_PARAMS)
    {
        let _ = draft.apply(Edit::set(
            Address::Instrument {
                rack,
                param: InstrumentParam::Module {
                    zone,
                    module: env_id,
                    param,
                },
            },
            value,
        ));
    }
    Some(env_id)
}

/// Return the zone's existing `Filter` module ID or splice a neutral wide-open `LowPass`
/// `Filter` inline before `Out`.
pub(crate) fn ensure_zone_filter(inst: &mut Instrument, zone_id: ZoneId) -> Option<ModuleId> {
    if let Some(existing) = inst
        .zone(zone_id)
        .and_then(|z| find_zone_module(z, ModuleKindTag::Filter))
    {
        return Some(existing);
    }
    let flt_id = inst
        .change_zone(zone_id, |z| {
            splice_before_out(z, name!("Tone Filter"), ModuleKindTag::Filter)
        })
        .flatten()?;
    let lp = choice_value(ModuleParam::FilterMode.spec(), "low_pass");
    for (param, value) in [(ModuleParam::FilterMode, lp)]
        .into_iter()
        .chain(FILTER_SPLICE_PARAMS)
    {
        let _ = inst.set_param(
            InstrumentParam::Module {
                zone: zone_id,
                module: flt_id,
                param,
            },
            value,
        );
    }
    Some(flt_id)
}

/// Return the zone's existing `Env -> Vca.Cv` decay envelope ID or splice a OneShot
/// `Env -> Vca` pair inline before `Out`.
pub(crate) fn ensure_zone_decay_env(inst: &mut Instrument, zone_id: ZoneId) -> Option<ModuleId> {
    if let Some(existing) = inst.zone(zone_id).and_then(find_zone_vca_env) {
        return Some(existing);
    }
    let env_id = inst
        .change_zone(zone_id, |z| {
            if z.graph().modules().len() + 2 > MAX_MODULES_PER_ZONE
                || z.graph().cables().len() + 2 > MAX_CABLES_PER_ZONE
            {
                return None;
            }
            let vca_id = splice_before_out(z, name!("Decay VCA"), ModuleKindTag::Vca)?;
            let graph = z.graph_mut();
            let env_id = graph.next_module_id()?;
            graph
                .add_module(Module::new(
                    env_id,
                    name!("Decay Env"),
                    ModuleKindTag::Env.default_kind(),
                ))
                .ok()?;
            let cv_id = graph.next_cable_id()?;
            graph
                .add_cable(Cable::new(cv_id, env_id, vca_id, InPort::Cv, 1.0))
                .ok()?;
            Some(env_id)
        })
        .flatten()?;
    let adsr = choice_value(ModuleParam::EnvMode.spec(), "adsr");
    let one_shot = choice_value(ModuleParam::TriggerMode.spec(), "one_shot");
    for (param, value) in [
        (ModuleParam::EnvMode, adsr),
        (ModuleParam::TriggerMode, one_shot),
    ]
    .into_iter()
    .chain(DECAY_ENV_SPLICE_PARAMS)
    {
        let _ = inst.set_param(
            InstrumentParam::Module {
                zone: zone_id,
                module: env_id,
                param,
            },
            value,
        );
    }
    Some(env_id)
}

/// Margin below `ModuleParam::Cutoff`'s upper end stop treated as fully open (no filter spliced).
const CUTOFF_OPEN_EPS_HZ: f32 = 1.0;

#[inline]
fn is_cutoff_open(hz: f32) -> bool {
    hz >= ModuleParam::Cutoff.spec().span().high - CUTOFF_OPEN_EPS_HZ
}

fn apply_zone_tune_static(inst: &mut Instrument, zone_id: ZoneId, semitones: f32) {
    let st = if semitones.is_finite() {
        semitones
    } else {
        0.0
    };
    let coarse = clamp_spec(ModuleParam::CoarseTune.spec(), st.round());
    let fine = clamp_spec(ModuleParam::Fine.spec(), (st - coarse) * 100.0);
    let Some(smp_id) = inst
        .zone(zone_id)
        .and_then(|z| find_zone_module(z, ModuleKindTag::Sampler))
    else {
        return;
    };
    let _ = inst.set_param(
        InstrumentParam::Module {
            zone: zone_id,
            module: smp_id,
            param: ModuleParam::CoarseTune,
        },
        coarse,
    );
    let _ = inst.set_param(
        InstrumentParam::Module {
            zone: zone_id,
            module: smp_id,
            param: ModuleParam::Fine,
        },
        fine,
    );
}

fn apply_zone_cutoff_static(inst: &mut Instrument, zone_id: ZoneId, cutoff_hz: f32) {
    let hz = clamp_spec(ModuleParam::Cutoff.spec(), cutoff_hz);
    let has_filter = inst
        .zone(zone_id)
        .and_then(|z| find_zone_module(z, ModuleKindTag::Filter))
        .is_some();
    if is_cutoff_open(hz) && !has_filter {
        return;
    }
    if let Some(flt_id) = ensure_zone_filter(inst, zone_id) {
        let _ = inst.set_param(
            InstrumentParam::Module {
                zone: zone_id,
                module: flt_id,
                param: ModuleParam::Cutoff,
            },
            hz,
        );
    }
}

fn apply_zone_presence_static(inst: &mut Instrument, zone_id: ZoneId, knob: Knob) {
    let max_hz = ModuleParam::Cutoff.spec().span().high;
    let cap_hz = presence_cutoff_hz(knob);
    let existing = inst
        .zone(zone_id)
        .and_then(|z| find_zone_module(z, ModuleKindTag::Filter));
    if is_cutoff_open(cap_hz) && existing.is_none() {
        return;
    }
    if let Some(flt_id) = ensure_zone_filter(inst, zone_id) {
        let target = InstrumentParam::Module {
            zone: zone_id,
            module: flt_id,
            param: ModuleParam::Cutoff,
        };
        let cur = inst.param(target).unwrap_or(max_hz);
        let _ = inst.set_param(target, cur.min(cap_hz));
    }
}

fn apply_zone_decay_static(
    inst: &mut Instrument,
    zone_id: ZoneId,
    knob: Knob,
    curve: fn(Knob) -> f32,
) {
    if knob.unit() >= SAMPLE_DECAY_SUSTAIN_THRESHOLD {
        return;
    }
    if let Some(env_id) = ensure_zone_decay_env(inst, zone_id) {
        let _ = inst.set_param(
            InstrumentParam::Module {
                zone: zone_id,
                module: env_id,
                param: ModuleParam::Decay,
            },
            sample_decay_ms(curve(knob)),
        );
    }
}

fn apply_drum_controls_static<K: Copy>(
    kit: &mut Instrument,
    controls: &[DrumZoneControlSpec<K>],
    sd_pair: DrumSdPairSpec<K>,
    get_knob: impl Fn(K) -> Knob,
) {
    for &spec in controls {
        let Some(zone_id) = find_drum_zone_id(kit, spec.key) else {
            continue;
        };
        let raw = get_knob(spec.knob);
        match spec.kind {
            DrumZoneParamKind::Gain { trim_db } => {
                let _ = kit.set_param(
                    InstrumentParam::Zone {
                        zone: zone_id,
                        param: ZoneParam::Gain,
                    },
                    zone_level_db(raw, trim_db),
                );
            }
            DrumZoneParamKind::Cutoff { curve } => {
                apply_zone_cutoff_static(kit, zone_id, curve(raw));
            }
            DrumZoneParamKind::Decay { curve } => {
                apply_zone_decay_static(kit, zone_id, raw, curve);
            }
            DrumZoneParamKind::Tune { curve } => {
                apply_zone_tune_static(kit, zone_id, curve(raw));
            }
            DrumZoneParamKind::Presence => {
                apply_zone_presence_static(kit, zone_id, raw);
            }
        }
    }

    if let Some(sd_zone) = find_drum_zone_id(kit, drum_keys::SD) {
        let tone_raw = get_knob(sd_pair.tone);
        let snappy_raw = get_knob(sd_pair.snappy);
        if let Some(range) = sd_pair.static_tone_tune_range {
            apply_zone_tune_static(kit, sd_zone, (tone_raw.unit() - 0.5) * range);
        }
        apply_zone_cutoff_static(kit, sd_zone, (sd_pair.cutoff_fn)(tone_raw));
        apply_zone_presence_static(kit, sd_zone, snappy_raw);
    }
}

fn make_sample_pad(label: &'static str, key: u8, sample: &'static str, choke: bool) -> Zone {
    let mut zone = Zone::sample_pad(PartName::fixed(label), key, sample)
        .unwrap_or_else(|_| Zone::new(PartName::fixed(label), Graph::sample_player()));
    if choke {
        zone.set_choke_group(ChokeGroup::new(1));
    }
    zone
}

/// Build a pure sampled TR-808 [`Instrument`] from tick-0 knobs and resolved selector modes.
pub(crate) fn build_tr808_instrument(
    knobs: &[Knob; Tr808Knob::COUNT],
    selector_modes: [SelectorMode808; 5],
) -> Instrument {
    let get_knob = |k: Tr808Knob| knobs.get(k.index()).copied().unwrap_or(Knob::CENTER);
    let mut zones: Vec<(ZoneId, Zone)> = Vec::with_capacity(16);
    let mut next_zone = ZoneId::FIRST;

    for pad in TR808_PRIMARY_PADS {
        let (label, sample) = match pad.selector {
            Some(sel)
                if selector_modes.get(sel.index()).copied() == Some(SelectorMode808::AltOnly) =>
            {
                let [first_sel, ..] = TR808_SELECTORS;
                let spec = TR808_SELECTORS
                    .get(sel.index())
                    .copied()
                    .unwrap_or(first_sel);
                (spec.alt_label, spec.alt_sample)
            }
            _ => (pad.label, pad.sample),
        };
        let zone = make_sample_pad(label, pad.key, sample, pad.choke);
        zones.push((next_zone, zone));
        if let Some(n) = next_zone.next() {
            next_zone = n;
        }
    }

    let mut kit = Instrument::new(Some(KitName::fixed("TR-808")), zones)
        .unwrap_or_else(|_| Instrument::default_kit());
    apply_drum_controls_static(&mut kit, TR808_ZONE_CONTROLS, TR808_SD_PAIR, get_knob);

    // Add dynamic alt zones (`LC..MA`) with matching per-voice gain and tom tuning.
    for sel in TR808_SELECTORS {
        if selector_modes.get(sel.selector.index()).copied() != Some(SelectorMode808::Dynamic) {
            continue;
        }
        let primary_gain = find_drum_zone_id(&kit, sel.primary_key)
            .and_then(|zid| {
                kit.param(InstrumentParam::Zone {
                    zone: zid,
                    param: ZoneParam::Gain,
                })
            })
            .unwrap_or(0.0);
        let alt_zone = make_sample_pad(sel.alt_label, sel.alt_key, sel.alt_sample, false);
        let Some(alt_id) = kit.next_zone_id() else {
            continue;
        };
        if kit.add_zone(alt_id, alt_zone).is_ok() {
            let _ = kit.set_param(
                InstrumentParam::Zone {
                    zone: alt_id,
                    param: ZoneParam::Gain,
                },
                primary_gain,
            );
            if let Some(tune_knob) = sel.tune_knob {
                apply_zone_tune_static(&mut kit, alt_id, tr808_tom_tune(get_knob(tune_knob)));
            }
        }
    }

    let _ = kit.set_param(
        InstrumentParam::Rack {
            param: RackParam::Gain,
        },
        clamp_spec(RackParam::Gain.spec(), DRUM_KIT_RACK_GAIN_DB),
    );
    kit
}

/// Build a pure sampled TR-909 [`Instrument`] from tick-0 knobs.
pub(crate) fn build_tr909_instrument(knobs: &[Knob; Tr909Knob::COUNT]) -> Instrument {
    let get_knob = |k: Tr909Knob| knobs.get(k.index()).copied().unwrap_or(Knob::CENTER);
    let mut zones: Vec<(ZoneId, Zone)> = Vec::with_capacity(TR909_PADS.len());
    let mut next_zone = ZoneId::FIRST;

    for pad in TR909_PADS {
        let zone = make_sample_pad(pad.label, pad.key, pad.sample, pad.choke);
        zones.push((next_zone, zone));
        if let Some(n) = next_zone.next() {
            next_zone = n;
        }
    }

    let mut kit = Instrument::new(Some(KitName::fixed("TR-909")), zones)
        .unwrap_or_else(|_| Instrument::default_kit());
    apply_drum_controls_static(&mut kit, TR909_ZONE_CONTROLS, TR909_SD_PAIR, get_knob);
    let _ = kit.set_param(
        InstrumentParam::Rack {
            param: RackParam::Gain,
        },
        clamp_spec(RackParam::Gain.spec(), DRUM_KIT_RACK_GAIN_DB),
    );
    kit
}
