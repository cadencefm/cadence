//! Full structural, bounded-capacity, port-coercion, and DAG cycle validation for [`ProjectGraph`].

use super::mutate::node_allowed_in_scope;
use super::{ProjectGraph, MAX_GROUPS, MAX_NODES, MAX_WIRES};
use crate::graph::groups::MAX_MACRO_PINS;
use crate::graph::ids::{NodeId, ParamTarget, SafeTagAllocator, WireId, MAX_SAFE_ID};
use crate::graph::nodes::{
    is_bus_insert_body, validate_printable_name, BusRole, Node, NodeBody, SectionDelta,
    SectionSpec, MAX_SECTION_INHERITANCE_DEPTH,
};
use crate::graph::ports::{can_connect, out_port_signal, InPort, OutPort, SignalKind};
use crate::graph::wires::{ActivationSpec, SmartWire, WirePayload};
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
    let sig = out_port_signal(from_body, from.1);
    match (from.1, to.1, payload) {
        (OutPort::Out, InPort::ScoreIn, WirePayload::Score(_))
        | (OutPort::Activate, InPort::ScoreActivate, WirePayload::Activate(_)) => Ok(()),
        (OutPort::Out, port, WirePayload::Events(_))
            if sig == Some(SignalKind::Events)
                && !matches!(port, InPort::ScoreIn | InPort::ScoreActivate) =>
        {
            Ok(())
        }
        (OutPort::Out, port, WirePayload::Signal { .. })
            if !matches!(from_body, NodeBody::Split(_))
                && !matches!(port, InPort::ScoreIn | InPort::ScoreActivate) =>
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

/// Authoritative deduplication key for non-`Score` wires.
/// `WirePayload::Score` permits multiple transitions between the same two sections (e.g. Volta 1 & 2).
/// Deduplication key for non-`Score` wires.
/// `WirePayload::Activate(spec)` permits one baseline wire (`pass: None`) plus at most one override
/// per pass (`pass: Some(p)`) between the same `(Section.Activate -> Node.ScoreActivate)` endpoints.
pub(super) type WireDedupKey = ((NodeId, OutPort), (NodeId, InPort), Option<u8>);

#[inline]
pub(super) fn wire_dedup_key(
    from: (NodeId, OutPort),
    to: (NodeId, InPort),
    payload: &WirePayload,
) -> Option<WireDedupKey> {
    match payload {
        WirePayload::Score(_) => None,
        WirePayload::Activate(ActivationSpec { pass, .. }) => Some((from, to, *pass)),
        WirePayload::Signal { .. } | WirePayload::Events(_) => Some((from, to, None)),
    }
}

pub(super) fn validate_wire_param_target(
    wires: &BTreeMap<WireId, SmartWire>,
    self_wid: Option<WireId>,
    to: (NodeId, InPort),
) -> Result<()> {
    let InPort::WireParam {
        wire: target_wid,
        param,
    } = to.1
    else {
        return Ok(());
    };
    ensure!(
        Some(target_wid) != self_wid,
        "Wire {target_wid} cannot target its own WireParam"
    );
    let target_wire = wires
        .get(&target_wid)
        .with_context(|| format!("Target wire {target_wid} for WireParam does not exist"))?;
    ensure!(
        target_wire.to.0 == to.0,
        "WireParam wire {target_wid} belongs to destination node {}, not {}",
        target_wire.to.0,
        to.0
    );
    let spec = target_wire
        .param_spec(param)
        .with_context(|| format!("Wire {target_wid} does not expose parameter {param}"))?;
    ensure!(
        spec.is_modulatable(),
        "Wire parameter '{}' on wire {target_wid} is Structural and cannot be modulated",
        spec.name
    );
    Ok(())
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
        let mut owned_bus_inserts = BTreeSet::new();
        for (&id, node) in &self.nodes {
            ensure!(id == node.id, "Node map key {id} mismatches node.id");
            ensure!(
                id.get() <= MAX_SAFE_ID,
                "NodeId {id} exceeds MAX_SAFE_ID ({MAX_SAFE_ID})"
            );
            validate_printable_name(&node.name, 64, "Node")?;
            node.body
                .validate()
                .with_context(|| format!("Node '{}' ({id})", node.name))?;
            if let NodeBody::Bus(b) = &node.body {
                if b.role == BusRole::Master {
                    master_count += 1;
                }
                for &ins_id in &b.inserts {
                    let ins_node = self.nodes.get(&ins_id).with_context(|| {
                        format!(
                            "Bus '{}' ({id}) references missing insert {ins_id}",
                            node.name
                        )
                    })?;
                    ensure!(
                        is_bus_insert_body(&ins_node.body),
                        "Bus '{}' ({id}) insert '{}' ({}) is not a studio effect",
                        node.name,
                        ins_node.name,
                        ins_node.body.kind_label()
                    );
                    ensure!(
                        owned_bus_inserts.insert(ins_id),
                        "Insert node {ins_id} is owned by more than one Bus (or duplicated in Bus {id})"
                    );
                }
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
                NodeBody::Variation(var) => {
                    for span in &var.additions {
                        for &(t, _) in &span.locks {
                            self.validate_param_target(t, true)?;
                        }
                    }
                }
                NodeBody::Transform(op) => self.validate_transform_targets(op)?,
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
            ensure!(
                wid.get() <= MAX_SAFE_ID,
                "WireId {wid} exceeds MAX_SAFE_ID ({MAX_SAFE_ID})"
            );
            let from_n = self
                .nodes
                .get(&wire.from.0)
                .with_context(|| format!("Wire {wid} source node missing"))?;
            let to_n = self
                .nodes
                .get(&wire.to.0)
                .with_context(|| format!("Wire {wid} target node missing"))?;
            validate_wire_endpoints(&from_n.body, wire.from, &to_n.body, wire.to, &wire.payload)?;
            validate_wire_param_target(&self.wires, Some(wid), wire.to)?;
            if let Some(key) = wire_dedup_key(wire.from, wire.to, &wire.payload) {
                ensure!(
                    seen_pairs.insert(key),
                    "Duplicate wire {wid} between {:?} and {:?}",
                    wire.from,
                    wire.to
                );
            }
        }

        for (&gid, group) in &self.groups {
            ensure!(
                gid == group.id
                    && gid.get() <= MAX_SAFE_ID
                    && group.macro_pins.len() <= MAX_MACRO_PINS,
                "Group {gid} bounds invalid"
            );
            validate_printable_name(&group.name, 64, "Group")?;
            group.scope.validate()?;
            group.scope.validate_members(&group.members)?;
            group.output.validate()?;
            for &nid in &group.members {
                ensure!(
                    self.nodes.get(&nid).and_then(|n| n.group) == Some(gid),
                    "Group {gid} member {nid} link mismatch"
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
                SectionDelta::MuteOverride { node, .. } => {
                    ensure!(self.nodes.contains_key(&node), "Section delta node missing");
                }
                SectionDelta::Pin { target, .. } => self.validate_param_target(target, false)?,
            }
        }
        Ok(())
    }

    fn validate_transform_targets(&self, op: &crate::graph::TransformOp) -> Result<()> {
        match op {
            crate::graph::TransformOp::Lock { target } => self.validate_param_target(*target, true),
            crate::graph::TransformOp::Every { op: inner, .. } => {
                self.validate_transform_targets(inner)
            }
            _ => Ok(()),
        }
    }

    /// True if `target` references an existing parameter on this graph (and is modulatable when
    /// `require_modulatable` is `true`).
    #[inline]
    pub fn is_valid_param_target(&self, target: ParamTarget, require_modulatable: bool) -> bool {
        self.validate_param_target(target, require_modulatable)
            .is_ok()
    }

    pub(crate) fn validate_param_target(
        &self,
        target: ParamTarget,
        require_modulatable: bool,
    ) -> Result<()> {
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
            |n| {
                matches!(
                    n.body,
                    NodeBody::Transform(_) | NodeBody::Variation(_) | NodeBody::Split(_)
                )
            },
            |w| matches!(w.to.1, InPort::MainIn | InPort::SideIn | InPort::Events),
            "Events Transform/Split",
        )?;
        check_dag(
            &self.nodes,
            &self.wires,
            |n| matches!(n.body, NodeBody::Macro(_)),
            |w| matches!(w.to.1, InPort::Param(_) | InPort::WireParam { .. }),
            "Macro Control",
        )?;
        for (&wid, wire) in &self.wires {
            let mut cursor = match wire.to.1 {
                InPort::WireParam { wire: target, .. } => Some(target),
                _ => None,
            };
            let mut visited = BTreeSet::from([wid]);
            while let Some(next_wid) = cursor {
                ensure!(
                    visited.insert(next_wid),
                    "Cycle detected in WireParam modulation involving wire {next_wid}"
                );
                cursor = match self.wires.get(&next_wid).map(|w| w.to.1) {
                    Some(InPort::WireParam { wire: target, .. }) => Some(target),
                    _ => None,
                };
            }
        }
        check_dag(
            &self.nodes,
            &self.wires,
            |n| matches!(n.body, NodeBody::Bus(_)),
            |w| w.to.1 == InPort::AudioIn,
            "Console Bus",
        )
    }
}
