//! Self-contained per-module voice nodes, uniform [`VoiceModule`] lifecycle trait,
//! and exhaustive zero-cost static dispatch (`dispatch_module_node!`).

mod aero;
mod drive;
mod env;
mod filter;
mod lfo;
mod lofi;
mod modal;
mod noise;
mod out;
mod sampler;
mod vca;
mod vco;

pub(super) use aero::AeroNode;
pub(super) use drive::DriveNode;
pub(super) use env::EnvNode;
pub(super) use filter::FilterNode;
pub(super) use lfo::LfoNode;
pub(super) use lofi::LoFiNode;
pub(super) use modal::ModalNode;
pub(super) use noise::NoiseNode;
pub(super) use out::OutNode;
pub(super) use sampler::SamplerNode;
pub(super) use vca::VcaNode;
pub(super) use vco::VcoNode;

use super::{ModuleParams, VoiceLockKey};
use cadence_core::dsp::cubic::{
    plate_candidates, BrassReed, BrassReedConfig, FlueJet, FlueJetConfig, ModalBank, ModalConfig,
    StrikePulse,
};
use cadence_core::dsp::{
    midi_to_hz, sanitize_clamp_f64, sanitize_sample, sanitize_sample_f64, sanitize_sample_rate,
    semitones_to_ratio_f64, smooth_step_f32, smooth_step_f64, stereo_mid_f64, LogSmoother,
    MultiModeFilter, VcoBankCache,
};
use cadence_core::rack::{ModuleKind, ModuleKindTag, ModuleParam, PitchTracking};
use cadence_core::runtime::SampleBank;
use cadence_core::sampler::SampleData;
use std::sync::Arc;

/// Heap-hosted physical wind-source bank pairing [`FlueJet`] and [`BrassReed`] for
/// zero-allocation real-time triggering, sample-rate updates, and mode switching.
#[derive(Debug)]
pub(super) struct AeroBankSlot {
    pub flue: Box<FlueJet>,
    pub reed: Box<BrassReed>,
}

impl AeroBankSlot {
    pub(super) fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        Self {
            flue: FlueJet::new_boxed(sr, FlueJetConfig::default()),
            reed: BrassReed::new_boxed(sr, BrassReedConfig::default()),
        }
    }

    /// Update both wind engines in place with zero heap allocation while preserving active
    /// bore state. Returns `true` when the sanitized sample rate changed.
    #[inline]
    pub(super) fn sync_sample_rate(&mut self, sample_rate: f64) -> bool {
        let sr = sanitize_sample_rate(sample_rate);
        let flue_changed = self.flue.set_sample_rate(sr);
        let reed_changed = self.reed.set_sample_rate(sr);
        flue_changed || reed_changed
    }

    /// Reset both wind engines cleanly for a fresh trigger at `sample_rate`.
    #[inline]
    pub(super) fn reset_for_rate(&mut self, sample_rate: f64) {
        let sr = sanitize_sample_rate(sample_rate);
        self.flue.set_sample_rate(sr);
        self.reed.set_sample_rate(sr);
        self.flue.reset();
        self.reed.reset();
    }
}

/// Heap-hosted stereo [`MultiModeFilter`] slot pairing DSP state with its configured sample rate.
#[derive(Clone, Copy, Debug)]
pub(super) struct FilterBankSlot {
    pub filter: MultiModeFilter,
    sr_bits: u64,
}

impl FilterBankSlot {
    #[inline]
    pub(super) fn new(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        Self {
            filter: MultiModeFilter::new(sr),
            sr_bits: sr.to_bits(),
        }
    }

    /// Ensure this filter bank matches `sample_rate`, reconstructing in place on rate change.
    /// Returns `true` when reconstructed (leaving all filter states zeroed).
    #[inline]
    pub(super) fn sync_sample_rate(&mut self, sample_rate: f64) -> bool {
        let sr = sanitize_sample_rate(sample_rate);
        let bits = sr.to_bits();
        if bits != self.sr_bits {
            self.filter = MultiModeFilter::new(sr);
            self.sr_bits = bits;
            true
        } else {
            false
        }
    }

    /// Reset all filter topologies for a fresh trigger at `sample_rate`.
    #[inline]
    pub(super) fn reset_for_rate(&mut self, sample_rate: f64) {
        if !self.sync_sample_rate(sample_rate) {
            self.filter.reset();
        }
    }
}

/// Heap-hosted physical 48-mode nonlinear modal bank pairing [`ModalBank`] and its
/// raised-cosine mallet [`StrikePulse`] for zero-allocation real-time triggering,
/// sample-rate updates, and legato pitch gliding.
#[derive(Debug)]
pub(super) struct ModalBankSlot {
    pub bank: Box<ModalBank>,
    pub strike: StrikePulse,
}

impl ModalBankSlot {
    pub(super) fn new(sample_rate: f64) -> Self {
        // Warm the static Kirchhoff plate ratio table off the audio thread so the first
        // `BodyGeometry::Plate` trigger never lazily allocates during real-time processing.
        let _ = plate_candidates();
        let sr = sanitize_sample_rate(sample_rate);
        Self {
            bank: ModalBank::new_boxed(sr, ModalConfig::default()),
            strike: StrikePulse::new(sr),
        }
    }

    /// Update sample rate in place with zero heap allocation while preserving ringing modal state.
    /// Returns `true` when the sanitized sample rate changed.
    #[inline]
    pub(super) fn sync_sample_rate(&mut self, sample_rate: f64) -> bool {
        let sr = sanitize_sample_rate(sample_rate);
        self.strike.set_sample_rate(sr);
        self.bank.set_sample_rate(sr)
    }

    /// Reset modal bank and strike pulse cleanly for a fresh trigger at `sample_rate`.
    #[inline]
    pub(super) fn reset_for_rate(&mut self, sample_rate: f64) {
        let sr = sanitize_sample_rate(sample_rate);
        self.bank.set_sample_rate(sr);
        self.strike.set_sample_rate(sr);
        self.bank.reset();
        self.strike.reset();
    }
}

/// Read-only view of the voice's heap-hosted stateful node pools for tail-silence checks.
#[derive(Clone, Copy)]
pub(super) struct TailBanks<'a> {
    pub modal_banks: &'a [ModalBankSlot],
    pub filter_banks: &'a [FilterBankSlot],
    pub aero_banks: &'a [AeroBankSlot],
}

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
            sanitize_clamp_f64(offset, -96.0, 96.0, 0.0),
            sanitize_clamp_f64(p.fixed_hz, 0.0, 1e9, 440.0),
        ),
        PitchTracking::Chromatic => (
            sanitize_clamp_f64(p.note_pitch + offset, -64.0, 180.0, 69.0),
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
        PitchTracking::Fixed => fixed_hz * semitones_to_ratio_f64(pitch_arg),
        PitchTracking::Chromatic => midi_to_hz(pitch_arg),
    };
    sanitize_clamp_f64(raw_hz, min_hz, max_hz, fallback_hz)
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

/// Read-only view of the voice's inline per-voice P-lock table.
#[derive(Clone, Copy)]
pub(super) struct VoiceLocks<'a> {
    keys: &'a [Option<VoiceLockKey>],
}

impl<'a> VoiceLocks<'a> {
    #[inline]
    pub(super) fn new(keys: &'a [Option<VoiceLockKey>]) -> Self {
        Self { keys }
    }

    #[inline]
    pub(super) fn is_module_locked(self, module_id: u16, param: ModuleParam) -> bool {
        self.keys
            .contains(&Some(VoiceLockKey::Module { module_id, param }))
    }
}

/// Immutable per-slot context passed into [`VoiceModule::on_trigger`].
#[derive(Clone, Copy)]
pub(super) struct TriggerCtx {
    pub slot: u8,
    pub sample_rate: f64,
    pub bpm: f64,
    pub mod_id: u16,
    pub base_seed: u32,
    pub clock: f64,
    pub vel: f32,
    pub target_note_pitch: f64,
    pub target_rack_tune: f64,
    pub phase_reset: bool,
    pub eff_retarget: bool,
    pub eff_legato: bool,
    pub has_in: bool,
    pub has_trig_in: bool,
    pub has_cv: bool,
    pub acid_vel_amount: Option<f32>,
}

/// Shared mutable trigger-allocation state carried across module slots during `finalize_trigger`.
pub(super) struct TriggerState<'a> {
    pub modal_banks: &'a mut [ModalBankSlot],
    pub next_modal_bank: usize,
    pub filter_banks: &'a mut [FilterBankSlot],
    pub vco_banks: &'a mut [VcoBankCache],
    pub aero_banks: &'a mut [AeroBankSlot],
    pub next_aero_bank: usize,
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
        stereo_mid_f64(self.cv_stereo)
    }
}

/// Shared per-frame voice context passed into [`VoiceModule::process`].
pub(super) struct ProcessCtx<'a> {
    pub sample_rate: f64,
    pub bpm: f64,
    pub note_pitch: f64,
    pub rack_tune: f64,
    pub velocity: f64,
    pub zone_pan: f32,
    pub control_tick: bool,
    pub use_fallback_gate: bool,
    pub fallback_env: f64,
    pub bank: &'a SampleBank,
    pub preview: Option<&'a Arc<SampleData>>,
    pub modal_banks: &'a mut [ModalBankSlot],
    pub filter_banks: &'a mut [FilterBankSlot],
    pub vco_banks: &'a mut [VcoBankCache],
    pub aero_banks: &'a mut [AeroBankSlot],
}

/// Delegate normalized parameter writes on a `Copy` module struct straight to
/// `cadence-core`'s `ModuleKind::write_normalized` SPOT with zero heap allocations.
#[inline]
pub(super) fn write_copy_module_normalized<T: Copy>(
    target: &mut T,
    wrap: fn(T) -> ModuleKind,
    unwrap: fn(ModuleKind) -> Option<T>,
    param: ModuleParam,
    norm: f32,
    total_frames: usize,
) -> bool {
    let mut kind = wrap(*target);
    if !kind.write_normalized(param, norm, total_frames) {
        return false;
    }
    if let Some(updated) = unwrap(kind) {
        *target = updated;
        true
    } else {
        false
    }
}

/// Advance an `f32` parameter one smoothing step and return `true` while it remains unsettled.
#[inline]
pub(super) fn smooth_f32_step(current: &mut f32, target: f32, coeff: f32) -> bool {
    let target = sanitize_sample(target);
    smooth_step_f32(current, target, coeff);
    *current != target
}

/// Advance an `f64` parameter one smoothing step and return `true` while it remains unsettled.
#[inline]
pub(super) fn smooth_f64_step(current: &mut f64, target: f64, coeff: f64) -> bool {
    let target = sanitize_sample_f64(target);
    smooth_step_f64(current, target, coeff);
    *current != target
}

/// Advance a [`LogSmoother`] one step, project its linear value into `out`, and return `true`
/// while the smoother has not yet snapped bit-identically to its target.
#[inline]
pub(super) fn smooth_log_f32_step(smoother: &mut LogSmoother, out: &mut f32, coeff: f64) -> bool {
    *out = smoother.step(coeff) as f32;
    !smoother.is_at_target()
}

/// Uniform zero-cost lifecycle contract implemented by all 12 modular voice nodes.
pub(super) trait VoiceModule {
    fn tag(&self) -> ModuleKindTag;
    fn target_params(&self) -> ModuleParams;
    fn write_target_normalized(
        &mut self,
        param: ModuleParam,
        norm: f32,
        total_frames: usize,
    ) -> bool;

    #[inline]
    fn sync_target_logs(&mut self) {}

    fn update_continuous(&mut self, src: &ModuleKind, module_id: u16, locks: VoiceLocks<'_>);
    fn on_trigger(&mut self, ctx: &TriggerCtx, state: &mut TriggerState<'_>);
    fn smooth_step(&mut self, s64: f64) -> bool;

    #[inline]
    fn control_tick(&mut self, _sample_rate: f64) {}

    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2];

    #[inline]
    fn on_note_off(&mut self, _has_lifetime_envs: bool) {}

    #[inline]
    fn on_force_release(&mut self, _sample_rate: f64, _rel_coeff: f64) {}

    #[inline]
    fn on_choke(&mut self, _sample_rate: f64, _choke_coeff: f64) {}

    #[inline]
    fn is_tail_quiet(&self, _banks: TailBanks<'_>) -> bool {
        true
    }
}

/// Single unified node slot owning its `current` params, `target` params, and DSP state,
/// making cross-variant param/state mismatches structurally unrepresentable.
#[derive(Clone, Copy, Debug)]
pub(super) enum ModuleNode {
    Vco(VcoNode),
    Aero(AeroNode),
    Sampler(SamplerNode),
    Noise(NoiseNode),
    Env(EnvNode),
    Lfo(LfoNode),
    Filter(FilterNode),
    Vca(VcaNode),
    Drive(DriveNode),
    LoFi(LoFiNode),
    Modal(ModalNode),
    Out(OutNode),
}

impl Default for ModuleNode {
    fn default() -> Self {
        Self::Out(OutNode::default())
    }
}

/// Exhaustive zero-cost static dispatch across all 12 [`ModuleNode`] variants.
macro_rules! dispatch_module_node {
    ($node:expr, |$inner:ident| $body:expr) => {
        match $node {
            ModuleNode::Vco($inner) => $body,
            ModuleNode::Aero($inner) => $body,
            ModuleNode::Sampler($inner) => $body,
            ModuleNode::Noise($inner) => $body,
            ModuleNode::Env($inner) => $body,
            ModuleNode::Lfo($inner) => $body,
            ModuleNode::Filter($inner) => $body,
            ModuleNode::Vca($inner) => $body,
            ModuleNode::Drive($inner) => $body,
            ModuleNode::LoFi($inner) => $body,
            ModuleNode::Modal($inner) => $body,
            ModuleNode::Out($inner) => $body,
        }
    };
}

impl ModuleNode {
    #[inline]
    pub(super) fn from_kind(kind: &ModuleKind, sample_rate: f64) -> Self {
        match kind {
            ModuleKind::Vco(m) => Self::Vco(VcoNode::new(*m)),
            ModuleKind::Aero(m) => Self::Aero(AeroNode::new(*m, sample_rate)),
            ModuleKind::Sampler(m) => Self::Sampler(SamplerNode::new(m.params(), sample_rate)),
            ModuleKind::Noise(m) => Self::Noise(NoiseNode::new(*m, sample_rate)),
            ModuleKind::Env(m) => Self::Env(EnvNode::new(*m, sample_rate)),
            ModuleKind::Lfo(m) => Self::Lfo(LfoNode::new(*m)),
            ModuleKind::Filter(m) => Self::Filter(FilterNode::new(*m, sample_rate)),
            ModuleKind::Vca(m) => Self::Vca(VcaNode::new(*m)),
            ModuleKind::Drive(m) => Self::Drive(DriveNode::new(*m, sample_rate)),
            ModuleKind::LoFi(m) => Self::LoFi(LoFiNode::new(*m, sample_rate)),
            ModuleKind::Modal(m) => Self::Modal(ModalNode::new(*m, sample_rate)),
            ModuleKind::Out(m) => Self::Out(OutNode::new(*m, sample_rate)),
        }
    }

    /// Stage base zone parameters into `target` without disturbing existing `current`
    /// or DSP state when the slot already holds the same module variant.
    #[inline]
    pub(super) fn stage_from_kind(&mut self, kind: &ModuleKind, sample_rate: f64) {
        match (self, kind) {
            (Self::Vco(n), ModuleKind::Vco(m)) => n.target = *m,
            (Self::Aero(n), ModuleKind::Aero(m)) => n.target = *m,
            (Self::Sampler(n), ModuleKind::Sampler(m)) => n.target = m.params(),
            (Self::Noise(n), ModuleKind::Noise(m)) => n.target = *m,
            (Self::Env(n), ModuleKind::Env(m)) => n.target = *m,
            (Self::Lfo(n), ModuleKind::Lfo(m)) => n.target = *m,
            (Self::Filter(n), ModuleKind::Filter(m)) => n.target = *m,
            (Self::Vca(n), ModuleKind::Vca(m)) => n.target = *m,
            (Self::Drive(n), ModuleKind::Drive(m)) => n.target = *m,
            (Self::LoFi(n), ModuleKind::LoFi(m)) => n.target = *m,
            (Self::Modal(n), ModuleKind::Modal(m)) => n.target = *m,
            (Self::Out(n), ModuleKind::Out(m)) => n.target = *m,
            (slot, other) => *slot = Self::from_kind(other, sample_rate),
        }
    }

    #[inline]
    pub(super) fn tag(&self) -> ModuleKindTag {
        dispatch_module_node!(self, |n| n.tag())
    }

    #[inline]
    pub(super) fn target_params(&self) -> ModuleParams {
        dispatch_module_node!(self, |n| n.target_params())
    }

    #[inline]
    pub(super) fn write_target_normalized(
        &mut self,
        param: ModuleParam,
        norm: f32,
        total_frames: usize,
    ) -> bool {
        dispatch_module_node!(self, |n| n.write_target_normalized(
            param,
            norm,
            total_frames
        ))
    }

    #[inline]
    pub(super) fn sync_target_logs(&mut self) {
        dispatch_module_node!(self, |n| n.sync_target_logs())
    }

    #[inline]
    pub(super) fn update_continuous(
        &mut self,
        src: &ModuleKind,
        module_id: u16,
        locks: VoiceLocks<'_>,
    ) {
        dispatch_module_node!(self, |n| n.update_continuous(src, module_id, locks))
    }

    #[inline]
    pub(super) fn on_trigger(&mut self, ctx: &TriggerCtx, state: &mut TriggerState<'_>) {
        dispatch_module_node!(self, |n| n.on_trigger(ctx, state))
    }

    #[inline]
    pub(super) fn smooth_step(&mut self, s64: f64) -> bool {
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
    pub(super) fn on_force_release(&mut self, sample_rate: f64, rel_coeff: f64) {
        dispatch_module_node!(self, |n| n.on_force_release(sample_rate, rel_coeff))
    }

    #[inline]
    pub(super) fn on_choke(&mut self, sample_rate: f64, choke_coeff: f64) {
        dispatch_module_node!(self, |n| n.on_choke(sample_rate, choke_coeff))
    }

    #[inline]
    pub(super) fn is_tail_quiet(&self, banks: TailBanks<'_>) -> bool {
        dispatch_module_node!(self, |n| n.is_tail_quiet(banks))
    }
}
