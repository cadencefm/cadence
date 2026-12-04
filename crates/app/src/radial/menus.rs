//! Cluster-level Sculpt radials (`e` on Node & Folded Group `macro_pins`),
//! `f`/`ff` Flash Jump, and `W` Parameter Bind Radial.

use super::{
    PetalRole, PetalTag, RadialEffect, RadialKind, RadialPetal, RadialSession, SculptSubject,
    SculptTarget, SheetRequest,
};
use crate::cluster::{ClusterSolver, SolvedCluster};
use cadence_core::graph::{
    BusRole, ClusterEndpoint, CurveSpec, GroupId, MacroSpec, NodeBody, NodeId, OutPort, ParamId,
    ParamTarget, PitchSpec, Project, SafeTag, SafeTagAllocator, SectionDelta, ValueScale,
};
use cadence_core::music::TimeSignature;
use cadence_core::rack::LfoModule;

pub const SECTION_LOOP_LABELS: &[&str] = &[
    "Off", "×2", "×3", "×4", "×5", "×6", "×7", "×8", "×9", "×10", "×11", "×12", "×13", "×14",
    "×15", "×16",
];

pub const KEY_ROOT_LABELS: &[&str] = &[
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

pub const SCALE_LABELS: &[&str] = &[
    "Major",
    "Minor",
    "Dorian",
    "Phrygian",
    "Lydian",
    "Mixolydian",
    "Harmonic Minor",
    "Melodic Minor",
    "Pentatonic Major",
    "Pentatonic Minor",
    "Blues",
    "Whole Tone",
    "Chromatic",
];

pub const METER_PRESETS: &[TimeSignature] = &TimeSignature::PRESETS;

pub const METER_LABELS: &[&str] = &[
    "2/4", "3/4", "4/4", "5/4", "6/4", "7/4", "3/8", "5/8", "6/8", "7/8", "9/8", "12/8", "2/2",
    "3/2",
];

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

    if matches!(node.body, NodeBody::Section(_)) {
        let mut add_sculpt =
            |pref: SafeTag, label: &str, target: SculptTarget, scale: ValueScale, def: f32| {
                if let Some(tag) = alloc.allocate_preferred(Some(pref), label) {
                    petals.push(RadialPetal {
                        tag: PetalTag::Safe(tag),
                        label: label.into(),
                        role: PetalRole::Sculpt {
                            target,
                            scale,
                            default_norm: def,
                            modulatable: false,
                        },
                    });
                }
            };
        add_sculpt(
            SafeTag::O,
            "Loop",
            SculptTarget::SectionLoop(node_id),
            ValueScale::Choice(SECTION_LOOP_LABELS),
            0.0,
        );
        add_sculpt(
            SafeTag::R,
            "Key Root",
            SculptTarget::SectionKeyRoot(node_id),
            ValueScale::Choice(KEY_ROOT_LABELS),
            0.0,
        );
        add_sculpt(
            SafeTag::C,
            "Scale",
            SculptTarget::SectionScale(node_id),
            ValueScale::Choice(SCALE_LABELS),
            1.0 / (SCALE_LABELS.len().saturating_sub(1) as f32),
        );
        add_sculpt(
            SafeTag::M,
            "Meter",
            SculptTarget::SectionMeter(node_id),
            ValueScale::Choice(METER_LABELS),
            2.0 / (METER_LABELS.len().saturating_sub(1) as f32),
        );
        for (pref, label, eff) in [
            (
                SafeTag::D,
                "Δ Base",
                RadialEffect::OpenSectionBasePicker(node_id),
            ),
            (SafeTag::P, "Δ Pins", RadialEffect::OpenSectionPins(node_id)),
            (
                SafeTag::U,
                "Δ Mutes",
                RadialEffect::OpenSectionMutes(node_id),
            ),
        ] {
            if let Some(tag) = alloc.allocate_preferred(Some(pref), label) {
                petals.push(RadialPetal {
                    tag: PetalTag::Safe(tag),
                    label: label.into(),
                    role: PetalRole::Action(eff),
                });
            }
        }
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

    if let Some(tag) = alloc.allocate_preferred(Some(SafeTag::N), "Rename") {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: "Rename".into(),
            role: PetalRole::Action(RadialEffect::BeginRenameNode(node_id)),
        });
    }
    if !matches!(&node.body, NodeBody::Bus(b) if b.role == BusRole::Master) {
        if let Some(tag) = alloc.allocate_preferred(Some(SafeTag::X), "Delete Node") {
            petals.push(RadialPetal {
                tag: PetalTag::Safe(tag),
                label: "Delete Node".into(),
                role: PetalRole::Action(RadialEffect::DeleteNode(node_id)),
            });
        }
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

/// Build inline rename prompt reusing `RadialSession.value_input` for a `Node`.
pub fn build_rename_node_radial(
    project: &Project,
    node_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let node = project.graph.node(node_id)?;
    let mut session = RadialSession::new(
        RadialKind::RenameNode { node: node_id },
        format!("Rename · {}", node.name),
        anchor,
        Vec::new(),
    );
    session.value_input = Some(node.name.clone());
    Some(session)
}

/// Build inline rename prompt reusing `RadialSession.value_input` for a `Group`.
pub fn build_rename_group_radial(
    project: &Project,
    group_id: GroupId,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let grp = project.graph.group(group_id)?;
    let mut session = RadialSession::new(
        RadialKind::RenameGroup { group: group_id },
        format!("Rename Group · {}", grp.name),
        anchor,
        Vec::new(),
    );
    session.value_input = Some(grp.name.clone());
    Some(session)
}

/// Build `Section` `Δ Base` inheritance picker radial listing other `Section` nodes + Clear.
pub fn build_section_base_picker_radial(
    project: &Project,
    section_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let node = project.graph.node(section_id)?;
    let NodeBody::Section(sec) = &node.body else {
        return None;
    };
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::X);
    let mut petals = Vec::new();
    for (&nid, cand) in project.graph.nodes() {
        if nid == section_id || !matches!(cand.body, NodeBody::Section(_)) {
            continue;
        }
        let Some(tag) = alloc.allocate(&cand.name) else {
            break;
        };
        let suffix = if sec.base_section == Some(nid) {
            " ✓"
        } else {
            ""
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: format!("Δ {}{suffix}", cand.name),
            role: PetalRole::Action(RadialEffect::SetSectionBase {
                section: section_id,
                base_section: Some(nid),
            }),
        });
    }
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::X),
        label: "Clear Base (None)".into(),
        role: PetalRole::Action(RadialEffect::SetSectionBase {
            section: section_id,
            base_section: None,
        }),
    });
    Some(RadialSession::new(
        RadialKind::SectionBasePicker {
            section: section_id,
        },
        format!("Δ Base · {}", node.name),
        anchor,
        petals,
    ))
}

/// Build `Section` `Δ Pins` radial listing pinned parameters for sculpting/clearing + add pin.
pub fn build_section_pins_radial(
    project: &Project,
    section_id: NodeId,
    last_sculpted_param: Option<(NodeId, ParamId)>,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let node = project.graph.node(section_id)?;
    let NodeBody::Section(sec) = &node.body else {
        return None;
    };
    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::new();
    let mut existing_targets = Vec::new();

    for delta in &sec.deltas {
        if let SectionDelta::Pin { target, .. } = *delta {
            if existing_targets.contains(&target) {
                continue;
            }
            existing_targets.push(target);
            let Some((label, scale, default_norm)) = describe_param_target(project, target) else {
                continue;
            };
            let Some(tag) = alloc.allocate(&label) else {
                break;
            };
            petals.push(RadialPetal {
                tag: PetalTag::Safe(tag),
                label: format!("Pin · {label}"),
                role: PetalRole::Sculpt {
                    target: SculptTarget::SectionPin {
                        section: section_id,
                        target,
                    },
                    scale,
                    default_norm,
                    modulatable: false,
                },
            });
        }
    }

    // Offer quick-add for `last_sculpted_param` or available project parameters.
    let mut candidates: Vec<ParamTarget> = Vec::new();
    if let Some((ln, lp)) = last_sculpted_param {
        if ln != section_id {
            candidates.push(ParamTarget::node(ln, lp));
        }
    }
    for (&nid, n) in project.graph.nodes() {
        if nid == section_id || matches!(n.body, NodeBody::Section(_)) {
            continue;
        }
        if let Some(spec) = n.body.param_specs().iter().find(|s| s.is_modulatable()) {
            let t = ParamTarget::node(nid, spec.id);
            if !candidates.contains(&t) {
                candidates.push(t);
            }
        }
    }
    for cand in candidates {
        if existing_targets.contains(&cand) {
            continue;
        }
        let Some((label, _, _)) = describe_param_target(project, cand) else {
            continue;
        };
        let Some(tag) = alloc.allocate(&label) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: format!("+ Pin {label}"),
            role: PetalRole::Action(RadialEffect::AddSectionPin {
                section: section_id,
                target: cand,
            }),
        });
    }

    Some(RadialSession::new(
        RadialKind::SectionPins {
            section: section_id,
        },
        format!("Δ Pins · {} (Backspace clears)", node.name),
        anchor,
        petals,
    ))
}

/// Build `Section` `Δ Mutes` radial toggling section-scoped per-node mute overrides + Clear All.
pub fn build_section_mutes_radial(
    project: &Project,
    section_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let node = project.graph.node(section_id)?;
    let NodeBody::Section(sec) = &node.body else {
        return None;
    };
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::X);
    let mut petals = Vec::new();
    let mut has_any = false;

    for (&nid, cand) in project.graph.nodes() {
        if nid == section_id
            || matches!(cand.body, NodeBody::Section(_))
            || matches!(&cand.body, NodeBody::Bus(b) if b.role == BusRole::Master)
        {
            continue;
        }
        let local_ov = sec.deltas.iter().rev().find_map(|d| match *d {
            SectionDelta::MuteOverride { node: n, muted } if n == nid => Some(muted),
            _ => None,
        });
        let state_badge = match local_ov {
            Some(true) => {
                has_any = true;
                " [MUTE]"
            }
            Some(false) => {
                has_any = true;
                " [UNMUTE]"
            }
            None => "",
        };
        let Some(tag) = alloc.allocate(&cand.name) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: format!("{}{state_badge}", cand.name),
            role: PetalRole::Action(RadialEffect::CycleSectionMuteOverride {
                section: section_id,
                node: nid,
            }),
        });
    }

    if has_any {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::X),
            label: "Clear All Mutes".into(),
            role: PetalRole::Action(RadialEffect::ClearSectionMutes(section_id)),
        });
    }

    Some(RadialSession::new(
        RadialKind::SectionMutes {
            section: section_id,
        },
        format!("Δ Mutes · {}", node.name),
        anchor,
        petals,
    ))
}

/// Build per-hit `NoteSpan.locks` radial allowing sculpting, adding, and clearing parameter locks.
pub fn build_note_locks_radial(
    project: &Project,
    node: NodeId,
    step: u16,
    pitch: PitchSpec,
    last_sculpted_param: Option<(NodeId, ParamId)>,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let NodeBody::Notes(ns) = &project.graph.node(node)?.body else {
        return None;
    };
    let span = ns
        .events
        .iter()
        .find(|ev| ev.step_index() == step && ev.primary_pitch() == pitch)
        .or_else(|| ns.events.iter().find(|ev| ev.step_index() == step))?;
    let primary_pitch = span.primary_pitch();
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::X);
    let mut petals = Vec::new();
    let mut existing = Vec::new();

    for &(target, _) in &span.locks {
        if existing.contains(&target) {
            continue;
        }
        existing.push(target);
        let Some((label, scale, default_norm)) = describe_param_target(project, target) else {
            continue;
        };
        let Some(tag) = alloc.allocate(&label) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: format!("Lock · {label}"),
            role: PetalRole::Sculpt {
                target: SculptTarget::NoteLock {
                    node,
                    step,
                    pitch: primary_pitch,
                    target,
                },
                scale,
                default_norm,
                modulatable: false,
            },
        });
    }

    let mut candidates: Vec<ParamTarget> = Vec::new();
    if let Some((ln, lp)) = last_sculpted_param {
        if project
            .graph
            .node(ln)
            .and_then(|n| n.body.param_spec(lp))
            .is_some_and(|s| s.is_modulatable())
        {
            candidates.push(ParamTarget::node(ln, lp));
        }
    }
    for (&nid, n) in project.graph.nodes() {
        if matches!(
            n.body,
            NodeBody::Vco(_)
                | NodeBody::Sampler(_)
                | NodeBody::Noise(_)
                | NodeBody::Env(_)
                | NodeBody::Lfo(_)
                | NodeBody::Filter(_)
                | NodeBody::Drive(_)
                | NodeBody::LoFi(_)
                | NodeBody::Resonator(_)
                | NodeBody::Vca(_)
        ) {
            for spec in n
                .body
                .param_specs()
                .iter()
                .filter(|s| s.is_modulatable())
                .take(2)
            {
                let t = ParamTarget::node(nid, spec.id);
                if !candidates.contains(&t) {
                    candidates.push(t);
                }
            }
        }
    }
    for cand in candidates {
        if existing.contains(&cand) {
            continue;
        }
        let Some((label, _, _)) = describe_param_target(project, cand) else {
            continue;
        };
        let Some(tag) = alloc.allocate(&label) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: format!("+ Lock {label}"),
            role: PetalRole::Action(RadialEffect::AddNoteLock {
                node,
                step,
                pitch: primary_pitch,
                target: cand,
            }),
        });
    }

    if !existing.is_empty() {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(SafeTag::X),
            label: "Clear All Locks".into(),
            role: PetalRole::Action(RadialEffect::ClearNoteLocks {
                node,
                step,
                pitch: primary_pitch,
            }),
        });
    }

    Some(RadialSession::new(
        RadialKind::NoteLocks {
            node,
            step,
            pitch: primary_pitch,
        },
        format!("Param Locks · Step {} (Backspace clears)", step + 1),
        anchor,
        petals,
    ))
}

fn describe_param_target(
    project: &Project,
    target: ParamTarget,
) -> Option<(String, ValueScale, f32)> {
    match target {
        ParamTarget::Node { node, param } => {
            let n = project.graph.node(node)?;
            let spec = n.body.param_spec(param)?;
            Some((
                format!("{} {}", n.name, spec.name),
                spec.scale,
                spec.default_norm,
            ))
        }
        ParamTarget::Wire { wire, param } => {
            let w = project.graph.wire(wire)?;
            let spec = w.param_spec(param)?;
            Some((
                format!("Wire {wire} {}", spec.name),
                spec.scale,
                spec.default_norm,
            ))
        }
    }
}
