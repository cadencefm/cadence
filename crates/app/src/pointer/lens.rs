//! A projected command is valid only for the tile, document and subject it
//! was measured against. The current focus must not substitute another lens.
use super::*;
use crate::document::ZoneIdentity;
use crate::view::{DeckView, FrameView, RackLensVisualView};
use std::sync::{Arc, Weak};

#[derive(Clone, Debug)]
struct Buffer(Weak<SampleData>);

impl PartialEq for Buffer {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Subject {
    Graph {
        mode: GraphMode,
        document: crate::generation::Generation,
        revision: u64,
    },
    Voice {
        rack: Id,
        zone: u16,
        tab: RackTab,
        identity: ZoneIdentity,
        revision: u64,
    },
    Sample {
        rack: Id,
        zone: u16,
        module: u16,
        identity: ZoneIdentity,
        buffer: Buffer,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct LensSource {
    tile: TileId,
    subject: Subject,
}

impl FrameView {
    pub fn lens_source(&self, tile: TileId) -> Option<LensSource> {
        self.decks
            .iter()
            .find(|slot| slot.id == tile)?
            .lens_source
            .clone()
    }
}

impl LensSource {
    pub(crate) fn project(app: &App, tile: TileId, view: &DeckView) -> Option<Self> {
        let subject = match view {
            DeckView::Graph(_) | DeckView::Composition(_) => Subject::Graph {
                mode: if matches!(view, DeckView::Graph(_)) {
                    GraphMode::Signal
                } else {
                    GraphMode::Composition
                },
                document: app.doc.generation(),
                revision: app.revision(),
            },
            DeckView::Rack(view) => {
                let RackLensVisualView::Voice(voice) = &view.visual else {
                    return None;
                };
                let rack = view.rack_ref.id()?;
                let zone = voice.active_zone_id;
                Subject::Voice {
                    rack,
                    zone,
                    tab: voice.active_tab,
                    identity: app.doc.zone_identity(rack, zone)?,
                    revision: app.revision(),
                }
            }
            DeckView::Sample(view) => Subject::Sample {
                rack: view.rack_id,
                zone: view.zone_id,
                module: view.module_id,
                identity: app.doc.zone_identity(view.rack_id, view.zone_id)?,
                buffer: Buffer(Arc::downgrade(&app.loaded_sample_for(
                    view.rack_id,
                    view.zone_id,
                    view.module_id,
                )?)),
            },
            _ => return None,
        };
        Some(LensSource { tile, subject })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LensOp {
    source: LensSource,
    action: Action,
}

#[derive(Clone, Debug, PartialEq)]
enum Action {
    Graph(GraphOp),
    Sound(SoundOp),
    Sample(SampleOp),
}

impl LensSource {
    pub fn tile(&self) -> TileId {
        self.tile
    }

    pub fn graph(self, action: GraphOp) -> LensOp {
        LensOp {
            source: self,
            action: Action::Graph(action),
        }
    }

    pub fn sound(self, action: SoundOp) -> LensOp {
        LensOp {
            source: self,
            action: Action::Sound(action),
        }
    }

    pub fn sample(self, action: SampleOp) -> LensOp {
        LensOp {
            source: self,
            action: Action::Sample(action),
        }
    }
}

impl LensOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        let LensSource { tile, subject } = self.source;
        if app.layout().focus() != tile {
            return Ok(Outcome::default());
        }
        match (subject, self.action) {
            (
                Subject::Graph {
                    mode,
                    document,
                    revision,
                },
                Action::Graph(op),
            ) if app.doc.generation() == document
                && app.revision() == revision
                && app
                    .workspace
                    .lens_at(DeckKind::Graph, Some(tile))
                    .is_some_and(|deck| deck.state.graph.mode() == mode) =>
            {
                op.dispatch(app)
            }
            (
                Subject::Voice {
                    rack,
                    zone,
                    tab,
                    identity,
                    revision,
                },
                Action::Sound(op),
            ) if app.revision() == revision
                && app.doc.zone_identity(rack, zone).as_ref() == Some(&identity)
                && app
                    .workspace
                    .lens_at(DeckKind::Rack, Some(tile))
                    .is_some_and(|deck| {
                        deck.target == crate::layout::Target::Rack(RackRef::Rack(rack))
                            && deck.state.rack.tab == tab
                    })
                && app.active_rack_zone(rack).is_some_and(|z| z.id == zone) =>
            {
                op.dispatch(app)
            }
            (
                Subject::Sample {
                    rack,
                    zone,
                    module,
                    identity,
                    buffer,
                },
                Action::Sample(op),
            ) if app.doc.zone_identity(rack, zone).as_ref() == Some(&identity)
                && app.sample_target_at(Some(tile)) == Some((rack, zone, module))
                && app
                    .loaded_sample_for(rack, zone, module)
                    .is_some_and(|s| buffer.0.ptr_eq(&Arc::downgrade(&s))) =>
            {
                op.dispatch(app)
            }
            _ => Ok(Outcome::default()),
        }
    }
}
