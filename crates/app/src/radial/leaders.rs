//! Global leader radial rings (`g`, `t`, `z`, `v`, `Alt+Enter` Stage, `m` Interpolation)
//! combining `<= 8`-petal Capsule Radial geometry (for pointer marking-menu rays & sub-rings)
//! with 1-stroke 2-key chord resolution.

use super::{RadialCommand, RadialLeader, RadialPetal, RadialRing};
use crate::layout::{DeckKind, Direction};
use crate::{App, ArrangeView, KeyCode, StageChoice};
use cadence_core::params::ValueMode;

impl App {
    pub(crate) fn build_leader_radial_ring(&self, leader: RadialLeader) -> RadialRing {
        match leader {
            RadialLeader::Go => self.build_go_leader_ring(),
            RadialLeader::Transport => self.build_transport_leader_ring(),
            RadialLeader::Window => self.build_window_leader_ring(),
            RadialLeader::ArrangeViews => self.build_arrange_views_leader_ring(),
            RadialLeader::Stage => self.build_stage_leader_ring(),
            RadialLeader::Interpolation => self.build_interpolation_leader_ring(),
        }
    }

    fn build_go_leader_ring(&self) -> RadialRing {
        let more_decks = vec![
            RadialPetal::leader_action(
                'G',
                "Graph",
                RadialCommand::GoDeck(DeckKind::Graph),
                Some("ROUTING".into()),
            ),
            RadialPetal::leader_action(
                'k',
                "Macros",
                RadialCommand::GoDeck(DeckKind::Macros),
                Some("M1..M8".into()),
            ),
            RadialPetal::leader_action('t', "Take", RadialCommand::GoDeck(DeckKind::Take), None),
            RadialPetal::leader_action(
                'd',
                "Devices",
                RadialCommand::GoDeck(DeckKind::Midi),
                Some("AUDIO/MIDI".into()),
            ),
            RadialPetal::leader_action(
                'o',
                "Output Monitor",
                RadialCommand::GoDeck(DeckKind::Output),
                None,
            ),
        ];

        let session_petals = vec![
            RadialPetal::leader_action('f', "File Hub", RadialCommand::OpenFileHub, None),
            RadialPetal::leader_action(
                'P',
                "Song Properties",
                RadialCommand::OpenSongProperties,
                None,
            ),
            RadialPetal::leader_action(',', "Settings", RadialCommand::OpenSettings, None),
            RadialPetal::leader_action(
                'l',
                "Links & Modulation",
                RadialCommand::OpenLinksMenu,
                None,
            ),
            RadialPetal::leader_action('s', "Follow Source", RadialCommand::FollowSource, None),
            RadialPetal::leader_action('S', "Sample Browser", RadialCommand::BrowseSamples, None),
        ];

        let petals = vec![
            RadialPetal::leader_action(
                'a',
                "Arrange",
                RadialCommand::GoDeck(DeckKind::Arrange),
                None,
            ),
            RadialPetal::leader_action(
                'p',
                "Pattern",
                RadialCommand::GoDeck(DeckKind::Pattern),
                None,
            ),
            RadialPetal::leader_action('m', "Mixer", RadialCommand::GoDeck(DeckKind::Mixer), None),
            RadialPetal::leader_action(
                'i',
                "Instrument",
                RadialCommand::GoDeck(DeckKind::Instrument),
                None,
            ),
            RadialPetal::leader_action(
                'w',
                "Sample",
                RadialCommand::GoDeck(DeckKind::Sample),
                None,
            ),
            RadialPetal::leader_action('b', "Bank", RadialCommand::GoDeck(DeckKind::Bank), None),
            RadialPetal::leader_action(
                'j',
                "Jam Mode",
                RadialCommand::EnterJam,
                Some("LIVE".into()),
            ),
            RadialPetal::leader_subring(
                '+',
                "More Decks & Session",
                "GO · DECKS & SESSION",
                vec![
                    RadialPetal::leader_subring('D', "More Decks", "GO · MORE DECKS", more_decks),
                    RadialPetal::leader_subring(
                        'F',
                        "Session & Links",
                        "GO · SESSION",
                        session_petals,
                    ),
                ],
            ),
        ];
        RadialRing::new_leader("GO", Some("Decks & Session".into()), petals)
    }

    fn build_transport_leader_ring(&self) -> RadialRing {
        let rec_petals = vec![
            RadialPetal::leader_action(
                'r',
                "Arm Take",
                RadialCommand::TransportToggleTakeArmed,
                None,
            ),
            RadialPetal::leader_action(
                'a',
                "Record Audio",
                RadialCommand::TransportToggleAudioRecord,
                None,
            ),
            RadialPetal::leader_action(
                'A',
                "Record Dialog…",
                RadialCommand::TransportOpenRecordDialog,
                None,
            ),
            RadialPetal::leader_action(
                'i',
                "Input Monitor",
                RadialCommand::TransportCycleInputMonitor,
                None,
            ),
            RadialPetal::leader_action(
                'b',
                "Bounce…",
                RadialCommand::TransportOpenBounceDialog,
                Some("WAV".into()),
            ),
        ];

        let cue_petals = vec![
            RadialPetal::leader_action(
                'c',
                "Cue Cursor",
                RadialCommand::TransportCueCursor { play: false },
                None,
            ),
            RadialPetal::leader_action(
                'p',
                "Play from Cursor",
                RadialCommand::TransportCueCursor { play: true },
                None,
            ),
            RadialPetal::leader_action(
                'R',
                "Restart Loop",
                RadialCommand::TransportRestartLoop,
                None,
            ),
            RadialPetal::leader_action('s', "Stop Transport", RadialCommand::TransportStop, None),
            RadialPetal::leader_action(
                'X',
                "Cancel Pending",
                RadialCommand::TransportCancelAllPending,
                None,
            ),
            RadialPetal::leader_action(
                'E',
                "Edit Timing",
                RadialCommand::TransportToggleEditTiming,
                None,
            ),
            RadialPetal::leader_action(
                'Q',
                "Cycle Boundary…",
                RadialCommand::TransportOpenCyclePicker,
                None,
            ),
            RadialPetal::leader_action(
                'C',
                "Clear Clips",
                RadialCommand::TransportClearMeters,
                None,
            ),
        ];

        let petals = vec![
            RadialPetal::leader_action(
                'f',
                "Follow Playhead",
                RadialCommand::TransportToggleFollow,
                None,
            ),
            RadialPetal::leader_action(
                'l',
                "Loop Section",
                RadialCommand::TransportLoopSection,
                None,
            ),
            RadialPetal::leader_action('x', "Clear Loop", RadialCommand::TransportClearLoop, None),
            RadialPetal::leader_action('g', "Cue Bar…", RadialCommand::TransportCueBar, None),
            RadialPetal::leader_action(
                'q',
                "Quantize Cycle",
                RadialCommand::TransportCycleLaunchBoundary,
                None,
            ),
            RadialPetal::leader_action(
                'e',
                "End Rule",
                RadialCommand::TransportCycleEndRule,
                Some(self.end_rule().label().into()),
            ),
            RadialPetal::leader_subring('r', "Record & Bounce", "TRANSPORT · RECORD", rec_petals),
            RadialPetal::leader_subring(
                'c',
                "Cue & Pending",
                "TRANSPORT · CUE & TIMING",
                cue_petals,
            ),
        ];
        RadialRing::new_leader("TRANSPORT", Some("Playback, Loop & Record".into()), petals)
    }

    fn build_window_leader_ring(&self) -> RadialRing {
        let zoom_petals = vec![
            RadialPetal::leader_action('=', "Zoom View In", RadialCommand::WindowZoomView(1), None),
            RadialPetal::leader_action(
                '-',
                "Zoom View Out",
                RadialCommand::WindowZoomView(-1),
                None,
            ),
            RadialPetal::leader_action(
                '0',
                "Reset View Zoom",
                RadialCommand::WindowZoomViewReset,
                None,
            ),
        ];

        let focus_petals = vec![
            RadialPetal::leader_action(
                'h',
                "Focus Left",
                RadialCommand::WindowFocusDir(Direction::Left),
                None,
            ),
            RadialPetal::leader_action(
                'j',
                "Focus Down",
                RadialCommand::WindowFocusDir(Direction::Down),
                None,
            ),
            RadialPetal::leader_action(
                'k',
                "Focus Up",
                RadialCommand::WindowFocusDir(Direction::Up),
                None,
            ),
            RadialPetal::leader_action(
                'l',
                "Focus Right",
                RadialCommand::WindowFocusDir(Direction::Right),
                None,
            ),
        ];

        let layout_petals = vec![
            RadialPetal::leader_action(
                '1',
                "Layout Preset 1",
                RadialCommand::WindowLayoutPreset(1),
                None,
            ),
            RadialPetal::leader_action(
                '2',
                "Layout Preset 2",
                RadialCommand::WindowLayoutPreset(2),
                None,
            ),
            RadialPetal::leader_action(
                '3',
                "Layout Preset 3",
                RadialCommand::WindowLayoutPreset(3),
                None,
            ),
            RadialPetal::leader_action(
                '4',
                "Layout Preset 4",
                RadialCommand::WindowLayoutPreset(4),
                None,
            ),
        ];

        let petals = vec![
            RadialPetal::leader_action(
                'z',
                if self.layout.zoomed() {
                    "Unzoom Deck"
                } else {
                    "Zoom Deck"
                },
                RadialCommand::WindowZoomActive,
                None,
            ),
            RadialPetal::leader_action(
                'p',
                if self.deck_pinned() {
                    "Unpin Deck"
                } else {
                    "Pin Deck"
                },
                RadialCommand::WindowTogglePin,
                None,
            ),
            RadialPetal::leader_action('w', "Next Deck", RadialCommand::WindowCycleFocus, None),
            RadialPetal::leader_action('x', "Close Deck", RadialCommand::WindowCloseDeck, None),
            RadialPetal::leader_action('o', "Only This Deck", RadialCommand::WindowOnlyDeck, None),
            RadialPetal::leader_subring('v', "View Zoom", "WINDOW · VIEW ZOOM", zoom_petals),
            RadialPetal::leader_subring('d', "Focus Direction", "WINDOW · FOCUS", focus_petals),
            RadialPetal::leader_subring('L', "Layout Presets", "WINDOW · LAYOUTS", layout_petals),
        ];
        RadialRing::new_leader("WINDOW", Some("Decks, Split & Zoom".into()), petals)
    }

    fn build_arrange_views_leader_ring(&self) -> RadialRing {
        let cur = self.arrange_ui.view;
        let petals = vec![
            RadialPetal::leader_action(
                'p',
                "Placements",
                RadialCommand::SetArrangeView(ArrangeView::Placements),
                (cur == ArrangeView::Placements).then(|| "ACTIVE".into()),
            ),
            RadialPetal::leader_action(
                'o',
                "Evaluated Overview",
                RadialCommand::SetArrangeView(ArrangeView::Overview),
                (cur == ArrangeView::Overview).then(|| "ACTIVE".into()),
            ),
            RadialPetal::leader_action(
                'r',
                "Lane Roll",
                RadialCommand::SetArrangeView(ArrangeView::Roll),
                (cur == ArrangeView::Roll).then(|| "ACTIVE".into()),
            ),
        ];
        RadialRing::new_leader("ARRANGE VIEWS", Some("TimelineLens".into()), petals)
    }

    fn build_stage_leader_ring(&self) -> RadialRing {
        let count = self.staging.as_ref().map_or(0, Vec::len);
        let petals = vec![
            RadialPetal::leader_action(
                'f',
                "Fire on Boundary",
                RadialCommand::FinishStaging(StageChoice::Fire),
                Some("ENTER".into()),
            ),
            RadialPetal::leader_action(
                'x',
                "Discard Staged",
                RadialCommand::FinishStaging(StageChoice::Discard),
                None,
            ),
        ];
        RadialRing::new_leader("STAGE", Some(format!("{count} staged change(s)")), petals)
    }

    fn build_interpolation_leader_ring(&self) -> RadialRing {
        let petals = vec![
            RadialPetal::leader_action(
                'h',
                "Hold Steps",
                RadialCommand::SetValueInterpolation(Some(ValueMode::Hold)),
                Some("STEP".into()),
            ),
            RadialPetal::leader_action(
                'r',
                "Linear Ramp",
                RadialCommand::SetValueInterpolation(Some(ValueMode::Ramp)),
                Some("SMOOTH".into()),
            ),
            RadialPetal::leader_action(
                'm',
                "Node Default",
                RadialCommand::SetValueInterpolation(None),
                None,
            ),
        ];
        RadialRing::new_leader("INTERPOLATION", Some("Value Curve Mode".into()), petals)
    }
}

/// Direct 1-stroke chord resolution for root leader radials (`g<key>`, `t<key>`, `z<key>`,
/// `v<key>`, `Stage`, `Interpolation`), preserving 100% muscle-memory chord parity even when
/// actions are grouped into `<= 8`-petal visual sub-rings.
pub(crate) fn resolve_leader_chord(
    leader: RadialLeader,
    code: KeyCode,
    current_arrange_view: ArrangeView,
) -> Option<RadialCommand> {
    use crate::commands::{
        resolve_arrange_views_prefix, resolve_go_prefix, resolve_transport_prefix,
        resolve_window_prefix, GoVerb, TransportVerb, WindowVerb,
    };
    match leader {
        RadialLeader::Go => Some(match resolve_go_prefix(code)? {
            GoVerb::Deck(kind) => RadialCommand::GoDeck(kind),
            GoVerb::FileHub => RadialCommand::OpenFileHub,
            GoVerb::LinksMenu => RadialCommand::OpenLinksMenu,
            GoVerb::EnterJam => RadialCommand::EnterJam,
            GoVerb::FollowSource => RadialCommand::FollowSource,
            GoVerb::BrowseSamples => RadialCommand::BrowseSamples,
            GoVerb::SongProperties => RadialCommand::OpenSongProperties,
            GoVerb::Settings => RadialCommand::OpenSettings,
            GoVerb::EdgeStart => RadialCommand::NavigateEdge { end: false },
            GoVerb::EdgeEnd => RadialCommand::NavigateEdge { end: true },
        }),
        RadialLeader::Transport => Some(match resolve_transport_prefix(code)? {
            TransportVerb::ToggleFollow => RadialCommand::TransportToggleFollow,
            TransportVerb::CueBar => RadialCommand::TransportCueBar,
            TransportVerb::LoopSection => RadialCommand::TransportLoopSection,
            TransportVerb::ClearLoop => RadialCommand::TransportClearLoop,
            TransportVerb::CancelAllPending => RadialCommand::TransportCancelAllPending,
            TransportVerb::CycleLaunchBoundary => RadialCommand::TransportCycleLaunchBoundary,
            TransportVerb::OpenCyclePicker => RadialCommand::TransportOpenCyclePicker,
            TransportVerb::ToggleEditTiming => RadialCommand::TransportToggleEditTiming,
            TransportVerb::CycleEndRule => RadialCommand::TransportCycleEndRule,
            TransportVerb::Stop => RadialCommand::TransportStop,
            TransportVerb::ToggleTakeArmed => RadialCommand::TransportToggleTakeArmed,
            TransportVerb::RestartLoop => RadialCommand::TransportRestartLoop,
            TransportVerb::ToggleAudioRecord => RadialCommand::TransportToggleAudioRecord,
            TransportVerb::OpenRecordDialog => RadialCommand::TransportOpenRecordDialog,
            TransportVerb::CycleInputMonitor => RadialCommand::TransportCycleInputMonitor,
            TransportVerb::CueCursor => RadialCommand::TransportCueCursor { play: false },
            TransportVerb::PlayCursor => RadialCommand::TransportCueCursor { play: true },
            TransportVerb::ClearMeters => RadialCommand::TransportClearMeters,
            TransportVerb::OpenBounceDialog => RadialCommand::TransportOpenBounceDialog,
        }),
        RadialLeader::Window => Some(match resolve_window_prefix(code)? {
            WindowVerb::ZoomActive => RadialCommand::WindowZoomActive,
            WindowVerb::ZoomViewIn => RadialCommand::WindowZoomView(1),
            WindowVerb::ZoomViewOut => RadialCommand::WindowZoomView(-1),
            WindowVerb::ZoomViewReset => RadialCommand::WindowZoomViewReset,
            WindowVerb::LayoutPreset(n) => RadialCommand::WindowLayoutPreset(n),
            WindowVerb::TogglePin => RadialCommand::WindowTogglePin,
            WindowVerb::CloseDeck => RadialCommand::WindowCloseDeck,
            WindowVerb::OnlyDeck => RadialCommand::WindowOnlyDeck,
            WindowVerb::FocusLeft => RadialCommand::WindowFocusDir(Direction::Left),
            WindowVerb::FocusDown => RadialCommand::WindowFocusDir(Direction::Down),
            WindowVerb::FocusUp => RadialCommand::WindowFocusDir(Direction::Up),
            WindowVerb::FocusRight => RadialCommand::WindowFocusDir(Direction::Right),
            WindowVerb::CycleFocus => RadialCommand::WindowCycleFocus,
        }),
        RadialLeader::ArrangeViews => resolve_arrange_views_prefix(code, current_arrange_view)
            .map(RadialCommand::SetArrangeView),
        RadialLeader::Stage => match code {
            KeyCode::Enter | KeyCode::Char('f' | 'S') => {
                Some(RadialCommand::FinishStaging(StageChoice::Fire))
            }
            KeyCode::Char('x' | 'd') => Some(RadialCommand::FinishStaging(StageChoice::Discard)),
            _ => None,
        },
        RadialLeader::Interpolation => match code {
            KeyCode::Char('h') => Some(RadialCommand::SetValueInterpolation(Some(ValueMode::Hold))),
            KeyCode::Char('r') => Some(RadialCommand::SetValueInterpolation(Some(ValueMode::Ramp))),
            KeyCode::Char('m') => Some(RadialCommand::SetValueInterpolation(None)),
            _ => None,
        },
    }
}
