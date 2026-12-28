//! Single-source-of-truth global cursor pie radial trees (`G` Go, `T` Transport,
//! `Z` Layout/Zoom, `V` Deck Lens/Sub-View, `Alt+Enter` Stage, Value Interpolation).
//!
//! Every pie is defined **once** as a `<= 8`-petal [`RadialRing`] tree using validated
//! stationary left-hand [`SafeTag`]s (`1..5`, `Q W E R T`, `A S D F G`, `Z X C V`).
//! Both Key-Hold + Mouse-Flick (`>= 18px` + `KeyUp`) and quick-tap `[tag]` selection
//! dispatch through this single tree with zero parallel prefix tables.

use super::{RadialCommand, RadialLeader, RadialPetal, RadialRing};
use crate::layout::DeckKind;
use crate::{App, ArrangeView, DevicesTab, GraphMode, RackTab, StageChoice};
use cadence_core::material::NodeType;
use cadence_core::params::ValueMode;

impl App {
    pub(super) fn tile_zoom_petal(&self, key: char) -> RadialPetal {
        let label = if self.layout().zoomed() {
            "Restore Split Tiles"
        } else {
            "Maximize Tile"
        };
        RadialPetal::action(key, label, RadialCommand::WindowZoomActive, None, false)
    }

    pub(crate) fn build_leader_radial_ring(&self, leader: RadialLeader) -> RadialRing {
        match leader {
            RadialLeader::Go => self.build_go_leader_ring(),
            RadialLeader::Transport => self.build_transport_leader_ring(),
            RadialLeader::Window => self.build_window_leader_ring(),
            RadialLeader::Lens => self.build_lens_leader_ring(),
            RadialLeader::Stage => self.build_stage_leader_ring(),
            RadialLeader::Interpolation => self.build_pattern_leader_ring(),
        }
    }

    fn build_go_leader_ring(&self) -> RadialRing {
        let more_decks = vec![
            RadialPetal::action(
                '1',
                DeckKind::Macros.lens_name(),
                RadialCommand::GoDeck(DeckKind::Macros),
                Some("M1..M8".into()),
                false,
            ),
            RadialPetal::action(
                '2',
                DeckKind::Graph.lens_name(),
                RadialCommand::GoDeck(DeckKind::Graph),
                Some("ROUTING".into()),
                false,
            ),
            RadialPetal::action(
                '3',
                DeckKind::Take.lens_name(),
                RadialCommand::GoDeck(DeckKind::Take),
                None,
                false,
            ),
            RadialPetal::action(
                '4',
                DeckKind::Midi.lens_name(),
                RadialCommand::GoDeck(DeckKind::Midi),
                Some("AUDIO/MIDI".into()),
                false,
            ),
            RadialPetal::action(
                '5',
                "Output Monitor",
                RadialCommand::ToggleOutputMonitor,
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                "Jam Mode",
                RadialCommand::EnterJam,
                Some("LIVE".into()),
                false,
            ),
            RadialPetal::action(
                's',
                "Follow Source",
                RadialCommand::FollowSource,
                None,
                false,
            ),
        ];

        let session_petals = vec![
            RadialPetal::action('f', "File Hub", RadialCommand::OpenFileHub, None, false),
            RadialPetal::action(
                's',
                "Sample Browser",
                RadialCommand::BrowseSamples,
                None,
                false,
            ),
            RadialPetal::action(
                'r',
                "Song Properties",
                RadialCommand::OpenSongProperties,
                None,
                false,
            ),
            RadialPetal::action('c', "Settings", RadialCommand::OpenSettings, None, false),
            RadialPetal::action(
                'd',
                "Links & Modulation",
                RadialCommand::OpenLinksMenu,
                None,
                false,
            ),
            RadialPetal::action('q', "Help Guide", RadialCommand::OpenHelp, None, false),
        ];

        let petals = vec![
            RadialPetal::action(
                '1',
                DeckKind::Arrange.lens_name(),
                RadialCommand::GoDeck(DeckKind::Arrange),
                None,
                false,
            ),
            RadialPetal::action(
                '2',
                DeckKind::Pattern.lens_name(),
                RadialCommand::GoDeck(DeckKind::Pattern),
                None,
                false,
            ),
            RadialPetal::action(
                '3',
                DeckKind::Rack.lens_name(),
                RadialCommand::GoDeck(DeckKind::Rack),
                None,
                false,
            ),
            RadialPetal::action(
                '4',
                DeckKind::Mixer.lens_name(),
                RadialCommand::GoDeck(DeckKind::Mixer),
                None,
                false,
            ),
            RadialPetal::action(
                '5',
                DeckKind::Sample.lens_name(),
                RadialCommand::GoDeck(DeckKind::Sample),
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                DeckKind::Bank.lens_name(),
                RadialCommand::GoDeck(DeckKind::Bank),
                None,
                false,
            ),
            RadialPetal::subring('e', "More Lenses", "MORE LENSES", more_decks),
            RadialPetal::subring('f', "Session & Files", "SESSION", session_petals),
        ];
        RadialRing::new("GO", Some("Lenses & Session".into()), petals)
    }

    fn build_transport_leader_ring(&self) -> RadialRing {
        let take_label = if self.session().takes().armed {
            "Disarm Take"
        } else {
            "Arm Take"
        };
        let rec_petals = vec![
            RadialPetal::action(
                't',
                take_label,
                RadialCommand::Transport(crate::TransportCommand::ToggleTakeArmed),
                None,
                false,
            ),
            RadialPetal::action(
                'r',
                "Record Audio",
                RadialCommand::Transport(crate::TransportCommand::ToggleAudioRecord),
                None,
                false,
            ),
            RadialPetal::action(
                'e',
                "Record Dialog…",
                RadialCommand::Transport(crate::TransportCommand::OpenRecordDialog),
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                "Input Monitor",
                RadialCommand::Transport(crate::TransportCommand::CycleInputMonitor),
                None,
                false,
            ),
            RadialPetal::action(
                'd',
                "Bounce…",
                RadialCommand::Transport(crate::TransportCommand::OpenBounceDialog),
                Some("WAV".into()),
                false,
            ),
        ];

        let cue_petals = vec![
            RadialPetal::action(
                'c',
                "Cue Cursor",
                RadialCommand::Transport(crate::TransportCommand::CueCursor { play: false }),
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                "Play from Cursor",
                RadialCommand::Transport(crate::TransportCommand::CueCursor { play: true }),
                None,
                false,
            ),
            RadialPetal::action(
                'r',
                "Restart Loop",
                RadialCommand::Transport(crate::TransportCommand::RestartLoop),
                None,
                false,
            ),
            RadialPetal::action(
                's',
                "Stop Transport",
                RadialCommand::Transport(crate::TransportCommand::Stop),
                None,
                false,
            ),
            RadialPetal::action(
                'x',
                "Cancel Pending",
                RadialCommand::Transport(crate::TransportCommand::CancelAllPending),
                None,
                false,
            ),
            RadialPetal::action(
                'e',
                "Edit Timing",
                RadialCommand::Transport(crate::TransportCommand::ToggleEditTiming),
                None,
                false,
            ),
            RadialPetal::action(
                'q',
                "Cycle Boundary…",
                RadialCommand::Transport(crate::TransportCommand::OpenCyclePicker),
                None,
                false,
            ),
            RadialPetal::action(
                'f',
                "Clear Clips",
                RadialCommand::Transport(crate::TransportCommand::ClearMeters),
                None,
                false,
            ),
        ];

        let petals = vec![
            RadialPetal::action(
                'w',
                "Follow Playhead",
                RadialCommand::Transport(crate::TransportCommand::ToggleFollow),
                None,
                false,
            ),
            RadialPetal::action(
                'e',
                "Loop Section",
                RadialCommand::Transport(crate::TransportCommand::LoopSection),
                None,
                false,
            ),
            RadialPetal::action(
                'x',
                "Clear Loop",
                RadialCommand::Transport(crate::TransportCommand::ClearLoop),
                None,
                false,
            ),
            RadialPetal::action(
                'g',
                "Cue Bar…",
                RadialCommand::Transport(crate::TransportCommand::CueBar),
                None,
                false,
            ),
            RadialPetal::action(
                'q',
                "Quantize Cycle",
                RadialCommand::Transport(crate::TransportCommand::CycleLaunchBoundary),
                None,
                false,
            ),
            RadialPetal::action(
                'd',
                "End Rule",
                RadialCommand::Transport(crate::TransportCommand::CycleEndRule),
                Some(self.end_rule().label().into()),
                false,
            ),
            RadialPetal::subring('r', "Record & Bounce", "RECORD", rec_petals),
            RadialPetal::subring('s', "Cue & Pending", "CUE", cue_petals),
        ];
        RadialRing::new("TRANSPORT", Some("Playback, Loop & Record".into()), petals)
    }

    fn build_window_leader_ring(&self) -> RadialRing {
        let zoom_petals = vec![
            RadialPetal::action(
                'w',
                "Zoom View In",
                RadialCommand::WindowZoomView(1),
                None,
                false,
            ),
            RadialPetal::action(
                's',
                "Zoom View Out",
                RadialCommand::WindowZoomView(-1),
                None,
                false,
            ),
            RadialPetal::action(
                'f',
                "Fit / Reset Zoom",
                RadialCommand::WindowZoomViewReset,
                None,
                false,
            ),
        ];

        let layout_petals = crate::layout::WorkspacePreset::ALL
            .into_iter()
            .map(|preset| {
                let index = preset.index();
                RadialPetal::action(
                    char::from(b'0' + index),
                    preset.label(),
                    RadialCommand::WindowLayoutPreset(index),
                    None,
                    false,
                )
            })
            .collect();

        let petals = vec![
            self.tile_zoom_petal('z'),
            RadialPetal::action(
                'w',
                if self.layout().focused_tile().is_some_and(|tile| tile.pinned) {
                    "Unpin Tile"
                } else {
                    "Pin Tile"
                },
                RadialCommand::WindowTogglePin,
                None,
                false,
            ),
            RadialPetal::action(
                'e',
                "Next Tile",
                RadialCommand::WindowCycleFocus,
                Some("TAB".into()),
                false,
            ),
            RadialPetal::action(
                'x',
                "Close Tile",
                RadialCommand::WindowCloseDeck,
                None,
                false,
            ),
            RadialPetal::action(
                's',
                "Only This Tile",
                RadialCommand::WindowOnlyDeck,
                None,
                false,
            ),
            RadialPetal::action(
                'f',
                "Reset View Zoom",
                RadialCommand::WindowZoomViewReset,
                None,
                false,
            ),
            RadialPetal::subring('r', "View Zoom", "VIEW ZOOM", zoom_petals),
            RadialPetal::subring('d', "Layout Presets", "PRESETS", layout_petals),
        ];
        RadialRing::new("LAYOUT", Some("Tiles, Presets & Zoom".into()), petals)
    }

    fn build_lens_leader_ring(&self) -> RadialRing {
        let active_deck = self.focused_deck_kind().unwrap_or(DeckKind::Arrange);
        match active_deck {
            DeckKind::Rack => {
                let cur = self.rack_ui().tab;
                let petals = vec![
                    RadialPetal::action(
                        'w',
                        "Panel",
                        RadialCommand::SetRackTab(RackTab::Panel),
                        (cur == RackTab::Panel).then(|| "ACTIVE".into()),
                        false,
                    ),
                    RadialPetal::action(
                        'e',
                        "Patchbay",
                        RadialCommand::SetRackTab(RackTab::Patchbay),
                        (cur == RackTab::Patchbay).then(|| "ACTIVE".into()),
                        false,
                    ),
                    RadialPetal::action(
                        'r',
                        "Zones",
                        RadialCommand::SetRackTab(RackTab::Zones),
                        (cur == RackTab::Zones).then(|| "ACTIVE".into()),
                        false,
                    ),
                ];
                RadialRing::new(
                    format!("LENS · {}", active_deck.label()),
                    Some("Sound Rack Sub-View".into()),
                    petals,
                )
            }
            DeckKind::Arrange => {
                let cur = self.workspace().arrange().view;
                let petals = vec![
                    RadialPetal::action(
                        'w',
                        "Placements",
                        RadialCommand::SetArrangeView(ArrangeView::Placements),
                        (cur == ArrangeView::Placements).then(|| "ACTIVE".into()),
                        false,
                    ),
                    RadialPetal::action(
                        'e',
                        "Evaluated Overview",
                        RadialCommand::SetArrangeView(ArrangeView::Overview),
                        (cur == ArrangeView::Overview).then(|| "ACTIVE".into()),
                        false,
                    ),
                    RadialPetal::action(
                        'r',
                        "Lane Roll",
                        RadialCommand::SetArrangeView(ArrangeView::Roll),
                        (cur == ArrangeView::Roll).then(|| "ACTIVE".into()),
                        false,
                    ),
                ];
                RadialRing::new(
                    format!("LENS · {}", active_deck.label()),
                    Some("Timeline Sub-View".into()),
                    petals,
                )
            }
            DeckKind::Graph => {
                let cur = self.workspace().graph().mode();
                let petals = vec![
                    RadialPetal::action(
                        'w',
                        "Signal Graph",
                        RadialCommand::SetGraphMode(GraphMode::Signal),
                        (cur == GraphMode::Signal).then(|| "ACTIVE".into()),
                        false,
                    ),
                    RadialPetal::action(
                        'e',
                        "Composition Graph",
                        RadialCommand::SetGraphMode(GraphMode::Composition),
                        (cur == GraphMode::Composition).then(|| "ACTIVE".into()),
                        false,
                    ),
                ];
                RadialRing::new(
                    format!("LENS · {}", active_deck.label()),
                    Some("Routing vs. Material".into()),
                    petals,
                )
            }
            DeckKind::Bank | DeckKind::Sample => {
                let is_sample = active_deck == DeckKind::Sample;
                let petals = vec![
                    RadialPetal::action(
                        'w',
                        "Bank Launch",
                        RadialCommand::GoDeck(DeckKind::Bank),
                        (!is_sample).then(|| "ACTIVE".into()),
                        false,
                    ),
                    RadialPetal::action(
                        'r',
                        "Sample Waveform",
                        RadialCommand::GoDeck(DeckKind::Sample),
                        is_sample.then(|| "ACTIVE".into()),
                        false,
                    ),
                ];
                RadialRing::new(
                    format!("LENS · {}", active_deck.label()),
                    Some("Switch lens".into()),
                    petals,
                )
            }
            DeckKind::Midi => {
                let cur = self.capture().devices().tab;
                let petals = vec![
                    RadialPetal::action(
                        'w',
                        "Audio I/O",
                        RadialCommand::SetDevicesTab(DevicesTab::Audio),
                        (cur == DevicesTab::Audio).then(|| "ACTIVE".into()),
                        false,
                    ),
                    RadialPetal::action(
                        'e',
                        "MIDI Setup",
                        RadialCommand::SetDevicesTab(DevicesTab::Midi),
                        (cur == DevicesTab::Midi).then(|| "ACTIVE".into()),
                        false,
                    ),
                ];
                RadialRing::new(
                    format!("LENS · {}", active_deck.label()),
                    Some("Hardware Sub-View".into()),
                    petals,
                )
            }
            DeckKind::Pattern => self.build_pattern_leader_ring(),
            other => {
                let petals = vec![
                    RadialPetal::action(
                        'w',
                        "Fit / Frame Zoom",
                        RadialCommand::ResetDeckZoom { deck: other },
                        None,
                        false,
                    ),
                    self.tile_zoom_petal('e'),
                    RadialPetal::action(
                        'r',
                        "Signal Graph",
                        RadialCommand::GoDeck(DeckKind::Graph),
                        None,
                        false,
                    ),
                ];
                RadialRing::new("LENS", Some("Deck View Options".into()), petals)
            }
        }
    }

    pub(super) fn next_pattern_scope(&self) -> Option<crate::EditScope> {
        use crate::EditScope;
        match self.workspace().pattern_scope() {
            EditScope::Placement(_) => Some(EditScope::Definition),
            EditScope::Definition => self
                .available_pattern_placement(
                    self.selected_node()?,
                    EditScope::Definition,
                    self.workspace().material_state(),
                )
                .map(EditScope::Placement),
        }
    }

    fn build_pattern_leader_ring(&self) -> RadialRing {
        let mut petals = Vec::new();
        if let Some(node) = self.selected_node_object() {
            if crate::value_editor::editable_value_mode(&node.body).is_some() {
                return self.build_interpolation_leader_ring();
            }
            if self.project().node_type(node.id).ok() == Some(NodeType::Notes) {
                if self.normal_scope() == crate::commands::NormalScope::PatternNotes {
                    petals.push(RadialPetal::action(
                        'w',
                        "Phrase Bloom Halo",
                        RadialCommand::TogglePhraseBloom,
                        self.workspace().bloom().active().then(|| "ON".into()),
                        false,
                    ));
                }
                petals.push(RadialPetal::action(
                    'e',
                    "Sibling Ghosts",
                    RadialCommand::TogglePatternGhosts,
                    self.workspace()
                        .bloom()
                        .ghosts_visible()
                        .then(|| "ON".into()),
                    false,
                ));
                if let Some(next) = self.next_pattern_scope() {
                    let (label, badge) = match next {
                        crate::EditScope::Definition => ("Shared Definition", "LOCAL"),
                        crate::EditScope::Placement(_) => ("Exceptions", "DEF"),
                    };
                    petals.push(RadialPetal::action(
                        'r',
                        label,
                        RadialCommand::TogglePatternEditScope,
                        Some(badge.into()),
                        false,
                    ));
                }
            }
        }
        if petals.is_empty() {
            petals.push(RadialPetal::action(
                'z',
                "Reset Zoom",
                RadialCommand::ResetDeckZoom {
                    deck: DeckKind::Pattern,
                },
                None,
                false,
            ));
            petals.push(self.tile_zoom_petal('f'));
        }
        RadialRing::new(
            format!("LENS · {}", DeckKind::Pattern.label()),
            None,
            petals,
        )
    }

    fn build_stage_leader_ring(&self) -> RadialRing {
        let count = self.session().staging().map_or(0, <[_]>::len);
        let petals = vec![
            RadialPetal::action(
                'f',
                "Fire on Boundary",
                RadialCommand::FinishStaging(StageChoice::Fire),
                Some("ENTER".into()),
                false,
            ),
            RadialPetal::action(
                'x',
                "Discard Staged",
                RadialCommand::FinishStaging(StageChoice::Discard),
                None,
                true,
            ),
        ];
        RadialRing::new("STAGE", Some(format!("{count} staged change(s)")), petals)
    }

    fn build_interpolation_leader_ring(&self) -> RadialRing {
        let petals = vec![
            RadialPetal::action(
                'w',
                "Hold Steps",
                RadialCommand::SetValueInterpolation(Some(ValueMode::Hold)),
                Some("STEP".into()),
                false,
            ),
            RadialPetal::action(
                'e',
                "Linear Ramp",
                RadialCommand::SetValueInterpolation(Some(ValueMode::Ramp)),
                Some("SMOOTH".into()),
                false,
            ),
            RadialPetal::action(
                'r',
                "Toggle Hold / Ramp",
                RadialCommand::SetValueInterpolation(None),
                None,
                false,
            ),
        ];
        RadialRing::new(
            "LENS · VALUES",
            Some("Value Curve Interpolation".into()),
            petals,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Action, EditScope, NodeBody, Project, RadialPetalKind, RadialTarget, ValuePoint, ValueUnit,
    };
    use cadence_core::material::MAX_LITERAL_STEPS;

    fn pattern(body: NodeBody) -> App {
        let mut app = App::new_in_memory(Project::empty(), "composition.json".into()).unwrap();
        app.apply(Action::CreateNode {
            name: Some("Phrase".into()),
            body,
        })
        .unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        app
    }

    fn tags(app: &mut App, keys: &[&str]) -> String {
        app.press_keys(keys.iter().copied()).unwrap();
        let ring = app.radial().unwrap().active_ring().unwrap();
        let tags = ring.petals.iter().filter_map(|petal| petal.tag).collect();
        app.close_radial();
        tags
    }

    fn curve(unit: ValueUnit, period: usize) -> NodeBody {
        NodeBody::Values {
            unit,
            period: period as u32,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.0,
            }],
        }
    }

    #[test]
    fn every_branch_preset_offered_for_a_source_produces_a_valid_child() {
        for (body, expected) in [
            (
                NodeBody::Notes {
                    length_steps: 8,
                    events: vec![],
                },
                "12345wer",
            ),
            (
                NodeBody::Rhythm {
                    steps: vec![true, false],
                },
                "25w",
            ),
            (curve(ValueUnit::Degrees, 8), "2w"),
            (curve(ValueUnit::Normalized, 8), "2w"),
        ] {
            let mut app = pattern(body);
            let node_id = app.selected_node().unwrap();
            let ring = app.build_radial_ring(RadialTarget::BranchPattern {
                tile: None,
                node_id,
            });
            assert_eq!(
                ring.petals.iter().filter_map(|p| p.tag).collect::<String>(),
                expected
            );
            for petal in ring.petals {
                let RadialPetalKind::Action { command, .. } = petal.kind else {
                    panic!()
                };
                app.execute_radial_command(command).unwrap();
                assert_eq!(
                    app.selected_node_object().unwrap().body.main_source(),
                    Some(node_id)
                );
            }
        }
    }

    #[test]
    fn pattern_and_lens_commands_follow_curve_units_point_count_and_period() {
        let mut degrees = pattern(curve(ValueUnit::Degrees, 1));
        assert_eq!(tags(&mut degrees, &["q", "c"]), "2w");
        assert!(!tags(&mut degrees, &["q", "t"]).contains('v'));
        assert!(!tags(&mut degrees, &["q", "f"]).contains('c'));
        assert!(!tags(&mut degrees, &["q"]).contains(['1', '2', 'a', 'x']));
        assert!(!tags(&mut degrees, &["v"]).contains(['w', 'e', 'r']));
        let mut values = pattern(curve(ValueUnit::Normalized, MAX_LITERAL_STEPS));
        assert!(!tags(&mut values, &["q", "t"]).contains('d'));
        assert!(!tags(&mut values, &["q", "f"]).contains('c'));
        assert_eq!(tags(&mut values, &["v"]), "wer");
        values.press_keys(["v", "r"]).unwrap();
        assert_eq!(values.value_cursor().unwrap().mode, ValueMode::Ramp);
    }

    #[test]
    fn rhythm_menu_edits_hits_and_never_offers_note_tools() {
        let mut app = pattern(NodeBody::Rhythm {
            steps: vec![true, false],
        });
        assert_eq!(tags(&mut app, &["q", "c"]), "25w");
        assert!(!tags(&mut app, &["v"]).contains(['w', 'e', 'r']));
        app.press_keys(["q", "f", "c"]).unwrap();
        assert!(!tags(&mut app, &["q"]).contains('d'));
        assert!(!tags(&mut app, &["q", "f"]).contains('c'));
        app.apply(Action::Undo).unwrap();
        assert!(tags(&mut app, &["q"]).contains('d'));
    }

    #[test]
    fn placement_exceptions_require_an_occurrence_and_return_to_the_shared_definition() {
        let mut detached = pattern(NodeBody::Notes {
            length_steps: 8,
            events: vec![],
        });
        assert_eq!(tags(&mut detached, &["v"]), "we");
        let mut app = App::new_in_memory(Project::demo(), "score.json".into()).unwrap();
        let id = app.project().lanes[0].placements[0].id;
        app.apply_open_local_scope(Some(id)).unwrap();
        app.press_keys(["v", "r"]).unwrap();
        assert_eq!(app.workspace().pattern_scope(), EditScope::Definition);
        app.press_keys(["v", "r"]).unwrap();
        assert_eq!(app.workspace().pattern_scope(), EditScope::Placement(id));
    }
}
