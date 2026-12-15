//! One voice of a zone: the zone's compiled graph run a frame at a time, in `f64`
//! on stereo wires, with a cable that closes a loop carrying the frame before.
//!
//! Once a voice is made nothing here allocates, locks or panics. All the signal math
//! is `cadence_dsp`'s.

#[cfg(test)]
pub(crate) mod fixture;
mod nodes;
mod struck;

pub use struck::Struck;

use cadence_dsp::fade::{CHOKE_MS, FAST_RELEASE_MS, TAIL_SILENCE_FLOOR_F64};
use cadence_dsp::finite::{flush_denormal, sanitize_sample};
use cadence_dsp::gain::stereo_mid;
use cadence_dsp::osc::fm_depth_from_amount;
use cadence_dsp::rate::{control_stride_mask, sanitize_sample_rate};
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::smooth::{decay_coeff_60db_ms, glide_coeff_ms, one_pole_coeff_ms, smooth_step};
use cadence_dsp::tempo::Bpm;
use cadence_id::{CableId, ModuleId, RackId, ZoneId};
use cadence_notation::note::MidiNote;
use cadence_playback::samples::SampleBank;
use cadence_sound::control::MAX_NOTE_CONTROLS;
use cadence_sound::instrument::{
    cable_amount_spec, cable_signal_level, Common, CompiledCable, CompiledGraph, FrameControls,
    InPort, ModuleKindTag, ModuleParam, PitchTracking, Playing, UpdatePolicy, VoiceMode,
    VoiceSettings, Zone, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE, MAX_RESONATORS_PER_ZONE,
};
use cadence_sound::sample::{ModuleSampleKey, SampleData};
use nodes::{ModuleNode, NodeInputs, ProcessCtx, Source, TriggerCtx, TriggerState};

const VOICE_CONTROL_RATE_HZ: f64 = 3_000.0;
/// How long a voice waits, once what decides its length is over, for what rings on
/// in it to go quiet. A tail that outlasts the wait is faded out ([`Closing`]).
const DEFAULT_TAIL_TIMEOUT_SEC: f64 = 2.0;
/// The longest a voice waits for a resonator to ring out: a bright mode of twelve
/// seconds falls below -120 dB within it. A tail that goes quiet ends the voice sooner.
const MAX_RESONATOR_TAIL_SEC: f64 = 28.0;
/// How many times a resonator's decay time a voice waits for it: the most brightness
/// stretches a decay, twice over for -120 dB, with room to spare.
const RESONATOR_TAIL_SAFETY_MULT: f64 = 3.2;

/// The most settings one note holds of its voice: as many as a note carries locks,
/// each of which holds one.
const MAX_VOICE_LOCKS: usize = MAX_NOTE_CONTROLS;

/// How a note starts a voice.
#[derive(Clone, Copy, Debug)]
pub struct VoiceStart {
    pub note: MidiNote,
    pub velocity: Struck,
    /// How long the note is held, in frames. A note with no length is held until
    /// [`ModularVoice::note_off`].
    pub gate_frames: Option<u32>,
    pub seed: u32,
    /// Where free-running oscillators and LFOs are in their cycle, for a zone that
    /// does not reset phase.
    pub clock_seconds: f64,
    /// The pitch the zone's last note reached, as a fractional key, for a note that
    /// glides in from it and takes over no sounding voice.
    pub glide_from_pitch: Option<f64>,
}

/// Where the samplers of a voice find their samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleSource {
    /// The song's sample bank, under the rack and the zone the voice plays.
    Rack { rack: RackId, zone: ZoneId },
    /// The sample being auditioned by itself.
    Preview,
}

/// A zone as one note plays it.
#[derive(Clone, Copy)]
pub struct ZoneTriggerSpec<'a> {
    /// The zone as it is written, which carries the order its graph runs in.
    pub zone: &'a Zone,
    pub samples: SampleSource,
    pub sample_rate: f64,
    pub bpm: Bpm,
    /// How the zone plays this note: as written, with whatever moves or locks it for
    /// the note. A root that is not the zone's own takes the samplers' roots with it.
    pub playing: Playing,
    /// What the zone's instrument does to this note, likewise. A voice takes its
    /// tuning from it; the rest is applied to what the voice gives out.
    pub common: Common,
}

/// The samples a voice may play from while it renders.
#[derive(Clone, Copy)]
pub struct Samples<'a> {
    pub bank: &'a SampleBank,
    /// The sample being auditioned by itself, when one is loaded.
    pub preview: Option<&'a SampleData>,
}

/// A module or a cable of the zone a voice plays, as something whose signal is watched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Watched {
    Module(ModuleId),
    Cable(CableId),
}

/// One setting a note's locks hold of its voice. While the note sounds, what is
/// written to the zone does not move it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    Setting {
        module: ModuleId,
        param: ModuleParam,
    },
    Amount(CableId),
}

/// What one note's locks hold of its voice.
#[derive(Clone, Copy, Debug)]
struct Locks {
    held: [Option<Held>; MAX_VOICE_LOCKS],
    count: usize,
}

impl Locks {
    const NONE: Self = Self {
        held: [None; MAX_VOICE_LOCKS],
        count: 0,
    };

    #[inline]
    fn holds(&self, held: Held) -> bool {
        self.held[..self.count].contains(&Some(held))
    }

    /// Holds one more. A note has no more locks than there is room for; were it
    /// handed more, the rest would move the voice and not be held.
    #[inline]
    fn hold(&mut self, held: Held) {
        if self.holds(held) {
            return;
        }
        if let Some(free) = self.held.get_mut(self.count) {
            *free = Some(held);
            self.count += 1;
        }
    }
}

/// A voice whose tail has outlasted its wait, going ever more quietly: 60 dB down in
/// [`FAST_RELEASE_MS`], as a voice let go at once is, and over once it is silent.
#[derive(Clone, Copy, Debug)]
struct Closing {
    level: f64,
    coeff: f64,
}

/// One voice of a zone.
///
/// Not `Copy`: its nodes take some twelve kilobytes, and a voice is made once on the
/// heap ([`ModularVoice::idle`]) and played many times.
#[derive(Debug)]
pub struct ModularVoice {
    active: bool,
    released: bool,
    sample_rate: f64,
    bpm: Bpm,
    age: u64,
    gate_frames: Option<u32>,
    voice_settings: VoiceSettings,
    glide_coeff: f64,
    cached_glide_ms: f32,
    zone_root_midi: u8,
    note_pitch: f64,
    target_note_pitch: f64,
    velocity: f64,
    target_velocity: f64,
    zone_pan: f32,
    target_zone_pan: f32,
    rack_tune: f64,
    target_rack_tune: f64,
    smoothing: f64,
    control_counter: u32,
    control_mask: u32,
    tail_frames: u32,
    tail_elapsed_frames: u32,
    has_resonator: bool,
    closing: Option<Closing>,

    // The gate a zone with no envelope that decides its length is closed by.
    fallback_env: f64,
    fallback_releasing: bool,
    fallback_release_coeff: f64,
    sampler_only: bool,
    sampler_only_one_shot: bool,
    any_sampler_has_trig_in: bool,

    /// The graph of the zone last played. None until a zone is.
    graph: Option<CompiledGraph>,

    // Each cable's amount as it is and as it is moving to, by its place in the graph.
    cable_current: [f32; MAX_CABLES_PER_ZONE],
    cable_target: [f32; MAX_CABLES_PER_ZONE],
    // One node for each slot of the graph, and the resonators' mode banks, both made
    // once with the voice.
    nodes: Box<[ModuleNode]>,
    resonator_banks: Box<[ModalResonator]>,

    // What each slot put out this frame and the frame before; a cable that closes a
    // loop reads the frame before.
    slots: [[f64; 2]; MAX_MODULES_PER_ZONE],
    prev_slots: [[f64; 2]; MAX_MODULES_PER_ZONE],
    /// How far each slot is passed by, from 0 (running) to 1 (passed by), moved
    /// without a click.
    bypass_mix: [f64; MAX_MODULES_PER_ZONE],
    bypass_target: [f64; MAX_MODULES_PER_ZONE],

    locks: Locks,
}

/// A voice with a zone loaded for the note about to start. What moves or locks a
/// setting for this note is said here, and then the note starts.
#[must_use = "the note has not started"]
pub struct Staged<'v> {
    voice: &'v mut ModularVoice,
    same_modules: bool,
}

impl Staged<'_> {
    /// Moves a setting of a module to a place along its dial for this note. `hold`
    /// keeps what is written to the zone from moving it while the note sounds. A
    /// module the zone does not have is passed over, as is a cable or a sampler below:
    /// a note that waited to start may name what was since taken out of its zone.
    #[inline]
    pub fn dial(&mut self, module: ModuleId, param: ModuleParam, position: f32, hold: bool) {
        if let Some(node) = self.voice.node_mut(module) {
            node.dial(param, position);
            if hold {
                self.voice.locks.hold(Held::Setting { module, param });
            }
        }
    }

    /// Moves a cable's amount to a place along its dial for this note, and holds it
    /// likewise.
    #[inline]
    pub fn cable(&mut self, cable: CableId, position: f32, hold: bool) {
        if self.voice.dial_cable(cable, position) && hold {
            self.voice.locks.hold(Held::Amount(cable));
        }
    }

    /// Moves the edges of what a sampler plays and loops for this note, measured
    /// against its sample of `frames` frames.
    #[inline]
    pub fn frames(&mut self, module: ModuleId, controls: FrameControls, frames: usize) {
        if let Some(ModuleNode::Sampler(sampler)) = self.voice.node_mut(module) {
            sampler.set_frames(controls, frames);
        }
    }

    /// Starts the note from rest.
    #[inline]
    pub fn start(self, start: VoiceStart) {
        self.voice.begin(start, false, false);
    }

    /// Starts the note in place of the one the voice is sounding, as a zone played one
    /// note at a time does: the voice carries on from where it is, and with `legato`
    /// its envelopes carry on too. A voice that is silent, or was playing other
    /// modules, starts from rest.
    #[inline]
    pub fn take_over(self, start: VoiceStart, legato: bool) {
        self.voice.begin(start, self.same_modules, legato);
    }
}

/// The lowest rate a voice runs at; a slower one is run as this.
const LOWEST_RATE: f64 = 8_000.0;

/// The rate a voice runs at when it is asked for `sample_rate`.
fn voice_rate(sample_rate: f64) -> f64 {
    sanitize_sample_rate(sample_rate).max(LOWEST_RATE)
}

impl ModularVoice {
    /// A silent voice, on the heap.
    pub fn idle(sample_rate: f64) -> Box<Self> {
        let sr = voice_rate(sample_rate);
        Box::new(Self {
            active: false,
            released: true,
            sample_rate: sr,
            bpm: Bpm::DEFAULT,
            age: 0,
            gate_frames: None,
            voice_settings: VoiceSettings::default(),
            glide_coeff: 1.0,
            cached_glide_ms: 0.0,
            zone_root_midi: 60,
            note_pitch: 60.0,
            target_note_pitch: 60.0,
            velocity: 0.0,
            target_velocity: 0.0,
            zone_pan: 0.0,
            target_zone_pan: 0.0,
            rack_tune: 0.0,
            target_rack_tune: 0.0,
            smoothing: one_pole_coeff_ms(5.0, sr),
            control_counter: 0,
            control_mask: control_stride_mask(sr, VOICE_CONTROL_RATE_HZ),
            tail_frames: (sr * DEFAULT_TAIL_TIMEOUT_SEC) as u32,
            tail_elapsed_frames: 0,
            has_resonator: false,
            closing: None,
            fallback_env: 0.0,
            fallback_releasing: false,
            fallback_release_coeff: decay_coeff_60db_ms(FAST_RELEASE_MS, sr),
            sampler_only: false,
            sampler_only_one_shot: false,
            any_sampler_has_trig_in: false,
            graph: None,
            cable_current: [0.0; MAX_CABLES_PER_ZONE],
            cable_target: [0.0; MAX_CABLES_PER_ZONE],
            nodes: vec![ModuleNode::default(); MAX_MODULES_PER_ZONE].into_boxed_slice(),
            resonator_banks: vec![ModalResonator::new(sr); MAX_RESONATORS_PER_ZONE]
                .into_boxed_slice(),
            slots: [[0.0; 2]; MAX_MODULES_PER_ZONE],
            prev_slots: [[0.0; 2]; MAX_MODULES_PER_ZONE],
            bypass_mix: [0.0; MAX_MODULES_PER_ZONE],
            bypass_target: [0.0; MAX_MODULES_PER_ZONE],
            locks: Locks::NONE,
        })
    }

    #[inline]
    pub fn deactivate(&mut self) {
        self.active = false;
        self.released = true;
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The graph of the zone the voice last played.
    #[inline]
    pub fn graph(&self) -> Option<&CompiledGraph> {
        self.graph.as_ref()
    }

    /// The envelopes that decide when the voice is over.
    #[inline]
    fn lifetime_envs(&self) -> &[u8] {
        self.graph
            .as_ref()
            .map_or(&[], CompiledGraph::lifetime_envs)
    }

    /// The samplers, which decide it where no envelope does.
    #[inline]
    fn sampler_slots(&self) -> &[u8] {
        self.graph
            .as_ref()
            .map_or(&[], CompiledGraph::sampler_slots)
    }

    /// The nodes the graph runs, in the order it runs them.
    #[inline]
    fn running(&self) -> &[ModuleNode] {
        let count = self.graph.as_ref().map_or(0, |graph| graph.ops().len());
        self.nodes.get(..count).unwrap_or(&[])
    }

    #[inline]
    fn running_mut(&mut self) -> &mut [ModuleNode] {
        let count = self.graph.as_ref().map_or(0, |graph| graph.ops().len());
        self.nodes.get_mut(..count).unwrap_or(&mut [])
    }

    #[inline]
    pub fn is_releasing(&self) -> bool {
        if !self.active || self.released {
            return true;
        }
        let (envs, samplers) = (self.lifetime_envs(), self.sampler_slots());
        if !envs.is_empty() {
            return envs.iter().all(|&s| match self.nodes.get(usize::from(s)) {
                Some(ModuleNode::Env(node)) => node.is_releasing(),
                _ => true,
            });
        }
        if self.sampler_only && !samplers.is_empty() {
            return samplers
                .iter()
                .all(|&s| match self.nodes.get(usize::from(s)) {
                    Some(ModuleNode::Sampler(node)) => node.is_releasing(),
                    _ => true,
                });
        }
        self.fallback_releasing
    }

    /// Whether its tail has outlasted its wait and is fading out.
    #[inline]
    pub const fn is_closing(&self) -> bool {
        self.active && self.closing.is_some()
    }

    #[inline]
    pub fn current_level(&self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let (envs, samplers) = (self.lifetime_envs(), self.sampler_slots());
        if !envs.is_empty() {
            let mut max_env = 0.0_f64;
            for &s in envs {
                if let Some(ModuleNode::Env(node)) = self.nodes.get(usize::from(s)) {
                    max_env = max_env.max(node.level());
                }
            }
            return (max_env * self.velocity) as f32;
        }
        if self.sampler_only && !samplers.is_empty() {
            let mut max_s = 0.0_f64;
            for &s in samplers {
                if let Some(ModuleNode::Sampler(node)) = self.nodes.get(usize::from(s)) {
                    max_s = max_s.max(node.level());
                }
            }
            return (max_s * self.velocity) as f32;
        }
        (self.fallback_env * self.velocity) as f32
    }

    /// The pitch the voice is at, as a fractional key, glide included.
    #[inline]
    pub fn current_note_pitch(&self) -> f64 {
        self.note_pitch
    }

    /// The pitch its last note asked for.
    #[inline]
    pub fn target_note_pitch(&self) -> f64 {
        self.target_note_pitch
    }

    /// Whether its zone is played one note at a time.
    #[inline]
    pub fn is_mono(&self) -> bool {
        self.voice_settings.voice_mode == VoiceMode::Mono
    }

    /// Loads a zone for the note about to start: its graph, and each module's
    /// settings as what the voice's nodes move towards. Nothing the voice is sounding
    /// is disturbed until the note starts, so a note that takes over can carry on
    /// from it.
    pub fn stage(&mut self, spec: &ZoneTriggerSpec<'_>) -> Staged<'_> {
        let ZoneTriggerSpec {
            zone,
            samples,
            sample_rate,
            bpm,
            playing,
            common,
        } = *spec;
        let graph = zone.graph().compiled();
        let root_moved = i16::from(playing.root_midi()) - i16::from(zone.playing().root_midi());
        let sr = voice_rate(sample_rate);
        let held = self.graph.as_ref().filter(|_| self.active);
        let same_modules = held.is_some_and(|held| held.same_modules(graph));
        self.sample_rate = sr;
        self.control_mask = control_stride_mask(sr, VOICE_CONTROL_RATE_HZ);
        self.bpm = bpm;
        self.smoothing = one_pole_coeff_ms(5.0, sr);
        self.voice_settings = playing.voice();
        self.sync_glide_coeff();
        self.zone_root_midi = playing.root_midi();
        self.aim(playing, common);
        self.locks = Locks::NONE;

        let modules = zone.graph().modules();
        let slots = self.nodes.iter_mut().zip(self.bypass_target.iter_mut());
        for (op, (node, bypass)) in graph.ops().iter().zip(slots) {
            let Some(module) = modules.get(usize::from(op.module_index)) else {
                *node = ModuleNode::default();
                *bypass = 0.0;
                continue;
            };
            let source = match samples {
                SampleSource::Preview => Source::Preview,
                SampleSource::Rack { rack, zone } => Source::bank(ModuleSampleKey {
                    rack,
                    zone,
                    module: op.module_id,
                }),
            };
            node.stage(&module.kind, sr, source);
            if let (ModuleNode::Sampler(sampler), true) = (&mut *node, root_moved != 0) {
                sampler.move_root(root_moved);
            }
            let passed_by = module.bypassed && module.kind.tag().is_bypassable();
            *bypass = if passed_by { 1.0 } else { 0.0 };
        }
        for (cable, target) in graph.cables().iter().zip(self.cable_target.iter_mut()) {
            *target = sanitize_sample(cable.amount);
        }
        self.graph = Some(graph.clone());

        Staged {
            voice: self,
            same_modules,
        }
    }

    /// Moves a cable's amount, as it is moving to, to a place along its dial. False
    /// for a cable the graph does not have.
    #[inline]
    fn dial_cable(&mut self, cable: CableId, position: f32) -> bool {
        let amount = self.graph.as_ref().and_then(|graph| {
            let place = graph.cable_index_for_id(cable)?;
            let cable = graph.cables().get(place)?;
            let onto = graph.ops().get(usize::from(cable.to_slot))?;
            let amount = cable_amount_spec(onto.kind, cable.to_port).denormalize(position);
            Some((place, amount))
        });
        let target =
            amount.and_then(|(place, amount)| Some((self.cable_target.get_mut(place)?, amount)));
        match target {
            Some((target, amount)) => {
                *target = amount;
                true
            }
            None => false,
        }
    }

    #[inline]
    fn sync_glide_coeff(&mut self) {
        let ms = self.voice_settings.glide_ms();
        self.cached_glide_ms = ms;
        self.glide_coeff = glide_coeff_ms(ms, self.sample_rate);
    }

    /// Whether every envelope that decides the voice's length runs through once
    /// whatever the key does. `target` asks it of the note about to start.
    fn all_lifetime_envs_one_shot(&self, target: bool) -> bool {
        let envs = self.lifetime_envs();
        if envs.is_empty() {
            return false;
        }
        envs.iter().all(|&s| match self.nodes.get(usize::from(s)) {
            Some(ModuleNode::Env(node)) => node.runs_once(target),
            _ => false,
        })
    }

    /// Starts a note on the zone that was staged. With `take_over` a voice that is
    /// sounding carries on from its note instead of starting from rest, and with
    /// `legato` its envelopes carry on too, where they are not releasing and do not
    /// run through once whatever the key does.
    fn begin(&mut self, start: VoiceStart, take_over: bool, legato: bool) {
        let sr = self.sample_rate;
        let vel = start.velocity.get();
        self.target_velocity = f64::from(vel);
        let was_active = self.active;
        let was_releasing = self.is_releasing();
        let prev_all_one_shot = self.all_lifetime_envs_one_shot(false);
        let next_all_one_shot = self.all_lifetime_envs_one_shot(true);

        let taking_over = take_over && was_active;
        let carrying_on =
            taking_over && legato && !was_releasing && !prev_all_one_shot && !next_all_one_shot;

        let target_pitch = if self.voice_settings.pitch_tracking == PitchTracking::Fixed {
            f64::from(self.zone_root_midi)
        } else {
            f64::from(start.note.get())
        };
        self.target_note_pitch = target_pitch;
        self.sync_glide_coeff();
        // A glide that carries on does so from wherever the voice's pitch is. Any other
        // note starts on its pitch, or where the note before it ended when it glides.
        if !(taking_over && self.voice_settings.glide_ms() > 0.0) {
            let glides = self.voice_settings.glide_ms() > 0.0
                && self.voice_settings.pitch_tracking != PitchTracking::Fixed;
            let from = start.glide_from_pitch.filter(|p| p.is_finite() && glides);
            self.note_pitch = from.map_or(target_pitch, |from| from.clamp(0.0, 127.0));
        }

        // What the zone makes its sound from decides how its voice ends.
        let Some(graph) = self.graph.as_ref() else {
            return;
        };
        let (ops, cables) = (graph.ops(), graph.cables());
        let (op_count, cable_count) = (ops.len(), cables.len());
        let has_samplers = !graph.sampler_slots().is_empty();
        let mut has_non_sampler_source = false;
        let mut all_samplers_one_shot = has_samplers;
        let mut any_sampler_trig = false;
        for (s, node) in self.nodes.iter().take(op_count).enumerate() {
            match node {
                ModuleNode::Vco(_) | ModuleNode::Noise(_) => has_non_sampler_source = true,
                ModuleNode::Sampler(smp) => {
                    if arrives_at(graph, s, InPort::TrigIn) {
                        any_sampler_trig = true;
                    }
                    if !smp.plays_once() {
                        all_samplers_one_shot = false;
                    }
                }
                _ => {}
            }
        }
        self.sampler_only = has_samplers && !has_non_sampler_source;
        self.sampler_only_one_shot =
            self.sampler_only && all_samplers_one_shot && !any_sampler_trig;
        self.any_sampler_has_trig_in = any_sampler_trig;

        self.active = true;
        self.released = false;
        self.age = 0;
        self.gate_frames = start.gate_frames;
        self.tail_elapsed_frames = 0;
        self.closing = None;
        self.control_counter = 0;
        self.fallback_env = 1.0;
        self.fallback_releasing = false;
        self.fallback_release_coeff = decay_coeff_60db_ms(FAST_RELEASE_MS, sr);

        let clock = if start.clock_seconds.is_finite() {
            start.clock_seconds.max(0.0)
        } else {
            0.0
        };
        let base_seed = start.seed.max(1);

        if !carrying_on {
            self.velocity = self.target_velocity;
            self.zone_pan = self.target_zone_pan;
            self.rack_tune = self.target_rack_tune;
            self.cable_current[..cable_count].copy_from_slice(&self.cable_target[..cable_count]);
            self.bypass_mix[..op_count].copy_from_slice(&self.bypass_target[..op_count]);
        }

        if !taking_over {
            for s in 0..op_count {
                self.slots[s] = [0.0; 2];
                self.prev_slots[s] = [0.0; 2];
            }
        }

        let mut tstate = TriggerState {
            resonator_banks: &mut self.resonator_banks,
            next_res_bank: 0,
        };
        for s in 0..op_count {
            let acid_vel_amount = if ops[s].kind == ModuleKindTag::Env {
                acid_filter_vel_amount_for_env(cables, &self.nodes[..op_count], s as u8)
            } else {
                None
            };
            let tctx = TriggerCtx {
                sample_rate: sr,
                bpm: self.bpm,
                module: ops[s].module_id,
                base_seed,
                clock,
                vel,
                target_note_pitch: self.target_note_pitch,
                target_rack_tune: self.target_rack_tune,
                phase_reset: self.voice_settings.phase_reset,
                taking_over,
                carrying_on,
                has_fm_in: arrives_at(graph, s, InPort::FmIn),
                has_trig_in: arrives_at(graph, s, InPort::TrigIn),
                has_cv: arrives_at(graph, s, InPort::Cv),
                acid_vel_amount,
            };
            self.nodes[s].on_trigger(&tctx, &mut tstate);
        }
        self.has_resonator = tstate.next_res_bank > 0;
        let max_tail_res_decay_ms = if self.has_resonator {
            let use_post_gate_only = !graph.lifetime_envs().is_empty()
                && !(self.sampler_only && !self.any_sampler_has_trig_in)
                && self.all_env_gates_closed();
            self.max_tail_resonator_decay_ms(use_post_gate_only)
        } else {
            0.0
        };
        self.tail_frames = self.compute_tail_frames(max_tail_res_decay_ms);
    }

    /// Sets the tempo that whatever keeps time with the song follows.
    #[inline]
    pub fn set_bpm(&mut self, bpm: Bpm) {
        self.bpm = bpm;
    }

    /// Moves towards the zone's pan and its instrument's tuning as the voice now has
    /// them, which are all of the two that a voice applies itself.
    #[inline]
    pub fn aim(&mut self, playing: Playing, common: Common) {
        self.target_zone_pan = playing.pan();
        self.target_rack_tune = f64::from(common.tune_semitones());
    }

    /// The node that runs a module.
    #[inline]
    fn node_mut(&mut self, module: ModuleId) -> Option<&mut ModuleNode> {
        let slot = self.graph.as_ref()?.slot_for_module(module)?;
        self.nodes.get_mut(slot)
    }

    /// Takes from the zone as it is now written all that reaches a sounding voice at
    /// once and no lock holds: the settings of its modules, whether each is passed
    /// by, and the amounts of its cables; with the pan and the tuning the voice now
    /// has ([`Self::aim`]). A module the voice does not run, or runs as another kind,
    /// is not followed.
    pub fn follow_zone(&mut self, zone: &Zone, playing: Playing, common: Common) {
        self.aim(playing, common);
        let Some(graph) = self.graph.as_ref() else {
            return;
        };
        let locks = &self.locks;
        for m in zone.graph().modules() {
            let Some(slot) = graph.slot_for_module(m.id) else {
                continue;
            };
            let running = self
                .nodes
                .get_mut(slot)
                .zip(self.bypass_target.get_mut(slot));
            let Some((node, bypass)) = running.filter(|(node, _)| node.tag() == m.kind.tag())
            else {
                continue;
            };
            node.follow(&m.kind, |param| {
                locks.holds(Held::Setting {
                    module: m.id,
                    param,
                })
            });
            let passed_by = m.bypassed && m.kind.tag().is_bypassable();
            *bypass = if passed_by { 1.0 } else { 0.0 };
        }
        for c in zone.graph().cables() {
            if locks.holds(Held::Amount(c.id)) {
                continue;
            }
            let place = graph.cable_index_for_id(c.id);
            if let Some(target) = place.and_then(|place| self.cable_target.get_mut(place)) {
                *target = sanitize_sample(c.amount);
            }
        }
    }

    /// Moves a setting of a module to a place along its dial while the voice sounds.
    /// A setting that only a new note takes up, or that a lock holds, is left alone.
    #[inline]
    pub fn dial(&mut self, module: ModuleId, param: ModuleParam, position: f32) {
        let held = self.locks.holds(Held::Setting { module, param });
        if param.policy() != UpdatePolicy::Continuous || held {
            return;
        }
        if let Some(node) = self.node_mut(module) {
            node.dial(param, position);
            node.sync_target_logs();
        }
    }

    /// Moves a cable's amount to a place along its dial while the voice sounds, unless
    /// a lock holds it.
    #[inline]
    pub fn cable(&mut self, cable: CableId, position: f32) {
        if !self.locks.holds(Held::Amount(cable)) {
            self.dial_cable(cable, position);
        }
    }

    /// Lets the note go. An envelope that runs through once whatever the key does, and
    /// a sampler that plays its sample through once, carry on to their end.
    pub fn note_off(&mut self) {
        if !self.active || self.sampler_only_one_shot {
            return;
        }
        let has_lifetime_envs = !self.lifetime_envs().is_empty();
        if has_lifetime_envs && self.all_lifetime_envs_one_shot(false) {
            return;
        }
        self.released = true;
        if !has_lifetime_envs {
            self.fallback_releasing = true;
        }
        for node in self.running_mut() {
            node.on_note_off(has_lifetime_envs);
        }
    }

    /// Ends the note whatever it is: every envelope and sampler is released, those
    /// that run through once included.
    pub fn force_release(&mut self) {
        if !self.active {
            return;
        }
        self.released = true;
        self.fallback_releasing = true;
        let sr = self.sample_rate;
        let rel_coeff = decay_coeff_60db_ms(FAST_RELEASE_MS, sr);
        self.fallback_release_coeff = rel_coeff;
        for node in self.running_mut() {
            node.on_force_release(sr, rel_coeff);
        }
    }

    /// Cuts the note off in a few milliseconds, as one of a choke group is cut by
    /// another. Bursts and delays still to come are dropped.
    pub fn choke(&mut self) {
        if !self.active {
            return;
        }
        let sr = self.sample_rate;
        let choke_coeff = decay_coeff_60db_ms(CHOKE_MS, sr);
        self.released = true;
        self.fallback_releasing = true;
        self.fallback_release_coeff = choke_coeff;
        for node in self.running_mut() {
            node.on_choke(sr, choke_coeff);
        }
    }

    #[inline]
    fn smooth_params(&mut self) {
        let s64 = self.smoothing;
        let s32 = s64 as f32;
        smooth_step(&mut self.velocity, self.target_velocity, s64);
        smooth_step(&mut self.zone_pan, self.target_zone_pan, s32);
        smooth_step(&mut self.rack_tune, self.target_rack_tune, s64);

        let graph = self.graph.as_ref();
        let (op_count, cable_count) =
            graph.map_or((0, 0), |graph| (graph.ops().len(), graph.cables().len()));
        let amounts = self.cable_current.iter_mut().zip(&self.cable_target);
        for (current, &target) in amounts.take(cable_count) {
            smooth_step(current, target, s32);
        }

        let passed_by = self.bypass_mix.iter_mut().zip(&self.bypass_target);
        for (cur, &target) in passed_by.take(op_count) {
            if (*cur - target).abs() > 1e-5 {
                smooth_step(cur, target, s64);
            } else {
                *cur = target;
            }
        }

        for node in self.running_mut() {
            node.smooth_step(s64);
        }
    }

    #[inline]
    fn update_control_rate_states(&mut self) {
        if self.cached_glide_ms.to_bits() != self.voice_settings.glide_ms().to_bits() {
            self.sync_glide_coeff();
        }
        let sr = self.sample_rate;
        for node in self.running_mut() {
            node.control_tick(sr);
        }
    }

    /// The next frame of the voice. Silence from a voice that is not sounding.
    #[inline]
    pub fn next_frame(&mut self, samples: Samples<'_>) -> [f32; 2] {
        self.next_frame_inner::<false>(samples, &mut [], &mut [])
    }

    #[inline(always)]
    fn next_frame_inner<const WATCHED: bool>(
        &mut self,
        samples: Samples<'_>,
        mod_peaks: &mut [f32],
        cable_peaks: &mut [f32],
    ) -> [f32; 2] {
        if !self.active || self.graph.is_none() {
            return [0.0; 2];
        }
        if !self.released
            && self
                .gate_frames
                .is_some_and(|gate| self.age >= u64::from(gate))
        {
            self.note_off();
        }

        self.smooth_params();

        if self.voice_settings.glide_ms() > 0.0 {
            smooth_step(
                &mut self.note_pitch,
                self.target_note_pitch,
                self.glide_coeff,
            );
        } else {
            self.note_pitch = self.target_note_pitch;
        }

        if self.fallback_releasing {
            self.fallback_env *= self.fallback_release_coeff;
            if self.fallback_env < TAIL_SILENCE_FLOOR_F64 {
                self.fallback_env = 0.0;
            }
        }

        let control_tick = self.control_counter == 0;
        if control_tick {
            self.update_control_rate_states();
        }
        self.control_counter = self.control_counter.wrapping_add(1) & self.control_mask;

        let Some(graph) = self.graph.as_ref() else {
            return [0.0; 2];
        };
        let ops = graph.ops();
        let (op_count, cable_count) = (ops.len(), graph.cables().len());
        if op_count == 0 {
            return [0.0; 2];
        }
        let use_fallback_gate = (graph.lifetime_envs().is_empty() && !self.sampler_only)
            || (self.fallback_releasing && !self.all_env_gates_closed());
        let mut pctx = ProcessCtx {
            sample_rate: self.sample_rate,
            bpm: self.bpm,
            note_pitch: self.note_pitch,
            rack_tune: self.rack_tune,
            velocity: self.velocity,
            zone_pan: self.zone_pan,
            control_tick,
            use_fallback_gate,
            fallback_env: self.fallback_env,
            bank: samples.bank,
            preview: samples.preview,
            resonator_banks: &mut self.resonator_banks,
        };

        for (s, op) in ops.iter().enumerate() {
            let inputs = gather_node_inputs::<WATCHED>(
                graph,
                s,
                &self.cable_current[..cable_count],
                &self.slots[..op_count],
                &self.prev_slots[..op_count],
                cable_peaks,
            );
            let wet = self.nodes[s].process(&inputs, &mut pctx);
            let b = self.bypass_mix[s];
            let out = if b <= 0.0 {
                wet
            } else {
                let dry = if op.kind.is_audio_processor() {
                    inputs.in_audio
                } else {
                    [0.0, 0.0]
                };
                if b >= 1.0 {
                    dry
                } else {
                    [
                        wet[0] + (dry[0] - wet[0]) * b,
                        wet[1] + (dry[1] - wet[1]) * b,
                    ]
                }
            };
            let flushed = [flush_denormal(out[0]), flush_denormal(out[1])];
            self.slots[s] = flushed;
            if WATCHED {
                if let Some(peak_slot) = mod_peaks.get_mut(s) {
                    let mag = flushed[0].abs().max(flushed[1].abs()) as f32;
                    if mag.is_finite() && mag > *peak_slot {
                        *peak_slot = mag;
                    }
                }
            }
        }

        self.prev_slots[..op_count].copy_from_slice(&self.slots[..op_count]);

        let out_idx = graph.out_slot().min(op_count - 1);
        let mut raw_out = self.slots[out_idx];
        if let Some(closing) = self.closing.as_mut() {
            closing.level *= closing.coeff;
            raw_out = [raw_out[0] * closing.level, raw_out[1] * closing.level];
        }
        let out = [raw_out[0] as f32, raw_out[1] as f32];

        self.age = self.age.saturating_add(1);
        self.update_voice_lifetime(control_tick);

        if !out[0].is_finite() || !out[1].is_finite() {
            self.active = false;
            return [0.0; 2];
        }
        out
    }

    /// Renders frames into `out` until it is full or the voice is over, and says how
    /// many it rendered.
    pub fn render_block(&mut self, samples: Samples<'_>, out: &mut [[f32; 2]]) -> usize {
        let mut written = 0usize;
        for frame in out.iter_mut() {
            if !self.active {
                break;
            }
            *frame = self.next_frame_inner::<false>(samples, &mut [], &mut []);
            written += 1;
        }
        written
    }

    /// The same, and tells `heard` the loudest each module's output and each cable's
    /// signal was over those frames. Nothing is told of a voice that rendered none.
    pub fn render_block_watched(
        &mut self,
        samples: Samples<'_>,
        out: &mut [[f32; 2]],
        mut heard: impl FnMut(Watched, f32),
    ) -> usize {
        let mut mod_peaks = [0.0_f32; MAX_MODULES_PER_ZONE];
        let mut cable_peaks = [0.0_f32; MAX_CABLES_PER_ZONE];
        let mut written = 0usize;
        for frame in out.iter_mut() {
            if !self.active {
                break;
            }
            *frame = self.next_frame_inner::<true>(samples, &mut mod_peaks, &mut cable_peaks);
            written += 1;
        }
        if let Some(graph) = self.graph.as_ref().filter(|_| written > 0) {
            for (op, &peak) in graph.ops().iter().zip(&mod_peaks) {
                heard(Watched::Module(op.module_id), peak);
            }
            for (cable, &peak) in graph.cables().iter().zip(&cable_peaks) {
                heard(Watched::Cable(cable.cable_id), peak);
            }
        }
        written
    }

    /// Whether every amplifier that only the voice's envelopes open has closed, so
    /// nothing behind one is heard. False where there is none and the output is not
    /// itself opened by them.
    #[inline]
    fn all_env_gates_closed(&self) -> bool {
        let Some(graph) = self.graph.as_ref() else {
            return false;
        };
        let vcas = graph.env_gated_vcas();
        if !graph.out_env_gated() && vcas.is_empty() {
            return false;
        }
        vcas.iter().all(|&s| {
            let idx = usize::from(s);
            if self.bypass_target[idx] >= 0.5 {
                return false;
            }
            match self.nodes.get(idx) {
                Some(ModuleNode::Vca(node)) => node.is_bias_closed(),
                _ => true,
            }
        })
    }

    /// The longest any resonator still heard rings, in milliseconds: with
    /// `use_post_gate_only`, any that is heard without passing a closed amplifier.
    #[inline]
    fn max_tail_resonator_decay_ms(&self, use_post_gate_only: bool) -> f64 {
        if self.lifetime_envs().is_empty() && !self.sampler_only {
            // The gate that closes such a zone closes its output: nothing rings past it.
            return 0.0;
        }
        let heard_past_gate = self.graph.as_ref().map(CompiledGraph::post_gate_tail_slots);
        let mut best = 0.0_f64;
        if use_post_gate_only {
            for &slot in heard_past_gate.unwrap_or(&[]) {
                if let Some(ModuleNode::Resonator(res)) = self.nodes.get(usize::from(slot)) {
                    best = best.max(res.max_tail_decay_ms());
                }
            }
        } else {
            for node in self.running() {
                if let ModuleNode::Resonator(res) = node {
                    best = best.max(res.max_tail_decay_ms());
                }
            }
        }
        best
    }

    #[inline]
    fn compute_tail_frames(&self, max_res_decay_ms: f64) -> u32 {
        let tail_sec = if max_res_decay_ms > 0.0 {
            (max_res_decay_ms * 0.001 * RESONATOR_TAIL_SAFETY_MULT)
                .clamp(DEFAULT_TAIL_TIMEOUT_SEC, MAX_RESONATOR_TAIL_SEC)
        } else {
            DEFAULT_TAIL_TIMEOUT_SEC
        };
        (self.sample_rate * tail_sec) as u32
    }

    /// Whether a slot is passed by and has finished fading out.
    #[inline]
    fn passed_by(&self, slot: usize) -> bool {
        self.bypass_target[slot] >= 0.5 && self.bypass_mix[slot] >= 0.999
    }

    #[inline]
    fn update_voice_lifetime(&mut self, control_tick: bool) {
        if self
            .closing
            .is_some_and(|closing| closing.level <= TAIL_SILENCE_FLOOR_F64)
        {
            self.active = false;
            return;
        }
        let (envs, samplers) = (self.lifetime_envs(), self.sampler_slots());
        let has_lifetime_envs = !envs.is_empty();
        let envs_done = envs.iter().all(|&s| {
            let idx = usize::from(s);
            if self.passed_by(idx) {
                return true;
            }
            match self.nodes.get(idx) {
                Some(ModuleNode::Env(node)) => node.is_done(),
                _ => true,
            }
        });
        let samplers_done = samplers.iter().all(|&s| {
            let idx = usize::from(s);
            if self.passed_by(idx) {
                return true;
            }
            match self.nodes.get(idx) {
                Some(ModuleNode::Sampler(node)) => !node.is_playing(),
                _ => true,
            }
        });

        let forced_fallback_closed = self.fallback_releasing
            && !self.all_env_gates_closed()
            && self.fallback_env <= TAIL_SILENCE_FLOOR_F64;

        let sources_done = if forced_fallback_closed {
            true
        } else if has_lifetime_envs {
            let auto_finish_on_samplers = self.sampler_only && !self.any_sampler_has_trig_in;
            envs_done || (auto_finish_on_samplers && samplers_done)
        } else if self.sampler_only {
            if self.any_sampler_has_trig_in {
                samplers_done && self.released && self.fallback_env <= TAIL_SILENCE_FLOOR_F64
            } else {
                samplers_done
            }
        } else {
            self.fallback_releasing && self.fallback_env <= TAIL_SILENCE_FLOOR_F64
        };

        if !sources_done {
            return;
        }

        if self.has_resonator
            && (self.tail_elapsed_frames == 0 || control_tick || self.tail_frames <= 1)
        {
            let use_post_gate_only = envs_done && self.all_env_gates_closed();
            let budget =
                self.compute_tail_frames(self.max_tail_resonator_decay_ms(use_post_gate_only));
            let needed = budget.saturating_sub(self.tail_elapsed_frames);
            if needed > self.tail_frames {
                self.tail_frames = needed;
            }
        }

        self.tail_elapsed_frames = self.tail_elapsed_frames.saturating_add(1);
        self.tail_frames = self.tail_frames.saturating_sub(1);
        if self.tails_quiet(envs_done) {
            self.active = false;
        } else if self.tail_frames == 0 && self.closing.is_none() {
            self.closing = Some(Closing {
                level: 1.0,
                coeff: decay_coeff_60db_ms(FAST_RELEASE_MS, self.sample_rate),
            });
        }
    }

    #[inline]
    fn tails_quiet(&self, envs_done: bool) -> bool {
        let Some(graph) = self.graph.as_ref() else {
            return true;
        };
        let quiet = |slot: usize| {
            let node = self.nodes.get(slot);
            node.is_none_or(|node| node.is_tail_quiet(&self.resonator_banks))
        };
        if (graph.lifetime_envs().is_empty() && !self.sampler_only)
            || (self.fallback_releasing
                && !self.all_env_gates_closed()
                && self.fallback_env <= TAIL_SILENCE_FLOOR_F64)
        {
            return quiet(graph.out_slot().min(graph.ops().len().saturating_sub(1)));
        }
        if envs_done && self.all_env_gates_closed() {
            let heard_past_gate = graph.post_gate_tail_slots();
            heard_past_gate.iter().all(|&s| quiet(usize::from(s)))
        } else {
            (0..graph.ops().len()).all(quiet)
        }
    }
}

/// Whether a cable arrives at one input of the module in a slot.
#[inline]
fn arrives_at(graph: &CompiledGraph, slot: usize, port: InPort) -> bool {
    let arriving = graph.cables().get(graph.arriving(slot));
    arriving.is_some_and(|cables| cables.iter().any(|c| c.to_port == port))
}

/// How much the velocity of a note opens an acid filter that an envelope drives: the
/// most of any such filter the envelope in `env_slot` is cabled to.
fn acid_filter_vel_amount_for_env(
    cables: &[CompiledCable],
    nodes: &[ModuleNode],
    env_slot: u8,
) -> Option<f32> {
    let mut best: Option<f32> = None;
    for c in cables {
        if c.from_slot == env_slot && c.to_port == InPort::Cv {
            if let Some(ModuleNode::Filter(flt)) = nodes.get(usize::from(c.to_slot)) {
                if let Some(amount) = flt.accent_amount() {
                    best = Some(best.map_or(amount, |b| b.max(amount)));
                }
            }
        }
    }
    best
}

/// Sums what the cables arriving at a slot bring to each of its inputs.
#[inline(always)]
fn gather_node_inputs<const WATCHED: bool>(
    graph: &CompiledGraph,
    slot: usize,
    cable_current: &[f32],
    slots: &[[f64; 2]],
    prev_slots: &[[f64; 2]],
    cable_peaks: &mut [f32],
) -> NodeInputs {
    let mut inputs = NodeInputs::default();
    let (ops, cables) = (graph.ops(), graph.cables());
    let Some(op) = ops.get(slot) else {
        return inputs;
    };

    for ci in graph.arriving(slot) {
        let Some(&c) = cables.get(ci) else {
            continue;
        };
        let from = usize::from(c.from_slot);
        if from >= ops.len() {
            continue;
        }
        let raw_src = if c.feedback {
            prev_slots[from]
        } else {
            slots[from]
        };
        let amt_f32 = cable_current[ci];
        if WATCHED {
            if let Some(peak_slot) = cable_peaks.get_mut(ci) {
                let src_mag = raw_src[0].abs().max(raw_src[1].abs()) as f32;
                let level = cable_signal_level(op.kind, c.to_port, src_mag, amt_f32);
                if level > *peak_slot {
                    *peak_slot = level;
                }
            }
        }
        let amt = f64::from(amt_f32);
        match c.to_port {
            InPort::In => {
                inputs.in_audio[0] += raw_src[0] * amt;
                inputs.in_audio[1] += raw_src[1] * amt;
            }
            InPort::Cv => {
                inputs.cv_stereo[0] += raw_src[0] * amt;
                inputs.cv_stereo[1] += raw_src[1] * amt;
                if op.kind == ModuleKindTag::Filter && ops[from].kind == ModuleKindTag::Env {
                    let env_lvl = stereo_mid(raw_src).clamp(0.0, 1.0);
                    if env_lvl > inputs.filter_env_level {
                        inputs.filter_env_level = env_lvl;
                    }
                }
            }
            InPort::PitchCv => {
                inputs.pitch_cv += stereo_mid(raw_src) * amt;
            }
            InPort::FmIn => {
                let mono = stereo_mid(raw_src);
                let depth = amt.signum() * fm_depth_from_amount(amt.abs() as f32);
                inputs.fm_cycles += mono * depth;
            }
            InPort::PwCv => {
                inputs.pw_cv += stereo_mid(raw_src) * amt;
            }
            InPort::TrigIn => {
                inputs.trig_in += stereo_mid(raw_src) * amt;
            }
        }
    }
    inputs
}

#[cfg(test)]
mod tests;
