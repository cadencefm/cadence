//! Navigation along links from the focused item.
use super::*;

impl App {
    /// Follow the linked node or source definition.
    pub(crate) fn execute_go_follow_source(&mut self) -> Result<Outcome> {
        if self.deck_focused() {
            if let Some(
                &ControlTarget::Node(nid)
                | &ControlTarget::ModulationLink { node: nid, .. }
                | &ControlTarget::ControlStage { curve: nid, .. },
            ) = self
                .control_descriptors()
                .get(self.control_cursor())
                .map(|c| &c.target)
            {
                self.apply(StudioCommand::OpenNode(nid))?;
                self.normalize_focus();
                return Ok(Outcome::default());
            }
            if let Detail::Effect(dev_id) = self.detail() {
                if let Some((_, dev)) = self.effect(dev_id) {
                    if let cadence_core::mixer::EffectKind::Filter(fp) = dev.kind {
                        if let Some(nid) = fp.env_node_id {
                            self.apply(StudioCommand::OpenNode(nid))?;
                            self.normalize_focus();
                            return Ok(Outcome::default());
                        }
                        if matches!(
                            self.control_descriptors()
                                .get(self.control_cursor())
                                .map(|c| &c.target),
                            Some(ControlTarget::FilterEnvSource(_))
                        ) {
                            self.set_status("Filter uses the Groove Bank · choose a node or fork the active groove"
                                    );
                            return Ok(Outcome::default());
                        }
                    }
                }
            }
        }
        let on_pattern = self
            .layout()
            .focused()
            .is_some_and(|d| d.kind == layout::DeckKind::Pattern);
        let source = on_pattern
            .then(|| self.selected_node_object())
            .flatten()
            .and_then(|n| {
                let sources = n.body.sources();
                if sources.is_empty() {
                    None
                } else {
                    let idx = self.source_cursor().min(sources.len() - 1);
                    sources.get(idx).copied()
                }
            });
        let id = source.or(self.selected_node()).context("Select material")?;
        self.apply(StudioCommand::OpenNode(id))?;
        self.normalize_focus();
        Ok(Outcome::default())
    }
}
