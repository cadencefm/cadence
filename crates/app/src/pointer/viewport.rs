use super::*;

/// Viewport commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum ViewportOp {
    ScrollDeck {
        deck: DeckKind,
        delta_x: f32,
        delta_y: f32,
    },
    ZoomDeckHorizontal {
        deck: DeckKind,
        factor: f32,
    },
    ZoomDeckVertical {
        deck: DeckKind,
        factor: f32,
    },
    ResetDeckZoom {
        deck: DeckKind,
    },
}

impl ViewportOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        let tile = app.hovered_context().and_then(|hit| hit.tile);
        match self {
            Self::ScrollDeck {
                deck,
                delta_x,
                delta_y,
            } => app.scroll_deck(deck, delta_x, delta_y),
            _ if app.has_blocking_overlay() => {}
            Self::ZoomDeckHorizontal { deck, factor } => app.zoom_horizontal_at(deck, tile, factor),
            Self::ZoomDeckVertical { deck, factor } => app.zoom_vertical_at(deck, tile, factor),
            Self::ResetDeckZoom { deck } => app.reset_zoom_at(deck, tile),
        }
        Ok(Outcome::default())
    }
}
