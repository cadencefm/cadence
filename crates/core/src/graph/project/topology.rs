//! Topological wire `splice_node` / `dissolve_node` healing, `Section` `Δ` inheritance
//! resolution, and multi-hop `Macro` / `Control` parameter evaluation.

use super::mutate::node_allowed_in_scope;
use super::{ProjectGraph, ProjectMeta, MAX_NODES, MAX_WIRES};
use crate::graph::groups::{GroupScope, MAX_MODULES_PER_ZONE};
use crate::graph::ids::{NodeId, ParamId, ParamTarget, WireId};
use crate::graph::nodes::{
    BusRole, MacroSpec, Node, NodeBody, ResolvedSection, SectionDelta, SectionSpec,
    MAX_SECTION_INHERITANCE_DEPTH,
};
use crate::graph::ports::{can_connect, out_port_signal, InPort, OutPort, SignalKind};
use crate::graph::wires::{
    resolve_effective_param, CombineMode, IncomingControlWire, ScoreEdge, SmartWire, WireCurve,
    WirePayload, WIRE_PARAM_AMOUNT, WIRE_PARAM_RANGE_MAX, WIRE_PARAM_RANGE_MIN,
};
use anyhow::{bail, ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

fn primary_through_in_port(body: &NodeBody) -> Option<InPort> {
    match body {
        NodeBody::Section(_) => Some(InPort::ScoreIn),
        NodeBody::Transform(_) => Some(InPort::MainIn),
        NodeBody::Macro(_) => Some(InPort::Param(MacroSpec::PARAM_VALUE)),
        NodeBody::Filter(_)
        | NodeBody::Drive(_)
        | NodeBody::LoFi(_)
        | NodeBody::Resonator(_)
        | NodeBody::Vca(_)
        | NodeBody::Eq(_)
        | NodeBody::Compressor(_)
        | NodeBody::Limiter(_)
        | NodeBody::Chorus(_)
        | NodeBody::Delay(_)
        | NodeBody::Reverb(_)
        | NodeBody::Bus(_) => Some(InPort::AudioIn),
        _ => None,
    }
}

fn heal_wire_payload(up: WirePayload, down: WirePayload) -> WirePayload {
    match (up, down) {
        (
            WirePayload::Signal { amount: ua, .. },
            WirePayload::Signal {
                mode,
                amount: da,
                range,
                curve,
            },
        ) => WirePayload::Signal {
            mode,
            amount: (ua * da).clamp(-2.0, 2.0),
            range,
            curve,
        },
        (_, other) => other,
    }
}

#[derive(Clone, Copy)]
struct ParamEvalCtx<'a> {
    pins: Option<&'a BTreeMap<ParamTarget, f32>>,
    live: Option<&'a BTreeMap<ParamTarget, f32>>,
    signals: Option<&'a BTreeMap<NodeId, f32>>,
}

impl ProjectGraph {
    /// Split an existing wire `A -> B` inline into `A -> New -> B`, preserving downstream
    /// payload semantics so a subsequent [`Self::dissolve_node`] heals cleanly back to `A -> B`.
    pub fn splice_node(
        &mut self,
        wire_id: WireId,
        name: impl Into<String>,
        body: NodeBody,
    ) -> Result<(NodeId, WireId, WireId)> {
        let orig = *self
            .wires
            .get(&wire_id)
            .with_context(|| format!("Wire {wire_id} does not exist"))?;
        ensure!(
            self.nodes.len() < MAX_NODES && self.wires.len() < MAX_WIRES,
            "Graph capacity limit reached"
        );
        let from_body = &self.nodes.get(&orig.from.0).context("Missing source")?.body;
        let to_body = &self.nodes.get(&orig.to.0).context("Missing target")?.body;
        let sig = out_port_signal(from_body, orig.from.1).context("No output signal")?;

        let (new_in, new_out, up_payload) = match (sig, &body) {
            (SignalKind::Score, NodeBody::Section(_)) if orig.from.1 == OutPort::Out => (
                InPort::ScoreIn,
                OutPort::Out,
                WirePayload::Score(ScoreEdge::next()),
            ),
            (SignalKind::Events, NodeBody::Transform(_)) => {
                (InPort::MainIn, OutPort::Out, WirePayload::signal_default())
            }
            (SignalKind::Control, NodeBody::Macro(_)) => (
                InPort::Param(MacroSpec::PARAM_VALUE),
                OutPort::Out,
                WirePayload::Signal {
                    mode: CombineMode::Set,
                    amount: 1.0,
                    range: None,
                    curve: WireCurve::Linear,
                },
            ),
            (SignalKind::Audio, _) => {
                (InPort::AudioIn, OutPort::Out, WirePayload::signal_default())
            }
            _ => bail!("Cannot splice {} node onto {sig:?} wire", body.kind_label()),
        };

        ensure!(
            can_connect(from_body, orig.from.1, &body, new_in)
                && can_connect(&body, new_out, to_body, orig.to.1),
            "Spliced {} node is port-incompatible with wire {} -> {}",
            body.kind_label(),
            orig.from.0,
            orig.to.0
        );
        let shared_group = match (self.nodes[&orig.from.0].group, self.nodes[&orig.to.0].group) {
            (Some(ga), Some(gb)) if ga == gb => Some(ga),
            _ => None,
        };

        let new_id = self.insert_node(name, body)?;
        self.wires.remove(&wire_id);

        let w1 = match self.connect_wire_inner(orig.from, (new_id, new_in), up_payload, false) {
            Ok(w) => w,
            Err(e) => {
                self.nodes.remove(&new_id);
                self.wires.insert(orig.id, orig);
                return Err(e);
            }
        };
        let w2 = match self.connect_wire_inner((new_id, new_out), orig.to, orig.payload, orig.muted)
        {
            Ok(w) => w,
            Err(e) => {
                self.wires.remove(&w1);
                self.nodes.remove(&new_id);
                self.wires.insert(orig.id, orig);
                return Err(e);
            }
        };

        // Repoint any WireParam edges, section pins, or note locks targeting `orig.id` onto `w2`
        // (which preserves `orig.to` and `orig.payload` at the destination boundary).
        for w in self.wires.values_mut() {
            if let InPort::WireParam { wire, .. } = &mut w.to.1 {
                if *wire == wire_id {
                    *wire = w2;
                }
            }
        }
        for node in self.nodes.values_mut() {
            match &mut node.body {
                NodeBody::Section(sec) => {
                    for delta in &mut sec.deltas {
                        if let SectionDelta::Pin {
                            target: ParamTarget::Wire { wire, .. },
                            ..
                        } = delta
                        {
                            if *wire == wire_id {
                                *wire = w2;
                            }
                        }
                    }
                }
                NodeBody::Notes(notes) => {
                    for span in &mut notes.events {
                        for (t, _) in &mut span.locks {
                            if let ParamTarget::Wire { wire, .. } = t {
                                if *wire == wire_id {
                                    *wire = w2;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some(gid) = shared_group {
            if self.groups.get(&gid).is_some_and(|g| {
                g.members.len() < g.scope.max_members()
                    && node_allowed_in_scope(&self.nodes[&new_id].body, &g.scope)
            }) {
                if let Some(g) = self.groups.get_mut(&gid) {
                    g.members.insert(new_id);
                    if let GroupScope::Kit { zones } = &mut g.scope {
                        for zone in zones {
                            if zone.nodes.len() < MAX_MODULES_PER_ZONE
                                && zone.nodes.contains(&orig.from.0)
                                && zone.nodes.contains(&orig.to.0)
                            {
                                zone.nodes.insert(new_id);
                            }
                        }
                    }
                }
                if let Some(n) = self.nodes.get_mut(&new_id) {
                    n.group = Some(gid);
                }
            }
        }
        Ok((new_id, w1, w2))
    }

    /// Dissolve `node_id` (`X`), removing the node and healing its primary through-path
    /// upstream inputs directly onto its downstream targets.
    pub fn dissolve_node(&mut self, node_id: NodeId) -> Result<Vec<WireId>> {
        let node = self
            .nodes
            .get(&node_id)
            .with_context(|| format!("Node {node_id} does not exist"))?;
        ensure!(
            !matches!(&node.body, NodeBody::Bus(b) if b.role == BusRole::Master),
            "Cannot dissolve the singular Master bus"
        );
        let upstream: Vec<SmartWire> = primary_through_in_port(&node.body)
            .into_iter()
            .flat_map(|in_p| {
                self.wires
                    .values()
                    .copied()
                    .filter(move |w| w.to == (node_id, in_p) && w.from.0 != node_id)
            })
            .collect();
        let downstream: Vec<SmartWire> = self
            .wires
            .values()
            .copied()
            .filter(|w| w.from == (node_id, OutPort::Out) && w.to.0 != node_id)
            .collect();

        self.remove_node(node_id)?;
        let mut healed = Vec::new();
        for up in &upstream {
            for down in &downstream {
                if up.from.0 == down.to.0 {
                    continue;
                }
                if let (Some(src), Some(dst)) =
                    (self.nodes.get(&up.from.0), self.nodes.get(&down.to.0))
                {
                    if can_connect(&src.body, up.from.1, &dst.body, down.to.1) {
                        let payload = heal_wire_payload(up.payload, down.payload);
                        if let Ok(wid) = self.connect_wire_inner(
                            up.from,
                            down.to,
                            payload,
                            up.muted || down.muted,
                        ) {
                            healed.push(wid);
                        }
                    }
                }
            }
        }
        Ok(healed)
    }

    /// Resolve a [`NodeBody::Section`] across its acyclic `base_section` `Δ` inheritance chain.
    pub fn resolve_section(
        &self,
        meta: &ProjectMeta,
        section_id: NodeId,
    ) -> Result<ResolvedSection> {
        let mut chain: Vec<(NodeId, &SectionSpec)> = Vec::with_capacity(9);
        let mut visited = BTreeSet::new();
        let mut cursor = Some(section_id);
        while let Some(sid) = cursor {
            ensure!(
                visited.insert(sid),
                "Cycle detected in Section base_section inheritance at {sid}"
            );
            ensure!(
                chain.len() <= MAX_SECTION_INHERITANCE_DEPTH,
                "Section base_section chain exceeds max depth {MAX_SECTION_INHERITANCE_DEPTH}"
            );
            let Some(Node {
                body: NodeBody::Section(spec),
                ..
            }) = self.nodes.get(&sid)
            else {
                bail!("Invalid Section {sid} in base_section chain");
            };
            chain.push((sid, spec));
            cursor = spec.base_section;
        }

        let mut res = ResolvedSection {
            section_id,
            bars: chain[0].1.bars,
            bpm: meta.bpm,
            time_signature: meta.time_signature,
            scale: meta.scale.clone(),
            swing: meta.swing,
            active_nodes: BTreeSet::new(),
            harmony_source: None,
            pins: BTreeMap::new(),
        };
        for &(sid, spec) in chain.iter().rev() {
            if let Some(b) = spec.bpm {
                res.bpm = b;
            }
            if let Some(ts) = spec.time_signature {
                res.time_signature = ts;
            }
            if let Some(sc) = &spec.scale {
                res.scale = sc.clone();
            }
            if let Some(sw) = spec.swing {
                res.swing = sw;
            }
            for wire in self.wires.values().filter(|w| !w.muted) {
                if wire.from == (sid, OutPort::Activate) && wire.to.1 == InPort::ScoreActivate {
                    res.active_nodes.insert(wire.to.0);
                } else if wire.to == (sid, InPort::HarmonyIn) {
                    res.harmony_source = Some(wire.from.0);
                }
            }
            for delta in &spec.deltas {
                match *delta {
                    SectionDelta::Activate { node } => {
                        res.active_nodes.insert(node);
                    }
                    SectionDelta::Suppress { node } => {
                        res.active_nodes.remove(&node);
                    }
                    SectionDelta::Swap {
                        inherited,
                        replacement,
                    } => {
                        if res.active_nodes.remove(&inherited) {
                            res.active_nodes.insert(replacement);
                        }
                        if res.harmony_source == Some(inherited) {
                            res.harmony_source = Some(replacement);
                        }
                    }
                    SectionDelta::Pin { target, norm } => {
                        res.pins.insert(target, norm.clamp(0.0, 1.0));
                    }
                }
            }
        }
        Ok(res)
    }

    /// Evaluate the effective normalized `[0.0, 1.0]` value of `target`, resolving upstream
    /// `Macro` nodes (and `Curve`/`Lfo`/`Env -> Macro -> Target` chains) via [`resolve_effective_param`].
    pub fn resolve_param(
        &self,
        target: ParamTarget,
        section_pins: Option<&BTreeMap<ParamTarget, f32>>,
        live_values: Option<&BTreeMap<ParamTarget, f32>>,
        source_signals: Option<&BTreeMap<NodeId, f32>>,
    ) -> Option<f32> {
        let ctx = ParamEvalCtx {
            pins: section_pins,
            live: live_values,
            signals: source_signals,
        };
        self.resolve_param_depth(target, ctx, 0)
    }

    fn has_incoming_control_wire(&self, dest: (NodeId, InPort)) -> bool {
        self.wires.values().any(|w| !w.muted && w.to == dest)
    }

    fn resolve_wire_subparam(
        &self,
        wire: &SmartWire,
        param: ParamId,
        fallback: f32,
        ctx: ParamEvalCtx<'_>,
        depth: usize,
    ) -> f32 {
        let target = ParamTarget::wire(wire.id, param);
        let dest = (
            wire.to.0,
            InPort::WireParam {
                wire: wire.id,
                param,
            },
        );
        if ctx.pins.is_some_and(|p| p.contains_key(&target))
            || ctx.live.is_some_and(|l| l.contains_key(&target))
            || self.has_incoming_control_wire(dest)
        {
            self.resolve_param_depth(target, ctx, depth + 1)
                .and_then(|n| wire.param_spec(param).map(|s| s.denormalize(n)))
                .unwrap_or(fallback)
        } else {
            fallback
        }
    }

    fn resolve_param_depth(
        &self,
        target: ParamTarget,
        ctx: ParamEvalCtx<'_>,
        depth: usize,
    ) -> Option<f32> {
        if depth > 8 {
            return None;
        }
        let (base, dest) = match target {
            ParamTarget::Node { node, param } => (
                self.nodes.get(&node)?.body.read_param_norm(param)?,
                (node, InPort::Param(param)),
            ),
            ParamTarget::Wire { wire, param } => {
                let w = self.wires.get(&wire)?;
                (
                    w.read_param_norm(param)?,
                    (w.to.0, InPort::WireParam { wire, param }),
                )
            }
        };
        let pin = ctx.pins.and_then(|m| m.get(&target).copied());
        let lv = ctx.live.and_then(|m| m.get(&target).copied());

        let mut incoming = Vec::new();
        for (&wid, wire) in &self.wires {
            if wire.muted || wire.to != dest {
                continue;
            }
            let WirePayload::Signal {
                mode,
                amount,
                range,
                curve,
            } = wire.payload
            else {
                continue;
            };
            let Some(src) = self.nodes.get(&wire.from.0) else {
                continue;
            };
            let signal = if let Some(&ext) = ctx.signals.and_then(|s| s.get(&wire.from.0)) {
                ext
            } else if let NodeBody::Macro(mac) = &src.body {
                let mn = self
                    .resolve_param_depth(
                        ParamTarget::node(wire.from.0, MacroSpec::PARAM_VALUE),
                        ctx,
                        depth + 1,
                    )
                    .unwrap_or(mac.value);
                MacroSpec::signal_output(mn, mac.bipolar)
            } else if let NodeBody::Curve(c) = &src.body {
                c.sample(0.0)
            } else {
                0.0
            };
            let eff_amt = self.resolve_wire_subparam(wire, WIRE_PARAM_AMOUNT, amount, ctx, depth);
            let eff_range = range.map(|(rmin, rmax)| {
                let lo = self.resolve_wire_subparam(wire, WIRE_PARAM_RANGE_MIN, rmin, ctx, depth);
                let hi = self.resolve_wire_subparam(wire, WIRE_PARAM_RANGE_MAX, rmax, ctx, depth);
                (lo.min(hi), lo.max(hi))
            });
            incoming.push(IncomingControlWire {
                wire_id: wid,
                signal,
                mode,
                amount: eff_amt,
                range: eff_range,
                curve,
            });
        }
        Some(resolve_effective_param(base, pin, lv, &incoming))
    }
}
