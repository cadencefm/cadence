//! Takes: the score of a performance.
//!
//! A take stores the project and live flags it started from, each lane's
//! override at that moment, the initial timeline segment, and every change with
//! the transport step it landed on. Because every change lands on a step and
//! folds through the same [`PerformanceState`] transition as live playback, a
//! take replays exactly and renders offline deterministically.
mod review;
pub use review::{TakeBar, TakeReview};

use crate::live::{Change, Landed, PerformanceState};
use crate::material::{
    Edit, Id, Launchable, LiveFlags, LiveSegment, Override, Project, LIVE_RING_STEPS,
};
use cadence_sound::mixer::{OutParam, RackRef};
use crate::params::ParamRef;
use cadence_playback::score::ScoreWindow;
use cadence_playback::timeline::Segment;
use anyhow::{ensure, Context, Result};
use std::path::PathBuf;
use std::sync::Arc;

pub const TAKE_VERSION: u32 = 1;
pub const MAX_TAKE_BYTES: u64 = 32 * 1024 * 1024;
/// Upper bound on in-memory events when recording without a byte-bounded persistence sink.
const MAX_IN_MEMORY_TAKE_EVENTS: usize = 65_536;

#[derive(Clone, Debug)]
pub struct TakeHeader {
    pub take: u32,
    pub title: String,
    pub start_step: u64,
    pub active: Vec<Override>,
    pub project: Box<Project>,
    pub flags: LiveFlags,
    /// The timeline segment active when the take started, if any.
    pub segment: Option<Segment>,
    /// Embedded filter groove bank definitions active when this take was recorded, keeping
    /// replay and export 100% deterministic even if external groove banks change later.
    pub filter_grooves: Vec<cadence_sound::filter_patterns::FilterEnvPreset>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TakeChange {
    Launch {
        lane: Id,
        entry: Launchable,
    },
    Release {
        lane: Id,
    },
    ReleaseAll,
    /// Live lane/channel mute and solo flags.
    Flags {
        flags: LiveFlags,
    },
    /// A live value for any valid parameter address, or its release back to written/driven state.
    LiveValue {
        target: ParamRef,
        value: Option<f32>,
    },
    /// Song edits applied to the document as it stood.
    Edits {
        edits: Vec<Edit>,
    },
    /// The whole document, after undo, redo or a live edit.
    Replace {
        project: Box<Project>,
    },
    /// Arrangement timeline segment heard from this step.
    Segment {
        segment: Segment,
    },
}

#[derive(Clone, Debug)]
pub struct TakeEvent {
    pub at: u64,
    pub label: String,
    pub change: TakeChange,
}

#[derive(Clone, Debug)]
pub struct Take {
    pub header: TakeHeader,
    pub events: Vec<TakeEvent>,
    pub end_step: u64,
}

/// A failed write returns the complete in-memory performance for an explicit save.
/// Only an empty, zero-duration journal can fail during discard.
#[derive(Debug)]
pub enum TakeSealError {
    Discard(anyhow::Error),
    Write {
        source: anyhow::Error,
        take: Box<Take>,
    },
}

impl std::fmt::Display for TakeSealError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Discard(_) => f.write_str("Could not discard empty take"),
            Self::Write { .. } => f.write_str("Could not seal recorded take"),
        }
    }
}

impl std::error::Error for TakeSealError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Discard(error) | Self::Write { source: error, .. } => Some(error.as_ref()),
        }
    }
}

/// Persistence sink for [`TakeJournal`] streaming writes.
///
/// Edge codecs (such as `cadence-formats::take::DiskJournalSink`) stream JSONL
/// lines on a background thread while enforcing [`MAX_TAKE_BYTES`] synchronously.
/// Pure tests and in-memory hosts supply [`MemoryJournalSink`] with zero OS
/// threads, zero JSON, and zero disk I/O.
pub trait TakeJournalSink: Send {
    /// Record the take header; returns `false` if rejected by a sink budget cap.
    fn write_header(&mut self, header: &TakeHeader) -> bool;
    /// Record one take event; returns `false` if rejected by a sink budget cap.
    fn write_event(&mut self, event: &TakeEvent) -> bool;
    /// Record a periodic bar mark; returns `false` if rejected by a sink budget cap.
    fn write_mark(&mut self, step: u64) -> bool;
    /// True once the sink has hit its budget cap and stopped appending further records.
    fn is_capped(&self) -> bool {
        false
    }
    fn seal(self: Box<Self>, end_step: u64) -> Result<()>;
    fn discard(self: Box<Self>) -> Result<()>;
}

type SealTakeCallback = Box<dyn FnOnce(Take) -> Result<()> + Send>;

/// Pure in-memory [`TakeJournalSink`] that captures typed domain [`Take`] state
/// without serialization, OS threads, or filesystem I/O.
pub struct MemoryJournalSink {
    header: Option<TakeHeader>,
    events: Vec<TakeEvent>,
    max_events: usize,
    capped: bool,
    on_seal: Option<SealTakeCallback>,
}

impl Default for MemoryJournalSink {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryJournalSink {
    pub fn new() -> Self {
        Self {
            header: None,
            events: Vec::new(),
            max_events: MAX_IN_MEMORY_TAKE_EVENTS,
            capped: false,
            on_seal: None,
        }
    }

    pub fn with_on_seal<F>(on_seal: F) -> Self
    where
        F: FnOnce(Take) -> Result<()> + Send + 'static,
    {
        Self {
            header: None,
            events: Vec::new(),
            max_events: MAX_IN_MEMORY_TAKE_EVENTS,
            capped: false,
            on_seal: Some(Box::new(on_seal)),
        }
    }

    pub fn with_max_events(mut self, max_events: usize) -> Self {
        self.max_events = max_events;
        self
    }
}

impl TakeJournalSink for MemoryJournalSink {
    fn write_header(&mut self, header: &TakeHeader) -> bool {
        if self.capped {
            return false;
        }
        self.header = Some(header.clone());
        true
    }

    fn write_event(&mut self, event: &TakeEvent) -> bool {
        if self.capped || self.events.len() >= self.max_events {
            self.capped = true;
            return false;
        }
        self.events.push(event.clone());
        true
    }

    fn write_mark(&mut self, _step: u64) -> bool {
        !self.capped
    }

    fn is_capped(&self) -> bool {
        self.capped
    }

    fn seal(mut self: Box<Self>, end_step: u64) -> Result<()> {
        if let (Some(header), Some(cb)) = (self.header.take(), self.on_seal.take()) {
            cb(Take {
                header,
                events: self.events,
                end_step,
            })?;
        }
        Ok(())
    }

    fn discard(self: Box<Self>) -> Result<()> {
        Ok(())
    }
}

/// Always-running performance journal. Streams minimal typed deltas and
/// periodic bar marks through an optional [`TakeJournalSink`], and keeps an
/// instant in-memory view for the Take deck and Range Keep.
pub struct TakeJournal {
    pub path: Option<PathBuf>,
    header: TakeHeader,
    events: Vec<TakeEvent>,
    end_step: u64,
    last_mark_bar: u64,
    capped: bool,
    sink: Option<Box<dyn TakeJournalSink>>,
}

impl TakeJournal {
    #[allow(clippy::too_many_arguments)]
    pub fn open_with_sink(
        path: Option<PathBuf>,
        mut sink: Option<Box<dyn TakeJournalSink>>,
        project: &Project,
        flags: &LiveFlags,
        active: &[Override],
        start_step: u64,
        segment: Option<Segment>,
        filter_grooves: Vec<cadence_sound::filter_patterns::FilterEnvPreset>,
    ) -> Result<Self> {
        let header = TakeHeader {
            take: TAKE_VERSION,
            title: project.title.to_string(),
            start_step,
            active: active.to_vec(),
            project: Box::new(project.clone()),
            flags: flags.clone(),
            segment,
            filter_grooves,
        };
        if let Some(mut writer) = sink.take() {
            if !writer.write_header(&header) || writer.is_capped() {
                writer
                    .discard()
                    .context("Discarding rejected take header")?;
                anyhow::bail!("Take header exceeds journal capacity");
            }
            sink = Some(writer);
        }
        Ok(Self {
            path,
            header,
            events: Vec::new(),
            end_step: start_step,
            last_mark_bar: project.bar_map().bar_at_step(start_step).bar as u64,
            capped: false,
            sink,
        })
    }

    pub fn start_step(&self) -> u64 {
        self.header.start_step
    }

    pub fn end_step(&self) -> u64 {
        self.end_step
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// True once the journal or its underlying persistence sink has hit its budget cap
    /// and stopped appending further records so the sealed take stays readable.
    pub fn is_capped(&self) -> bool {
        self.capped || self.sink.as_deref().is_some_and(TakeJournalSink::is_capped)
    }

    pub fn header(&self) -> &TakeHeader {
        &self.header
    }

    pub fn events(&self) -> &[TakeEvent] {
        &self.events
    }

    /// Advance the journal clock and emit a periodic bar mark whenever crossing a bar.
    pub fn advance_to(&mut self, next_step: u64) {
        if next_step > self.end_step {
            self.end_step = next_step;
        }
        if self.is_capped() {
            self.capped = true;
            return;
        }
        let bar = self.header.project.bar_map().bar_at_step(self.end_step).bar as u64;
        if bar > self.last_mark_bar {
            self.last_mark_bar = bar;
            if let Some(sink) = self.sink.as_mut() {
                if !sink.write_mark(self.end_step) || sink.is_capped() {
                    self.capped = true;
                }
            }
        }
    }

    pub fn record(&mut self, landed: &[Landed]) {
        for landed in landed {
            let change = match &landed.change {
                Change::Launch { lane, entry } => TakeChange::Launch {
                    lane: *lane,
                    entry: *entry,
                },
                Change::Release { lane } => TakeChange::Release { lane: *lane },
                Change::ReleaseAll => TakeChange::ReleaseAll,
                Change::Flags { flags } => TakeChange::Flags {
                    flags: flags.clone(),
                },
                Change::LiveValue { target, value } => TakeChange::LiveValue {
                    target: *target,
                    value: *value,
                },
                Change::Timeline { segment } => TakeChange::Segment { segment: *segment },
                Change::Song {
                    edits: Some(edits), ..
                } => TakeChange::Edits {
                    edits: edits.to_vec(),
                },
                Change::Song { project, .. } => TakeChange::Replace {
                    project: Box::new((**project).clone()),
                },
            };
            self.push(landed.at, landed.label.clone(), change);
        }
    }

    /// A change heard immediately rather than on the timeline.
    pub fn record_song(
        &mut self,
        at: u64,
        edits: Option<Vec<Edit>>,
        project: &Project,
        label: &str,
    ) {
        let change = match edits {
            Some(edits) if edits.is_empty() => return,
            Some(edits) => TakeChange::Edits { edits },
            None => TakeChange::Replace {
                project: Box::new(project.clone()),
            },
        };
        self.push(at, label.to_string(), change);
    }

    pub fn record_flags(&mut self, at: u64, flags: LiveFlags, label: &str) {
        self.push(at, label.to_string(), TakeChange::Flags { flags });
    }

    fn push(&mut self, at: u64, label: String, change: TakeChange) {
        if self.is_capped() {
            self.capped = true;
            return;
        }
        let min_at = self
            .events
            .last()
            .map_or(self.header.start_step, |e| e.at)
            .max(self.header.start_step);
        let at = at.max(min_at);
        let event = TakeEvent { at, label, change };
        if let Some(sink) = self.sink.as_mut() {
            if !sink.write_event(&event) || sink.is_capped() {
                self.capped = true;
                return;
            }
        } else if self.events.len() >= MAX_IN_MEMORY_TAKE_EVENTS {
            self.capped = true;
            return;
        }
        if at > self.end_step {
            self.end_step = at;
        }
        self.events.push(event);
    }

    /// Instant in-memory snapshot of everything heard in this take so far.
    pub fn snapshot(&self, current_step: u64) -> Take {
        let end_step = self
            .end_step
            .max(current_step)
            .max(self.header.start_step + 1);
        Take {
            header: self.header.clone(),
            events: self.events.clone(),
            end_step,
        }
    }

    /// Ask the writer to discard its own recording and wait for cleanup.
    pub fn discard(self) -> Result<()> {
        match self.sink {
            Some(sink) => sink.discard(),
            None => Ok(()),
        }
    }

    /// Seal the journal through its sink and return the finished [`Take`], or
    /// discard it if zero steps elapsed and no changes occurred.
    pub fn seal(self, end_step: u64) -> Result<Option<Take>, TakeSealError> {
        let final_end = self.end_step.max(end_step);
        if final_end <= self.header.start_step && self.events.is_empty() {
            self.discard().map_err(TakeSealError::Discard)?;
            return Ok(None);
        }
        let take = Take {
            end_step: final_end.max(self.header.start_step + 1),
            header: self.header,
            events: self.events,
        };
        if let Some(sink) = self.sink {
            if let Err(source) = sink.seal(take.end_step) {
                return Err(TakeSealError::Write {
                    source,
                    take: Box::new(take),
                });
            }
        }
        Ok(Some(take))
    }
}

/// Compute minimal changed-object [`Edit`] deltas transforming `before` into `after`,
/// so undo/redo journal entries store compact edits instead of full-project snapshots.
pub fn diff_project_edits(before: &Project, after: &Project) -> Vec<Edit> {
    let mut edits = Vec::new();
    if before.title != after.title {
        edits.push(Edit::RenameProject {
            title: after.title.to_string(),
        });
    }
    if (before.bpm.as_f64() - after.bpm.as_f64()).abs() > f64::EPSILON {
        edits.push(Edit::SetTempo {
            bpm: after.bpm.as_f64(),
        });
    }
    if before.time_signature != after.time_signature {
        edits.push(Edit::SetTimeSignature {
            time_signature: after.time_signature,
        });
    }
    if before.root_midi != after.root_midi || before.scale != after.scale {
        edits.push(Edit::SetKey {
            root_midi: after.root_midi,
            scale: after.scale.clone(),
        });
    }
    if before.feel != after.feel {
        edits.push(Edit::SetFeel { amount: after.feel });
    }
    if before.bars != after.bars {
        edits.push(Edit::SetBars {
            bars: after.bars.get(),
        });
    }
    if before.end != after.end {
        edits.push(Edit::SetEndRule { end: after.end });
    }

    // Additions & modifications first (in reference order).
    // 1. Racks: create new Racks (with empty chain so moved effects settle cleanly),
    //    update existing Rack metadata/voice, and diff Out strip gain/pan via `Edit::SetParam`.
    for rack in &after.racks {
        match before.rack(rack.id) {
            None => {
                let mut created = rack.clone();
                created.chain.clear();
                created.modulators.clear();
                created.mod_links.clear();
                edits.push(Edit::CreateRack { rack: created });
            }
            Some(prev) => {
                let name = (prev.name != rack.name).then(|| rack.name.clone());
                let output =
                    (prev.out().output() != rack.out().output()).then_some(rack.out().output());
                let sends =
                    (prev.out().sends() != rack.out().sends()).then(|| rack.out().sends().to_vec());
                if name.is_some() || output.is_some() || sends.is_some() {
                    edits.push(Edit::UpdateRackMeta {
                        id: rack.id,
                        name,
                        output,
                        sends,
                    });
                }
                if prev.voice_patch() != rack.voice_patch() {
                    if let Some(voice) = rack.voice_patch() {
                        edits.push(Edit::UpdateRackVoice {
                            id: rack.id,
                            voice: voice.clone(),
                        });
                    }
                }
                if prev.out().gain() != rack.out().gain() {
                    edits.push(Edit::SetParam {
                        address: ParamRef::Out {
                            rack: RackRef::Rack(rack.id),
                            param: OutParam::Gain,
                        },
                        value: rack.out().gain(),
                    });
                }
                if prev.out().pan() != rack.out().pan() {
                    edits.push(Edit::SetParam {
                        address: ParamRef::Out {
                            rack: RackRef::Rack(rack.id),
                            param: OutParam::Pan,
                        },
                        value: rack.out().pan(),
                    });
                }
            }
        }
    }
    if before.master.out().gain() != after.master.out().gain() {
        edits.push(Edit::SetParam {
            address: ParamRef::Out {
                rack: RackRef::Master,
                param: OutParam::Gain,
            },
            value: after.master.out().gain(),
        });
    }
    if before.master.out().pan() != after.master.out().pan() {
        edits.push(Edit::SetParam {
            address: ParamRef::Out {
                rack: RackRef::Master,
                param: OutParam::Pan,
            },
            value: after.master.out().pan(),
        });
    }

    // 2. Effects across all Racks + Master: remove deleted devices, then add/move/update
    //    chains in exact target slot order.
    let mut sim_racks: std::collections::HashMap<RackRef, Vec<Id>> =
        std::collections::HashMap::new();
    for rack in &before.racks {
        let mut ids = Vec::with_capacity(rack.chain.len());
        for dev in &rack.chain {
            if after.device(dev.id).is_none() {
                edits.push(Edit::RemoveEffect { device: dev.id });
            } else {
                ids.push(dev.id);
            }
        }
        sim_racks.insert(RackRef::Rack(rack.id), ids);
    }
    let mut master_ids = Vec::with_capacity(before.master.chain.len());
    for dev in &before.master.chain {
        if after.device(dev.id).is_none() {
            edits.push(Edit::RemoveEffect { device: dev.id });
        } else {
            master_ids.push(dev.id);
        }
    }
    sim_racks.insert(RackRef::Master, master_ids);
    for rack in &after.racks {
        sim_racks.entry(RackRef::Rack(rack.id)).or_default();
    }

    let target_chains = after
        .racks
        .iter()
        .map(|r| (RackRef::Rack(r.id), r.chain.as_slice()))
        .chain(std::iter::once((
            RackRef::Master,
            after.master.chain.as_slice(),
        )));
    for (rack_ref, chain) in target_chains {
        for (slot, dev) in chain.iter().enumerate() {
            match before.device(dev.id) {
                None => {
                    let cur_len = sim_racks.get(&rack_ref).map_or(0, Vec::len);
                    let index = if slot == cur_len { None } else { Some(slot) };
                    edits.push(Edit::AddEffect {
                        rack: rack_ref,
                        device: dev.clone(),
                        index,
                    });
                    sim_racks.entry(rack_ref).or_default().insert(slot, dev.id);
                }
                Some((_, prev_dev)) => {
                    let already_in_place = sim_racks
                        .get(&rack_ref)
                        .and_then(|v| v.get(slot))
                        .is_some_and(|&id| id == dev.id);
                    if !already_in_place {
                        edits.push(Edit::MoveEffect {
                            device: dev.id,
                            target_rack: rack_ref,
                            target_slot: Some(slot),
                        });
                        for list in sim_racks.values_mut() {
                            list.retain(|&id| id != dev.id);
                        }
                        sim_racks.entry(rack_ref).or_default().insert(slot, dev.id);
                    }
                    let name = (prev_dev.name != dev.name).then(|| dev.name.clone());
                    let bypassed = (prev_dev.bypassed != dev.bypassed).then_some(dev.bypassed);
                    let kind = (prev_dev.kind != dev.kind).then_some(dev.kind);
                    if name.is_some() || bypassed.is_some() || kind.is_some() {
                        edits.push(Edit::UpdateEffect {
                            device: dev.id,
                            name,
                            bypassed,
                            kind,
                        });
                    }
                }
            }
        }
    }

    // 2b. Rack-level modulators and links across all Racks + Master.
    let after_racks = after
        .racks
        .iter()
        .map(|r| (RackRef::Rack(r.id), r))
        .chain(std::iter::once((RackRef::Master, &after.master)));
    for (rack_ref, after_rack) in after_racks {
        let prev_rack = before.rack_ref(rack_ref);
        if let Some(prev) = prev_rack {
            for prev_link in &prev.mod_links {
                let keep = after_rack.mod_link(prev_link.id()).is_some_and(|al| {
                    al.from_mod() == prev_link.from_mod() && al.target() == prev_link.target()
                });
                if !keep {
                    edits.push(Edit::RemoveRackModLink {
                        rack: rack_ref,
                        link: prev_link.id(),
                    });
                }
            }
            for prev_mod in &prev.modulators {
                let keep = after_rack
                    .modulator(prev_mod.id)
                    .is_some_and(|am| am.kind.tag() == prev_mod.kind.tag());
                if !keep {
                    edits.push(Edit::RemoveRackModulator {
                        rack: rack_ref,
                        modulator: prev_mod.id,
                    });
                }
            }
        }
        for m in &after_rack.modulators {
            let prev_mod = prev_rack
                .and_then(|pr| pr.modulator(m.id))
                .filter(|pm| pm.kind.tag() == m.kind.tag());
            match prev_mod {
                None => edits.push(Edit::AddRackModulator {
                    rack: rack_ref,
                    modulator: m.clone(),
                }),
                Some(pm) => {
                    let name = (pm.name != m.name).then(|| m.name.clone());
                    let bypassed = (pm.bypassed != m.bypassed).then_some(m.bypassed);
                    let trigger_lane =
                        (pm.trigger_lane != m.trigger_lane).then_some(m.trigger_lane);
                    if name.is_some() || bypassed.is_some() || trigger_lane.is_some() {
                        edits.push(Edit::UpdateRackModulator {
                            rack: rack_ref,
                            modulator: m.id,
                            name,
                            bypassed,
                            trigger_lane,
                        });
                    }
                    if pm.kind != m.kind {
                        for &param in m.kind.params() {
                            if let Some(val) = m.kind.read_native(param) {
                                if pm.kind.read_native(param) != Some(val) {
                                    edits.push(Edit::SetParam {
                                        address: ParamRef::RackMod {
                                            rack: rack_ref,
                                            modulator: m.id,
                                            param,
                                        },
                                        value: val,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        for link in &after_rack.mod_links {
            let prev_link = prev_rack
                .and_then(|pr| pr.mod_link(link.id()))
                .filter(|pl| pl.from_mod() == link.from_mod() && pl.target() == link.target());
            match prev_link {
                None => edits.push(Edit::AddRackModLink {
                    rack: rack_ref,
                    link: *link,
                }),
                Some(pl) if pl.amount() != link.amount() => {
                    edits.push(Edit::SetParam {
                        address: ParamRef::RackModLink {
                            rack: rack_ref,
                            link: link.id(),
                        },
                        value: link.amount(),
                    });
                }
                Some(_) => {}
            }
        }
    }
    for node in &after.nodes {
        if before.nodes.iter().find(|b| b.id == node.id) != Some(node) {
            edits.push(Edit::PutNode { node: node.clone() });
        }
    }
    if before.harmony != after.harmony {
        edits.push(Edit::SetHarmony {
            node: after.harmony,
        });
    }
    if before.timing != after.timing {
        edits.push(Edit::SetLiveTiming {
            timing: after.timing,
        });
    }
    for lane in &after.lanes {
        if before.lanes.iter().find(|b| b.id == lane.id) != Some(lane) {
            edits.push(Edit::PutLane { lane: lane.clone() });
        }
    }
    for sec in &after.sections {
        if before.sections.iter().find(|b| b.id == sec.id) != Some(sec) {
            edits.push(Edit::PutSection {
                section: sec.clone(),
            });
        }
    }
    for instance in &after.instances {
        if before.instances.iter().find(|b| b.id == instance.id) != Some(instance) {
            edits.push(Edit::PutInstance {
                instance: instance.clone(),
            });
        }
    }
    for m in &after.modulations {
        if before.modulations.iter().find(|b| b.id == m.id) != Some(m) {
            edits.push(Edit::PutModulation {
                modulation: m.clone(),
            });
        }
    }
    for d in &after.ducks {
        if before.ducks.iter().find(|b| b.id() == d.id()) != Some(d) {
            edits.push(Edit::PutDuck { duck: d.clone() });
        }
    }
    for mc in &after.macros {
        if before.macros.iter().find(|b| b.index == mc.index) != Some(mc) {
            edits.push(Edit::PutMacro {
                macro_control: mc.clone(),
            });
        }
    }

    // Removals second (in reverse dependency order: modulations before macros/targets).
    for d in &before.ducks {
        if !after.ducks.iter().any(|a| a.id() == d.id()) {
            edits.push(Edit::RemoveDuck { id: d.id() });
        }
    }
    for m in &before.modulations {
        if !after.modulations.iter().any(|a| a.id == m.id) {
            edits.push(Edit::RemoveModulation { id: m.id });
        }
    }
    for mc in &before.macros {
        if !after.macros.iter().any(|a| a.index == mc.index) {
            edits.push(Edit::RemoveMacro { index: mc.index });
        }
    }
    for instance in &before.instances {
        if !after.instances.iter().any(|a| a.id == instance.id) {
            edits.push(Edit::RemoveInstance { id: instance.id });
        }
    }
    for sec in &before.sections {
        if !after.sections.iter().any(|a| a.id == sec.id) {
            edits.push(Edit::RemoveSection { id: sec.id });
        }
    }
    for lane in &before.lanes {
        if !after.lanes.iter().any(|a| a.id == lane.id) {
            edits.push(Edit::RemoveLane { id: lane.id });
        }
    }
    let mut cur_lane_ids: Vec<Id> = before
        .lanes
        .iter()
        .filter(|l| after.lanes.iter().any(|a| a.id == l.id))
        .map(|l| l.id)
        .collect();
    for lane in &after.lanes {
        if !cur_lane_ids.contains(&lane.id) {
            cur_lane_ids.push(lane.id);
        }
    }
    for (target_index, lane) in after.lanes.iter().enumerate() {
        if cur_lane_ids.get(target_index) != Some(&lane.id) {
            if let Some(pos) = cur_lane_ids.iter().position(|&id| id == lane.id) {
                cur_lane_ids.remove(pos);
                cur_lane_ids.insert(target_index, lane.id);
                edits.push(Edit::ReorderLane {
                    lane: lane.id,
                    target_index,
                });
            }
        }
    }
    for node in &before.nodes {
        if !after.nodes.iter().any(|a| a.id == node.id) {
            edits.push(Edit::RemoveNode { id: node.id });
        }
    }
    for rack in &before.racks {
        if !after.racks.iter().any(|a| a.id == rack.id) {
            edits.push(Edit::RemoveRack { id: rack.id });
        }
    }
    edits
}

impl Take {
    pub fn steps(&self) -> u64 {
        self.end_step.saturating_sub(self.header.start_step)
    }

    /// Steps per bar in this take's header song meter.
    pub fn steps_per_bar(&self) -> u64 {
        self.header.project.time_signature.steps_per_bar() as u64
    }

    fn render_step_span_from_states(
        &self,
        states: &[(u64, PerformanceState)],
        tail_bars: u32,
    ) -> Result<(u64, u64)> {
        let final_spb = states
            .last()
            .map_or(self.header.project.time_signature, |(_, s)| {
                let query_abs = self.end_step.saturating_sub(1).max(self.header.start_step);
                let song_len = s.project.arrangement_steps().max(1) as u64;
                let seg = s
                    .timeline
                    .unwrap_or_else(|| Segment::new(0, 0, None, s.project.end));
                let song_step = seg
                    .song_step(query_abs, song_len)
                    .unwrap_or(query_abs % song_len);
                s.project.time_signature_at(song_step)
            })
            .steps_per_bar() as u64;
        let tail_steps = u64::from(tail_bars).saturating_mul(final_spb);
        let total = self
            .steps()
            .checked_add(tail_steps)
            .context("Take length overflowed")?;
        ensure!(total > 0, "Take has no steps to compile");
        Ok((self.header.start_step, total))
    }

    /// Authoritative offline render step span (`(start_step, total_steps)`) including
    /// `tail_bars` measured in the final folded segment's active time signature.
    pub fn render_step_span(&self, tail_bars: u32) -> Result<(u64, u64)> {
        let states = self.states()?;
        self.render_step_span_from_states(&states, tail_bars)
    }

    /// Number of selectable bars. Invalid or over-budget takes cannot be reviewed.
    pub fn bars(&self) -> u64 {
        self.review().map_or(0, |review| review.bars().len() as u64)
    }

    /// Replay the take through the same [`PerformanceState`] fold used live.
    pub fn states(&self) -> Result<Vec<(u64, PerformanceState)>> {
        validate_take_header_live_state(&self.header)?;
        let mut state = PerformanceState {
            project: Arc::new((*self.header.project).clone()),
            flags: self.header.flags.clone(),
            active: self.header.active.clone(),
            timeline: self.header.segment,
            live_values: Vec::new(),
        };
        let mut states = vec![(0, state.clone())];
        for event in &self.events {
            validate_take_event_payload(event)?;
            let change = match &event.change {
                TakeChange::Launch { lane, entry } => {
                    state
                        .project
                        .validate_launch(*lane, *entry)
                        .with_context(|| format!("Invalid take launch at step {}", event.at))?;
                    Change::Launch {
                        lane: *lane,
                        entry: *entry,
                    }
                }
                TakeChange::Release { lane } => Change::Release { lane: *lane },
                TakeChange::ReleaseAll => Change::ReleaseAll,
                TakeChange::Flags { flags } => Change::Flags {
                    flags: flags.clone(),
                },
                TakeChange::LiveValue { target, value } => Change::LiveValue {
                    target: *target,
                    value: *value,
                },
                TakeChange::Segment { segment } => Change::Timeline { segment: *segment },
                TakeChange::Edits { edits } => {
                    let mut next = (*state.project).clone();
                    next.apply_transaction_validated(edits)
                        .with_context(|| format!("Take edit at step {}", event.at))?;
                    Change::Song {
                        project: Arc::new(next),
                        edits: None,
                    }
                }
                TakeChange::Replace { project } => {
                    let next = (**project).clone();
                    next.validate()?;
                    Change::Song {
                        project: Arc::new(next),
                        edits: None,
                    }
                }
            };
            state.apply(event.at, &change);
            match states.last_mut() {
                Some(last) if last.0 == event.at => last.1 = state.clone(),
                _ => states.push((event.at, state.clone())),
            }
        }
        Ok(states)
    }

    /// The take's timeline with the engine scores to adopt at each step where
    /// instruments, the mixer, channel flags, tempo, key, or the ring window
    /// roll forward. Supports takes of arbitrary length.
    pub fn compile(&self, tail_bars: u32) -> Result<Vec<(u64, ScoreWindow)>> {
        self.compile_with_grooves(
            tail_bars,
            cadence_sound::filter_patterns::FilterGrooveCatalog::empty_compiled(),
        )
    }

    /// Compile this take with its embedded filter groove bank (falling back to `filter_grooves`
    /// only when the take header carries no embedded groove bank).
    pub fn compile_with_grooves(
        &self,
        tail_bars: u32,
        filter_grooves: Arc<[cadence_dsp::env::CompiledFilterPattern]>,
    ) -> Result<Vec<(u64, ScoreWindow)>> {
        let filter_grooves = if self.header.filter_grooves.is_empty() {
            filter_grooves
        } else {
            cadence_sound::filter_patterns::FilterGrooveCatalog::from_grooves(
                self.header.filter_grooves.clone(),
            )
            .context("Invalid embedded filter groove bank in take header")?
            .compiled_bank()
        };
        let states = self.states()?;
        let (start, total) = self.render_step_span_from_states(&states, tail_bars)?;
        let end = start
            .checked_add(total)
            .context("Take end step overflowed")?;
        let segments: Vec<LiveSegment<'_>> = states
            .iter()
            .map(|(from, state)| LiveSegment {
                from: *from,
                song: &state.project,
                flags: &state.flags,
                active: &state.active,
                timeline: state.timeline,
                audition: None,
                live_values: &state.live_values,
            })
            .collect();
        let mut scores = Vec::new();
        let mut win_start = start;
        while win_start < end {
            let remaining = end - win_start;
            let win_steps = remaining.min(LIVE_RING_STEPS);
            let win_end = win_start + win_steps;

            let start_idx = states
                .partition_point(|(from, _)| *from <= win_start)
                .saturating_sub(1);
            let mut statics = (&states[start_idx].1.project, &states[start_idx].1.flags);
            scores.push((
                win_start,
                statics.0.compile_live_steps_with_grooves(
                    statics.1,
                    win_start,
                    win_steps,
                    &segments,
                    None,
                    Arc::clone(&filter_grooves),
                )?,
            ));

            for (from, state) in &states[start_idx + 1..] {
                if *from >= win_end || *from >= end {
                    break;
                }
                if statics.0.timeline_compatible(&state.project)
                    && statics.1.mixer_compatible(&state.flags)
                {
                    continue;
                }
                statics = (&state.project, &state.flags);
                scores.push((
                    *from,
                    state.project.compile_live_steps_with_grooves(
                        &state.flags,
                        win_start,
                        win_steps,
                        &segments,
                        None,
                        Arc::clone(&filter_grooves),
                    )?,
                ));
            }

            win_start = win_end;
        }
        Ok(scores)
    }
}

pub fn validate_take_header_live_state(header: &TakeHeader) -> Result<()> {
    if !header.filter_grooves.is_empty() {
        cadence_sound::filter_patterns::FilterGrooveCatalog::from_grooves(header.filter_grooves.clone())
            .context("Invalid embedded filter grooves in take header")?;
    }
    if let Some(seg) = header.segment {
        seg.validate().context("Invalid take header segment")?;
    }
    let mut seen_lanes = std::collections::HashSet::with_capacity(header.active.len());
    for ov in &header.active {
        ensure!(
            seen_lanes.insert(ov.lane),
            "Duplicate lane {} in take header overrides",
            ov.lane
        );
        header
            .project
            .validate_launch(ov.lane, ov.entry)
            .context("Invalid take header override")?;
    }
    Ok(())
}

pub fn validate_take_event_payload(event: &TakeEvent) -> Result<()> {
    match &event.change {
        TakeChange::LiveValue { value: Some(v), .. } => {
            ensure!(
                v.is_finite() && (0.0..=1.0).contains(v),
                "Take live value {v} must be finite and within 0..=1"
            );
        }
        TakeChange::Segment { segment } => {
            segment.validate().context("Invalid take segment change")?;
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_music::time::EndRule;

    #[test]
    fn diff_project_edits_reconstructs_modified_project() {
        let base = Project::demo();
        let mut modified = base.clone();
        modified.title = crate::domain::SongName::parse("Edited Demo").unwrap();
        modified.bpm = cadence_music::tempo::Bpm::new(142.5).unwrap();
        modified.end = EndRule::Continue;
        modified.nodes[0].name = Some("Motif Prime".into());
        modified.lanes[0].placements.pop();
        let edits = diff_project_edits(&base, &modified);
        assert!(!edits.is_empty());

        let mut rebuilt = base.clone();
        rebuilt
            .apply_transaction_with_flags(&edits, &LiveFlags::default())
            .unwrap();
        assert_eq!(rebuilt.title, modified.title);
        assert_eq!(rebuilt.bpm, modified.bpm);
        assert_eq!(rebuilt.end, modified.end);
        assert_eq!(rebuilt.nodes[0].name.as_deref(), Some("Motif Prime"));
        assert_eq!(
            rebuilt.lanes[0].placements.len(),
            modified.lanes[0].placements.len()
        );
    }

    #[test]
    fn diff_project_edits_emits_typed_rack_creation_meta_and_voice_edits() {
        use cadence_sound::mixer::Rack;
        use cadence_sound::rack::{ModuleParam, RackPatch};

        let base = Project::demo();
        let mut modified = base.clone();
        // 1. Metadata-only change (name + output) on existing Voice Rack 0.
        let rack0_id = modified.racks[0].id;
        modified.racks[0].name = "Lead Prime".into();
        modified.racks[0].set_output(RackRef::Master).unwrap();
        // 2. Voice-patch-only change on existing Voice Rack 1.
        let rack1_id = modified.racks[1].id;
        let filter_target = cadence_sound::control::InstrumentParam::Module {
            zone: 1,
            module: 3,
            param: ModuleParam::Cutoff,
        };
        modified.racks[1]
            .voice_patch_mut()
            .unwrap()
            .write_param_native(filter_target, 1_800.0)
            .unwrap();
        // 3. Brand-new Sampler Voice Rack.
        let new_id = modified.max_id() + 1;
        modified
            .racks
            .push(Rack::voice(new_id, "OneShot", RackPatch::default_sampler()));

        let edits = diff_project_edits(&base, &modified);
        assert!(edits.iter().any(|e| matches!(
            e,
            Edit::UpdateRackMeta {
                id,
                name: Some(name),
                output: Some(RackRef::Master),
                ..
            } if *id == rack0_id && name == "Lead Prime"
        )));
        assert!(edits.iter().any(|e| matches!(
            e,
            Edit::UpdateRackVoice { id, voice }
                if *id == rack1_id
                    && (voice.read_param_native(filter_target).unwrap() - 1_800.0).abs() < 1e-4
        )));
        assert!(edits.iter().any(|e| matches!(
            e,
            Edit::CreateRack { rack } if rack.id == new_id
        )));

        let mut rebuilt = base.clone();
        rebuilt.apply_transaction_validated(&edits).unwrap();
        assert_eq!(rebuilt.racks, modified.racks);
    }

    #[test]
    fn journal_clamps_monotonic_timestamps_and_take_compile_skips_removed_instruments() {
        use crate::material::Modulation;
        use crate::params::VoiceSlotParam;
        let base = Project::demo();
        let flags = LiveFlags::default();
        let seg = Segment::new(0, 0, None, EndRule::Loop);

        // Out-of-order late-snapped timestamp after a later event must be clamped monotonically.
        let mut journal =
            TakeJournal::open_with_sink(None, None, &base, &flags, &[], 0, Some(seg), Vec::new())
                .unwrap();
        journal.record_flags(20, flags.clone(), "immediate");
        journal.record_flags(16, flags.clone(), "late-snapped");
        assert_eq!(journal.events()[0].at, 20);
        assert_eq!(journal.events()[1].at, 20);

        // Record a live Launchable override and a Score ParamRef LiveValue to verify
        // PerformanceState replay.
        let score_addr = ParamRef::Lane {
            lane: base.lanes[0].id,
            slot: VoiceSlotParam::Dynamics,
        };
        journal.record(&[
            Landed {
                at: 32,
                change: Change::Launch {
                    lane: base.lanes[0].id,
                    entry: base.lanes[0].launch[0],
                },
                label: "launch motif".into(),
            },
            Landed {
                at: 48,
                change: Change::LiveValue {
                    target: score_addr,
                    value: Some(0.65),
                },
                label: "live dynamics".into(),
            },
        ]);

        // Remove Voice Rack 3 (Kick) mid-take via diff_project_edits and verify Take::compile()
        // gracefully skips arrangement steps referencing removed racks across segments.
        let mut trimmed = base.clone();
        trimmed.ducks.clear();
        trimmed.lanes.retain(|l| l.id != 3);
        trimmed.racks.retain(|r| r.id != 3);
        let edits = diff_project_edits(&base, &trimmed);
        journal.record_song(80, Some(edits), &trimmed, "remove kick");
        let take = journal.seal(128).unwrap().unwrap();
        assert_eq!(take.events.len(), 5);
        let replayed = take.states().unwrap();
        assert!(replayed
            .iter()
            .any(|(at, st)| *at == 48 && st.live_values.contains(&(score_addr, 0.65))));
        let compiled = take.compile(0).unwrap();
        assert!(compiled.len() >= 2);

        // diff_project_edits removing both a Macro and its Modulation applies cleanly.
        let mut with_macro = base.clone();
        let mac = crate::macros::MacroControl::new(0, "M1");
        with_macro.macros.push(mac);
        let node_id = with_macro.nodes[6].id;
        with_macro.modulations.push(Modulation {
            id: with_macro.max_id() + 1,
            name: "Auto M1".into(),
            target: ParamRef::Macro { index: 0 },
            node: node_id,
        });
        let remove_edits = diff_project_edits(&with_macro, &base);
        let mut rebuilt = with_macro.clone();
        rebuilt.apply_transaction_validated(&remove_edits).unwrap();
        assert!(rebuilt.macros.is_empty());
        assert_eq!(rebuilt.modulations.len(), base.modulations.len());
    }

    #[test]
    fn memory_journal_sink_streams_and_seals_without_disk_or_threads() {
        use std::sync::{Arc, Mutex};

        let project = Project::demo();
        let flags = LiveFlags::default();
        let captured: Arc<Mutex<Option<Take>>> = Arc::new(Mutex::new(None));
        let sink_slot = Arc::clone(&captured);
        let sink = Box::new(MemoryJournalSink::with_on_seal(move |take| {
            *sink_slot.lock().unwrap() = Some(take);
            Ok(())
        }));

        let mut journal = TakeJournal::open_with_sink(
            Some(PathBuf::from("/virtual/take-1.take.jsonl")),
            Some(sink),
            &project,
            &flags,
            &[],
            0,
            None,
            Vec::new(),
        )
        .unwrap();
        journal.advance_to(16);
        journal.record_flags(16, flags.clone(), "flags");
        let sealed = journal.seal(32).unwrap().unwrap();
        assert_eq!(sealed.end_step, 32);

        let delivered = captured
            .lock()
            .unwrap()
            .clone()
            .expect("seal callback invoked");
        assert_eq!(delivered.end_step, 32);
        assert_eq!(delivered.events.len(), 1);

        // Discarded empty take never fires on_seal.
        let discard_called = Arc::new(Mutex::new(false));
        let flag = Arc::clone(&discard_called);
        let empty = TakeJournal::open_with_sink(
            Some(PathBuf::from("/virtual/empty.take.jsonl")),
            Some(Box::new(MemoryJournalSink::with_on_seal(move |_| {
                *flag.lock().unwrap() = true;
                Ok(())
            }))),
            &project,
            &flags,
            &[],
            0,
            None,
            Vec::new(),
        )
        .unwrap();
        assert!(empty.seal(0).unwrap().is_none());
        assert!(!*discard_called.lock().unwrap());
    }

    #[test]
    fn take_steps_uses_saturating_subtraction_without_underflow() {
        let project = Project::demo();
        let take = Take {
            header: TakeHeader {
                take: TAKE_VERSION,
                title: project.title.to_string(),
                start_step: 64,
                active: Vec::new(),
                project: Box::new(project),
                flags: LiveFlags::default(),
                segment: None,
                filter_grooves: Vec::new(),
            },
            events: Vec::new(),
            end_step: 16,
        };
        assert_eq!(take.steps(), 0);
    }

    #[test]
    fn take_compile_with_grooves_uses_explicit_bank() {
        let project = Project::demo();
        let groove = cadence_sound::filter_patterns::FilterEnvPreset {
            id: 5,
            name: "05 Custom".into(),
            category: "Test".into(),
            resolution: 16,
            length: 4,
            smooth_attack: false,
            steps: vec![127, 0, 96, 0],
        };
        let cat = cadence_sound::filter_patterns::FilterGrooveCatalog::from_grooves(vec![groove.clone()])
            .unwrap();
        let take = Take {
            header: TakeHeader {
                take: TAKE_VERSION,
                title: project.title.to_string(),
                start_step: 0,
                active: Vec::new(),
                project: Box::new(project),
                flags: LiveFlags::default(),
                segment: None,
                filter_grooves: Vec::new(),
            },
            events: Vec::new(),
            end_step: 16,
        };
        let segments = take.compile_with_grooves(0, cat.compiled_bank()).unwrap();
        assert_eq!(
            segments[0].1.mixer.filter_grooves.get(5),
            Some(&groove.compile())
        );
    }
}
