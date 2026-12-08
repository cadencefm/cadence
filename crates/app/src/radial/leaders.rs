//! Single-source-of-truth global cursor pie radial trees (`G` Go, `T` Transport,
//! `Z` Layout/Zoom, `V` Deck Lens/Sub-View, `Alt+Enter` Stage, Value Interpolation).
//!
//! Every pie is defined **once** as a `<= 8`-petal [`RadialRing`] tree using validated
//! stationary left-hand [`SafeTag`]s (`1..5`, `Q W E R T`, `A S D F G`, `Z X C V`).
//! Both Key-Hold + Mouse-Flick (`>= 18px` + `KeyUp`) and quick-tap `[tag]` selection
//! dispatch through this single tree with zero parallel prefix tables.

use super::{RadialCommand, RadialLeader, RadialPetal, RadialRing};
use crate::layout::DeckKind;
use crate::{
    App, ArrangeView, BankMode, DevicesTab, GraphMode, ObjectStageMode, RackTab, StageChoice,
};
use cadence_core::material::NodeBody;
use cadence_core::params::ValueMode;

impl App {
    pub(crate) fn build_leader_radial_ring(&self, leader: RadialLeader) -> RadialRing {
        match leader {
            RadialLeader::Go => self.build_go_leader_ring(),
            RadialLeader::Transport => self.build_transport_leader_ring(),
            RadialLeader::Window => self.build_window_leader_ring(),
            RadialLeader::Lens => self.build_lens_leader_ring(),
            RadialLeader::Stage => self.build_stage_leader_ring(),
            RadialLeader::Interpolation => self.build_interpolation_leader_ring(),
        }
    }

    fn build_go_leader_ring(&self) -> RadialRing {
        let more_decks = vec![
            RadialPetal::action(
                '1',
                "Macros",
                RadialCommand::GoDeck(DeckKind::Macros),
                Some("M1..M8".into()),
                false,
            ),
            RadialPetal::action(
                '2',
                "Graph",
                RadialCommand::GoDeck(DeckKind::Graph),
                Some("ROUTING".into()),
                false,
            ),
            RadialPetal::action(
                '3',
                "Take",
                RadialCommand::GoDeck(DeckKind::Take),
                None,
                false,
            ),
            RadialPetal::action(
                '4',
                "Devices",
                RadialCommand::GoDeck(DeckKind::Midi),
                Some("AUDIO/MIDI".into()),
                false,
            ),
            RadialPetal::action(
                '5',
                "Output Monitor",
                RadialCommand::GoDeck(DeckKind::Output),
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
                "Arrange",
                RadialCommand::GoDeck(DeckKind::Arrange),
                None,
                false,
            ),
            RadialPetal::action(
                '2',
                "Pattern",
                RadialCommand::GoDeck(DeckKind::Pattern),
                None,
                false,
            ),
            RadialPetal::action(
                '3',
                "Instrument",
                RadialCommand::GoDeck(DeckKind::Instrument),
                None,
                false,
            ),
            RadialPetal::action(
                '4',
                "Mixer",
                RadialCommand::GoDeck(DeckKind::Mixer),
                None,
                false,
            ),
            RadialPetal::action(
                '5',
                "Sample",
                RadialCommand::GoDeck(DeckKind::Sample),
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                "Bank",
                RadialCommand::GoDeck(DeckKind::Bank),
                None,
                false,
            ),
            RadialPetal::subring('e', "More Decks", "GO · MORE DECKS", more_decks),
            RadialPetal::subring('f', "Session & Files", "GO · SESSION", session_petals),
        ];
        RadialRing::new("GO", Some("Decks & Session".into()), petals)
    }

    fn build_transport_leader_ring(&self) -> RadialRing {
        let take_label = if self.takes.armed {
            "Disarm Take"
        } else {
            "Arm Take"
        };
        let rec_petals = vec![
            RadialPetal::action(
                't',
                take_label,
                RadialCommand::TransportToggleTakeArmed,
                None,
                false,
            ),
            RadialPetal::action(
                'r',
                "Record Audio",
                RadialCommand::TransportToggleAudioRecord,
                None,
                false,
            ),
            RadialPetal::action(
                'e',
                "Record Dialog…",
                RadialCommand::TransportOpenRecordDialog,
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                "Input Monitor",
                RadialCommand::TransportCycleInputMonitor,
                None,
                false,
            ),
            RadialPetal::action(
                'd',
                "Bounce…",
                RadialCommand::TransportOpenBounceDialog,
                Some("WAV".into()),
                false,
            ),
        ];

        let cue_petals = vec![
            RadialPetal::action(
                'c',
                "Cue Cursor",
                RadialCommand::TransportCueCursor { play: false },
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                "Play from Cursor",
                RadialCommand::TransportCueCursor { play: true },
                None,
                false,
            ),
            RadialPetal::action(
                'r',
                "Restart Loop",
                RadialCommand::TransportRestartLoop,
                None,
                false,
            ),
            RadialPetal::action(
                's',
                "Stop Transport",
                RadialCommand::TransportStop,
                None,
                false,
            ),
            RadialPetal::action(
                'x',
                "Cancel Pending",
                RadialCommand::TransportCancelAllPending,
                None,
                false,
            ),
            RadialPetal::action(
                'e',
                "Edit Timing",
                RadialCommand::TransportToggleEditTiming,
                None,
                false,
            ),
            RadialPetal::action(
                'q',
                "Cycle Boundary…",
                RadialCommand::TransportOpenCyclePicker,
                None,
                false,
            ),
            RadialPetal::action(
                'f',
                "Clear Clips",
                RadialCommand::TransportClearMeters,
                None,
                false,
            ),
        ];

        let petals = vec![
            RadialPetal::action(
                'w',
                "Follow Playhead",
                RadialCommand::TransportToggleFollow,
                None,
                false,
            ),
            RadialPetal::action(
                'e',
                "Loop Section",
                RadialCommand::TransportLoopSection,
                None,
                false,
            ),
            RadialPetal::action(
                'x',
                "Clear Loop",
                RadialCommand::TransportClearLoop,
                None,
                false,
            ),
            RadialPetal::action('g', "Cue Bar…", RadialCommand::TransportCueBar, None, false),
            RadialPetal::action(
                'q',
                "Quantize Cycle",
                RadialCommand::TransportCycleLaunchBoundary,
                None,
                false,
            ),
            RadialPetal::action(
                'd',
                "End Rule",
                RadialCommand::TransportCycleEndRule,
                Some(self.end_rule().label().into()),
                false,
            ),
            RadialPetal::subring('r', "Record & Bounce", "TRANSPORT · RECORD", rec_petals),
            RadialPetal::subring('s', "Cue & Pending", "TRANSPORT · CUE", cue_petals),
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

        let layout_petals = vec![
            RadialPetal::action(
                '1',
                "1 · Compose (Arrange + Pattern)",
                RadialCommand::WindowLayoutPreset(1),
                None,
                false,
            ),
            RadialPetal::action(
                '2',
                "2 · Perform (Arrange + Bank)",
                RadialCommand::WindowLayoutPreset(2),
                None,
                false,
            ),
            RadialPetal::action(
                '3',
                "3 · Sound Design (Pattern + Rack)",
                RadialCommand::WindowLayoutPreset(3),
                None,
                false,
            ),
            RadialPetal::action(
                '4',
                "4 · Mix (Arrange + Mixer)",
                RadialCommand::WindowLayoutPreset(4),
                None,
                false,
            ),
        ];

        let petals = vec![
            RadialPetal::action(
                'z',
                if self.layout.zoomed() {
                    "Restore Split Panes"
                } else {
                    "Maximize Pane"
                },
                RadialCommand::WindowZoomActive,
                None,
                false,
            ),
            RadialPetal::action(
                'w',
                if self.deck_pinned() {
                    "Unpin Pane"
                } else {
                    "Pin Pane"
                },
                RadialCommand::WindowTogglePin,
                None,
                false,
            ),
            RadialPetal::action(
                'e',
                "Next Pane",
                RadialCommand::WindowCycleFocus,
                Some("TAB".into()),
                false,
            ),
            RadialPetal::action(
                'x',
                "Close Pane",
                RadialCommand::WindowCloseDeck,
                None,
                false,
            ),
            RadialPetal::action(
                's',
                "Only This Pane",
                RadialCommand::WindowOnlyDeck,
                None,
                false,
            ),
            RadialPetal::action(
                'f',
                "Fit / Reset View Zoom",
                RadialCommand::WindowZoomViewReset,
                None,
                false,
            ),
            RadialPetal::subring('r', "View Zoom", "LAYOUT · VIEW ZOOM", zoom_petals),
            RadialPetal::subring('d', "Layout Presets", "LAYOUT · PRESETS", layout_petals),
        ];
        RadialRing::new("LAYOUT", Some("Panes, Presets & Zoom".into()), petals)
    }

    fn build_lens_leader_ring(&self) -> RadialRing {
        let active_deck = self
            .hovered_context()
            .and_then(|h| h.deck)
            .or_else(|| self.focused_deck_kind())
            .unwrap_or(DeckKind::Arrange);

        match active_deck {
            DeckKind::Instrument => {
                let cur = self.rack_ui.tab;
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
                RadialRing::new("LENS · RACK", Some("Instrument Sub-View".into()), petals)
            }
            DeckKind::Arrange => {
                let cur = self.arrange_ui.view;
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
                RadialRing::new("LENS · ARRANGE", Some("Timeline Sub-View".into()), petals)
            }
            DeckKind::Placement | DeckKind::Section => {
                let cur = self.view_state.object_stage_mode;
                let petals = vec![
                    RadialPetal::action(
                        'w',
                        "Conductor Orbit",
                        RadialCommand::SetObjectStageMode(ObjectStageMode::Orbit),
                        (cur == ObjectStageMode::Orbit).then(|| "ACTIVE".into()),
                        false,
                    ),
                    RadialPetal::action(
                        'e',
                        "Linear Roll",
                        RadialCommand::SetObjectStageMode(ObjectStageMode::Roll),
                        (cur == ObjectStageMode::Roll).then(|| "ACTIVE".into()),
                        false,
                    ),
                ];
                RadialRing::new("LENS · STAGE", Some("Orbit vs. Linear Roll".into()), petals)
            }
            DeckKind::Graph => {
                let cur = self.view_state.graph_mode;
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
                RadialRing::new("LENS · GRAPH", Some("Routing vs. Material".into()), petals)
            }
            DeckKind::Bank | DeckKind::Sample => {
                let is_sample = active_deck == DeckKind::Sample;
                let cur_bank = self.view_state.bank_mode;
                let petals = vec![
                    RadialPetal::action(
                        'w',
                        "Launch Matrix",
                        RadialCommand::SetBankMode(BankMode::Launch),
                        (!is_sample && cur_bank == BankMode::Launch).then(|| "ACTIVE".into()),
                        false,
                    ),
                    RadialPetal::action(
                        'e',
                        "Material Library",
                        RadialCommand::SetBankMode(BankMode::Material),
                        (!is_sample && cur_bank == BankMode::Material).then(|| "ACTIVE".into()),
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
                RadialRing::new("LENS · SAMPLE & BANK", Some("Deck Sub-View".into()), petals)
            }
            DeckKind::Midi => {
                let cur = self.devices.tab;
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
                        "MIDI & Controllers",
                        RadialCommand::SetDevicesTab(DevicesTab::Midi),
                        (cur == DevicesTab::Midi).then(|| "ACTIVE".into()),
                        false,
                    ),
                ];
                RadialRing::new("LENS · DEVICES", Some("Hardware Sub-View".into()), petals)
            }
            DeckKind::Pattern => {
                let is_values = self
                    .selected_node_object()
                    .is_some_and(|n| matches!(n.body, NodeBody::Values { .. }));
                if is_values {
                    self.build_interpolation_leader_ring()
                } else {
                    let halo = self.view_state.pattern_compose.active;
                    let ghosts = self.view_state.pattern_compose.ghosts_visible;
                    let is_local = matches!(self.scope, crate::EditScope::Placement(_));
                    let petals = vec![
                        RadialPetal::action(
                            'w',
                            "Phrase Bloom Halo",
                            RadialCommand::TogglePhraseBloom,
                            halo.then(|| "ON".into()),
                            false,
                        ),
                        RadialPetal::action(
                            'e',
                            "Sibling Ghosts",
                            RadialCommand::TogglePatternGhosts,
                            ghosts.then(|| "ON".into()),
                            false,
                        ),
                        RadialPetal::action(
                            'r',
                            if is_local {
                                "Shared Definition"
                            } else {
                                "Placement Exceptions"
                            },
                            RadialCommand::TogglePatternEditScope,
                            Some(if is_local { "LOCAL" } else { "DEF" }.into()),
                            false,
                        ),
                    ];
                    RadialRing::new("LENS · PATTERN", Some("Piano Roll Overlay".into()), petals)
                }
            }
            other => {
                let petals = vec![
                    RadialPetal::action(
                        'w',
                        "Fit / Frame Zoom",
                        RadialCommand::ResetDeckZoom { deck: other },
                        None,
                        false,
                    ),
                    RadialPetal::action(
                        'e',
                        if self.layout.zoomed() {
                            "Restore Split Panes"
                        } else {
                            "Maximize Pane"
                        },
                        RadialCommand::WindowZoomActive,
                        None,
                        false,
                    ),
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

    fn build_stage_leader_ring(&self) -> RadialRing {
        let count = self.staging.as_ref().map_or(0, Vec::len);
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
                "Node Default",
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
