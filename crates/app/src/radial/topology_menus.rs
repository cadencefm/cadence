//! Wire, Splice, Sector-Attach, and Composable Sub-Ring topology radials (`w`, `i`, `a + h/j/k/l`).

use super::{
    cap_petals_with_overflow, PetalRole, PetalTag, RadialEffect, RadialKind, RadialPetal,
    RadialSession, SculptTarget, SheetRequest, StarterRigKind, SubRingAttachTarget, SubRingKind,
    MAX_RADIAL_PETALS,
};
use crate::keys::CompassDir;
use crate::nav::body_domain;
use cadence_core::graph::{
    can_connect, effective_cluster_node, out_port_signal, ArpMode, AudioInSpec, BusRole, BusSpec,
    CurveSpec, EuclidSpec, InPort, MacroSpec, NodeBody, NodeId, NotesSpec, OutPort, ParamId,
    ParamTarget, Project, SafeTag, SafeTagAllocator, ScoreTransition, SectionSpec, SignalKind,
    SplitSpec, TransformOp, TransposeMode, WireId, WirePayload,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayPatch, EqPatch, LimiterPatch, ReverbPatch,
};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
    SamplerModule, VcaModule, VcoModule,
};
use std::collections::{BTreeSet, VecDeque};

/// True when the project contains no generators or voices (i.e. `--empty` skeleton).
pub fn is_empty_project(project: &Project) -> bool {
    !project.graph.nodes().values().any(|n| {
        matches!(
            n.body,
            NodeBody::Notes(_)
                | NodeBody::Euclidean(_)
                | NodeBody::Vco(_)
                | NodeBody::Sampler(_)
                | NodeBody::Noise(_)
                | NodeBody::Resonator(_)
                | NodeBody::Split(_)
        )
    })
}

/// Build `w` Wire Sculptor at the Bezier midpoint of `wire_id` with human `A -> B` title.
/// Exposes `[r] Score Jump >` strictly on `WirePayload::Score(_)` wires.
pub fn build_wire_sculpt_radial(
    project: &Project,
    wire_id: WireId,
    midpoint: [f32; 2],
) -> Option<RadialSession> {
    let wire = project.graph.wire(wire_id)?;
    let from_name = project
        .graph
        .node(wire.from.0)
        .map_or("Source", |n| n.name.as_str());
    let to_name = project
        .graph
        .node(wire.to.0)
        .map_or("Target", |n| n.name.as_str());

    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::new();
    for spec in wire.param_specs() {
        let tag = alloc
            .allocate_preferred(Some(spec.tag), spec.name)
            .unwrap_or(spec.tag);
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: spec.name.to_string(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::wire(wire_id, spec.id)),
                scale: spec.scale,
                default_norm: spec.default_norm,
                modulatable: spec.is_modulatable(),
            },
        });
    }
    if matches!(wire.payload, WirePayload::Score(_)) {
        if let Some(tag) = alloc.allocate_preferred(Some(SafeTag::R), "Score Jump") {
            petals.push(RadialPetal {
                tag: PetalTag::Safe(tag),
                label: "Score Jump >".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::ScoreJump {
                    wire: wire_id,
                })),
            });
        }
    }
    if let Some(tag) = alloc.allocate_preferred(Some(SafeTag::X), "Unplug Wire") {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: "Unplug Wire".into(),
            role: PetalRole::Action(RadialEffect::DisconnectWire(wire_id)),
        });
    }
    let title = format!("{from_name} -> {to_name}");
    let petals = cap_petals_with_overflow(title.clone(), petals);
    Some(RadialSession::new(
        RadialKind::WireSculpt { wire: wire_id },
        title,
        crate::view::RadialAnchor::Cluster(midpoint),
        petals,
    ))
}

/// Build `[r] Score Jump >` sub-ring strictly for `WirePayload::Score` wires.
pub fn build_score_jump_subring(
    project: &Project,
    wire_id: WireId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let title = project
        .graph
        .wire(wire_id)
        .map(|w| {
            let a = project
                .graph
                .node(w.from.0)
                .map_or("From", |n| n.name.as_str());
            let b = project.graph.node(w.to.0).map_or("To", |n| n.name.as_str());
            format!("Score Jump · {a} -> {b}")
        })
        .unwrap_or_else(|| "Score Jump".into());
    let presets = [
        (SafeTag::N, "Next", ScoreTransition::Next),
        (
            SafeTag::V,
            "Volta Pass (×2)",
            ScoreTransition::VoltaPass { pass: 2 },
        ),
        (
            SafeTag::O,
            "Loop Back (×2)",
            ScoreTransition::LoopBack { repeats: 1 },
        ),
        (SafeTag::S, "Dal Segno (D.S.)", ScoreTransition::DalSegno),
        (SafeTag::C, "Da Capo (D.C.)", ScoreTransition::DaCapo),
        (SafeTag::T, "To Coda", ScoreTransition::ToCoda),
        (SafeTag::F, "Fine (Stop)", ScoreTransition::Fine),
    ];
    let petals = presets
        .into_iter()
        .map(|(tag, label, transition)| RadialPetal {
            tag: PetalTag::Safe(tag),
            label: label.into(),
            role: PetalRole::Action(RadialEffect::SetScoreTransition {
                wire: wire_id,
                transition,
            }),
        })
        .collect();
    RadialSession::new(RadialKind::SubRing, title, anchor, petals)
}

fn creates_non_score_cycle(project: &Project, from: NodeId, to: NodeId) -> bool {
    if from == to {
        return true;
    }
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(to);
    queue.push_back(to);
    while let Some(curr) = queue.pop_front() {
        for wire in project.graph.wires().values() {
            if matches!(wire.payload, WirePayload::Score(_)) || wire.from.0 != curr {
                continue;
            }
            if wire.to.0 == from {
                return true;
            }
            if visited.insert(wire.to.0) {
                queue.push_back(wire.to.0);
            }
        }
    }
    false
}

fn is_signal_compatible_connection(
    project: &Project,
    from: (NodeId, OutPort),
    dst_id: NodeId,
    in_port: InPort,
    payload: &WirePayload,
) -> bool {
    let Some(src_body) = project.graph.node(from.0).map(|n| &n.body) else {
        return false;
    };
    let Some(dst_body) = project.graph.node(dst_id).map(|n| &n.body) else {
        return false;
    };
    // Master Out is a terminal sink and never sources new wires.
    if matches!(src_body, NodeBody::Bus(b) if b.role == BusRole::Master) {
        return false;
    }
    if !can_connect(src_body, from.1, dst_body, in_port) {
        return false;
    }
    if !matches!(payload, WirePayload::Score(_)) && creates_non_score_cycle(project, from.0, dst_id)
    {
        return false;
    }
    true
}

/// Build `w` Hub Connect Picker when pressing `w` on the Hub card (`focus == center`),
/// strictly filtering candidates to signal-compatible, cycle-safe connections and capping at 8 petals.
pub fn build_hub_wire_picker_radial(
    project: &Project,
    hub_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::new();
    if let Some(hub_node) = project.graph.node(hub_id) {
        let already_wired =
            |from: (NodeId, OutPort), to: (NodeId, InPort), payload: &WirePayload| {
                !matches!(payload, WirePayload::Score(_))
                    && project
                        .graph
                        .wires()
                        .values()
                        .any(|w| w.from == from && w.to == to)
            };
        for (&nid, candidate) in project.graph.nodes() {
            if nid == hub_id {
                continue;
            }
            if let Ok((actual_from, in_port, payload)) = crate::authoring::infer_best_connection(
                &candidate.body,
                (nid, OutPort::Out),
                &hub_node.body,
                hub_id,
                None,
            ) {
                if !already_wired(actual_from, (hub_id, in_port), &payload)
                    && is_signal_compatible_connection(
                        project,
                        actual_from,
                        hub_id,
                        in_port,
                        &payload,
                    )
                {
                    let Some(tag) = alloc.allocate(&candidate.name) else {
                        break;
                    };
                    petals.push(RadialPetal {
                        tag: PetalTag::Safe(tag),
                        label: format!("← {}", candidate.name),
                        role: PetalRole::Action(RadialEffect::ConnectHubSource {
                            source: nid,
                            hub: hub_id,
                        }),
                    });
                }
            }
            if let Ok((actual_from, in_port, payload)) = crate::authoring::infer_best_connection(
                &hub_node.body,
                (hub_id, OutPort::Out),
                &candidate.body,
                nid,
                None,
            ) {
                if !already_wired(actual_from, (nid, in_port), &payload)
                    && is_signal_compatible_connection(project, actual_from, nid, in_port, &payload)
                {
                    let Some(tag) = alloc.allocate(&candidate.name) else {
                        break;
                    };
                    petals.push(RadialPetal {
                        tag: PetalTag::Safe(tag),
                        label: format!("→ {}", candidate.name),
                        role: PetalRole::Action(RadialEffect::ConnectHubTarget {
                            hub: hub_id,
                            target: nid,
                        }),
                    });
                }
            }
        }
    }
    let petals = cap_petals_with_overflow("Connect Existing Node", petals);
    RadialSession::new(
        RadialKind::HubWirePicker { hub: hub_id },
        "Connect Existing Node",
        anchor,
        petals,
    )
}

/// Select an existing modulatable [`ParamTarget`] in `project` suitable as an initial target
/// for `TransformOp::Lock { target }`, preferring `preferred`, then downstream voice/FX parameters,
/// and falling back to Master `BusSpec::PARAM_GAIN`.
pub fn default_lock_target_for_project(
    project: &Project,
    preferred: Option<(NodeId, ParamId)>,
) -> Option<ParamTarget> {
    if let Some((nid, pid)) = preferred {
        let cand = ParamTarget::node(nid, pid);
        if project.graph.is_valid_param_target(cand, true) {
            return Some(cand);
        }
    }
    for (&nid, node) in project.graph.nodes() {
        if matches!(node.body, NodeBody::Section(_) | NodeBody::Bus(_)) {
            continue;
        }
        if let Some(spec) = node.body.param_specs().iter().find(|s| s.is_modulatable()) {
            let cand = ParamTarget::node(nid, spec.id);
            if project.graph.is_valid_param_target(cand, true) {
                return Some(cand);
            }
        }
    }
    if let Some(master_id) = project.graph.master_bus_id() {
        let cand = ParamTarget::node(master_id, BusSpec::PARAM_GAIN);
        if project.graph.is_valid_param_target(cand, true) {
            return Some(cand);
        }
    }
    project.graph.nodes().iter().find_map(|(&nid, n)| {
        n.body
            .param_specs()
            .iter()
            .find(|s| s.is_modulatable())
            .map(|s| ParamTarget::node(nid, s.id))
    })
}

fn transform_pitch_items() -> Vec<(SafeTag, &'static str, NodeBody)> {
    vec![
        (
            SafeTag::T,
            "Transpose",
            NodeBody::Transform(TransformOp::Transpose {
                amount: 0,
                mode: TransposeMode::Semitones,
            }),
        ),
        (
            SafeTag::A,
            "Arp",
            NodeBody::Transform(TransformOp::Arp {
                mode: ArpMode::Up,
                rate_div: 1,
                octaves: 1,
                gate: 0.75,
            }),
        ),
        (
            SafeTag::F,
            "Fold",
            NodeBody::Transform(TransformOp::Fold {
                low_midi: 48,
                high_midi: 72,
            }),
        ),
        (
            SafeTag::U,
            "Follow",
            NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
        ),
        (
            SafeTag::I,
            "SamplePitch",
            NodeBody::Transform(TransformOp::SamplePitch { offset_degrees: 0 }),
        ),
        (
            SafeTag::Y,
            "Velocity",
            NodeBody::Transform(TransformOp::Velocity { scale: 1.0 }),
        ),
        (SafeTag::G, "Shape", NodeBody::Transform(TransformOp::Shape)),
    ]
}

fn transform_time_items() -> Vec<(SafeTag, &'static str, NodeBody)> {
    vec![
        (
            SafeTag::S,
            "Swing",
            NodeBody::Transform(TransformOp::Swing { amount: 0.1 }),
        ),
        (
            SafeTag::R,
            "Ratchet",
            NodeBody::Transform(TransformOp::Ratchet {
                count: 2,
                decay: 0.0,
            }),
        ),
        (
            SafeTag::D,
            "Degrade",
            NodeBody::Transform(TransformOp::Degrade {
                prob: 0.75,
                seed: 1,
            }),
        ),
        (
            SafeTag::O,
            "Rotate",
            NodeBody::Transform(TransformOp::Rotate { steps: 1 }),
        ),
        (
            SafeTag::V,
            "Reverse",
            NodeBody::Transform(TransformOp::Reverse),
        ),
        (
            SafeTag::I,
            "TimeScale",
            NodeBody::Transform(TransformOp::TimeScale { num: 2, den: 1 }),
        ),
        (
            SafeTag::E,
            "Every",
            NodeBody::Transform(TransformOp::Every {
                period: 4,
                cycle_hit: 4,
                op: Box::new(TransformOp::Reverse),
            }),
        ),
    ]
}

fn transform_combine_items(project: &Project) -> Vec<(SafeTag, &'static str, NodeBody)> {
    let mut items = vec![
        (SafeTag::M, "Mask", NodeBody::Transform(TransformOp::Mask)),
        (
            SafeTag::C,
            "Concat",
            NodeBody::Transform(TransformOp::Concat),
        ),
        (SafeTag::N, "Stack", NodeBody::Transform(TransformOp::Stack)),
        (
            SafeTag::R,
            "Extract Rhythm",
            NodeBody::Transform(TransformOp::ExtractRhythm { pitch_midi: 60 }),
        ),
        (
            SafeTag::T,
            "Extract Contour",
            NodeBody::Transform(TransformOp::ExtractContour { anchor_midi: 60 }),
        ),
        (
            SafeTag::D,
            "Variation",
            NodeBody::Variation(cadence_core::graph::VariationSpec::default()),
        ),
    ];
    if let Some(target) = default_lock_target_for_project(project, None) {
        items.push((
            SafeTag::V,
            "Lock",
            NodeBody::Transform(TransformOp::Lock { target }),
        ));
    }
    items.push((SafeTag::Z, "Split", NodeBody::Split(SplitSpec::default())));
    items
}

fn audio_space_mod_items() -> Vec<(SafeTag, &'static str, NodeBody)> {
    vec![
        (
            SafeTag::M,
            "Chorus",
            NodeBody::Chorus(ChorusPatch::default()),
        ),
        (SafeTag::Y, "Delay", NodeBody::Delay(DelayPatch::default())),
        (
            SafeTag::R,
            "Reverb",
            NodeBody::Reverb(ReverbPatch::default()),
        ),
        (
            SafeTag::E,
            "Resonator",
            NodeBody::Resonator(ResonatorModule::default()),
        ),
        (SafeTag::O, "Lo-Fi", NodeBody::LoFi(LoFiModule::default())),
    ]
}

fn audio_dynamics_bus_items() -> Vec<(SafeTag, &'static str, NodeBody)> {
    vec![
        (
            SafeTag::C,
            "Compressor",
            NodeBody::Compressor(CompressorPatch::default()),
        ),
        (
            SafeTag::I,
            "Limiter",
            NodeBody::Limiter(LimiterPatch::default()),
        ),
        (SafeTag::V, "VCA", NodeBody::Vca(VcaModule::default())),
        (SafeTag::B, "Group Bus", NodeBody::Bus(BusSpec::group())),
        (
            SafeTag::U,
            "Return Bus",
            NodeBody::Bus(BusSpec::aux_return()),
        ),
    ]
}

fn build_target_item_petals(
    target: SubRingAttachTarget,
    items: Vec<(SafeTag, &'static str, NodeBody)>,
) -> Vec<RadialPetal> {
    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::with_capacity(items.len());
    for (pref, name, body) in items {
        let Some(tag) = alloc.allocate_preferred(Some(pref), name) else {
            break;
        };
        let effect = match target {
            SubRingAttachTarget::Splice(wire) => RadialEffect::SpliceWire { wire, name, body },
            SubRingAttachTarget::Attach { hub, dir } => RadialEffect::AttachNode {
                hub,
                dir,
                name,
                body,
            },
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: name.to_string(),
            role: PetalRole::Action(effect),
        });
    }
    petals
}

/// Build `i` Splice Inline Radial for `wire_id` strictly capped at 4–8 petals via composable sub-rings.
pub fn build_splice_radial(
    project: &Project,
    wire_id: WireId,
    midpoint: [f32; 2],
) -> Option<RadialSession> {
    let wire = project.graph.wire(wire_id)?;
    let from_node = project.graph.node(wire.from.0)?;
    let sig = out_port_signal(&from_node.body, wire.from.1)?;
    let target = SubRingAttachTarget::Splice(wire_id);

    let petals: Vec<RadialPetal> = match sig {
        SignalKind::Score if wire.from.1 == OutPort::Out => build_target_item_petals(
            target,
            vec![(
                SafeTag::S,
                "Section",
                NodeBody::Section(SectionSpec::default()),
            )],
        ),
        SignalKind::Score => Vec::new(),
        SignalKind::Control => build_target_item_petals(
            target,
            vec![
                (SafeTag::M, "Macro", NodeBody::Macro(MacroSpec::default())),
                (SafeTag::C, "Curve", NodeBody::Curve(CurveSpec::default())),
                (SafeTag::O, "LFO", NodeBody::Lfo(LfoModule::default())),
                (SafeTag::E, "Env", NodeBody::Env(EnvModule::default())),
            ],
        ),
        SignalKind::Events => {
            let mut list = build_target_item_petals(
                target,
                vec![
                    (
                        SafeTag::T,
                        "Transpose",
                        NodeBody::Transform(TransformOp::Transpose {
                            amount: 0,
                            mode: TransposeMode::Semitones,
                        }),
                    ),
                    (
                        SafeTag::A,
                        "Arp",
                        NodeBody::Transform(TransformOp::Arp {
                            mode: ArpMode::Up,
                            rate_div: 1,
                            octaves: 1,
                            gate: 0.75,
                        }),
                    ),
                    (
                        SafeTag::S,
                        "Swing",
                        NodeBody::Transform(TransformOp::Swing { amount: 0.1 }),
                    ),
                    (
                        SafeTag::R,
                        "Ratchet",
                        NodeBody::Transform(TransformOp::Ratchet {
                            count: 2,
                            decay: 0.0,
                        }),
                    ),
                    (SafeTag::Z, "Split", NodeBody::Split(SplitSpec::default())),
                ],
            );
            list.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::P),
                label: "Pitch & Harmony >".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::TransformPitch {
                    target,
                })),
            });
            list.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::M),
                label: "Time & Prob >".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::TransformTime {
                    target,
                })),
            });
            list.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::C),
                label: "Combine >".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::TransformCombine {
                    target,
                })),
            });
            list
        }
        SignalKind::Audio => {
            let mut list = build_target_item_petals(
                target,
                vec![
                    (
                        SafeTag::F,
                        "Filter",
                        NodeBody::Filter(FilterModule::default()),
                    ),
                    (SafeTag::D, "Drive", NodeBody::Drive(DriveModule::default())),
                    (SafeTag::Q, "EQ", NodeBody::Eq(EqPatch::default())),
                    (SafeTag::V, "VCA", NodeBody::Vca(VcaModule::default())),
                    (SafeTag::O, "Lo-Fi", NodeBody::LoFi(LoFiModule::default())),
                ],
            );
            list.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::S),
                label: "Space & Mod >".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::AudioSpaceMod {
                    target,
                })),
            });
            list.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::C),
                label: "Dynamics & Buses >".into(),
                role: PetalRole::Action(RadialEffect::PushSubRing(
                    SubRingKind::AudioDynamicsBuses { target },
                )),
            });
            list
        }
    };

    debug_assert!(petals.len() <= MAX_RADIAL_PETALS);
    Some(RadialSession::new(
        RadialKind::Splice { wire: wire_id },
        format!("Splice Inline ({sig:?})"),
        crate::view::RadialAnchor::Cluster(midpoint),
        petals,
    ))
}

/// Build Hub-level `i` Splice Wire Picker when pressing `i` on the centered node (`focus == center`),
/// guiding the user to pick an explicit `A -> B` wire or focus a neighbor with `h/j/k/l` first.
pub fn build_hub_splice_picker_radial(
    project: &Project,
    hub_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::new();
    let hub_ep = effective_cluster_node(&project.graph, hub_id, Some(hub_id));
    for (&wid, wire) in project.graph.wires() {
        let from_ep = effective_cluster_node(&project.graph, wire.from.0, Some(hub_id));
        let to_ep = effective_cluster_node(&project.graph, wire.to.0, Some(hub_id));
        let incident =
            wire.from.0 == hub_id || wire.to.0 == hub_id || from_ep == hub_ep || to_ep == hub_ep;
        if !incident
            || (from_ep == hub_ep && to_ep == hub_ep && wire.from.0 != wire.to.0)
            || matches!(wire.payload, WirePayload::Activate(_))
            || (matches!(wire.payload, WirePayload::Score(_)) && wire.from.1 != OutPort::Out)
        {
            continue;
        }
        let a = project
            .graph
            .node(wire.from.0)
            .map_or("From", |n| n.name.as_str());
        let b = project
            .graph
            .node(wire.to.0)
            .map_or("To", |n| n.name.as_str());
        let label = format!("{a} -> {b} >");
        let Some(tag) = alloc.allocate(&label) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label,
            role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::SpliceForWire {
                wire: wid,
            })),
        });
    }
    if petals.is_empty() {
        return None;
    }
    let hub_name = project
        .graph
        .node(hub_id)
        .map_or("Node", |n| n.name.as_str());
    let title = format!("Splice · Pick Wire on {hub_name}");
    let petals = cap_petals_with_overflow(title.clone(), petals);
    Some(RadialSession::new(
        RadialKind::SubRing,
        title,
        anchor,
        petals,
    ))
}

/// Build `a` + `h/j/k/l` Attach Sector Radial around `hub_id` in `dir`,
/// capped at 4–8 petals with composable sub-rings, `Env`/`Noise`, and `--empty` starter rigs.
pub fn build_attach_sector_radial(
    project: &Project,
    hub_id: NodeId,
    dir: CompassDir,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let hub = project.graph.node(hub_id)?;
    let hub_dom = body_domain(&hub.body);
    let empty_project = is_empty_project(project);
    let target = SubRingAttachTarget::Attach { hub: hub_id, dir };

    let mut petals: Vec<RadialPetal> = match dir {
        CompassDir::North => {
            let mut list = build_target_item_petals(
                target,
                vec![(
                    SafeTag::S,
                    "Section",
                    NodeBody::Section(SectionSpec::default()),
                )],
            );
            if empty_project {
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::G),
                    label: "Starter Rigs >".into(),
                    role: PetalRole::Action(RadialEffect::PushSubRing(SubRingKind::StarterRigs {
                        hub: hub_id,
                    })),
                });
            }
            list.push(RadialPetal {
                tag: PetalTag::Safe(SafeTag::P),
                label: "Preset Browser".into(),
                role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::PresetBrowser)),
            });
            list
        }
        CompassDir::South => {
            if hub_dom == SignalKind::Score {
                let mut list = build_target_item_petals(
                    target,
                    vec![
                        (
                            SafeTag::S,
                            "Next Section",
                            NodeBody::Section(SectionSpec::default()),
                        ),
                        (
                            SafeTag::V,
                            "Δ Variation Section",
                            NodeBody::Section(SectionSpec {
                                base_section: Some(hub_id),
                                ..SectionSpec::default()
                            }),
                        ),
                        (SafeTag::N, "Notes", NodeBody::Notes(NotesSpec::default())),
                        (
                            SafeTag::U,
                            "Euclidean",
                            NodeBody::Euclidean(EuclidSpec::default()),
                        ),
                        (SafeTag::C, "Curve", NodeBody::Curve(CurveSpec::default())),
                        (SafeTag::M, "Macro", NodeBody::Macro(MacroSpec::default())),
                    ],
                );
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::P),
                    label: "Preset Browser".into(),
                    role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::PresetBrowser)),
                });
                list
            } else {
                let mut list = build_target_item_petals(
                    target,
                    vec![
                        (SafeTag::M, "Macro", NodeBody::Macro(MacroSpec::default())),
                        (SafeTag::C, "Curve", NodeBody::Curve(CurveSpec::default())),
                        (SafeTag::O, "LFO", NodeBody::Lfo(LfoModule::default())),
                        (SafeTag::E, "Env", NodeBody::Env(EnvModule::default())),
                        (
                            SafeTag::U,
                            "Euclidean",
                            NodeBody::Euclidean(EuclidSpec::default()),
                        ),
                    ],
                );
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::P),
                    label: "Preset Browser".into(),
                    role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::PresetBrowser)),
                });
                list
            }
        }
        CompassDir::West => match hub_dom {
            SignalKind::Score => {
                let mut list = build_target_item_petals(
                    target,
                    vec![(
                        SafeTag::S,
                        "Section",
                        NodeBody::Section(SectionSpec::default()),
                    )],
                );
                if empty_project {
                    list.push(RadialPetal {
                        tag: PetalTag::Safe(SafeTag::G),
                        label: "Starter Rigs >".into(),
                        role: PetalRole::Action(RadialEffect::PushSubRing(
                            SubRingKind::StarterRigs { hub: hub_id },
                        )),
                    });
                }
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::P),
                    label: "Preset Browser".into(),
                    role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::PresetBrowser)),
                });
                list
            }
            SignalKind::Events => {
                let mut list = build_target_item_petals(
                    target,
                    vec![
                        (SafeTag::N, "Notes", NodeBody::Notes(NotesSpec::default())),
                        (
                            SafeTag::U,
                            "Euclidean",
                            NodeBody::Euclidean(EuclidSpec::default()),
                        ),
                        (SafeTag::Z, "Split", NodeBody::Split(SplitSpec::default())),
                    ],
                );
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::P),
                    label: "Preset Browser".into(),
                    role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::PresetBrowser)),
                });
                list
            }
            SignalKind::Audio => {
                let mut items = vec![
                    (SafeTag::V, "VCO", NodeBody::Vco(VcoModule::default())),
                    (
                        SafeTag::S,
                        "Sampler",
                        NodeBody::Sampler(SamplerModule::default()),
                    ),
                    (SafeTag::N, "Noise", NodeBody::Noise(NoiseModule::default())),
                    (
                        SafeTag::A,
                        "AudioIn",
                        NodeBody::AudioIn(AudioInSpec::default()),
                    ),
                    (
                        SafeTag::R,
                        "Resonator",
                        NodeBody::Resonator(ResonatorModule::default()),
                    ),
                    (SafeTag::Z, "Split", NodeBody::Split(SplitSpec::default())),
                ];
                if !empty_project {
                    items.push((SafeTag::I, "Notes", NodeBody::Notes(NotesSpec::default())));
                }
                let mut list = build_target_item_petals(target, items);
                if empty_project {
                    list.push(RadialPetal {
                        tag: PetalTag::Safe(SafeTag::G),
                        label: "Starter Rigs >".into(),
                        role: PetalRole::Action(RadialEffect::PushSubRing(
                            SubRingKind::StarterRigs { hub: hub_id },
                        )),
                    });
                }
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::P),
                    label: "Preset Browser".into(),
                    role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::PresetBrowser)),
                });
                list
            }
            SignalKind::Control => {
                let mut list = build_target_item_petals(
                    target,
                    vec![
                        (SafeTag::C, "Curve", NodeBody::Curve(CurveSpec::default())),
                        (SafeTag::O, "LFO", NodeBody::Lfo(LfoModule::default())),
                        (SafeTag::E, "Env", NodeBody::Env(EnvModule::default())),
                        (SafeTag::M, "Macro", NodeBody::Macro(MacroSpec::default())),
                    ],
                );
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::P),
                    label: "Preset Browser".into(),
                    role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::PresetBrowser)),
                });
                list
            }
        },
        CompassDir::East => match hub_dom {
            SignalKind::Score => {
                let items = vec![
                    (SafeTag::N, "Notes", NodeBody::Notes(NotesSpec::default())),
                    (
                        SafeTag::U,
                        "Euclidean",
                        NodeBody::Euclidean(EuclidSpec::default()),
                    ),
                    (SafeTag::Z, "Split", NodeBody::Split(SplitSpec::default())),
                    (SafeTag::C, "Curve", NodeBody::Curve(CurveSpec::default())),
                    (
                        SafeTag::S,
                        "Next Section",
                        NodeBody::Section(SectionSpec::default()),
                    ),
                    (
                        SafeTag::V,
                        "Δ Variation Section",
                        NodeBody::Section(SectionSpec {
                            base_section: Some(hub_id),
                            ..SectionSpec::default()
                        }),
                    ),
                ];
                let mut list = build_target_item_petals(target, items);
                if empty_project {
                    list.push(RadialPetal {
                        tag: PetalTag::Safe(SafeTag::G),
                        label: "Starter Rigs >".into(),
                        role: PetalRole::Action(RadialEffect::PushSubRing(
                            SubRingKind::StarterRigs { hub: hub_id },
                        )),
                    });
                }
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::P),
                    label: "Preset Browser".into(),
                    role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::PresetBrowser)),
                });
                list
            }
            SignalKind::Events => {
                let mut list = build_target_item_petals(
                    target,
                    vec![
                        (SafeTag::V, "VCO", NodeBody::Vco(VcoModule::default())),
                        (
                            SafeTag::S,
                            "Sampler",
                            NodeBody::Sampler(SamplerModule::default()),
                        ),
                        (SafeTag::N, "Noise", NodeBody::Noise(NoiseModule::default())),
                        (
                            SafeTag::R,
                            "Resonator",
                            NodeBody::Resonator(ResonatorModule::default()),
                        ),
                        (SafeTag::Z, "Split", NodeBody::Split(SplitSpec::default())),
                    ],
                );
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::T),
                    label: "Pitch & Harmony >".into(),
                    role: PetalRole::Action(RadialEffect::PushSubRing(
                        SubRingKind::TransformPitch { target },
                    )),
                });
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::M),
                    label: "Time & Prob >".into(),
                    role: PetalRole::Action(RadialEffect::PushSubRing(
                        SubRingKind::TransformTime { target },
                    )),
                });
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::C),
                    label: "Combine >".into(),
                    role: PetalRole::Action(RadialEffect::PushSubRing(
                        SubRingKind::TransformCombine { target },
                    )),
                });
                list
            }
            SignalKind::Control | SignalKind::Audio => {
                let mut list = build_target_item_petals(
                    target,
                    vec![
                        (
                            SafeTag::F,
                            "Filter",
                            NodeBody::Filter(FilterModule::default()),
                        ),
                        (SafeTag::D, "Drive", NodeBody::Drive(DriveModule::default())),
                        (SafeTag::Q, "EQ", NodeBody::Eq(EqPatch::default())),
                        (SafeTag::V, "VCA", NodeBody::Vca(VcaModule::default())),
                        (SafeTag::E, "Env", NodeBody::Env(EnvModule::default())),
                    ],
                );
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::S),
                    label: "Space & Mod >".into(),
                    role: PetalRole::Action(RadialEffect::PushSubRing(
                        SubRingKind::AudioSpaceMod { target },
                    )),
                });
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::C),
                    label: "Dynamics & Buses >".into(),
                    role: PetalRole::Action(RadialEffect::PushSubRing(
                        SubRingKind::AudioDynamicsBuses { target },
                    )),
                });
                list.push(RadialPetal {
                    tag: PetalTag::Safe(SafeTag::P),
                    label: "Preset Browser".into(),
                    role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::PresetBrowser)),
                });
                list
            }
        },
    };

    petals = cap_petals_with_overflow(format!("Attach {} ({})", dir.label(), hub.name), petals);
    Some(RadialSession::new(
        RadialKind::Attach { hub: hub_id, dir },
        format!("Attach {} ({})", dir.label(), hub.name),
        anchor,
        petals,
    ))
}

/// Build the Starter Rigs composable sub-ring (`Synth Voice`, `Sampler Voice`, `Percussion Kit`).
pub fn build_starter_rigs_subring(hub: NodeId, anchor: crate::view::RadialAnchor) -> RadialSession {
    let petals = vec![
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::V),
            label: "Synth Voice".into(),
            role: PetalRole::Action(RadialEffect::SpawnStarterRig {
                hub,
                rig: StarterRigKind::SynthVoice,
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::S),
            label: "Sampler Voice".into(),
            role: PetalRole::Action(RadialEffect::SpawnStarterRig {
                hub,
                rig: StarterRigKind::SamplerVoice,
            }),
        },
        RadialPetal {
            tag: PetalTag::Safe(SafeTag::P),
            label: "Percussion Kit".into(),
            role: PetalRole::Action(RadialEffect::SpawnStarterRig {
                hub,
                rig: StarterRigKind::PercussionKit,
            }),
        },
    ];
    RadialSession::new(RadialKind::SubRing, "Starter Rigs", anchor, petals)
}

/// Materialize any composable `SubRingKind` into a bounded `RadialSession` (`<= 8` petals).
pub fn build_subring(
    project: &Project,
    sub: SubRingKind,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    match sub {
        SubRingKind::Sections => super::global_menus::build_sections_subring(project, anchor),
        SubRingKind::ScoreJump { wire } => build_score_jump_subring(project, wire, anchor),
        SubRingKind::TransformPitch { target } => RadialSession::new(
            RadialKind::SubRing,
            "Pitch & Harmony Transforms",
            anchor,
            build_target_item_petals(target, transform_pitch_items()),
        ),
        SubRingKind::TransformTime { target } => RadialSession::new(
            RadialKind::SubRing,
            "Time & Prob Transforms",
            anchor,
            build_target_item_petals(target, transform_time_items()),
        ),
        SubRingKind::TransformCombine { target } => RadialSession::new(
            RadialKind::SubRing,
            "Combine & Split Transforms",
            anchor,
            build_target_item_petals(target, transform_combine_items(project)),
        ),
        SubRingKind::AudioSpaceMod { target } => RadialSession::new(
            RadialKind::SubRing,
            "Space & Mod FX",
            anchor,
            build_target_item_petals(target, audio_space_mod_items()),
        ),
        SubRingKind::AudioDynamicsBuses { target } => RadialSession::new(
            RadialKind::SubRing,
            "Dynamics & Buses",
            anchor,
            build_target_item_petals(target, audio_dynamics_bus_items()),
        ),
        SubRingKind::StarterRigs { hub } => build_starter_rigs_subring(hub, anchor),
        SubRingKind::SectionKey { section } => {
            super::menus::build_section_key_subring(project, section, anchor)
        }
        SubRingKind::SectionDeltas { section } => {
            super::menus::build_section_deltas_subring(project, section, anchor)
        }
        SubRingKind::NotePitchChords { node, step, pitch } => {
            super::element_menus::build_note_pitch_chords_subring(node, step, pitch, anchor)
        }
        SubRingKind::PolySettings { group } => {
            super::global_menus::build_poly_settings_subring(group, anchor)
        }
        SubRingKind::SpliceForWire { wire } => {
            let mut session = build_splice_radial(project, wire, [0.0, 0.0]).unwrap_or_else(|| {
                RadialSession::new(
                    RadialKind::Splice { wire },
                    "Splice Inline",
                    anchor,
                    Vec::new(),
                )
            });
            session.anchor = anchor;
            session
        }
        SubRingKind::BusSends { bus } => {
            super::lens_menus::build_bus_sends_subring(project, bus, anchor)
        }
        SubRingKind::BusInserts { bus } => {
            super::lens_menus::build_bus_inserts_subring(project, bus, anchor)
        }
        SubRingKind::InlineInsertOps { insert } => super::lens_menus::build_inline_insert_radial(
            project, insert, anchor,
        )
        .unwrap_or_else(|| RadialSession::new(RadialKind::SubRing, "Insert", anchor, Vec::new())),
        SubRingKind::PhraseVoicing { node, tick } => {
            super::element_menus::build_phrase_voicing_subring(node, tick, anchor)
        }
        SubRingKind::PhraseArticulation { node, step, pitch } => {
            super::element_menus::build_phrase_articulation_subring(node, step, pitch, anchor)
        }
        SubRingKind::PhraseSplitTuplet { node, tick } => {
            super::element_menus::build_phrase_split_tuplet_subring(node, tick, anchor)
        }
        SubRingKind::OrbitSwapPart {
            section,
            current_part,
        } => super::lens_menus::build_orbit_swap_subring(project, section, current_part, anchor),
        SubRingKind::SamplerRegion {
            node,
            slice_index,
            total_frames,
        } => super::element_menus::build_sampler_region_subring(
            node,
            slice_index,
            total_frames,
            anchor,
        ),
        SubRingKind::SamplerSlices { node } => {
            super::element_menus::build_sampler_slices_subring(node, anchor)
        }
        SubRingKind::SamplerBufferOps { node, total_frames } => {
            super::element_menus::build_sampler_buffer_ops_subring(
                project,
                node,
                total_frames,
                anchor,
            )
        }
        SubRingKind::NodeModulators { node } => {
            super::lens_menus::build_node_modulators_subring(project, node, anchor)
        }
        SubRingKind::MorePetals { title, petals } => {
            RadialSession::new(RadialKind::SubRing, title, anchor, petals)
        }
    }
}
