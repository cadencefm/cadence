//! Full structural, bounded-capacity, port-coercion, and DAG cycle validation for [`ProjectGraph`].

use super::mutate::node_allowed_in_scope;
use super::{ProjectGraph, MAX_GROUPS, MAX_NODES, MAX_WIRES};
use crate::graph::groups::{GroupScope, MAX_GROUP_MEMBERS, MAX_MACRO_PINS};
use crate::graph::ids::{NodeId, ParamTarget, SafeTagAllocator, WireId};
use crate::graph::nodes::{
    validate_printable_name, BusRole, Node, NodeBody, SectionDelta, SectionSpec,
    MAX_SECTION_INHERITANCE_DEPTH,
};
use crate::graph::ports::{can_connect, out_port_signal, InPort, OutPort, SignalKind};
use crate::graph::wires::{SmartWire, WirePayload};
use anyhow::{bail, ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn validate_wire_endpoints(
    from_body: &NodeBody,
    from: (NodeId, OutPort),
    to_body: &NodeBody,
    to: (NodeId, InPort),
    payload: &WirePayload,
) -> Result<()> {
    ensure!(
        can_connect(from_body, from.1, to_body, to.1),
        "Incompatible connection ({}: {:?}) -> ({}: {:?})",
        from_body.kind_label(),
        from.1,
        to_body.kind_label(),
        to.1
    );

    if from.0 == to.0 {
        let sig = out_port_signal(from_body, from.1);
        let allowed_self = matches!(
            (sig, payload),
            (Some(SignalKind::Audio), WirePayload::Signal { .. })
                | (Some(SignalKind::Score), WirePayload::Score(_))
        ) && !matches!(from_body, NodeBody::Bus(_));
        ensure!(
            allowed_self,
            "Self-loop wire on node {} ({}) is not allowed",
            from.0,
            from_body.kind_label()
        );
    }

    payload.validate()?;
    match (from.1, to.1, payload) {
        (OutPort::Out, InPort::ScoreIn, WirePayload::Score(_))
        | (OutPort::Activate, InPort::ScoreActivate, WirePayload::Activate) => Ok(()),
        (OutPort::Out, port, WirePayload::Signal { .. })
            if !matches!(port, InPort::ScoreIn | InPort::ScoreActivate) =>
        {
            Ok(())
        }
        _ => bail!(
            "Wire payload {:?} does not match endpoints {:?} -> {:?}",
            payload,
            from.1,
            to.1
        ),
    }
}

fn check_dag(
    nodes: &BTreeMap<NodeId, Node>,
    wires: &BTreeMap<WireId, SmartWire>,
    inc_n: impl Fn(&Node) -> bool,
    inc_w: impl Fn(&SmartWire) -> bool,
    label: &str,
) -> Result<()> {
    let mut state: BTreeMap<NodeId, u8> = nodes
        .iter()
        .filter_map(|(&id, n)| inc_n(n).then_some((id, 0)))
        .collect();
    fn dfs(
        u: NodeId,
        wires: &BTreeMap<WireId, SmartWire>,
        state: &mut BTreeMap<NodeId, u8>,
        inc_w: &impl Fn(&SmartWire) -> bool,
        label: &str,
    ) -> Result<()> {
        state.insert(u, 1);
        for w in wires.values() {
            if w.from.0 == u && inc_w(w) && state.contains_key(&w.to.0) {
                match state[&w.to.0] {
                    1 => bail!("Cycle detected in {label} graph involving node {}", w.to.0),
                    0 => dfs(w.to.0, wires, state, inc_w, label)?,
                    _ => {}
                }
            }
        }
        state.insert(u, 2);
        Ok(())
    }
    let keys: Vec<NodeId> = state.keys().copied().collect();
    for k in keys {
        if state[&k] == 0 {
            dfs(k, wires, &mut state, &inc_w, label)?;
        }
    }
    Ok(())
}

impl ProjectGraph {
    pub fn validate(&self) -> Result<()> {
        self.validate_contents(true)
    }

    pub(crate) fn validate_contents(&self, require_master: bool) -> Result<()> {
        ensure!(
            self.nodes.len() <= MAX_NODES
                && self.wires.len() <= MAX_WIRES
                && self.groups.len() <= MAX_GROUPS,
            "Graph exceeds capacity bounds"
        );

        let mut master_count = 0usize;
        for (&id, node) in &self.nodes {
            ensure!(id == node.id, "Node map key {id} mismatches node.id");
            validate_printable_name(&node.name, 64, "Node")?;
            node.body
                .validate()
                .with_context(|| format!("Node '{}' ({id})", node.name))?;
            if matches!(&node.body, NodeBody::Bus(b) if b.role == BusRole::Master) {
                master_count += 1;
            }
            if let Some(gid) = node.group {
                let g = self
                    .groups
                    .get(&gid)
                    .with_context(|| format!("Node {id} references missing group {gid}"))?;
                ensure!(
                    g.members.contains(&id) && node_allowed_in_scope(&node.body, &g.scope),
                    "Invalid group membership on node {id}"
                );
            }
            match &node.body {
                NodeBody::Section(sec) => self.validate_section_links(id, sec)?,
                NodeBody::Notes(notes) => {
                    for span in &notes.events {
                        for &(t, _) in &span.locks {
                            self.validate_param_target(t, true)?;
                        }
                    }
                }
                _ => {}
            }
        }

        ensure!(
            master_count == usize::from(require_master),
            "Expected {} Master bus(es), found {master_count}",
            usize::from(require_master)
        );

        let mut seen_pairs = BTreeSet::new();
        for (&wid, wire) in &self.wires {
            ensure!(wid == wire.id, "Wire map key {wid} mismatches wire.id");
            let from_n = self
                .nodes
                .get(&wire.from.0)
                .with_context(|| format!("Wire {wid} source node missing"))?;
            let to_n = self
                .nodes
                .get(&wire.to.0)
                .with_context(|| format!("Wire {wid} target node missing"))?;
            validate_wire_endpoints(&from_n.body, wire.from, &to_n.body, wire.to, &wire.payload)?;
            if !matches!(wire.payload, WirePayload::Score(_)) {
                ensure!(
                    seen_pairs.insert((wire.from, wire.to)),
                    "Duplicate wire {wid} between {:?} and {:?}",
                    wire.from,
                    wire.to
                );
            }
        }

        for (&gid, group) in &self.groups {
            ensure!(
                gid == group.id
                    && group.members.len() <= MAX_GROUP_MEMBERS
                    && group.macro_pins.len() <= MAX_MACRO_PINS,
                "Group {gid} bounds invalid"
            );
            validate_printable_name(&group.name, 64, "Group")?;
            group.scope.validate()?;
            for &nid in &group.members {
                ensure!(
                    self.nodes.get(&nid).and_then(|n| n.group) == Some(gid),
                    "Group {gid} member {nid} link mismatch"
                );
            }
            if let GroupScope::Kit { zones } = &group.scope {
                ensure!(
                    zones.iter().all(|z| z.nodes.is_subset(&group.members)),
                    "Group {gid} kit zone references node outside group.members"
                );
            }
            let mut tags = SafeTagAllocator::new();
            for (tag, lbl, nid, pid) in &group.macro_pins {
                ensure!(
                    tags.reserve(*tag),
                    "Group {gid} has duplicate macro pin SafeTag"
                );
                validate_printable_name(lbl, 32, "Group macro pin")?;
                ensure!(
                    group.members.contains(nid) && self.nodes[nid].body.param_spec(*pid).is_some(),
                    "Group {gid} macro pin references invalid member parameter"
                );
            }
        }
        self.check_acyclic_domains()
    }

    fn validate_section_links(&self, section_id: NodeId, sec: &SectionSpec) -> Result<()> {
        let mut visited = BTreeSet::from([section_id]);
        let mut cursor = sec.base_section;
        let mut depth = 0usize;
        while let Some(bid) = cursor {
            depth += 1;
            ensure!(
                depth <= MAX_SECTION_INHERITANCE_DEPTH && visited.insert(bid),
                "Section {section_id} base_section cycle or depth > {MAX_SECTION_INHERITANCE_DEPTH}"
            );
            let Some(Node {
                body: NodeBody::Section(bs),
                ..
            }) = self.nodes.get(&bid)
            else {
                bail!("Section {section_id} base_section {bid} is not an existing Section");
            };
            cursor = bs.base_section;
        }
        for delta in &sec.deltas {
            match *delta {
                SectionDelta::Activate { node } | SectionDelta::Suppress { node } => {
                    ensure!(self.nodes.contains_key(&node), "Section delta node missing");
                }
                SectionDelta::Swap {
                    inherited,
                    replacement,
                } => {
                    ensure!(
                        self.nodes.contains_key(&inherited)
                            && self.nodes.contains_key(&replacement),
                        "Section Swap node missing"
                    );
                }
                SectionDelta::Pin { target, .. } => self.validate_param_target(target, false)?,
            }
        }
        Ok(())
    }

    fn validate_param_target(&self, target: ParamTarget, require_modulatable: bool) -> Result<()> {
        let spec = match target {
            ParamTarget::Node { node, param } => self
                .nodes
                .get(&node)
                .and_then(|n| n.body.param_spec(param))
                .context("Invalid node parameter target")?,
            ParamTarget::Wire { wire, param } => self
                .wires
                .get(&wire)
                .and_then(|w| w.param_spec(param))
                .context("Invalid wire parameter target")?,
        };
        ensure!(
            !require_modulatable || spec.is_modulatable(),
            "Parameter '{}' is Structural and cannot be locked per note",
            spec.name
        );
        Ok(())
    }

    pub(super) fn check_acyclic_domains(&self) -> Result<()> {
        check_dag(
            &self.nodes,
            &self.wires,
            |n| matches!(n.body, NodeBody::Transform(_)),
            |w| matches!(w.to.1, InPort::MainIn | InPort::SideIn),
            "Events Transform",
        )?;
        check_dag(
            &self.nodes,
            &self.wires,
            |n| matches!(n.body, NodeBody::Macro(_)),
            |w| matches!(w.to.1, InPort::Param(_)),
            "Macro Control",
        )?;
        check_dag(
            &self.nodes,
            &self.wires,
            |n| matches!(n.body, NodeBody::Bus(_)),
            |w| w.to.1 == InPort::AudioIn,
            "Console Bus",
        )
    }
}
