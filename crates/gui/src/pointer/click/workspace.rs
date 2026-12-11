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
            ChromeHit::PlayToggle | ChromeHit::AuditionBadge => {
                apply_op(app, PointerOp::TogglePlay, outcome, redraw);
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
                        PointerOp::TogglePhraseBloom { tile: None },
                        outcome,
                        redraw,
                    );
                } else {
                    apply_op(app, PointerOp::OpenGoMenu, outcome, redraw);
                }
            }
            ChromeHit::ClipClear => {
                apply_op(app, PointerOp::ClearClips, outcome, redraw);
            }
            ChromeHit::FollowToggle => {
                apply_op(app, PointerOp::CycleFollow, outcome, redraw);
            }
            ChromeHit::SongPropsOpen => {
                apply_op(app, PointerOp::SongProperties, outcome, redraw);
            }
            ChromeHit::FileHubOpen => {
                apply_op(app, PointerOp::FileHub, outcome, redraw);
            }
            ChromeHit::PaletteOpen => {
                apply_op(app, PointerOp::Palette, outcome, redraw);
            }
            ChromeHit::HelpOpen => {
                apply_op(app, PointerOp::Help, outcome, redraw);
            }
            ChromeHit::PresetPill(preset) => {
                apply_op(
                    app,
                    PointerOp::ApplyWorkspacePreset(preset),
                    outcome,
                    redraw,
                );
            }
            ChromeHit::AddTile => {
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::AddTile,
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::MacroBadge => {
                apply_op(app, PointerOp::OpenDeck(DeckKind::Macros), outcome, redraw);
            }
            ChromeHit::RecordBadge(kind) => {
                apply_op(app, PointerOp::OpenDeck(kind), outcome, redraw);
            }
            ChromeHit::TrailCrumb(i) => {
                apply_op(app, PointerOp::ActivateTrailCrumb(i), outcome, redraw);
            }
            ChromeHit::SplitGutter { .. } => {}
            ChromeHit::TileLensButton(tile) => {
                apply_op(app, PointerOp::FocusTile(tile), outcome, redraw);
                apply_op(
                    app,
                    PointerOp::OpenRadial {
                        target: RadialTarget::TileLens { tile },
                        anchor_x: pos[0],
                        anchor_y: pos[1],
                    },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::TilePinButton(tile) => {
                apply_op(app, PointerOp::ToggleTilePin(tile), outcome, redraw);
            }
            ChromeHit::TileZoomButton(tile) => {
                apply_op(app, PointerOp::ToggleTileZoom(tile), outcome, redraw);
            }
            ChromeHit::TileSplitButton(tile) => {
                apply_op(
                    app,
                    PointerOp::SplitTile {
                        tile,
                        axis: SplitAxis::Horizontal,
                        kind: None,
                    },
                    outcome,
                    redraw,
                );
            }
            ChromeHit::TileCloseButton(tile) => {
                apply_op(app, PointerOp::CloseTile(tile), outcome, redraw);
            }
            ChromeHit::TileHeader(tile) | ChromeHit::DeckBody { tile, .. } => {
                apply_op(app, PointerOp::FocusTile(tile), outcome, redraw);
            }
        }
    }
}
