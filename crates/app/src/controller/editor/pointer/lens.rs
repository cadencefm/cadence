//! A projected command is valid only for the tile, document and subject it
//! was measured against. The current focus must not substitute another lens.
use super::graph::GraphOutcome;
use super::sound::SoundOutcome;
use super::*;
use crate::document::ZoneIdentity;
use crate::sample_deck::SampleOutcome;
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
    GraphNode { col: usize, row: usize },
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
    pub(crate) fn reveal(
        self,
        workspace: &mut crate::workspace::Workspace,
        document: &Document,
        assets: &AssetCatalogs,
        tile: Option<TileId>,
    ) -> Option<()> {
        if tile != Some(self.source.tile) || !self.source.is_current(document, workspace, assets) {
            return None;
        }
        workspace.focus_visible_tile(document.project(), self.source.tile)?;
        match (self.source.subject, self.item) {
            (Subject::Graph { mode, .. }, HoverItem::GraphNode { col, row }) => {
                workspace.pick_graph_node(
                    document.project(),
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
            ) => {
                workspace.select_signal_graph_cable(document, tile, index)?;
            }
            (
                Subject::Sample {
                    rack, zone, module, ..
                },
                HoverItem::SampleFrame(frame),
            ) => {
                workspace.seek_media(
                    document,
                    assets,
                    module_sample_key(rack, zone, module),
                    frame,
                );
            }
            (
                Subject::Sample {
                    rack, zone, module, ..
                },
                HoverItem::SampleSlice(index),
            ) => {
                let key = module_sample_key(rack, zone, module);
                let frame = crate::param_ops::sampler_module(document.project(), key)?
                    .slices
                    .get(index)?
                    .frame;
                workspace.seek_media(document, assets, key, frame);
            }
            (Subject::Sample { .. }, HoverItem::SampleToolbar(index)) => {
                workspace.select_sample_field(index)?;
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
    pub(crate) fn project(
        document: &crate::Document,
        assets: &crate::AssetCatalogs,
        tile: TileId,
        view: &DeckView,
    ) -> Option<Self> {
        let subject = match view {
            DeckView::Graph(_) | DeckView::Composition(_) => Subject::Graph {
                mode: if matches!(view, DeckView::Graph(_)) {
                    GraphMode::Signal
                } else {
                    GraphMode::Composition
                },
                document: document.generation(),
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
                    identity: document.zone_identity(rack, zone)?,
                }
            }
            DeckView::Sample(view) => {
                return Self::sample_for_target(
                    document,
                    assets,
                    tile,
                    (view.rack_id, view.zone_id, view.module_id),
                )
            }
            _ => return None,
        };
        Some(Self {
            tile,
            subject,
            revision: document.revision(),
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
        document: &crate::Document,
        assets: &crate::AssetCatalogs,
        tile: TileId,
        (rack, zone, module): (Id, u16, u16),
    ) -> Option<Self> {
        Self::sample_for_target_in(document, assets.resolved(), tile, (rack, zone, module))
    }

    pub(crate) fn authored_sample_for_target(
        document: &crate::Document,
        assets: &crate::AssetCatalogs,
        tile: TileId,
        (rack, zone, module): (Id, u16, u16),
    ) -> Option<Self> {
        Self::sample_for_target_in(
            document,
            document.authored_samples(assets),
            tile,
            (rack, zone, module),
        )
    }

    fn sample_for_target_in(
        document: &crate::Document,
        samples: &crate::controller::dispatch::playback::assets::ResolvedSamples,
        tile: TileId,
        (rack, zone, module): (Id, u16, u16),
    ) -> Option<Self> {
        let identity = document.zone_identity(rack, zone)?;
        let buffer = samples
            .sample(cadence_core::rack::module_sample_key(rack, zone, module))
            .map(|sample| Buffer(Arc::downgrade(sample)));
        Some(Self {
            tile,
            revision: document.revision(),
            subject: Subject::Sample {
                rack,
                zone,
                module,
                identity,
                buffer,
            },
        })
    }

    pub(crate) fn current_authored_sample(
        &self,
        document: &Document,
        workspace: &crate::workspace::Workspace,
        assets: &AssetCatalogs,
    ) -> Option<(Id, u16, u16)> {
        let Subject::Sample {
            rack,
            zone,
            module,
            identity,
            buffer,
        } = &self.subject
        else {
            return None;
        };
        let valid = self.tile == workspace.layout().focus()
            && self.revision == document.revision()
            && document.zone_identity(*rack, *zone).as_ref() == Some(identity)
            && workspace.sample_target_at(document.authored_project(), Some(self.tile))
                == Some((*rack, *zone, *module))
            && document
                .authored_samples(assets)
                .sample(cadence_core::rack::module_sample_key(*rack, *zone, *module))
                .map(|s| Buffer(Arc::downgrade(s)))
                == *buffer;
        valid.then_some((*rack, *zone, *module))
    }

    pub(crate) fn is_current(
        &self,
        document: &Document,
        workspace: &crate::workspace::Workspace,
        assets: &AssetCatalogs,
    ) -> bool {
        self.revision == document.revision() && self.has_subject(document, workspace, assets)
    }

    fn has_subject(
        &self,
        document: &Document,
        workspace: &crate::workspace::Workspace,
        assets: &AssetCatalogs,
    ) -> bool {
        let tile = Some(self.tile);
        match &self.subject {
            Subject::Graph {
                mode,
                document: generation,
            } => {
                document.generation() == *generation
                    && workspace
                        .lens_at(DeckKind::Graph, tile)
                        .is_some_and(|deck| deck.state.graph.mode() == *mode)
            }
            Subject::Voice {
                rack,
                zone,
                tab,
                identity,
            } => {
                document.zone_identity(*rack, *zone).as_ref() == Some(identity)
                    && workspace.lens_at(DeckKind::Rack, tile).is_some_and(|deck| {
                        deck.target == crate::layout::Target::Rack(RackRef::Rack(*rack))
                            && deck.state.rack.tab == *tab
                            && document
                                .project()
                                .voice_patch(*rack)
                                .and_then(|patch| {
                                    patch
                                        .zones
                                        .get(patch.clamp_zone_index(deck.state.rack.zone_cursor))
                                })
                                .is_some_and(|z| z.id == *zone)
                    })
            }
            Subject::Sample {
                rack,
                zone,
                module,
                identity,
                buffer,
            } => {
                document.zone_identity(*rack, *zone).as_ref() == Some(identity)
                    && workspace.sample_target_at(document.project(), tile)
                        == Some((*rack, *zone, *module))
                    && assets
                        .resolved()
                        .sample(cadence_core::rack::module_sample_key(*rack, *zone, *module))
                        .map(|s| Buffer(Arc::downgrade(s)))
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

/// Projected tile operations retain their own narrow lens outcome type.
pub(in crate::controller) enum LensOutcome {
    Done,
    Graph(GraphOutcome),
    Sound(SoundOutcome),
    Sample(SampleOutcome),
}

/// Revealing a hovered target can only move a cursor, visit a section, move the take bar, or highlight a device row.
pub(in crate::controller) enum RevealOutcome {
    Done,
    Cursor(Cursor),
    Visit(crate::workspace::Visit),
    TakeMove(usize),
    SelectDevice(devices::Row),
}

impl LensOp {
    pub(in crate::controller) fn resolve(
        self,
        workspace: &mut crate::workspace::Workspace,
        playback: &Playback,
        assets: &AssetCatalogs,
        drag: PointerDragSession,
    ) -> Result<LensOutcome> {
        let source = self.source;
        let document = playback.document();
        if workspace.layout().focus() != source.tile {
            return Ok(LensOutcome::Done);
        }
        let revision_ok = if matches!(self.action, Action::Sample(_)) {
            drag.accepts_revision(source.revision, document.revision())
        } else {
            source.revision == document.revision()
        };
        if !revision_ok || !source.has_subject(document, workspace, assets) {
            return Ok(LensOutcome::Done);
        }
        match (source.subject, self.action) {
            (Subject::Graph { mode, .. }, Action::Graph(op)) => {
                Ok(LensOutcome::Graph(op.resolve(document, workspace, mode)))
            }
            (Subject::Voice { rack, zone, .. }, Action::Sound(op)) => op
                .resolve(document, workspace, assets, rack, zone)
                .map(LensOutcome::Sound),
            (
                Subject::Sample {
                    rack, zone, module, ..
                },
                Action::Sample(op),
            ) => op
                .resolve(
                    playback,
                    assets,
                    workspace,
                    module_sample_key(rack, zone, module),
                    drag,
                )
                .map(LensOutcome::Sample),
            _ => Ok(LensOutcome::Done),
        }
    }
}

impl crate::workspace::Workspace {
    pub(in crate::controller) fn radial_origin(&self) -> RadialOrigin {
        self.hovered_context()
            .map_or(RadialOrigin::Keyboard, |hit| RadialOrigin::Pointer {
                x: hit.cursor_pos[0],
                y: hit.cursor_pos[1],
            })
    }
}

impl HoveredContext {
    pub(in crate::controller::editor) fn reveal(
        self,
        w: &mut crate::workspace::Workspace,
        doc: &Document,
        assets: &AssetCatalogs,
        parameters: Parameters<'_>,
        input: &Input,
    ) -> Option<RevealOutcome> {
        let project = doc.project();
        if !matches!(self.entity, Some(HoveredEntity::Lens(_))) {
            if let Some(tile) = self.tile.or_else(|| w.layout().find_kind(self.deck?)) {
                w.focus_visible_tile(project, tile)?;
            }
        }
        let Some(entity) = self.entity else {
            return Some(RevealOutcome::Done);
        };
        match entity {
            HoveredEntity::ArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }
            | HoveredEntity::OrbitPlacement(crate::layout::MaterialOccurrence {
                lane: lane_id,
                placement: placement_id,
                song_step: start_step,
                ..
            }) => {
                if !w.has_arrange_multi_selection() {
                    w.pick_placement(project, lane_id, placement_id, start_step)
                        .then_some(())?;
                }
            }
            HoveredEntity::ArrangeLane { lane_id } => {
                if !w.has_arrange_multi_selection() {
                    return Some(RevealOutcome::Cursor(Cursor::Lane(lane_id)));
                }
            }
            HoveredEntity::ArrangeSection { instance_id } => {
                if !w.has_arrange_multi_selection() {
                    let start = project.instance(instance_id)?.start_step;
                    return Some(RevealOutcome::Cursor(Cursor::Score(None, start)));
                }
            }
            HoveredEntity::ArrangeStep { step } => {
                if !w.has_arrange_multi_selection() {
                    return Some(RevealOutcome::Cursor(Cursor::Score(None, step)));
                }
            }
            HoveredEntity::PatternNote {
                node_id,
                step,
                voice,
                ..
            } => {
                if w.selection().node() == Some(node_id) && !w.has_pattern_multi_selection() {
                    return Some(RevealOutcome::Cursor(Cursor::Note { step, voice }));
                }
            }
            HoveredEntity::PatternStep { node_id, step } => {
                if w.selection().node() == Some(node_id) && !w.has_pattern_multi_selection() {
                    return Some(RevealOutcome::Cursor(Cursor::Step(step)));
                }
            }
            HoveredEntity::PatternSource { node_id } => {
                if let Some(pos) = w
                    .selection()
                    .node()
                    .and_then(|id| project.node(id))
                    .map(|n| n.body.sources())
                    .and_then(|s| s.into_iter().position(|id| id == node_id))
                {
                    return Some(RevealOutcome::Cursor(Cursor::Source(pos)));
                }
            }
            HoveredEntity::RackModule {
                rack_id,
                zone_id,
                module_id,
                panel_slot,
                patchbay_pos,
            } => {
                if w.detail() == Detail::Rack(RackRef::Rack(rack_id)) {
                    if let Some(zone) = w
                        .active_rack_zone(project, rack_id)
                        .filter(|z| z.id == zone_id)
                    {
                        if panel_slot.is_some() {
                            if let Some(index) = zone.modules.iter().position(|m| m.id == module_id)
                            {
                                return Some(RevealOutcome::Cursor(Cursor::Panel(index + 1)));
                            }
                        } else if patchbay_pos.is_some() {
                            w.reveal_patchbay_module(project, rack_id, zone_id, module_id);
                        }
                    }
                }
            }
            HoveredEntity::RackZone {
                rack_id, zone_id, ..
            } => {
                if w.detail() == Detail::Rack(RackRef::Rack(rack_id)) {
                    w.select_zone(
                        project,
                        rack_id,
                        crate::workspace::ZoneChoice::Id(zone_id),
                        None,
                    );
                }
            }
            HoveredEntity::RackCable {
                rack_id,
                zone_id,
                cable_id,
            } => {
                if w.detail() == Detail::Rack(RackRef::Rack(rack_id)) {
                    w.select_patchbay_cable(project, rack_id, zone_id, cable_id);
                }
            }
            HoveredEntity::ControlRow { row, .. } => {
                return Some(RevealOutcome::Cursor(Cursor::Control(row)));
            }
            HoveredEntity::Effect { device_id, .. } => {
                if let Some(pos) = Controls::new(w, parameters, doc.flags())
                    .rows()
                    .iter()
                    .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == device_id))
                {
                    return Some(RevealOutcome::Cursor(Cursor::Control(pos)));
                }
            }
            HoveredEntity::MixerRack { rack, slot } => {
                if w.select_mixer_strip(project, rack) {
                    if let Some(slot) = slot {
                        return Some(RevealOutcome::Cursor(Cursor::Mixer(slot)));
                    }
                }
            }
            HoveredEntity::BankSection { index } => {
                let id = commands::performance::PerformanceBank::new(project, input)
                    .sections()
                    .nth(index)?;
                return Some(RevealOutcome::Visit(crate::workspace::Visit::Section {
                    id,
                    focus: false,
                }));
            }
            HoveredEntity::BankSlot { lane_idx, slot_idx } => {
                w.focus_bank_slot(
                    project,
                    crate::workspace::BankTarget::Slot {
                        lane: lane_idx,
                        slot: slot_idx,
                    },
                )?;
            }
            HoveredEntity::BankMaterial { index } => {
                let id = w.bank().query().visible_nodes(project).nth(index)?.id;
                w.focus_bank_pane(crate::BankPane::Material);
                w.browse_material(Some(id));
            }
            HoveredEntity::BankPane(pane) => {
                w.focus_bank_pane(pane);
            }
            HoveredEntity::MacroSlot { index, binding } => {
                return Some(RevealOutcome::Cursor(Cursor::MacroBinding {
                    index,
                    binding,
                }));
            }
            HoveredEntity::Lens(hit) => hit.reveal(w, doc, assets, self.tile)?,
            HoveredEntity::TakeBar { bar_index } => {
                return Some(RevealOutcome::TakeMove(bar_index));
            }
            HoveredEntity::DevicesRow { row } => {
                return Some(RevealOutcome::SelectDevice(devices::Row::At(row)));
            }
        }
        Some(RevealOutcome::Done)
    }
}
