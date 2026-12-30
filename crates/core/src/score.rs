//! Flat executable score (`ScoreWindow`) shared by real-time playback,
//! offline WAV rendering, asset readiness, and arrangement projection.

use crate::material::{EventOrigin, Id, MAX_LINKS};
use crate::mixer::{
    validate_mixer_automations, validate_rack_graph, CompiledMixerTarget, EffectDevice,
    MixerParamTarget, MixerState, OutParam, Rack, RackRef, RackRole, MAX_RACKS,
};
use crate::music::{EndRule, TimeSignature, MAX_CHORD_TONES};
use crate::params::InstrumentParam;
use crate::rack::{compile_zone_graph, CompiledZoneGraph, ModuleParam, RackPatch};
use anyhow::{ensure, Context, Result};
use std::sync::Arc;

pub use crate::mixer::MAX_VOICE_RACKS;
pub const MAX_BARS: usize = crate::material::MAX_BARS;

/// Transport step window covered by a live ring score.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveWindow {
    /// First transport step represented in the ring (inclusive).
    pub start: u64,
    /// Exclusive upper bound (`start + ring_steps`).
    pub end: u64,
    /// Transport step where playback stops, when the song's end rule is Stop.
    pub stop_at: Option<u64>,
}

impl LiveWindow {
    pub fn contains(self, step: u64) -> bool {
        step >= self.start && step < self.end
    }

    pub fn length(self) -> u64 {
        self.end.saturating_sub(self.start).max(1)
    }

    pub fn slot(self, step: u64) -> usize {
        (step % self.length()) as usize
    }
}

/// The place in the song that one transport step plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SongStep {
    /// Counts on past the end of a song that continues, and returns to an earlier step at a loop.
    pub step: u64,
    /// Where a loop starts over or a jump lands, how many steps the passage before it lasted.
    pub ended: Option<u64>,
}

/// One resolved chord tone attached to a `ScoreEvent`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ResolvedChordTone {
    pub midi: u8,
    pub velocity: f32,
    pub gate: f32,
}

/// One per-hit normalized parameter lock attached to a `ScoreEvent`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamLock {
    pub target: InstrumentParam,
    pub value: f32,
}

/// One compiled Sound Rack entry inside a [`ScoreWindow`] (`Voice`, `Bus`, or `Return`).
///
/// Maps 1:1 to a slot index in the runtime router (`0..MAX_RACKS`), holding both the
/// authored `Rack` (voice patch, stereo effect chain, and terminal `OutStrip`) and the
/// pre-compiled flat zone DAGs for `Voice` Racks with zero duplication.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreRack {
    pub rack: Rack,
    /// Pre-compiled flat topological DAGs aligned 1:1 with `the voice patch’s zones` (empty for Bus/Return).
    pub compiled_zones: Vec<CompiledZoneGraph>,
}

impl ScoreRack {
    pub fn new(rack: Rack) -> Self {
        Self {
            rack,
            compiled_zones: Vec::new(),
        }
    }

    #[inline]
    pub const fn id(&self) -> Id {
        self.rack.id
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.rack.name
    }

    #[inline]
    pub const fn role(&self) -> RackRole {
        self.rack.role()
    }

    #[inline]
    pub fn voice(&self) -> Option<&RackPatch> {
        self.rack.voice_patch()
    }

    #[inline]
    pub fn voice_mut(&mut self) -> Option<&mut RackPatch> {
        self.rack.voice_patch_mut()
    }

    /// Re-compile all `the voice patch’s zones` into flat [`CompiledZoneGraph`] programs.
    /// Must be called after any static macro mutation so `CompiledCable.amount` matches `rack`.
    pub fn compile_zones(&mut self) -> Result<()> {
        self.compiled_zones.clear();
        let Some(voice) = self.rack.voice_patch() else {
            return Ok(());
        };
        self.compiled_zones.reserve(voice.zones.len());
        for zone in &voice.zones {
            self.compiled_zones.push(compile_zone_graph(zone)?);
        }
        Ok(())
    }

    /// Look up the compiled DAG for stable `zone_id`.
    #[inline]
    pub fn compiled_zone(&self, zone_id: u16) -> Option<&CompiledZoneGraph> {
        self.compiled_zones.iter().find(|g| g.zone_id == zone_id)
    }

    /// True if any zone inside this Rack contains a `Sampler` module.
    pub fn has_samplers(&self) -> bool {
        self.rack.voice_patch().is_some_and(RackPatch::has_samplers)
    }
}

/// One scheduled note hit (possibly polyphonic chord + per-hit parameter locks)
/// at fractional offset `offset ∈ [0.0, 1.0)` inside a 16th-note step.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreEvent {
    /// Dense index into [`ScoreWindow::racks`] (always targeting a `RackRole::Voice` Rack).
    pub rack_idx: u8,
    pub lane_id: Option<Id>,
    /// Fractional position inside the 16th-note step (`0.0 <= offset < 1.0`).
    pub offset: f32,
    pub midi: u8,
    pub velocity: f32,
    pub gate: f32,
    pub chord: [ResolvedChordTone; MAX_CHORD_TONES],
    pub chord_len: u8,
    pub(crate) lock_start: u32,
    pub(crate) lock_len: u16,
}

impl ScoreEvent {
    pub fn chord_tones(&self) -> &[ResolvedChordTone] {
        let len = usize::from(self.chord_len).min(self.chord.len());
        &self.chord[..len]
    }
}

/// A sampler marker may follow a normalized source, an absolute section pin,
/// or the module's authored window. Only the trigger knows the decoded bounds.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum FrameValue<T = f32> {
    #[default]
    Written,
    Native(usize),
    Normalized(T),
}

/// All four markers are sampled before moving either edge of a region.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameControls {
    pub sample_start: FrameValue,
    pub sample_end: FrameValue,
    pub loop_start: FrameValue,
    pub loop_end: FrameValue,
}

impl FrameControls {
    pub fn get(&self, param: ModuleParam) -> FrameValue {
        match param {
            ModuleParam::SampleStart => self.sample_start,
            ModuleParam::SampleEnd => self.sample_end,
            ModuleParam::LoopStart => self.loop_start,
            ModuleParam::LoopEnd => self.loop_end,
            _ => FrameValue::Written,
        }
    }
}

impl FromIterator<(ModuleParam, FrameValue)> for FrameControls {
    fn from_iter<I: IntoIterator<Item = (ModuleParam, FrameValue)>>(iter: I) -> Self {
        let mut frames = Self::default();
        for (param, value) in iter {
            match param {
                ModuleParam::SampleStart => frames.sample_start = value,
                ModuleParam::SampleEnd => frames.sample_end = value,
                ModuleParam::LoopStart => frames.loop_start = value,
                ModuleParam::LoopEnd => frames.loop_end = value,
                _ => {}
            }
        }
        frames
    }
}

pub(crate) mod automation;
use automation::{Motion, Timeline};

pub(crate) type FrameStep = FrameValue<Motion>;

/// One modulation lane targeting a Voice Rack parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct ModLane<T = Motion> {
    pub rack_idx: u8,
    pub target: InstrumentParam,
    pub(crate) steps: Timeline<T>,
}

impl ModLane {
    #[inline]
    pub fn evaluate(&self, pos: f64) -> f32 {
        self.steps.sample(pos)
    }
}

impl ModLane<FrameStep> {
    #[inline]
    pub fn trigger_value(&self, pos: f64) -> FrameValue {
        match self.steps.at(pos) {
            Some((FrameStep::Normalized(curve), t)) => FrameValue::Normalized(curve.sample(t)),
            Some((FrameStep::Native(frame), _)) => FrameValue::Native(*frame),
            _ => FrameValue::Written,
        }
    }

    pub(crate) fn sampler(&self) -> Option<(u8, u16, u16)> {
        match self.target {
            InstrumentParam::Module {
                zone,
                module,
                param,
            } if param.is_frame_based() => Some((self.rack_idx, zone, module)),
            _ => None,
        }
    }
}

/// Events, step index, parameter locks and origins form one immutable unit.
/// Every sound using these events shares their indexes and sample requirements.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Notes {
    events: Vec<ScoreEvent>,
    step_ranges: Vec<(u32, u32)>,
    locks: Vec<ParamLock>,
    required_rack_ids: Vec<Id>,
    provenance: Vec<EventOrigin>,
}

impl Notes {
    pub(crate) fn from_steps(
        buckets: Vec<Vec<(usize, ScoreEvent)>>,
        locks: Vec<ParamLock>,
        mut provenance: Vec<EventOrigin>,
    ) -> Result<Self> {
        let mut events = Vec::new();
        let mut step_ranges = Vec::with_capacity(buckets.len());
        let mut start = 0;
        for mut bucket in buckets {
            bucket.sort_by(|(lane_a, a), (lane_b, b)| {
                a.offset
                    .total_cmp(&b.offset)
                    .then_with(|| a.rack_idx.cmp(&b.rack_idx))
                    .then_with(|| lane_a.cmp(lane_b))
            });
            events.extend(bucket.into_iter().map(|(_, event)| event));
            let end = u32::try_from(events.len()).context("Too many events for the step index")?;
            step_ranges.push((start, end));
            start = end;
        }
        provenance.sort_by_key(|p| (p.song_step, p.rack, p.placement));
        let required_rack_ids = provenance
            .iter()
            .map(|p| p.rack)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        Ok(Self {
            events,
            step_ranges,
            locks,
            required_rack_ids,
            provenance,
        })
    }
}

/// Flat executable score for a finite song or live sliding ring.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreWindow {
    pub title: String,
    pub bpm: f64,
    pub time_signature: TimeSignature,
    pub root_midi: u8,
    pub scale: Vec<i8>,
    pub bars: usize,
    pub end_rule: EndRule,
    pub live_window: Option<LiveWindow>,
    /// All compiled user Sound Racks (`Voice`, `Bus`, `Return`), indexed 1:1 by router slot.
    pub racks: Vec<ScoreRack>,
    /// Singular terminal Master Sound Rack.
    pub master: Rack,
    /// Compiled runtime mixer state (automations, ducks, live flags, filter grooves).
    pub mixer: MixerState,
    pub(crate) notes: Arc<Notes>,
    /// Per-step effective tempo in BPM aligned 1:1 with `step_ranges`; empty means constant `self.bpm`.
    pub step_bpm: Vec<f64>,
    /// In a live window, the place in the song each slot plays. Empty for a whole arrangement.
    pub(crate) song_steps: Vec<SongStep>,
    /// Active continuous/step voice modulations (Value Rule: unmodulated params absent).
    pub mod_lanes: Vec<ModLane>,
    /// Grouped by rack, zone and sampler. Read at note-on only.
    pub frame_lanes: Vec<ModLane<FrameStep>>,
}

impl ScoreWindow {
    /// All compiled events in slot order, then by offset, rack and lane.
    pub fn events(&self) -> &[ScoreEvent] {
        &self.notes.events
    }

    /// Which musical occurrence gave rise to each hit, in song-step order.
    pub fn provenance(&self) -> &[EventOrigin] {
        &self.notes.provenance
    }

    /// Sorted unique Voice Rack IDs that play at least one event.
    pub fn required_rack_ids(&self) -> &[Id] {
        &self.notes.required_rack_ids
    }

    /// Yield only samplers on the triggered zone, with both bounds resolved together.
    pub fn sampler_controls(
        &self,
        rack: u8,
        zone: u16,
        pos: f64,
    ) -> impl Iterator<Item = (u16, FrameControls)> + '_ {
        let lanes = &self.frame_lanes;
        let start = lanes.partition_point(|l| l.sampler() < Some((rack, zone, 0)));
        lanes[start..]
            .chunk_by(|a, b| a.sampler() == b.sampler())
            .map_while(move |group| {
                let (r, z, module) = group.first()?.sampler()?;
                if (r, z) != (rack, zone) {
                    return None;
                }
                let controls = group
                    .iter()
                    .filter_map(|lane| {
                        let InstrumentParam::Module { param, .. } = lane.target else {
                            return None;
                        };
                        Some((param, lane.trigger_value(pos)))
                    })
                    .collect();
                Some((module, controls))
            })
    }

    pub fn bars(&self) -> usize {
        self.bars.max(1)
    }

    /// An arrangement that keeps ringing plays through its final interval
    /// and holds the value immediately before the cut. A live window owns
    /// its own transport-to-song mapping, including post-arrangement tails.
    #[inline]
    pub fn automation_position(&self, position: f64) -> f64 {
        if self.live_window.is_none() && self.end_rule == EndRule::Continue {
            position.min(automation::tail_position(self.arrangement_steps()))
        } else {
            position
        }
    }

    pub fn arrangement_steps(&self) -> usize {
        self.notes.step_ranges.len()
    }

    pub fn step_seconds(&self) -> f64 {
        crate::dsp::step_seconds_at_bpm(self.bpm)
    }

    /// Effective tempo in BPM at `step_slot` (`self.step_bpm` when present, otherwise `self.bpm`).
    #[inline]
    pub fn bpm_at(&self, step_slot: usize) -> f64 {
        self.step_bpm.get(step_slot).copied().unwrap_or(self.bpm)
    }

    pub fn rack_index(&self, id: Id) -> Option<usize> {
        self.racks.iter().position(|r| r.rack.id == id)
    }

    pub fn rack(&self, id: Id) -> Option<&Rack> {
        self.racks.iter().find(|r| r.rack.id == id).map(|r| &r.rack)
    }

    pub fn rack_mut(&mut self, id: Id) -> Option<&mut Rack> {
        self.racks
            .iter_mut()
            .find(|r| r.rack.id == id)
            .map(|r| &mut r.rack)
    }

    pub fn rack_ref(&self, rack: RackRef) -> Option<&Rack> {
        match rack {
            RackRef::Master => Some(&self.master),
            RackRef::Rack(id) => self.rack(id),
        }
    }

    pub fn rack_ref_mut(&mut self, rack: RackRef) -> Option<&mut Rack> {
        match rack {
            RackRef::Master => Some(&mut self.master),
            RackRef::Rack(id) => self.rack_mut(id),
        }
    }

    pub fn rack_name(&self, rack: RackRef) -> Option<&str> {
        match rack {
            RackRef::Master => Some(self.master.name.as_str()),
            RackRef::Rack(id) => self.rack(id).map(|r| r.name.as_str()),
        }
    }

    /// Iterate over every chain effect device across all user Racks and Master.
    pub fn all_effects(&self) -> impl Iterator<Item = &EffectDevice> {
        self.racks
            .iter()
            .flat_map(|r| r.rack.chain.iter())
            .chain(self.master.chain.iter())
    }

    /// Map an absolute transport step to its slot in `step_ranges` (`0..timeline_steps`).
    #[inline]
    pub fn step_slot(&self, abs_step: u64) -> Option<usize> {
        let len = self.notes.step_ranges.len();
        if len == 0 {
            return None;
        }
        if let Some(window) = self.live_window {
            if !window.contains(abs_step) {
                return None;
            }
            Some(window.slot(abs_step).min(len - 1))
        } else {
            if matches!(self.end_rule, EndRule::Continue | EndRule::Stop) && abs_step >= len as u64
            {
                return None;
            }
            Some((abs_step % len as u64) as usize)
        }
    }

    /// The place in the song that transport step `abs_step` plays, or `None` outside a live window.
    #[inline]
    pub fn song_step(&self, abs_step: u64) -> Option<SongStep> {
        if self.live_window.is_some() {
            return self.song_steps.get(self.step_slot(abs_step)?).copied();
        }
        let step = self
            .step_slot(abs_step)
            .map_or(abs_step, |slot| slot as u64);
        let starts_over = step == 0 && abs_step > 0;
        Some(SongStep {
            step,
            ended: starts_over.then_some(self.arrangement_steps() as u64),
        })
    }

    /// Zero-allocation slice of all events (including sub-step events) firing during `abs_step`.
    #[inline]
    pub fn step_events(&self, abs_step: u64) -> &[ScoreEvent] {
        let Some(slot) = self.step_slot(abs_step) else {
            return &[];
        };
        let Some(&(start, end)) = self.notes.step_ranges.get(slot) else {
            return &[];
        };
        self.notes
            .events
            .get(start as usize..end as usize)
            .unwrap_or(&[])
    }

    /// First event emitted by Rack slot `rack_idx` at `abs_step`, if any.
    #[inline]
    pub fn event_for(&self, rack_idx: usize, abs_step: u64) -> Option<&ScoreEvent> {
        self.step_events(abs_step)
            .iter()
            .find(|ev| usize::from(ev.rack_idx) == rack_idx)
    }

    /// Zero-allocation slice of per-hit parameter locks for `event`.
    #[inline]
    pub fn event_locks(&self, event: &ScoreEvent) -> &[ParamLock] {
        let start = event.lock_start as usize;
        let Some(end) = start.checked_add(usize::from(event.lock_len)) else {
            return &[];
        };
        self.notes.locks.get(start..end).unwrap_or(&[])
    }

    /// Find an effect device on any Rack or Master by its stable ID.
    pub fn find_device(&self, id: u64) -> Option<(RackRef, &EffectDevice)> {
        for r in &self.racks {
            if let Some(dev) = r.rack.chain.iter().find(|d| d.id == id) {
                return Some((RackRef::Rack(r.rack.id), dev));
            }
        }
        if let Some(dev) = self.master.chain.iter().find(|d| d.id == id) {
            return Some((RackRef::Master, dev));
        }
        None
    }

    pub fn read_mixer_param(&self, target: impl Into<CompiledMixerTarget>) -> Option<f32> {
        match target.into() {
            CompiledMixerTarget::Param(MixerParamTarget::Out { rack, param }) => {
                let out = &self.rack_ref(rack)?.out;
                Some(match param {
                    OutParam::Gain => param.normalize(out.gain),
                    OutParam::Pan => param.normalize(out.pan),
                })
            }
            CompiledMixerTarget::OutGainScale { rack } => self.rack_ref(rack).map(|_| 1.0),
            CompiledMixerTarget::Param(MixerParamTarget::Send { rack, target }) => {
                let sends = match rack {
                    RackRef::Rack(id) => &self.rack(id)?.out.sends,
                    RackRef::Master => return None,
                };
                Some(
                    sends
                        .iter()
                        .find(|s| s.target == target)
                        .map_or(0.0, |s| s.amount.clamp(0.0, 1.0)),
                )
            }
            CompiledMixerTarget::Param(MixerParamTarget::Device { device_id, param }) => {
                self.find_device(device_id)?.1.read_normalized(param)
            }
            CompiledMixerTarget::Param(MixerParamTarget::RackMod {
                rack,
                modulator,
                param,
            }) => self
                .rack_ref(rack)?
                .modulator(modulator)?
                .kind
                .read_normalized(param),
            CompiledMixerTarget::Param(MixerParamTarget::RackModLink { rack, link }) => {
                Some(crate::mixer::RackModLink::normalize_amount(
                    self.rack_ref(rack)?.mod_link(link)?.amount,
                ))
            }
        }
    }

    /// Resolve a mixer parameter at `song_step`, applying mixer automation if present.
    pub fn resolve_mixer_param(
        &self,
        target: impl Into<CompiledMixerTarget>,
        song_step: f64,
    ) -> f32 {
        let target = target.into();
        let base = self.read_mixer_param(target).unwrap_or(0.0);
        self.mixer
            .automations
            .iter()
            .find(|lane| lane.target == target)
            .map_or(base, |lane| lane.evaluate(song_step))
    }

    /// Whether a specific mixer parameter has an active automation lane (Value Rule guard).
    pub fn has_mixer_automation(&self, target: impl Into<CompiledMixerTarget>) -> bool {
        let target = target.into();
        self.mixer
            .automations
            .iter()
            .any(|lane| lane.target == target)
    }

    pub fn validate(&self) -> Result<()> {
        crate::domain::Bpm::new(self.bpm)?;
        ensure!(
            (1..=MAX_BARS).contains(&self.bars),
            "Score bars must be 1..={MAX_BARS}"
        );
        ensure!(
            self.racks.len() <= MAX_RACKS,
            "At most {MAX_RACKS} racks are supported"
        );
        let rack_refs: Vec<&Rack> = self.racks.iter().map(|r| &r.rack).collect();
        validate_rack_graph(&self.master, &rack_refs, &self.mixer.ducks)?;
        validate_mixer_automations(
            &self.master,
            &rack_refs,
            &self.mixer.automations,
            self.arrangement_steps() as u32,
        )?;
        for sr in &self.racks {
            if let Some(voice) = sr.rack.voice_patch() {
                ensure!(
                    sr.compiled_zones.len() == voice.zones.len(),
                    "Score rack '{}' compiled zone graph count mismatch",
                    sr.rack.name
                );
                for (zone, graph) in voice.zones.iter().zip(&sr.compiled_zones) {
                    ensure!(
                        graph.zone_id == zone.id,
                        "Score rack '{}' compiled zone ID {} does not match zone {}",
                        sr.rack.name,
                        graph.zone_id,
                        zone.id
                    );
                    let op_count = graph.ops.len();
                    ensure!(
                        op_count == zone.modules.len()
                            && graph.column_layout.len() == op_count
                            && usize::from(graph.out_slot) < op_count,
                        "Score rack '{}' zone '{}' has invalid compiled op bounds",
                        sr.rack.name,
                        zone.name
                    );
                    for op in &graph.ops {
                        ensure!(
                            usize::from(op.module_index) < zone.modules.len(),
                            "Score rack '{}' zone '{}' op module_index out of bounds",
                            sr.rack.name,
                            zone.name
                        );
                        let cable_end = usize::from(op.in_cable_start)
                            .checked_add(usize::from(op.in_cable_len));
                        ensure!(
                            cable_end.is_some_and(|e| e <= graph.cables.len()),
                            "Score rack '{}' zone '{}' op cable slice out of bounds",
                            sr.rack.name,
                            zone.name
                        );
                    }
                    for cable in &graph.cables {
                        ensure!(
                            usize::from(cable.from_slot) < op_count
                                && usize::from(cable.to_slot) < op_count
                                && cable.amount.is_finite(),
                            "Score rack '{}' zone '{}' compiled cable out of bounds",
                            sr.rack.name,
                            zone.name
                        );
                    }
                    for &slot in graph
                        .lifetime_envs
                        .iter()
                        .chain(graph.env_gated_vcas.iter())
                        .chain(graph.post_gate_tail_slots.iter())
                        .chain(graph.sampler_slots.iter())
                        .chain(graph.audio_sources.iter().map(|source| &source.slot))
                    {
                        ensure!(
                            usize::from(slot) < op_count,
                            "Score rack '{}' zone '{}' compiled slot index out of bounds",
                            sr.rack.name,
                            zone.name
                        );
                    }
                }
            } else {
                ensure!(
                    sr.compiled_zones.is_empty(),
                    "Non-voice rack '{}' must have empty compiled_zones",
                    sr.rack.name
                );
            }
        }
        self.time_signature.validate()?;
        ensure!(
            !self.notes.step_ranges.is_empty()
                && self.notes.step_ranges.len() <= crate::material::MAX_SONG_STEPS,
            "Score step_ranges length {} out of bounds",
            self.notes.step_ranges.len()
        );
        for &(start, end) in &self.notes.step_ranges {
            ensure!(
                start <= end && (end as usize) <= self.notes.events.len(),
                "Score step_ranges entry ({start}, {end}) exceeds events length {}",
                self.notes.events.len()
            );
        }
        ensure!(
            self.step_bpm.is_empty() || self.step_bpm.len() == self.notes.step_ranges.len(),
            "Score step_bpm length must be empty or match step_ranges"
        );
        ensure!(
            self.song_steps.len() == self.live_window.map_or(0, |_| self.notes.step_ranges.len()),
            "A live score needs the song step of every slot"
        );
        for &bpm in &self.step_bpm {
            crate::domain::Bpm::new(bpm).context("Invalid per-step tempo")?;
        }
        for ev in self.events() {
            let rack = self.racks.get(usize::from(ev.rack_idx)).with_context(|| {
                format!(
                    "Score event rack_idx {} out of bounds ({} racks)",
                    ev.rack_idx,
                    self.racks.len()
                )
            })?;
            ensure!(
                rack.rack.role() == RackRole::Voice,
                "Score event rack_idx {} targets non-voice rack '{}'",
                ev.rack_idx,
                rack.rack.name
            );
            ensure!(
                ev.offset.is_finite() && (0.0..1.0).contains(&ev.offset),
                "Score event offset {} must be finite in [0.0, 1.0)",
                ev.offset
            );
            ensure!(ev.midi <= 127, "Score event midi {} out of bounds", ev.midi);
            crate::domain::Velocity::new(ev.velocity)
                .with_context(|| format!("Score event velocity {} out of bounds", ev.velocity))?;
            ensure!(
                ev.gate.is_finite() && ev.gate > 0.0,
                "Score event gate {} must be finite and > 0",
                ev.gate
            );
            ensure!(
                usize::from(ev.chord_len) <= ev.chord.len(),
                "Score event chord_len {} exceeds max {}",
                ev.chord_len,
                ev.chord.len()
            );
            for tone in &ev.chord[..usize::from(ev.chord_len)] {
                ensure!(
                    tone.midi <= 127
                        && crate::domain::Velocity::new(tone.velocity).is_ok()
                        && tone.gate.is_finite()
                        && tone.gate > 0.0,
                    "Score event chord tone out of bounds"
                );
            }
            ensure!(
                usize::from(ev.lock_len) <= MAX_LINKS,
                "Score event has {} per-note controls, exceeding the maximum of {MAX_LINKS}",
                ev.lock_len
            );
            let lock_end = (ev.lock_start as usize).checked_add(usize::from(ev.lock_len));
            ensure!(
                lock_end.is_some_and(|e| e <= self.notes.locks.len()),
                "Score event lock range ({}, +{}) exceeds locks length {}",
                ev.lock_start,
                ev.lock_len,
                self.notes.locks.len()
            );
        }
        for lock in &self.notes.locks {
            ensure!(
                lock.value.is_finite() && (0.0..=1.0).contains(&lock.value),
                "Score param lock value {} must be finite in [0.0, 1.0]",
                lock.value
            );
        }
        let mut previous = None;
        for lane in &self.frame_lanes {
            let key = lane
                .sampler()
                .context("Frame automation requires a sampler marker")?;
            ensure!(
                previous.is_none_or(|prev| prev <= key),
                "Sampler lanes must be grouped by module"
            );
            previous = Some(key);
            let rack = self
                .racks
                .get(usize::from(lane.rack_idx))
                .context("Sampler lane rack missing")?;
            rack.rack.validate_voice_param(lane.target)?;
            ensure!(
                (lane.steps.len() == 1 || lane.steps.len() == self.arrangement_steps())
                    && lane
                        .steps
                        .iter()
                        .all(|v| !matches!(v, FrameStep::Normalized(n) if !n.is_normalized())),
                "Invalid sampler automation"
            );
        }
        for lane in &self.mod_lanes {
            ensure!(
                !lane.target.is_frame_based(),
                "Sampler markers require frame automation"
            );
            let rack = self
                .racks
                .get(usize::from(lane.rack_idx))
                .with_context(|| {
                    format!(
                        "Score mod_lane rack_idx {} out of bounds ({} racks)",
                        lane.rack_idx,
                        self.racks.len()
                    )
                })?;
            ensure!(
                rack.rack.role() == RackRole::Voice,
                "Score mod_lane rack_idx {} targets non-voice rack '{}'",
                lane.rack_idx,
                rack.rack.name
            );
            ensure!(
                lane.steps.len() == self.arrangement_steps(),
                "Voice automation must cover the score"
            );
            ensure!(
                lane.steps.iter().all(|step| step.is_normalized()),
                "Score mod_lane values must be finite in [0.0, 1.0]"
            );
        }
        Ok(())
    }

    /// Fast sound-only patch update: updates BPM, compiled Racks, Master, and runtime mixer
    /// state while reusing all evaluated events, locks, modulations, and provenance.
    pub(crate) fn with_sound_updates(
        &self,
        bpm: f64,
        racks: Vec<ScoreRack>,
        master: Rack,
        mixer: MixerState,
    ) -> Self {
        let mut next = self.clone();
        next.bpm = bpm;
        next.racks = racks;
        next.master = master;
        next.mixer = mixer;
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_window_validate_checks_mixer_topology() {
        let mut score = ScoreWindow {
            title: "Test".into(),
            bpm: 120.0,
            time_signature: TimeSignature::COMMON,
            root_midi: 60,
            scale: vec![0, 2, 4, 5, 7, 9, 11],
            bars: 1,
            end_rule: EndRule::Loop,
            live_window: None,
            racks: Vec::new(),
            master: Rack::master(),
            mixer: MixerState::default(),
            notes: Arc::new(Notes::from_steps(vec![Vec::new(); 16], vec![], vec![]).unwrap()),
            step_bpm: Vec::new(),
            song_steps: Vec::new(),
            mod_lanes: Vec::new(),
            frame_lanes: Vec::new(),
        };
        score.validate().unwrap();
        assert_eq!(score.bpm_at(0), 120.0);

        score.step_bpm = vec![124.0; 16];
        score.step_bpm[8] = 128.0;
        score.validate().unwrap();
        assert_eq!(score.bpm_at(0), 124.0);
        assert_eq!(score.bpm_at(8), 128.0);
        assert_eq!(score.bpm_at(999), 120.0);

        score.step_bpm = vec![120.0; 4];
        assert!(score.validate().is_err());
        score.step_bpm.clear();

        score.master.out.gain = f32::NAN;
        assert!(score.validate().is_err());
    }

    #[test]
    fn per_hit_lock_count_is_bounded_even_when_the_score_table_is_larger() {
        let mut score = crate::material::Project::demo().compile().unwrap();
        let lock = ParamLock {
            target: InstrumentParam::Rack {
                param: crate::rack::RackParam::Gain,
            },
            value: 0.5,
        };
        let notes = Arc::make_mut(&mut score.notes);
        let first = notes.locks.len();
        notes.locks.extend(std::iter::repeat_n(lock, MAX_LINKS + 1));
        notes.events[0].lock_start = first as u32;
        notes.events[0].lock_len = MAX_LINKS as u16;
        score.validate().unwrap();
        Arc::make_mut(&mut score.notes).events[0].lock_len += 1;
        let error = score.validate().unwrap_err().to_string();
        assert!(error.contains("per-note controls"), "{error}");
    }

    #[test]
    fn step_slot_stops_past_end_and_validate_rejects_corrupt_indices_and_nan() {
        let mut score = crate::material::Project::demo().compile().unwrap();
        let len = score.arrangement_steps() as u64;

        score.end_rule = EndRule::Stop;
        assert_eq!(score.step_slot(len - 1), Some((len - 1) as usize));
        assert_eq!(score.step_slot(len), None);
        assert_eq!(score.step_slot(len + 16), None);

        score.end_rule = EndRule::Continue;
        assert_eq!(score.step_slot(len), None);

        // OOB step_ranges rejected.
        let mut bad_range = score.clone();
        Arc::make_mut(&mut bad_range.notes).step_ranges[0] =
            (0, bad_range.events().len() as u32 + 5);
        assert!(bad_range.validate().is_err());

        // OOB rack_idx rejected.
        let mut bad_rack = score.clone();
        Arc::make_mut(&mut bad_rack.notes).events[0].rack_idx = 250;
        assert!(bad_rack.validate().is_err());

        // OOB chord_len rejected.
        let mut bad_chord = score.clone();
        Arc::make_mut(&mut bad_chord.notes).events[0].chord_len = (MAX_CHORD_TONES + 1) as u8;
        assert!(bad_chord.validate().is_err());

        // OOB lock range rejected.
        let mut bad_lock = score.clone();
        Arc::make_mut(&mut bad_lock.notes).events[0].lock_start = u32::MAX;
        Arc::make_mut(&mut bad_lock.notes).events[0].lock_len = 2;
        assert!(bad_lock.validate().is_err());

        // Empty / NaN ModLane rejected, and ModLane::evaluate(NaN) stays finite.
        let lane = ModLane {
            rack_idx: 0,
            target: InstrumentParam::Rack {
                param: crate::rack::RackParam::Cutoff,
            },
            steps: Timeline::constant(score.arrangement_steps(), Motion::fixed(0.25)),
        };
        assert!(lane.evaluate(f64::NAN).is_finite());
        let mut bad_lane = score.clone();
        bad_lane.mod_lanes.push(ModLane {
            steps: Timeline::constant(score.arrangement_steps(), Motion::fixed(f32::NAN)),
            ..lane.clone()
        });
        assert!(bad_lane.validate().is_err());
    }
}
