//! Crash-safe `.take.jsonl` performance journal (`TakeHeader`, `TakeEvent`, `TakeChange`,
//! `TakeJournalSink`, `TakeJournal`, `Take`) backed by [`crate::graph::Project`].
//!
//! Records live parameter rides, section cues, vamp toggles, node mute/solo toggles,
//! live-recorded notes, and structural graph snapshots on an off-thread JSONL writer
//! (`cadence-take-journal`) with strict byte-cap and crash-recovery semantics.

use crate::graph::{
    NodeBody, NodeId, NoteSpan, ParamTarget, Project, MAX_RATCHET, MAX_STEPS_PER_PATTERN,
};
use crate::music::{MAX_GATE_STEPS, MIN_GATE_STEPS};
use crate::store;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

pub const TAKE_VERSION: u32 = 1;
pub const MAX_TAKE_BYTES: u64 = 32 * 1024 * 1024;
/// Reserved tail budget so `{"end":<u64>}\n` always fits within [`MAX_TAKE_BYTES`].
const TAKE_END_RESERVE_BYTES: u64 = 64;
/// Bounded command queue depth between host and background disk writer thread.
const JOURNAL_CHANNEL_CAPACITY: usize = 256;

/// Line-1 header of a `.take.jsonl` performance journal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeHeader {
    pub take: u32,
    pub title: String,
    pub start_step: u64,
    pub project: Box<Project>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_section: Option<NodeId>,
    #[serde(default)]
    pub vamp: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub live_values: BTreeMap<ParamTarget, f32>,
}

impl TakeHeader {
    pub fn new(project: &Project, start_step: u64) -> Self {
        Self {
            take: TAKE_VERSION,
            title: project.meta.title.clone(),
            start_step,
            project: Box::new(project.clone()),
            active_section: Some(project.start_section),
            vamp: false,
            live_values: BTreeMap::new(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.take == TAKE_VERSION,
            "Unsupported take version {} (expected {})",
            self.take,
            TAKE_VERSION
        );
        self.project.validate()?;
        if let Some(sec) = self.active_section {
            ensure!(
                matches!(
                    self.project.graph.node(sec).map(|n| &n.body),
                    Some(NodeBody::Section(_))
                ),
                "TakeHeader active_section {sec} is not an existing Section node"
            );
        }
        for (&target, &val) in &self.live_values {
            ensure!(
                val.is_finite() && (0.0..=1.0).contains(&val),
                "TakeHeader live_value {val} for {target:?} must be within 0.0..=1.0"
            );
            ensure!(
                param_target_exists(&self.project, target),
                "TakeHeader live_value references missing target {target:?}"
            );
        }
        Ok(())
    }
}

/// Typed live performance mutation recorded in a [`TakeEvent`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum TakeChange {
    /// Lightweight authored parameter mutation (`SetParam` / `ResetParam`) without full project dump.
    Param { target: ParamTarget, norm: f32 },
    /// Set or release (`None`) a normalized live parameter override on a node or smart wire.
    LiveValue {
        target: ParamTarget,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f32>,
    },
    /// Quantized section cue request (`None` clears pending cue).
    CueSection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section: Option<NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pass: Option<u8>,
    },
    /// Toggle or set Vamp section-loop hold.
    SetVamp { vamp: bool },
    /// Set mute/bypass state on a graph node.
    NodeMute { node: NodeId, muted: bool },
    /// Set solo state on a graph node.
    NodeSolo { node: NodeId, solo: bool },
    /// Live note captured during armed playback into a `NodeBody::Notes` pattern.
    RecordedNote { node: NodeId, span: NoteSpan },
    /// Full validated graph document snapshot after a live structural edit, undo, or redo.
    ReplaceProject { project: Box<Project> },
}

impl TakeChange {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Param { norm, .. } => {
                ensure!(
                    norm.is_finite() && (0.0..=1.0).contains(norm),
                    "TakeChange Param {norm} must be finite within 0.0..=1.0"
                );
            }
            Self::LiveValue {
                value: Some(val), ..
            } => {
                ensure!(
                    val.is_finite() && (0.0..=1.0).contains(val),
                    "TakeChange LiveValue {val} must be finite within 0.0..=1.0"
                );
            }
            Self::LiveValue { value: None, .. }
            | Self::CueSection { .. }
            | Self::SetVamp { .. }
            | Self::NodeMute { .. }
            | Self::NodeSolo { .. } => {}
            Self::RecordedNote { span, .. } => {
                span.pitch.validate()?;
                ensure!(
                    span.step < MAX_STEPS_PER_PATTERN
                        && (-45..=45).contains(&span.micro)
                        && span.gate.is_finite()
                        && (MIN_GATE_STEPS..=MAX_GATE_STEPS).contains(&span.gate)
                        && span.velocity.is_finite()
                        && (0.0..=1.0).contains(&span.velocity)
                        && span.probability.is_finite()
                        && (0.0..=1.0).contains(&span.probability)
                        && (1..=MAX_RATCHET).contains(&span.ratchet)
                        && span.locks.len() <= 32
                        && span
                            .locks
                            .iter()
                            .all(|&(_, x)| x.is_finite() && (0.0..=1.0).contains(&x)),
                    "RecordedNote span at step {} out of bounds",
                    span.step
                );
            }
            Self::ReplaceProject { project } => project.validate()?,
        }
        Ok(())
    }
}

/// Timestamped performance event inside a `.take.jsonl` stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeEvent {
    pub at: u64,
    pub label: String,
    pub change: TakeChange,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TakeMark {
    mark: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TakeEnd {
    end: u64,
}

/// Replayed performance state folded deterministically across [`Take::replay_states`].
#[derive(Clone, Debug, PartialEq)]
pub struct TakeState {
    pub project: Arc<Project>,
    pub active_section: Option<NodeId>,
    pub cued_section: Option<NodeId>,
    pub cued_pass: Option<u8>,
    pub vamp: bool,
    pub live_values: BTreeMap<ParamTarget, f32>,
}

impl TakeState {
    pub fn from_header(header: &TakeHeader) -> Self {
        Self {
            project: Arc::new((*header.project).clone()),
            active_section: header.active_section,
            cued_section: None,
            cued_pass: None,
            vamp: header.vamp,
            live_values: header.live_values.clone(),
        }
    }

    pub fn apply(&mut self, change: &TakeChange) -> Result<()> {
        change.validate()?;
        match change {
            TakeChange::Param { target, norm } => {
                ensure!(
                    param_target_exists(&self.project, *target),
                    "Take Param references missing target {target:?}"
                );
                let proj = Arc::make_mut(&mut self.project);
                let clamped = norm.clamp(0.0, 1.0);
                let ok = match *target {
                    ParamTarget::Node { node, param } => proj
                        .graph
                        .node_mut(node)
                        .is_some_and(|n| n.body.write_param_norm(param, clamped)),
                    ParamTarget::Wire { wire, param } => proj
                        .graph
                        .wire_mut(wire)
                        .is_some_and(|w| w.write_param_norm(param, clamped)),
                };
                ensure!(ok, "Take Param failed to write target {target:?}");
            }
            TakeChange::LiveValue { target, value } => {
                ensure!(
                    param_target_exists(&self.project, *target),
                    "Take LiveValue references missing target {target:?}"
                );
                match value {
                    Some(v) => {
                        self.live_values.insert(*target, v.clamp(0.0, 1.0));
                    }
                    None => {
                        self.live_values.remove(target);
                    }
                }
            }
            TakeChange::CueSection { section, pass } => {
                if let Some(sec) = *section {
                    ensure!(
                        matches!(
                            self.project.graph.node(sec).map(|n| &n.body),
                            Some(NodeBody::Section(_))
                        ),
                        "Take CueSection references missing Section {sec}"
                    );
                }
                self.cued_section = *section;
                self.cued_pass = if section.is_some() { *pass } else { None };
                if section.is_some() {
                    self.active_section = *section;
                }
            }
            TakeChange::SetVamp { vamp } => {
                self.vamp = *vamp;
            }
            TakeChange::NodeMute { node, muted } => {
                let proj = Arc::make_mut(&mut self.project);
                let target = proj
                    .graph
                    .node_mut(*node)
                    .with_context(|| format!("Take NodeMute references missing node {node}"))?;
                target.muted = *muted;
            }
            TakeChange::NodeSolo { node, solo } => {
                let proj = Arc::make_mut(&mut self.project);
                let target = proj
                    .graph
                    .node_mut(*node)
                    .with_context(|| format!("Take NodeSolo references missing node {node}"))?;
                target.solo = *solo;
            }
            TakeChange::RecordedNote { node, span } => {
                let mut clean_span = span.clone();
                clean_span
                    .locks
                    .retain(|&(t, _)| param_target_valid(&self.project, t, true));
                let proj = Arc::make_mut(&mut self.project);
                let target = proj
                    .graph
                    .node_mut(*node)
                    .with_context(|| format!("Take RecordedNote references missing node {node}"))?;
                let NodeBody::Notes(notes) = &mut target.body else {
                    bail!("Take RecordedNote target {node} is not a Notes node");
                };
                if clean_span.step >= notes.length_steps {
                    notes.length_steps = (clean_span.step + 1).min(MAX_STEPS_PER_PATTERN);
                }
                notes.events.push(clean_span);
                target.body.validate()?;
            }
            TakeChange::ReplaceProject { project } => {
                let next = (**project).clone();
                next.validate()?;
                self.live_values
                    .retain(|&target, _| param_target_exists(&next, target));
                if self.active_section.is_some_and(|s| {
                    !matches!(
                        next.graph.node(s).map(|n| &n.body),
                        Some(NodeBody::Section(_))
                    )
                }) {
                    self.active_section = Some(next.start_section);
                }
                if self.cued_section.is_some_and(|s| {
                    !matches!(
                        next.graph.node(s).map(|n| &n.body),
                        Some(NodeBody::Section(_))
                    )
                }) {
                    self.cued_section = None;
                    self.cued_pass = None;
                }
                self.project = Arc::new(next);
            }
        }
        Ok(())
    }
}

fn param_target_valid(project: &Project, target: ParamTarget, require_modulatable: bool) -> bool {
    let spec = match target {
        ParamTarget::Node { node, param } => project
            .graph
            .node(node)
            .and_then(|n| n.body.param_spec(param)),
        ParamTarget::Wire { wire, param } => {
            project.graph.wire(wire).and_then(|w| w.param_spec(param))
        }
    };
    spec.is_some_and(|s| !require_modulatable || s.is_modulatable())
}

fn param_target_exists(project: &Project, target: ParamTarget) -> bool {
    param_target_valid(project, target, false)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub header: TakeHeader,
    pub events: Vec<TakeEvent>,
    pub end_step: u64,
}

enum JournalCmd {
    Header(Box<TakeHeader>),
    Event(Box<TakeEvent>),
    Mark(u64),
    Seal(u64),
    Discard,
}

struct JournalWriter {
    tx: Option<SyncSender<JournalCmd>>,
    capped: Arc<AtomicBool>,
    handle: Option<JoinHandle<Result<()>>>,
}

fn encode_jsonl_line<T: Serialize>(buf: &mut Vec<u8>, value: &T) -> Result<()> {
    buf.clear();
    serde_json::to_writer(&mut *buf, value)?;
    buf.push(b'\n');
    Ok(())
}

impl JournalWriter {
    fn spawn(path: PathBuf) -> Result<Self> {
        Self::spawn_with_limit(path, MAX_TAKE_BYTES)
    }

    fn spawn_with_limit(path: PathBuf, max_bytes: u64) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .with_context(|| format!("Creating take directory {}", parent.display()))?;
        }
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .with_context(|| format!("Opening take journal {}", path.display()))?;
        let (tx, rx) = mpsc::sync_channel::<JournalCmd>(JOURNAL_CHANNEL_CAPACITY);
        let capped = Arc::new(AtomicBool::new(false));
        let worker_capped = Arc::clone(&capped);
        let worker_path = path;
        let handle = thread::Builder::new()
            .name("cadence-take-journal".into())
            .spawn(move || -> Result<()> {
                let mut writer = BufWriter::new(file);
                let mut discarded = false;
                let mut bytes_written = 0u64;
                let mut is_capped = false;
                let body_limit = max_bytes.saturating_sub(TAKE_END_RESERVE_BYTES);
                let mut line_buf = Vec::with_capacity(4096);
                let mut write_bounded =
                    |buf: &[u8], limit: u64, bytes_written: &mut u64| -> Result<bool> {
                        let len = buf.len() as u64;
                        if bytes_written.saturating_add(len) > limit {
                            return Ok(false);
                        }
                        writer.write_all(buf)?;
                        writer.flush()?;
                        *bytes_written = bytes_written.saturating_add(len);
                        Ok(true)
                    };
                while let Ok(cmd) = rx.recv() {
                    let is_body = match &cmd {
                        JournalCmd::Header(header) => {
                            if !is_capped {
                                encode_jsonl_line(&mut line_buf, header)?;
                            }
                            true
                        }
                        JournalCmd::Event(event) => {
                            if !is_capped {
                                encode_jsonl_line(&mut line_buf, event)?;
                            }
                            true
                        }
                        JournalCmd::Mark(mark) => {
                            if !is_capped {
                                encode_jsonl_line(&mut line_buf, &TakeMark { mark: *mark })?;
                            }
                            true
                        }
                        JournalCmd::Seal(end) => {
                            if bytes_written > 0 {
                                encode_jsonl_line(&mut line_buf, &TakeEnd { end: *end })?;
                                let _ = write_bounded(&line_buf, max_bytes, &mut bytes_written)?;
                                writer.get_ref().sync_data()?;
                            }
                            break;
                        }
                        JournalCmd::Discard => {
                            discarded = true;
                            break;
                        }
                    };
                    if is_body
                        && !is_capped
                        && !write_bounded(&line_buf, body_limit, &mut bytes_written)?
                    {
                        is_capped = true;
                        worker_capped.store(true, Ordering::Release);
                    }
                }
                drop(writer);
                if discarded {
                    let _ = fs::remove_file(&worker_path);
                }
                Ok(())
            })
            .context("Spawning take journal writer thread")?;
        Ok(Self {
            tx: Some(tx),
            capped,
            handle: Some(handle),
        })
    }

    fn send(&self, cmd: JournalCmd) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }

    fn send_if_uncapped(&self, cmd: JournalCmd) {
        if self.capped.load(Ordering::Acquire) {
            return;
        }
        self.send(cmd);
    }

    fn try_send_mark(&self, step: u64) {
        if self.capped.load(Ordering::Acquire) {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(JournalCmd::Mark(step));
        }
    }

    fn finish(mut self, cmd: JournalCmd) -> Result<()> {
        self.send(cmd);
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            match handle.join() {
                Ok(res) => res?,
                Err(_) => bail!("Take journal writer thread panicked"),
            }
        }
        Ok(())
    }
}

impl Drop for JournalWriter {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Persistence sink for [`TakeJournal`] streaming writes.
pub trait TakeJournalSink: Send {
    fn write_header(&mut self, header: &TakeHeader);
    fn write_event(&mut self, event: &TakeEvent);
    fn write_mark(&mut self, step: u64);
    fn is_capped(&self) -> bool {
        false
    }
    fn seal(self: Box<Self>, end_step: u64) -> Result<()>;
    fn discard(self: Box<Self>) -> Result<()>;
}

type SealCallback = Box<dyn FnOnce(Vec<u8>) -> Result<()> + Send>;

/// Pure in-memory [`TakeJournalSink`] encoding the exact JSONL wire format with zero disk/threads.
pub struct MemoryJournalSink {
    buf: Vec<u8>,
    max_bytes: u64,
    capped: bool,
    on_seal: Option<SealCallback>,
}

impl Default for MemoryJournalSink {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryJournalSink {
    pub fn new() -> Self {
        Self {
            buf: Vec::new(),
            max_bytes: MAX_TAKE_BYTES,
            capped: false,
            on_seal: None,
        }
    }

    pub fn with_on_seal<F>(on_seal: F) -> Self
    where
        F: FnOnce(Vec<u8>) -> Result<()> + Send + 'static,
    {
        Self {
            buf: Vec::new(),
            max_bytes: MAX_TAKE_BYTES,
            capped: false,
            on_seal: Some(Box::new(on_seal)),
        }
    }

    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    fn push_bounded_line<T: Serialize>(&mut self, value: &T, limit: u64) -> bool {
        let mut line = Vec::new();
        if encode_jsonl_line(&mut line, value).is_err() {
            return false;
        }
        if (self.buf.len() as u64).saturating_add(line.len() as u64) > limit {
            return false;
        }
        self.buf.extend_from_slice(&line);
        true
    }

    fn push_body_line<T: Serialize>(&mut self, value: &T) {
        if self.capped {
            return;
        }
        let body_limit = self.max_bytes.saturating_sub(TAKE_END_RESERVE_BYTES);
        if !self.push_bounded_line(value, body_limit) {
            self.capped = true;
        }
    }
}

impl TakeJournalSink for MemoryJournalSink {
    fn write_header(&mut self, header: &TakeHeader) {
        self.push_body_line(header);
    }

    fn write_event(&mut self, event: &TakeEvent) {
        self.push_body_line(event);
    }

    fn write_mark(&mut self, step: u64) {
        self.push_body_line(&TakeMark { mark: step });
    }

    fn is_capped(&self) -> bool {
        self.capped
    }

    fn seal(mut self: Box<Self>, end_step: u64) -> Result<()> {
        if !self.buf.is_empty() {
            let max_bytes = self.max_bytes;
            let _ = self.push_bounded_line(&TakeEnd { end: end_step }, max_bytes);
        }
        if let Some(cb) = self.on_seal.take() {
            cb(self.buf)?;
        }
        Ok(())
    }

    fn discard(self: Box<Self>) -> Result<()> {
        Ok(())
    }
}

/// Open the default background-thread disk journal writer for `path`.
pub fn open_disk_journal_sink(path: PathBuf) -> Result<Box<dyn TakeJournalSink>> {
    Ok(Box::new(JournalWriter::spawn(path)?))
}

impl TakeJournalSink for JournalWriter {
    fn write_header(&mut self, header: &TakeHeader) {
        self.send(JournalCmd::Header(Box::new(header.clone())));
    }

    fn write_event(&mut self, event: &TakeEvent) {
        self.send_if_uncapped(JournalCmd::Event(Box::new(event.clone())));
    }

    fn write_mark(&mut self, step: u64) {
        self.try_send_mark(step);
    }

    fn is_capped(&self) -> bool {
        self.capped.load(Ordering::Acquire)
    }

    fn seal(self: Box<Self>, end_step: u64) -> Result<()> {
        (*self).finish(JournalCmd::Seal(end_step))
    }

    fn discard(self: Box<Self>) -> Result<()> {
        (*self).finish(JournalCmd::Discard)
    }
}

/// Streaming performance journal recording [`TakeEvent`]s and periodic bar heartbeats.
pub struct TakeJournal {
    pub path: Option<PathBuf>,
    header: TakeHeader,
    events: Vec<TakeEvent>,
    end_step: u64,
    steps_per_bar: u64,
    last_mark_bar: u64,
    capped: bool,
    sink: Option<Box<dyn TakeJournalSink>>,
}

impl TakeJournal {
    pub fn open_with_sink(
        path: Option<PathBuf>,
        mut sink: Option<Box<dyn TakeJournalSink>>,
        header: TakeHeader,
    ) -> Result<Self> {
        header.validate()?;
        let steps_per_bar = (header.project.meta.time_signature.steps_per_bar() as u64).max(1);
        let start_step = header.start_step;
        let mut capped = false;
        if let Some(s) = sink.as_mut() {
            s.write_header(&header);
            capped = s.is_capped();
        }
        Ok(Self {
            path,
            header,
            events: Vec::new(),
            end_step: start_step,
            steps_per_bar,
            last_mark_bar: start_step / steps_per_bar,
            capped,
            sink,
        })
    }

    pub fn open(path: Option<PathBuf>, project: &Project, start_step: u64) -> Result<Self> {
        let sink = match &path {
            Some(p) => Some(open_disk_journal_sink(p.clone())?),
            None => None,
        };
        Self::open_with_sink(path, sink, TakeHeader::new(project, start_step))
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

    pub fn is_capped(&self) -> bool {
        self.capped || self.sink.as_deref().is_some_and(TakeJournalSink::is_capped)
    }

    pub fn header(&self) -> &TakeHeader {
        &self.header
    }

    pub fn events(&self) -> &[TakeEvent] {
        &self.events
    }

    /// Advance the journal clock and emit a periodic bar mark whenever crossing a bar boundary.
    pub fn advance_to(&mut self, next_step: u64) {
        if next_step > self.end_step {
            self.end_step = next_step;
        }
        if self.is_capped() {
            self.capped = true;
            return;
        }
        let bar = self.end_step / self.steps_per_bar;
        if bar > self.last_mark_bar {
            self.last_mark_bar = bar;
            if let Some(sink) = self.sink.as_mut() {
                sink.write_mark(self.end_step);
                if sink.is_capped() {
                    self.capped = true;
                }
            }
        }
    }

    /// Record a performance [`TakeChange`] with monotonic timestamp clamping.
    pub fn record(&mut self, at: u64, label: impl Into<String>, change: TakeChange) {
        if self.is_capped() {
            self.capped = true;
            return;
        }
        if change.validate().is_err() {
            return;
        }
        let min_at = self
            .events
            .last()
            .map_or(self.header.start_step, |e| e.at)
            .max(self.header.start_step);
        let clamped_at = at.max(min_at);
        if clamped_at > self.end_step {
            self.end_step = clamped_at;
        }
        let event = TakeEvent {
            at: clamped_at,
            label: label.into(),
            change,
        };
        if let Some(sink) = self.sink.as_mut() {
            sink.write_event(&event);
            if sink.is_capped() {
                self.capped = true;
                return;
            }
        }
        self.events.push(event);
    }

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

    /// Seal the journal through its sink and return the finished [`Take`], or discard if empty.
    pub fn seal(mut self, end_step: u64) -> Result<Option<Take>> {
        let final_end = self.end_step.max(end_step);
        if final_end <= self.header.start_step && self.events.is_empty() {
            if let Some(sink) = self.sink.take() {
                sink.discard()?;
            }
            return Ok(None);
        }
        let sealed_end = final_end.max(self.header.start_step + 1);
        if let Some(sink) = self.sink.take() {
            sink.seal(sealed_end)?;
        }
        Ok(Some(Take {
            header: self.header,
            events: self.events,
            end_step: sealed_end,
        }))
    }

    /// Explicitly discard an active unsaved take and unlink its backing journal file.
    pub fn discard(mut self) -> Result<()> {
        if let Some(sink) = self.sink.take() {
            sink.discard()?;
        }
        Ok(())
    }
}

impl Take {
    pub fn to_jsonl_bytes(&self) -> Result<Vec<u8>> {
        self.header.validate()?;
        let mut buf = Vec::new();
        serde_json::to_writer(&mut buf, &self.header)?;
        buf.push(b'\n');
        for event in &self.events {
            event.change.validate()?;
            serde_json::to_writer(&mut buf, event)?;
            buf.push(b'\n');
        }
        serde_json::to_writer(&mut buf, &TakeEnd { end: self.end_step })?;
        buf.push(b'\n');
        Ok(buf)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let bytes = self.to_jsonl_bytes()?;
        store::write_atomic_bytes(path, MAX_TAKE_BYTES, &bytes)
    }

    pub fn load(path: &Path) -> Result<Self> {
        Self::load_inner(path, false)
    }

    /// Crash-tolerant loader for unsealed session journals: truncates any partial trailing line
    /// and derives `end_step` from the end record, last periodic bar mark, or last valid event.
    pub fn load_recover(path: &Path) -> Result<Self> {
        Self::load_inner(path, true)
    }

    fn load_inner(path: &Path, recover: bool) -> Result<Self> {
        let bytes = store::read_bounded(path, MAX_TAKE_BYTES)?;
        Self::from_jsonl_bytes(&bytes, recover)
    }

    pub fn from_jsonl_bytes(bytes: &[u8], recover: bool) -> Result<Self> {
        let text = std::str::from_utf8(bytes).context("Take is not valid UTF-8")?;
        let mut lines = text.lines();
        let header: TakeHeader = serde_json::from_str(lines.next().context("Take is empty")?)
            .context("Invalid take header")?;
        header.validate()?;

        let mut events = Vec::new();
        let mut end = None;
        let mut last_mark = header.start_step;
        let remaining: Vec<&str> = lines.collect();
        for (idx, line) in remaining.iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            if end.is_some() {
                if recover {
                    break;
                }
                bail!("Take line {}: trailing data after end record", idx + 2);
            }
            if let Ok(done) = serde_json::from_str::<TakeEnd>(line) {
                ensure!(
                    done.end >= header.start_step,
                    "Take end {} precedes start {}",
                    done.end,
                    header.start_step
                );
                ensure!(
                    events.last().is_none_or(|e: &TakeEvent| e.at <= done.end),
                    "Take end precedes its last event"
                );
                end = Some(done.end);
                continue;
            }
            if let Ok(mark) = serde_json::from_str::<TakeMark>(line) {
                if mark.mark >= last_mark {
                    last_mark = mark.mark;
                }
                continue;
            }
            match serde_json::from_str::<TakeEvent>(line) {
                Ok(event) => {
                    ensure!(
                        events.last().is_none_or(|e: &TakeEvent| e.at <= event.at)
                            && event.at >= header.start_step,
                        "Take events must be in monotonic order and >= start_step"
                    );
                    event.change.validate()?;
                    events.push(event);
                }
                Err(err) => {
                    if recover && idx + 1 == remaining.len() {
                        break;
                    }
                    return Err(err).with_context(|| format!("Take line {}", idx + 2));
                }
            }
        }
        let end_step = match end {
            Some(step) => step,
            None if recover => {
                let last_event = events.last().map_or(header.start_step, |e| e.at);
                last_mark.max(last_event).max(header.start_step + 1)
            }
            None => bail!("Take has no end; it was not stopped cleanly"),
        };
        Ok(Self {
            header,
            events,
            end_step,
        })
    }

    pub fn steps(&self) -> u64 {
        self.end_step.saturating_sub(self.header.start_step)
    }

    pub fn steps_per_bar(&self) -> u64 {
        (self.header.project.meta.time_signature.steps_per_bar() as u64).max(1)
    }

    pub fn bars(&self) -> u64 {
        self.steps().div_ceil(self.steps_per_bar()).max(1)
    }

    /// Total steps to render including `tail_bars` of reverb/delay tail in the final song meter.
    pub fn render_steps(&self, tail_bars: u32) -> Result<u64> {
        let final_spb = self
            .events
            .iter()
            .rev()
            .find_map(|ev| match &ev.change {
                TakeChange::ReplaceProject { project } => {
                    Some(project.meta.time_signature.steps_per_bar() as u64)
                }
                _ => None,
            })
            .unwrap_or_else(|| self.steps_per_bar())
            .max(1);
        let tail_steps = u64::from(tail_bars).saturating_mul(final_spb);
        let total = self
            .steps()
            .checked_add(tail_steps)
            .context("Take render step length overflowed")?;
        ensure!(total > 0, "Take has no steps to render");
        Ok(total)
    }

    /// Deterministically fold every recorded [`TakeEvent`] into timestamped [`TakeState`] snapshots.
    pub fn replay_states(&self) -> Result<Vec<(u64, TakeState)>> {
        self.header.validate()?;
        let mut state = TakeState::from_header(&self.header);
        let mut states = vec![(self.header.start_step, state.clone())];
        for event in &self.events {
            state.apply(&event.change).with_context(|| {
                format!(
                    "Replaying take event '{}' at step {}",
                    event.label, event.at
                )
            })?;
            match states.last_mut() {
                Some(last) if last.0 == event.at => last.1 = state.clone(),
                _ => states.push((event.at, state.clone())),
            }
        }
        Ok(states)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{
        InPort, MacroSpec, NotesSpec, OutPort, ParamId, PitchSpec, SectionSpec, WirePayload,
    };
    use std::sync::Mutex;

    fn sample_graph_project() -> (Project, NodeId, NodeId, NodeId, ParamTarget, ParamTarget) {
        let mut project = Project::new("Take Test");
        let sec_b = project
            .graph
            .insert_node("Chorus", NodeBody::Section(SectionSpec::default()))
            .unwrap();
        let notes = project
            .graph
            .insert_node("Pattern", NodeBody::Notes(NotesSpec::default()))
            .unwrap();
        let mac = project
            .graph
            .insert_node(
                "Sweep",
                NodeBody::Macro(MacroSpec {
                    value: 0.25,
                    bipolar: false,
                }),
            )
            .unwrap();
        let master = project.graph.master_bus_id().unwrap();
        let wire = project
            .graph
            .connect_wire(
                (mac, OutPort::Out),
                (master, InPort::Param(ParamId::new(0))),
                WirePayload::signal_default(),
            )
            .unwrap();
        let node_target = ParamTarget::node(mac, MacroSpec::PARAM_VALUE);
        let wire_target = ParamTarget::wire(wire, ParamId::new(0));
        (project, sec_b, notes, mac, node_target, wire_target)
    }

    #[test]
    fn journal_streams_marks_seals_discards_empty_and_recovers_truncated_crash() {
        let dir = tempfile::tempdir().unwrap();
        let (project, sec_b, notes, mac, node_target, wire_target) = sample_graph_project();

        let empty_path = dir.path().join("empty.take.jsonl");
        let empty = TakeJournal::open(Some(empty_path.clone()), &project, 0).unwrap();
        assert!(empty.seal(0).unwrap().is_none());
        assert!(!empty_path.exists());

        let path = dir.path().join("live.take.jsonl");
        let mut journal = TakeJournal::open(Some(path.clone()), &project, 0).unwrap();
        journal.advance_to(16);
        journal.record(
            16,
            "ride macro",
            TakeChange::LiveValue {
                target: node_target,
                value: Some(0.8),
            },
        );
        // Out-of-order late-snapped timestamp clamps monotonically to 16.
        journal.record(
            12,
            "ride wire",
            TakeChange::LiveValue {
                target: wire_target,
                value: Some(0.6),
            },
        );
        assert_eq!(journal.events()[1].at, 16);

        journal.record(
            20,
            "cue chorus",
            TakeChange::CueSection {
                section: Some(sec_b),
                pass: Some(2),
            },
        );
        journal.record(24, "vamp on", TakeChange::SetVamp { vamp: true });
        journal.record(
            28,
            "mute macro",
            TakeChange::NodeMute {
                node: mac,
                muted: true,
            },
        );
        journal.record(
            29,
            "solo notes",
            TakeChange::NodeSolo {
                node: notes,
                solo: true,
            },
        );
        journal.record(
            30,
            "jam note",
            TakeChange::RecordedNote {
                node: notes,
                span: NoteSpan::new(4, PitchSpec::Midi(60)),
            },
        );
        journal.advance_to(32);

        let sealed = journal.seal(32).unwrap().unwrap();
        assert_eq!(sealed.end_step, 32);
        assert_eq!(sealed.bars(), 2);
        assert_eq!(sealed.render_steps(1).unwrap(), 48);

        let loaded = Take::load(&path).unwrap();
        assert_eq!(loaded, sealed);
        let states = loaded.replay_states().unwrap();
        let final_state = &states.last().unwrap().1;
        assert_eq!(final_state.live_values.get(&node_target), Some(&0.8));
        assert_eq!(final_state.live_values.get(&wire_target), Some(&0.6));
        assert_eq!(final_state.cued_section, Some(sec_b));
        assert_eq!(final_state.cued_pass, Some(2));
        assert!(final_state.vamp);
        assert!(final_state.project.graph.node(mac).unwrap().muted);
        assert!(final_state.project.graph.node(notes).unwrap().solo);
        match &final_state.project.graph.node(notes).unwrap().body {
            NodeBody::Notes(spec) => assert_eq!(spec.events.len(), 1),
            _ => panic!("expected Notes node"),
        }

        // Simulate mid-write crash: drop TakeEnd and append half-written JSON.
        let text = fs::read_to_string(&path).unwrap();
        let mut crashed: Vec<&str> = text.lines().collect();
        crashed.pop();
        let mut payload = crashed.join("\n");
        payload.push_str("\n{\"at\":40,\"label\":\"half-written");
        let crash_path = dir.path().join("crashed.take.jsonl");
        fs::write(&crash_path, payload).unwrap();

        assert!(Take::load(&crash_path).is_err());
        let recovered = Take::load_recover(&crash_path).unwrap();
        assert_eq!(recovered.end_step, 32);
        assert_eq!(recovered.events.len(), 7);
    }

    #[test]
    fn memory_sink_and_disk_writer_enforce_byte_cap_and_seal_readably() {
        let dir = tempfile::tempdir().unwrap();
        let (project, _, _, mac, _, _) = sample_graph_project();
        let header = TakeHeader::new(&project, 0);
        let header_bytes = serde_json::to_vec(&header).unwrap().len() as u64 + 1;
        let cap_bytes = header_bytes + 400 + TAKE_END_RESERVE_BYTES;

        let disk_path = dir.path().join("capped.take.jsonl");
        let writer = JournalWriter::spawn_with_limit(disk_path.clone(), cap_bytes).unwrap();
        let capped_flag = Arc::clone(&writer.capped);
        let mut journal = TakeJournal::open_with_sink(
            Some(disk_path.clone()),
            Some(Box::new(writer)),
            header.clone(),
        )
        .unwrap();
        for i in 0..120u64 {
            let step = (i + 1) * 4;
            journal.advance_to(step);
            journal.record(
                step,
                format!("ev-{i:03}"),
                TakeChange::NodeMute {
                    node: mac,
                    muted: i % 2 == 0,
                },
            );
        }
        let sealed = journal.seal(600).unwrap().unwrap();
        assert_eq!(sealed.end_step, 600);
        assert!(capped_flag.load(Ordering::Acquire));
        assert!(fs::metadata(&disk_path).unwrap().len() <= cap_bytes);

        let reloaded = Take::load(&disk_path).unwrap();
        assert_eq!(reloaded.end_step, 600);
        assert!(!reloaded.events.is_empty() && reloaded.events.len() < 120);

        let captured: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&captured);
        let mem_sink = MemoryJournalSink::with_on_seal(move |bytes| {
            *slot.lock().unwrap() = Some(bytes);
            Ok(())
        })
        .with_max_bytes(cap_bytes);
        let mut mem_journal =
            TakeJournal::open_with_sink(None, Some(Box::new(mem_sink)), header).unwrap();
        for i in 0..120u64 {
            let step = (i + 1) * 4;
            mem_journal.record(
                step,
                format!("ev-{i:03}"),
                TakeChange::SetVamp { vamp: i % 2 == 0 },
            );
        }
        assert!(mem_journal.is_capped());
        mem_journal.seal(600).unwrap().unwrap();
        let mem_bytes = captured.lock().unwrap().clone().unwrap();
        assert!(mem_bytes.len() as u64 <= cap_bytes);
        let parsed = Take::from_jsonl_bytes(&mem_bytes, false).unwrap();
        assert_eq!(parsed.end_step, 600);
    }

    #[test]
    fn recorded_note_enforces_notespan_bounds_and_prunes_stale_or_structural_locks() {
        let (project, sec_b, notes, mac, _, _) = sample_graph_project();
        let header = TakeHeader::new(&project, 0);

        // 1. Out-of-bounds `gate = 0.0` or `ratchet = 0` or `locks.len() > 32` is rejected on load/validate!
        let mut zero_gate = NoteSpan::new(0, PitchSpec::Midi(60));
        zero_gate.gate = 0.0;
        let bad_ev = TakeEvent {
            at: 0,
            label: "bad-gate".into(),
            change: TakeChange::RecordedNote {
                node: notes,
                span: zero_gate,
            },
        };
        assert!(bad_ev.change.validate().is_err());

        let mut raw_jsonl = Vec::new();
        encode_jsonl_line(&mut raw_jsonl, &header).unwrap();
        encode_jsonl_line(&mut raw_jsonl, &bad_ev).unwrap();
        encode_jsonl_line(&mut raw_jsonl, &TakeEnd { end: 16 }).unwrap();
        assert!(Take::from_jsonl_bytes(&raw_jsonl, false).is_err());

        let mut zero_ratchet = NoteSpan::new(0, PitchSpec::Midi(60));
        zero_ratchet.ratchet = 0;
        assert!(TakeChange::RecordedNote {
            node: notes,
            span: zero_ratchet,
        }
        .validate()
        .is_err());

        let mut too_many_locks = NoteSpan::new(0, PitchSpec::Midi(60));
        for i in 0..33u64 {
            too_many_locks.locks.push((
                ParamTarget::node(NodeId::new(100 + i).unwrap(), ParamId::new(0)),
                0.5,
            ));
        }
        assert!(TakeChange::RecordedNote {
            node: notes,
            span: too_many_locks,
        }
        .validate()
        .is_err());

        // 2. Replay prunes stale/missing lock targets AND structural (non-modulatable) lock targets
        //    (`Section.Bars` `ParamId(0)` is `Structural`), keeping valid modulatable locks (`Macro.Value`).
        let valid_mod_lock = (ParamTarget::node(mac, MacroSpec::PARAM_VALUE), 0.75);
        let structural_lock = (ParamTarget::node(sec_b, ParamId::new(0)), 0.25);
        let stale_lock = (
            ParamTarget::node(NodeId::new(9_999).unwrap(), ParamId::new(0)),
            0.5,
        );
        let mut span = NoteSpan::new(4, PitchSpec::Midi(64));
        span.locks = vec![valid_mod_lock, structural_lock, stale_lock];

        let mut state = TakeState::from_header(&header);
        state
            .apply(&TakeChange::RecordedNote { node: notes, span })
            .unwrap();
        state.project.validate().unwrap();
        match &state.project.graph.node(notes).unwrap().body {
            NodeBody::Notes(spec) => {
                assert_eq!(spec.events.len(), 1);
                assert_eq!(spec.events[0].locks, vec![valid_mod_lock]);
            }
            _ => panic!("expected Notes node"),
        }

        // 3. `TakeEvent` carrying `TakeChange::ReplaceProject` (internally tagged `#[serde(tag = "op")]`
        //    with `BTreeMap<NodeId, _>`, `BTreeMap<WireId, _>`, `BTreeMap<GroupId, _>`) round-trips
        //    `serde_json::from_str` cleanly through Serde's map-key buffering!
        let mut proj_with_group = (*header.project).clone();
        proj_with_group
            .graph
            .create_group(
                "Rig",
                crate::graph::GroupScope::Visual,
                std::collections::BTreeSet::from([mac, notes]),
            )
            .unwrap();
        let replace_ev = TakeEvent {
            at: 48,
            label: "replace_project".into(),
            change: TakeChange::ReplaceProject {
                project: Box::new(proj_with_group),
            },
        };
        let encoded = serde_json::to_string(&replace_ev).unwrap();
        let decoded: TakeEvent = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, replace_ev);
    }
}
