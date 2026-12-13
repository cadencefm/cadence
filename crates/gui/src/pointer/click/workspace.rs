use super::*;

impl Click<'_> {
    pub(super) fn chrome(
        self,
        h: ChromeHit,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) {
        let Self {
            pos, tile, frame, ..
        } = self;
        match h {
            ChromeHit::SoundRack { tile, lane, rack } => {
                apply_op(
                    app,
                    WorkspaceOp::OpenSoundRack { tile, lane, rack },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::PlayToggle | ChromeHit::AuditionBadge => {
                apply_op(
                    app,
                    cadence_app::StudioCommand::PlayOrStopPreview,
                    outcome,
                    redraw,
                );
            }
            ChromeHit::ModeToggle => {
                let on_editable_pattern = find_pattern_view_for_tile(frame, tile)
                    .is_some_and(pattern_view_can_edit_notes)
                    && frame.decks.iter().find(|d| d.focused).map(|d| d.kind)
                        == Some(DeckKind::Pattern);
                if frame.chrome.mode_kind == cadence_app::view::UiModeKind::Compose
                    || on_editable_pattern
                {
                    apply_op(
                        app,
                        MaterialOp::TogglePhraseBloom { tile: None },
                        outcome,
                        redraw,
                    );
                } else {
                    apply_op(app, OverlayOp::OpenGoMenu, outcome, redraw);
                }
            }
            ChromeHit::ClipClear => {
                apply_op(
                    app,
                    cadence_app::Action::ClearMeters { rack: None },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::FollowToggle => {
                apply_op(app, cadence_app::Action::ToggleFollow, outcome, redraw);
            }
            ChromeHit::SongPropsOpen => {
                apply_op(app, OverlayOp::SongProperties, outcome, redraw);
            }
            ChromeHit::FileHubOpen => {
                apply_op(app, OverlayOp::FileHub, outcome, redraw);
            }
            ChromeHit::PaletteOpen => {
                apply_op(app, OverlayOp::Palette, outcome, redraw);
            }
            ChromeHit::HelpOpen => {
                apply_op(app, OverlayOp::Help, outcome, redraw);
            }
            ChromeHit::AudioDevices => apply_op(
                app,
                PerformanceOp::OpenDevices(cadence_app::view::DevicesTab::Audio),
                outcome,
                redraw,
            ),
            ChromeHit::AddTile => {
                apply_op(
                    app,
                    OverlayOp::OpenRadial {
                        target: RadialTarget::AddTile,
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::MacroBadge => {
                apply_op(
                    app,
                    WorkspaceOp::OpenDeck(DeckKind::Macros),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::RecordBadge(kind) => {
                apply_op(app, WorkspaceOp::OpenDeck(kind), outcome, redraw);
            }
            ChromeHit::TrailCrumb(i) => {
                apply_op(app, WorkspaceOp::ActivateTrailCrumb(i), outcome, redraw);
            }
            ChromeHit::SplitGutter { .. } => {}
            ChromeHit::TileLensButton(tile) => {
                apply_op(app, WorkspaceOp::FocusTile(tile), outcome, redraw);
                apply_op(
                    app,
                    OverlayOp::OpenRadial {
                        target: RadialTarget::TileLens { tile },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::TilePinButton(tile) => {
                apply_op(app, WorkspaceOp::ToggleTilePin(tile), outcome, redraw);
            }
            ChromeHit::TileZoomButton(tile) => {
                apply_op(app, WorkspaceOp::ToggleTileZoom(tile), outcome, redraw);
            }
            ChromeHit::TileSplitButton(tile) => {
                apply_op(
                    app,
                    WorkspaceOp::SplitTile {
                        tile,
                        axis: SplitAxis::Horizontal,
                        kind: None,
                    },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::TileCloseButton(tile) => {
                apply_op(app, WorkspaceOp::CloseTile(tile), outcome, redraw);
            }
            ChromeHit::TileHeader(tile) | ChromeHit::DeckBody { tile, .. } => {
                apply_op(app, WorkspaceOp::FocusTile(tile), outcome, redraw);
            }
        }
    }
}
