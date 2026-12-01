//! Wire, Splice, and Sector-Attach topology radials (`w`, `i`, `a + h/j/k/l`).

use super::{
    PetalRole, PetalTag, RadialEffect, RadialKind, RadialPetal, RadialSession, SculptTarget,
    SheetRequest,
};
use crate::cluster::body_domain;
use crate::keys::CompassDir;
use cadence_core::graph::{
    out_port_signal, ArpMode, BusSpec, CurveSpec, EuclidSpec, MacroSpec, NodeBody, NodeId,
    NotesSpec, OutPort, ParamTarget, Project, SafeTag, SafeTagAllocator, SectionSpec, SignalKind,
    TransformOp, TransposeMode, WireId,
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

/// Build `w` Hub Source Picker when pressing `w` on the Hub card (`focus == center`).
pub fn build_hub_wire_picker_radial(
    project: &Project,
    hub_id: NodeId,
    anchor: crate::view::RadialAnchor,
) -> RadialSession {
    let mut alloc = SafeTagAllocator::new();
    let mut petals = Vec::new();
    if let Some(hub_node) = project.graph.node(hub_id) {
        for (&nid, candidate) in project.graph.nodes() {
            if nid == hub_id {
                continue;
            }
            if crate::authoring::infer_best_connection(
                &candidate.body,
                (nid, OutPort::Out),
                &hub_node.body,
                hub_id,
                None,
            )
            .is_ok()
            {
                let Some(tag) = alloc.allocate(&candidate.name) else {
                    break;
                };
                petals.push(RadialPetal {
                    tag: PetalTag::Safe(tag),
                    label: candidate.name.clone(),
                    role: PetalRole::Action(RadialEffect::ConnectHubSource {
                        source: nid,
                        hub: hub_id,
                    }),
                });
            }
        }
    }
    RadialSession::new(
        RadialKind::HubWirePicker { hub: hub_id },
        "Wire Source -> Hub",
        anchor,
        petals,
    )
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
        SignalKind::Events => vec![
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
        ],
        SignalKind::Control => vec![(SafeTag::M, "Macro", NodeBody::Macro(MacroSpec::default()))],
        SignalKind::Audio => vec![
            (
                SafeTag::F,
                "Filter",
                NodeBody::Filter(FilterModule::default()),
            ),
            (SafeTag::D, "Drive", NodeBody::Drive(DriveModule::default())),
            (SafeTag::O, "Lo-Fi", NodeBody::LoFi(LoFiModule::default())),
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
        ],
    };

    let petals = candidates
        .into_iter()
        .map(|(tag, name, body)| RadialPetal {
            tag: PetalTag::Safe(tag),
            label: name.to_string(),
            role: PetalRole::Action(RadialEffect::SpliceWire {
                wire: wire_id,
                name,
                body,
            }),
        })
        .collect();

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
                    SafeTag::R,
                    "Resonator",
                    NodeBody::Resonator(ResonatorModule::default()),
                ),
                (SafeTag::I, "Notes", NodeBody::Notes(NotesSpec::default())),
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
                (SafeTag::C, "Curve", NodeBody::Curve(CurveSpec::default())),
                (
                    SafeTag::S,
                    "Next Section",
                    NodeBody::Section(SectionSpec::default()),
                ),
            ],
            SignalKind::Events => vec![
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
            ],
            SignalKind::Control | SignalKind::Audio => vec![
                (
                    SafeTag::F,
                    "Filter",
                    NodeBody::Filter(FilterModule::default()),
                ),
                (SafeTag::D, "Drive", NodeBody::Drive(DriveModule::default())),
                (SafeTag::V, "VCA", NodeBody::Vca(VcaModule::default())),
                (SafeTag::Q, "EQ", NodeBody::Eq(EqPatch::default())),
                (
                    SafeTag::C,
                    "Compressor",
                    NodeBody::Compressor(CompressorPatch::default()),
                ),
                (SafeTag::Y, "Delay", NodeBody::Delay(DelayPatch::default())),
                (
                    SafeTag::R,
                    "Reverb",
                    NodeBody::Reverb(ReverbPatch::default()),
                ),
                (SafeTag::B, "Group Bus", NodeBody::Bus(BusSpec::group())),
            ],
        },
    };

    let mut petals: Vec<RadialPetal> = items
        .into_iter()
        .map(|(tag, name, body)| RadialPetal {
            tag: PetalTag::Safe(tag),
            label: name.to_string(),
            role: PetalRole::Action(RadialEffect::AttachNode {
                hub: hub_id,
                dir,
                name,
                body,
            }),
        })
        .collect();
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
