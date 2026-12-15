//! One node for each kind of module a voice runs, the contract they share
//! ([`VoiceModule`]), and static dispatch over the closed set of them.

mod drive;
mod env;
mod filter;
mod lfo;
mod lofi;
mod noise;
mod out;
mod resonator;
mod sampler;
mod vca;
mod vco;

pub(super) use drive::DriveNode;
pub(super) use env::EnvNode;
pub(super) use filter::FilterNode;
pub(super) use lfo::LfoNode;
pub(super) use lofi::LoFiNode;
pub(super) use noise::NoiseNode;
pub(super) use out::OutNode;
pub(super) use resonator::ResonatorNode;
pub(super) use sampler::SamplerNode;
pub(super) use vca::VcaNode;
pub(super) use vco::VcoNode;

pub(super) use sampler::Source;

use cadence_dsp::env::HoldDecayEnv;
use cadence_dsp::finite::sanitize_clamp;
use cadence_dsp::gain::stereo_mid;
use cadence_dsp::pitch::{midi_to_hz, semitones_to_ratio};
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::tempo::Bpm;
use cadence_id::ModuleId;
use cadence_playback::samples::SampleBank;
use cadence_sound::instrument::{
    ModuleKind, ModuleKindTag, ModuleParam, ModuleSettings, PitchTracking,
};
use cadence_sound::sample::SampleData;

/// Rising/falling gate trigger threshold for `InPort::TrigIn` edge detection.
pub(super) const TRIG_THRESHOLD: f64 = 0.5;

/// Inputs for resolving a pitch-tracked (`Fixed` or `Chromatic`) module's base frequency.
#[derive(Clone, Copy)]
pub(super) struct TrackedPitch {
    pub mode: PitchTracking,
    pub fixed_hz: f64,
    pub note_pitch: f64,
    pub rack_tune: f64,
    pub tune_semitones: f32,
    pub fine_cents: f32,
    pub pitch_cv: f64,
}

/// Compute the cache-keyable `(pitch_arg, fixed_hz_for_mode)` coordinate for a pitch-tracked node:
/// - `Fixed`: `(semitone_offset ∈ [-96, 96], sanitized fixed_hz)`
/// - `Chromatic`: `(midi_note ∈ [-64, 180], 0.0)`
#[inline]
pub(super) fn tracked_pitch_arg(p: TrackedPitch) -> (f64, f64) {
    let offset =
        p.rack_tune + f64::from(p.tune_semitones) + f64::from(p.fine_cents) * 0.01 + p.pitch_cv;
    match p.mode {
        PitchTracking::Fixed => (
            sanitize_clamp(offset, -96.0, 96.0, 0.0),
            sanitize_clamp(p.fixed_hz, 0.0, 1e9, 440.0),
        ),
        PitchTracking::Chromatic => (
            sanitize_clamp(p.note_pitch + offset, -64.0, 180.0, 69.0),
            0.0,
        ),
    }
}

/// Convert a [`tracked_pitch_arg`] coordinate into a sanitized frequency clamped to `[min_hz, max_hz]`.
#[inline]
pub(super) fn tracked_pitch_arg_to_hz(
    mode: PitchTracking,
    pitch_arg: f64,
    fixed_hz: f64,
    min_hz: f64,
    max_hz: f64,
    fallback_hz: f64,
) -> f64 {
    let raw_hz = match mode {
        PitchTracking::Fixed => fixed_hz * semitones_to_ratio(pitch_arg),
        PitchTracking::Chromatic => midi_to_hz(pitch_arg),
    };
    sanitize_clamp(raw_hz, min_hz, max_hz, fallback_hz)
}

/// Resolve a pitch-tracked (`Fixed` or `Chromatic`) module's base frequency in Hz,
/// clamped safely into `[min_hz, max_hz]`.
#[inline]
pub(super) fn resolve_tracked_pitch_hz(
    pitch: TrackedPitch,
    min_hz: f64,
    max_hz: f64,
    fallback_hz: f64,
) -> f64 {
    let (pitch_arg, fixed_hz) = tracked_pitch_arg(pitch);
    tracked_pitch_arg_to_hz(pitch.mode, pitch_arg, fixed_hz, min_hz, max_hz, fallback_hz)
}

/// Immutable per-slot context passed into [`VoiceModule::on_trigger`].
#[derive(Clone, Copy)]
pub(super) struct TriggerCtx {
    pub sample_rate: f64,
    pub bpm: Bpm,
    pub module: ModuleId,
    pub base_seed: u32,
    pub clock: f64,
    pub vel: f32,
    pub target_note_pitch: f64,
    pub target_rack_tune: f64,
    pub phase_reset: bool,
    pub taking_over: bool,
    pub carrying_on: bool,
    pub has_fm_in: bool,
    pub has_trig_in: bool,
    pub has_cv: bool,
    pub acid_vel_amount: Option<f32>,
}

/// What the modules of a zone share out between them as a note starts.
pub(super) struct TriggerState<'a> {
    pub resonator_banks: &'a mut [ModalResonator],
    pub next_res_bank: usize,
}

/// Summed stereo audio and CV inputs gathered from a module's incoming patch cables.
#[derive(Clone, Copy, Default)]
pub(super) struct NodeInputs {
    pub in_audio: [f64; 2],
    pub cv_stereo: [f64; 2],
    pub pitch_cv: f64,
    pub fm_cycles: f64,
    pub pw_cv: f64,
    pub trig_in: f64,
    pub filter_env_level: f64,
}

impl NodeInputs {
    /// Voltage-average mono CV sum (`0.5 * (L + R)`), preserving exact unity for mono CV wires.
    #[inline]
    pub(super) fn cv_mono(&self) -> f64 {
        stereo_mid(self.cv_stereo)
    }
}

/// Shared per-frame voice context passed into [`VoiceModule::process`].
pub(super) struct ProcessCtx<'a> {
    pub sample_rate: f64,
    pub bpm: Bpm,
    pub note_pitch: f64,
    pub rack_tune: f64,
    pub velocity: f64,
    pub zone_pan: f32,
    pub control_tick: bool,
    pub use_fallback_gate: bool,
    pub fallback_env: f64,
    pub bank: &'a SampleBank,
    pub preview: Option<&'a SampleData>,
    pub resonator_banks: &'a mut [ModalResonator],
}

/// What every node of a voice does. A node keeps two copies of its module's settings:
/// the ones it is moving towards and the ones it has reached.
pub(super) trait VoiceModule {
    /// The settings of its kind of module.
    type Settings: ModuleSettings;

    /// The settings it is moving towards.
    fn target(&mut self) -> &mut Self::Settings;

    /// Points whatever follows a setting along a law of its own (a frequency smoothed
    /// in octaves) at where the setting now is.
    #[inline]
    fn sync_target_logs(&mut self) {}

    fn on_trigger(&mut self, ctx: &TriggerCtx, state: &mut TriggerState<'_>);
    fn smooth_step(&mut self, s64: f64);

    #[inline]
    fn control_tick(&mut self, _sample_rate: f64) {}

    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2];

    #[inline]
    fn on_note_off(&mut self, _has_lifetime_envs: bool) {}

    #[inline]
    fn on_force_release(&mut self, _sample_rate: f64, _fall: HoldDecayEnv) {}

    #[inline]
    fn on_choke(&mut self, _sample_rate: f64, _fall: HoldDecayEnv) {}

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        true
    }
}

/// Points a node at a module's settings. False when the module is of another kind
/// than the node, which is left as it was.
#[inline]
fn staged<N: VoiceModule>(node: &mut N, kind: &ModuleKind) -> bool {
    match N::Settings::of(kind) {
        Some(settings) => {
            *node.target() = settings;
            true
        }
        None => false,
    }
}

/// Takes from a module every setting that reaches a sounding voice at once, but for
/// those `held` names.
#[inline]
fn followed<N: VoiceModule>(
    node: &mut N,
    written: &ModuleKind,
    held: impl Fn(ModuleParam) -> bool,
) {
    if let Some(written) = N::Settings::of(written) {
        node.target().follow(&written, held);
        node.sync_target_logs();
    }
}

/// The kind of module a node runs.
#[inline]
fn kind_of<N: VoiceModule>(_: &N) -> ModuleKindTag {
    N::Settings::KIND
}

/// The node in one slot of a voice: the settings and the signal state of one kind of
/// module, which cannot be of two kinds.
#[derive(Clone, Copy, Debug)]
pub(super) enum ModuleNode {
    Vco(VcoNode),
    Sampler(SamplerNode),
    Noise(NoiseNode),
    Env(EnvNode),
    Lfo(LfoNode),
    Filter(FilterNode),
    Vca(VcaNode),
    Drive(DriveNode),
    LoFi(LoFiNode),
    Resonator(ResonatorNode),
    Out(OutNode),
}

impl Default for ModuleNode {
    fn default() -> Self {
        Self::Out(OutNode::default())
    }
}

/// Runs the same code on the node of whichever kind a slot holds.
macro_rules! dispatch_module_node {
    ($node:expr, |$inner:ident| $body:expr) => {
        match $node {
            ModuleNode::Vco($inner) => $body,
            ModuleNode::Sampler($inner) => $body,
            ModuleNode::Noise($inner) => $body,
            ModuleNode::Env($inner) => $body,
            ModuleNode::Lfo($inner) => $body,
            ModuleNode::Filter($inner) => $body,
            ModuleNode::Vca($inner) => $body,
            ModuleNode::Drive($inner) => $body,
            ModuleNode::LoFi($inner) => $body,
            ModuleNode::Resonator($inner) => $body,
            ModuleNode::Out($inner) => $body,
        }
    };
}

impl ModuleNode {
    /// A node for a module, at rest. A sampler is told where its sample comes from.
    #[inline]
    fn from_kind(kind: &ModuleKind, sample_rate: f64, source: Source) -> Self {
        match kind {
            ModuleKind::Vco(m) => Self::Vco(VcoNode::new(*m)),
            ModuleKind::Sampler(m) => {
                Self::Sampler(SamplerNode::new(m.params, sample_rate, source))
            }
            ModuleKind::Noise(m) => Self::Noise(NoiseNode::new(*m, sample_rate)),
            ModuleKind::Env(m) => Self::Env(EnvNode::new(*m, sample_rate)),
            ModuleKind::Lfo(m) => Self::Lfo(LfoNode::new(*m)),
            ModuleKind::Filter(m) => Self::Filter(FilterNode::new(*m, sample_rate)),
            ModuleKind::Vca(m) => Self::Vca(VcaNode::new(*m)),
            ModuleKind::Drive(m) => Self::Drive(DriveNode::new(*m, sample_rate)),
            ModuleKind::LoFi(m) => Self::LoFi(LoFiNode::new(*m, sample_rate)),
            ModuleKind::Resonator(m) => Self::Resonator(ResonatorNode::new(*m)),
            ModuleKind::Out(m) => Self::Out(OutNode::new(*m)),
        }
    }

    /// Points the node at a module's settings for the note about to start. A node
    /// that already runs this kind of module keeps the settings it has reached and
    /// its signal state; one of another kind is replaced.
    #[inline]
    pub(super) fn stage(&mut self, kind: &ModuleKind, sample_rate: f64, source: Source) {
        if !dispatch_module_node!(self, |n| staged(n, kind)) {
            *self = Self::from_kind(kind, sample_rate, source);
        } else if let Self::Sampler(sampler) = self {
            sampler.play_from(source);
        }
    }

    #[inline]
    pub(super) fn tag(&self) -> ModuleKindTag {
        dispatch_module_node!(self, |n| kind_of(n))
    }

    /// Moves one of the settings the node is moving towards to a place along its
    /// dial. A parameter its kind does not have is left alone.
    #[inline]
    pub(super) fn dial(&mut self, param: ModuleParam, position: f32) {
        dispatch_module_node!(self, |n| n.target().set_position(param, position))
    }

    /// Takes from a module every setting that reaches a sounding voice at once, but
    /// for those `held` names. A module of another kind is not followed.
    #[inline]
    pub(super) fn follow(&mut self, written: &ModuleKind, held: impl Fn(ModuleParam) -> bool) {
        dispatch_module_node!(self, |n| followed(n, written, &held))
    }

    #[inline]
    pub(super) fn sync_target_logs(&mut self) {
        dispatch_module_node!(self, |n| n.sync_target_logs())
    }

    #[inline]
    pub(super) fn on_trigger(&mut self, ctx: &TriggerCtx, state: &mut TriggerState<'_>) {
        dispatch_module_node!(self, |n| n.on_trigger(ctx, state))
    }

    #[inline]
    pub(super) fn smooth_step(&mut self, s64: f64) {
        dispatch_module_node!(self, |n| n.smooth_step(s64))
    }

    #[inline]
    pub(super) fn control_tick(&mut self, sample_rate: f64) {
        dispatch_module_node!(self, |n| n.control_tick(sample_rate))
    }

    #[inline]
    pub(super) fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        dispatch_module_node!(self, |n| n.process(inputs, ctx))
    }

    #[inline]
    pub(super) fn on_note_off(&mut self, has_lifetime_envs: bool) {
        dispatch_module_node!(self, |n| n.on_note_off(has_lifetime_envs))
    }

    #[inline]
    pub(super) fn on_force_release(&mut self, sample_rate: f64, fall: HoldDecayEnv) {
        dispatch_module_node!(self, |n| n.on_force_release(sample_rate, fall))
    }

    #[inline]
    pub(super) fn on_choke(&mut self, sample_rate: f64, fall: HoldDecayEnv) {
        dispatch_module_node!(self, |n| n.on_choke(sample_rate, fall))
    }

    #[inline]
    pub(super) fn is_tail_quiet(&self, resonator_banks: &[ModalResonator]) -> bool {
        dispatch_module_node!(self, |n| n.is_tail_quiet(resonator_banks))
    }
}
