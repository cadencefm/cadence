//! A hit row belongs to one rendered lens. Compare the underlying object on
//! release and on a second click, even when both rows occupy identical bounds.
use super::*;
use cadence_app::pointer::LensSource;
use cadence_app::view::{GraphEdgeKind, GraphTarget};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum LensHit {
    Missing,
    Resolved(LensSource, Subject),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Subject {
    Lens,
    GraphNode(GraphTarget),
    SignalCable(GraphTarget, GraphTarget, GraphEdgeKind),
    Zone(u16),
    Module(Option<u16>),
    RackCable(u16),
    Waveform(WaveformAxis),
}

impl LensHit {
    pub(super) fn capture(
        tile: Option<TileId>,
        target: HitTarget,
        frame: &FrameView,
        hits: &HitMap,
    ) -> Option<Self> {
        match target {
            HitTarget::Graph(
                GraphHit::SignalNode { .. }
                | GraphHit::CompNode { .. }
                | GraphHit::SignalCable(_)
                | GraphHit::ModeToggle(_),
            )
            | HitTarget::Rack(
                RackHit::Tab(_)
                | RackHit::ScrollQuickStrip { .. }
                | RackHit::ToggleKitGrid
                | RackHit::ModulePill(_)
                | RackHit::BrowseModule(_)
                | RackHit::ModuleBypass(_)
                | RackHit::OpenSampleDeck { .. }
                | RackHit::KitZoneCard(_)
                | RackHit::ZonePill(_)
                | RackHit::ZoneBlock { .. }
                | RackHit::ZoneMute(_)
                | RackHit::ZoneSolo(_)
                | RackHit::PatchbayNode { .. }
                | RackHit::PatchbayPort { .. }
                | RackHit::PatchbayCable { .. },
            )
            | HitTarget::Sample(_) => {}
            _ => return None,
        }
        Some(
            tile.and_then(|id| Self::resolve(id, target, frame, hits))
                .unwrap_or(Self::Missing),
        )
    }

    fn resolve(tile: TileId, target: HitTarget, frame: &FrameView, hits: &HitMap) -> Option<Self> {
        let source = frame.lens_source(tile)?;
        let deck = frame.decks.iter().find(|slot| slot.id == tile)?;
        let subject = match (target, &deck.view) {
            (
                HitTarget::Graph(GraphHit::ModeToggle(_)),
                DeckView::Graph(_) | DeckView::Composition(_),
            ) => Subject::Lens,
            (HitTarget::Graph(GraphHit::SignalNode { col, row }), DeckView::Graph(graph)) => {
                Subject::GraphNode(graph.columns.get(col)?.nodes.get(row)?.target)
            }
            (HitTarget::Graph(GraphHit::CompNode { col, row }), DeckView::Composition(graph)) => {
                Subject::GraphNode(graph.columns.get(col)?.nodes.get(row)?.target.into())
            }
            (HitTarget::Graph(GraphHit::SignalCable(index)), DeckView::Graph(graph)) => {
                let edge = graph.edges.get(index)?;
                let from = graph
                    .columns
                    .get(edge.from_col)?
                    .nodes
                    .get(edge.from_row)?
                    .target;
                let to = graph
                    .columns
                    .get(edge.to_col)?
                    .nodes
                    .get(edge.to_row)?
                    .target;
                Subject::SignalCable(from, to, edge.kind)
            }
            (HitTarget::Rack(hit), DeckView::Rack(view)) => {
                let RackLensVisualView::Voice(voice) = &view.visual else {
                    return None;
                };
                match hit {
                    RackHit::Tab(_) | RackHit::ToggleKitGrid | RackHit::ScrollQuickStrip { .. } => {
                        Subject::Lens
                    }
                    RackHit::ZonePill(row)
                    | RackHit::ZoneMute(row)
                    | RackHit::ZoneSolo(row)
                    | RackHit::KitZoneCard(row) => Subject::Zone(voice.zones.get(row)?.id),
                    RackHit::ZoneBlock { zone_id } => {
                        Subject::Zone(voice.zones.iter().find(|z| z.id == zone_id)?.id)
                    }
                    RackHit::ModulePill(slot) | RackHit::BrowseModule(slot) => {
                        Subject::Module(voice.modules.get(slot)?.module_id)
                    }
                    RackHit::PatchbayNode {
                        col,
                        row,
                        module_id,
                    } => Subject::Module(Some(
                        voice
                            .patchbay
                            .nodes
                            .iter()
                            .find(|n| n.col == col && n.row == row && n.module_id == module_id)?
                            .module_id,
                    )),
                    RackHit::PatchbayPort { module_id, .. }
                    | RackHit::OpenSampleDeck { module_id }
                    | RackHit::ModuleBypass(module_id) => Subject::Module(Some(module_id)),
                    RackHit::PatchbayCable { cable_id } => Subject::RackCable(cable_id),
                    _ => return None,
                }
            }
            (
                HitTarget::Sample(
                    SampleHit::CropStart
                    | SampleHit::CropEnd
                    | SampleHit::LoopStart
                    | SampleHit::LoopEnd
                    | SampleHit::SliceFlag(_)
                    | SampleHit::WaveformCanvas,
                ),
                DeckView::Sample(view),
            ) => Subject::Waveform(WaveformAxis::capture(hits, tile, view)?),
            (HitTarget::Sample(_), DeckView::Sample(_)) => Subject::Lens,
            _ => return None,
        };
        Some(Self::Resolved(source, subject))
    }
}
