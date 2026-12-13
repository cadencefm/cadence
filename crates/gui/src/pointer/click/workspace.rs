use super::{Click, ClickStep};
use crate::hit::ChromeHit;
use crate::pointer::geometry::{find_pattern_view_for_tile, pattern_view_can_edit_notes};
use cadence_app::layout::{DeckKind, SplitAxis};
use cadence_app::pointer::{MaterialOp, OverlayOp, PerformanceOp, WorkspaceOp};
use cadence_app::view::{DevicesTab, UiModeKind};
use cadence_app::{LiveOp, RadialTarget, StudioCommand};

impl Click<'_> {
    pub(super) fn chrome(self, h: ChromeHit, emit: &mut impl FnMut(ClickStep)) {
        let Self {
            pos, tile, frame, ..
        } = self;
        match h {
            ChromeHit::SoundRack { tile, lane, rack } => {
                emit(ClickStep::View(WorkspaceOp::OpenSoundRack {
                    tile,
                    lane,
                    rack,
                }));
            }
            ChromeHit::PlayToggle | ChromeHit::AuditionBadge => {
                emit(ClickStep::Studio(StudioCommand::PlayOrStopPreview));
            }
            ChromeHit::ModeToggle => {
                let on_editable_pattern = find_pattern_view_for_tile(frame, tile)
                    .is_some_and(pattern_view_can_edit_notes)
                    && frame.decks.iter().find(|d| d.focused).map(|d| d.kind)
                        == Some(DeckKind::Pattern);
                if frame.chrome.mode_kind == UiModeKind::Compose || on_editable_pattern {
                    emit(ClickStep::Material(MaterialOp::TogglePhraseBloom {
                        tile: None,
                    }));
                } else {
                    emit(ClickStep::Overlay(OverlayOp::OpenGoMenu));
                }
            }
            ChromeHit::ClipClear => {
                emit(ClickStep::Live(LiveOp::ClearMeters { rack: None }));
            }
            ChromeHit::FollowToggle => {
                emit(ClickStep::Live(LiveOp::toggle_follow()));
            }
            ChromeHit::SongPropsOpen => {
                emit(ClickStep::Overlay(OverlayOp::SongProperties));
            }
            ChromeHit::FileHubOpen => {
                emit(ClickStep::Overlay(OverlayOp::FileHub));
            }
            ChromeHit::PaletteOpen => {
                emit(ClickStep::Overlay(OverlayOp::Palette));
            }
            ChromeHit::HelpOpen => {
                emit(ClickStep::Overlay(OverlayOp::Help));
            }
            ChromeHit::AudioDevices => {
                emit(ClickStep::Performance(PerformanceOp::OpenDevices(
                    DevicesTab::Audio,
                )));
            }
            ChromeHit::AddTile => {
                emit(ClickStep::Overlay(OverlayOp::OpenRadial {
                    target: RadialTarget::AddTile,
                    anchor_x: pos[0],
                    anchor_y: pos[1],
                }));
            }
            ChromeHit::MacroBadge => {
                emit(ClickStep::View(WorkspaceOp::OpenDeck(DeckKind::Macros)));
            }
            ChromeHit::RecordBadge(kind) => {
                emit(ClickStep::View(WorkspaceOp::OpenDeck(kind)));
            }
            ChromeHit::TrailCrumb(i) => {
                emit(ClickStep::View(WorkspaceOp::ActivateTrailCrumb(i)));
            }
            ChromeHit::SplitGutter { .. } => {}
            ChromeHit::TileLensButton(tile) => {
                emit(ClickStep::View(WorkspaceOp::FocusTile(tile)));
                emit(ClickStep::Overlay(OverlayOp::OpenRadial {
                    target: RadialTarget::TileLens { tile },
                    anchor_x: pos[0],
                    anchor_y: pos[1],
                }));
            }
            ChromeHit::TilePinButton(tile) => {
                emit(ClickStep::View(WorkspaceOp::ToggleTilePin(tile)));
            }
            ChromeHit::TileZoomButton(tile) => {
                emit(ClickStep::View(WorkspaceOp::ToggleTileZoom(tile)));
            }
            ChromeHit::TileSplitButton(tile) => {
                emit(ClickStep::View(WorkspaceOp::SplitTile {
                    tile,
                    axis: SplitAxis::Horizontal,
                    kind: None,
                }));
            }
            ChromeHit::TileCloseButton(tile) => {
                emit(ClickStep::View(WorkspaceOp::CloseTile(tile)));
            }
            ChromeHit::TileHeader(tile) | ChromeHit::DeckBody { tile, .. } => {
                emit(ClickStep::View(WorkspaceOp::FocusTile(tile)));
            }
        }
    }
}
