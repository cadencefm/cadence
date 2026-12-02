//! Wire, Splice, and Sector-Attach topology radials (`w`, `i`, `a + h/j/k/l`).

use super::{
    PetalRole, PetalTag, RadialEffect, RadialKind, RadialPetal, RadialSession, SculptTarget,
    SheetRequest,
};
use crate::cluster::body_domain;
use crate::keys::CompassDir;
use cadence_core::graph::{
    out_port_signal, ArpMode, AudioInSpec, BusSpec, CurveSpec, EuclidSpec, MacroSpec, NodeBody,
    NodeId, NotesSpec, OutPort, ParamTarget, Project, SafeTag, SafeTagAllocator, SectionSpec,
    SignalKind, SplitSpec, TransformOp, TransposeMode, WireId, WirePayload,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayPatch, EqPatch, LimiterPatch, ReverbPatch,
};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
    SamplerModule, VcaModule, VcoModule,
};

/// Build `w` Wire Sculptor at the Bezier midpoint of `wire_id`.
pub fn build_wire_sculpt_radial(
    project: &Project,
    wire_id: WireId,
    midpoint: [f32; 2],
) -> Option<RadialSession> {
    let wire = project.graph.wire(wire_id)?;
    let mut petals = Vec::new();
    for spec in wire.param_specs() {
        petals.push(RadialPetal {
            tag: PetalTag::Safe(spec.tag),
            label: spec.name.to_string(),
            role: PetalRole::Sculpt {
                target: SculptTarget::Param(ParamTarget::wire(wire_id, spec.id)),
                scale: spec.scale,
                default_norm: spec.default_norm,
                modulatable: spec.is_modulatable(),
            },
        });
    }
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::X),
        label: "Unplug Wire".into(),
        role: PetalRole::Action(RadialEffect::DisconnectWire(wire_id)),
    });
    Some(RadialSession::new(
        RadialKind::WireSculpt { wire: wire_id },
        format!("Wire · {wire_id}"),
        crate::view::RadialAnchor::Cluster(midpoint),
        petals,
    ))
}

/// Build `w` Hub Connect Picker when pressing `w` on the Hub card (`focus == center`),
/// listing compatible existing project nodes that can connect into or out of the Hub.
pub fn build_hub_wire_picker_radial(
    project: &Project,
    hub_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::new();
    if let Some(hub_node) = project.graph.node(hub_id) {
        let already_wired = |from: (NodeId, OutPort),
                             to: (NodeId, cadence_core::graph::InPort),
                             payload: &WirePayload| {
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
                if !already_wired(actual_from, (hub_id, in_port), &payload) {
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
                if !already_wired(actual_from, (nid, in_port), &payload) {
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
    RadialSession::new(
        RadialKind::HubWirePicker { hub: hub_id },
        "Connect Existing Node",
        anchor,
        petals,
    )
}

fn all_events_transform_and_split_candidates() -> Vec<(SafeTag, &'static str, NodeBody)> {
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
        (
            SafeTag::D,
            "Degrade",
            NodeBody::Transform(TransformOp::Degrade {
                prob: 0.75,
                seed: 1,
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
            SafeTag::O,
            "Rotate",
            NodeBody::Transform(TransformOp::Rotate { steps: 1 }),
        ),
        (
            SafeTag::V,
            "Reverse",
            NodeBody::Transform(TransformOp::Reverse),
        ),
        (SafeTag::Z, "Split", NodeBody::Split(SplitSpec::default())),
        (
            SafeTag::U,
            "Follow",
            NodeBody::Transform(TransformOp::Follow { voice_lead: false }),
        ),
        (
            SafeTag::Y,
            "Velocity",
            NodeBody::Transform(TransformOp::Velocity { scale: 1.0 }),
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
        (SafeTag::M, "Mask", NodeBody::Transform(TransformOp::Mask)),
        (SafeTag::G, "Shape", NodeBody::Transform(TransformOp::Shape)),
        (
            SafeTag::C,
            "Concat",
            NodeBody::Transform(TransformOp::Concat),
        ),
        (SafeTag::N, "Stack", NodeBody::Transform(TransformOp::Stack)),
    ]
}

/// Build `i` Splice Inline Radial for `wire_id` (`Score` / `Events` / `Control` / `Audio`).
pub fn build_splice_radial(
    project: &Project,
    wire_id: WireId,
    midpoint: [f32; 2],
) -> Option<RadialSession> {
    let wire = project.graph.wire(wire_id)?;
    let from_node = project.graph.node(wire.from.0)?;
    let sig = out_port_signal(&from_node.body, wire.from.1)?;

    let candidates: Vec<(SafeTag, &'static str, NodeBody)> = match sig {
        SignalKind::Score if wire.from.1 == OutPort::Out => vec![(
            SafeTag::S,
            "Section",
            NodeBody::Section(SectionSpec::default()),
        )],
        SignalKind::Score => Vec::new(),
        SignalKind::Events => all_events_transform_and_split_candidates(),
        SignalKind::Control => vec![(SafeTag::M, "Macro", NodeBody::Macro(MacroSpec::default()))],
        SignalKind::Audio => vec![
            (
                SafeTag::F,
                "Filter",
                NodeBody::Filter(FilterModule::default()),
            ),
            (SafeTag::D, "Drive", NodeBody::Drive(DriveModule::default())),
            (SafeTag::O, "Lo-Fi", NodeBody::LoFi(LoFiModule::default())),
            (
                SafeTag::E,
                "Resonator",
                NodeBody::Resonator(ResonatorModule::default()),
            ),
            (SafeTag::Q, "EQ", NodeBody::Eq(EqPatch::default())),
            (
                SafeTag::C,
                "Compressor",
                NodeBody::Compressor(CompressorPatch::default()),
            ),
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
        ],
    };

    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::with_capacity(candidates.len());
    for (pref, name, body) in candidates {
        let Some(tag) = alloc.allocate_preferred(Some(pref), name) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: name.to_string(),
            role: PetalRole::Action(RadialEffect::SpliceWire {
                wire: wire_id,
                name,
                body,
            }),
        });
    }

    Some(RadialSession::new(
        RadialKind::Splice { wire: wire_id },
        format!("Splice Inline ({sig:?})"),
        crate::view::RadialAnchor::Cluster(midpoint),
        petals,
    ))
}

/// Build `a` + `h/j/k/l` Attach Sector Radial around `hub_id` in `dir`.
pub fn build_attach_sector_radial(
    project: &Project,
    hub_id: NodeId,
    dir: CompassDir,
    anchor: crate::view::RadialAnchor,
) -> Option<RadialSession> {
    let hub = project.graph.node(hub_id)?;
    let hub_dom = body_domain(&hub.body);
    let items: Vec<(SafeTag, &'static str, NodeBody)> = match dir {
        CompassDir::North => vec![(
            SafeTag::S,
            "Section",
            NodeBody::Section(SectionSpec::default()),
        )],
        CompassDir::South => vec![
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
        CompassDir::West => match hub_dom {
            SignalKind::Score => vec![(
                SafeTag::S,
                "Section",
                NodeBody::Section(SectionSpec::default()),
            )],
            SignalKind::Events => vec![
                (SafeTag::N, "Notes", NodeBody::Notes(NotesSpec::default())),
                (
                    SafeTag::U,
                    "Euclidean",
                    NodeBody::Euclidean(EuclidSpec::default()),
                ),
                (SafeTag::Z, "Split", NodeBody::Split(SplitSpec::default())),
            ],
            SignalKind::Audio => vec![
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
                (SafeTag::I, "Notes", NodeBody::Notes(NotesSpec::default())),
                (
                    SafeTag::U,
                    "Euclidean",
                    NodeBody::Euclidean(EuclidSpec::default()),
                ),
            ],
            SignalKind::Control => vec![
                (SafeTag::C, "Curve", NodeBody::Curve(CurveSpec::default())),
                (SafeTag::O, "LFO", NodeBody::Lfo(LfoModule::default())),
            ],
        },
        CompassDir::East => match hub_dom {
            SignalKind::Score => vec![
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
            ],
            SignalKind::Events => {
                let mut list = vec![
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
                    (SafeTag::V, "VCO", NodeBody::Vco(VcoModule::default())),
                    (
                        SafeTag::S,
                        "Sampler",
                        NodeBody::Sampler(SamplerModule::default()),
                    ),
                    (
                        SafeTag::R,
                        "Resonator",
                        NodeBody::Resonator(ResonatorModule::default()),
                    ),
                    (SafeTag::Z, "Split", NodeBody::Split(SplitSpec::default())),
                ];
                for (tag, name, body) in all_events_transform_and_split_candidates() {
                    if !list.iter().any(|(_, existing, _)| *existing == name) {
                        list.push((tag, name, body));
                    }
                }
                list
            }
            SignalKind::Control | SignalKind::Audio => vec![
                (
                    SafeTag::F,
                    "Filter",
                    NodeBody::Filter(FilterModule::default()),
                ),
                (SafeTag::D, "Drive", NodeBody::Drive(DriveModule::default())),
                (SafeTag::O, "Lo-Fi", NodeBody::LoFi(LoFiModule::default())),
                (
                    SafeTag::E,
                    "Resonator",
                    NodeBody::Resonator(ResonatorModule::default()),
                ),
                (SafeTag::V, "VCA", NodeBody::Vca(VcaModule::default())),
                (SafeTag::Q, "EQ", NodeBody::Eq(EqPatch::default())),
                (
                    SafeTag::C,
                    "Compressor",
                    NodeBody::Compressor(CompressorPatch::default()),
                ),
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
                    SafeTag::I,
                    "Limiter",
                    NodeBody::Limiter(LimiterPatch::default()),
                ),
                (SafeTag::B, "Group Bus", NodeBody::Bus(BusSpec::group())),
                (
                    SafeTag::U,
                    "Return Bus",
                    NodeBody::Bus(BusSpec::aux_return()),
                ),
            ],
        },
    };

    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::P);
    let mut petals: Vec<RadialPetal> = Vec::with_capacity(items.len() + 1);
    for (pref, name, body) in items {
        let Some(tag) = alloc.allocate_preferred(Some(pref), name) else {
            break;
        };
        petals.push(RadialPetal {
            tag: PetalTag::Safe(tag),
            label: name.to_string(),
            role: PetalRole::Action(RadialEffect::AttachNode {
                hub: hub_id,
                dir,
                name,
                body,
            }),
        });
    }
    petals.push(RadialPetal {
        tag: PetalTag::Safe(SafeTag::P),
        label: "Preset Browser".into(),
        role: PetalRole::Action(RadialEffect::OpenSheet(SheetRequest::PresetBrowser)),
    });

    Some(RadialSession::new(
        RadialKind::Attach { hub: hub_id, dir },
        format!("Attach {} ({})", dir.label(), hub.name),
        anchor,
        petals,
    ))
}
