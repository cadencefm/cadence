//! Prefix modes (`Mode::Go`, `Mode::Transport`, `Mode::Window`) and shared docked-deck focus.
use super::*;

impl App {
    pub(super) fn handle_transport_prefix(&mut self, key: KeyEvent) -> Result<Outcome> {
        if key.kind == KeyEventKind::Repeat {
            return Ok(Outcome::default());
        }
        self.input.mode = Mode::Normal;
        let Some(verb) = crate::keymap::resolve_transport_prefix(key.code) else {
            self.status = "Transport cancelled · t shows actions".into();
            return Ok(Outcome::default());
        };
        use crate::keymap::TransportVerb;
        match verb {
            TransportVerb::ToggleFollow => self.apply(Action::ToggleFollow),
            TransportVerb::CueBar => self.begin_cue_bar_value_input(),
            TransportVerb::LoopSection => self.loop_section_at_cursor(),
            TransportVerb::ClearLoop => self.apply(Action::ClearLoop),
            TransportVerb::CancelAllPending => self.apply(Action::CancelPending { all: true }),
            TransportVerb::Stop => self.apply(Action::Stop),
            TransportVerb::CycleEndRule => self.apply(Action::SetEndRule {
                rule: self.end_rule().next(),
            }),
            TransportVerb::ToggleTakeArmed => self.apply(Action::ToggleTakeArmed),
            TransportVerb::RestartLoop => self.apply(Action::RestartLoop),
            TransportVerb::ToggleAudioRecord => self.apply(Action::ToggleAudioRecord),
            TransportVerb::OpenRecordDialog => self.open_record_dialog(),
            TransportVerb::CycleInputMonitor => self.apply(Action::CycleInputMonitor),
            TransportVerb::CueCursor => self.apply(Action::CueSelection { play: false }),
            TransportVerb::ClearMeters => self.apply(Action::ClearMeters { channel: None }),
            TransportVerb::PlayCursor => self.apply(Action::CueSelection { play: true }),
            TransportVerb::OpenBounceDialog => self.open_bounce_dialog(),
            TransportVerb::CycleLaunchBoundary => self.cycle_launch_boundary(1),
            TransportVerb::OpenCyclePicker => self.open_cycle_boundary_picker(),
            TransportVerb::ToggleEditTiming => self.toggle_edit_timing(),
        }
    }

    pub(super) fn handle_window_prefix(&mut self, key: KeyEvent) -> Result<Outcome> {
        self.input.mode = Mode::Normal;
        let Some(verb) = crate::keymap::resolve_window_prefix(key.code) else {
            self.status = "Deck action cancelled · z shows choices".into();
            return Ok(Outcome::default());
        };
        use crate::keymap::WindowVerb;
        match verb {
            WindowVerb::CycleFocus => self.cycle_focus(),
            WindowVerb::ZoomActive => self.zoom_active(),
            WindowVerb::TogglePin => self.toggle_deck_pin()?,
            WindowVerb::CloseDeck => self.close_deck()?,
            WindowVerb::OnlyDeck => self.only_deck(),
            WindowVerb::FocusLeft => self.move_deck_focus(layout::Direction::Left),
            WindowVerb::FocusDown => self.move_deck_focus(layout::Direction::Down),
            WindowVerb::FocusUp => self.move_deck_focus(layout::Direction::Up),
            WindowVerb::FocusRight => self.move_deck_focus(layout::Direction::Right),
            WindowVerb::ZoomViewIn => self.zoom_view(1),
            WindowVerb::ZoomViewOut => self.zoom_view(-1),
            WindowVerb::ZoomViewReset => self.zoom_view_reset(),
            WindowVerb::LayoutPreset(preset) => self.apply_layout_preset(preset),
        }
        Ok(Outcome::default())
    }

    /// Single source of truth for opening any of the 10 docked workspace decks
    /// (shared by `g<deck>` prefix and unshifted `Ctrl+<deck>` direct chords).
    pub(crate) fn focus_docked_deck(&mut self, deck: layout::DeckKind) -> Result<Outcome> {
        match deck {
            layout::DeckKind::Output => {
                return self.apply(Action::SetMonitor {
                    visible: !self.view_state.monitor_visible,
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
                self.view_state.bank_mode = BankMode::Parts;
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
                    let bars = take.steps().div_ceil(16).max(1) as usize;
                    self.takes.cursor_bar = self.takes.cursor_bar.min(bars - 1);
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
                    .context("Select a part or instrument")?;
                self.open_instrument(id)?;
            }
            _ => {}
        }
        self.normalize_focus();
        Ok(Outcome::default())
    }

    pub(super) fn handle_go_prefix(&mut self, key: KeyEvent) -> Result<Outcome> {
        self.input.mode = Mode::Normal;
        let Some(verb) = crate::keymap::resolve_go_prefix(key.code) else {
            self.normalize_focus();
            return Ok(Outcome::default());
        };
        use crate::keymap::GoVerb;
        match verb {
            GoVerb::Deck(deck) => return self.focus_docked_deck(deck),
            GoVerb::EnterJam => return Ok(self.enter_jam()),
            GoVerb::FileHub => {
                self.open_file_hub(FileHubTab::Quick);
                return Ok(Outcome::default());
            }
            GoVerb::LinksMenu => return self.open_focused_links_menu(),
            GoVerb::SongProperties => {
                self.open_song_properties(song_props::SongPropRow::Title, false);
                return Ok(Outcome::default());
            }
            GoVerb::Settings => {
                self.open_settings_overlay();
                return Ok(Outcome::default());
            }
            GoVerb::BrowseSamples => return self.browse_samples(),
            GoVerb::FollowSource => {
                // From a Filter Effect deck (or a Pattern link row inside Detail::Effect), jump directly
                // to the linked pattern; from a derived Pattern deck, open the selected source chip;
                // elsewhere, open the selected material's definition.
                if self.deck_focused() {
                    if let Detail::Effect(dev_id) = self.detail {
                        if let Some(
                            &ControlTarget::Pattern(pid)
                            | &ControlTarget::ModulationLink { pattern: pid, .. },
                        ) = self
                            .control_descriptors()
                            .get(self.control_cursor)
                            .map(|c| &c.target)
                        {
                            self.select_pattern(pid)?;
                            self.normalize_focus();
                            return Ok(Outcome::default());
                        }
                        if let Some((_, dev)) = self.effect(dev_id) {
                            if let cadence_core::mixer::EffectKind::Filter(fp) = dev.kind {
                                if let Some(pid) = fp.env_pattern_id {
                                    self.select_pattern(pid)?;
                                    self.normalize_focus();
                                    return Ok(Outcome::default());
                                }
                                if matches!(
                                    self.control_descriptors()
                                        .get(self.control_cursor)
                                        .map(|c| &c.target),
                                    Some(ControlTarget::FilterEnvSource(_))
                                ) {
                                    self.status = "Filter uses Groove Bank · Enter picks a pattern · f forks groove"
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
                    .then(|| self.selected_pattern_object())
                    .flatten()
                    .and_then(|p| {
                        let sources = p.kind.sources();
                        if sources.is_empty() {
                            None
                        } else {
                            let idx = self.source_cursor.min(sources.len() - 1);
                            sources.get(idx).copied()
                        }
                    });
                let id = source
                    .or(self.selected_pattern)
                    .context("Select material")?;
                self.select_pattern(id)?;
            }
            GoVerb::EdgeStart => self.navigate_edge(false),
            GoVerb::EdgeEnd => self.navigate_edge(true),
        }
        self.normalize_focus();
        Ok(Outcome::default())
    }
}
