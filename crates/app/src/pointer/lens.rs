//! A projected command is valid only for the tile, document and subject it
//! was measured against. The current focus must not substitute another lens.
use super::*;
use crate::document::ZoneIdentity;
use crate::view::{DeckView, FrameView, RackLensVisualView};
use std::sync::{Arc, Weak};

#[derive(Clone, Debug)]
struct Buffer(Weak<SampleData>);

impl Eq for Buffer {}

impl PartialEq for Buffer {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Subject {
    Mixer(crate::generation::Generation),
    Graph {
        mode: GraphMode,
        document: crate::generation::Generation,
    },
    Voice {
        rack: Id,
        zone: u16,
        tab: RackTab,
        identity: ZoneIdentity,
    },
    Sample {
        rack: Id,
        zone: u16,
        module: u16,
        identity: ZoneIdentity,
        buffer: Option<Buffer>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LensSource {
    tile: TileId,
    subject: Subject,
    revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverItem {
    Mixer {
        rack: RackRef,
        slot: Option<MixerSlot>,
    },
    GraphNode {
        col: usize,
        row: usize,
    },
    SignalCable(usize),
    SampleSlice(usize),
    SampleFrame(usize),
    SampleToolbar(usize),
}

/// Keyboard gestures retain the same projection as the pointer hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LensHover {
    source: LensSource,
    item: HoverItem,
}

impl LensHover {
    pub(crate) fn mixer(&self) -> Option<(RackRef, Option<MixerSlot>)> {
        match (&self.source.subject, self.item) {
            (Subject::Mixer(_), HoverItem::Mixer { rack, slot }) => Some((rack, slot)),
            _ => None,
        }
    }

    pub(crate) fn current_mixer(
        &self,
        app: &App,
        tile: TileId,
    ) -> Option<(RackRef, Option<MixerSlot>)> {
        if self.source.tile != tile || !self.source.is_current(app) {
            return None;
        }
        self.mixer()
    }

    /// Whether the lens still draws exactly what was under the pointer.
    pub(crate) fn is_current(&self, app: &App) -> bool {
        self.source.is_current(app)
    }

    /// Focus the lens and select the item. Edits made since the pointer was there are fine as
    /// long as the lens still shows the same subject.
    pub(crate) fn reveal(self, app: &mut App, tile: Option<TileId>) -> Option<()> {
        if tile != Some(self.source.tile) || !self.source.has_subject(app) {
            return None;
        }
        app.focus_tile(self.source.tile);
        match (self.source.subject, self.item) {
            (Subject::Mixer(_), HoverItem::Mixer { rack, slot }) => {
                let owners = app.owners();
                if !owners
                    .workspace
                    .select_mixer_strip(owners.doc.project(), rack)
                {
                    return None;
                }
                if let Some(slot) = slot {
                    app.set_mixer_slot(slot);
                }
            }
            (Subject::Graph { mode, .. }, HoverItem::GraphNode { col, row }) => {
                let owners = app.owners();
                owners.workspace.pick_graph_node(
                    owners.doc.project(),
                    tile,
                    mode,
                    col,
                    row,
                    crate::workspace::GraphPick::Reveal,
                )?;
            }
            (
                Subject::Graph {
                    mode: GraphMode::Signal,
                    ..
                },
                HoverItem::SignalCable(index),
            ) => app.select_signal_graph_cable(tile, index),
            (
                Subject::Sample {
                    rack, zone, module, ..
                },
                HoverItem::SampleFrame(frame),
            ) => app.seek_sample_frame((rack, zone, module), frame),
            (
                Subject::Sample {
                    rack, zone, module, ..
                },
                HoverItem::SampleSlice(index),
            ) => app.seek_sample_slice((rack, zone, module), index),
            (Subject::Sample { .. }, HoverItem::SampleToolbar(index)) => {
                app.workspace_mut().select_sample_field(index)?;
            }
            _ => return None,
        }
        Some(())
    }
}

impl FrameView {
    pub fn lens_hover(&self, tile: TileId, item: HoverItem) -> Option<HoveredEntity> {
        Some(HoveredEntity::Lens(LensHover {
            source: self.lens_source(tile)?,
            item,
        }))
    }

    pub fn lens_sources(&self) -> impl Iterator<Item = &LensSource> {
        self.decks
            .iter()
            .filter_map(|slot| slot.lens_source.as_ref())
    }

    pub fn focused_lens_source(&self) -> Option<LensSource> {
        self.lens_source(self.focused)
    }

    pub fn lens_source(&self, tile: TileId) -> Option<LensSource> {
        self.lens_sources()
            .find(|source| source.tile == tile)
            .cloned()
    }
}

impl LensSource {
    pub(crate) fn project(app: &App, tile: TileId, view: &DeckView) -> Option<Self> {
        let subject = match view {
            DeckView::Mixer(_) => Subject::Mixer(app.doc().generation()),
            DeckView::Graph(_) | DeckView::Composition(_) => Subject::Graph {
                mode: if matches!(view, DeckView::Graph(_)) {
                    GraphMode::Signal
                } else {
                    GraphMode::Composition
                },
                document: app.doc().generation(),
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
                    identity: app.doc().zone_identity(rack, zone)?,
                }
            }
            DeckView::Sample(view) => {
                return Self::sample_for_target(
                    app,
                    tile,
                    (view.rack_id, view.zone_id, view.module_id),
                )
            }
            _ => return None,
        };
        Some(Self {
            tile,
            subject,
            revision: app.revision(),
        })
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
    pub(crate) fn sample_for_target(
        app: &App,
        tile: TileId,
        (rack, zone, module): (Id, u16, u16),
    ) -> Option<Self> {
        let identity = app.doc().zone_identity(rack, zone)?;
        let buffer = app
            .loaded_sample_for(rack, zone, module)
            .map(|sample| Buffer(Arc::downgrade(&sample)));
        Some(Self {
            tile,
            revision: app.revision(),
            subject: Subject::Sample {
                rack,
                zone,
                module,
                identity,
                buffer,
            },
        })
    }

    pub(crate) fn current_sample(&self, app: &App) -> Option<(Id, u16, u16)> {
        let Subject::Sample {
            rack, zone, module, ..
        } = self.subject
        else {
            return None;
        };
        (self.tile == app.layout().focus() && self.is_current(app)).then_some((rack, zone, module))
    }

    pub(crate) fn is_current(&self, app: &App) -> bool {
        self.revision == app.revision() && self.has_subject(app)
    }

    fn has_subject(&self, app: &App) -> bool {
        let tile = Some(self.tile);
        match &self.subject {
            Subject::Mixer(document) => {
                app.doc().generation() == *document
                    && app.workspace().lens_at(DeckKind::Mixer, tile).is_some()
            }
            Subject::Graph { mode, document } => {
                app.doc().generation() == *document
                    && app
                        .workspace()
                        .lens_at(DeckKind::Graph, tile)
                        .is_some_and(|deck| deck.state.graph.mode() == *mode)
            }
            Subject::Voice {
                rack,
                zone,
                tab,
                identity,
            } => {
                app.doc().zone_identity(*rack, *zone).as_ref() == Some(identity)
                    && app
                        .workspace()
                        .lens_at(DeckKind::Rack, tile)
                        .is_some_and(|deck| {
                            deck.target == crate::layout::Target::Rack(RackRef::Rack(*rack))
                                && deck.state.rack.tab == *tab
                        })
                    && app.active_rack_zone(*rack).is_some_and(|z| z.id == *zone)
            }
            Subject::Sample {
                rack,
                zone,
                module,
                identity,
                buffer,
            } => {
                app.doc().zone_identity(*rack, *zone).as_ref() == Some(identity)
                    && app.sample_target_at(tile) == Some((*rack, *zone, *module))
                    && app
                        .loaded_sample_for(*rack, *zone, *module)
                        .map(|s| Buffer(Arc::downgrade(&s)))
                        == *buffer
            }
        }
    }

    pub fn tile(&self) -> TileId {
        self.tile
    }

    /// Marker motion may advance the project while retaining the same decoded audio.
    pub fn matches_sample(&self, frame: &FrameView) -> bool {
        let drag = frame.interaction.drag;
        matches!(self.subject, Subject::Sample { .. })
            && (!drag.is_active() || frame.focused == self.tile)
            && frame.lens_sources().any(|current| {
                current.tile == self.tile
                    && current.subject == self.subject
                    && drag.accepts_revision(self.revision, current.revision)
            })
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
        let source = self.source;
        if app.layout().focus() != source.tile || app.has_blocking_overlay() {
            return Ok(Outcome::default());
        }
        let current = if matches!(self.action, Action::Sample(_)) {
            app.pointer_drag_session()
                .accepts_revision(source.revision, app.revision())
                && source.has_subject(app)
        } else {
            source.is_current(app)
        };
        if !current {
            return Ok(Outcome::default());
        }
        match (source.subject, self.action) {
            (Subject::Graph { mode, .. }, Action::Graph(op)) => op.dispatch(app, mode),
            (Subject::Voice { rack, zone, .. }, Action::Sound(op)) => op.dispatch(app, rack, zone),
            (
                Subject::Sample {
                    rack, zone, module, ..
                },
                Action::Sample(op),
            ) => op.dispatch(app, rack, zone, module),
            _ => Ok(Outcome::default()),
        }
    }
}
