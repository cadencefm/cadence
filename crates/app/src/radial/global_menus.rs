//! Group (`z`), Go & Surfaces (`g`), Section Cue (`c`), and Transport (`t`) radials.

use super::{
    PetalRole, PetalTag, RadialEffect, RadialKind, RadialPetal, RadialSession, SculptTarget,
    SheetRequest,
};
use crate::cluster::ClusterSolver;
use crate::score_walk::walk_score;
use cadence_core::graph::{
    ClusterEndpoint, GroupScope, NodeBody, NodeId, ParamId, Project, SafeTag, SafeTagAllocator,
    ValueScale,
};

/// Build `z` Group Radial (`[z]` Fold/Unfold, `[p]` Wrap `Poly(8)`, `[t]`/`k` Wrap `Kit`,
/// `[g]` Wrap `Visual`, `[a]` Toggle neighbor membership, `[n]` Pin param, `[u]` Unwrap).
pub fn build_group_radial(
    project: &Project,
    center_id: NodeId,
    focus: ClusterEndpoint,
    last_sculpted_param: Option<(NodeId, ParamId)>,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let active_group = match focus {
        ClusterEndpoint::FoldedGroup(gid) => Some(gid),
        ClusterEndpoint::Node(nid) => project
            .graph
            .node(nid)
            .and_then(|n| n.group)
            .or_else(|| project.graph.node(center_id).and_then(|n| n.group)),
    };
    let hub_group = project.graph.node(center_id).and_then(|n| n.group);

    let mut petals = Vec::new();
    if let Some(gid) = active_group {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::Z),
            label: "Fold / Unfold".into(),
            role: PetalRole::Action(RadialEffect::GroupToggleFold(gid)),
        });
    }
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::P),
        label: "Wrap Poly(8)".into(),
        role: PetalRole::Action(RadialEffect::GroupWrap {
            scope: GroupScope::poly_default(),
            label: "Poly Synth",
        }),
    });
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::G),
        label: "Wrap Visual".into(),
        role: PetalRole::Action(RadialEffect::GroupWrap {
            scope: GroupScope::Visual,
            label: "Subgraph",
        }),
    });

    if let (Some(gid), ClusterEndpoint::Node(neighbor)) = (hub_group, focus) {
        if neighbor != center_id {
            petals.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::A),
                label: "Toggle Member".into(),
                role: PetalRole::Action(RadialEffect::GroupToggleNeighborMember {
                    group: gid,
                    member: neighbor,
                }),
            });
        }
    }

    if let Some(gid) = active_group {
        let target_node = match focus {
            ClusterEndpoint::Node(nid)
                if project.graph.node(nid).and_then(|n| n.group) == Some(gid) =>
            {
                Some(nid)
            }
            _ => ClusterSolver::primary_group_member(&project.graph, gid),
        };
        if let Some(nid) = target_node {
            let pid = last_sculpted_param
                .filter(|&(ln, _)| ln == nid)
                .map(|(_, p)| p)
                .or_else(|| {
                    project
                        .graph
                        .node(nid)
                        .and_then(|n| n.body.param_specs().first().map(|s| s.id))
                });
            if let Some(param) = pid {
                petals.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::N),
                    label: "Pin Param to Ring".into(),
                    role: PetalRole::Action(RadialEffect::GroupPinActiveParam {
                        group: gid,
                        node: nid,
                        param,
                    }),
                });
            }
        }
        if project
            .graph
            .group(gid)
            .is_some_and(|g| matches!(g.scope, GroupScope::Poly { .. }))
        {
            petals.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::V),
                label: "Poly Voices".into(),
                role: PetalRole::Sculpt {
                    target: SculptTarget::PolyVoices(gid),
                    scale: ValueScale::Linear {
                        min: 1.0,
                        max: 16.0,
                        step: 1.0,
                        unit: "v",
                    },
                    default_norm: 7.0 / 15.0,
                    modulatable: false,
                },
            });
            petals.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::O),
                label: "Alloc Policy".into(),
                role: PetalRole::Sculpt {
                    target: SculptTarget::PolyLegato(gid),
                    scale: ValueScale::Choice(&["Retrig", "Legato"]),
                    default_norm: 0.0,
                    modulatable: false,
                },
            });
            petals.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::M),
                label: "Glide".into(),
                role: PetalRole::Sculpt {
                    target: SculptTarget::PolyGlide(gid),
                    scale: ValueScale::Linear {
                        min: 0.0,
                        max: 2_000.0,
                        step: 5.0,
                        unit: "ms",
                    },
                    default_norm: 0.0,
                    modulatable: false,
                },
            });
        }
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::R),
            label: "Rename Group".into(),
            role: PetalRole::Action(RadialEffect::BeginRenameGroup(gid)),
        });
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::U),
            label: "Unwrap Group".into(),
            role: PetalRole::Action(RadialEffect::GroupUnwrap(gid)),
        });
    }

    RadialSession::new(RadialKind::GroupMenu, "Group (z)", anchor, petals)
}

/// Build `g` Go & Surfaces Radial (`[m]` Macro Strip, `[b]` Console Strip, `[s]` Browser,
/// `[d]` Devices, `[o]` File Hub, `[,]` Settings, `[t]` Take Journal, `[p]` Jam HUD + Section jumps).
pub fn build_go_radial(project: &Project, anchor: crate::view::RadialAnchor) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    for reserved in [
        SafeTag::M,
        SafeTag::B,
        SafeTag::S,
        SafeTag::D,
        SafeTag::O,
        SafeTag::T,
        SafeTag::P,
    ] {
        alloc.reserve(reserved);
    }

    let mut petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::M),
            label: "Macro Strip".into(),
            role: PetalRole::Action(RadialEffect::OpenMacroStrip),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::B),
            label: "Console Strip".into(),
            role: PetalRole::Action(RadialEffect::OpenConsoleStrip),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Sample & Preset Browser".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::SampleBrowser {
                target_sampler: None,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::D),
            label: "Audio & MIDI Devices".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::Devices)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::O),
            label: "Project File Sheet".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::FileHub)),
        },
        RadialPetal {
            tag: PetalTag::Comma,
            label: "App Settings".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::Settings)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::T),
            label: "Take Journal".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::TakeJournal)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::P),
            label: "Jam Keyboard HUD".into(),
            role: PetalRole::Action(RadialEffect::ToggleJamHud),
        },
    ];

    for (&nid, node) in project.graph.nodes() {
        if matches!(node.body, NodeBody::Section(_)) {
            let Some(tag) = alloc.allocate(&node.name) else {
                break;
            };
            petals.push(RadialPetal {
                tag: PetalTag::Safe(tag),
                label: format!("§ {}", node.name),
                role: PetalRole::Action(RadialEffect::CommitEndpoint(ClusterEndpoint::Node(nid))),
            });
        }
    }

    RadialSession::new(RadialKind::Go, "Go & Surfaces (g)", anchor, petals)
}

/// Build `c` Section Cue Radial from the unrolled `ScoreTimeline` + `[x]` Clear Cue.
pub fn build_cue_radial(project: &Project, anchor: crate::view::RadialAnchor) -> RadialSession {
    let timeline = walk_score(project);
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::X);
    let mut petals = Vec::new();
    for sp in &timeline.spans {
        let lbl = if sp.total_passes > 1 {
            format!("{} ({}/{})", sp.name, sp.pass, sp.total_passes)
        } else {
            sp.name.clone()
        };
        let Some(tag) = alloc.allocate(&lbl) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: lbl,
            role: PetalRole::Action(RadialEffect::CueSection {
                section: Some(sp.section_id),
                pass: Some(sp.pass),
            }),
        });
    }
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::X),
        label: "Clear Cue".into(),
        role: PetalRole::Action(RadialEffect::CueSection {
            section: None,
            pass: None,
        }),
    });
    RadialSession::new(RadialKind::Cue, "Cue Section (c)", anchor, petals)
}

/// Build `t` Transport Radial (`[p]` Play, `[v]` Vamp, `[f]` Follow, `[u]` Audition,
/// `[r]` Record, `[b]` BPM sculpt, `[s]` Swing sculpt).
pub fn build_transport_radial(anchor: crate::view::RadialAnchor) -> RadialSession {
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::P),
            label: "Play / Pause".into(),
            role: PetalRole::Action(RadialEffect::TransportTogglePlay),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::V),
            label: "Vamp Section".into(),
            role: PetalRole::Action(RadialEffect::TransportToggleVamp),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::F),
            label: "Follow Playhead".into(),
            role: PetalRole::Action(RadialEffect::TransportToggleFollow),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::U),
            label: "Audition Node".into(),
            role: PetalRole::Action(RadialEffect::TransportToggleAudition),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::R),
            label: "Record / Capture".into(),
            role: PetalRole::Action(RadialEffect::TransportToggleRecord),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::B),
            label: "BPM".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::ProjectBpm,
                scale: ValueScale::Linear {
                    min: 20.0,
                    max: 300.0,
                    step: 0.5,
                    unit: "BPM",
                },
                default_norm: 100.0 / 280.0,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Global Swing".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::ProjectSwing,
                scale: ValueScale::Linear {
                    min: 0.0,
                    max: 0.5,
                    step: 0.01,
                    unit: "",
                },
                default_norm: 0.0,
                modulatable: false,
            },
        },
    ];
    RadialSession::new(RadialKind::Transport, "Transport (t)", anchor, petals)
}
