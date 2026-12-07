//! Validated node, smart-wire, and transparent group mutations with atomic reference pruning.

use super::validate::{validate_wire_endpoints, validate_wire_param_target, wire_dedup_key};
use super::{Project, ProjectGraph, MAX_GROUPS, MAX_NODES, MAX_WIRES};
use crate::graph::groups::{Group, GroupScope, MAX_MACRO_PINS};
use crate::graph::ids::{GroupId, NodeId, ParamId, ParamTarget, SafeTag, SafeTagAllocator, WireId};
use crate::graph::nodes::{
    is_bus_insert_body, validate_printable_name, BusRole, Node, NodeBody, SectionDelta, TransformOp,
};
use crate::graph::ports::{InPort, OutPort};
use crate::graph::wires::{ActivationSpec, SmartWire, WirePayload};
use crate::mixer::MAX_INSERTS;
use anyhow::{bail, ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn node_allowed_in_scope(body: &NodeBody, scope: &GroupScope) -> bool {
    match scope {
        GroupScope::Visual => match body {
            NodeBody::Section(_) => false,
            NodeBody::Bus(b) => b.role != BusRole::Master,
            NodeBody::Notes(_)
            | NodeBody::Euclidean(_)
            | NodeBody::Curve(_)
            | NodeBody::Macro(_)
            | NodeBody::Transform(_)
            | NodeBody::Variation(_)
            | NodeBody::Split(_)
            | NodeBody::Vco(_)
            | NodeBody::Sampler(_)
            | NodeBody::Noise(_)
            | NodeBody::AudioIn(_)
            | NodeBody::Env(_)
            | NodeBody::Lfo(_)
            | NodeBody::Filter(_)
            | NodeBody::Drive(_)
            | NodeBody::LoFi(_)
            | NodeBody::Resonator(_)
            | NodeBody::Vca(_)
            | NodeBody::Eq(_)
            | NodeBody::Compressor(_)
            | NodeBody::Limiter(_)
            | NodeBody::Chorus(_)
            | NodeBody::Delay(_)
            | NodeBody::Reverb(_) => true,
        },
        GroupScope::Poly { .. } => match body {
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
            | NodeBody::Eq(_)
            | NodeBody::Compressor(_)
            | NodeBody::Limiter(_)
            | NodeBody::Chorus(_)
            | NodeBody::Delay(_)
            | NodeBody::Reverb(_) => true,
            NodeBody::Section(_)
            | NodeBody::Notes(_)
            | NodeBody::Euclidean(_)
            | NodeBody::Curve(_)
            | NodeBody::Macro(_)
            | NodeBody::Transform(_)
            | NodeBody::Variation(_)
            | NodeBody::Split(_)
            | NodeBody::AudioIn(_)
            | NodeBody::Bus(_) => false,
        },
    }
}

pub(super) fn expand_dependent_wires(
    wires: &BTreeMap<WireId, SmartWire>,
    mut dead: BTreeSet<WireId>,
) -> BTreeSet<WireId> {
    loop {
        let more: Vec<WireId> = wires
            .iter()
            .filter_map(|(&wid, w)| match w.to.1 {
                InPort::WireParam { wire: target, .. }
                    if !dead.contains(&wid) && dead.contains(&target) =>
                {
                    Some(wid)
                }
                _ => None,
            })
            .collect();
        if more.is_empty() {
            return dead;
        }
        dead.extend(more);
    }
}

fn remap_or_degrade_transform_targets(
    op: &mut TransformOp,
    map_target: &impl Fn(ParamTarget) -> Option<ParamTarget>,
) {
    match op {
        TransformOp::Lock { target } => match map_target(*target) {
            Some(next) => *target = next,
            None => *op = TransformOp::Velocity { scale: 1.0 },
        },
        TransformOp::Every { op: inner, .. } => {
            remap_or_degrade_transform_targets(inner, map_target)
        }
        _ => {}
    }
}

/// Authoritative visitor remapping or pruning `NodeId` and `ParamTarget` references across
/// `SectionDelta`s, `NoteSpan.locks`, and `TransformOp::Lock` operators.
pub(super) fn remap_or_retain_node_refs(
    nodes: &mut BTreeMap<NodeId, Node>,
    map_node: impl Fn(NodeId) -> Option<NodeId>,
    map_target: impl Fn(ParamTarget) -> Option<ParamTarget>,
) {
    for node in nodes.values_mut() {
        match &mut node.body {
            NodeBody::Section(sec) => {
                sec.deltas = std::mem::take(&mut sec.deltas)
                    .into_iter()
                    .filter_map(|d| match d {
                        SectionDelta::Pin { target, norm } => {
                            Some(SectionDelta::pin(map_target(target)?, norm))
                        }
                        SectionDelta::MuteOverride { node: n, muted } => {
                            Some(SectionDelta::mute_override(map_node(n)?, muted))
                        }
                    })
                    .collect();
            }
            NodeBody::Notes(notes) => {
                for span in &mut notes.events {
                    span.locks = std::mem::take(&mut span.locks)
                        .into_iter()
                        .filter_map(|(t, v)| Some((map_target(t)?, v)))
                        .collect();
                }
            }
            NodeBody::Variation(var) => {
                for span in &mut var.additions {
                    span.locks = std::mem::take(&mut span.locks)
                        .into_iter()
                        .filter_map(|(t, v)| Some((map_target(t)?, v)))
                        .collect();
                }
            }
            NodeBody::Transform(op) => remap_or_degrade_transform_targets(op, &map_target),
            NodeBody::Bus(bus) => {
                bus.inserts = std::mem::take(&mut bus.inserts)
                    .into_iter()
                    .filter_map(&map_node)
                    .collect();
            }
            _ => {}
        }
    }
}

pub(super) fn retain_refs(
    nodes: &mut BTreeMap<NodeId, Node>,
    keep_node: impl Fn(NodeId) -> bool,
    keep_wire: impl Fn(WireId) -> bool,
) {
    remap_or_retain_node_refs(
        nodes,
        |n| keep_node(n).then_some(n),
        |t| match t {
            ParamTarget::Node { node, .. } => keep_node(node).then_some(t),
            ParamTarget::Wire { wire, .. } => keep_wire(wire).then_some(t),
        },
    );
}

pub(super) fn prune_invalid_wires(
    nodes: &mut BTreeMap<NodeId, Node>,
    wires: &mut BTreeMap<WireId, SmartWire>,
) {
    loop {
        let invalid: BTreeSet<WireId> = wires
            .iter()
            .filter_map(|(&wid, w)| {
                let (Some(src), Some(dst)) = (nodes.get(&w.from.0), nodes.get(&w.to.0)) else {
                    return Some(wid);
                };
                validate_wire_endpoints(&src.body, w.from, &dst.body, w.to, &w.payload)
                    .is_err()
                    .then_some(wid)
            })
            .collect();
        if invalid.is_empty() {
            break;
        }
        let dead = expand_dependent_wires(wires, invalid);
        for &wid in &dead {
            wires.remove(&wid);
        }
        retain_refs(nodes, |_| true, |w| !dead.contains(&w));
    }
}

impl ProjectGraph {
    /// Remap or prune [`ParamTarget`] references across all sections, note locks, and `Lock`
    /// transforms (`None` removes pins/note-locks and degrades `TransformOp::Lock` to unity pass-through).
    pub fn remap_or_retain_targets(
        &mut self,
        map_target: impl Fn(ParamTarget) -> Option<ParamTarget>,
    ) {
        remap_or_retain_node_refs(&mut self.nodes, Some, map_target);
        prune_invalid_wires(&mut self.nodes, &mut self.wires);
    }
    /// Insert a validated node with a fresh monotonic [`NodeId`].
    pub fn insert_node(&mut self, name: impl Into<String>, body: NodeBody) -> Result<NodeId> {
        ensure!(
            self.nodes.len() < MAX_NODES,
            "Graph node limit ({MAX_NODES}) reached"
        );
        let name = name.into();
        validate_printable_name(&name, 64, "Node")?;
        ensure!(
            !(matches!(&body, NodeBody::Bus(b) if b.role == BusRole::Master)
                && self.master_bus_id().is_some()),
            "ProjectGraph already contains the singular Master bus"
        );
        body.validate()?;
        let id = self.alloc_node_id();
        self.nodes.insert(id, Node::new(id, name, body));
        Ok(id)
    }

    /// Statically validate and connect a [`SmartWire`] with a fresh monotonic [`WireId`].
    pub fn connect_wire(
        &mut self,
        from: (NodeId, OutPort),
        to: (NodeId, InPort),
        payload: WirePayload,
    ) -> Result<WireId> {
        self.connect_wire_inner(from, to, payload, false)
    }

    pub(super) fn connect_wire_inner(
        &mut self,
        from: (NodeId, OutPort),
        to: (NodeId, InPort),
        payload: WirePayload,
        muted: bool,
    ) -> Result<WireId> {
        ensure!(
            self.wires.len() < MAX_WIRES,
            "Graph wire limit ({MAX_WIRES}) reached"
        );
        let from_node = self
            .nodes
            .get(&from.0)
            .with_context(|| format!("Source node {} does not exist", from.0))?;
        let to_node = self
            .nodes
            .get(&to.0)
            .with_context(|| format!("Destination node {} does not exist", to.0))?;
        validate_wire_endpoints(&from_node.body, from, &to_node.body, to, &payload)?;
        validate_wire_param_target(&self.wires, None, to)?;
        if let Some(key) = wire_dedup_key(from, to, &payload) {
            ensure!(
                !self
                    .wires
                    .values()
                    .any(|w| wire_dedup_key(w.from, w.to, &w.payload) == Some(key)),
                "Duplicate wire between {from:?} and {to:?}"
            );
        }

        let id = self.alloc_wire_id();
        self.wires.insert(
            id,
            SmartWire {
                id,
                from,
                to,
                payload,
                muted,
                pre_fader: false,
            },
        );
        if let Err(err) = self.check_acyclic_domains() {
            self.wires.remove(&id);
            return Err(err);
        }
        Ok(id)
    }

    /// Find an existing `Section.Activate -> target.ScoreActivate` wire matching `pass`.
    pub fn find_activation_wire(
        &self,
        section: NodeId,
        target: NodeId,
        pass: Option<u8>,
    ) -> Option<WireId> {
        self.wires.iter().find_map(|(&wid, w)| match w.payload {
            WirePayload::Activate(spec)
                if w.from == (section, OutPort::Activate)
                    && w.to == (target, InPort::ScoreActivate)
                    && spec.pass == pass =>
            {
                Some(wid)
            }
            _ => None,
        })
    }

    /// Insert or update the `Section.Activate -> target.ScoreActivate` wire for `spec.pass`.
    pub fn upsert_activation_wire(
        &mut self,
        section: NodeId,
        target: NodeId,
        spec: ActivationSpec,
    ) -> Result<WireId> {
        spec.validate()?;
        if let Some(wid) = self.find_activation_wire(section, target, spec.pass) {
            if let Some(w) = self.wires.get_mut(&wid) {
                w.payload = WirePayload::Activate(spec);
                w.muted = false;
            }
            return Ok(wid);
        }
        self.connect_wire(
            (section, OutPort::Activate),
            (target, InPort::ScoreActivate),
            WirePayload::Activate(spec),
        )
    }

    /// Disconnect the `Section.Activate -> target.ScoreActivate` wire matching `pass`, if present.
    pub fn remove_activation_wire(
        &mut self,
        section: NodeId,
        target: NodeId,
        pass: Option<u8>,
    ) -> Option<SmartWire> {
        let wid = self.find_activation_wire(section, target, pass)?;
        self.disconnect_wire(wid)
    }

    /// Return the [`NodeId`] of the `Bus` owning `fx_id` in its `BusSpec::inserts` chain, if any.
    pub fn bus_owner_of_insert(&self, fx_id: NodeId) -> Option<NodeId> {
        self.nodes.iter().find_map(|(&bid, n)| match &n.body {
            NodeBody::Bus(b) if b.inserts.contains(&fx_id) => Some(bid),
            _ => None,
        })
    }

    /// Attach studio effect node `fx_id` into `bus_id`'s ordered owned insert chain (detaching it
    /// from any previous owning bus if moved, or reordering within `bus_id`).
    pub fn attach_bus_insert(
        &mut self,
        bus_id: NodeId,
        fx_id: NodeId,
        index: Option<usize>,
    ) -> Result<()> {
        ensure!(
            matches!(
                self.nodes.get(&bus_id).map(|n| &n.body),
                Some(NodeBody::Bus(_))
            ),
            "Node {bus_id} is not a Bus"
        );
        let fx_node = self
            .nodes
            .get(&fx_id)
            .with_context(|| format!("Insert node {fx_id} does not exist"))?;
        ensure!(
            is_bus_insert_body(&fx_node.body),
            "Node '{}' ({}) cannot be attached as a Bus insert",
            fx_node.name,
            fx_node.body.kind_label()
        );
        if let Some(prev_bus) = self.bus_owner_of_insert(fx_id) {
            if prev_bus != bus_id {
                self.detach_bus_insert(prev_bus, fx_id);
            }
        }
        let Some(NodeBody::Bus(bus)) = self.nodes.get_mut(&bus_id).map(|n| &mut n.body) else {
            bail!("Bus {bus_id} missing");
        };
        bus.inserts.retain(|&id| id != fx_id);
        ensure!(
            bus.inserts.len() < MAX_INSERTS,
            "Bus insert chain limit ({MAX_INSERTS}) reached"
        );
        let pos = index.map_or(bus.inserts.len(), |i| i.min(bus.inserts.len()));
        bus.inserts.insert(pos, fx_id);
        Ok(())
    }

    /// Detach studio effect node `fx_id` from `bus_id`'s owned insert chain (leaving the node intact).
    pub fn detach_bus_insert(&mut self, bus_id: NodeId, fx_id: NodeId) -> bool {
        let Some(NodeBody::Bus(bus)) = self.nodes.get_mut(&bus_id).map(|n| &mut n.body) else {
            return false;
        };
        let before = bus.inserts.len();
        bus.inserts.retain(|&id| id != fx_id);
        bus.inserts.len() != before
    }

    /// Set the `pre_fader` send tap flag on `wire_id`.
    pub fn set_wire_pre_fader(&mut self, wire_id: WireId, pre_fader: bool) -> Result<()> {
        let w = self
            .wires
            .get_mut(&wire_id)
            .with_context(|| format!("Wire {wire_id} does not exist"))?;
        w.pre_fader = pre_fader;
        Ok(())
    }

    /// Disconnect `wire_id`, cascade-removing any `InPort::WireParam` wires targeting it,
    /// and prune any parameter pins or note locks referencing removed wires.
    pub fn disconnect_wire(&mut self, wire_id: WireId) -> Option<SmartWire> {
        let removed = self.wires.get(&wire_id).copied()?;
        let dead_wires = expand_dependent_wires(&self.wires, BTreeSet::from([wire_id]));
        for &wid in &dead_wires {
            self.wires.remove(&wid);
        }
        retain_refs(&mut self.nodes, |_| true, |w| !dead_wires.contains(&w));
        prune_invalid_wires(&mut self.nodes, &mut self.wires);
        Some(removed)
    }

    /// Remove `node_id` (forbidding `Master` bus deletion) and atomically prune all
    /// incident and dependent `WireParam` wires, group memberships, macro pins,
    /// section `base_section` / `SectionDelta` references, and `NoteSpan.locks`.
    pub fn remove_node(&mut self, node_id: NodeId) -> Result<Node> {
        let Some(target) = self.nodes.get(&node_id) else {
            bail!("Node {node_id} does not exist");
        };
        ensure!(
            !matches!(&target.body, NodeBody::Bus(b) if b.role == BusRole::Master),
            "Cannot delete the singular Master bus"
        );
        let inherited_base = match &target.body {
            NodeBody::Section(s) => s.base_section,
            _ => None,
        };
        let removed = self.nodes.remove(&node_id).expect("verified present");

        let incident: BTreeSet<WireId> = self
            .wires
            .iter()
            .filter_map(|(&wid, w)| (w.from.0 == node_id || w.to.0 == node_id).then_some(wid))
            .collect();
        let dead_wires = expand_dependent_wires(&self.wires, incident);
        for &wid in &dead_wires {
            self.wires.remove(&wid);
        }

        for group in self.groups.values_mut() {
            group.members.remove(&node_id);
            group.macro_pins.retain(|&(_, _, nid, _)| nid != node_id);
        }

        for node in self.nodes.values_mut() {
            if let NodeBody::Section(sec) = &mut node.body {
                if sec.base_section == Some(node_id) {
                    sec.base_section = inherited_base;
                }
            }
        }
        retain_refs(
            &mut self.nodes,
            |n| n != node_id,
            |w| !dead_wires.contains(&w),
        );
        prune_invalid_wires(&mut self.nodes, &mut self.wires);
        Ok(removed)
    }

    /// Create a transparent [`Group`] over `members`.
    pub fn create_group(
        &mut self,
        name: impl Into<String>,
        scope: GroupScope,
        members: BTreeSet<NodeId>,
    ) -> Result<GroupId> {
        ensure!(
            self.groups.len() < MAX_GROUPS,
            "Graph group limit ({MAX_GROUPS}) reached"
        );
        let name = name.into();
        validate_printable_name(&name, 64, "Group")?;
        scope.validate()?;
        scope.validate_members(&members)?;
        for &nid in &members {
            let node = self
                .nodes
                .get(&nid)
                .with_context(|| format!("Group member {nid} does not exist"))?;
            ensure!(
                node_allowed_in_scope(&node.body, &scope),
                "{} node is not permitted inside this group scope",
                node.body.kind_label()
            );
        }

        let gid = self.alloc_group_id();
        for &nid in &members {
            if let Some(prev_gid) = self.nodes[&nid].group {
                if let Some(prev) = self.groups.get_mut(&prev_gid) {
                    prev.members.remove(&nid);
                    prev.macro_pins.retain(|&(_, _, p, _)| p != nid);
                }
            }
            if let Some(node) = self.nodes.get_mut(&nid) {
                node.group = Some(gid);
            }
        }
        self.groups
            .insert(gid, Group::new(gid, name, scope, members));
        Ok(gid)
    }

    /// Dissolve a [`Group`] container without deleting any of its member nodes or wires.
    pub fn unwrap_group(&mut self, group_id: GroupId) -> Option<Group> {
        let group = self.groups.remove(&group_id)?;
        for &nid in &group.members {
            if let Some(node) = self.nodes.get_mut(&nid) {
                if node.group == Some(group_id) {
                    node.group = None;
                }
            }
        }
        Some(group)
    }

    /// Pin a member parameter onto a group's curated macro ring using [`SafeTagAllocator`].
    pub fn pin_group_macro(
        &mut self,
        group_id: GroupId,
        preferred_tag: Option<SafeTag>,
        label: impl Into<String>,
        node_id: NodeId,
        param_id: ParamId,
    ) -> Result<SafeTag> {
        let label = label.into();
        validate_printable_name(&label, 32, "Group macro pin")?;
        let spec = self
            .nodes
            .get(&node_id)
            .and_then(|n| n.body.param_spec(param_id))
            .context("Pinned node parameter does not exist")?;
        let group = self
            .groups
            .get_mut(&group_id)
            .with_context(|| format!("Group {group_id} does not exist"))?;
        ensure!(
            group.members.contains(&node_id),
            "Pinned node {node_id} must be a member of group {group_id}"
        );
        ensure!(
            group.macro_pins.len() < MAX_MACRO_PINS,
            "Group macro pin limit ({MAX_MACRO_PINS}) reached"
        );
        let mut alloc = SafeTagAllocator::new();
        for &(t, _, _, _) in &group.macro_pins {
            alloc.reserve(t);
        }
        let tag = alloc
            .allocate_preferred(preferred_tag.or(Some(spec.tag)), &label)
            .context("All 22 SafeTags are already used on this group")?;
        group.macro_pins.push((tag, label, node_id, param_id));
        Ok(tag)
    }

    /// Clear `solo` across every node in the graph, then mark each node in `keep`
    /// as `solo = true` and `muted = false`.
    pub fn solo_only_nodes(&mut self, keep: &BTreeSet<NodeId>) {
        for (&id, node) in &mut self.nodes {
            let selected = keep.contains(&id);
            node.solo = selected;
            if selected {
                node.muted = false;
            }
        }
    }

    /// Overlay normalized live performance overrides onto matching node and wire parameters.
    pub fn apply_live_values(&mut self, live_values: &BTreeMap<ParamTarget, f32>) {
        for (&target, &norm) in live_values {
            match target {
                ParamTarget::Node { node, param } => {
                    if let Some(n) = self.nodes.get_mut(&node) {
                        let _ = n.body.write_param_norm(param, norm);
                    }
                }
                ParamTarget::Wire { wire, param } => {
                    if let Some(w) = self.wires.get_mut(&wire) {
                        let _ = w.write_param_norm(param, norm);
                    }
                }
            }
        }
    }
}

impl Project {
    /// Return a cloned [`Project`] with normalized `live_values` applied to its graph.
    pub fn with_live_values(&self, live_values: &BTreeMap<ParamTarget, f32>) -> Self {
        let mut copy = self.clone();
        if !live_values.is_empty() {
            copy.graph.apply_live_values(live_values);
        }
        copy
    }
}
