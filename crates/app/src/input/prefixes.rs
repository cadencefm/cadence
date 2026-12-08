//! Shared docked-deck focus and source-following helpers composed by `Go` leader radials
//! and `Ctrl+<deck>` direct chords.
use super::*;

impl App {
    /// Single source of truth for opening any of the 10 docked workspace decks
    /// (shared by `g<deck>` radial chords and unshifted `Ctrl+<deck>` direct chords).
    pub(crate) fn focus_docked_deck(&mut self, deck: layout::DeckKind) -> Result<Outcome> {
        match deck {
            layout::DeckKind::Output => {
                return self.apply(Action::SetMonitor {
                    visible: !self.monitor_visible(),
                });
            }
            layout::DeckKind::Arrange => {
                self.go_to_deck(self.workspace_deck(Workspace::Arrange));
                self.select_at_cursor();
            }
            layout::DeckKind::Pattern => {
                self.go_to_deck(self.workspace_deck(Workspace::Pattern));
            }
            layout::DeckKind::Sample => {
                return self.open_sample_deck();
            }
            layout::DeckKind::Bank => {
                self.view_state.bank_mode = BankMode::Launch;
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Bank));
            }
            layout::DeckKind::Mixer => {
                let target_channel = (self.focused_deck_kind() != Some(layout::DeckKind::Mixer))
                    .then(|| self.active_track_channel())
                    .flatten()
                    .filter(|ch| self.channels().contains(ch));
                self.go_to_deck(self.workspace_deck(Workspace::Mixer));
                if let Some(ch) = target_channel {
                    self.selected_channel = ch;
                }
            }
            layout::DeckKind::Take => {
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Take));
                if let Some(take) = self.current_take() {
                    let bars = take.bars() as usize;
                    self.takes.cursor_bar = self.takes.cursor_bar.min(bars.saturating_sub(1));
                }
            }
            layout::DeckKind::Graph => {
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Graph));
            }
            layout::DeckKind::Midi => {
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Midi));
            }
            layout::DeckKind::Macros => {
                self.go_to_deck(layout::Deck::song(layout::DeckKind::Macros));
            }
            layout::DeckKind::Instrument => {
                let id = self
                    .selected_instrument
                    .context("Select a lane or instrument")?;
                self.open_instrument(id)?;
            }
            _ => {}
        }
        self.normalize_focus();
        Ok(Outcome::default())
    }

    /// Follow the linked node or source definition (`gs`).
    pub(crate) fn execute_go_follow_source(&mut self) -> Result<Outcome> {
        if self.deck_focused() {
            if let Some(
                &ControlTarget::Node(nid)
                | &ControlTarget::ModulationLink { node: nid, .. }
                | &ControlTarget::ControlStage { curve: nid, .. },
            ) = self
                .control_descriptors()
                .get(self.control_cursor)
                .map(|c| &c.target)
            {
                self.select_node(nid)?;
                self.normalize_focus();
                return Ok(Outcome::default());
            }
            if let Detail::Effect(dev_id) = self.detail {
                if let Some((_, dev)) = self.effect(dev_id) {
                    if let cadence_core::mixer::EffectKind::Filter(fp) = dev.kind {
                        if let Some(nid) = fp.env_node_id {
                            self.select_node(nid)?;
                            self.normalize_focus();
                            return Ok(Outcome::default());
                        }
                        if matches!(
                            self.control_descriptors()
                                .get(self.control_cursor)
                                .map(|c| &c.target),
                            Some(ControlTarget::FilterEnvSource(_))
                        ) {
                            self.status =
                                "Filter uses Groove Bank · Enter picks a node · f forks groove"
                                    .into();
                            return Ok(Outcome::default());
                        }
                    }
                }
            }
        }
        let on_pattern = self
            .layout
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
                    let idx = self.source_cursor.min(sources.len() - 1);
                    sources.get(idx).copied()
                }
            });
        let id = source.or(self.selected_node).context("Select material")?;
        self.select_node(id)?;
        self.normalize_focus();
        Ok(Outcome::default())
    }
}
