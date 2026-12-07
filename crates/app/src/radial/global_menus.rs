//! Group & Pin (`z`), Go & Surfaces (`g`), Section Cue (`c`), and Transport (`t`) radials.

use super::{
    cap_petals_with_overflow, PetalRole, PetalTag, RadialEffect, RadialKind, RadialPetal,
    RadialSession, SculptTarget, SheetRequest, SubRingKind,
};
use crate::nav::primary_group_member;
use crate::param_ops::{PROJECT_BPM_DEFAULT_NORM, PROJECT_BPM_SCALE, PROJECT_SWING_SCALE};
use crate::score_walk::walk_score;
use crate::TransportState;
use cadence_core::graph::{
    ClusterEndpoint, GroupId, GroupScope, NodeBody, NodeId, ParamId, ParamTarget, Project, SafeTag,
    SafeTagAllocator, ValueScale, MAX_POLY_VOICES_PER_GROUP,
};

fn pill(on: bool) -> &'static str {
    if on {
        "ON"
    } else {
        "OFF"
    }
}

/// Build `z` Group & Pin Radial (`[z]` Fold/Unfold, `[p]` Wrap `Poly(8)`, `[g]` Wrap `Visual`,
/// `[b]` Pin to BR Moon, `[a]` Toggle neighbor membership, `[n]` Pin to Group Ring,
/// `[v]` `Poly >` sub-ring, `[r]` Rename, `[u]` Unwrap), strictly capped at 8 petals.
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
            _ => primary_group_member(&project.graph, gid),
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
                label: "Poly >".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::PolySettings {
                    group: gid,
                })),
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

    // Global Pin-to-BR-Moon action on active/focused parameter.
    let moon_target = last_sculpted_param
        .map(|(n, p)| ParamTarget::node(n, p))
        .or_else(|| {
            let nid = match focus {
                ClusterEndpoint::Node(n) => n,
                ClusterEndpoint::FoldedGroup(_) => center_id,
            };
            project
                .graph
                .node(nid)
                .and_then(|n| n.body.param_specs().first().map(|s| s.id))
                .map(|p| ParamTarget::node(nid, p))
        });
    if let Some(target) = moon_target {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::B),
            label: "Pin to BR Moon".into(),
            role: PetalRole::Action(RadialEffect::PinParamToMoon(target)),
        });
    }

    let petals = cap_petals_with_overflow("Group & Pins (z)", petals);
    RadialSession::new(RadialKind::GroupMenu, "Group & Pins (z)", anchor, petals)
}

/// Build composable `Poly >` sub-ring (`Poly Voices`, `Alloc Policy`, `Glide`).
pub fn build_poly_settings_subring(
    group: GroupId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::V),
            label: "Poly Voices".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::PolyVoices(group),
                scale: ValueScale::Linear {
                    min: 1.0,
                    max: f32::from(MAX_POLY_VOICES_PER_GROUP),
                    step: 1.0,
                    unit: "v",
                },
                default_norm: 7.0 / f32::from(MAX_POLY_VOICES_PER_GROUP - 1),
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::O),
            label: "Alloc Policy".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::PolyLegato(group),
                scale: ValueScale::Choice(&["Retrig", "Legato"]),
                default_norm: 0.0,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::M),
            label: "Glide".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::PolyGlide(group),
                scale: ValueScale::Linear {
                    min: 0.0,
                    max: 2_000.0,
                    step: 5.0,
                    unit: "ms",
                },
                default_norm: 0.0,
                modulatable: false,
            },
        },
    ];
    RadialSession::new(RadialKind::SubRing, "Poly Settings", anchor, petals)
}

/// Build `g` Go & Surfaces Radial strictly capped at 8 petals:
/// `[s]` Browser, `[o]` File Hub, `[d]` Devices, `[,]` Settings, `[t]` Take Journal,
/// `[m]` Macro Strip, `[r]` Arrangement Ribbon, `[n]` `Sections >` sub-ring.
/// Direct chords `g 0` (Fit), `g 1` (`1.00×`), `g b` (Console Strip), `g p` (Jam HUD) also execute immediately.
pub fn build_go_radial(_project: &Project, anchor: crate::view::RadialAnchor) -> RadialSession {
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Sample & Preset Browser".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::SampleBrowser {
                target_sampler: None,
            })),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::O),
            label: "Project File Sheet".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::FileHub)),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::D),
            label: "Audio & MIDI Devices".into(),
            role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::Devices)),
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
            tag: PetalTag::Safe(SafeTag::M),
            label: "Macro Strip".into(),
            role: PetalRole::Action(RadialEffect::OpenMacroStrip),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::R),
            label: "Arrangement Ribbon".into(),
            role: PetalRole::Action(RadialEffect::ToggleArrangementRibbon),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::N),
            label: "Sections >".into(),
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::Sections)),
        },
    ];

    RadialSession::new(RadialKind::Go, "Go & Surfaces (g)", anchor, petals)
}

/// Build composable `Sections >` sub-ring for `g -> n`, listing project Sections plus Console/Jam shortcuts.
pub fn build_sections_subring(
    project: &Project,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::B);
    alloc.reserve(SafeTag::P);
    let mut petals = Vec::new();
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
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::B),
        label: "Master Mix".into(),
        role: PetalRole::Action(RadialEffect::OpenConsoleStrip),
    });
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::P),
        label: "Jam Keyboard HUD".into(),
        role: PetalRole::Action(RadialEffect::ToggleJamHud),
    });
    let petals = cap_petals_with_overflow("Sections & Strips", petals);
    RadialSession::new(RadialKind::SubRing, "Sections & Strips", anchor, petals)
}

/// Build the `g m` Macro Performance Radial (`270°` sculptable Macro dials with qualified
/// native-unit target summaries + `[o]` Open Macro Lens shortcut).
///
/// Returns `None` if the project has no `Macro` nodes yet.
pub fn build_macro_performance_radial(
    project: &Project,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let mut macro_ids: Vec<NodeId> = project
        .graph
        .nodes()
        .values()
        .filter(|n| matches!(n.body, NodeBody::Macro(_)))
        .map(|n| n.id)
        .collect();
    macro_ids.sort_unstable();
    let first_macro = *macro_ids.first()?;

    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::O);
    let mut petals = Vec::new();
    for mid in macro_ids {
        let Some(node) = project.graph.node(mid) else {
            continue;
        };
        let Some(tag) = alloc.allocate(&node.name) else {
            break;
        };
        let spec = node
            .body
            .param_spec(cadence_core::graph::MacroSpec::PARAM_VALUE)?;
        // Summarize the primary modulated target with qualified node + param name.
        let primary_target = project
            .graph
            .wires()
            .values()
            .filter(|w| !w.muted && w.from.0 == mid)
            .find_map(|w| {
                let dst = project.graph.node(w.to.0)?;
                let param_name = match w.to.1 {
                    cadence_core::graph::InPort::Param(pid) => {
                        dst.body.param_spec(pid).map(|p| p.name)
                    }
                    _ => None,
                };
                Some(match param_name {
                    Some(pname) => format!("{} {}", dst.name, pname),
                    None => dst.name.clone(),
                })
            });
        let label = match primary_target {
            Some(tgt) => format!("{} · {}", node.name, tgt),
            None => node.name.clone(),
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label,
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::node(
                    mid,
                    cadence_core::graph::MacroSpec::PARAM_VALUE,
                )),
                scale: spec.scale,
                default_norm: spec.default_norm,
                modulatable: false,
            },
        });
    }
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::O),
        label: "Open Macro Lens".into(),
        role: PetalRole::Action(RadialEffect::OpenMacroLens(first_macro)),
    });
    let petals = cap_petals_with_overflow("Performance Macros", petals);
    Some(RadialSession::new(
        RadialKind::SubRing,
        "Macros (g m)",
        anchor,
        petals,
    ))
}

/// Build `c` Section Cue Radial from the unrolled `ScoreTimeline` + `[x]` Clear Cue (`<= 8` petals).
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
    let petals = cap_petals_with_overflow("Cue Section (c)", petals);
    RadialSession::new(RadialKind::Cue, "Cue Section (c)", anchor, petals)
}

/// Build `t` Transport Radial with explicit `[ON]`/`[OFF]` pills on every toggle petal.
pub fn build_transport_radial(
    transport: &TransportState,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::P),
            label: format!("Play [{}]", pill(transport.playing)),
            role: PetalRole::Action(RadialEffect::TransportTogglePlay),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::V),
            label: format!("Vamp [{}]", pill(transport.vamp)),
            role: PetalRole::Action(RadialEffect::TransportToggleVamp),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::F),
            label: format!("Follow [{}]", pill(transport.follow)),
            role: PetalRole::Action(RadialEffect::TransportToggleFollow),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::U),
            label: format!("Audition [{}]", pill(transport.audition_node.is_some())),
            role: PetalRole::Action(RadialEffect::TransportToggleAudition),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::R),
            label: format!("Record [{}]", pill(transport.record_armed)),
            role: PetalRole::Action(RadialEffect::TransportToggleRecord),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::B),
            label: "BPM".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::ProjectBpm,
                scale: PROJECT_BPM_SCALE,
                default_norm: PROJECT_BPM_DEFAULT_NORM,
                modulatable: false,
            },
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Global Swing".into(),
            role: PetalRole::Sculpt {
                target: SculptTarget::ProjectSwing,
                scale: PROJECT_SWING_SCALE,
                default_norm: 0.0,
                modulatable: false,
            },
        },
    ];
    RadialSession::new(RadialKind::Transport, "Transport (t)", anchor, petals)
}
