use super::*;

/// Workspace commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceOp {
    TogglePlay,
    ClearClips,
    CycleFollow,
    FocusTile(TileId),
    OpenDeck(DeckKind),
    OpenSoundRack {
        tile: TileId,
        lane: Id,
        rack: Id,
    },
    ApplyWorkspacePreset(WorkspacePreset),
    ResizeSplit {
        split: SplitId,
        ratio: f32,
    },
    DockTile {
        src: TileId,
        dst: TileId,
        zone: DropZone,
    },
    SplitTile {
        tile: TileId,
        axis: SplitAxis,
        kind: Option<DeckKind>,
    },
    CloseTile(TileId),
    ToggleTilePin(TileId),
    SetTileKind {
        tile: TileId,
        kind: DeckKind,
    },
    CycleTileKind(TileId),
    ToggleTileForm(TileId),
    ToggleTileZoom(TileId),
    ActivateTrailCrumb(usize),
}

impl WorkspaceOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::TogglePlay => app.apply(StudioCommand::PlayOrStopPreview),
            Self::ClearClips => app.apply(Action::ClearMeters { rack: None }),
            Self::CycleFollow => app.apply(Action::ToggleFollow),
            Self::FocusTile(tile_id) => {
                app.focus_tile(tile_id);
                Ok(Outcome::default())
            }
            Self::OpenDeck(kind) => app.apply(StudioCommand::GoDeck(kind)),
            Self::OpenSoundRack { tile, lane, rack } => {
                if app.has_blocking_overlay()
                    || !app
                        .editor
                        .workspace
                        .is_sound_destination(app.project(), tile, lane, rack)
                {
                    return Ok(Outcome::default());
                }
                if !app.focus_tile(tile) {
                    return Ok(Outcome::default());
                }
                app.apply(StudioCommand::GoDeck(DeckKind::Rack))
            }
            Self::ApplyWorkspacePreset(preset) => {
                app.apply_workspace_preset(preset);
                Ok(Outcome::default())
            }
            Self::ResizeSplit { split, ratio } => {
                app.resize_split(split, ratio);
                Ok(Outcome::default())
            }
            Self::DockTile { src, dst, zone } => {
                app.dock_tile(src, dst, zone);
                Ok(Outcome::default())
            }
            Self::SplitTile { tile, axis, kind } => {
                app.split_tile(tile, axis, kind)?;
                Ok(Outcome::default())
            }
            Self::CloseTile(tile) => {
                app.close_tile(tile)?;
                Ok(Outcome::default())
            }
            Self::ToggleTilePin(tile) => {
                app.toggle_tile_pin(tile)?;
                Ok(Outcome::default())
            }
            Self::SetTileKind { tile, kind } => {
                app.set_tile_kind(tile, kind);
                Ok(Outcome::default())
            }
            Self::CycleTileKind(tile) => {
                app.cycle_tile_kind(tile);
                Ok(Outcome::default())
            }
            Self::ToggleTileForm(tile) => {
                app.toggle_tile_form(tile);
                Ok(Outcome::default())
            }
            Self::ToggleTileZoom(tile) => {
                if app.focus_tile(tile) {
                    app.toggle_zoom();
                }
                Ok(Outcome::default())
            }
            Self::ActivateTrailCrumb(index) => {
                Self::activate_trail_crumb(app, index);
                Ok(Outcome::default())
            }
        }
    }
    fn activate_trail_crumb(app: &mut App, index: usize) {
        let entries = app.trail_entries();
        let Some(back_idx) = entries.get(index).and_then(|(_, idx)| *idx) else {
            return;
        };
        if let Some(nav) = app.editor.workspace.return_to(back_idx) {
            app.restore_navigation(nav);
        }
    }
}
