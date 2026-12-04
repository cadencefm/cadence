//! Non-destructive `PreviewSession` for the `gs` Sample & Sub-Graph Preset Browser
//! (`docs/spec/workspace-and-interaction.md` §7.2):
//!
//! Captures the exact pre-browser [`Document`] (including project, sample buffers,
//! undo/redo history, revision, and dirty-state token) and [`NavState`] focus so
//! browsing/auditioning samples or hot-swapping subgraph presets leaves zero trace on
//! `Esc` rollback and commits as a single clean undo step on `Enter`.

use crate::document::Document;
use crate::nav::NavState;
use crate::starfield::StarfieldState;
use cadence_core::graph::{ClusterEndpoint, NodeId};
use std::path::PathBuf;

/// Currently previewed asset inside an open [`PreviewSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActivePreviewKind {
    Sample {
        label: String,
        path: PathBuf,
    },
    Preset {
        name: String,
        preview_node: Option<NodeId>,
    },
}

/// Cohesive non-destructive live preview lifecycle owned by [`crate::App`] while
/// the `gs` Sample & Sub-Graph Preset Browser sheet is open.
#[derive(Clone, Debug)]
pub struct PreviewSession {
    baseline_doc: Document,
    baseline_center: NodeId,
    baseline_focus: ClusterEndpoint,
    baseline_section: NodeId,
    active: Option<ActivePreviewKind>,
}

impl PreviewSession {
    /// Capture the exact pre-browser document and navigation state.
    pub fn capture(doc: &Document, nav: &NavState) -> Self {
        Self {
            baseline_doc: doc.clone(),
            baseline_center: nav.center_id,
            baseline_focus: nav.focus,
            baseline_section: nav.active_section,
            active: None,
        }
    }

    #[inline]
    pub fn active(&self) -> Option<&ActivePreviewKind> {
        self.active.as_ref()
    }

    #[inline]
    pub fn is_preset_preview_active(&self) -> bool {
        matches!(self.active, Some(ActivePreviewKind::Preset { .. }))
    }

    #[inline]
    pub fn set_active(&mut self, kind: ActivePreviewKind) {
        self.active = Some(kind);
    }

    #[inline]
    pub fn clear_active(&mut self) {
        self.active = None;
    }

    /// Restore `doc`, `nav`, and `starfield` back to the captured baseline while keeping this
    /// session open (used before hot-swapping to another preset, switching browser tabs, or
    /// committing on `Enter`).
    pub fn restore_baseline(
        &mut self,
        doc: &mut Document,
        nav: &mut NavState,
        starfield: &mut StarfieldState,
    ) {
        *doc = self.baseline_doc.clone();
        nav.center_id = self.baseline_center;
        nav.focus = self.baseline_focus;
        nav.active_section = self.baseline_section;
        nav.view_cache.clear();
        starfield.promote_center(self.baseline_center);
        starfield.focus_id = self.baseline_focus;
        self.active = None;
    }

    /// Consume this session on `Esc`, restoring the exact pre-browser `Document` (project,
    /// sample buffers, undo/redo stacks, revision, and dirty state), `NavState`, and
    /// `StarfieldState` with zero trace.
    pub fn rollback(self, doc: &mut Document, nav: &mut NavState, starfield: &mut StarfieldState) {
        *doc = self.baseline_doc;
        nav.center_id = self.baseline_center;
        nav.focus = self.baseline_focus;
        nav.active_section = self.baseline_section;
        nav.view_cache.clear();
        starfield.promote_center(self.baseline_center);
        starfield.focus_id = self.baseline_focus;
    }
}
