//! Cluster-level Sculpt radials (`e` on Node & Folded Group `macro_pins`),
//! `f`/`ff` Flash Jump, and `W` Parameter Bind Radial.

use super::{
    PetalRole, PetalTag, RadialEffect, RadialKind, RadialPetal, RadialSession, SculptSubject,
    SculptTarget, SheetRequest,
};
use crate::cluster::{ClusterSolver, SolvedCluster};
use cadence_core::graph::{
    ClusterEndpoint, CurveSpec, GroupId, MacroSpec, NodeBody, NodeId, OutPort, ParamId,
    ParamTarget, Project, SafeTag, SafeTagAllocator,
};
use cadence_core::rack::LfoModule;

/// Build `f` (1-hop) or `ff` (2-hop outer neighborhood) Flash Jump radial.
pub fn build_flash_radial(
    project: &Project,
    cluster: &SolvedCluster,
    two_hop: bool,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    if !two_hop {
        alloc.reserve(SafeTag::F);
    }
    let mut endpoints: Vec<ClusterEndpoint> = cluster
        .all_cards()
        .into_iter()
        .filter(|c| c.endpoint != cluster.hub.endpoint)
        .map(|c| c.endpoint)
        .collect();
    if two_hop {
        endpoints.extend(ClusterSolver::outer_ring_endpoints(project, cluster));
    }

    let mut petals = Vec::new();
    for ep in endpoints {
        let label = endpoint_title(project, ep);
        let Some(tag) = alloc.allocate(&label) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label,
            role: PetalRole::Action(RadialEffect::CommitEndpoint(ep)),
        });
    }
    let title = if two_hop {
        "Flash Jump (2-Hop)".to_string()
    } else {
        "Flash Jump (ff = 2-Hop)".to_string()
    };
    RadialSession::new(
        RadialKind::Flash { two_hop },
        title,
        crate::view::RadialAnchor::Cluster(cluster.hub.rect.center()),
        petals,
    )
}

/// Build `e` Sculpt Radial for a Graph Node (`ParamSpec`s + `e -> b` Sample Browser on `Sampler`).
pub fn build_node_sculpt_radial(
    project: &Project,
    node_id: NodeId,
    anchor: crate::view::RadialAnchor,
    preferred_param: Option<(NodeId, ParamId)>,
) -> Option<RadialSession> {
    let node = project.graph.node(node_id)?;
    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::new();

    for spec in node.body.param_specs() {
        let tag = alloc
            .allocate_preferred(Some(spec.tag), spec.name)
            .unwrap_or(spec.tag);
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: spec.name.to_string(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::node(node_id, spec.id)),
                scale: spec.scale,
                default_norm: spec.default_norm,
                modulatable: spec.is_modulatable(),
            },
        });
    }

    if matches!(node.body, NodeBody::Sampler(_)) {
        if let Some(conflict) = petals
            .iter()
            .position(|p| p.tag == PetalTag::Safe(SafeTag::B))
        {
            if let Some(alt) = alloc.allocate("Loop End") {
                petals[conflict].tag = PetalTag::Safe(alt);
            }
        } else {
            alloc.reserve(SafeTag::B);
        }
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::B),
            label: "Browse Sample".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::SampleBrowser {
                target_sampler: Some(node_id),
            })),
        });
    }

    let mut session = RadialSession::new(
        RadialKind::Sculpt(SculptSubject::Node(node_id)),
        format!("Sculpt · {}", node.name),
        anchor,
        petals,
    );
    if let Some((pnid, pid)) = preferred_param {
        if pnid == node_id {
            if let Some(idx) = session.petals.iter().position(|p| {
                matches!(
                    p.role,
                    PetalRole::Sculpt {
                        target: SculptTarget::Param(ParamTarget::Node { param, .. }),
                        ..
                    } if param == pid
                )
            }) {
                session.selected = idx;
            }
        }
    }
    Some(session)
}

/// Build `e` Sculpt Radial for a Folded `Group`, exposing curated `group.macro_pins`.
pub fn build_folded_group_sculpt_radial(
    project: &Project,
    group_id: GroupId,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let group = project.graph.group(group_id)?;
    let mut petals = Vec::new();
    let mut alloc = SafeTagAllocator::new();

    for (tag, label, member_nid, param_id) in &group.macro_pins {
        let Some(spec) = project
            .graph
            .node(*member_nid)
            .and_then(|n| n.body.param_spec(*param_id))
        else {
            continue;
        };
        let t = alloc.allocate_preferred(Some(*tag), label).unwrap_or(*tag);
        petals.push(RadialPetal {
            tag: PetalTag::Safe(t),
            label: label.clone(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::node(*member_nid, *param_id)),
                scale: spec.scale,
                default_norm: spec.default_norm,
                modulatable: spec.is_modulatable(),
            },
        });
    }

    if petals.is_empty() {
        if let Some(primary) = ClusterSolver::primary_group_member(&project.graph, group_id) {
            if let Some(node) = project.graph.node(primary) {
                for spec in node.body.param_specs().iter().take(8) {
                    let Some(t) = alloc.allocate_preferred(Some(spec.tag), spec.name) else {
                        break;
                    };
                    petals.push(RadialPetal {
                        tag: PetalTag::Safe(t),
                        label: format!("{} · {}", node.name, spec.name),
                        role: PetalRole::Sculpt {
                            target: SculptTarget::Param(ParamTarget::node(primary, spec.id)),
                            scale: spec.scale,
                            default_norm: spec.default_norm,
                            modulatable: spec.is_modulatable(),
                        },
                    });
                }
            }
        }
    }

    Some(RadialSession::new(
        RadialKind::Sculpt(SculptSubject::FoldedGroup(group_id)),
        format!("Group · {}", group.name),
        anchor,
        petals,
    ))
}

/// Build `W` (`Shift+W`) Parameter Bind Radial (`[m]` Macro, `[c]` Curve, `[o]` LFO,
/// `[p]` Held Cord, `[i]` MIDI Learn, plus Group Pin and existing Macro fan-outs).
pub fn build_param_bind_radial(
    project: &Project,
    target: ParamTarget,
    cord_source: Option<(NodeId, OutPort)>,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    for reserved in [SafeTag::M, SafeTag::C, SafeTag::O, SafeTag::P, SafeTag::I] {
        alloc.reserve(reserved);
    }

    let mut petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::M),
            label: "Bind Macro".into(),
            role: PetalRole::Action(RadialEffect::BindMacro {
                target,
                macro_node: None,
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::C),
            label: "Attach Curve".into(),
            role: PetalRole::Action(RadialEffect::AttachModulator {
                target,
                name: "Mod Curve",
                body: NodeBody::Curve(CurveSpec::default()),
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::O),
            label: "Attach LFO".into(),
            role: PetalRole::Action(RadialEffect::AttachModulator {
                target,
                name: "Mod LFO",
                body: NodeBody::Lfo(LfoModule::default()),
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::I),
            label: "MIDI Learn".into(),
            role: PetalRole::Action(RadialEffect::ArmMidiLearn { target }),
        },
    ];

    if cord_source.is_some() {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::P),
            label: "Plug Held Cord".into(),
            role: PetalRole::Action(RadialEffect::PlugHeldCordToParam { target }),
        });
    }

    if let ParamTarget::Node { node, param } = target {
        if let Some(gid) = project.graph.node(node).and_then(|n| n.group) {
            if alloc.reserve(SafeTag::G) {
                petals.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::G),
                    label: "Pin to Group Ring".into(),
                    role: PetalRole::Action(RadialEffect::PinToGroupMacro {
                        group: gid,
                        node,
                        param,
                    }),
                });
            }
        }
    }

    for (&nid, node) in project.graph.nodes() {
        if matches!(node.body, NodeBody::Macro(MacroSpec { .. })) {
            let Some(tag) = alloc.allocate(&node.name) else {
                break;
            };
            petals.push(RadialPetal {
                tag: PetalTag::Safe(tag),
                label: format!("Bind {}", node.name),
                role: PetalRole::Action(RadialEffect::BindMacro {
                    target,
                    macro_node: Some(nid),
                }),
            });
        }
    }

    RadialSession::new(
        RadialKind::ParamBind { target },
        "Bind Parameter (W)",
        anchor,
        petals,
    )
}

pub fn endpoint_title(project: &Project, ep: ClusterEndpoint) -> String {
    match ep {
        ClusterEndpoint::Node(nid) => project
            .graph
            .node(nid)
            .map_or_else(|| format!("Node {nid}"), |n| n.name.clone()),
        ClusterEndpoint::FoldedGroup(gid) => project
            .graph
            .group(gid)
            .map_or_else(|| format!("Group {gid}"), |g| format!("⊞ {}", g.name)),
    }
}
