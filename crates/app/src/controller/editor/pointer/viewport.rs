use super::*;
use crate::workspace::{Zoom, ZoomChange};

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

/// The gesture captures the addressed tile and the part of its viewport
/// under the pointer. An active-lens command deliberately omits the tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportTarget {
    deck: DeckKind,
    tile: Option<TileId>,
    area: ScrollArea,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScrollArea {
    Body,
    MixerStrip(RackRef),
    MacroStrip,
    Bank(BankPane),
}

impl HoveredEntity {
    pub(crate) fn bank_pane(&self) -> Option<BankPane> {
        match self {
            Self::BankPane(pane) => Some(*pane),
            Self::BankSection { .. } => Some(BankPane::Sections),
            Self::BankSlot { .. } => Some(BankPane::Launch),
            Self::BankMaterial { .. } => Some(BankPane::Material),
            _ => None,
        }
    }
}

impl ViewportTarget {
    pub fn active(deck: DeckKind) -> Self {
        Self {
            deck,
            tile: None,
            area: ScrollArea::Body,
        }
    }

    pub fn tile(id: TileId, deck: DeckKind) -> Self {
        Self {
            tile: Some(id),
            ..Self::active(deck)
        }
    }

    pub fn at(hover: &HoveredContext) -> Option<Self> {
        let mut target = Self::tile(hover.tile?, hover.deck?);
        target.area = match (target.deck, hover.entity.as_ref()) {
            (DeckKind::Mixer, Some(HoveredEntity::MixerRack { rack, .. })) => {
                ScrollArea::MixerStrip(*rack)
            }
            (DeckKind::Macros, Some(HoveredEntity::MacroSlot { binding: None, .. })) => {
                ScrollArea::MacroStrip
            }
            (DeckKind::Bank, Some(entity)) => entity
                .bank_pane()
                .map_or(ScrollArea::Body, ScrollArea::Bank),
            _ => ScrollArea::Body,
        };
        Some(target)
    }

    pub fn tile_id(self) -> Option<TileId> {
        self.tile
    }

    pub fn deck(self) -> DeckKind {
        self.deck
    }

    pub(super) fn mixer_strip(self) -> Option<RackRef> {
        match self.area {
            ScrollArea::MixerStrip(rack) => Some(rack),
            _ => None,
        }
    }

    pub(super) fn macro_strip(self) -> bool {
        self.area == ScrollArea::MacroStrip
    }

    pub(super) fn bank_pane(self) -> Option<BankPane> {
        match self.area {
            ScrollArea::Bank(pane) => Some(pane),
            _ => None,
        }
    }
}

/// Viewport commands dispatched through [`App::view`].
#[derive(Clone, Debug, PartialEq)]
pub enum ViewportOp {
    ScrollDeck {
        target: ViewportTarget,
        delta_x: f32,
        delta_y: f32,
    },
    ScrollGraph {
        target: ViewportTarget,
        window: crate::layout::GraphWindow,
        delta_x: f32,
        delta_y: f32,
    },
    ZoomDeckHorizontal {
        target: ViewportTarget,
        factor: f32,
        anchor: Option<TimeAnchor>,
    },
    ZoomDeckVertical {
        target: ViewportTarget,
        factor: f32,
    },
    ResetDeckZoom {
        target: ViewportTarget,
    },
}

/// Viewport scroll and zoom can only adjust view state, feedback, or deck scroll targets.
pub(in crate::controller) enum ViewportOutcome {
    Done,
    Message(String),
    LeaveFollow,
    TakeScroll(isize),
    ScrollDevices(isize),
}

impl ViewportOp {
    pub(in crate::controller) fn resolve(
        self,
        workspace: &mut crate::workspace::Workspace,
        playback: &Playback,
        assets: &AssetCatalogs,
        input: &Input,
    ) -> ViewportOutcome {
        let (target, change) = match self {
            Self::ScrollDeck {
                target,
                delta_x,
                delta_y,
            } => {
                return workspace.scroll_at(
                    playback,
                    assets,
                    input,
                    target,
                    (delta_x, delta_y),
                    None,
                )
            }
            Self::ScrollGraph {
                target,
                window,
                delta_x,
                delta_y,
            } => {
                return workspace.scroll_at(
                    playback,
                    assets,
                    input,
                    target,
                    (delta_x, delta_y),
                    Some(window),
                )
            }
            Self::ZoomDeckHorizontal {
                target,
                factor,
                anchor,
            } => (target, ZoomChange::Horizontal(Zoom::Scale(factor, anchor))),
            Self::ZoomDeckVertical { target, factor } => (target, ZoomChange::Vertical(factor)),
            Self::ResetDeckZoom { target } => (target, ZoomChange::Horizontal(Zoom::Reset)),
        };
        workspace
            .zoom_at(playback, assets, target, change)
            .map_or(ViewportOutcome::Done, ViewportOutcome::Message)
    }
}
