use super::*;

pub(super) fn radial_target_for_hit(
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    tile: Option<TileId>,
    frame: &FrameView,
) -> Option<RadialTarget> {
    let param = primary_param_for_hit_for_tile(target, tile, frame);
    radial_target_for_hit_with_param(target, bounds, pos, tile, param, frame)
}

pub(in crate::pointer) fn radial_target_for_hit_with_param(
    target: HitTarget,
    bounds: Rect,
    pos: [f32; 2],
    tile: Option<TileId>,
    explicit_param: Option<ParamRef>,
    frame: &FrameView,
) -> Option<RadialTarget> {
    match target {
        HitTarget::Arrange(h) => match h {
            ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                ..
            }
            | ArrangeHit::PlacementResizeRight {
                lane_id,
                placement_id,
                start_step,
                ..
            } => Some(RadialTarget::ArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }),
            ArrangeHit::LaneTimelineRow { lane_id } => {
                match resolve_arrange_lane_row_at(lane_id, bounds, pos[0], frame) {
                    Some((_, Some((placement_id, start_step)))) => {
                        Some(RadialTarget::ArrangePlacement {
                            lane_id,
                            placement_id,
                            start_step,
                        })
                    }
                    _ => Some(RadialTarget::ArrangeLane { lane_id }),
                }
            }
            ArrangeHit::LaneHeader { lane_id }
            | ArrangeHit::LaneMute { lane_id }
            | ArrangeHit::LaneSolo { lane_id } => Some(RadialTarget::ArrangeLane { lane_id }),
            ArrangeHit::SectionBand { instance_id }
            | ArrangeHit::FormSectionCard { instance_id, .. } => {
                Some(RadialTarget::ArrangeSection { instance_id })
            }
            ArrangeHit::Ruler
            | ArrangeHit::TimelineBody
            | ArrangeHit::AddLaneButton
            | ArrangeHit::FormToggle(_)
            | ArrangeHit::AddSectionButton
            | ArrangeHit::CompareToggle
            | ArrangeHit::InlineTab(_)
            | ArrangeHit::InlinePlacementPhase { .. }
            | ArrangeHit::InlinePlacementOwn { .. }
            | ArrangeHit::InlinePlacementReplace { .. }
            | ArrangeHit::InlinePlacementLocal { .. }
            | ArrangeHit::InlinePlacementOpenRack { .. }
            | ArrangeHit::InlineSectionLoop { .. }
            | ArrangeHit::InlineSectionDup { .. }
            | ArrangeHit::InlineSectionEdit { .. }
            | ArrangeHit::InlineOpenOrbit { .. }
            | ArrangeHit::InlineLaneOpenRack { .. }
            | ArrangeHit::InlineLaneReplaceRack { .. }
            | ArrangeHit::InlineLaneTranspose { .. } => Some(RadialTarget::DeckGeneric {
                deck: DeckKind::Arrange,
            }),
        },
        HitTarget::Pattern(h) => {
            let node_id = find_pattern_view_for_tile(frame, tile)
                .and_then(|p| p.node_id)
                .or(frame.interaction.selected_node);
            match h {
                PatternHit::SourceChip { node_id }
                | PatternHit::StageChip { node_id, .. }
                | PatternHit::SideInput { node_id, .. }
                | PatternHit::MonitorHeader { node_id, .. }
                | PatternHit::PatchbayNode { node_id, .. }
                | PatternHit::TraceStep { node_id, .. } => {
                    Some(RadialTarget::MaterialNode { node_id })
                }
                PatternHit::NewMaterialButton { tile } => {
                    Some(RadialTarget::NewMaterial { tile: Some(tile) })
                }
                PatternHit::BranchButton { tile, node_id }
                | PatternHit::AddStage {
                    tile,
                    anchor_node: node_id,
                } => Some(RadialTarget::BranchPattern {
                    tile: Some(tile),
                    node_id,
                }),
                PatternHit::TransformDial { node_id, param } => Some(RadialTarget::FocusedParam {
                    address: ParamRef::Node {
                        node: node_id,
                        param,
                    },
                }),
                PatternHit::NoteBar { step, .. }
                | PatternHit::NoteResizeRight { step, .. }
                | PatternHit::VelocityStem { step, .. }
                | PatternHit::RhythmPad { step }
                | PatternHit::ValuePoint { index: step } => node_id
                    .map(|id| RadialTarget::PatternStep { node_id: id, step })
                    .or(Some(RadialTarget::DeckGeneric {
                        deck: DeckKind::Pattern,
                    })),
                PatternHit::StepRuler
                | PatternHit::PianoRollBody
                | PatternHit::ValueCanvas
                | PatternHit::MaterialTab { .. }
                | PatternHit::StageBypass { .. }
                | PatternHit::StageMonitorPin { .. }
                | PatternHit::SideInputSwap { .. }
                | PatternHit::EditScope { .. }
                | PatternHit::ForkCopy { .. }
                | PatternHit::ClearScopeOverride { .. }
                | PatternHit::UsesBadge { .. }
                | PatternHit::TraceToggle { .. }
                | PatternHit::MonitorUnpin { .. }
                | PatternHit::PatchbaySidePort { .. }
                | PatternHit::TransformBypass { .. }
                | PatternHit::TransformModeCycle { .. }
                | PatternHit::ComposeToggle
                | PatternHit::GhostsToggle
                | PatternHit::ComposePetal(_)
                | PatternHit::TupletOption(_)
                | PatternHit::TupletBackdrop => node_id
                    .map(|id| RadialTarget::PatternStep {
                        node_id: id,
                        step: find_pattern_view_for_tile(frame, tile).map_or(0, |p| p.cursor),
                    })
                    .or(Some(RadialTarget::DeckGeneric {
                        deck: DeckKind::Pattern,
                    })),
            }
        }
        HitTarget::Rack(h) => {
            let inst = find_rack_view_for_tile(frame, tile);
            let rack = inst.and_then(|i| {
                let rack_id = i.rack_ref.id()?;
                match &i.visual {
                    RackLensVisualView::Voice(r) => Some((rack_id, r.as_ref())),
                    _ => None,
                }
            });
            match h {
                RackHit::PatchbayCable { cable_id } => {
                    rack.map(|(rack_id, r)| RadialTarget::RackCable {
                        rack_id,
                        zone_id: r.active_zone_id,
                        cable_id,
                    })
                }
                RackHit::PatchbayNode { module_id, .. }
                | RackHit::PatchbayPort { module_id, .. }
                | RackHit::OpenSampleDeck { module_id }
                | RackHit::ModuleBypass(module_id) => {
                    rack.map(|(rack_id, r)| RadialTarget::RackModule {
                        rack_id,
                        zone_id: r.active_zone_id,
                        module_id,
                    })
                }
                RackHit::BrowseModule(slot) | RackHit::ModulePill(slot) => {
                    rack.and_then(|(rack_id, r)| {
                        r.modules
                            .get(slot)
                            .and_then(|m| m.module_id)
                            .map(|module_id| RadialTarget::RackModule {
                                rack_id,
                                zone_id: r.active_zone_id,
                                module_id,
                            })
                            .or(Some(RadialTarget::RackZone {
                                rack_id,
                                zone_id: r.active_zone_id,
                            }))
                    })
                }
                RackHit::ZonePill(idx)
                | RackHit::KitZoneCard(idx)
                | RackHit::ZoneMute(idx)
                | RackHit::ZoneSolo(idx) => rack.and_then(|(rack_id, r)| {
                    r.zones.get(idx).map(|z| RadialTarget::RackZone {
                        rack_id,
                        zone_id: z.id,
                    })
                }),
                RackHit::ChainEffect(device_id) | RackHit::ChainEffectBypass(device_id) => frame
                    .effect_owner(device_id)
                    .map(|rack| RadialTarget::Effect { rack, device_id }),
                RackHit::AddChainEffect => {
                    inst.map(|i| RadialTarget::AddRackEffect { rack: i.rack_ref })
                }
                RackHit::ModulatorPill(modulator)
                | RackHit::ModulatorBypass(modulator)
                | RackHit::ModulatorTriggerLane(modulator) => {
                    inst.map(|i| RadialTarget::RackModulator {
                        rack: i.rack_ref,
                        modulator,
                    })
                }
                RackHit::AddModulator => {
                    inst.map(|i| RadialTarget::AddRackModulator { rack: i.rack_ref })
                }
                RackHit::AddModLink(modulator) => inst.map(|i| RadialTarget::AddRackModLink {
                    rack: i.rack_ref,
                    modulator,
                }),
                RackHit::ParamDial(address) => Some(RadialTarget::FocusedParam { address }),
                RackHit::ZoneBlock { zone_id } => {
                    rack.map(|(rack_id, _)| RadialTarget::RackZone { rack_id, zone_id })
                }
                RackHit::ControlRow(_)
                | RackHit::FilterHandle { .. }
                | RackHit::EnvPoint { .. } => {
                    if let Some(address) = explicit_param {
                        Some(RadialTarget::FocusedParam { address })
                    } else {
                        Some(frame.interaction.focus)
                    }
                }
                RackHit::ChainOverview
                | RackHit::ChainOut
                | RackHit::RemoveModLink(_)
                | RackHit::Tab(_)
                | RackHit::ToggleKitGrid
                | RackHit::ScrollQuickStrip { .. } => Some(frame.interaction.focus),
            }
            .or(Some(RadialTarget::DeckGeneric {
                deck: DeckKind::Rack,
            }))
        }
        HitTarget::Effect(EffectHit::ControlRow(_)) => {
            if let Some(address) = explicit_param {
                Some(RadialTarget::FocusedParam { address })
            } else {
                find_effect_view_for_tile(frame, tile)
                    .and_then(|fx| {
                        frame.effect_owner(fx.id).map(|rack| RadialTarget::Effect {
                            rack,
                            device_id: fx.id,
                        })
                    })
                    .or(Some(frame.interaction.focus))
            }
        }
        HitTarget::Effect(_) => find_effect_view_for_tile(frame, tile)
            .and_then(|fx| {
                frame.effect_owner(fx.id).map(|rack| RadialTarget::Effect {
                    rack,
                    device_id: fx.id,
                })
            })
            .or(Some(frame.interaction.focus)),
        HitTarget::Mixer(h) => match h {
            MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Insert(idx),
            } => {
                if let Some(device_id) = frame
                    .interaction
                    .effect_ids
                    .iter()
                    .filter(|(r, _)| *r == rack)
                    .nth(idx)
                    .map(|&(_, device)| device)
                {
                    Some(RadialTarget::Effect { rack, device_id })
                } else {
                    Some(RadialTarget::MixerRack { rack })
                }
            }
            MixerHit::Fader(rack) => Some(RadialTarget::FocusedParam {
                address: ParamRef::Out {
                    rack,
                    param: OutParam::Gain,
                },
            }),
            MixerHit::Pan(rack) => Some(RadialTarget::FocusedParam {
                address: ParamRef::Out {
                    rack,
                    param: OutParam::Pan,
                },
            }),
            MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Send(send_idx),
            } => resolve_mixer_send_param_for_tile(rack, send_idx, tile, frame)
                .map(|(address, _)| RadialTarget::FocusedParam { address })
                .or(Some(RadialTarget::MixerRack { rack })),
            MixerHit::Strip(rack)
            | MixerHit::Mute(rack)
            | MixerHit::Solo(rack)
            | MixerHit::DetailRow { rack, .. } => Some(RadialTarget::MixerRack { rack }),
        },
        HitTarget::Sample(h) => {
            let slice_index = match h {
                SampleHit::SliceFlag(idx) => Some(idx),
                _ => None,
            };
            find_sample_view_for_tile(frame, tile)
                .map(|s| RadialTarget::Sample {
                    rack_id: s.rack_id,
                    zone_id: s.zone_id,
                    module_id: s.module_id,
                    slice_index,
                })
                .or(Some(RadialTarget::DeckGeneric {
                    deck: DeckKind::Sample,
                }))
        }
        HitTarget::Bank(h) => {
            let bank = frame.decks.iter().find_map(|d| match &d.view {
                DeckView::Bank(b) => Some(b),
                _ => None,
            })?;
            let current = RadialTarget::Bank {
                lane_idx: bank.selected_lane_idx,
                slot_idx: None,
            };
            match h {
                BankHit::LaunchSlot { lane_idx, slot_idx } => Some(RadialTarget::Bank {
                    lane_idx,
                    slot_idx: Some(slot_idx),
                }),
                BankHit::MaterialRow(index) => {
                    Some(bank.patterns.get(index).map_or(current, |row| {
                        RadialTarget::MaterialNode { node_id: row.id }
                    }))
                }
                BankHit::SectionPill(index) => Some(
                    bank.sections
                        .get(index)
                        .and_then(|row| row.instance)
                        .map_or(current, |instance_id| RadialTarget::ArrangeSection {
                            instance_id,
                        }),
                ),
                BankHit::SectionsPane
                | BankHit::LaunchPane
                | BankHit::EmptyCreate { material: false } => Some(RadialTarget::Bank {
                    lane_idx: bank.selected_lane_idx,
                    slot_idx: Some(bank.selected_launch_idx),
                }),
                BankHit::MaterialPane | BankHit::EmptyCreate { material: true } => {
                    Some(frame.interaction.selected_node.map_or(
                        RadialTarget::DeckGeneric {
                            deck: DeckKind::Bank,
                        },
                        |node_id| RadialTarget::MaterialNode { node_id },
                    ))
                }
            }
        }
        HitTarget::Graph(h) => match h {
            GraphHit::SignalNode { col, row } => Some(RadialTarget::GraphNode {
                is_composition: false,
                col,
                row,
            }),
            GraphHit::CompNode { col, row } => Some(RadialTarget::GraphNode {
                is_composition: true,
                col,
                row,
            }),
            GraphHit::SignalCable(_) | GraphHit::Canvas | GraphHit::ModeToggle(_) => {
                Some(frame.interaction.focus)
            }
        },
        HitTarget::Macros(h) => match h {
            MacroHit::Dial(index)
            | MacroHit::AssignHandle(index)
            | MacroHit::BindingRow {
                macro_index: index, ..
            } => Some(RadialTarget::MacroSlot { index }),
            MacroHit::ScrollStrip { .. } => Some(RadialTarget::DeckGeneric {
                deck: DeckKind::Macros,
            }),
        },
        HitTarget::Devices(_) => Some(RadialTarget::DeckGeneric {
            deck: DeckKind::Midi,
        }),
        HitTarget::Take(_) => Some(RadialTarget::DeckGeneric {
            deck: DeckKind::Take,
        }),
        HitTarget::Orbit(OrbitHit::PartPill {
            lane_id,
            placement_id,
            start_step,
        }) => Some(RadialTarget::ArrangePlacement {
            lane_id,
            placement_id,
            start_step,
        }),
        HitTarget::Orbit(OrbitHit::PhaseHandle { placement_id, .. }) => frame
            .decks
            .iter()
            .filter(|d| tile.is_none_or(|id| d.id == id))
            .find_map(|d| match &d.view {
                DeckView::Orbit(orbit) => orbit
                    .rings
                    .iter()
                    .find(|r| r.placement_id == placement_id)
                    .map(|ring| RadialTarget::ArrangePlacement {
                        lane_id: ring.lane_id,
                        placement_id,
                        start_step: ring.start_step,
                    }),
                _ => None,
            }),
        HitTarget::Chrome(ChromeHit::DeckBody { tile, kind }) => {
            Some(radial_target_for_deck_tile(kind, Some(tile), frame))
        }
        HitTarget::Chrome(ChromeHit::TileHeader(tile)) => frame
            .decks
            .iter()
            .find(|p| p.id == tile)
            .map(|p| radial_target_for_deck_tile(p.kind, Some(tile), frame)),
        HitTarget::Chrome(ChromeHit::TileLensButton(tile)) => Some(RadialTarget::TileLens { tile }),
        HitTarget::Chrome(_) | HitTarget::Overlay(_) | HitTarget::Radial(_) => None,
    }
}

/// Resolve the contextual [`RadialTarget`] for a hovered deck body or tile header without
/// falling back to a sibling focused tile's entity (e.g. pressing `Q` while hovering an
/// unfocused derived `Pattern` tile opens that `Pattern`'s radial rather than `Arrange`'s).
fn radial_target_for_deck_tile(
    kind: DeckKind,
    tile: Option<TileId>,
    frame: &FrameView,
) -> RadialTarget {
    match kind {
        DeckKind::Pattern => find_pattern_view_for_tile(frame, tile)
            .and_then(|p| p.node_id)
            .or(frame.interaction.selected_node)
            .map(|node_id| RadialTarget::PatternStep {
                node_id,
                step: find_pattern_view_for_tile(frame, tile).map_or(0, |p| p.cursor),
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Pattern,
            }),
        DeckKind::Rack => find_rack_view_for_tile(frame, tile)
            .and_then(|inst| match &inst.visual {
                RackLensVisualView::Voice(r) => {
                    let rack_id = inst.rack_ref.id()?;
                    let mod_id = r
                        .modules
                        .iter()
                        .find(|m| m.active)
                        .and_then(|m| m.module_id);
                    Some(match mod_id {
                        Some(module_id) => RadialTarget::RackModule {
                            rack_id,
                            zone_id: r.active_zone_id,
                            module_id,
                        },
                        None => RadialTarget::RackZone {
                            rack_id,
                            zone_id: r.active_zone_id,
                        },
                    })
                }
                RackLensVisualView::Bus(_) => Some(RadialTarget::MixerRack {
                    rack: inst.rack_ref,
                }),
                RackLensVisualView::Missing => None,
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Rack,
            }),
        DeckKind::Effect => find_effect_view_for_tile(frame, tile)
            .and_then(|fx| {
                frame.effect_owner(fx.id).map(|rack| RadialTarget::Effect {
                    rack,
                    device_id: fx.id,
                })
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Effect,
            }),
        DeckKind::Mixer => frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Mixer(m) => m.racks.get(m.selected_index).map(|c| c.rack),
                _ => None,
            })
            .map(|rack| RadialTarget::MixerRack { rack })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Mixer,
            }),
        DeckKind::Sample => find_sample_view_for_tile(frame, tile)
            .map(|smp| RadialTarget::Sample {
                rack_id: smp.rack_id,
                zone_id: smp.zone_id,
                module_id: smp.module_id,
                slice_index: None,
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Sample,
            }),
        DeckKind::Bank => frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Bank(b) => Some(RadialTarget::Bank {
                    lane_idx: b.selected_lane_idx,
                    slot_idx: None,
                }),
                _ => None,
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Bank,
            }),
        DeckKind::Macros => frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Macros(m) => Some(RadialTarget::MacroSlot {
                    index: m.selected_index.min(7) as u8,
                }),
                _ => None,
            })
            .unwrap_or(RadialTarget::DeckGeneric {
                deck: DeckKind::Macros,
            }),
        DeckKind::Output | DeckKind::Take | DeckKind::Midi => {
            RadialTarget::DeckGeneric { deck: kind }
        }
        DeckKind::Arrange | DeckKind::Graph | DeckKind::Orbit => {
            if frame.decks.iter().find(|d| d.focused).map(|d| d.kind) == Some(kind) {
                frame.interaction.focus
            } else {
                RadialTarget::DeckGeneric { deck: kind }
            }
        }
    }
}

pub(super) fn radial(frame: &FrameView) -> Option<&cadence_app::view::RadialHaloView> {
    match frame.overlay.as_ref()? {
        OverlayView::Radial(halo) => Some(halo),
        _ => None,
    }
}
