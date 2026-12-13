//! Follow the linked curve, filter source or selected material input.
use super::*;

/// Narrow outcome of following the focused source link.
pub(in crate::controller) enum FollowSourceOutcome {
    OpenNode(Id),
    Message(&'static str),
}

impl Editor {
    pub(in crate::controller) fn follow_source(
        &self,
        doc: &Document,
        params: Parameters<'_>,
    ) -> Result<FollowSourceOutcome> {
        let project = doc.project();
        let w = self.workspace();
        if self.deck_focused() {
            let target = Controls::new(w, params, doc.flags()).selected_target();
            if let Some(
                ControlTarget::ModulationLink { node, .. }
                | ControlTarget::ControlStage { curve: node, .. },
            ) = target
            {
                return Ok(FollowSourceOutcome::OpenNode(node));
            }
            if let Detail::Effect(id) = w.detail() {
                if let Some((_, dev)) = project.device(id) {
                    if let cadence_core::mixer::EffectKind::Filter(fp) = dev.kind {
                        if let Some(node) = fp.env_node_id {
                            return Ok(FollowSourceOutcome::OpenNode(node));
                        }
                        if matches!(target, Some(ControlTarget::FilterEnvSource(_))) {
                            return Ok(FollowSourceOutcome::Message("Filter uses the Groove Bank · choose a node or fork the active groove"));
                        }
                    }
                }
            }
        }
        let node = w.selection().node().context("Select material")?;
        let source = if w.pattern_canvas_focused() {
            let sources = project
                .node(node)
                .context("Material missing")?
                .body
                .sources();
            sources
                .get(
                    w.pattern_state()
                        .position
                        .source()
                        .min(sources.len().saturating_sub(1)),
                )
                .copied()
        } else {
            None
        };
        Ok(FollowSourceOutcome::OpenNode(source.unwrap_or(node)))
    }
}
