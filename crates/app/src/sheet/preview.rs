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
    /// True only once a preview step actually mutated `Document` (e.g. preset insertion).
    doc_mutated: bool,
    /// `Document::revision()` immediately after the last preview-owned mutation.
    /// If external/concurrent edits advance the document past this revision, rollback
    /// refuses to clobber those edits with a stale `baseline_doc` snapshot.
    expected_revision: u64,
    active: Option<ActivePreviewKind>,
}

impl PreviewSession {
    /// Capture the exact pre-browser document and navigation state.
    pub fn capture(doc: &Document, nav: &NavState) -> Self {
        Self {
            expected_revision: doc.revision(),
            baseline_doc: doc.clone(),
            baseline_center: nav.center_id,
            baseline_focus: nav.focus,
            baseline_section: nav.active_section,
            doc_mutated: false,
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

    /// Record a preview-owned `Document` mutation (`Preset` hot-swap) so rollback knows the
    /// exact document revision owned by this preview session.
    #[inline]
    pub fn set_active_doc_preview(&mut self, kind: ActivePreviewKind, doc_revision: u64) {
        self.doc_mutated = true;
        self.expected_revision = doc_revision;
        self.active = Some(kind);
    }

    #[inline]
    pub fn clear_active(&mut self) {
        self.active = None;
    }

    /// Restore `doc`, `nav`, and `starfield` back to the captured baseline while keeping this
    /// session open (used before hot-swapping to another preset, switching browser tabs, or
    /// committing on `Enter`). Never clobbers concurrent external edits made while the sheet
    /// was open, and never touches `doc` when only non-mutating sample auditions ran.
    pub fn restore_baseline(
        &mut self,
        doc: &mut Document,
        nav: &mut NavState,
        starfield: &mut StarfieldState,
    ) {
        if !self.doc_mutated {
            self.active = None;
            return;
        }
        if doc.revision() == self.expected_revision {
            *doc = self.baseline_doc.clone();
            nav.center_id = self.baseline_center;
            nav.focus = self.baseline_focus;
            nav.active_section = self.baseline_section;
            nav.view_cache.clear();
            starfield.promote_center(self.baseline_center);
            starfield.focus_id = self.baseline_focus;
            self.expected_revision = doc.revision();
        } else {
            // Concurrent edits occurred after preview insertion: preserve them and only
            // remove the transient preview node if it still exists.
            if let Some(ActivePreviewKind::Preset {
                preview_node: Some(nid),
                ..
            }) = self.active
            {
                let _ = doc.commit("Discard Preview Node", None, |p, _| {
                    let _ = p.remove_node(nid);
                    Ok(())
                });
            }
            self.baseline_doc = doc.clone();
            self.expected_revision = doc.revision();
        }
        self.doc_mutated = false;
        self.active = None;
    }

    /// Consume this session on `Esc`, restoring the exact pre-browser `Document` when owned
    /// strictly by this preview session, while preserving any concurrent external edits.
    pub fn rollback(
        mut self,
        doc: &mut Document,
        nav: &mut NavState,
        starfield: &mut StarfieldState,
    ) {
        self.restore_baseline(doc, nav, starfield);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::graph::{NodeBody, NotesSpec, Project};

    #[test]
    fn sample_audition_rollback_preserves_concurrent_document_edits() {
        let mut doc = Document::new(Project::default());
        let start = doc.project().start_section;
        let mut nav = NavState::new(start);
        let mut starfield = StarfieldState::new(start, doc.project());

        let mut session = PreviewSession::capture(&doc, &nav);
        session.set_active(ActivePreviewKind::Sample {
            label: "kick.wav".into(),
            path: PathBuf::from("kick.wav"),
        });

        // External edit while non-mutating sample audition is active.
        doc.commit("Change BPM", None, |p, _| {
            p.meta.bpm = 142.0;
            Ok(())
        })
        .unwrap();

        session.rollback(&mut doc, &mut nav, &mut starfield);
        assert!((doc.project().meta.bpm - 142.0).abs() < 1e-3);
    }

    #[test]
    fn preset_preview_rollback_preserves_concurrent_edits_and_removes_transient_node() {
        let mut doc = Document::new(Project::default());
        let start = doc.project().start_section;
        let mut nav = NavState::new(start);
        let mut starfield = StarfieldState::new(start, doc.project());

        let mut session = PreviewSession::capture(&doc, &nav);

        let mut preview_nid = None;
        doc.commit("Preview Preset", None, |p, _| {
            let id = p
                .graph
                .insert_node("Transient", NodeBody::Notes(NotesSpec::default()))?;
            preview_nid = Some(id);
            Ok(())
        })
        .unwrap();
        let preview_nid = preview_nid.unwrap();
        session.set_active_doc_preview(
            ActivePreviewKind::Preset {
                name: "Test".into(),
                preview_node: Some(preview_nid),
            },
            doc.revision(),
        );

        // Concurrent external edit advances document revision past expected_revision.
        doc.commit("External BPM Edit", None, |p, _| {
            p.meta.bpm = 136.0;
            Ok(())
        })
        .unwrap();

        session.rollback(&mut doc, &mut nav, &mut starfield);
        assert!((doc.project().meta.bpm - 136.0).abs() < 1e-3);
        assert!(
            doc.project().graph.node(preview_nid).is_none(),
            "transient preview node must be removed without clobbering concurrent edits"
        );
    }
}
