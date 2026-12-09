//! The session's side of decks: opening, pinning and focusing them, keeping
//! the focused deck's view state in the session where every key handler reads
//! it, and letting an unpinned working deck follow the selection.
//!
//! `workspace()`, `focus()`, and focused-canvas queries are computed directly
//! from `self.layout`, with zero mutable shadow fields to drift out of sync.
use super::layout::{Deck, DeckKind, DeckState, Direction, Layout, Spot, Target};
use super::*;

/// Maximum number of breadcrumb entries projected into the UI trail bar.
const MAX_TRAIL_CRUMBS: usize = 6;

impl App {
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The currently focused deck's kind (single source of truth for key dispatch).
    pub fn focused_deck_kind(&self) -> Option<DeckKind> {
        self.layout.focused().map(|d| d.kind)
    }

    /// The focused main workspace ONLY when Arrange, Pattern canvas, or Mixer is focused.
    /// Returns `None` for Take, Graph, Midi, Macros, Bank, Output, or object decks.
    pub fn focused_canvas(&self) -> Option<Workspace> {
        match self.focused_deck_kind() {
            Some(DeckKind::Arrange) => Some(Workspace::Arrange),
            Some(DeckKind::Pattern) => Some(Workspace::Pattern),
            Some(DeckKind::Mixer) => Some(Workspace::Mixer),
            _ => None,
        }
    }

    /// Active main workspace derived purely from the layout (focused -> working -> pinned -> Arrange).
    /// Used for status/serialization/context queries; NEVER for gating canvas key dispatch.
    pub fn workspace(&self) -> Workspace {
        let main = |deck: &Deck| match deck.kind {
            DeckKind::Arrange => Some(Workspace::Arrange),
            DeckKind::Pattern => Some(Workspace::Pattern),
            DeckKind::Mixer => Some(Workspace::Mixer),
            _ => None,
        };
        self.layout
            .focused()
            .and_then(main)
            .or_else(|| self.layout.working().and_then(main))
            .or_else(|| self.layout.pinned().iter().find_map(main))
            .unwrap_or(Workspace::Arrange)
    }

    /// Coarse focus region derived purely from the focused deck.
    pub fn focus(&self) -> Focus {
        match self.focused_deck_kind() {
            Some(DeckKind::Bank) => Focus::Library,
            Some(kind) if kind.is_object() => Focus::Inspector,
            _ => Focus::Canvas,
        }
    }

    pub fn arrange_canvas_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Arrange)
    }

    pub fn pattern_canvas_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Pattern)
    }

    pub fn sample_deck_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Sample)
    }

    pub fn mixer_canvas_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Mixer)
    }

    pub fn bank_focused(&self) -> bool {
        self.focused_deck_kind() == Some(DeckKind::Bank)
    }

    /// Arrange across the top, the Bank docked on the right and Output along
    /// the bottom; anything opened goes below Arrange.
    pub(super) fn default_layout() -> Layout {
        Layout::new(
            vec![
                Deck::song(DeckKind::Arrange),
                Deck::song(DeckKind::Bank),
                Deck::song(DeckKind::Output),
            ],
            None,
        )
    }

    pub(super) fn reset_layout(&mut self) {
        self.layout = Self::default_layout();
        self.sync_view();
    }

    /// The deck for a workspace: the song for Arrange and Mixer, the selected node for Pattern.
    pub(super) fn workspace_deck(&self, workspace: Workspace) -> Deck {
        match workspace {
            Workspace::Arrange => Deck::song(DeckKind::Arrange),
            Workspace::Mixer => Deck::song(DeckKind::Mixer),
            Workspace::Pattern => Deck::new(
                DeckKind::Pattern,
                self.selected_node.map_or(Target::Song, Target::Node),
            ),
        }
    }

    pub(super) fn object_deck(detail: Detail) -> Option<Deck> {
        let (kind, target) = match detail {
            Detail::None => return None,
            Detail::Instrument(id) => (DeckKind::Instrument, Target::Instrument(id)),
            Detail::Placement(id) => (DeckKind::Placement, Target::Placement(id)),
            Detail::Section(id) => (DeckKind::Section, Target::Section(id)),
            Detail::Lane(id) => (DeckKind::Lane, Target::Lane(id)),
            Detail::Channel(channel) => (DeckKind::Channel, Target::Channel(channel)),
            Detail::Effect(id) => (DeckKind::Effect, Target::Effect(id)),
        };
        Some(Deck::new(kind, target))
    }

    pub(crate) fn deck_detail(deck: &Deck) -> Detail {
        match deck.target {
            Target::Instrument(id) => Detail::Instrument(id),
            Target::Placement(id) => Detail::Placement(id),
            Target::Section(id) => Detail::Section(id),
            Target::Lane(id) => Detail::Lane(id),
            Target::Channel(channel) => Detail::Channel(channel),
            Target::Effect(id) => Detail::Effect(id),
            Target::Song | Target::Node(_) | Target::Sample { .. } => Detail::None,
        }
    }

    /// Clear any stale cross-deck pointer hover state and latch cross-deck hover suppression
    /// after an explicit deck or split-pane focus switch (`1..5`, `Tab`/`Shift+Tab`, `G` Go Pie)
    /// until the next physical pointer movement.
    pub fn suppress_cross_deck_hover_on_focus(&mut self) {
        let focused_spot = self.layout.focus();
        let focused_kind = self.focused_deck_kind();
        let is_same_deck = self.view_state.hovered.is_some_and(|hov| {
            hov.spot == Some(focused_spot) || (hov.spot.is_none() && hov.deck == focused_kind)
        });
        if !is_same_deck {
            self.view_state.hovered = None;
        }
        self.view_state.hover_suppressed_until_move = true;
    }

    /// Show a deck and focus it: a visible deck with the same target takes
    /// focus, anything else opens in the working spot. Callers record the trail
    /// with `push_back` first.
    pub(super) fn show_deck(&mut self, deck: Deck) {
        self.stash_focused();
        self.layout.show(deck);
        self.load_focused();
        self.reset_midi_pickup();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
    }

    pub(super) fn show_workspace(&mut self, workspace: Workspace) {
        self.show_deck(self.workspace_deck(workspace));
    }

    /// `g` and a deck letter: like `show_deck`, but replacing the working deck
    /// adds a step to the trail, so Esc returns to what was there.
    pub(super) fn go_to_deck(&mut self, deck: Deck) {
        if self.layout.find(deck.kind, deck.target).is_none() && self.layout.working().is_some() {
            self.push_back();
        }
        self.show_deck(deck);
    }

    /// Tab and Shift+Tab cycle decks consistently everywhere.
    pub(super) fn cycle_decks(&mut self, forward: bool) {
        self.stash_focused();
        self.layout.cycle(forward);
        self.load_focused();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
    }

    pub(super) fn move_deck_focus(&mut self, direction: Direction) {
        self.stash_focused();
        let moved = self.layout.move_focus(direction);
        self.load_focused();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        if !moved {
            self.status = "No deck that way".into();
        }
    }

    pub(super) fn toggle_deck_pin(&mut self) -> Result<()> {
        self.stash_focused();
        let spot = self.layout.toggle_pin().context("Nothing to pin")?;
        let label = self.deck_label(self.layout.deck(spot).expect("pinned deck"));
        self.status = if self.layout.is_pinned(spot) {
            format!("Pinned {label} · it keeps this target")
        } else {
            format!("Unpinned {label} · it follows the selection")
        };
        self.sync_view();
        Ok(())
    }

    pub(super) fn close_deck(&mut self) -> Result<()> {
        self.stash_focused();
        let closed = self.layout.close_focused().context("Nothing to close")?;
        self.status = format!("Closed {}", self.deck_label(&closed));
        self.load_focused();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        Ok(())
    }

    pub(super) fn only_deck(&mut self) {
        self.stash_focused();
        self.layout.only();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        self.status = "Closed the other decks".into();
    }

    pub(super) fn toggle_deck_zoom(&mut self) {
        self.layout.toggle_zoom();
        self.sync_view();
    }

    /// 1-key workspace layout presets (`z1`..`z4`) built directly on `Layout`.
    pub(super) fn apply_layout_preset(&mut self, preset: u8) {
        self.stash_focused();
        let pat_deck = self.workspace_deck(Workspace::Pattern);
        let inst_deck = self
            .selected_instrument
            .map(|id| Deck::new(DeckKind::Instrument, Target::Instrument(id)));
        let (layout, label) = match preset {
            1 => (
                Layout::new(vec![Deck::song(DeckKind::Arrange)], Some(pat_deck)),
                "Compose (Arrange + Pattern)",
            ),
            2 => (
                Layout::new(
                    vec![
                        Deck::song(DeckKind::Arrange),
                        Deck::song(DeckKind::Bank),
                        Deck::song(DeckKind::Output),
                    ],
                    None,
                ),
                "Perform (Arrange + Bank + Output)",
            ),
            3 => (
                Layout::new(
                    vec![pat_deck, Deck::song(DeckKind::Output)],
                    inst_deck.or_else(|| Some(Deck::song(DeckKind::Bank))),
                ),
                "Sound Design (Pattern + Instrument + Output)",
            ),
            4 => (
                Layout::new(
                    vec![Deck::song(DeckKind::Arrange), Deck::song(DeckKind::Output)],
                    Some(Deck::song(DeckKind::Mixer)),
                ),
                "Mix (Arrange + Mixer + Output)",
            ),
            _ => return,
        };
        self.layout = layout;
        self.load_focused();
        self.sync_view();
        self.suppress_cross_deck_hover_on_focus();
        self.status = format!("Layout preset {preset}: {label}");
    }

    /// Show or hide the Output deck.
    pub(super) fn set_output_visible(&mut self, visible: bool) {
        if visible {
            self.layout.pin(Deck::song(DeckKind::Output));
        } else {
            self.layout.unpin(DeckKind::Output);
        }
        self.sync_view();
    }

    /// A short name for a deck, for the trail and status messages.
    pub fn deck_label(&self, deck: &Deck) -> String {
        let name = match deck.target {
            Target::Song => None,
            Target::Node(id) => self.node(id).map(Node::display_name),
            Target::Sample {
                instrument, zone, ..
            } => self.instrument(instrument).map(|inst| {
                if inst.rack.zones.len() > 1 {
                    let zn = inst.rack.zone(zone).map_or("Zone", |z| z.name.as_str());
                    format!("{} · {zn}", inst.name)
                } else {
                    inst.name.clone()
                }
            }),
            Target::Instrument(id) => self.instrument(id).map(|i| i.name.clone()),
            Target::Lane(id) => self.lane(id).map(|l| l.name.clone()),
            Target::Placement(id) => self.block(id).and_then(|block| {
                let lane = self.lane(block.lane)?;
                match &block.kind {
                    BlockKind::Play { placement, .. } => self
                        .node(placement.node)
                        .map(|n| format!("{} on {}", n.display_name(), lane.name)),
                    BlockKind::Silence { .. } => Some(format!("Silence on {}", lane.name)),
                }
            }),
            Target::Section(id) => self
                .resolve_placed_section_for_id(id)
                .map(|p| p.name)
                .or_else(|| self.doc.project().section(id).map(|s| s.name.clone())),
            Target::Channel(channel) => Some(self.channel_name(channel).to_string()),
            Target::Effect(id) => self.effect(id).map(|(_, d)| d.name.clone()),
        };
        match name {
            Some(name) => format!("{} {name}", deck.kind.label()),
            None => deck.kind.label().into(),
        }
    }

    /// The collapsed, bounded trail entries pairing each visible breadcrumb label with
    /// its backing index in `self.back` (`None` for the current rightmost crumb).
    pub(crate) fn trail_entries(&self) -> Vec<(String, Option<usize>)> {
        let raw = self
            .back
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                n.layout
                    .working()
                    .or(n.layout.focused())
                    .map(|deck| (deck, Some(i)))
            })
            .chain(
                self.layout
                    .working()
                    .or(self.layout.focused())
                    .map(|deck| (deck, None)),
            );
        let mut crumbs: Vec<(String, Option<usize>)> = Vec::new();
        for (deck, back_idx) in raw {
            let label = self.deck_label(deck);
            if let Some(pos) = crumbs.iter().position(|(c, _)| c == &label) {
                crumbs.truncate(pos + 1);
                crumbs[pos].1 = back_idx;
            } else {
                crumbs.push((label, back_idx));
            }
        }
        if crumbs.len() > MAX_TRAIL_CRUMBS {
            let drop = crumbs.len() - MAX_TRAIL_CRUMBS;
            crumbs.drain(..drop);
        }
        crumbs
    }

    /// The trail: the working decks back navigation returns through, then the
    /// current one, with revisit cycles collapsed and bounded to recent entries.
    pub fn trail(&self) -> Vec<String> {
        self.trail_entries()
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    }

    /// Save the session's view state into the focused deck before focus moves.
    pub(crate) fn stash_focused(&mut self) {
        let state = DeckState {
            cursor: self.cursor,
            source_cursor: self.source_cursor,
            control_cursor: self.control_cursor,
            local: match self.scope {
                EditScope::Placement(id) => Some(id),
                EditScope::Definition => None,
            },
        };
        let selected = self.selected_node;
        // Only the working deck takes the selection as its target; a pinned
        // deck keeps its own.
        let working = self.layout.focus() == Spot::Working;
        if let Some(deck) = self.layout.focused_mut() {
            match deck.kind {
                DeckKind::Pattern => {
                    if let (true, Some(id)) = (working, selected) {
                        deck.target = Target::Node(id);
                    }
                    deck.state = state;
                }
                kind if kind.is_object() => deck.state.control_cursor = state.control_cursor,
                _ => {}
            }
        }
    }

    /// Load the focused deck's view state into the session.
    pub(crate) fn load_focused(&mut self) {
        let Some(deck) = self.layout.focused().copied() else {
            return;
        };
        match (deck.kind, deck.target) {
            (DeckKind::Pattern, Target::Node(id)) => {
                let prev_node = self.selected_node;
                self.selected_node = Some(id);
                self.cursor = deck.state.cursor;
                self.source_cursor = deck.state.source_cursor;
                self.scope = deck
                    .state
                    .local
                    .filter(|p| self.placement(*p).is_some())
                    .map_or(EditScope::Definition, EditScope::Placement);
                self.sync_pattern_pitch_for_switched_node(prev_node, self.scope);
            }
            (kind, _) if kind.is_object() => self.control_cursor = deck.state.control_cursor,
            _ => {}
        }
    }

    /// The working deck follows the selection while another deck has focus,
    /// unless it is pinned.
    fn follow_selection(&mut self) {
        if self.layout.focus() == Spot::Working {
            return;
        }
        let Some(deck) = self.layout.working().copied() else {
            return;
        };
        let target = match deck.kind {
            DeckKind::Pattern => self.selected_node.map(Target::Node),
            DeckKind::Sample => self
                .selected_instrument
                .and_then(|id| self.sampler_target_for_instrument(id))
                .map(|(instrument, zone, module)| Target::Sample {
                    instrument,
                    zone,
                    module,
                }),
            DeckKind::Instrument => self.selected_instrument.map(Target::Instrument),
            DeckKind::Lane => self.selected_lane.map(Target::Lane),
            DeckKind::Placement => self.selected_placement.map(Target::Placement),
            DeckKind::Section => self
                .section_at_cursor()
                .map(|s| Target::Section(s.instance)),
            DeckKind::Channel => {
                let mixer = self
                    .layout
                    .focused()
                    .is_some_and(|d| d.kind == DeckKind::Mixer);
                if mixer {
                    Some(Target::Channel(self.selected_channel))
                } else {
                    self.selected_instrument
                        .and_then(|id| self.instrument(id))
                        .map(|i| Target::Channel(ChannelRef::Channel(i.channel)))
                }
            }
            _ => None,
        };
        if let Some(target) = target {
            self.layout.retarget_working(target);
        }
    }

    /// Authoritative context object deck `(spot, deck)` derived directly from [`Layout`]:
    /// focused object deck, else working object deck, else first pinned object deck.
    fn context_object_spot(&self) -> Option<(Spot, Deck)> {
        let object = |spot: Spot| {
            self.layout
                .deck(spot)
                .filter(|d| d.kind.is_object())
                .map(|d| (spot, *d))
        };
        object(self.layout.focus())
            .or_else(|| object(Spot::Working))
            .or_else(|| (0..self.layout.pinned().len()).find_map(|i| object(Spot::Pinned(i))))
    }

    /// Whether an object inspector deck (`Instrument`, `Effect`, `Lane`, `Placement`, `Channel`) is visible.
    pub fn deck_visible(&self) -> bool {
        self.context_object_spot().is_some()
    }

    /// Whether the active context object deck is pinned in the split layout.
    pub fn deck_pinned(&self) -> bool {
        self.context_object_spot()
            .is_some_and(|(spot, _)| self.layout.is_pinned(spot))
    }

    /// Whether an object inspector deck is zoomed full-screen (`zz`).
    pub fn deck_zoomed(&self) -> bool {
        self.layout.zoomed() && self.layout.focused().is_some_and(|d| d.kind.is_object())
    }

    /// Whether a non-object workspace deck (`Arrange`, `Pattern`, `Mixer`, `Bank`, `Sample`, etc.) is zoomed full-screen.
    pub fn workspace_zoomed(&self) -> bool {
        self.layout.zoomed() && !self.layout.focused().is_some_and(|d| d.kind.is_object())
    }

    /// Whether the Output Monitor bar is currently present in [`Layout`].
    pub fn monitor_visible(&self) -> bool {
        self.layout.find_kind(DeckKind::Output).is_some()
    }

    /// Derive the context-deck `detail` cursor from [`Layout`].
    pub(super) fn sync_view(&mut self) {
        self.follow_selection();
        self.detail = self
            .context_object_spot()
            .map_or(Detail::None, |(_, deck)| Self::deck_detail(&deck));
    }

    /// Drop decks whose objects were deleted.
    pub(super) fn retain_decks(&mut self) {
        let project = self.doc.project();
        let exists = |deck: &Deck| match deck.target {
            Target::Song => true,
            Target::Node(id) => project.node(id).is_some(),
            Target::Sample {
                instrument,
                zone,
                module,
            } => project
                .instrument(instrument)
                .and_then(|i| i.rack.zone(zone))
                .and_then(|z| z.module(module))
                .is_some_and(|m| matches!(m.kind, ModuleKind::Sampler(_))),
            Target::Instrument(id) => project.instrument(id).is_some(),
            Target::Lane(id) => project.lane(id).is_some(),
            Target::Placement(id) => project.block(id, None).is_some(),
            Target::Section(id) => {
                project
                    .instances
                    .iter()
                    .any(|i| i.id == id && project.section(i.section).is_some())
                    || project.section(id).is_some()
            }
            Target::Channel(ChannelRef::Channel(id)) => {
                project.mixer.channels.iter().any(|c| c.id == id)
            }
            Target::Channel(_) => true,
            Target::Effect(id) => project
                .mixer
                .channels
                .iter()
                .flat_map(|c| &c.inserts)
                .chain(&project.mixer.master.inserts)
                .any(|d| d.id == id),
        };
        let layout = &mut self.layout;
        layout.retain(exists);
    }

    /// Whether a deck kind is shown, for views that adapt to their neighbours.
    pub fn deck_visible_kind(&self, kind: DeckKind) -> bool {
        self.layout.find_kind(kind).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{NodeBody, Project};
    use cadence_core::music::{NoteEvent, Pitch};

    fn test_app() -> App {
        App::new_in_memory(Project::demo(), PathBuf::from("decks_test.json")).unwrap()
    }

    #[test]
    fn trail_collapses_revisit_cycles_while_preserving_esc_back_navigation() {
        let mut app = test_app();
        let node_id = app.project().nodes[0].id;
        let node_name = app.project().nodes[0].display_name();
        app.apply(Action::SelectNode { node: node_id }).unwrap();

        for _ in 0..8 {
            app.go_to_deck(Deck::song(DeckKind::Mixer));
            app.go_to_deck(Deck::song(DeckKind::Graph));
            app.go_to_deck(Deck::new(DeckKind::Pattern, Target::Node(node_id)));
        }

        let trail = app.trail();
        assert_eq!(
            trail,
            vec!["ARRANGE".to_string(), format!("PATTERN {node_name}")],
            "revisit cycles must collapse back to the revisited crumb"
        );

        // Esc still unwinds back through the immediately preceding navigation steps.
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Graph));
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Mixer));
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
    }

    #[test]
    fn trail_bounds_long_distinct_chains_keeping_recent_crumbs() {
        let mut app = test_app();
        let mut created = Vec::new();
        for i in 1..=9 {
            let name = format!("Phrase {i}");
            app.apply(Action::CreateNode {
                name: Some(name.clone()),
                body: NodeBody::Notes {
                    length_steps: 1,
                    events: vec![NoteEvent::note(0, Pitch::degree(1))],
                },
            })
            .unwrap();
            let id = app
                .project()
                .nodes
                .iter()
                .find(|n| n.name_str() == Some(name.as_str()))
                .unwrap()
                .id;
            created.push((id, name));
        }

        for &(id, _) in &created {
            app.apply(Action::SelectNode { node: id }).unwrap();
        }

        let trail = app.trail();
        assert_eq!(trail.len(), MAX_TRAIL_CRUMBS);
        let expected: Vec<String> = created[created.len() - MAX_TRAIL_CRUMBS..]
            .iter()
            .map(|(_, name)| format!("PATTERN {name}"))
            .collect();
        assert_eq!(trail, expected);

        // Esc still returns to the immediately previous distinct node.
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.selected_node, Some(created[created.len() - 2].0));
    }
}
