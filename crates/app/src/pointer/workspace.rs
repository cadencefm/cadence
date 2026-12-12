use super::*;

/// Workspace commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceOp {
    TogglePlay,
    ClearClips,
    CycleFollow,
    FocusTile(TileId),
    OpenDeck(DeckKind),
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
            Self::TogglePlay => app.toggle_play_or_stop_preview(),
            Self::ClearClips => Ok(app.clear_meters(None)),
            Self::CycleFollow => Ok(app.toggle_follow()),
            Self::FocusTile(tile_id) => {
                app.focus_tile(tile_id);
                Ok(Outcome::default())
            }
            Self::OpenDeck(kind) => Self::open_deck(app, kind),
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
                let _ = app.split_tile(tile, axis, kind);
                Ok(Outcome::default())
            }
            Self::CloseTile(tile) => {
                let _ = app.close_tile(tile);
                Ok(Outcome::default())
            }
            Self::ToggleTilePin(tile) => {
                let _ = app.toggle_tile_pin(tile);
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
    fn open_deck(app: &mut App, kind: DeckKind) -> Result<Outcome> {
        match kind {
            DeckKind::Rack => {
                app.open_rack(app.selected_rack())?;
                Ok(Outcome::default())
            }
            DeckKind::Effect => {
                let device = match app.detail() {
                    Detail::Effect(id) => Some(id),
                    _ => app.rack_chain(app.selected_rack()).first().map(|d| d.id),
                };
                if let Some(id) = device {
                    app.open_effect(id)?;
                }
                Ok(Outcome::default())
            }
            DeckKind::Sample => {
                if let Some((instrument, zone, module)) = app.resolve_sample_deck_target() {
                    app.open_sample_deck_for(instrument, zone, module)
                } else {
                    app.go_to_deck(layout::Deck::song(DeckKind::Sample));
                    app.normalize_focus();
                    app.status = "Sample deck · live recording monitor".into();
                    Ok(Outcome::default())
                }
            }
            other => app.open_deck(other),
        }
    }

    fn activate_trail_crumb(app: &mut App, index: usize) {
        let entries = app.trail_entries();
        let Some(back_idx) = entries.get(index).and_then(|(_, idx)| *idx) else {
            return;
        };
        if let Some(nav) = app.workspace.return_to(back_idx) {
            app.restore_navigation(nav);
        }
    }
}
