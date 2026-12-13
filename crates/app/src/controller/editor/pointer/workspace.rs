use super::*;

/// Layout operations shared by workspace shortcuts, pointer gestures and host actions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WorkspaceOp {
    SetDeckVisible(bool),
    SetPinned(bool),
    SetMonitor(bool),
    NextTile(bool),
    MoveFocus(crate::layout::Direction),
    OnlyFocused,
    Back,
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
    ToggleForm,
    ToggleTileForm(TileId),
    ToggleTileZoom(TileId),
    ActivateTrailCrumb(usize),
}
