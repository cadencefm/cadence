//! Undo/redo history ring, revision & dirty-state tracking, sample buffer snapshots,
//! and continuous gesture coalescing (`CoalesceKey`).

use anyhow::{bail, Result};
use cadence_core::graph::{NodeId, ParamTarget, Project};
use cadence_core::sampler::SampleData;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MAX_UNDO_HISTORY: usize = 128;

/// Continuous gesture coalescing key so sequential nudges collapse into one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoalesceKey {
    Param(ParamTarget),
    Note { node: NodeId, step: u16 },
    CurvePoint(NodeId),
    SamplerRegion(NodeId),
    ProjectBpm,
    ProjectSwing,
}

#[derive(Clone, Debug)]
struct HistoryEntry {
    project: Project,
    samples: BTreeMap<NodeId, Arc<SampleData>>,
    label: &'static str,
    token: u64,
}

/// Authoritative project document with bounded undo/redo, revision counter, and dirty tracking.
#[derive(Clone, Debug)]
pub struct Document {
    project: Project,
    project_path: Option<PathBuf>,
    samples: BTreeMap<NodeId, Arc<SampleData>>,
    undo_stack: VecDeque<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    revision: u64,
    state_token: u64,
    next_token: u64,
    saved_token: Option<u64>,
    active_coalesce: Option<CoalesceKey>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new(Project::default())
    }
}

impl Document {
    pub fn new(project: Project) -> Self {
        Self {
            project,
            project_path: None,
            samples: BTreeMap::new(),
            undo_stack: VecDeque::with_capacity(MAX_UNDO_HISTORY),
            redo_stack: Vec::new(),
            revision: 0,
            state_token: 0,
            next_token: 1,
            saved_token: Some(0),
            active_coalesce: None,
        }
    }

    #[inline]
    pub const fn project(&self) -> &Project {
        &self.project
    }

    #[inline]
    pub fn project_path(&self) -> Option<&Path> {
        self.project_path.as_deref()
    }

    #[inline]
    pub fn set_project_path(&mut self, path: Option<PathBuf>) {
        self.project_path = path;
    }

    #[inline]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    #[inline]
    pub fn dirty(&self) -> bool {
        self.saved_token != Some(self.state_token)
    }

    #[inline]
    pub fn mark_saved(&mut self, path: Option<PathBuf>) {
        if let Some(p) = path {
            self.project_path = Some(p);
        }
        self.saved_token = Some(self.state_token);
        self.active_coalesce = None;
    }

    /// Adopt the sample-relativized `bundled` [`Project`] written by `bundle_graph_project`
    /// and mark the document clean at `project_path` without discarding undo history.
    pub fn mark_bundled_saved(
        &mut self,
        mut bundled: Project,
        project_path: PathBuf,
    ) -> Result<()> {
        bundled.validate()?;
        bundled.graph.bump_watermarks_from(&self.project.graph);
        if bundled != self.project {
            self.project = bundled;
            self.revision = self.revision.saturating_add(1);
        }
        self.project_path = Some(project_path);
        self.saved_token = Some(self.state_token);
        self.active_coalesce = None;
        Ok(())
    }

    #[inline]
    pub fn break_coalesce(&mut self) {
        self.active_coalesce = None;
    }

    #[inline]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    #[inline]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    #[inline]
    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    #[inline]
    pub fn redo_depth(&self) -> usize {
        self.redo_stack.len()
    }

    #[inline]
    pub fn sample_buffer(&self, node: NodeId) -> Option<&Arc<SampleData>> {
        self.samples.get(&node)
    }

    #[inline]
    pub const fn sample_buffers(&self) -> &BTreeMap<NodeId, Arc<SampleData>> {
        &self.samples
    }

    pub fn install_sample_non_undoable(&mut self, node: NodeId, sample: Arc<SampleData>) {
        self.samples.insert(node, sample);
    }

    fn alloc_token(&mut self) -> u64 {
        let tok = self.next_token;
        self.next_token = self.next_token.saturating_add(1);
        tok
    }

    /// Replace the entire document cleanly (for `:new`, `:load`, or `.rbs` import), clearing history.
    pub fn replace_clean(
        &mut self,
        mut project: Project,
        path: Option<PathBuf>,
        mark_clean: bool,
    ) -> Result<u64> {
        project.validate()?;
        project.graph.bump_watermarks_from(&self.project.graph);
        self.project = project;
        self.project_path = path;
        self.samples.clear();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.active_coalesce = None;
        let tok = self.alloc_token();
        self.state_token = tok;
        self.saved_token = mark_clean.then_some(tok);
        self.revision = self.revision.saturating_add(1);
        Ok(self.revision)
    }

    /// Execute a validated mutation, pushing onto the undo ring unless coalesced with the
    /// immediately preceding gesture sharing `coalesce`.
    pub fn commit<T>(
        &mut self,
        label: &'static str,
        coalesce: Option<CoalesceKey>,
        mutate: impl FnOnce(&mut Project, &mut BTreeMap<NodeId, Arc<SampleData>>) -> Result<T>,
    ) -> Result<T> {
        let mut candidate = self.project.clone();
        let mut candidate_samples = self.samples.clone();
        let out = mutate(&mut candidate, &mut candidate_samples)?;
        candidate.validate()?;
        candidate_samples.retain(|nid, _| candidate.graph.node(*nid).is_some());

        let unchanged = candidate == self.project
            && candidate_samples.len() == self.samples.len()
            && candidate_samples
                .iter()
                .all(|(k, v)| self.samples.get(k).is_some_and(|cur| Arc::ptr_eq(cur, v)));
        if unchanged {
            return Ok(out);
        }

        let should_coalesce =
            coalesce.is_some() && coalesce == self.active_coalesce && !self.undo_stack.is_empty();

        if !should_coalesce {
            if self.undo_stack.len() >= MAX_UNDO_HISTORY {
                self.undo_stack.pop_front();
            }
            self.undo_stack.push_back(HistoryEntry {
                project: self.project.clone(),
                samples: self.samples.clone(),
                label,
                token: self.state_token,
            });
        }

        self.redo_stack.clear();
        self.project = candidate;
        self.samples = candidate_samples;
        self.state_token = self.alloc_token();
        self.active_coalesce = coalesce;
        self.revision = self.revision.saturating_add(1);
        Ok(out)
    }

    /// Undo the most recent committed gesture, preserving monotonic graph ID watermarks.
    pub fn undo(&mut self) -> Result<&'static str> {
        let Some(mut prev) = self.undo_stack.pop_back() else {
            bail!("Nothing to undo");
        };
        prev.project.graph.bump_watermarks_from(&self.project.graph);
        let label = prev.label;
        let prev_token = prev.token;
        let cur = std::mem::replace(&mut self.project, prev.project);
        let cur_samples = std::mem::replace(&mut self.samples, prev.samples);
        self.redo_stack.push(HistoryEntry {
            project: cur,
            samples: cur_samples,
            label,
            token: self.state_token,
        });
        self.state_token = prev_token;
        self.active_coalesce = None;
        self.revision = self.revision.saturating_add(1);
        Ok(label)
    }

    /// Redo the most recently undone gesture, preserving monotonic graph ID watermarks.
    pub fn redo(&mut self) -> Result<&'static str> {
        let Some(mut next) = self.redo_stack.pop() else {
            bail!("Nothing to redo");
        };
        next.project.graph.bump_watermarks_from(&self.project.graph);
        let label = next.label;
        let next_token = next.token;
        let cur = std::mem::replace(&mut self.project, next.project);
        let cur_samples = std::mem::replace(&mut self.samples, next.samples);
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(HistoryEntry {
            project: cur,
            samples: cur_samples,
            label,
            token: self.state_token,
        });
        self.state_token = next_token;
        self.active_coalesce = None;
        self.revision = self.revision.saturating_add(1);
        Ok(label)
    }
}
