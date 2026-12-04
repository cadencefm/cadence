//! Adaptive element-anchored radials & composable sub-rings (`<= 8` petals per ring)
//! for Confluence Mixing (`Master`, `Group`/`Return` Bus, Feeder, Inline Insert, Aux Send),
//! `ConductorOrbit` (`Section` rings & standby parts), `SoundstageMacro::Split` pad zones,
//! `NodeModulators`, and the four Corner Moons (`TL`, `TR`, `BL`, `BR`).

use super::{
    cap_petals_with_overflow, menus, PetalRole, PetalTag, RadialEffect, RadialKind, RadialPetal,
    RadialSession, SculptSubject, SculptTarget, SubRingKind,
};
use crate::lens::{
    collect_bus_inline_insert_ids, BUS_PARAM_GAIN, BUS_PARAM_PAN, BUS_PARAM_WIDTH,
    WIRE_PARAM_AMOUNT,
};
use crate::starfield::ribbon_moons::{resolve_bl_moon_targets, resolve_br_moon_targets};
use crate::starfield::{MoonCorner, StarfieldState};
use cadence_core::dsp::CHANNEL_GAIN_UNITY_NORM;
use cadence_core::graph::{
    BusRole, BusSpec, CurveSpec, EuclidSpec, InPort, NodeBody, NodeId, NotesSpec, ParamId,
    ParamTarget, Project, SafeTag, SafeTagAllocator, SectionDelta, ValueScale, WireId,
};
use cadence_core::music::NeoRiemannianOp;
use std::collections::BTreeSet;

/// Build `e` Mix Radial on `Master Out`:
/// `Master Gain`, `Stereo Width`, `Limiter Ceiling`, `[i] Master Chain >`, `Mute`, `Clear Clips`.
pub fn build_master_mix_radial(
    project: &Project,
    master_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let muted = project.graph.node(master_id).is_some_and(|n| n.muted);
    let mute_lbl = if muted { "Mute [ON]" } else { "Mute" };
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::G),
            label: "Master Gain".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::node(master_id, BUS_PARAM_GAIN)),
                scale: ValueScale::DbFader,
                default_norm: CHANNEL_GAIN_UNITY_NORM,
                modulatable: true,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::W),
            label: "Stereo Width".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::node(master_id, BUS_PARAM_WIDTH)),
                scale: ValueScale::Linear {
                    min: 0.0,
                    max: 2.0,
                    step: 0.05,
                    unit: "x",
                },
                default_norm: 0.5,
                modulatable: true,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::C),
            label: "Limiter Ceiling".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::MasterLimiterCeiling(master_id),
                scale: ValueScale::DbLinear {
                    min_db: -18.0,
                    max_db: -0.1,
                    step_db: 0.1,
                },
                default_norm: 17.7 / 17.9,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::I),
            label: "Master Chain ▸".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::BusInserts {
                bus: master_id,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::M),
            label: mute_lbl.into(),
            role: PetalRole::Action(RadialEffect::ToggleNodeMute(master_id)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::X),
            label: "Clear Clips".into(),
            role: PetalRole::Action(RadialEffect::ClearAudioClips),
        },
    ];
    RadialSession::new(
        RadialKind::Sculpt(SculptSubject::Node(master_id)),
        "Master Out",
        anchor,
        petals,
    )
}

/// Build `e` Mix Radial on a `Group` or `Return` Bus:
/// `Gain`, `Pan`, `Width`, `[s] Sends ▸`, `[i] Inserts ▸`, `Mute`, `Solo`, and `Dive Bus`.
pub fn build_bus_mix_radial(
    project: &Project,
    bus_id: NodeId,
    allow_dive: bool,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let title = project
        .graph
        .node(bus_id)
        .map_or_else(|| "Bus Mix".into(), |n| n.name.clone());
    let muted = project.graph.node(bus_id).is_some_and(|n| n.muted);
    let solo = project.graph.node(bus_id).is_some_and(|n| n.solo);
    let mut petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::G),
            label: "Gain".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::node(bus_id, BUS_PARAM_GAIN)),
                scale: ValueScale::DbFader,
                default_norm: CHANNEL_GAIN_UNITY_NORM,
                modulatable: true,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::P),
            label: "Pan".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::node(bus_id, BUS_PARAM_PAN)),
                scale: ValueScale::Percent { bipolar: true },
                default_norm: 0.5,
                modulatable: true,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::W),
            label: "Width".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::node(bus_id, BUS_PARAM_WIDTH)),
                scale: ValueScale::Linear {
                    min: 0.0,
                    max: 2.0,
                    step: 0.05,
                    unit: "x",
                },
                default_norm: 0.5,
                modulatable: true,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Sends ▸".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::BusSends {
                bus: bus_id,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::I),
            label: "Inserts ▸".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::BusInserts {
                bus: bus_id,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::M),
            label: if muted { "Mute [ON]" } else { "Mute" }.into(),
            role: PetalRole::Action(RadialEffect::ToggleNodeMute(bus_id)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::O),
            label: if solo { "Solo [ON]" } else { "Solo" }.into(),
            role: PetalRole::Action(RadialEffect::ToggleNodeSolo(bus_id)),
        },
    ];
    if allow_dive {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::D),
            label: "Dive Bus".into(),
            role: PetalRole::Action(RadialEffect::OpenNodeLens(bus_id)),
        });
    }
    RadialSession::new(
        RadialKind::Sculpt(SculptSubject::Node(bus_id)),
        title,
        anchor,
        petals,
    )
}

/// Build `e` Feeder Radial inside a `Group` or `Return` Bus:
/// `Wire Trim`, `[s] Voice Sends ▸`, `Mute`, `Solo`, `Splice FX ▸`, `Unplug`, `Dive Voice`.
pub fn build_bus_feeder_radial(
    project: &Project,
    wire_id: WireId,
    source_node: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let src_name = project
        .graph
        .node(source_node)
        .map_or_else(|| format!("Feeder {source_node}"), |n| n.name.clone());
    let muted = project.graph.node(source_node).is_some_and(|n| n.muted);
    let solo = project.graph.node(source_node).is_some_and(|n| n.solo);
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::T),
            label: "Wire Trim".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::wire(wire_id, WIRE_PARAM_AMOUNT)),
                scale: ValueScale::Linear {
                    min: -2.0,
                    max: 2.0,
                    step: 0.05,
                    unit: "",
                },
                default_norm: 0.75,
                modulatable: true,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Voice Sends ▸".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::BusSends {
                bus: source_node,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::M),
            label: if muted { "Mute [ON]" } else { "Mute" }.into(),
            role: PetalRole::Action(RadialEffect::ToggleNodeMute(source_node)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::O),
            label: if solo { "Solo [ON]" } else { "Solo" }.into(),
            role: PetalRole::Action(RadialEffect::ToggleNodeSolo(source_node)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::I),
            label: "Splice FX ▸".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::SpliceForWire {
                wire: wire_id,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::U),
            label: "Unplug".into(),
            role: PetalRole::Action(RadialEffect::DisconnectWire(wire_id)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::D),
            label: "Dive Voice".into(),
            role: PetalRole::Action(RadialEffect::OpenNodeLens(source_node)),
        },
    ];
    RadialSession::new(
        RadialKind::Sculpt(SculptSubject::Node(source_node)),
        src_name,
        anchor,
        petals,
    )
}

/// Build `e` Inline Insert Radial:
/// Up to 4 primary FX parameters + `Bypass`, `Dissolve`, `Dive FX Lens`.
pub fn build_inline_insert_radial(
    project: &Project,
    insert_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let node = project.graph.node(insert_id)?;
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::B);
    alloc.reserve(SafeTag::X);
    alloc.reserve(SafeTag::D);

    let mut petals = Vec::new();
    for spec in node.body.param_specs().iter().take(4) {
        let tag = alloc
            .allocate_preferred(Some(spec.tag), spec.name)
            .unwrap_or(SafeTag::A);
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: spec.name.to_string(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::node(insert_id, spec.id)),
                scale: spec.scale,
                default_norm: spec.default_norm,
                modulatable: spec.is_modulatable(),
            },
        });
    }
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::B),
        label: if node.muted { "Bypass [ON]" } else { "Bypass" }.into(),
        role: PetalRole::Action(RadialEffect::ToggleNodeMute(insert_id)),
    });
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::X),
        label: "Dissolve".into(),
        role: PetalRole::Action(RadialEffect::DissolveNode(insert_id)),
    });
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::D),
        label: "Dive FX Lens".into(),
        role: PetalRole::Action(RadialEffect::OpenNodeLens(insert_id)),
    });

    Some(RadialSession::new(
        RadialKind::Sculpt(SculptSubject::Node(insert_id)),
        node.name.clone(),
        anchor,
        petals,
    ))
}

/// Build `e` Aux Send Radial:
/// `Send Level`, `Pre/Post Toggle`, `Mute Send`, `Dive Return Bus`.
pub fn build_aux_send_radial(
    project: &Project,
    bus_id: NodeId,
    wire_id: WireId,
    target_node: NodeId,
    is_pre_fader: bool,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let dst_name = project
        .graph
        .node(target_node)
        .map_or_else(|| format!("Return {target_node}"), |n| n.name.clone());
    let muted = project.graph.wire(wire_id).is_some_and(|w| w.muted);
    let pre_lbl = if is_pre_fader {
        "Pre-Fader [ON]"
    } else {
        "Pre/Post (Post)"
    };
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::A),
            label: "Send Level".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::wire(wire_id, WIRE_PARAM_AMOUNT)),
                scale: ValueScale::Linear {
                    min: -2.0,
                    max: 2.0,
                    step: 0.05,
                    unit: "",
                },
                default_norm: 0.75,
                modulatable: true,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::P),
            label: pre_lbl.into(),
            role: PetalRole::Action(RadialEffect::ToggleSendPrePost {
                bus: bus_id,
                wire: wire_id,
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::M),
            label: if muted { "Mute Send [ON]" } else { "Mute Send" }.into(),
            role: PetalRole::Action(RadialEffect::ToggleWireMute(wire_id)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::D),
            label: "Dive Return Bus".into(),
            role: PetalRole::Action(RadialEffect::OpenNodeLens(target_node)),
        },
    ];
    RadialSession::new(
        RadialKind::WireSculpt { wire: wire_id },
        format!("Send → {dst_name}"),
        anchor,
        petals,
    )
}

/// Build `[s] Sends ▸` sub-ring for `bus_id` (existing Return sends + `[+] New Send`).
pub fn build_bus_sends_subring(
    project: &Project,
    bus_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::N);
    let mut petals = Vec::new();
    let mut wired_returns = BTreeSet::new();

    for (&wid, w) in project.graph.wires() {
        if w.from.0 != bus_id {
            continue;
        }
        let Some(dst) = project.graph.node(w.to.0) else {
            continue;
        };
        let is_send = matches!(
            &dst.body,
            NodeBody::Reverb(_)
                | NodeBody::Delay(_)
                | NodeBody::Chorus(_)
                | NodeBody::Bus(BusSpec {
                    role: BusRole::Return,
                    ..
                })
        );
        if !is_send {
            continue;
        }
        wired_returns.insert(dst.id);
        let Some(tag) = alloc.allocate(&dst.name) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: dst.name.clone(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::wire(wid, WIRE_PARAM_AMOUNT)),
                scale: ValueScale::Linear {
                    min: -2.0,
                    max: 2.0,
                    step: 0.05,
                    unit: "",
                },
                default_norm: 0.75,
                modulatable: true,
            },
        });
    }

    // Offer unwired Return buses directly, plus `+ New Return Send`.
    for (&nid, n) in project.graph.nodes() {
        if nid == bus_id || wired_returns.contains(&nid) {
            continue;
        }
        if matches!(
            n.body,
            NodeBody::Bus(BusSpec {
                role: BusRole::Return,
                ..
            })
        ) {
            if let Some(tag) = alloc.allocate(&n.name) {
                petals.push(RadialPetal {
                    tag: PetalTag::Safe(tag),
                    label: format!("+ Send → {}", n.name),
                    role: PetalRole::Action(RadialEffect::CreateBusAuxSend {
                        bus: bus_id,
                        return_bus: Some(nid),
                    }),
                });
            }
        }
    }

    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::N),
        label: "+ New Send".into(),
        role: PetalRole::Action(RadialEffect::CreateBusAuxSend {
            bus: bus_id,
            return_bus: None,
        }),
    });

    let petals = cap_petals_with_overflow("Sends", petals);
    RadialSession::new(RadialKind::SubRing, "Sends", anchor, petals)
}

/// Build `[i] Inserts ▸` / `[i] Master Chain ▸` sub-ring for `bus_id`.
pub fn build_bus_inserts_subring(
    project: &Project,
    bus_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let role = match project.graph.node(bus_id).map(|n| &n.body) {
        Some(NodeBody::Bus(b)) => b.role,
        _ => BusRole::Group,
    };
    let sub_title = if role == BusRole::Master {
        "Master Chain"
    } else {
        "Inserts"
    };
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::A);
    let mut petals = Vec::new();

    let insert_ids = collect_bus_inline_insert_ids(project, bus_id, role);
    for ins_id in &insert_ids {
        let Some(ins_node) = project.graph.node(*ins_id) else {
            continue;
        };
        let Some(tag) = alloc.allocate(&ins_node.name) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: format!("{} ▸", ins_node.name),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::InlineInsertOps {
                insert: *ins_id,
            })),
        });
    }

    // Find a spliceable audio wire leaving the bus tail (or feeding Master).
    let tail_id = insert_ids.last().copied().unwrap_or(bus_id);
    let splice_wire = if role == BusRole::Master {
        project.graph.wires().iter().find_map(|(&wid, w)| {
            (w.to.0 == bus_id && matches!(w.to.1, InPort::AudioIn | InPort::MainIn)).then_some(wid)
        })
    } else {
        project.graph.wires().iter().find_map(|(&wid, w)| {
            (w.from.0 == tail_id && matches!(w.to.1, InPort::AudioIn | InPort::MainIn))
                .then_some(wid)
        })
    };
    if let Some(wid) = splice_wire {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::A),
            label: "+ Splice FX ▸".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::SpliceForWire {
                wire: wid,
            })),
        });
    } else if role == BusRole::Master {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::A),
            label: "Limiter Ceiling".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::MasterLimiterCeiling(bus_id),
                scale: ValueScale::DbLinear {
                    min_db: -18.0,
                    max_db: -0.1,
                    step_db: 0.1,
                },
                default_norm: 17.7 / 17.9,
                modulatable: false,
            },
        });
    }

    let petals = cap_petals_with_overflow(sub_title, petals);
    RadialSession::new(RadialKind::SubRing, sub_title, anchor, petals)
}

/// Build `ConductorOrbit` 6-petal Orbit Ring Radial (`e` on active part):
/// `Dive Part`, `[s] Swap Part ▸`, `Mute in §`, `§ Transpose`, `§ Phase Shift`, `Remove from §`.
pub fn build_orbit_ring_radial(
    project: &Project,
    section_id: NodeId,
    part_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let part_name = project
        .graph
        .node(part_id)
        .map_or_else(|| format!("Part {part_id}"), |n| n.name.clone());
    let muted_in_sec = project
        .resolve_section_orchestration(section_id)
        .ok()
        .and_then(|r| r.mute_overrides.get(&part_id).copied())
        .unwrap_or(false);
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::D),
            label: "Dive Part".into(),
            role: PetalRole::Action(RadialEffect::OpenNodeLens(part_id)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Swap Part ▸".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::OrbitSwapPart {
                section: section_id,
                current_part: part_id,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::M),
            label: if muted_in_sec {
                "Mute in § [ON]"
            } else {
                "Mute in §"
            }
            .into(),
            role: PetalRole::Action(RadialEffect::CycleSectionMuteOverride {
                section: section_id,
                node: part_id,
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::T),
            label: "§ Transpose".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::SectionPartTranspose {
                    section: section_id,
                    part: part_id,
                },
                scale: ValueScale::Semitones { min: -24, max: 24 },
                default_norm: 0.5,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::P),
            label: "§ Phase Shift".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::SectionPartPhase {
                    section: section_id,
                    part: part_id,
                },
                scale: ValueScale::Linear {
                    min: -16.0,
                    max: 16.0,
                    step: 1.0,
                    unit: "steps",
                },
                default_norm: 0.5,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::X),
            label: "Remove from §".into(),
            role: PetalRole::Action(RadialEffect::OrbitRemovePart {
                section: section_id,
                part: part_id,
            }),
        },
    ];
    RadialSession::new(
        RadialKind::Sculpt(SculptSubject::Node(part_id)),
        part_name,
        anchor,
        petals,
    )
}

fn collect_standby_parts_for_section(project: &Project, section_id: NodeId) -> Vec<NodeId> {
    let mut active_ids = project
        .resolve_section_orchestration(section_id)
        .map(|r| r.active_nodes)
        .unwrap_or_default();
    if let Some(NodeBody::Section(sec)) = project.graph.node(section_id).map(|n| &n.body) {
        for d in &sec.deltas {
            if let SectionDelta::Suppress { node } = *d {
                active_ids.remove(&node);
            }
        }
    }
    project
        .graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| {
            (!active_ids.contains(&nid)
                && matches!(
                    n.body,
                    NodeBody::Notes(_)
                        | NodeBody::Euclidean(_)
                        | NodeBody::Transform(_)
                        | NodeBody::Curve(_)
                ))
            .then_some(nid)
        })
        .collect()
}

/// Build `[s] Swap Part ▸` sub-ring inside `ConductorOrbit`.
pub fn build_orbit_swap_subring(
    project: &Project,
    section_id: NodeId,
    current_part: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::new();
    for sb in collect_standby_parts_for_section(project, section_id) {
        let Some(n) = project.graph.node(sb) else {
            continue;
        };
        let Some(tag) = alloc.allocate(&n.name) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: n.name.clone(),
            role: PetalRole::Action(RadialEffect::OrbitSwapPart {
                section: section_id,
                old_part: current_part,
                new_part: sb,
            }),
        });
    }
    if petals.is_empty() {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::N),
            label: "+ Spawn Notes".into(),
            role: PetalRole::Action(RadialEffect::OrbitSpawnPart {
                section: section_id,
                name: "Notes Part",
                body: NodeBody::Notes(NotesSpec::default()),
            }),
        });
    }
    let petals = cap_petals_with_overflow("Swap Part", petals);
    RadialSession::new(RadialKind::SubRing, "Swap Part", anchor, petals)
}

/// Build `a` `+ Activate / Spawn Part` Radial inside `ConductorOrbit`.
pub fn build_orbit_activate_radial(
    project: &Project,
    section_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::N);
    alloc.reserve(SafeTag::U);
    alloc.reserve(SafeTag::C);
    let mut petals = Vec::new();

    for sb in collect_standby_parts_for_section(project, section_id) {
        let Some(n) = project.graph.node(sb) else {
            continue;
        };
        let Some(tag) = alloc.allocate(&n.name) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: format!("+ {}", n.name),
            role: PetalRole::Action(RadialEffect::OrbitActivatePart {
                section: section_id,
                part: sb,
            }),
        });
    }

    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::N),
        label: "+ New Notes".into(),
        role: PetalRole::Action(RadialEffect::OrbitSpawnPart {
            section: section_id,
            name: "Notes Part",
            body: NodeBody::Notes(NotesSpec::default()),
        }),
    });
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::U),
        label: "+ New Euclidean".into(),
        role: PetalRole::Action(RadialEffect::OrbitSpawnPart {
            section: section_id,
            name: "Euclid Part",
            body: NodeBody::Euclidean(EuclidSpec::default()),
        }),
    });
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::C),
        label: "+ New Curve".into(),
        role: PetalRole::Action(RadialEffect::OrbitSpawnPart {
            section: section_id,
            name: "Mod Curve",
            body: NodeBody::Curve(CurveSpec::default()),
        }),
    });

    let petals = cap_petals_with_overflow("Activate / Spawn Part", petals);
    RadialSession::new(RadialKind::SubRing, "Activate / Spawn Part", anchor, petals)
}

/// Build `a` `+ Add Pad Zone` Radial inside `SoundstageMacro::Split`.
pub fn build_split_add_zone_radial(
    project: &Project,
    split_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::S);
    alloc.reserve(SafeTag::V);
    let already_wired: BTreeSet<NodeId> = project
        .graph
        .wires()
        .values()
        .filter(|w| w.from.0 == split_id)
        .map(|w| w.to.0)
        .collect();

    let mut petals = Vec::new();
    for (&nid, n) in project.graph.nodes() {
        if nid == split_id || already_wired.contains(&nid) {
            continue;
        }
        if matches!(
            n.body,
            NodeBody::Sampler(_) | NodeBody::Vco(_) | NodeBody::Resonator(_) | NodeBody::Noise(_)
        ) {
            let Some(tag) = alloc.allocate(&n.name) else {
                break;
            };
            petals.push(RadialPetal {
                tag: PetalTag::Safe(tag),
                label: format!("Zone → {}", n.name),
                role: PetalRole::Action(RadialEffect::SplitAddZoneTarget {
                    split: split_id,
                    target: nid,
                }),
            });
        }
    }

    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::S),
        label: "+ New Sampler Pad".into(),
        role: PetalRole::Action(RadialEffect::SplitSpawnPadZone {
            split: split_id,
            is_sampler: true,
        }),
    });
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::V),
        label: "+ New Synth Pad".into(),
        role: PetalRole::Action(RadialEffect::SplitSpawnPadZone {
            split: split_id,
            is_sampler: false,
        }),
    });

    let petals = cap_petals_with_overflow("Add Pad Zone", petals);
    RadialSession::new(RadialKind::SubRing, "Add Pad Zone", anchor, petals)
}

/// True when `node_id` has at least one incoming CV / parameter modulation wire.
pub fn node_has_incoming_modulators(project: &Project, node_id: NodeId) -> bool {
    project.graph.wires().values().any(|w| {
        w.to.0 == node_id
            && matches!(
                w.to.1,
                InPort::Param(_)
                    | InPort::Cv
                    | InPort::PwCv
                    | InPort::PitchCv
                    | InPort::WireParam { .. }
            )
    })
}

/// Build `[m] Modulators ▸` sub-ring for `node_id`, exposing each incoming modulation wire's
/// depth (`Sculpt`) plus `Dive <Source>`!
pub fn build_node_modulators_subring(
    project: &Project,
    node_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::new();
    let mut dive_sources = BTreeSet::new();

    for (&wid, w) in project.graph.wires() {
        if w.to.0 != node_id {
            continue;
        }
        let dst_lbl = match w.to.1 {
            InPort::Param(pid) => project
                .graph
                .node(node_id)
                .and_then(|n| n.body.param_spec(pid))
                .map_or("Param", |s| s.name),
            InPort::Cv => "CV",
            InPort::PwCv => "PW CV",
            InPort::PitchCv => "Pitch",
            InPort::WireParam { .. } => "Wire",
            _ => continue,
        };
        let src_name = project
            .graph
            .node(w.from.0)
            .map_or_else(|| format!("Node {}", w.from.0), |n| n.name.clone());
        dive_sources.insert(w.from.0);
        let label = format!("{src_name} → {dst_lbl}");
        let Some(tag) = alloc.allocate(&label) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label,
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::wire(wid, WIRE_PARAM_AMOUNT)),
                scale: ValueScale::Linear {
                    min: -2.0,
                    max: 2.0,
                    step: 0.05,
                    unit: "",
                },
                default_norm: 0.75,
                modulatable: false,
            },
        });
    }

    for src_id in dive_sources {
        let Some(src_node) = project.graph.node(src_id) else {
            continue;
        };
        let label = format!("Dive {}", src_node.name);
        let Some(tag) = alloc.allocate_preferred(Some(SafeTag::D), &label) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label,
            role: PetalRole::Action(RadialEffect::OpenNodeLens(src_id)),
        });
    }

    let petals = cap_petals_with_overflow("Modulators", petals);
    RadialSession::new(RadialKind::SubRing, "Modulators", anchor, petals)
}

/// Build contextual `'e'` Radial for a focused Corner Moon (`TL`, `TR`, `BL`, `BR`).
pub fn build_corner_moon_radial(
    project: &Project,
    active_section: NodeId,
    playing: bool,
    vamp: bool,
    starfield: &StarfieldState,
    corner: MoonCorner,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    match corner {
        MoonCorner::TopLeft => {
            let mut petals = vec![RadialPetal {
                tag: PetalTag::Safe(SafeTag::P),
                label: if playing { "Play [ON]" } else { "Play" }.into(),
                role: PetalRole::Action(RadialEffect::TransportTogglePlay),
            }];
            if let Some(master_id) = project.graph.master_bus_id() {
                petals.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::G),
                    label: "Master Gain".into(),
                    role: PetalRole::Sculpt {
                        target: SculptTarget::Param(ParamTarget::node(master_id, BUS_PARAM_GAIN)),
                        scale: ValueScale::DbFader,
                        default_norm: CHANNEL_GAIN_UNITY_NORM,
                        modulatable: true,
                    },
                });
            }
            petals.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::V),
                label: if vamp { "Vamp [ON]" } else { "Vamp" }.into(),
                role: PetalRole::Action(RadialEffect::TransportToggleVamp),
            });
            petals.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::C),
                label: "Cue Section ▸".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::Sections)),
            });
            petals.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::M),
                label: "Key & Scale ▸".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::SectionKey {
                    section: active_section,
                })),
            });
            petals.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::B),
                label: "Tempo BPM".into(),
                role: PetalRole::Sculpt {
                    target: SculptTarget::ProjectBpm,
                    scale: ValueScale::Linear {
                        min: 20.0,
                        max: 300.0,
                        step: 1.0,
                        unit: "BPM",
                    },
                    default_norm: (120.0 - 20.0) / 280.0,
                    modulatable: false,
                },
            });
            RadialSession::new(
                RadialKind::Transport,
                "TL · Transport & Cue",
                anchor,
                petals,
            )
        }
        MoonCorner::TopRight => {
            let petals = vec![
                RadialPetal {
                    tag: PetalTag::Safe(SafeTag::P),
                    label: "Flip [P] Parallel".into(),
                    role: PetalRole::Action(RadialEffect::TonnetzFlip(NeoRiemannianOp::Parallel)),
                },
                RadialPetal {
                    tag: PetalTag::Safe(SafeTag::N),
                    label: "Flip [L] Leading-Tone".into(),
                    role: PetalRole::Action(RadialEffect::TonnetzFlip(
                        NeoRiemannianOp::Leittonwechsel,
                    )),
                },
                RadialPetal {
                    tag: PetalTag::Safe(SafeTag::R),
                    label: "Flip [R] Relative".into(),
                    role: PetalRole::Action(RadialEffect::TonnetzFlip(NeoRiemannianOp::Relative)),
                },
                RadialPetal {
                    tag: PetalTag::Safe(SafeTag::M),
                    label: "Key Root".into(),
                    role: PetalRole::Sculpt {
                        target: SculptTarget::SectionKeyRoot(active_section),
                        scale: ValueScale::Choice(menus::KEY_ROOT_LABELS),
                        default_norm: 0.0,
                        modulatable: false,
                    },
                },
                RadialPetal {
                    tag: PetalTag::Safe(SafeTag::S),
                    label: "Scale".into(),
                    role: PetalRole::Sculpt {
                        target: SculptTarget::SectionScale(active_section),
                        scale: ValueScale::Choice(menus::SCALE_LABELS),
                        default_norm: 0.0,
                        modulatable: false,
                    },
                },
                RadialPetal {
                    tag: PetalTag::Safe(SafeTag::W),
                    label: "Global Swing".into(),
                    role: PetalRole::Sculpt {
                        target: SculptTarget::ProjectSwing,
                        scale: ValueScale::Percent { bipolar: false },
                        default_norm: 0.0,
                        modulatable: false,
                    },
                },
            ];
            RadialSession::new(RadialKind::SubRing, "TR · Harmony & Scale", anchor, petals)
        }
        MoonCorner::BottomLeft => {
            let targets = resolve_bl_moon_targets(project, starfield);
            let mut alloc = SafeTagAllocator::new();
            alloc.reserve(SafeTag::D);
            let mut petals = Vec::new();
            let first_node = targets.first().map(|t| t.node_id);
            for item in targets.into_iter().take(6) {
                if let Ok(spec) = crate::apply::leaf_ops::resolve_param_spec(project, item.target) {
                    let lbl = project.graph.node(item.node_id).map_or_else(
                        || spec.name.to_string(),
                        |n| format!("{} · {}", n.name, spec.name),
                    );
                    let Some(tag) = alloc.allocate_preferred(Some(spec.tag), &lbl) else {
                        break;
                    };
                    petals.push(RadialPetal {
                        tag: PetalTag::Safe(tag),
                        label: lbl,
                        role: PetalRole::Sculpt {
                            target: SculptTarget::Param(item.target),
                            scale: spec.scale,
                            default_norm: spec.default_norm,
                            modulatable: spec.is_modulatable(),
                        },
                    });
                }
            }
            if let Some(nid) = first_node {
                petals.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::D),
                    label: "Dive Voice".into(),
                    role: PetalRole::Action(RadialEffect::OpenNodeLens(nid)),
                });
            }
            let petals = cap_petals_with_overflow("BL · Downstream Voice", petals);
            RadialSession::new(RadialKind::SubRing, "BL · Downstream Voice", anchor, petals)
        }
        MoonCorner::BottomRight => {
            let targets = resolve_br_moon_targets(project, starfield);
            let mut alloc = SafeTagAllocator::new();
            alloc.reserve(SafeTag::X);
            let mut petals = Vec::new();
            for item in targets.into_iter().take(6) {
                if let Ok(spec) = crate::apply::leaf_ops::resolve_param_spec(project, item.target) {
                    let lbl = project.graph.node(item.node_id).map_or_else(
                        || spec.name.to_string(),
                        |n| format!("{} · {}", n.name, spec.name),
                    );
                    let Some(tag) = alloc.allocate_preferred(Some(spec.tag), &lbl) else {
                        break;
                    };
                    petals.push(RadialPetal {
                        tag: PetalTag::Safe(tag),
                        label: lbl,
                        role: PetalRole::Sculpt {
                            target: SculptTarget::Param(item.target),
                            scale: spec.scale,
                            default_norm: spec.default_norm,
                            modulatable: spec.is_modulatable(),
                        },
                    });
                }
            }
            if !starfield.pinned_params.is_empty() {
                petals.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::X),
                    label: "Clear User Pins".into(),
                    role: PetalRole::Action(RadialEffect::ClearMoonPins),
                });
            }
            let petals = cap_petals_with_overflow("BR · Macros & Pins", petals);
            RadialSession::new(RadialKind::SubRing, "BR · Macros & Pins", anchor, petals)
        }
    }
}

/// Helper returning the scale for `ParamId` on `LimiterPatch` (`ParamId(0)` = Ceiling).
#[inline]
pub const fn master_limiter_ceiling_param_id() -> ParamId {
    ParamId(0)
}
