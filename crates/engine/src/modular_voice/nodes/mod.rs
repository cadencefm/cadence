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
use cadence_dsp::pitch::{midi_to_hz, semitones_to_ratio, MOST_SEMITONES};
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::smooth::Pace;
use cadence_dsp::tempo::Bpm;
use cadence_id::ModuleId;
use cadence_notation::spec::Span;
use cadence_playback::samples::SampleBank;
use cadence_sound::instrument::{
    ModuleKind, ModuleKindTag, ModuleParam, ModuleSettings, PitchTracking, UpdatePolicy,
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
    pub tune_semitones: f64,
    pub fine_cents: f32,
    pub pitch_cv: f64,
}

/// Compute the cache-keyable `(pitch_arg, fixed_hz_for_mode)` coordinate for a pitch-tracked node:
/// - `Fixed`: `(semitone_offset, fixed_hz)`
/// - `Chromatic`: `(midi_note, 0.0)`
///
/// The offset is held within [`MOST_SEMITONES`], as no offset when it is not a number;
/// the fixed frequency and the note are what the zone and the voice hold.
#[inline]
pub(super) fn tracked_pitch_arg(p: TrackedPitch) -> (f64, f64) {
    let offset = p.rack_tune + p.tune_semitones + f64::from(p.fine_cents) * 0.01 + p.pitch_cv;
    let offset = sanitize_clamp(offset, -MOST_SEMITONES, MOST_SEMITONES, 0.0);
    match p.mode {
        PitchTracking::Fixed => (offset, p.fixed_hz),
        PitchTracking::Chromatic => (p.note_pitch + offset, 0.0),
    }
}

/// What one setting of a kind of module may be and where it rests, as sound's table
/// lends it, taken where a node is made.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lent {
    low: f32,
    high: f32,
    rest: f32,
}

impl Lent {
    /// The range and the rest of `param` on a module of `kind`.
    pub(super) fn of(kind: ModuleKindTag, param: ModuleParam) -> Self {
        let spec = kind.spec(param).unwrap_or(*param.spec());
        let Span { low, high } = spec.span();
        Self {
            low,
            high,
            rest: spec.default(),
        }
    }

    /// A setting moved by a modulation, held to the setting's range: past either end
    /// it is that end, and when it is not a number it is the rest.
    #[inline]
    pub(super) fn hold(self, moved: f64) -> f64 {
        let [low, high, rest] = [self.low, self.high, self.rest].map(f64::from);
        sanitize_clamp(moved, low, high, rest)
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
    pub output_gate: f64,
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

    /// Aims the smoother(s) for `param` toward `self.target()` at `pace`, leaving
    /// sibling parameters' active ramps or glides undisturbed.
    fn sync_param(&mut self, param: ModuleParam, pace: Pace);

    /// Aims every smoothed parameter of this module toward `self.target()` at `pace`.
    #[inline]
    fn sync_targets(&mut self, pace: Pace) {
        for &param in Self::Settings::KIND.params() {
            self.sync_param(param, pace);
        }
    }

    fn on_trigger(&mut self, ctx: &TriggerCtx, state: &mut TriggerState<'_>);
    fn smooth_step(&mut self, s64: f64);

    #[inline]
    fn control_tick(&mut self, _sample_rate: f64) {}

    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2];

    #[inline]
    fn on_note_off(&mut self) {}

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
/// those `held` names, gliding only the parameters that were followed.
#[inline]
fn followed<N: VoiceModule>(
    node: &mut N,
    written: &ModuleKind,
    held: impl Fn(ModuleParam) -> bool,
) {
    if let Some(written) = N::Settings::of(written) {
        node.target().follow(&written, &held);
        for &param in N::Settings::KIND.params() {
            if param.policy() == UpdatePolicy::Continuous && !held(param) {
                node.sync_param(param, Pace::Glide);
            }
        }
    }
}

/// The kind of module a node runs.
#[inline]
fn kind_of<N: VoiceModule>(_: &N) -> ModuleKindTag {
    N::Settings::KIND
}

/// Makes, from one table of the kinds of module a voice runs, each with the node that
/// runs it and how one is made at the voice's rate: the node enum, the macro that runs
/// the same code on whichever kind a place holds, and the builder.
macro_rules! module_nodes {
    ($d:tt ($rate:ident, $source:ident) $($kind:ident($node:ident): $module:ident => $made:expr,)+) => {
        /// The node in one place of a voice: the settings and the signal state of one
        /// kind of module, which cannot be of two kinds.
        #[derive(Clone, Copy, Debug)]
        pub(super) enum ModuleNode {
            $($kind($node),)+
        }

        /// Runs the same code on the node of whichever kind a place holds.
        macro_rules! dispatch_module_node {
            ($d node:expr, |$d inner:ident| $d body:expr) => {
                match $d node {
                    $(ModuleNode::$kind($d inner) => $d body,)+
                }
            };
        }

        // Each node runs the settings of the kind it is entered for, or the program is
        // not built.
        $(
            const _: () = assert!(
                matches!(
                    <<$node as VoiceModule>::Settings as ModuleSettings>::KIND,
                    ModuleKindTag::$kind
                ),
                concat!(stringify!($node), " runs another kind's settings than ", stringify!($kind)),
            );
        )+

        impl ModuleNode {
            /// A node for a module, at rest, at the voice's rate. A sampler is told
            /// where its sample comes from.
            #[inline]
            pub(super) fn from_kind(kind: &ModuleKind, $rate: f64, $source: Source) -> Self {
                match kind {
                    $(ModuleKind::$kind($module) => Self::$kind($made),)+
                }
            }
        }
    };
}

module_nodes! {$ (sample_rate, source)
    Vco(VcoNode): m => VcoNode::new(*m),
    Sampler(SamplerNode): m => SamplerNode::new(m.params, sample_rate, source),
    Noise(NoiseNode): m => NoiseNode::new(*m, sample_rate),
    Env(EnvNode): m => EnvNode::new(*m, sample_rate),
    Lfo(LfoNode): m => LfoNode::new(*m),
    Filter(FilterNode): m => FilterNode::new(*m, sample_rate),
    Vca(VcaNode): m => VcaNode::new(*m),
    Drive(DriveNode): m => DriveNode::new(*m, sample_rate),
    LoFi(LoFiNode): m => LoFiNode::new(*m, sample_rate),
    Resonator(ResonatorNode): m => ResonatorNode::new(*m),
    Out(OutNode): m => OutNode::new(*m),
}

/// Points the node a place holds at a module's settings for the note about to start.
/// A node that already runs this kind of module keeps the settings it has reached and
/// its signal state; a node of another kind is replaced by one made at rest.
#[inline]
pub(super) fn stage(node: &mut ModuleNode, kind: &ModuleKind, sample_rate: f64, source: Source) {
    if dispatch_module_node!(node, |n| staged(n, kind)) {
        if let ModuleNode::Sampler(sampler) = node {
            sampler.play_from(source);
        }
        return;
    }
    *node = ModuleNode::from_kind(kind, sample_rate, source);
}

impl ModuleNode {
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

    /// Moves one setting along its dial and aims only that parameter's smoother at
    /// `pace`, leaving sibling parameters' active ramps or glides untouched.
    #[inline]
    pub(super) fn dial_paced(&mut self, param: ModuleParam, position: f32, pace: Pace) {
        dispatch_module_node!(self, |n| {
            n.target().set_position(param, position);
            n.sync_param(param, pace);
        })
    }

    /// Takes from a module every setting that reaches a sounding voice at once, but
    /// for those `held` names. A module of another kind is not followed.
    #[inline]
    pub(super) fn follow(&mut self, written: &ModuleKind, held: impl Fn(ModuleParam) -> bool) {
        dispatch_module_node!(self, |n| followed(n, written, &held))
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
    pub(super) fn on_note_off(&mut self) {
        dispatch_module_node!(self, |n| n.on_note_off())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pitch_is_moved_by_no_more_than_the_most_semitones_and_by_none_when_not_a_number() {
        let moved = |mode: PitchTracking, pitch_cv: f64| {
            tracked_pitch_arg(TrackedPitch {
                mode,
                fixed_hz: 440.0,
                note_pitch: 60.0,
                rack_tune: 0.5,
                tune_semitones: 2.0,
                fine_cents: 50.0,
                pitch_cv,
            })
        };
        // Tuned 0.5 + 2 + 0.5 = 3 semitones up, and a cable moves it on.
        assert_eq!(moved(PitchTracking::Fixed, 4.0), (7.0, 440.0));
        assert_eq!(moved(PitchTracking::Fixed, 20_000.0), (12_000.0, 440.0));
        assert_eq!(moved(PitchTracking::Fixed, -20_000.0), (-12_000.0, 440.0));
        assert_eq!(moved(PitchTracking::Fixed, f64::NAN), (0.0, 440.0));
        assert_eq!(moved(PitchTracking::Chromatic, 4.0), (67.0, 0.0));
        assert_eq!(moved(PitchTracking::Chromatic, 20_000.0), (12_060.0, 0.0));
        assert_eq!(moved(PitchTracking::Chromatic, f64::NAN), (60.0, 0.0));
    }
}
