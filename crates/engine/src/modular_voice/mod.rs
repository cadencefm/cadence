//! One voice of a zone: the zone's compiled graph run a frame at a time, in `f64`
//! on stereo wires, with a cable that closes a loop carrying the frame before.
//!
//! Once a voice is made nothing here allocates, locks or panics. All the signal math
//! is `cadence_dsp`'s.

mod closing;
#[cfg(test)]
pub(crate) mod fixture;
mod nodes;
mod struck;

pub use struck::Struck;

use cadence_dsp::env::HoldDecayEnv;
use cadence_dsp::fade::{Weight, CHOKE_MS, FAST_RELEASE_MS, TAIL_SILENCE_FLOOR};
use cadence_dsp::finite::{flush_tiny, sanitize_clamp, sanitize_sample};
use cadence_dsp::gain::{mix_stereo, stereo_mid};
use cadence_dsp::osc::fm_depth_from_amount;
use cadence_dsp::rate::{control_stride_mask, sanitize_sample_rate};
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::smooth::{glide_coeff_ms, one_pole_coeff_ms, smooth_step, Pace, Smooth, GLIDE_MS};
use cadence_dsp::tempo::Bpm;
use cadence_id::{CableId, ModuleId, RackId, ZoneId};
use cadence_notation::note::MidiNote;
use cadence_playback::samples::SampleBank;
use cadence_sound::control::MAX_NOTE_CONTROLS;
use cadence_sound::instrument::{
    cable_amount_spec, cable_signal_level, Common, CompiledCable, CompiledGraph, FrameControls,
    InPort, ModuleKindTag, ModuleParam, PitchTracking, Playing, SlotSet, UpdatePolicy, VoiceMode,
    VoiceSettings, Zone, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE, MAX_RESONATORS_PER_ZONE,
};
use cadence_sound::sample::{ModuleSampleKey, SampleData};
use closing::Closing;
use nodes::{stage, ModuleNode, NodeInputs, ProcessCtx, Source, TriggerCtx, TriggerState};

const VOICE_CONTROL_RATE_HZ: f64 = 3_000.0;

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
    /// How many frames the engine has rendered, from which free-running oscillators and
    /// LFOs are where they are in their cycle, for a zone that does not reset phase.
    pub clock: u64,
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
    pub bpm: Bpm,
    /// How the zone plays this note: as written, with whatever moves or locks it for
    /// the note. A root that is not the zone's own takes the samplers' roots with it.
    pub playing: Playing,
    /// What the zone's instrument does to this note, likewise. A voice takes its
    /// tuning from it; the rest is applied to what the voice gives out.
    pub common: Common,
}

/// What a voice rendered in one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rendered {
    /// How many frames were written into the output slice.
    pub frames: usize,
    /// Whether the voice ended because a wire, module, or output became non-finite.
    pub faulted: bool,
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
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Locks {
    held: [Option<Held>; MAX_VOICE_LOCKS],
    count: usize,
}

impl Locks {
    pub(crate) const NONE: Self = Self {
        held: [None; MAX_VOICE_LOCKS],
        count: 0,
    };

    #[inline]
    fn holds(&self, held: Held) -> bool {
        self.held
            .iter()
            .take(self.count)
            .any(|&is| is == Some(held))
    }

    #[inline]
    pub(crate) fn holds_module(&self, module: ModuleId, param: ModuleParam) -> bool {
        self.holds(Held::Setting { module, param })
    }

    #[inline]
    pub(crate) fn holds_cable(&self, cable: CableId) -> bool {
        self.holds(Held::Amount(cable))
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

/// How a voice was told to end early, so any endless sound that opens while it is
/// releasing closes in that time too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Forced {
    None,
    Release,
    Choke,
}

/// Which amplifiers and outputs are treated as sealing their audio input to silence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SealMode {
    /// Sealing right now: only finished envelopes, settled zero bias, and settled unbypassed.
    Now,
    /// Sealing once lifetime envelopes and bias/bypass glides finish.
    AfterEnvs,
    /// Sealing under a forced release: lifetime envs assumed done, settled bias, target bypass.
    ForceRelease,
    /// Sealing under a choke: lifetime envs assumed done, settled bias and settled unbypassed.
    Choke,
}

/// One voice of a zone.
///
/// Not `Copy`: its nodes take some twelve kilobytes, and a voice is made once on the
/// heap ([`ModularVoice::idle`]) and played many times.
#[derive(Debug)]
pub struct ModularVoice {
    active: bool,
    faulted: bool,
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
    zone_pan: Smooth<f32>,
    rack_tune: Smooth<f64>,
    smoothing: f64,
    control_counter: u32,
    control_mask: u32,

    /// The output gate that closes endless sound over `FAST_RELEASE_MS` (or `CHOKE_MS`)
    /// once the key is up and the voice's envelopes have finished.
    gate: Closing,
    forced: Forced,

    /// The graph of the zone last played. None until a zone is.
    graph: Option<CompiledGraph>,

    // Each cable's smoothed amount, by its place in the graph.
    cables: [Smooth<f32>; MAX_CABLES_PER_ZONE],
    // One node for each slot of the graph, and the resonators' mode banks, both made
    // once with the voice.
    /// The node each place of the graph runs, in the order it runs them, as many as
    /// the graph has places: room is made for the most a zone holds as the voice is
    /// made, and a place past them holds nothing.
    nodes: Vec<ModuleNode>,
    resonator_banks: Box<[ModalResonator]>,

    // What each slot put out this frame and the frame before; a cable that closes a
    // loop reads the frame before.
    slots: [[f64; 2]; MAX_MODULES_PER_ZONE],
    prev_slots: [[f64; 2]; MAX_MODULES_PER_ZONE],
    /// How far each slot is passed by, from none (running) to all (passed by), moved
    /// without a click.
    bypass: [Weight; MAX_MODULES_PER_ZONE],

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
        if self.voice.dial_cable(cable, position, Pace::Glide) && hold {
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

impl ModularVoice {
    /// A silent voice that runs at `sample_rate`, and at nothing else, on the heap.
    pub fn idle(sample_rate: f64) -> Box<Self> {
        let sr = sanitize_sample_rate(sample_rate);
        Box::new(Self {
            active: false,
            faulted: false,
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
            zone_pan: Smooth::ZERO,
            rack_tune: Smooth::ZERO,
            smoothing: one_pole_coeff_ms(GLIDE_MS, sr),
            control_counter: 0,
            control_mask: control_stride_mask(sr, VOICE_CONTROL_RATE_HZ),
            gate: Closing::OPEN,
            forced: Forced::None,
            graph: None,
            cables: [Smooth::ZERO; MAX_CABLES_PER_ZONE],
            nodes: Vec::with_capacity(MAX_MODULES_PER_ZONE),
            resonator_banks: vec![ModalResonator::new(sr); MAX_RESONATORS_PER_ZONE]
                .into_boxed_slice(),
            slots: [[0.0; 2]; MAX_MODULES_PER_ZONE],
            prev_slots: [[0.0; 2]; MAX_MODULES_PER_ZONE],
            bypass: [Weight::new(0.0, GLIDE_MS, sr); MAX_MODULES_PER_ZONE],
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

    #[inline]
    pub fn is_releasing(&self) -> bool {
        if !self.active || self.gate.is_closing() {
            return true;
        }
        let Some(graph) = self.graph.as_ref() else {
            return true;
        };
        let envs = graph.lifetime_envs();
        if !envs.is_empty() {
            let envs_releasing = envs.iter().all(|&s| {
                let idx = usize::from(s);
                self.passed_by(idx)
                    || match self.node_at(idx) {
                        Some(ModuleNode::Env(node)) => node.is_releasing(),
                        _ => true,
                    }
            });
            if !envs_releasing {
                return false;
            }
            return self.released || !self.has_endless(graph, SealMode::AfterEnvs, true);
        }
        let samplers = graph.sampler_slots();
        if !samplers.is_empty() && !self.has_endless(graph, SealMode::AfterEnvs, false) {
            return samplers.iter().all(|&s| {
                let idx = usize::from(s);
                self.passed_by(idx)
                    || match self.node_at(idx) {
                        Some(ModuleNode::Sampler(node)) => node.is_releasing(),
                        _ => true,
                    }
            });
        }
        false
    }

    #[inline]
    pub fn current_level(&self) -> f32 {
        if !self.active {
            return 0.0;
        }
        if self.gate.is_closing() {
            return (self.gate.level() * self.velocity) as f32;
        }
        let Some(graph) = self.graph.as_ref() else {
            return 0.0;
        };
        let envs = graph.lifetime_envs();
        if !envs.is_empty() {
            let mut max_env = 0.0_f64;
            for &s in envs {
                if let Some(ModuleNode::Env(node)) = self.node_at(usize::from(s)) {
                    max_env = max_env.max(node.level());
                }
            }
            if max_env == 0.0 {
                let mut level = if self.has_endless(graph, SealMode::AfterEnvs, true) {
                    self.gate.level()
                } else {
                    0.0
                };
                let reachable =
                    graph.audible_without(self.sealed_gates(graph, SealMode::AfterEnvs));
                for slot in reachable {
                    if let Some(ModuleNode::Sampler(node)) = self.node_at(slot) {
                        level = level.max(node.level());
                    }
                }
                return (level * self.velocity) as f32;
            }
            return (max_env * self.velocity) as f32;
        }
        let samplers = graph.sampler_slots();
        if !samplers.is_empty() && !self.has_endless(graph, SealMode::AfterEnvs, false) {
            let mut max_s = 0.0_f64;
            for &s in samplers {
                if let Some(ModuleNode::Sampler(node)) = self.node_at(usize::from(s)) {
                    max_s = max_s.max(node.level());
                }
            }
            return (max_s * self.velocity) as f32;
        }
        (self.gate.level() * self.velocity) as f32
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
            bpm,
            playing,
            common,
        } = *spec;
        let graph = zone.graph().compiled();
        let root_moved = i16::from(playing.root_midi()) - i16::from(zone.playing().root_midi());
        let sr = self.sample_rate;
        let held = self.graph.as_ref().filter(|_| self.active);
        let same_modules = held.is_some_and(|held| held.same_modules(graph));
        self.bpm = bpm;
        self.voice_settings = playing.voice();
        self.sync_glide_coeff();
        self.zone_root_midi = playing.root_midi();
        self.aim(playing, common);
        self.locks = Locks::NONE;

        let modules = zone.graph().modules();
        let mut staged = 0;
        for (s, (op, bypass)) in graph.ops().iter().zip(self.bypass.iter_mut()).enumerate() {
            // The graph is the zone's own, so each of its places names one of the
            // zone's modules: a place past them runs nothing, and nor does any after it.
            // There are no more places than a voice has, and the voice was made with
            // room for a node at each.
            let Some(module) = modules.get(usize::from(op.module_index)) else {
                break;
            };
            let source = match samples {
                SampleSource::Preview => Source::Preview,
                SampleSource::Rack { rack, zone } => Source::bank(ModuleSampleKey {
                    rack,
                    zone,
                    module: op.module_id,
                }),
            };
            match self.nodes.get_mut(s) {
                Some(node) => stage(node, &module.kind, sr, source),
                None => self
                    .nodes
                    .push(ModuleNode::from_kind(&module.kind, sr, source)),
            }
            if let (Some(ModuleNode::Sampler(sampler)), true) =
                (self.nodes.get_mut(s), root_moved != 0)
            {
                sampler.move_root(root_moved);
            }
            let passed_by = module.bypassed && module.kind.tag().is_bypassable();
            bypass.set_target(if passed_by { 1.0 } else { 0.0 });
            staged = s + 1;
        }
        self.nodes.truncate(staged);
        for (cable, amount) in graph.cables().iter().zip(self.cables.iter_mut()) {
            amount.aim(sanitize_sample(cable.amount), Pace::Glide);
        }
        self.graph = Some(graph.clone());

        Staged {
            voice: self,
            same_modules,
        }
    }

    /// Moves a cable's amount toward a place along its dial at `pace`. False for a cable
    /// the graph does not have.
    #[inline]
    fn dial_cable(&mut self, cable: CableId, position: f32, pace: Pace) -> bool {
        let amount = self.graph.as_ref().and_then(|graph| {
            let place = graph.cable_index_for_id(cable)?;
            let cable = graph.cables().get(place)?;
            let onto = graph.ops().get(usize::from(cable.to_slot))?;
            let amount = cable_amount_spec(onto.kind, cable.to_port).denormalize(position);
            Some((place, amount))
        });
        let target = amount.and_then(|(place, amount)| Some((self.cables.get_mut(place)?, amount)));
        match target {
            Some((target, amount)) => {
                target.aim(amount, pace);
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
        envs.iter().all(|&s| match self.node_at(usize::from(s)) {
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
            let notes = [MidiNote::LOWEST, MidiNote::HIGHEST].map(|note| f64::from(note.get()));
            self.note_pitch = from.map_or(target_pitch, |from| {
                sanitize_clamp(from, notes[0], notes[1], target_pitch)
            });
        }

        let Some(graph) = self.graph.as_ref() else {
            return;
        };
        let (ops, cables) = (graph.ops(), graph.cables());
        let (op_count, cable_count) = (ops.len(), cables.len());

        self.active = true;
        self.faulted = false;
        self.released = false;
        self.forced = Forced::None;
        self.age = 0;
        self.gate_frames = start.gate_frames;
        self.control_counter = 0;
        self.gate = Closing::OPEN;

        let clock = start.clock as f64 / self.sample_rate;
        let base_seed = start.seed;

        if !carrying_on {
            self.velocity = self.target_velocity;
            self.zone_pan.snap_to_target();
            self.rack_tune.snap_to_target();
            for cable in self.cables.iter_mut().take(cable_count) {
                cable.snap_to_target();
            }
            for bypass in self.bypass.iter_mut().take(op_count) {
                bypass.settle();
            }
        }

        if !taking_over {
            let slots = self.slots.iter_mut().zip(self.prev_slots.iter_mut());
            for (slot, prev) in slots.take(op_count) {
                *slot = [0.0; 2];
                *prev = [0.0; 2];
            }
        }

        let mut tstate = TriggerState {
            resonator_banks: &mut self.resonator_banks,
            next_res_bank: 0,
        };
        for (s, op) in ops.iter().enumerate() {
            let acid_vel_amount = if op.kind == ModuleKindTag::Env {
                acid_filter_vel_amount_for_env(cables, &self.nodes, s as u8)
            } else {
                None
            };
            let tctx = TriggerCtx {
                sample_rate: sr,
                bpm: self.bpm,
                module: op.module_id,
                base_seed,
                clock,
                vel,
                target_note_pitch: self.target_note_pitch,
                target_rack_tune: self.rack_tune.target(),
                phase_reset: self.voice_settings.phase_reset,
                taking_over,
                carrying_on,
                has_fm_in: arrives_at(graph, s, InPort::FmIn),
                has_trig_in: arrives_at(graph, s, InPort::TrigIn),
                has_cv: arrives_at(graph, s, InPort::Cv),
                acid_vel_amount,
            };
            if let Some(node) = self.nodes.get_mut(s) {
                node.on_trigger(&tctx, &mut tstate);
            }
        }
    }

    /// Sets the tempo that whatever keeps time with the song follows.
    #[inline]
    pub fn set_bpm(&mut self, bpm: Bpm) {
        self.bpm = bpm;
    }

    /// Moves towards the zone's pan and its instrument's tuning as the voice now has
    /// them, gliding over [`GLIDE_MS`].
    #[inline]
    pub fn aim(&mut self, playing: Playing, common: Common) {
        self.aim_paced(playing, common, Pace::Glide, Pace::Glide);
    }

    /// Moves towards the zone's pan and its instrument's tuning at independent paces.
    #[inline]
    pub fn aim_paced(&mut self, playing: Playing, common: Common, pan_pace: Pace, tune_pace: Pace) {
        self.zone_pan.aim(playing.pan(), pan_pace);
        self.rack_tune
            .aim(f64::from(common.tune_semitones()), tune_pace);
    }

    /// The node that runs a module.
    #[inline]
    fn node_mut(&mut self, module: ModuleId) -> Option<&mut ModuleNode> {
        let slot = self.graph.as_ref()?.slot_for_module(module)?;
        self.nodes.get_mut(slot)
    }

    /// The node a place holds, if it holds one.
    #[inline]
    fn node_at(&self, slot: usize) -> Option<&ModuleNode> {
        self.nodes.get(slot)
    }

    /// Takes from the zone as it is now written all that reaches a sounding voice at
    /// once and no lock holds: the settings of its modules, whether each is passed
    /// by, and the amounts of its cables; with the pan and the tuning the voice now
    /// has ([`Self::aim`]). A module the voice does not run, or runs as another kind,
    /// is not followed.
    pub fn follow_zone(&mut self, zone: &Zone, playing: Playing, common: Common) {
        self.follow_zone_except(
            zone,
            playing,
            common,
            Pace::Glide,
            Pace::Glide,
            |_, _| false,
            |_| false,
        );
    }

    /// Follows written zone edits (at [`Pace::Glide`]), skipping module parameters and
    /// cables currently driven by automation lanes so their lane targets are preserved.
    #[allow(clippy::too_many_arguments)]
    pub fn follow_zone_except(
        &mut self,
        zone: &Zone,
        playing: Playing,
        common: Common,
        pan_pace: Pace,
        tune_pace: Pace,
        skip_module: impl Fn(ModuleId, ModuleParam) -> bool,
        skip_cable: impl Fn(CableId) -> bool,
    ) {
        self.aim_paced(playing, common, pan_pace, tune_pace);
        let Some(graph) = self.graph.as_ref() else {
            return;
        };
        let locks = &self.locks;
        for m in zone.graph().modules() {
            let Some(slot) = graph.slot_for_module(m.id) else {
                continue;
            };
            let node = self.nodes.get_mut(slot);
            let running = node.zip(self.bypass.get_mut(slot));
            let Some((node, bypass)) = running.filter(|(node, _)| node.tag() == m.kind.tag())
            else {
                continue;
            };
            node.follow(&m.kind, |param| {
                locks.holds(Held::Setting {
                    module: m.id,
                    param,
                }) || skip_module(m.id, param)
            });
            let passed_by = m.bypassed && m.kind.tag().is_bypassable();
            bypass.set_target(if passed_by { 1.0 } else { 0.0 });
        }
        for c in zone.graph().cables() {
            if locks.holds(Held::Amount(c.id)) || skip_cable(c.id) {
                continue;
            }
            let place = graph.cable_index_for_id(c.id);
            if let Some(target) = place.and_then(|place| self.cables.get_mut(place)) {
                target.aim(sanitize_sample(c.amount), Pace::Glide);
            }
        }
    }

    /// Moves a setting of a module to a place along its dial while the voice sounds,
    /// gliding over [`GLIDE_MS`]. A setting that only a new note takes up, or that a
    /// lock holds, is left alone.
    #[inline]
    pub fn dial(&mut self, module: ModuleId, param: ModuleParam, position: f32) {
        self.dial_paced(module, param, position, Pace::Glide);
    }

    /// The module and cable locks currently held by this voice's note.
    #[inline]
    pub(crate) fn held_locks(&self) -> Locks {
        self.locks
    }

    /// Moves a setting of a module to a place along its dial at `pace` while the voice
    /// sounds. A setting that only a new note takes up, or that a lock holds, is left
    /// alone.
    #[inline]
    pub fn dial_paced(&mut self, module: ModuleId, param: ModuleParam, position: f32, pace: Pace) {
        let held = self.locks.holds(Held::Setting { module, param });
        if param.policy() != UpdatePolicy::Continuous || held {
            return;
        }
        if let Some(node) = self.node_mut(module) {
            node.dial_paced(param, position, pace);
        }
    }

    /// Moves a cable's amount to a place along its dial while the voice sounds, gliding
    /// over [`GLIDE_MS`], unless a lock holds it.
    #[inline]
    pub fn cable(&mut self, cable: CableId, position: f32) {
        self.cable_paced(cable, position, Pace::Glide);
    }

    /// Moves a cable's amount to a place along its dial at `pace` while the voice sounds,
    /// unless a lock holds it.
    #[inline]
    pub fn cable_paced(&mut self, cable: CableId, position: f32, pace: Pace) {
        if !self.locks.holds(Held::Amount(cable)) {
            self.dial_cable(cable, position, pace);
        }
    }

    /// Lets the note go. An envelope that runs through once whatever the key does, and
    /// a sampler that plays its sample through once, carry on to their end; any endless
    /// sound that reaches the output closes over `FAST_RELEASE_MS` once the envelopes
    /// have ended.
    pub fn note_off(&mut self) {
        if !self.active {
            return;
        }
        self.released = true;
        for node in &mut self.nodes {
            node.on_note_off();
        }
        if self.lifetime_envs_done() && !self.gate.is_closing() {
            self.close_endless_after_envs();
        }
    }

    /// Ends the note whatever it is: every envelope and sampler is released, those
    /// that run through once included.
    pub fn force_release(&mut self) {
        if !self.active {
            return;
        }
        self.released = true;
        self.forced = Forced::Release;
        let fall = self.fall(FAST_RELEASE_MS);
        let sr = self.sample_rate;
        for node in &mut self.nodes {
            node.on_force_release(sr, fall);
        }
        if let Some(graph) = self.graph.as_ref() {
            if !self.gate.is_closing() && self.forced_needs_gate(graph, SealMode::ForceRelease) {
                self.gate.close(fall);
            }
        }
    }

    /// Cuts the note off in a few milliseconds, as one of a choke group is cut by
    /// another. Bursts and delays still to come are dropped.
    pub fn choke(&mut self) {
        if !self.active {
            return;
        }
        self.released = true;
        self.forced = Forced::Choke;
        let fall = self.fall(CHOKE_MS);
        let sr = self.sample_rate;
        for node in &mut self.nodes {
            node.on_choke(sr, fall);
        }
        if let Some(graph) = self.graph.as_ref() {
            if self.forced_needs_gate(graph, SealMode::Choke) {
                self.gate.close(fall);
            }
        }
    }

    /// A fall of 60 dB in `ms` at the voice's rate, from all the way open.
    #[inline]
    fn fall(&self, ms: f64) -> HoldDecayEnv {
        HoldDecayEnv::new(self.sample_rate, 0.0, ms as f32)
    }

    #[inline]
    fn smooth_params(&mut self) {
        let s64 = self.smoothing;
        let s32 = s64 as f32;
        smooth_step(&mut self.velocity, self.target_velocity, s64);
        self.zone_pan.step(s32);
        self.rack_tune.step(s64);

        let graph = self.graph.as_ref();
        let (op_count, cable_count) =
            graph.map_or((0, 0), |graph| (graph.ops().len(), graph.cables().len()));
        for cable in self.cables.iter_mut().take(cable_count) {
            cable.step(s32);
        }

        for bypass in self.bypass.iter_mut().take(op_count) {
            if !bypass.is_settled() {
                bypass.step();
            }
        }

        for node in &mut self.nodes {
            node.smooth_step(s64);
        }
    }

    #[inline]
    fn update_control_rate_states(&mut self) {
        if self.cached_glide_ms.to_bits() != self.voice_settings.glide_ms().to_bits() {
            self.sync_glide_coeff();
        }
        let sr = self.sample_rate;
        for node in &mut self.nodes {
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

        // The gate closes from the frame after it is let go.
        self.gate.next();

        let control_tick = self.control_counter == 0;
        if control_tick {
            self.update_control_rate_states();
        }
        self.control_counter = self.control_counter.wrapping_add(1) & self.control_mask;

        let Some(graph) = self.graph.as_ref() else {
            return [0.0; 2];
        };
        let ops = graph.ops();
        let op_count = ops.len();
        if op_count == 0 {
            return [0.0; 2];
        }
        let mut pctx = ProcessCtx {
            sample_rate: self.sample_rate,
            bpm: self.bpm,
            note_pitch: self.note_pitch,
            rack_tune: self.rack_tune.current(),
            velocity: self.velocity,
            zone_pan: self.zone_pan.current(),
            control_tick,
            output_gate: self.gate.level(),
            bank: samples.bank,
            preview: samples.preview,
            resonator_banks: &mut self.resonator_banks,
        };

        // Whether every wire and module has carried a finite level so far: a loop that
        // gains with nothing in it to hold it runs away, and the voice ends on the first
        // frame any wire or module carries what is not a number or has no end.
        let mut finite = true;
        let running = self.nodes.iter_mut().zip(ops).zip(&self.bypass);
        for (s, ((node, op), bypass)) in running.enumerate() {
            let inputs = gather_node_inputs::<WATCHED>(
                graph,
                s,
                &self.cables,
                &self.slots,
                &self.prev_slots,
                cable_peaks,
                &mut finite,
            );
            let wet = node.process(&inputs, &mut pctx);
            // A module passed by gives what comes into it, or nothing if it makes sound;
            // one that is not gives what it makes.
            let passed_by = bypass.current();
            let out = if passed_by == 0.0 {
                wet
            } else {
                let dry = if op.kind.is_audio_processor() {
                    inputs.in_audio
                } else {
                    [0.0, 0.0]
                };
                mix_stereo(wet, dry, passed_by)
            };
            // What a module gives is held nowhere in the voice.
            let flushed = out.map(flush_tiny);
            finite &= flushed[0].is_finite() & flushed[1].is_finite();
            if let Some(slot) = self.slots.get_mut(s) {
                *slot = flushed;
            }
            if WATCHED {
                if let Some(peak_slot) = mod_peaks.get_mut(s) {
                    let mag = flushed[0].abs().max(flushed[1].abs()) as f32;
                    if mag.is_finite() && mag > *peak_slot {
                        *peak_slot = mag;
                    }
                }
            }
        }

        let slots = self.prev_slots.iter_mut().zip(&self.slots);
        for (prev, &now) in slots.take(op_count) {
            *prev = now;
        }

        let out = graph.out_slot();
        let Some(&raw_out) = self.nodes.get(out).and(self.slots.get(out)) else {
            return [0.0; 2];
        };
        let out = [raw_out[0] as f32, raw_out[1] as f32];

        self.age = self.age.saturating_add(1);
        self.update_voice_lifetime();

        // A wire, a module, or the frame the voice gives out that is not a level ends the
        // voice, and the frame is silence.
        if !(finite && out[0].is_finite() && out[1].is_finite()) {
            self.active = false;
            self.faulted = true;
            return [0.0; 2];
        }
        out
    }

    /// Renders frames into `out` until it is full or the voice is over, reporting how many
    /// it rendered and whether it ended on a non-finite fault.
    pub fn render_block(&mut self, samples: Samples<'_>, out: &mut [[f32; 2]]) -> Rendered {
        let mut written = 0usize;
        for frame in out.iter_mut() {
            if !self.active {
                break;
            }
            *frame = self.next_frame_inner::<false>(samples, &mut [], &mut []);
            written += 1;
        }
        Rendered {
            frames: written,
            faulted: written > 0 && self.faulted,
        }
    }

    /// The same, and tells `heard` the loudest each module's output and each cable's
    /// signal was over those frames. Nothing is told of a voice that rendered none.
    pub fn render_block_watched(
        &mut self,
        samples: Samples<'_>,
        out: &mut [[f32; 2]],
        mut heard: impl FnMut(Watched, f32),
    ) -> Rendered {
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
        Rendered {
            frames: written,
            faulted: written > 0 && self.faulted,
        }
    }

    /// Whether a slot is passed by and has finished fading out.
    #[inline]
    fn passed_by(&self, slot: usize) -> bool {
        let bypass = self.bypass.get(slot);
        bypass.is_some_and(|bypass| bypass.is_settled() && bypass.current() >= 1.0)
    }

    /// Whether a slot is aimed at being passed by.
    #[inline]
    fn bypassing(&self, slot: usize) -> bool {
        self.bypass
            .get(slot)
            .is_some_and(|bypass| bypass.target() >= 1.0)
    }

    /// Whether a slot is active and neither passed by nor mid-crossfade.
    #[inline]
    fn unbypassed(&self, slot: usize) -> bool {
        self.bypass
            .get(slot)
            .is_some_and(|bypass| bypass.current() == 0.0 && bypass.target() == 0.0)
    }

    /// Whether every envelope that decides the voice's length has finished or is passed by.
    #[inline]
    fn lifetime_envs_done(&self) -> bool {
        self.lifetime_envs().iter().all(|&s| {
            let idx = usize::from(s);
            if self.passed_by(idx) {
                return true;
            }
            match self.node_at(idx) {
                Some(ModuleNode::Env(node)) => node.is_done(),
                _ => true,
            }
        })
    }

    /// Gates that seal their signal input to silence under `mode`.
    fn sealed_gates(&self, graph: &CompiledGraph, mode: SealMode) -> SlotSet {
        if mode == SealMode::Now && self.gate.is_shut() {
            return SlotSet::singleton(graph.out_slot());
        }
        let assume_envs_done = mode != SealMode::Now;
        let settled_bias = matches!(
            mode,
            SealMode::Now | SealMode::ForceRelease | SealMode::Choke
        );
        let settled_bypass = matches!(mode, SealMode::Now | SealMode::Choke);
        let settled_mod_bypass = mode != SealMode::AfterEnvs;

        let mut silent_cv = if assume_envs_done {
            graph.lifetime_env_set()
        } else {
            SlotSet::EMPTY
        };
        let mut open_vcas = SlotSet::EMPTY;
        for (slot, node) in self.nodes.iter().enumerate() {
            match node {
                ModuleNode::Env(env) => {
                    let bypassed_silent = match mode {
                        SealMode::Now => self.passed_by(slot) && self.released,
                        SealMode::AfterEnvs => self.bypassing(slot),
                        SealMode::ForceRelease | SealMode::Choke => self.passed_by(slot),
                    };
                    if bypassed_silent
                        || (env.is_done() && (!env.has_trig_in() || env.is_stopped()))
                    {
                        silent_cv.insert(slot);
                    }
                }
                ModuleNode::Vca(vca) => {
                    let bypass_open = if settled_bypass {
                        !self.unbypassed(slot)
                    } else {
                        self.bypassing(slot)
                    };
                    let bias_open = if settled_bias {
                        !vca.bias_is_zero()
                    } else {
                        !vca.target_bias_is_zero()
                    };
                    if bypass_open || bias_open {
                        open_vcas.insert(slot);
                    }
                }
                _ if !node.tag().is_audio_processor() => {
                    let silent = if settled_mod_bypass {
                        self.passed_by(slot)
                    } else {
                        self.bypassing(slot)
                    };
                    if silent {
                        silent_cv.insert(slot);
                    }
                }
                _ => {}
            }
        }
        graph.sealed_gates(silent_cv, open_vcas)
    }

    /// Whether any source that would sound without end can reach the output under `mode`.
    ///
    /// With `include_samplers == false`, ignores non-triggered key-held samplers so they
    /// can fade themselves out and let downstream tails ring out when no other endless
    /// source reaches the output.
    fn has_endless(&self, graph: &CompiledGraph, mode: SealMode, include_samplers: bool) -> bool {
        let reachable = graph.audible_without(self.sealed_gates(graph, mode));
        for slot in reachable {
            if self.passed_by(slot) {
                continue;
            }
            match self.node_at(slot) {
                Some(ModuleNode::Vco(_) | ModuleNode::Noise(_) | ModuleNode::Lfo(_)) => {
                    return true;
                }
                Some(ModuleNode::Sampler(smp)) => {
                    if smp.has_trig_in() && !smp.is_stopped() {
                        return true;
                    }
                    if include_samplers
                        && smp.is_playing()
                        && !smp.plays_once()
                        && !smp.is_closing()
                    {
                        return true;
                    }
                }
                Some(ModuleNode::Env(env)) if env.has_trig_in() && !env.is_stopped() => {
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    /// Whether any audio feedback cable inside `reachable` is carrying or aimed at a
    /// non-zero amount.
    fn has_feedback_in(&self, graph: &CompiledGraph, reachable: SlotSet) -> bool {
        graph.cables().iter().enumerate().any(|(ci, c)| {
            c.feedback
                && c.to_port == InPort::In
                && reachable.contains(usize::from(c.to_slot))
                && reachable.contains(usize::from(c.from_slot))
                && self
                    .cables
                    .get(ci)
                    .is_some_and(|cable| cable.current() != 0.0 || cable.target() != 0.0)
        })
    }

    /// Whether a forced end (`force_release` or `choke`) needs the output gate: either an
    /// endless source or an audio feedback loop can reach the output under `mode`.
    fn forced_needs_gate(&self, graph: &CompiledGraph, mode: SealMode) -> bool {
        if self.has_endless(graph, mode, true) {
            return true;
        }
        let reachable = graph.audible_without(self.sealed_gates(graph, mode));
        self.has_feedback_in(graph, reachable)
    }

    /// Once the key is up and lifetime envelopes have ended, closes reachable key-held
    /// samplers when no other continuous source can reach the output (letting downstream
    /// tails ring out), and otherwise closes the output gate over `FAST_RELEASE_MS`.
    fn close_endless_after_envs(&mut self) -> bool {
        let Some(graph) = self.graph.as_ref() else {
            return false;
        };
        let to_close_samplers = if !self.has_endless(graph, SealMode::AfterEnvs, false) {
            Some(graph.audible_without(self.sealed_gates(graph, SealMode::AfterEnvs)))
        } else {
            None
        };
        if let Some(reachable) = to_close_samplers {
            for slot in reachable {
                if let Some(ModuleNode::Sampler(sampler)) = self.nodes.get_mut(slot) {
                    sampler.close_on_note_off();
                }
            }
        }
        let Some(graph) = self.graph.as_ref() else {
            return false;
        };
        if self.has_endless(graph, SealMode::AfterEnvs, true) {
            self.gate.close(self.fall(FAST_RELEASE_MS));
            return true;
        }
        false
    }

    /// Whether anything that can reach the output right now is still sounding or ringing.
    fn still_audible(&self, graph: &CompiledGraph) -> bool {
        let reachable = graph.audible_without(self.sealed_gates(graph, SealMode::Now));
        for slot in reachable {
            match self.node_at(slot) {
                Some(ModuleNode::Vco(_) | ModuleNode::Noise(_) | ModuleNode::Lfo(_))
                    if !self.passed_by(slot) || !self.released =>
                {
                    return true;
                }
                Some(ModuleNode::Sampler(smp))
                    if !self.passed_by(slot)
                        && (smp.is_playing() || (smp.has_trig_in() && !smp.is_stopped())) =>
                {
                    return true;
                }
                Some(ModuleNode::Env(env))
                    if !self.passed_by(slot)
                        && (!env.is_done() || (env.has_trig_in() && !env.is_stopped())) =>
                {
                    return true;
                }
                Some(
                    node @ (ModuleNode::Filter(_)
                    | ModuleNode::Drive(_)
                    | ModuleNode::LoFi(_)
                    | ModuleNode::Resonator(_)),
                ) if !self.passed_by(slot) && !node.is_tail_quiet(&self.resonator_banks) => {
                    return true;
                }
                _ => {}
            }
        }
        // A 1-sample feedback wire through a memoryless amplifier or bypassed processor
        // carries ringing energy in `slots` even when no stateful module is active.
        for (ci, c) in graph.cables().iter().enumerate() {
            if c.feedback && c.to_port == InPort::In && reachable.contains(usize::from(c.to_slot)) {
                if let (Some(&frame), Some(amt)) = (
                    self.slots.get(usize::from(c.from_slot)),
                    self.cables.get(ci),
                ) {
                    let mag = frame[0].abs().max(frame[1].abs()) * f64::from(amt.current().abs());
                    if mag >= TAIL_SILENCE_FLOOR {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Closes endless sound over `FAST_RELEASE_MS` (or `CHOKE_MS`) once the key is up and
    /// the voice's envelopes have finished, and ends the voice once nothing it makes or
    /// rings on can reach the output.
    #[inline]
    fn update_voice_lifetime(&mut self) {
        if self.graph.is_none() {
            self.active = false;
            return;
        }
        if self.gate.is_shut() {
            self.active = false;
            return;
        }
        let envs_done = self.lifetime_envs_done();
        if self.released && !self.gate.is_closing() {
            match self.forced {
                Forced::None if envs_done => {
                    if self.close_endless_after_envs() {
                        return;
                    }
                }
                Forced::Release => {
                    if let Some(graph) = self.graph.as_ref() {
                        if self.forced_needs_gate(graph, SealMode::ForceRelease) {
                            self.gate.close(self.fall(FAST_RELEASE_MS));
                            return;
                        }
                    }
                }
                Forced::Choke => {
                    if let Some(graph) = self.graph.as_ref() {
                        if self.forced_needs_gate(graph, SealMode::Choke) {
                            self.gate.close(self.fall(CHOKE_MS));
                            return;
                        }
                    }
                }
                Forced::None => {}
            }
        }
        let Some(graph) = self.graph.as_ref() else {
            self.active = false;
            return;
        };
        if !self.still_audible(graph) {
            self.active = false;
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

/// Sums what the cables arriving at a slot bring to each of its inputs, clearing `finite`
/// if any wire or summed input is non-finite.
#[inline(always)]
fn gather_node_inputs<const WATCHED: bool>(
    graph: &CompiledGraph,
    slot: usize,
    cables_smooth: &[Smooth<f32>],
    slots: &[[f64; 2]],
    prev_slots: &[[f64; 2]],
    cable_peaks: &mut [f32],
    finite: &mut bool,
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
        let Some(source) = ops.get(from) else {
            continue;
        };
        let raw_src = if c.feedback {
            prev_slots.get(from)
        } else {
            slots.get(from)
        };
        let (Some(&raw_src), Some(amt_sm)) = (raw_src, cables_smooth.get(ci)) else {
            continue;
        };
        let amt_f32 = amt_sm.current();
        if WATCHED {
            if let Some(peak_slot) = cable_peaks.get_mut(ci) {
                let src_mag = raw_src[0].abs().max(raw_src[1].abs()) as f32;
                let level = cable_signal_level(op.kind, c.to_port, src_mag, amt_f32);
                if level.is_finite() && level > *peak_slot {
                    *peak_slot = level;
                }
            }
        }
        let amt = f64::from(amt_f32);
        match c.to_port {
            InPort::In => {
                inputs.in_audio[0] += raw_src[0] * amt;
                inputs.in_audio[1] += raw_src[1] * amt;
                *finite &= inputs.in_audio[0].is_finite() & inputs.in_audio[1].is_finite();
            }
            InPort::Cv => {
                inputs.cv_stereo[0] += raw_src[0] * amt;
                inputs.cv_stereo[1] += raw_src[1] * amt;
                *finite &= inputs.cv_stereo[0].is_finite() & inputs.cv_stereo[1].is_finite();
                if op.kind == ModuleKindTag::Filter && source.kind == ModuleKindTag::Env {
                    // An envelope gives a level from nothing to all the way open.
                    let env_lvl = stereo_mid(raw_src);
                    if env_lvl > inputs.filter_env_level {
                        inputs.filter_env_level = env_lvl;
                    }
                    *finite &= inputs.filter_env_level.is_finite();
                }
            }
            InPort::PitchCv => {
                inputs.pitch_cv += stereo_mid(raw_src) * amt;
                *finite &= inputs.pitch_cv.is_finite();
            }
            InPort::FmIn => {
                let mono = stereo_mid(raw_src);
                let depth = amt.signum() * fm_depth_from_amount(amt.abs() as f32);
                inputs.fm_cycles += mono * depth;
                *finite &= inputs.fm_cycles.is_finite();
            }
            InPort::PwCv => {
                inputs.pw_cv += stereo_mid(raw_src) * amt;
                *finite &= inputs.pw_cv.is_finite();
            }
            InPort::TrigIn => {
                inputs.trig_in += stereo_mid(raw_src) * amt;
                *finite &= inputs.trig_in.is_finite();
            }
        }
    }
    inputs
}

#[cfg(test)]
mod tests;
