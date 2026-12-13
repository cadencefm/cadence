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
                record_outcome(
                    app.view(WorkspaceOp::OpenSoundRack { tile, lane, rack }),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::PlayToggle | ChromeHit::AuditionBadge => {
                record_outcome(
                    app.studio(cadence_app::StudioCommand::PlayOrStopPreview),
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
                    record_outcome(
                        app.pointer_material(MaterialOp::TogglePhraseBloom { tile: None }),
                        outcome,
                        redraw,
                    );
                } else {
                    record_outcome(app.pointer_overlay(OverlayOp::OpenGoMenu), outcome, redraw);
                }
            }
            ChromeHit::ClipClear => {
                record_outcome(
                    app.live(cadence_app::LiveOp::ClearMeters { rack: None }),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::FollowToggle => {
                record_outcome(
                    app.live(cadence_app::LiveOp::toggle_follow()),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::SongPropsOpen => {
                record_outcome(
                    app.pointer_overlay(OverlayOp::SongProperties),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::FileHubOpen => {
                record_outcome(app.pointer_overlay(OverlayOp::FileHub), outcome, redraw);
            }
            ChromeHit::PaletteOpen => {
                record_outcome(app.pointer_overlay(OverlayOp::Palette), outcome, redraw);
            }
            ChromeHit::HelpOpen => {
                record_outcome(app.pointer_overlay(OverlayOp::Help), outcome, redraw);
            }
            ChromeHit::AudioDevices => {
                record_outcome(
                    app.pointer_performance(PerformanceOp::OpenDevices(
                        cadence_app::view::DevicesTab::Audio,
                    )),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::AddTile => {
                record_outcome(
                    app.pointer_overlay(OverlayOp::OpenRadial {
                        target: RadialTarget::AddTile,
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    }),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::MacroBadge => {
                record_outcome(
                    app.view(WorkspaceOp::OpenDeck(DeckKind::Macros)),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::RecordBadge(kind) => {
                record_outcome(app.view(WorkspaceOp::OpenDeck(kind)), outcome, redraw);
            }
            ChromeHit::TrailCrumb(i) => {
                record_outcome(
                    app.view(WorkspaceOp::ActivateTrailCrumb(i)),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::SplitGutter { .. } => {}
            ChromeHit::TileLensButton(tile) => {
                record_outcome(app.view(WorkspaceOp::FocusTile(tile)), outcome, redraw);
                record_outcome(
                    app.pointer_overlay(OverlayOp::OpenRadial {
                        target: RadialTarget::TileLens { tile },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    }),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::TilePinButton(tile) => {
                record_outcome(app.view(WorkspaceOp::ToggleTilePin(tile)), outcome, redraw);
            }
            ChromeHit::TileZoomButton(tile) => {
                record_outcome(app.view(WorkspaceOp::ToggleTileZoom(tile)), outcome, redraw);
            }
            ChromeHit::TileSplitButton(tile) => {
                record_outcome(
                    app.view(WorkspaceOp::SplitTile {
                        tile,
                        axis: SplitAxis::Horizontal,
                        kind: None,
                    }),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::TileCloseButton(tile) => {
                record_outcome(app.view(WorkspaceOp::CloseTile(tile)), outcome, redraw);
            }
            ChromeHit::TileHeader(tile) | ChromeHit::DeckBody { tile, .. } => {
                record_outcome(app.view(WorkspaceOp::FocusTile(tile)), outcome, redraw);
            }
        }
    }
}
