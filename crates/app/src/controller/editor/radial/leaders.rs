//! Single-source-of-truth global cursor pie radial trees (`G` Go, `T` Transport,
//! `Z` Layout/Zoom, `V` Deck Lens/Sub-View, `Alt+Enter` Stage, Value Interpolation).
//!
//! Every pie is defined **once** as a `<= 8`-petal [`RadialRing`] tree using validated
//! stationary left-hand [`SafeTag`]s (`1..5`, `Q W E R T`, `A S D F G`, `Z X C V`).
//! Both Key-Hold + Mouse-Flick (`>= 18px` + `KeyUp`) and quick-tap `[tag]` selection
//! dispatch through this single tree with zero parallel prefix tables.

use super::{RadialCommand, RadialLeader, RadialPetal, RadialRing};
use crate::commands::performance::LiveVerb;
use crate::layout::DeckKind;
use crate::{ArrangeView, DevicesTab, GraphMode, RackTab, StageChoice};
use crate::{StudioCommand, TransportCommand as Transport};
use cadence_core::material::NodeType;
use cadence_core::params::ValueMode;

impl super::Menu<'_> {
    pub(super) fn reset_zoom_petal(&self, key: char, deck: DeckKind) -> RadialPetal {
        let target = crate::pointer::ViewportTarget::tile(self.workspace.layout().focus(), deck);
        RadialPetal::action(key, "Reset Zoom", RadialCommand::ResetDeckZoom { target })
    }

    pub(super) fn tile_zoom_petal(&self, key: char) -> RadialPetal {
        let label = if self.workspace.layout().zoomed() {
            "Restore Split Tiles"
        } else {
            "Maximize Tile"
        };
        RadialPetal::action(key, label, StudioCommand::ToggleZoom)
    }

    pub fn build_leader_radial_ring(&self, leader: RadialLeader) -> RadialRing {
        match leader {
            RadialLeader::Go => self.build_go_leader_ring(),
            RadialLeader::Transport => self.build_transport_leader_ring(),
            RadialLeader::Window => self.build_window_leader_ring(),
            RadialLeader::Lens => self.build_lens_leader_ring(),
            RadialLeader::Stage => Self::build_stage_leader_ring(),
            RadialLeader::Interpolation => self.build_pattern_leader_ring(),
        }
    }

    fn build_go_leader_ring(&self) -> RadialRing {
        let lens = |key, kind: DeckKind, badge: Option<&str>| {
            RadialPetal::action_with_badge(
                key,
                kind.lens_name(),
                StudioCommand::GoDeck(kind),
                badge.map(str::to_owned),
            )
        };
        let more_decks = vec![
            lens('1', DeckKind::Macros, Some("M1..M8")),
            lens('2', DeckKind::Graph, Some("ROUTING")),
            lens('3', DeckKind::Take, None),
            lens('4', DeckKind::Midi, Some("AUDIO/MIDI")),
            RadialPetal::action('5', "Output Monitor", StudioCommand::ToggleOutputMonitor),
            RadialPetal::action_with_badge(
                'w',
                "Jam Mode",
                RadialCommand::EnterJam,
                Some("LIVE".into()),
            ),
            RadialPetal::action('s', "Follow Source", RadialCommand::FollowSource),
        ];

        let session_petals = vec![
            RadialPetal::action(
                'f',
                "File Hub",
                StudioCommand::file_tab(crate::FileHubTab::Quick),
            ),
            RadialPetal::action('s', "Sample Browser", StudioCommand::BrowseSamples),
            RadialPetal::action('r', "Song Properties", StudioCommand::SONG_PROPERTIES),
            RadialPetal::action('c', "Settings", StudioCommand::OpenSettings),
            RadialPetal::action('d', "Links & Modulation", RadialCommand::OpenLinksMenu),
            RadialPetal::action('q', "Help Guide", StudioCommand::HELP),
        ];

        let mut petals: Vec<_> = crate::commands::direct_lenses()
            .map(|(key, kind)| lens(key, kind, None))
            .collect();
        petals.extend([
            lens('w', DeckKind::Bank, None),
            RadialPetal::subring('e', "More Lenses", "MORE LENSES", more_decks),
            RadialPetal::subring('f', "Session & Files", "SESSION", session_petals),
        ]);
        RadialRing::new("GO", Some("Lenses & Session".into()), petals)
    }

    fn build_transport_leader_ring(&self) -> RadialRing {
        let arm_take = !self.playback.takes().is_armed();
        let take_label = if arm_take { "Arm Take" } else { "Disarm Take" };
        let command = |tag, label: &str, action: Transport| RadialPetal::action(tag, label, action);
        let rec_petals = vec![
            command('t', take_label, Transport::SetTakeArmed(arm_take)),
            command('r', "Record Audio", Transport::ToggleAudioRecord),
            command('e', "Record Dialog…", Transport::OpenRecordDialog),
            command('w', "Input Monitor", Transport::CycleInputMonitor),
            RadialPetal::action_with_badge(
                'd',
                "Bounce…",
                Transport::OpenBounceDialog,
                Some("WAV".into()),
            ),
        ];
        let cue_petals = vec![
            command('c', "Cue Cursor", Transport::CueCursor { play: false }),
            command('w', "Play from Cursor", Transport::CueCursor { play: true }),
            command('r', "Restart Loop", Transport::RestartLoop),
            command('s', "Stop Transport", Transport::Stop),
            command('x', "Cancel Pending", Transport::CancelAllPending),
            command('e', "Edit Timing", Transport::ToggleEditTiming),
            command('q', "Cycle Boundary…", Transport::OpenCyclePicker),
            command('f', "Clear Clips", Transport::ClearMeters),
        ];
        let petals = vec![
            command('w', "Follow Playhead", Transport::ToggleFollow),
            command('e', "Loop Section", Transport::LoopSection),
            command('x', "Clear Loop", Transport::ClearLoop),
            command('g', "Cue Bar…", Transport::CueBar),
            command('q', "Quantize Cycle", Transport::CycleLaunchBoundary),
            RadialPetal::action_with_badge(
                'd',
                "End Rule",
                Transport::CycleEndRule,
                Some(self.playback.end_rule().label().into()),
            ),
            RadialPetal::subring('r', "Record & Bounce", "RECORD", rec_petals),
            RadialPetal::subring('s', "Cue & Pending", "CUE", cue_petals),
        ];
        RadialRing::new("TRANSPORT", Some("Playback, Loop & Record".into()), petals)
    }

    fn build_window_leader_ring(&self) -> RadialRing {
        let zoom_petals = vec![
            RadialPetal::action('w', "Zoom View In", StudioCommand::ZoomViewIn),
            RadialPetal::action('s', "Zoom View Out", StudioCommand::ZoomViewOut),
            RadialPetal::action('f', "Reset View Zoom", StudioCommand::ZoomViewReset),
        ];

        let layout_petals = crate::layout::WorkspacePreset::ALL
            .into_iter()
            .map(|preset| {
                let index = preset.index();
                RadialPetal::action(
                    char::from(b'0' + index),
                    preset.label(),
                    StudioCommand::LayoutPreset(index),
                )
            })
            .collect();

        let petals = vec![
            self.tile_zoom_petal('z'),
            RadialPetal::action(
                'w',
                if self
                    .workspace
                    .layout()
                    .focused_tile()
                    .is_some_and(|tile| tile.pinned)
                {
                    "Unpin Tile"
                } else {
                    "Pin Tile"
                },
                RadialCommand::WindowTogglePin,
            ),
            RadialPetal::action_with_badge(
                'e',
                "Next Tile",
                RadialCommand::WindowCycleFocus,
                Some("TAB".into()),
            ),
            RadialPetal::action('x', "Close Tile", RadialCommand::WindowCloseDeck),
            RadialPetal::action('s', "Only This Tile", RadialCommand::WindowOnlyDeck),
            RadialPetal::action('f', "Reset View Zoom", StudioCommand::ZoomViewReset),
            RadialPetal::subring('r', "View Zoom", "VIEW ZOOM", zoom_petals),
            RadialPetal::subring('d', "Layout Presets", "PRESETS", layout_petals),
        ];
        RadialRing::new("LAYOUT", Some("Tiles, Presets & Zoom".into()), petals)
    }

    fn build_lens_leader_ring(&self) -> RadialRing {
        let active_deck = self
            .workspace
            .focused_deck_kind()
            .unwrap_or(DeckKind::Arrange);
        match active_deck {
            DeckKind::Rack => {
                let cur = self.workspace.rack_ui().tab;
                let petals = vec![
                    RadialPetal::action_with_badge(
                        'w',
                        "Panel",
                        StudioCommand::SetRackTab(RackTab::Panel),
                        (cur == RackTab::Panel).then(|| "ACTIVE".into()),
                    ),
                    RadialPetal::action_with_badge(
                        'e',
                        "Patchbay",
                        StudioCommand::SetRackTab(RackTab::Patchbay),
                        (cur == RackTab::Patchbay).then(|| "ACTIVE".into()),
                    ),
                    RadialPetal::action_with_badge(
                        'r',
                        "Zones",
                        StudioCommand::SetRackTab(RackTab::Zones),
                        (cur == RackTab::Zones).then(|| "ACTIVE".into()),
                    ),
                ];
                RadialRing::new(
                    format!("LENS · {}", active_deck.label()),
                    Some("Sound Rack Sub-View".into()),
                    petals,
                )
            }
            DeckKind::Arrange => {
                let cur = self.workspace.arrange().view;
                let petals = vec![
                    RadialPetal::action_with_badge(
                        'w',
                        "Placements",
                        RadialCommand::SetArrangeView(ArrangeView::Placements),
                        (cur == ArrangeView::Placements).then(|| "ACTIVE".into()),
                    ),
                    RadialPetal::action_with_badge(
                        'e',
                        "Evaluated Overview",
                        RadialCommand::SetArrangeView(ArrangeView::Overview),
                        (cur == ArrangeView::Overview).then(|| "ACTIVE".into()),
                    ),
                    RadialPetal::action_with_badge(
                        'r',
                        "Lane Roll",
                        RadialCommand::SetArrangeView(ArrangeView::Roll),
                        (cur == ArrangeView::Roll).then(|| "ACTIVE".into()),
                    ),
                ];
                RadialRing::new(
                    format!("LENS · {}", active_deck.label()),
                    Some("Timeline Sub-View".into()),
                    petals,
                )
            }
            DeckKind::Graph => {
                let cur = self.workspace.graph().mode();
                let petals = vec![
                    RadialPetal::action_with_badge(
                        'w',
                        "Signal Graph",
                        StudioCommand::SetGraphMode(GraphMode::Signal),
                        (cur == GraphMode::Signal).then(|| "ACTIVE".into()),
                    ),
                    RadialPetal::action_with_badge(
                        'e',
                        "Composition Graph",
                        StudioCommand::SetGraphMode(GraphMode::Composition),
                        (cur == GraphMode::Composition).then(|| "ACTIVE".into()),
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
                    RadialPetal::action_with_badge(
                        'w',
                        "Bank Launch",
                        StudioCommand::GoDeck(DeckKind::Bank),
                        (!is_sample).then(|| "ACTIVE".into()),
                    ),
                    RadialPetal::action_with_badge(
                        'r',
                        "Sample Waveform",
                        StudioCommand::GoDeck(DeckKind::Sample),
                        is_sample.then(|| "ACTIVE".into()),
                    ),
                ];
                RadialRing::new(
                    format!("LENS · {}", active_deck.label()),
                    Some("Switch lens".into()),
                    petals,
                )
            }
            DeckKind::Midi => {
                let cur = self.capture.devices().tab;
                let petals = vec![
                    RadialPetal::action_with_badge(
                        'w',
                        "Audio I/O",
                        StudioCommand::SetDevicesTab(DevicesTab::Audio),
                        (cur == DevicesTab::Audio).then(|| "ACTIVE".into()),
                    ),
                    RadialPetal::action_with_badge(
                        'e',
                        "MIDI Setup",
                        StudioCommand::SetDevicesTab(DevicesTab::Midi),
                        (cur == DevicesTab::Midi).then(|| "ACTIVE".into()),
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
                    self.reset_zoom_petal('w', other),
                    self.tile_zoom_petal('e'),
                    RadialPetal::action(
                        'r',
                        "Signal Graph",
                        StudioCommand::GoDeck(DeckKind::Graph),
                    ),
                ];
                RadialRing::new("LENS", Some("Deck View Options".into()), petals)
            }
        }
    }

    fn build_pattern_leader_ring(&self) -> RadialRing {
        let mut petals = Vec::new();
        if let Some(node) = self
            .workspace
            .selection()
            .node()
            .and_then(|id| self.project.node(id))
        {
            if crate::value_editor::editable_value_mode(&node.body).is_some() {
                return self.build_interpolation_leader_ring();
            }
            if self.project.node_type(node.id).ok() == Some(NodeType::Notes) {
                if self.bindings.scope == crate::commands::NormalScope::PatternNotes {
                    petals.push(RadialPetal::action_with_badge(
                        'w',
                        "Phrase Bloom Halo",
                        RadialCommand::TogglePhraseBloom,
                        self.workspace.bloom().active().then(|| "ON".into()),
                    ));
                }
                petals.push(RadialPetal::action_with_badge(
                    'e',
                    "Sibling Ghosts",
                    RadialCommand::TogglePatternGhosts,
                    self.workspace.bloom().ghosts_visible().then(|| "ON".into()),
                ));
                if let Some(next) = self.workspace.next_pattern_scope(self.project) {
                    let (label, badge) = match next {
                        crate::EditScope::Definition => ("Shared Definition", "LOCAL"),
                        crate::EditScope::Placement(_) => ("Exceptions", "DEF"),
                    };
                    petals.push(RadialPetal::action_with_badge(
                        'r',
                        label,
                        RadialCommand::TogglePatternEditScope,
                        Some(badge.into()),
                    ));
                }
            }
        }
        if petals.is_empty() {
            petals.push(self.reset_zoom_petal('z', DeckKind::Pattern));
            petals.push(self.tile_zoom_petal('f'));
        }
        RadialRing::new(
            format!("LENS · {}", DeckKind::Pattern.label()),
            None,
            petals,
        )
    }

    fn build_stage_leader_ring() -> RadialRing {
        let petals = vec![
            RadialPetal::action_with_badge(
                'f',
                "Fire on Boundary",
                RadialCommand::FinishStaging(StageChoice::Fire),
                Some(LiveVerb::Stage.label()),
            ),
            RadialPetal::action(
                'x',
                "Discard Staged",
                RadialCommand::FinishStaging(StageChoice::Discard),
            ),
        ];
        RadialRing::new("STAGE", None, petals)
    }

    fn build_interpolation_leader_ring(&self) -> RadialRing {
        let petals = vec![
            RadialPetal::action_with_badge(
                'w',
                "Hold Steps",
                RadialCommand::SetValueInterpolation(Some(ValueMode::Hold)),
                Some("STEP".into()),
            ),
            RadialPetal::action_with_badge(
                'e',
                "Linear Ramp",
                RadialCommand::SetValueInterpolation(Some(ValueMode::Ramp)),
                Some("SMOOTH".into()),
            ),
            RadialPetal::action(
                'r',
                "Toggle Hold / Ramp",
                RadialCommand::SetValueInterpolation(None),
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
    use crate::App;
    use crate::{
        EditScope, NodeBody, Project, RadialPetalKind, RadialTarget, ValuePoint, ValueUnit,
    };
    use cadence_core::material::MAX_LITERAL_STEPS;

    fn pattern(body: NodeBody) -> App {
        let mut app = App::new_in_memory(Project::empty(), "composition.json".into()).unwrap();
        app.author(crate::MaterialEdit::CreateNode {
            name: Some("Phrase".into()),
            body,
        })
        .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        app
    }

    fn tags(app: &mut App, keys: &[&str]) -> String {
        app.press_keys(keys.iter().copied()).unwrap();
        let ring = app
            .editor()
            .overlays()
            .radial()
            .unwrap()
            .active_ring()
            .unwrap();
        let tags = ring.petals.iter().filter_map(|petal| petal.tag).collect();
        app.studio(crate::StudioCommand::DismissOverlay).unwrap();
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
            let node_id = app.editor().workspace().selection().node().unwrap();
            let ring = app
                .commands()
                .menu()
                .build_radial_ring(RadialTarget::BranchPattern {
                    tile: None,
                    node_id,
                });
            assert_eq!(
                ring.petals.iter().filter_map(|p| p.tag).collect::<String>(),
                expected
            );
            for (index, petal) in ring.petals.into_iter().enumerate() {
                let RadialPetalKind::Action { .. } = petal.kind else {
                    panic!()
                };
                app.open_menu(
                    RadialTarget::BranchPattern {
                        tile: None,
                        node_id,
                    },
                    crate::RadialOrigin::Keyboard,
                )
                .unwrap();
                let stamp = app.overlay_stamp().unwrap();
                app.pointer_overlay(stamp.respond(crate::pointer::SheetOp::Ring(
                    crate::pointer::RingOp::Activate { index },
                )))
                .unwrap();
                assert_eq!(
                    app.editor()
                        .workspace()
                        .selection()
                        .node()
                        .and_then(|id| app.document().project().node(id))
                        .unwrap()
                        .body
                        .main_source(),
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
        assert_eq!(
            values
                .editor()
                .workspace()
                .value_cursor(values.document().project())
                .unwrap()
                .mode,
            ValueMode::Ramp
        );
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
        app.author(crate::HistoryStep::Undo).unwrap();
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
        let id = app.document().project().lanes[0].placements[0].id;
        app.view(crate::ViewOp::OpenLocalScope {
            placement: Some(id),
        })
        .unwrap();
        app.press_keys(["v", "r"]).unwrap();
        assert_eq!(
            app.editor().workspace().pattern_scope(),
            EditScope::Definition
        );
        app.press_keys(["v", "r"]).unwrap();
        assert_eq!(
            app.editor().workspace().pattern_scope(),
            EditScope::Placement(id)
        );
    }
}
