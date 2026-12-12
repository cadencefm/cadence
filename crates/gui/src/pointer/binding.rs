//! Wire gestures keep their source identity across tile boundaries. The host
//! validates the final drop again against the current document.
use super::*;
use cadence_app::view::MaterialStreamKind;

pub(super) fn source_for_hit(
    target: HitTarget,
    tile: Option<TileId>,
    frame: &FrameView,
) -> Option<BindingSource> {
    let slot = frame.decks.iter().find(|d| Some(d.id) == tile)?;
    match (target, &slot.view) {
        (HitTarget::Macros(MacroHit::AssignHandle(index)), _) => Some(BindingSource::Macro(index)),
        (HitTarget::Bank(BankHit::MaterialRow(index)), DeckView::Bank(bank)) => {
            let material = bank.patterns.get(index)?;
            material
                .normalized_values
                .then_some(BindingSource::Values(material.id))
        }
        (
            HitTarget::Pattern(
                PatternHit::StageChip { node_id, .. }
                | PatternHit::SideInput { node_id, .. }
                | PatternHit::MonitorHeader { node_id, .. }
                | PatternHit::PatchbayNode { node_id, .. },
            ),
            DeckView::Pattern(pattern),
        ) => {
            let rack = pattern.material_rack.as_ref()?;
            let normalized =
                rack.stages
                    .iter()
                    .any(|s| s.id == node_id && s.stream_kind == MaterialStreamKind::Normalized)
                    || rack.side_inputs.iter().any(|s| {
                        s.id == node_id && s.stream_kind == MaterialStreamKind::Normalized
                    })
                    || rack.monitors.iter().any(|s| {
                        s.id == node_id && s.stream_kind == MaterialStreamKind::Normalized
                    })
                    || rack.patchbay.as_ref().is_some_and(|graph| {
                        graph.nodes.iter().any(|s| {
                            s.id == node_id && s.stream_kind == MaterialStreamKind::Normalized
                        })
                    });
            normalized.then_some(BindingSource::Values(node_id))
        }
        (
            HitTarget::Rack(RackHit::ModulatorPill(id) | RackHit::AddModLink(id)),
            DeckView::Rack(rack),
        ) => Some(BindingSource::RackMod {
            rack: rack.rack_ref,
            id,
        }),
        (HitTarget::Rack(RackHit::ModulePill(index)), DeckView::Rack(rack)) => {
            let RackLensVisualView::Voice(voice) = &rack.visual else {
                return None;
            };
            let module = voice.modules.get(index)?;
            match module.kind? {
                ModuleKindTag::Lfo | ModuleKindTag::Env => Some(BindingSource::VoiceMod {
                    rack: rack.rack_ref.id()?,
                    zone: voice.active_zone_id,
                    module: module.module_id?,
                }),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(super) fn drop_target(
    source: BindingSource,
    position: [f32; 2],
    frame: &FrameView,
    hits: &HitMap,
) -> Option<(ParamRef, Rect, String)> {
    let [x, y] = position;
    for hit in hits.hit_test_all(x, y) {
        if matches!(hit.target, HitTarget::Overlay(_) | HitTarget::Radial(_)) {
            return None;
        }
        let tile = resolve_tile_at(x, y, hit.target, frame, hits);
        if let Some(address) = primary_param_for_hit_for_tile(hit.target, tile, frame) {
            let control = frame.interaction.controls.get(&address)?;
            if !control.binding.accepts(source) {
                return None;
            }
            return Some((address, hit.bounds, control.label.clone()));
        }
    }
    None
}
