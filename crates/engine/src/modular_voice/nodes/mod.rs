//! Self-contained per-module voice nodes, uniform [`VoiceModule`] lifecycle trait,
//! and exhaustive zero-cost static dispatch (`dispatch_module_node!`).

/// Implement `VoiceModule::{tag, target_params, write_target_normalized}` uniformly
/// for a module node struct whose `self.target` mirrors its `ModuleKind` variant.
macro_rules! impl_voice_module_targets {
    ($variant:ident) => {
        #[inline]
        fn tag(&self) -> cadence_core::rack::ModuleKindTag {
            cadence_core::rack::ModuleKindTag::$variant
        }

        #[inline]
        fn target_params(&self) -> crate::modular_voice::ModuleParams {
            crate::modular_voice::ModuleParams::$variant(self.target)
        }

        #[inline]
        fn write_target_normalized(
            &mut self,
            param: cadence_core::rack::ModuleParam,
            norm: f32,
            total_frames: usize,
        ) -> bool {
            super::write_copy_module_normalized(
                &mut self.target,
                cadence_core::rack::ModuleKind::$variant,
                |k| match k {
                    cadence_core::rack::ModuleKind::$variant(m) => Some(m),
                    _ => None,
                },
                param,
                norm,
                total_frames,
            )
        }
    };
    (sampler: $variant:ident) => {
        #[inline]
        fn tag(&self) -> cadence_core::rack::ModuleKindTag {
            cadence_core::rack::ModuleKindTag::$variant
        }

        #[inline]
        fn target_params(&self) -> crate::modular_voice::ModuleParams {
            crate::modular_voice::ModuleParams::$variant(self.target)
        }

        #[inline]
        fn write_target_normalized(
            &mut self,
            param: cadence_core::rack::ModuleParam,
            norm: f32,
            total_frames: usize,
        ) -> bool {
            self.target.write_normalized(param, norm, total_frames)
        }
    };
}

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

use super::{ModuleParams, VoiceLockKey};
use cadence_core::dsp::{
    control_stride_last_tick, control_stride_mask, flush_denormal_f64, midi_to_hz,
    sanitize_clamp_f64, sanitize_sample, sanitize_sample_f64, semitones_to_ratio_f64,
    smooth_step_f32, smooth_step_f64, ModalResonator,
};
use cadence_core::music::{CONCERT_A4_HZ, CONCERT_A4_MIDI, MIDDLE_C_MIDI, SEMITONES_PER_OCTAVE};
use cadence_core::rack::{ModuleKind, ModuleKindTag, ModuleParam, PitchTracking};
use cadence_core::runtime::SampleBank;
use cadence_core::sampler::SampleData;
use std::sync::Arc;

/// Rising/falling gate trigger threshold for `InPort::TrigIn` edge detection.
pub(super) const TRIG_THRESHOLD: f64 = 0.5;
/// Minimum CV delta required to trigger a sub-rate coefficient refresh on modulated nodes.
pub(super) const CV_CHANGE_EPS: f64 = 1e-5;
/// Maximum pitch/transposition excursion in semitones (`±8 octaves = ±96 semitones`).
pub(super) const MAX_PITCH_OFFSET_SEMITONES: f64 = 96.0;
const MIN_CHROMATIC_PITCH: f64 = -64.0;
const MAX_CHROMATIC_PITCH: f64 = 180.0;
const MAX_FIXED_HZ_GUARD: f64 = 1e9;

/// Sub-rate CV decimation tracker shared by modulated voice nodes (`DriveNode`, `FilterNode`).
#[derive(Clone, Copy, Debug)]
pub(super) struct SubrateCvTracker {
    last_cv: f64,
    sub_counter: u32,
    subrate_mask: u32,
}

impl SubrateCvTracker {
    #[inline]
    pub(super) fn new(sample_rate: f64, target_hz: f64) -> Self {
        Self {
            last_cv: f64::NAN,
            sub_counter: 0,
            subrate_mask: control_stride_mask(sample_rate, target_hz),
        }
    }

    #[inline]
    pub(super) fn reconfigure(&mut self, sample_rate: f64, target_hz: f64, reset_cv: bool) {
        self.subrate_mask = control_stride_mask(sample_rate, target_hz);
        self.sub_counter = 0;
        if reset_cv {
            self.last_cv = f64::NAN;
        }
    }

    #[inline]
    pub(super) fn reset_cv(&mut self) {
        self.last_cv = f64::NAN;
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn mask(&self) -> u32 {
        self.subrate_mask
    }

    #[inline]
    pub(super) fn poll(
        &mut self,
        cv: f64,
        control_tick: bool,
        has_cv: bool,
        big_jump_threshold: f64,
        sub_tick_without_cv: bool,
    ) -> bool {
        let cv_uninit = !self.last_cv.is_finite();
        let cv_delta = if cv_uninit {
            0.0
        } else {
            (cv - self.last_cv).abs()
        };
        let sub_tick = self.sub_counter == 0;
        let big_jump = has_cv && cv_delta >= big_jump_threshold;
        let sub_trigger = sub_tick
            && if has_cv {
                cv_delta > CV_CHANGE_EPS
            } else {
                sub_tick_without_cv
            };
        let need_update = cv_uninit || control_tick || big_jump || sub_trigger;
        self.sub_counter = if need_update {
            1 & self.subrate_mask
        } else {
            self.sub_counter.wrapping_add(1) & self.subrate_mask
        };
        if need_update {
            self.last_cv = cv;
        }
        need_update
    }

    #[inline]
    pub(super) fn advance_no_cv_block(
        &mut self,
        start_ctrl: u32,
        ctrl_mask: u32,
        len: usize,
    ) -> bool {
        let last_tick = control_stride_last_tick(start_ctrl, ctrl_mask, len);
        let need_update = !self.last_cv.is_finite() || last_tick.is_some();
        if need_update {
            self.last_cv = 0.0;
        }
        self.sub_counter = match last_tick {
            Some(t) => (1u32.wrapping_add((len - 1 - t) as u32)) & self.subrate_mask,
            None => self.sub_counter.wrapping_add(len as u32) & self.subrate_mask,
        };
        need_update
    }
}

/// Filter key-tracking pitch offset in octaves relative to middle C (`C4 = MIDI 60`).
#[inline]
pub(super) fn filter_key_track_octaves(note_pitch: f64, key_tracking: f32) -> f64 {
    (note_pitch - f64::from(MIDDLE_C_MIDI)) / f64::from(SEMITONES_PER_OCTAVE)
        * f64::from(key_tracking)
}

/// Advance a single-precision smoother and return `true` when it has settled to `target`.
#[inline]
pub(super) fn smooth_f32_settled(current: &mut f32, target: f32, coeff: f32) -> bool {
    let target = sanitize_sample(target);
    smooth_step_f32(current, target, coeff);
    *current == target
}

/// Advance a double-precision smoother and return `true` when it has settled to `target`.
#[inline]
pub(super) fn smooth_f64_settled(current: &mut f64, target: f64, coeff: f64) -> bool {
    let target = sanitize_sample_f64(target);
    smooth_step_f64(current, target, coeff);
    *current == target
}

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
            sanitize_clamp_f64(
                offset,
                -MAX_PITCH_OFFSET_SEMITONES,
                MAX_PITCH_OFFSET_SEMITONES,
                0.0,
            ),
            sanitize_clamp_f64(p.fixed_hz, 0.0, MAX_FIXED_HZ_GUARD, CONCERT_A4_HZ),
        ),
        PitchTracking::Chromatic => (
            sanitize_clamp_f64(
                p.note_pitch + offset,
                MIN_CHROMATIC_PITCH,
                MAX_CHROMATIC_PITCH,
                f64::from(CONCERT_A4_MIDI),
            ),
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
    pub has_fm_in: bool,
    pub has_trig_in: bool,
    pub has_cv: bool,
    pub acid_vel_amount: Option<f32>,
}

/// Shared mutable trigger-allocation state carried across module slots during `finalize_trigger`.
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
    pub resonator_banks: &'a mut [ModalResonator],
}

/// Borrowed per-port slice bundle passed into [`VoiceModule::process_block`] for
/// acyclic sub-block execution.
pub(super) struct BlockInputs<'a> {
    pub in_audio: &'a [[f64; 2]],
    pub cv_stereo: &'a [[f64; 2]],
    pub pitch_cv: &'a [f64],
    pub fm_cycles: &'a [f64],
    pub pw_cv: &'a [f64],
    pub trig_in: &'a [f64],
    pub filter_env_level: &'a [f64],
    pub has_pitch_cv: bool,
    pub has_pw_cv: bool,
}

impl<'a> BlockInputs<'a> {
    #[inline]
    pub(super) fn frame(&self, i: usize) -> NodeInputs {
        NodeInputs {
            in_audio: self.in_audio[i],
            cv_stereo: self.cv_stereo[i],
            pitch_cv: self.pitch_cv[i],
            fm_cycles: self.fm_cycles[i],
            pw_cv: self.pw_cv[i],
            trig_in: self.trig_in[i],
            filter_env_level: self.filter_env_level[i],
        }
    }
}

/// Shared per-block voice context passed into [`VoiceModule::process_block`].
pub(super) struct BlockProcessCtx<'a> {
    pub sample_rate: f64,
    pub bpm: f64,
    pub note_pitch: f64,
    pub rack_tune: f64,
    pub velocity: f64,
    pub zone_pan: f32,
    pub start_ctrl: u32,
    pub ctrl_mask: u32,
    pub use_fallback_gate: bool,
    pub fallback_env: f64,
    pub bank: &'a SampleBank,
    pub preview: Option<&'a Arc<SampleData>>,
    pub resonator_banks: &'a mut [ModalResonator],
}

impl<'a> BlockProcessCtx<'a> {
    #[inline]
    pub(super) fn control_tick_at(&self, frame_idx: usize) -> bool {
        (self.start_ctrl.wrapping_add(frame_idx as u32) & self.ctrl_mask) == 0
    }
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

/// Shared per-frame fallback for [`VoiceModule::process_block`] implementations.
#[inline]
pub(super) fn process_block_per_frame<M: VoiceModule + ?Sized>(
    node: &mut M,
    inputs: &BlockInputs<'_>,
    ctx: &mut BlockProcessCtx<'_>,
    out: &mut [[f64; 2]],
) {
    let start_ctrl = ctx.start_ctrl;
    let ctrl_mask = ctx.ctrl_mask;
    let mut pctx = ProcessCtx {
        sample_rate: ctx.sample_rate,
        bpm: ctx.bpm,
        note_pitch: ctx.note_pitch,
        rack_tune: ctx.rack_tune,
        velocity: ctx.velocity,
        zone_pan: ctx.zone_pan,
        control_tick: false,
        use_fallback_gate: ctx.use_fallback_gate,
        fallback_env: ctx.fallback_env,
        bank: ctx.bank,
        preview: ctx.preview,
        resonator_banks: ctx.resonator_banks,
    };
    for (i, dst) in out.iter_mut().enumerate() {
        pctx.control_tick = (start_ctrl.wrapping_add(i as u32) & ctrl_mask) == 0;
        let frame_in = inputs.frame(i);
        let y = node.process(&frame_in, &mut pctx);
        *dst = [flush_denormal_f64(y[0]), flush_denormal_f64(y[1])];
    }
}

/// Delegate a single-frame [`VoiceModule::process`] call directly to [`VoiceModule::process_block`]
/// so nodes with vectorized block kernels maintain a single DSP implementation.
#[inline]
pub(super) fn process_single_frame_via_block<M: VoiceModule + ?Sized>(
    node: &mut M,
    inputs: &NodeInputs,
    ctx: &mut ProcessCtx<'_>,
) -> [f64; 2] {
    let binputs = BlockInputs {
        in_audio: std::slice::from_ref(&inputs.in_audio),
        cv_stereo: std::slice::from_ref(&inputs.cv_stereo),
        pitch_cv: std::slice::from_ref(&inputs.pitch_cv),
        fm_cycles: std::slice::from_ref(&inputs.fm_cycles),
        pw_cv: std::slice::from_ref(&inputs.pw_cv),
        trig_in: std::slice::from_ref(&inputs.trig_in),
        filter_env_level: std::slice::from_ref(&inputs.filter_env_level),
        has_pitch_cv: inputs.pitch_cv != 0.0,
        has_pw_cv: inputs.pw_cv != 0.0,
    };
    let mut bctx = BlockProcessCtx {
        sample_rate: ctx.sample_rate,
        bpm: ctx.bpm,
        note_pitch: ctx.note_pitch,
        rack_tune: ctx.rack_tune,
        velocity: ctx.velocity,
        zone_pan: ctx.zone_pan,
        start_ctrl: u32::from(!ctx.control_tick),
        ctrl_mask: 1,
        use_fallback_gate: ctx.use_fallback_gate,
        fallback_env: ctx.fallback_env,
        bank: ctx.bank,
        preview: ctx.preview,
        resonator_banks: ctx.resonator_banks,
    };
    let mut out = [[0.0; 2]; 1];
    node.process_block(&binputs, &mut bctx, &mut out);
    out[0]
}

/// Uniform zero-cost lifecycle contract implemented by all 11 modular voice nodes.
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

    #[inline]
    fn on_gate_retrig(&mut self, _sample_rate: f64, _vel: f32, _seed: u32) {}

    /// Advance all parameter smoothers by one sample and return `true` when all are settled.
    fn smooth_step(&mut self, s64: f64) -> bool;

    #[inline]
    fn control_tick(&mut self, _sample_rate: f64) {}

    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2];

    /// Process a contiguous acyclic sub-block (`1..=AUDIO_SUB_BLOCK_FRAMES`) into `out`,
    /// flushing denormals identically to the per-frame path.
    #[inline]
    fn process_block(
        &mut self,
        inputs: &BlockInputs<'_>,
        ctx: &mut BlockProcessCtx<'_>,
        out: &mut [[f64; 2]],
    ) {
        process_block_per_frame(self, inputs, ctx, out);
    }

    #[inline]
    fn on_note_off(&mut self, _has_lifetime_envs: bool) {}

    #[inline]
    fn on_force_release(&mut self, _sample_rate: f64, _rel_coeff: f64) {}

    #[inline]
    fn on_choke(&mut self, _sample_rate: f64, _choke_coeff: f64) {}

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        true
    }
}

/// Single unified node slot owning its `current` params, `target` params, and DSP state,
/// making cross-variant param/state mismatches structurally unrepresentable.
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

/// Exhaustive zero-cost static dispatch across all 11 [`ModuleNode`] variants.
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
    #[inline]
    pub(super) fn from_kind(kind: &ModuleKind, sample_rate: f64) -> Self {
        match kind {
            ModuleKind::Vco(m) => Self::Vco(VcoNode::new(*m)),
            ModuleKind::Sampler(m) => Self::Sampler(SamplerNode::new(m.params(), sample_rate)),
            ModuleKind::Noise(m) => Self::Noise(NoiseNode::new(*m, sample_rate)),
            ModuleKind::Env(m) => Self::Env(EnvNode::new(*m, sample_rate)),
            ModuleKind::Lfo(m) => Self::Lfo(LfoNode::new(*m)),
            ModuleKind::Filter(m) => Self::Filter(FilterNode::new(*m, sample_rate)),
            ModuleKind::Vca(m) => Self::Vca(VcaNode::new(*m)),
            ModuleKind::Drive(m) => Self::Drive(DriveNode::new(*m, sample_rate)),
            ModuleKind::LoFi(m) => Self::LoFi(LoFiNode::new(*m, sample_rate)),
            ModuleKind::Resonator(m) => Self::Resonator(ResonatorNode::new(*m)),
            ModuleKind::Out(m) => Self::Out(OutNode::new(*m, sample_rate)),
        }
    }

    /// Stage base zone parameters into `target` without disturbing existing `current`
    /// or DSP state when the slot already holds the same module variant.
    #[inline]
    pub(super) fn stage_from_kind(&mut self, kind: &ModuleKind, sample_rate: f64) {
        match (self, kind) {
            (Self::Vco(n), ModuleKind::Vco(m)) => n.target = *m,
            (Self::Sampler(n), ModuleKind::Sampler(m)) => n.target = m.params(),
            (Self::Noise(n), ModuleKind::Noise(m)) => n.target = *m,
            (Self::Env(n), ModuleKind::Env(m)) => n.target = *m,
            (Self::Lfo(n), ModuleKind::Lfo(m)) => n.target = *m,
            (Self::Filter(n), ModuleKind::Filter(m)) => n.target = *m,
            (Self::Vca(n), ModuleKind::Vca(m)) => n.target = *m,
            (Self::Drive(n), ModuleKind::Drive(m)) => n.target = *m,
            (Self::LoFi(n), ModuleKind::LoFi(m)) => n.target = *m,
            (Self::Resonator(n), ModuleKind::Resonator(m)) => n.target = *m,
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
    pub(super) fn on_gate_retrig(&mut self, sample_rate: f64, vel: f32, seed: u32) {
        dispatch_module_node!(self, |n| n.on_gate_retrig(sample_rate, vel, seed))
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
    pub(super) fn process_block(
        &mut self,
        inputs: &BlockInputs<'_>,
        ctx: &mut BlockProcessCtx<'_>,
        out: &mut [[f64; 2]],
    ) {
        dispatch_module_node!(self, |n| n.process_block(inputs, ctx, out))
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
    pub(super) fn is_tail_quiet(&self, resonator_banks: &[ModalResonator]) -> bool {
        dispatch_module_node!(self, |n| n.is_tail_quiet(resonator_banks))
    }
}
