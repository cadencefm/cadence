//! Flat executable score (`ScoreWindow`) shared by real-time playback,
//! offline WAV rendering, asset readiness, and arrangement projection.

use crate::mixer::{Channel, ChannelParam, ChannelRef, EffectDevice, Mixer, MixerParamTarget};
use crate::music::{EndRule, TimeSignature, MAX_CHORD_TONES, MAX_STEPS_PER_BAR};
pub use crate::rack::InstrumentParam;
use crate::rack::{compile_zone_graph, CompiledZoneGraph, RackPatch};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

pub const MAX_INSTRUMENTS: usize = 32;
pub const MAX_BARS: usize = crate::graph::MAX_BARS as usize;
pub const TEMPO_BPM: RangeInclusive<f64> = 20.0..=300.0;

crate::define_choice_enum! {
    /// Step-grid interpolation law for compiled [`ModLane`]s and [`crate::mixer::MixerAutomation`]s.
    #[derive(Default)]
    pub enum ValueMode {
        #[default]
        Hold => ("hold", "Hold", ["step"]),
        Ramp => ("ramp", "Ramp", ["linear", "smooth"]),
    }
}

/// Sentinel `ScoreEvent::inst_idx` for pure sidechain-ducking trigger events (`Events -> SidechainTrig`)
/// that pulse `MixerEngine` duck envelopes via `lane_id` without spawning an audio voice.
pub const SIDECHAIN_ONLY_INST: u8 = u8::MAX;

const LOCK_COUNT_MASK: u16 = 0x003F;
const PORT_MASK_SHIFT: u16 = 6;
const PORT_MASK_BITS: u16 = 0b11;
const SLIDE_BIT: u16 = 1 << 8;
const CONTINUOUS_GATE_BIT: u16 = 1 << 9;
const POLY_CAP_SHIFT: u16 = 10;
const POLY_CAP_MASK: u16 = 0x003F;

/// Zero-allocation cross-port dispatch mask on [`ScoreEvent`] controlling whether an event
/// updates voice pitch (`PitchCv`), fires onset envelopes/exciters (`TrigIn`), chokes an
/// active voice (`Choke`), or updates both pitch and trigger (`Events` / default).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PortMask {
    /// Standard note hit: updates voice pitch AND triggers onset envelopes/gates.
    #[default]
    PitchAndTrig,
    /// Updates monophonic/continuous module pitch (`PitchCv`) without retriggering envelopes or exciters.
    PitchOnly,
    /// Fires trigger/gate (`TrigIn`) at the current latched monophonic pitch without overwriting pitch.
    TrigOnly,
    /// Explicit cross-node choke trigger (`InPort::Choke`): chokes matching active voices without spawning.
    ChokeOnly,
}

impl PortMask {
    /// Deterministic intra-step ordering rank so simultaneous `PitchOnly` events update pitch
    /// and `ChokeOnly` events silence prior tails immediately before co-timed triggers strike.
    #[inline]
    pub const fn order_rank(self) -> u8 {
        match self {
            Self::PitchOnly => 0,
            Self::ChokeOnly => 1,
            Self::PitchAndTrig => 2,
            Self::TrigOnly => 3,
        }
    }

    #[inline]
    const fn to_bits(self) -> u16 {
        match self {
            Self::PitchAndTrig => 0,
            Self::PitchOnly => 1,
            Self::TrigOnly => 2,
            Self::ChokeOnly => 3,
        }
    }

    #[inline]
    const fn from_bits(bits: u16) -> Self {
        match bits & PORT_MASK_BITS {
            1 => Self::PitchOnly,
            2 => Self::TrigOnly,
            3 => Self::ChokeOnly,
            _ => Self::PitchAndTrig,
        }
    }
}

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
    pub id: u64,
    pub name: String,
    pub rack: RackPatch,
    /// Pre-compiled flat topological DAGs aligned 1:1 with `rack.zones`.
    pub compiled_zones: Vec<CompiledZoneGraph>,
    pub channel: u64,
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
    pub lane_id: Option<u64>,
    /// Fractional position inside the 16th-note step (`0.0 <= offset < 1.0`).
    pub offset: f32,
    pub midi: u8,
    pub velocity: f32,
    pub gate: f32,
    pub chord: [ResolvedChordTone; MAX_CHORD_TONES],
    pub chord_len: u8,
    /// Optional explicit target zone ID (`0` = match all zones by MIDI/velocity bounds;
    /// nonzero = route directly to that `RackZone.id`, enabling packed `Split` pads,
    /// `root_override`/`transpose`, and targeted `InPort::Choke` with zero allocation).
    pub target_zone_id: u16,
    pub lock_start: u32,
    pub lock_len: u16,
}

impl ScoreEvent {
    /// Return a copy of this event targeting a specific `RackZone.id` (`0` = broadcast match).
    #[inline]
    pub const fn with_target_zone(mut self, zone_id: u16) -> Self {
        self.target_zone_id = zone_id;
        self
    }
    #[inline]
    pub fn chord_tones(&self) -> &[ResolvedChordTone] {
        &self.chord[..usize::from(self.chord_len).min(MAX_CHORD_TONES)]
    }

    /// Number of per-hit [`ParamLock`]s attached to this event (`0..=63`).
    #[inline]
    pub const fn lock_count(&self) -> usize {
        (self.lock_len & LOCK_COUNT_MASK) as usize
    }

    /// Cross-port dispatch mode (`PitchAndTrig` by default).
    #[inline]
    pub const fn port_mask(&self) -> PortMask {
        PortMask::from_bits(self.lock_len >> PORT_MASK_SHIFT)
    }

    /// Return a copy of this event with `mask` encoded into its zero-allocation metadata header.
    #[inline]
    pub const fn with_port_mask(mut self, mask: PortMask) -> Self {
        self.lock_len = (self.lock_len & !(PORT_MASK_BITS << PORT_MASK_SHIFT))
            | (mask.to_bits() << PORT_MASK_SHIFT);
        self
    }

    /// Whether legato/portamento slide is requested on this note hit.
    #[inline]
    pub const fn slide(&self) -> bool {
        (self.lock_len & SLIDE_BIT) != 0
    }

    #[inline]
    pub const fn with_slide(mut self, slide: bool) -> Self {
        if slide {
            self.lock_len |= SLIDE_BIT;
        } else {
            self.lock_len &= !SLIDE_BIT;
        }
        self
    }

    /// Whether this event opens an indefinite continuous drone sustain (`gate_frames = None`).
    #[inline]
    pub const fn continuous_gate(&self) -> bool {
        (self.lock_len & CONTINUOUS_GATE_BIT) != 0
    }

    #[inline]
    pub const fn with_continuous_gate(mut self, continuous: bool) -> Self {
        if continuous {
            self.lock_len |= CONTINUOUS_GATE_BIT;
        } else {
            self.lock_len &= !CONTINUOUS_GATE_BIT;
        }
        self
    }

    /// Optional per-group polyphony cap (`1..=32`, or `None` when uncapped).
    #[inline]
    pub const fn poly_voice_cap(&self) -> Option<u8> {
        let cap = ((self.lock_len >> POLY_CAP_SHIFT) & POLY_CAP_MASK) as u8;
        if cap == 0 {
            None
        } else {
            Some(cap)
        }
    }

    #[inline]
    pub const fn with_poly_voice_cap(mut self, cap: Option<u8>) -> Self {
        let bits = match cap {
            Some(c) if c <= 63 => c as u16,
            Some(_) => 63,
            None => 0,
        };
        self.lock_len =
            (self.lock_len & !(POLY_CAP_MASK << POLY_CAP_SHIFT)) | (bits << POLY_CAP_SHIFT);
        self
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
        let wrapped = pos.rem_euclid(len as f64);
        let cur = (wrapped.floor() as usize) % len;
        match self.mode {
            ValueMode::Hold => self.values[cur].clamp(0.0, 1.0),
            ValueMode::Ramp => {
                if len == 1 {
                    return self.values[0].clamp(0.0, 1.0);
                }
                let next = (cur + 1) % len;
                let frac = (wrapped - wrapped.floor()) as f32;
                let a = self.values[cur];
                let b = self.values[next];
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
    pub required_instrument_ids: Vec<u64>,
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
        60.0 / (self.bpm.max(1.0) * 4.0)
    }

    /// Effective tempo in BPM at `step_slot` (`self.step_bpm` when present, otherwise `self.bpm`).
    #[inline]
    pub fn bpm_at(&self, step_slot: usize) -> f64 {
        self.step_bpm.get(step_slot).copied().unwrap_or(self.bpm)
    }

    pub fn instrument_index(&self, id: u64) -> Option<usize> {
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
            if self.end_rule == EndRule::Continue && abs_step >= len as u64 {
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
        let (start, end) = self.step_ranges[slot];
        &self.events[start as usize..end as usize]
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
        let end = (start + event.lock_count()).min(self.locks.len());
        &self.locks[start.min(end)..end]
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

    pub fn read_mixer_param(&self, target: MixerParamTarget) -> Option<f32> {
        match target {
            MixerParamTarget::Channel { channel, param } => {
                let strip = match channel {
                    ChannelRef::Channel(id) => &self.channel(id)?.strip,
                    ChannelRef::Master => &self.mixer.master.strip,
                };
                Some(match param {
                    ChannelParam::Gain => param.normalize(strip.gain),
                    ChannelParam::Pan => param.normalize(strip.pan),
                })
            }
            MixerParamTarget::ChannelGainScale { channel } => {
                let exists = match channel {
                    ChannelRef::Channel(id) => self.channel(id).is_some(),
                    ChannelRef::Master => true,
                };
                exists.then_some(1.0)
            }
            MixerParamTarget::Send { channel, target } => {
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
            MixerParamTarget::Device { device_id, param } => {
                self.find_device(device_id)?.1.read_normalized(param)
            }
        }
    }

    /// Resolve a mixer parameter at `song_step`, applying mixer automation if present.
    pub fn resolve_mixer_param(&self, target: MixerParamTarget, song_step: f64) -> f32 {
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
    pub fn has_mixer_automation(&self, target: MixerParamTarget) -> bool {
        self.mixer
            .automations
            .iter()
            .any(|lane| lane.target == target)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.bpm.is_finite() && TEMPO_BPM.contains(&self.bpm),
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
                inst.compiled_zones.len() == inst.rack.zones.len(),
                "Score instrument '{}' compiled zone graph count mismatch",
                inst.name
            );
        }
        self.time_signature.validate()?;
        ensure!(
            !self.step_ranges.is_empty() && self.step_ranges.len() <= MAX_BARS * MAX_STEPS_PER_BAR,
            "Score step_ranges length {} out of bounds",
            self.step_ranges.len()
        );
        ensure!(
            self.step_bpm.is_empty() || self.step_bpm.len() == self.step_ranges.len(),
            "Score step_bpm length must be empty or match step_ranges"
        );
        for &bpm in &self.step_bpm {
            ensure!(
                bpm.is_finite() && TEMPO_BPM.contains(&bpm),
                "Per-step tempo must be finite and between 20 and 300 BPM"
            );
        }
        self.mixer.validate(self.arrangement_steps() as u32)?;
        Ok(())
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
}
