//! Flat executable score (`ScoreWindow`) shared by real-time playback,
//! offline WAV rendering, asset readiness, and arrangement projection.

use crate::material::{EventOrigin, Id};
use crate::mixer::{
    Channel, ChannelParam, ChannelRef, CompiledMixerTarget, EffectDevice, Mixer, MixerParamTarget,
};
use crate::music::{EndRule, TimeSignature, MAX_CHORD_TONES, MAX_STEPS_PER_BAR};
use crate::params::{InstrumentParam, ValueMode};
use crate::rack::{compile_zone_graph, CompiledZoneGraph, RackPatch};
use anyhow::{ensure, Result};

pub use crate::material::MAX_INSTRUMENTS;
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

/// One dense instrument entry inside a `ScoreWindow`.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreInstrument {
    pub id: Id,
    pub name: String,
    pub rack: RackPatch,
    /// Pre-compiled flat topological DAGs aligned 1:1 with `rack.zones`.
    pub compiled_zones: Vec<CompiledZoneGraph>,
    pub channel: Id,
}

impl ScoreInstrument {
    /// Re-compile all `rack.zones` into flat [`CompiledZoneGraph`] programs.
    /// Must be called after any static macro mutation so `CompiledCable.amount` matches `rack`.
    pub fn compile_zones(&mut self) -> Result<()> {
        self.compiled_zones.clear();
        self.compiled_zones.reserve(self.rack.zones.len());
        for zone in &self.rack.zones {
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
        self.rack.has_samplers()
    }
}

/// One scheduled note hit (possibly polyphonic chord + per-hit parameter locks)
/// at fractional offset `offset ∈ [0.0, 1.0)` inside a 16th-note step.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreEvent {
    pub inst_idx: u8,
    pub lane_id: Option<Id>,
    /// Fractional position inside the 16th-note step (`0.0 <= offset < 1.0`).
    pub offset: f32,
    pub midi: u8,
    pub velocity: f32,
    pub gate: f32,
    pub chord: [ResolvedChordTone; MAX_CHORD_TONES],
    pub chord_len: u8,
    pub lock_start: u32,
    pub lock_len: u16,
}

impl ScoreEvent {
    pub fn chord_tones(&self) -> &[ResolvedChordTone] {
        let len = usize::from(self.chord_len).min(self.chord.len());
        &self.chord[..len]
    }
}

/// Active continuous modulation lane targeting one instrument parameter.
/// Enforces the Value Rule structurally: only modulated targets exist here.
#[derive(Clone, Debug, PartialEq)]
pub struct ModLane {
    pub inst_idx: u8,
    pub target: InstrumentParam,
    pub mode: ValueMode,
    /// Normalized `0.0..=1.0` value sampled at each step `0..timeline_steps`.
    pub values: Vec<f32>,
}

impl ModLane {
    /// Evaluate this modulation lane at fractional step position `pos` (in `[0, len)`).
    #[inline]
    pub fn evaluate(&self, pos: f64) -> f32 {
        let len = self.values.len();
        if len == 0 {
            return 0.0;
        }
        let sanitize = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        if !pos.is_finite() {
            return sanitize(self.values[0]);
        }
        let wrapped = pos.rem_euclid(len as f64);
        let cur = (wrapped.floor() as usize) % len;
        match self.mode {
            ValueMode::Hold => sanitize(self.values[cur]),
            ValueMode::Ramp => {
                if len == 1 {
                    return sanitize(self.values[0]);
                }
                let next = (cur + 1) % len;
                let frac = ((wrapped - wrapped.floor()) as f32).clamp(0.0, 1.0);
                let a = sanitize(self.values[cur]);
                let b = sanitize(self.values[next]);
                (a + (b - a) * frac).clamp(0.0, 1.0)
            }
        }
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
    pub instruments: Vec<ScoreInstrument>,
    pub mixer: Mixer,
    /// Flat per-step events sorted by `(step_slot, offset, inst_idx)`.
    pub events: Vec<ScoreEvent>,
    /// `(start, end)` bounds into `events` for each step slot `0..timeline_steps`.
    pub step_ranges: Vec<(u32, u32)>,
    /// Per-step effective tempo in BPM aligned 1:1 with `step_ranges`; empty means constant `self.bpm`.
    pub step_bpm: Vec<f64>,
    /// Flat per-event parameter locks referenced by `ScoreEvent::{lock_start, lock_len}`.
    pub locks: Vec<ParamLock>,
    /// Active continuous/step instrument modulations (Value Rule: unmodulated params absent).
    pub mod_lanes: Vec<ModLane>,
    /// Sorted unique instrument IDs that emit at least one event in this window.
    pub required_instrument_ids: Vec<Id>,
    /// Provenance records linking emitted events back to source lanes, placements, and nodes.
    pub provenance: Vec<EventOrigin>,
}

impl ScoreWindow {
    pub fn bars(&self) -> usize {
        self.bars.max(1)
    }

    pub fn arrangement_steps(&self) -> usize {
        if self.step_ranges.is_empty() {
            self.bars() * self.time_signature.steps_per_bar()
        } else {
            self.step_ranges.len()
        }
    }

    pub fn step_seconds(&self) -> f64 {
        crate::dsp::step_seconds_at_bpm(self.bpm)
    }

    /// Effective tempo in BPM at `step_slot` (`self.step_bpm` when present, otherwise `self.bpm`).
    #[inline]
    pub fn bpm_at(&self, step_slot: usize) -> f64 {
        self.step_bpm.get(step_slot).copied().unwrap_or(self.bpm)
    }

    pub fn instrument_index(&self, id: Id) -> Option<usize> {
        self.instruments.iter().position(|inst| inst.id == id)
    }

    /// Map an absolute transport step to its slot in `step_ranges` (`0..timeline_steps`).
    #[inline]
    pub fn step_slot(&self, abs_step: u64) -> Option<usize> {
        let len = self.step_ranges.len();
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

    /// Zero-allocation slice of all events (including sub-step events) firing during `abs_step`.
    #[inline]
    pub fn step_events(&self, abs_step: u64) -> &[ScoreEvent] {
        let Some(slot) = self.step_slot(abs_step) else {
            return &[];
        };
        let Some(&(start, end)) = self.step_ranges.get(slot) else {
            return &[];
        };
        self.events.get(start as usize..end as usize).unwrap_or(&[])
    }

    /// First event emitted by instrument `inst_idx` at `abs_step`, if any.
    #[inline]
    pub fn event_for(&self, inst_idx: usize, abs_step: u64) -> Option<&ScoreEvent> {
        self.step_events(abs_step)
            .iter()
            .find(|ev| usize::from(ev.inst_idx) == inst_idx)
    }

    /// Zero-allocation slice of per-hit parameter locks for `event`.
    #[inline]
    pub fn event_locks(&self, event: &ScoreEvent) -> &[ParamLock] {
        let start = event.lock_start as usize;
        let Some(end) = start.checked_add(usize::from(event.lock_len)) else {
            return &[];
        };
        self.locks.get(start..end).unwrap_or(&[])
    }

    /// Find an effect device on any mixer channel or Master by its stable ID.
    pub fn find_device(&self, id: u64) -> Option<(ChannelRef, &EffectDevice)> {
        for ch in &self.mixer.channels {
            if let Some(dev) = ch.inserts.iter().find(|d| d.id == id) {
                return Some((ChannelRef::Channel(ch.id), dev));
            }
        }
        if let Some(dev) = self.mixer.master.inserts.iter().find(|d| d.id == id) {
            return Some((ChannelRef::Master, dev));
        }
        None
    }

    pub fn channel(&self, id: u64) -> Option<&Channel> {
        self.mixer.channels.iter().find(|c| c.id == id)
    }

    pub fn channel_name(&self, channel: ChannelRef) -> Option<&str> {
        match channel {
            ChannelRef::Master => Some("Master"),
            ChannelRef::Channel(id) => self.channel(id).map(|c| c.name.as_str()),
        }
    }

    pub fn read_mixer_param(&self, target: impl Into<CompiledMixerTarget>) -> Option<f32> {
        match target.into() {
            CompiledMixerTarget::Param(MixerParamTarget::Channel { channel, param }) => {
                let strip = match channel {
                    ChannelRef::Channel(id) => &self.channel(id)?.strip,
                    ChannelRef::Master => &self.mixer.master.strip,
                };
                Some(match param {
                    ChannelParam::Gain => param.normalize(strip.gain),
                    ChannelParam::Pan => param.normalize(strip.pan),
                })
            }
            CompiledMixerTarget::ChannelGainScale { channel } => {
                let exists = match channel {
                    ChannelRef::Channel(id) => self.channel(id).is_some(),
                    ChannelRef::Master => true,
                };
                exists.then_some(1.0)
            }
            CompiledMixerTarget::Param(MixerParamTarget::Send { channel, target }) => {
                let sends = match channel {
                    ChannelRef::Channel(id) => &self.channel(id)?.sends,
                    ChannelRef::Master => return None,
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
            .map_or(base, |lane| {
                crate::mixer::resolve_automation(lane, song_step, self.arrangement_steps() as u32)
            })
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
        ensure!(
            self.bpm.is_finite() && crate::material::TEMPO_BPM.contains(&self.bpm),
            "Tempo must be finite and between 20 and 300 BPM"
        );
        ensure!(
            (1..=MAX_BARS).contains(&self.bars),
            "Score bars must be 1..={MAX_BARS}"
        );
        ensure!(
            self.instruments.len() <= MAX_INSTRUMENTS,
            "At most {MAX_INSTRUMENTS} instruments are supported"
        );
        for inst in &self.instruments {
            ensure!(
                inst.id > 0,
                "Score instrument '{}' must have nonzero id",
                inst.name
            );
            inst.rack.validate()?;
            ensure!(
                inst.compiled_zones.len() == inst.rack.zones.len(),
                "Score instrument '{}' compiled zone graph count mismatch",
                inst.name
            );
            for (zone, graph) in inst.rack.zones.iter().zip(&inst.compiled_zones) {
                ensure!(
                    graph.zone_id == zone.id,
                    "Score instrument '{}' compiled zone ID {} does not match zone {}",
                    inst.name,
                    graph.zone_id,
                    zone.id
                );
                let op_count = graph.ops.len();
                ensure!(
                    op_count == zone.modules.len()
                        && graph.column_layout.len() == op_count
                        && usize::from(graph.out_slot) < op_count,
                    "Score instrument '{}' zone '{}' has invalid compiled op bounds",
                    inst.name,
                    zone.name
                );
                for op in &graph.ops {
                    ensure!(
                        usize::from(op.module_index) < zone.modules.len(),
                        "Score instrument '{}' zone '{}' op module_index out of bounds",
                        inst.name,
                        zone.name
                    );
                    let cable_end =
                        usize::from(op.in_cable_start).checked_add(usize::from(op.in_cable_len));
                    ensure!(
                        cable_end.is_some_and(|e| e <= graph.cables.len()),
                        "Score instrument '{}' zone '{}' op cable slice out of bounds",
                        inst.name,
                        zone.name
                    );
                }
                for cable in &graph.cables {
                    ensure!(
                        usize::from(cable.from_slot) < op_count
                            && usize::from(cable.to_slot) < op_count
                            && cable.amount.is_finite(),
                        "Score instrument '{}' zone '{}' compiled cable out of bounds",
                        inst.name,
                        zone.name
                    );
                }
                for &slot in graph
                    .lifetime_envs
                    .iter()
                    .chain(graph.env_gated_vcas.iter())
                    .chain(graph.post_gate_tail_slots.iter())
                    .chain(graph.sampler_slots.iter())
                {
                    ensure!(
                        usize::from(slot) < op_count,
                        "Score instrument '{}' zone '{}' compiled slot index out of bounds",
                        inst.name,
                        zone.name
                    );
                }
            }
        }
        self.time_signature.validate()?;
        ensure!(
            !self.step_ranges.is_empty() && self.step_ranges.len() <= MAX_BARS * MAX_STEPS_PER_BAR,
            "Score step_ranges length {} out of bounds",
            self.step_ranges.len()
        );
        for &(start, end) in &self.step_ranges {
            ensure!(
                start <= end && (end as usize) <= self.events.len(),
                "Score step_ranges entry ({start}, {end}) exceeds events length {}",
                self.events.len()
            );
        }
        ensure!(
            self.step_bpm.is_empty() || self.step_bpm.len() == self.step_ranges.len(),
            "Score step_bpm length must be empty or match step_ranges"
        );
        for &bpm in &self.step_bpm {
            ensure!(
                bpm.is_finite() && crate::material::TEMPO_BPM.contains(&bpm),
                "Per-step tempo must be finite and between 20 and 300 BPM"
            );
        }
        for ev in &self.events {
            ensure!(
                usize::from(ev.inst_idx) < self.instruments.len(),
                "Score event inst_idx {} out of bounds ({} instruments)",
                ev.inst_idx,
                self.instruments.len()
            );
            ensure!(
                ev.offset.is_finite() && (0.0..1.0).contains(&ev.offset),
                "Score event offset {} must be finite in [0.0, 1.0)",
                ev.offset
            );
            ensure!(ev.midi <= 127, "Score event midi {} out of bounds", ev.midi);
            ensure!(
                ev.velocity.is_finite() && (0.0..=1.0).contains(&ev.velocity),
                "Score event velocity {} out of bounds",
                ev.velocity
            );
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
                        && tone.velocity.is_finite()
                        && (0.0..=1.0).contains(&tone.velocity)
                        && tone.gate.is_finite()
                        && tone.gate > 0.0,
                    "Score event chord tone out of bounds"
                );
            }
            let lock_end = (ev.lock_start as usize).checked_add(usize::from(ev.lock_len));
            ensure!(
                lock_end.is_some_and(|e| e <= self.locks.len()),
                "Score event lock range ({}, +{}) exceeds locks length {}",
                ev.lock_start,
                ev.lock_len,
                self.locks.len()
            );
        }
        for lock in &self.locks {
            ensure!(
                lock.value.is_finite() && (0.0..=1.0).contains(&lock.value),
                "Score param lock value {} must be finite in [0.0, 1.0]",
                lock.value
            );
        }
        for lane in &self.mod_lanes {
            ensure!(
                usize::from(lane.inst_idx) < self.instruments.len(),
                "Score mod_lane inst_idx {} out of bounds ({} instruments)",
                lane.inst_idx,
                self.instruments.len()
            );
            ensure!(
                !lane.values.is_empty(),
                "Score mod_lane values must not be empty"
            );
            ensure!(
                lane.values
                    .iter()
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
                "Score mod_lane values must be finite in [0.0, 1.0]"
            );
        }
        self.mixer.validate(self.arrangement_steps() as u32)?;
        Ok(())
    }

    /// Fast sound-only patch update: updates BPM, instrument patches, and mixer state
    /// while reusing all evaluated events, locks, modulations, and provenance!
    pub fn with_sound_updates(
        &self,
        bpm: f64,
        instruments: Vec<ScoreInstrument>,
        mixer: Mixer,
    ) -> Self {
        let mut next = self.clone();
        next.bpm = bpm;
        next.instruments = instruments;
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
            instruments: Vec::new(),
            mixer: Mixer::default(),
            events: Vec::new(),
            step_ranges: vec![(0, 0); 16],
            step_bpm: Vec::new(),
            locks: Vec::new(),
            mod_lanes: Vec::new(),
            required_instrument_ids: Vec::new(),
            provenance: Vec::new(),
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

        score.mixer.master.strip.gain = f32::NAN;
        assert!(score.validate().is_err());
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
        bad_range.step_ranges[0] = (0, bad_range.events.len() as u32 + 5);
        assert!(bad_range.validate().is_err());

        // OOB inst_idx rejected.
        let mut bad_inst = score.clone();
        bad_inst.events[0].inst_idx = 250;
        assert!(bad_inst.validate().is_err());

        // OOB chord_len rejected.
        let mut bad_chord = score.clone();
        bad_chord.events[0].chord_len = (MAX_CHORD_TONES + 1) as u8;
        assert!(bad_chord.validate().is_err());

        // OOB lock range rejected.
        let mut bad_lock = score.clone();
        bad_lock.events[0].lock_start = u32::MAX;
        bad_lock.events[0].lock_len = 2;
        assert!(bad_lock.validate().is_err());

        // Empty / NaN ModLane rejected, and ModLane::evaluate(NaN) stays finite.
        let lane = ModLane {
            inst_idx: 0,
            target: InstrumentParam::Rack {
                param: crate::rack::RackParam::Cutoff,
            },
            mode: ValueMode::Ramp,
            values: vec![0.25, 0.75],
        };
        assert!(lane.evaluate(f64::NAN).is_finite());
        let mut bad_lane = score.clone();
        bad_lane.mod_lanes.push(ModLane {
            values: vec![f32::NAN],
            ..lane.clone()
        });
        assert!(bad_lane.validate().is_err());
    }
}
