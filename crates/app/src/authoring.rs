//! Live authoring registers (`y/p` Share Cord, `Y/P` Clone & Attach) and
//! smart port inference for rapid keyboard patching (`x` unplug, `X` dissolve, `m`/`s` mute/solo).

use crate::action::{Action, SubgraphRef};
use crate::cluster::ClusterSolver;
use anyhow::{bail, Context, Result};
use cadence_core::graph::{
    accepts_in_port, can_connect, out_port_signal, ClusterEndpoint, GroupId, InPort, NodeBody,
    NodeId, OutPort, ParamId, Project, ProjectGraph, ScoreEdge, SignalKind, SubgraphPreset,
    WirePayload,
};
use std::collections::BTreeSet;

/// Global `y/p` Share Cord and `Y/P` Clone & Attach registers.
#[derive(Clone, Debug, Default)]
pub struct AuthoringRegisters {
    pub cord_source: Option<(NodeId, OutPort)>,
    pub blueprint: Option<SubgraphPreset>,
}

impl AuthoringRegisters {
    pub fn sanitize(&mut self, project: &Project) {
        if let Some((nid, _)) = self.cord_source {
            if project.graph.node(nid).is_none() {
                self.cord_source = None;
            }
        }
    }

    /// `y`: Grab a live output cord from `focus`.
    pub fn yank_cord(
        &mut self,
        project: &Project,
        focus: ClusterEndpoint,
    ) -> Result<(NodeId, OutPort)> {
        let src = resolve_output_endpoint(&project.graph, focus)?;
        self.cord_source = Some(src);
        Ok(src)
    }

    /// `Y`: Extract an independent `SubgraphPreset` blueprint from `focus` (`Node` or `FoldedGroup`).
    pub fn yank_blueprint(
        &mut self,
        project: &Project,
        focus: ClusterEndpoint,
    ) -> Result<&SubgraphPreset> {
        let preset = extract_subgraph_from_endpoint(&project.graph, focus)?;
        self.blueprint = Some(preset);
        Ok(self.blueprint.as_ref().expect("just stored"))
    }
}

/// Resolve the primary `(NodeId, OutPort)` output for a node or folded group card.
pub fn resolve_output_endpoint(
    graph: &ProjectGraph,
    endpoint: ClusterEndpoint,
) -> Result<(NodeId, OutPort)> {
    match endpoint {
        ClusterEndpoint::Node(nid) => {
            let node = graph
                .node(nid)
                .with_context(|| format!("Node {nid} does not exist"))?;
            if out_port_signal(&node.body, OutPort::Out).is_some() {
                Ok((nid, OutPort::Out))
            } else {
                bail!(
                    "{} '{}' has no output port",
                    node.body.kind_label(),
                    node.name
                )
            }
        }
        ClusterEndpoint::FoldedGroup(gid) => {
            let group = graph
                .group(gid)
                .with_context(|| format!("Group {gid} does not exist"))?;
            // Prefer the sink/exit member inside the group (a member with no internal audio consumer).
            let exit = group
                .members
                .iter()
                .copied()
                .find(|&nid| {
                    let has_out = graph
                        .node(nid)
                        .and_then(|n| out_port_signal(&n.body, OutPort::Out))
                        .is_some();
                    let feeds_internal = graph.wires().values().any(|w| {
                        w.from.0 == nid
                            && group.members.contains(&w.to.0)
                            && w.to.1 == InPort::AudioIn
                    });
                    has_out && !feeds_internal
                })
                .or_else(|| ClusterSolver::primary_group_member(graph, gid))
                .context("Folded group has no output-capable member")?;
            Ok((exit, OutPort::Out))
        }
    }
}

/// Build smart wire connection [`Action`]s for plugging `(src_node, src_port)` onto `target`
/// (`p` Share Cord). Supports multi-port group fan-in when plugging `Events` into a `Poly`/`Kit` group.
pub fn plan_cord_plug(
    project: &Project,
    src: (NodeId, OutPort),
    target: ClusterEndpoint,
    preferred_param: Option<(NodeId, ParamId)>,
) -> Result<Vec<Action>> {
    let graph = &project.graph;
    let src_node = graph
        .node(src.0)
        .with_context(|| format!("Cord source node {} no longer exists", src.0))?;

    match target {
        ClusterEndpoint::Node(dst_id) => {
            let dst_node = graph
                .node(dst_id)
                .with_context(|| format!("Target node {dst_id} does not exist"))?;
            let (actual_from, in_port, payload) = infer_best_connection(
                &src_node.body,
                src,
                &dst_node.body,
                dst_id,
                preferred_param,
            )?;
            let mut actions = vec![Action::ConnectWire {
                from: actual_from,
                to: (dst_id, in_port),
                payload,
            }];
            // When plugging Events onto a Sampler or Resonator, also wire TrigIn if PitchCv was primary.
            if out_port_signal(&src_node.body, actual_from.1) == Some(SignalKind::Events)
                && in_port == InPort::PitchCv
                && can_connect(
                    &src_node.body,
                    actual_from.1,
                    &dst_node.body,
                    InPort::TrigIn,
                )
                && !graph
                    .wires()
                    .values()
                    .any(|w| w.from == actual_from && w.to == (dst_id, InPort::TrigIn))
            {
                actions.push(Action::ConnectWire {
                    from: actual_from,
                    to: (dst_id, InPort::TrigIn),
                    payload: WirePayload::signal_default(),
                });
            }
            Ok(actions)
        }
        ClusterEndpoint::FoldedGroup(gid) => plan_group_cord_plug(graph, &src_node.body, src, gid),
    }
}

fn plan_group_cord_plug(
    graph: &ProjectGraph,
    src_body: &NodeBody,
    src: (NodeId, OutPort),
    gid: GroupId,
) -> Result<Vec<Action>> {
    let group = graph
        .group(gid)
        .with_context(|| format!("Group {gid} does not exist"))?;
    let sig = out_port_signal(src_body, src.1).context("Source has no output signal")?;
    let mut actions = Vec::new();

    match sig {
        SignalKind::Events => {
            let entry = group
                .members
                .iter()
                .copied()
                .find(|&nid| {
                    graph
                        .node(nid)
                        .is_some_and(|n| matches!(n.body, NodeBody::Split(_)))
                })
                .or_else(|| {
                    ClusterSolver::primary_group_member(graph, gid).filter(|&nid| {
                        graph
                            .node(nid)
                            .is_some_and(|n| can_connect(src_body, src.1, &n.body, InPort::Events))
                    })
                })
                .or_else(|| {
                    group.members.iter().copied().find(|&nid| {
                        graph
                            .node(nid)
                            .is_some_and(|n| can_connect(src_body, src.1, &n.body, InPort::Events))
                    })
                });
            if let Some(nid) = entry {
                if !graph
                    .wires()
                    .values()
                    .any(|w| w.from == src && w.to == (nid, InPort::Events))
                {
                    actions.push(Action::ConnectWire {
                        from: src,
                        to: (nid, InPort::Events),
                        payload: WirePayload::events_default(),
                    });
                }
            }
        }
        SignalKind::Control => {
            if let Some(&(_, _, nid, pid)) = group.macro_pins.first() {
                actions.push(Action::ConnectWire {
                    from: src,
                    to: (nid, InPort::Param(pid)),
                    payload: WirePayload::signal_default(),
                });
            } else if let Some(primary) = ClusterSolver::primary_group_member(graph, gid) {
                if let Some(node) = graph.node(primary) {
                    if let Some(spec) = node.body.param_specs().iter().find(|s| s.is_modulatable())
                    {
                        actions.push(Action::ConnectWire {
                            from: src,
                            to: (primary, InPort::Param(spec.id)),
                            payload: WirePayload::signal_default(),
                        });
                    }
                }
            }
        }
        SignalKind::Audio => {
            if let Some(entry) = group.members.iter().copied().find(|&nid| {
                graph
                    .node(nid)
                    .is_some_and(|n| can_connect(src_body, src.1, &n.body, InPort::AudioIn))
            }) {
                actions.push(Action::ConnectWire {
                    from: src,
                    to: (entry, InPort::AudioIn),
                    payload: WirePayload::signal_default(),
                });
            }
        }
        SignalKind::Score => {}
    }

    if actions.is_empty() {
        bail!("No compatible input port inside group '{}'", group.name);
    }
    Ok(actions)
}

/// Infer the most natural `(from_endpoint, InPort, WirePayload)` between two nodes.
pub fn infer_best_connection(
    src_body: &NodeBody,
    src: (NodeId, OutPort),
    dst_body: &NodeBody,
    dst_id: NodeId,
    preferred_param: Option<(NodeId, ParamId)>,
) -> Result<((NodeId, OutPort), InPort, WirePayload)> {
    // Section -> Generator activation (`Section.Activate -> Generator.ScoreActivate`).
    if matches!(src_body, NodeBody::Section(_))
        && can_connect(src_body, OutPort::Activate, dst_body, InPort::ScoreActivate)
    {
        return Ok((
            (src.0, OutPort::Activate),
            InPort::ScoreActivate,
            WirePayload::Activate,
        ));
    }
    // Section -> Section roadmap (`Section.Out -> Section.ScoreIn`).
    if can_connect(src_body, OutPort::Out, dst_body, InPort::ScoreIn) {
        return Ok((
            (src.0, OutPort::Out),
            InPort::ScoreIn,
            WirePayload::Score(ScoreEdge::next()),
        ));
    }

    let sig = out_port_signal(src_body, src.1).context("Source node has no output signal")?;
    let candidates: &[InPort] = match sig {
        SignalKind::Events => &[
            InPort::Events,
            InPort::MainIn,
            InPort::PitchCv,
            InPort::TrigIn,
            InPort::SidechainTrig,
            InPort::SideIn,
            InPort::Choke,
        ],
        SignalKind::Audio => &[InPort::AudioIn, InPort::FmIn],
        SignalKind::Control => &[
            InPort::HarmonyIn,
            InPort::Cv,
            InPort::SideIn,
            InPort::PwCv,
            InPort::PitchCv,
            InPort::TrigIn,
        ],
        SignalKind::Score => &[],
    };

    if sig == SignalKind::Control {
        if let Some((pnid, pid)) = preferred_param {
            if pnid == dst_id && can_connect(src_body, src.1, dst_body, InPort::Param(pid)) {
                return Ok((
                    src,
                    InPort::Param(pid),
                    WirePayload::Signal {
                        mode: cadence_core::graph::CombineMode::Add,
                        amount: 0.5,
                        range: None,
                        curve: cadence_core::graph::WireCurve::Linear,
                    },
                ));
            }
        }
    }

    for &cand in candidates {
        if can_connect(src_body, src.1, dst_body, cand) {
            let payload = if cand == InPort::Events || matches!(src_body, NodeBody::Split(_)) {
                WirePayload::events_default()
            } else {
                WirePayload::signal_default()
            };
            return Ok((src, cand, payload));
        }
    }

    if sig == SignalKind::Control {
        if let Some(spec) = dst_body.param_specs().iter().find(|s| s.is_modulatable()) {
            return Ok((
                src,
                InPort::Param(spec.id),
                WirePayload::Signal {
                    mode: cadence_core::graph::CombineMode::Add,
                    amount: 0.5,
                    range: None,
                    curve: cadence_core::graph::WireCurve::Linear,
                },
            ));
        }
    }

    bail!(
        "Cannot connect {} to {}",
        src_body.kind_label(),
        dst_body.kind_label()
    )
}

/// Extract a [`SubgraphPreset`] with inferred `entry_port` and `exit_port` from a node/group/selection.
pub fn extract_subgraph_from_ref(
    graph: &ProjectGraph,
    source: &SubgraphRef,
) -> Result<SubgraphPreset> {
    let (name, selection): (String, BTreeSet<NodeId>) = match source {
        SubgraphRef::Node { node } => {
            let n = graph
                .node(*node)
                .with_context(|| format!("Node {node} does not exist"))?;
            (format!("{} Copy", n.name), BTreeSet::from([*node]))
        }
        SubgraphRef::Group { group } => {
            let g = graph
                .group(*group)
                .with_context(|| format!("Group {group} does not exist"))?;
            (format!("{} Copy", g.name), g.members.clone())
        }
        SubgraphRef::Selection { nodes } => ("Subgraph Copy".into(), nodes.clone()),
    };

    let mut preset = SubgraphPreset::extract(graph, name, None, &selection)?;
    // Infer natural entry and exit ports on the extracted sub-graph.
    preset.entry_port = preset.graph.nodes().iter().find_map(|(&nid, n)| {
        for cand in [
            InPort::AudioIn,
            InPort::Events,
            InPort::MainIn,
            InPort::PitchCv,
            InPort::TrigIn,
            InPort::ScoreIn,
        ] {
            if accepts_in_port(&n.body, cand) {
                return Some((nid, cand));
            }
        }
        None
    });
    preset.exit_port =
        preset.graph.nodes().iter().rev().find_map(|(&nid, n)| {
            out_port_signal(&n.body, OutPort::Out).map(|_| (nid, OutPort::Out))
        });
    preset.validate()?;
    Ok(preset)
}

pub fn extract_subgraph_from_endpoint(
    graph: &ProjectGraph,
    endpoint: ClusterEndpoint,
) -> Result<SubgraphPreset> {
    match endpoint {
        ClusterEndpoint::Node(node) => {
            extract_subgraph_from_ref(graph, &SubgraphRef::Node { node })
        }
        ClusterEndpoint::FoldedGroup(group) => {
            extract_subgraph_from_ref(graph, &SubgraphRef::Group { group })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::rack::{EnvModule, FilterModule, SamplerModule, VcoModule};

    #[test]
    fn audio_connection_inference_accepts_audio_and_fm_only_and_rejects_cv_pitch() {
        let mut proj = Project::new("Audio Inference");
        let vco_a = proj
            .graph
            .insert_node("VCO A", NodeBody::Vco(VcoModule::default()))
            .unwrap();
        let vco_b = proj
            .graph
            .insert_node("VCO B", NodeBody::Vco(VcoModule::default()))
            .unwrap();
        let flt = proj
            .graph
            .insert_node("Filter", NodeBody::Filter(FilterModule::default()))
            .unwrap();
        let smp = proj
            .graph
            .insert_node("Sampler", NodeBody::Sampler(SamplerModule::default()))
            .unwrap();
        let env = proj
            .graph
            .insert_node("Env", NodeBody::Env(EnvModule::default()))
            .unwrap();

        // Audio -> Filter resolves strictly to `AudioIn`.
        let (_, flt_port, _) = infer_best_connection(
            &proj.graph.node(vco_a).unwrap().body,
            (vco_a, OutPort::Out),
            &proj.graph.node(flt).unwrap().body,
            flt,
            None,
        )
        .expect("VCO -> Filter AudioIn");
        assert_eq!(flt_port, InPort::AudioIn);

        // Audio -> VCO resolves strictly to `FmIn` (never `PitchCv`).
        let (_, fm_port, _) = infer_best_connection(
            &proj.graph.node(vco_a).unwrap().body,
            (vco_a, OutPort::Out),
            &proj.graph.node(vco_b).unwrap().body,
            vco_b,
            None,
        )
        .expect("VCO -> VCO FmIn");
        assert_eq!(fm_port, InPort::FmIn);

        // Audio -> Sampler (`PitchCv` only, no `AudioIn`/`FmIn`) is rejected at the SPOT & via cord-plug!
        assert!(
            infer_best_connection(
                &proj.graph.node(vco_a).unwrap().body,
                (vco_a, OutPort::Out),
                &proj.graph.node(smp).unwrap().body,
                smp,
                None,
            )
            .is_err(),
            "Audio source must not infer PitchCv destination on Sampler"
        );
        assert!(
            plan_cord_plug(
                &proj,
                (vco_a, OutPort::Out),
                ClusterEndpoint::Node(smp),
                None
            )
            .is_err(),
            "y/p cord-plug must reject Audio -> PitchCv mismatch"
        );
        assert!(
            plan_cord_plug(
                &proj,
                (vco_a, OutPort::Out),
                ClusterEndpoint::Node(env),
                None
            )
            .is_err(),
            "y/p cord-plug must reject Audio -> Env mismatch"
        );
    }
}
