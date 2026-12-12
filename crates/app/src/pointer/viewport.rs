use super::*;

/// Position on a displayed time axis. The editor owns step rounding and clipping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeAnchor {
    step: f64,
    fraction: f64,
}

impl TimeAnchor {
    pub fn on_page(start: usize, steps: usize, fraction: f32) -> Option<Self> {
        if steps == 0 || !fraction.is_finite() {
            return None;
        }
        let fraction = f64::from(fraction.clamp(0.0, 1.0));
        Some(Self {
            step: start as f64 + fraction * steps as f64,
            fraction,
        })
    }

    pub(crate) fn origin(self, visible: usize, length: usize) -> usize {
        ((self.step - self.fraction * visible as f64).round() as usize)
            .min(length.saturating_sub(visible))
    }
}

/// Viewport commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum ViewportOp {
    ScrollDeck {
        deck: DeckKind,
        delta_x: f32,
        delta_y: f32,
    },
    ScrollGraph {
        tile: TileId,
        deck: DeckKind,
        window: crate::layout::GraphWindow,
        delta_x: f32,
        delta_y: f32,
    },
    ZoomDeckHorizontal {
        deck: DeckKind,
        factor: f32,
        anchor: Option<TimeAnchor>,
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
            Self::ScrollGraph {
                tile,
                deck,
                window,
                delta_x,
                delta_y,
            } => app.scroll_at(deck, Some(tile), delta_x, delta_y, Some(window)),
            Self::ZoomDeckHorizontal {
                deck,
                factor,
                anchor,
            } => app.zoom_horizontal_at(deck, tile, factor, anchor),
            Self::ZoomDeckVertical { deck, factor } => app.zoom_vertical_at(deck, tile, factor),
            Self::ResetDeckZoom { deck } => app.reset_zoom_at(deck, tile),
        }
        Ok(Outcome::default())
    }
}
