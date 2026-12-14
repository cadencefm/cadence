//! A zone's graph put in the order it runs.
//!
//! A [`CompiledGraph`] is flat and is run without allocating: the modules in an order
//! in which each comes after what feeds it, the cables grouped by the module they
//! arrive at, a cable that runs backwards marked to carry the sample before (`z⁻¹`),
//! which envelopes decide when a voice is over, and the column of the patchbay each
//! module sits in.

use super::cable::{InPort, OutPort};
use super::graph::Graph;
use super::modules::ModuleKindTag;
use cadence_id::{CableId, ModuleId};

/// Human-readable column header names matching `ModuleKindTag::column()` (`0..=3`).
pub const PATCHBAY_COLUMNS: [&str; 4] = ["SOURCES", "MODULATORS", "PROCESSORS", "VCA / OUT"];

/// One [module](super::Module) of a graph, in its place in the order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledOp {
    /// Which module it is.
    pub module_id: ModuleId,
    /// Where it is among [`Graph::modules`].
    pub module_index: u8,
    /// Module kind tag for fast branch dispatch.
    pub kind: ModuleKindTag,
    /// Semantic Patchbay column (`0=SOURCES`, `1=MODULATORS`, `2=PROCESSORS`, `3=VCA/OUT`).
    pub column: u8,
    /// Start index inside [`CompiledGraph::cables`] for cables targeting this slot.
    pub in_cable_start: u16,
    /// Count of incoming cables targeting this slot.
    pub in_cable_len: u16,
}

/// Compiled patch cable in topological slot coordinates, grouped by destination `to_slot`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompiledCable {
    /// Which cable it is.
    pub cable_id: CableId,
    /// Where it is among [`Graph::cables`].
    pub cable_index: u8,
    /// Source execution slot (`0..ops.len()`).
    pub from_slot: u8,
    /// Source output port.
    pub from_port: OutPort,
    /// Destination execution slot (`0..ops.len()`).
    pub to_slot: u8,
    /// Destination input port.
    pub to_port: InPort,
    /// Base authored attenuverter amount (overridable per-voice via P-locks/ModLanes).
    pub amount: f32,
    /// True when this edge closes a cycle or self-loop (`from_slot >= to_slot`) and
    /// MUST read `prev_slots[from_slot]` (`z⁻¹` 1-sample delay).
    pub feedback: bool,
}

/// A [`Graph`] in the order it runs, and where each module sits in the patchbay.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledGraph {
    /// The modules in the order they run, each after what feeds it.
    pub ops: Box<[CompiledOp]>,
    /// Cables grouped contiguously by `to_slot` so each op scans only its incoming slice.
    pub cables: Box<[CompiledCable]>,
    /// Sorted `(module_id, slot)` map for O(log N) lookup without HashMaps.
    pub module_slot_by_id: Box<[(ModuleId, u8)]>,
    /// Sorted `(cable_id, compiled_cable_index)` map for O(log N) live cable modulation updates.
    pub cable_index_by_id: Box<[(CableId, u8)]>,
    /// Execution slot of the zone's mandatory `Out` module.
    pub out_slot: u8,
    /// Execution slots of `Env` modules that gate voice lifetime (patched to `Vca.Cv` or
    /// `Out.Cv` on an audio path reaching `Out`).
    pub lifetime_envs: Box<[u8]>,
    /// True when `Out.Cv` itself is non-empty and strictly driven by [`Self::lifetime_envs`].
    pub out_env_gated: bool,
    /// Execution slots of frontier `Vca` modules reached from `out_slot` along `InPort::In`
    /// whose `Cv` inputs are non-empty and strictly driven by [`Self::lifetime_envs`]
    /// (empty when `Out.Cv` itself is strictly driven by [`Self::lifetime_envs`]). When all
    /// lifetime envelopes finish and `bias == 0`, these VCAs close their audio path to exact silence.
    pub env_gated_vcas: Box<[u8]>,
    /// Execution slots of stateful tail-bearing modules (`Filter`, `Drive`, `Resonator`, `Out`)
    /// reachable from `out_slot` along `InPort::In` without crossing any [`Self::env_gated_vcas`]
    /// (or strictly `[out_slot]` when `Out.Cv` itself is strictly driven by [`Self::lifetime_envs`]).
    pub post_gate_tail_slots: Box<[u8]>,
    /// Execution slots of `Sampler` modules in this zone (for voice lifetime when no Env gates audio).
    pub sampler_slots: Box<[u8]>,
    /// SPOT Patchbay column index (`0..=3`) per execution slot (`column_layout.len() == ops.len()`).
    pub column_layout: Box<[u8]>,
}

impl CompiledGraph {
    /// O(log N) lookup of topological execution slot from stable `module_id`.
    #[inline]
    pub fn slot_for_module(&self, module_id: ModuleId) -> Option<usize> {
        self.module_slot_by_id
            .binary_search_by_key(&module_id, |&(id, _)| id)
            .ok()
            .map(|i| usize::from(self.module_slot_by_id[i].1))
    }

    /// O(log N) lookup of index into `self.cables` from stable `cable_id`.
    #[inline]
    pub fn cable_index_for_id(&self, cable_id: CableId) -> Option<usize> {
        self.cable_index_by_id
            .binary_search_by_key(&cable_id, |&(id, _)| id)
            .ok()
            .map(|i| usize::from(self.cable_index_by_id[i].1))
    }

    /// True if any cable in this zone is a `z⁻¹` cycle/self-loop feedback edge.
    #[inline]
    pub fn has_feedback(&self) -> bool {
        self.cables.iter().any(|c| c.feedback)
    }
}

impl Graph {
    /// This graph in the order it runs.
    ///
    /// Modules are ordered so that each comes after what feeds it, and among those
    /// free to come next by the column they sit in and then by identity, so one graph
    /// always compiles the same way. A cable that closes a loop, or runs from a module
    /// into itself, is marked as feedback and carries the sample before; every other
    /// cable runs from an earlier module to a later one.
    pub fn compile(&self) -> CompiledGraph {
        compile(self)
    }
}

fn compile(graph: &Graph) -> CompiledGraph {
    let modules = graph.modules();
    let cables = graph.cables();
    let n = modules.len();
    let index_of = |id: ModuleId| modules.iter().position(|module| module.id == id);

    // Each cable with where its two ends are among the modules; in a graph both are.
    let runs: Vec<(usize, usize, usize)> = cables
        .iter()
        .enumerate()
        .filter_map(|(at, c)| Some((at, index_of(c.from_module)?, index_of(c.to_module)?)))
        .collect();

    // What each module feeds, and how many feed it. A cable from a module into itself
    // orders nothing.
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_degree: Vec<usize> = vec![0; n];
    for &(_, u, v) in &runs {
        if u != v {
            outgoing[u].push(v);
            in_degree[v] += 1;
        }
    }

    let node_key = |idx: usize| -> (u8, ModuleId) {
        let m = &modules[idx];
        (m.kind.column(), m.id)
    };

    let mut placed = vec![false; n];
    let mut order: Vec<usize> = Vec::with_capacity(n);

    // Next is a module nothing unplaced feeds, the first by column and identity. When
    // every one left is fed by another left, they are in a loop: the one fed by fewest
    // goes next, and the cables into it from the others become feedback.
    loop {
        let free = (0..n)
            .filter(|&i| !placed[i] && in_degree[i] == 0)
            .min_by_key(|&i| node_key(i));
        let looped = || {
            (0..n)
                .filter(|&i| !placed[i])
                .min_by_key(|&i| (in_degree[i], node_key(i)))
        };
        let Some(next) = free.or_else(looped) else {
            break;
        };

        placed[next] = true;
        order.push(next);
        for &dst in &outgoing[next] {
            if !placed[dst] {
                in_degree[dst] = in_degree[dst].saturating_sub(1);
            }
        }
    }

    let mut slot_of_orig = vec![0u8; n];
    for (slot, &orig_idx) in order.iter().enumerate() {
        slot_of_orig[orig_idx] = slot as u8;
    }

    // Build compiled cables and group contiguously by destination slot.
    let mut compiled_cables: Vec<CompiledCable> = Vec::with_capacity(cables.len());
    for &(cable_idx, u, v) in &runs {
        let c = &cables[cable_idx];
        let from_slot = slot_of_orig[u];
        let to_slot = slot_of_orig[v];
        compiled_cables.push(CompiledCable {
            cable_id: c.id,
            cable_index: cable_idx as u8,
            from_slot,
            from_port: c.from_port,
            to_slot,
            to_port: c.to_port,
            amount: c.amount,
            feedback: from_slot >= to_slot,
        });
    }
    compiled_cables.sort_by_key(|c| (c.to_slot, c.to_port as u8, c.cable_id));

    let mut ops: Vec<CompiledOp> = Vec::with_capacity(n);
    let out_slot = slot_of_orig[graph.out_index()];
    let mut sampler_slots: Vec<u8> = Vec::new();
    let mut cable_cursor = 0usize;

    for (slot, &orig_idx) in order.iter().enumerate() {
        let slot_u8 = slot as u8;
        let m = &modules[orig_idx];
        let kind = m.kind.tag();
        if kind == ModuleKindTag::Sampler {
            sampler_slots.push(slot_u8);
        }
        while cable_cursor < compiled_cables.len()
            && compiled_cables[cable_cursor].to_slot < slot_u8
        {
            cable_cursor += 1;
        }
        let start = cable_cursor;
        while cable_cursor < compiled_cables.len()
            && compiled_cables[cable_cursor].to_slot == slot_u8
        {
            cable_cursor += 1;
        }
        ops.push(CompiledOp {
            module_id: m.id,
            module_index: orig_idx as u8,
            kind,
            column: kind.column(),
            in_cable_start: start as u16,
            in_cable_len: (cable_cursor - start) as u16,
        });
    }

    // Reverse BFS over InPort::In cables from `out_slot` to identify modules on the audio path.
    let mut on_audio_chain = vec![false; n];
    on_audio_chain[usize::from(out_slot)] = true;
    let mut queue = vec![out_slot];
    while let Some(dst) = queue.pop() {
        let op = &ops[usize::from(dst)];
        let slice = &compiled_cables
            [usize::from(op.in_cable_start)..usize::from(op.in_cable_start + op.in_cable_len)];
        for c in slice {
            if c.to_port == InPort::In && !on_audio_chain[usize::from(c.from_slot)] {
                on_audio_chain[usize::from(c.from_slot)] = true;
                queue.push(c.from_slot);
            }
        }
    }

    let slot_bypassed = |slot: usize| -> bool {
        modules
            .get(usize::from(ops[slot].module_index))
            .is_some_and(|m| m.bypassed)
    };

    // Lifetime envelopes: any active (non-bypassed) Env patching into Cv of a non-bypassed
    // Vca or Out that sits on the audio path.
    let mut lifetime_envs: Vec<u8> = Vec::new();
    for c in &compiled_cables {
        let dst = usize::from(c.to_slot);
        let src = usize::from(c.from_slot);
        if c.to_port == InPort::Cv
            && on_audio_chain[dst]
            && !slot_bypassed(dst)
            && !slot_bypassed(src)
            && matches!(ops[dst].kind, ModuleKindTag::Vca | ModuleKindTag::Out)
            && ops[src].kind == ModuleKindTag::Env
            && !lifetime_envs.contains(&c.from_slot)
        {
            lifetime_envs.push(c.from_slot);
        }
    }
    lifetime_envs.sort_unstable();

    // Identify active audio-path VCAs (and Out) whose `Cv` inputs are non-empty and strictly
    // driven by lifetime envelopes. Once those envelopes complete (and VCA bias is 0), upstream
    // stateful modules behind them cannot emit audio to `Out` and must not trap voice retirement.
    let slot_cv_strictly_lifetime = |slot: usize| -> bool {
        if slot_bypassed(slot) {
            return false;
        }
        let op = &ops[slot];
        let slice = &compiled_cables
            [usize::from(op.in_cable_start)..usize::from(op.in_cable_start + op.in_cable_len)];
        let mut saw_cv = false;
        for c in slice {
            if c.to_port == InPort::Cv {
                if slot_bypassed(usize::from(c.from_slot)) {
                    continue;
                }
                saw_cv = true;
                if !lifetime_envs.contains(&c.from_slot) {
                    return false;
                }
            }
        }
        saw_cv
    };

    let mut is_env_gated_vca = vec![false; n];
    for slot in 0..n {
        if on_audio_chain[slot]
            && !slot_bypassed(slot)
            && ops[slot].kind == ModuleKindTag::Vca
            && slot_cv_strictly_lifetime(slot)
        {
            is_env_gated_vca[slot] = true;
        }
    }

    let out_env_gated = slot_cv_strictly_lifetime(usize::from(out_slot));
    let mut env_gated_vcas: Vec<u8> = Vec::new();
    let mut post_gate_tail_slots: Vec<u8> = Vec::new();
    if out_env_gated {
        post_gate_tail_slots.push(out_slot);
    } else {
        let mut visited = vec![false; n];
        visited[usize::from(out_slot)] = true;
        let mut tail_queue = vec![out_slot];
        while let Some(dst) = tail_queue.pop() {
            let dst_idx = usize::from(dst);
            if !slot_bypassed(dst_idx)
                && matches!(
                    ops[dst_idx].kind,
                    ModuleKindTag::Filter
                        | ModuleKindTag::Drive
                        | ModuleKindTag::LoFi
                        | ModuleKindTag::Resonator
                        | ModuleKindTag::Out
                )
            {
                post_gate_tail_slots.push(dst);
            }
            if is_env_gated_vca[dst_idx] {
                env_gated_vcas.push(dst);
                continue;
            }
            let op = &ops[dst_idx];
            let slice = &compiled_cables
                [usize::from(op.in_cable_start)..usize::from(op.in_cable_start + op.in_cable_len)];
            for c in slice {
                if c.to_port == InPort::In && !visited[usize::from(c.from_slot)] {
                    visited[usize::from(c.from_slot)] = true;
                    tail_queue.push(c.from_slot);
                }
            }
        }
        env_gated_vcas.sort_unstable();
        post_gate_tail_slots.sort_unstable();
    }

    let mut module_slot_by_id: Vec<(ModuleId, u8)> = ops
        .iter()
        .enumerate()
        .map(|(slot, op)| (op.module_id, slot as u8))
        .collect();
    module_slot_by_id.sort_unstable_by_key(|&(id, _)| id);

    let mut cable_index_by_id: Vec<(CableId, u8)> = compiled_cables
        .iter()
        .enumerate()
        .map(|(idx, c)| (c.cable_id, idx as u8))
        .collect();
    cable_index_by_id.sort_unstable_by_key(|&(id, _)| id);

    let column_layout: Box<[u8]> = ops.iter().map(|op| op.column).collect();

    CompiledGraph {
        ops: ops.into_boxed_slice(),
        cables: compiled_cables.into_boxed_slice(),
        module_slot_by_id: module_slot_by_id.into_boxed_slice(),
        cable_index_by_id: cable_index_by_id.into_boxed_slice(),
        out_slot,
        lifetime_envs: lifetime_envs.into_boxed_slice(),
        out_env_gated,
        env_gated_vcas: env_gated_vcas.into_boxed_slice(),
        post_gate_tail_slots: post_gate_tail_slots.into_boxed_slice(),
        sampler_slots: sampler_slots.into_boxed_slice(),
        column_layout,
    }
}

#[cfg(test)]
mod tests {
    use crate::control::InstrumentParam;
    use crate::instrument::{Cable, InPort, Instrument, LoFiModule, Module, ModuleKind};
    use cadence_notation::name;

    #[test]
    fn a_compiled_cable_carries_the_amount_its_cable_was_last_given() {
        // A crusher is cabled after the synth's amplifier at three quarters.
        let mut rack = Instrument::default_synth();
        let cable = rack
            .change_zone(z!(1), |zone| {
                let graph = zone.graph_mut();
                let crusher = graph.next_module_id().unwrap();
                let crush = ModuleKind::LoFi(LoFiModule::default());
                assert_eq!(
                    graph.add_module(Module::new(crusher, name!("Crunch"), crush)),
                    Ok(())
                );
                let cable = graph.next_cable_id().unwrap();
                assert_eq!(
                    graph.add_cable(Cable::new(cable, m!(3), crusher, InPort::In, 0.75)),
                    Ok(())
                );
                cable
            })
            .unwrap();
        let compiled = |rack: &Instrument| {
            let graph = rack.zone(z!(1)).unwrap().graph().compile();
            graph.cables[graph.cable_index_for_id(cable).unwrap()].amount
        };
        assert_eq!(compiled(&rack), 0.75);

        let amount = InstrumentParam::Cable { zone: z!(1), cable };
        assert_eq!(rack.set_param(amount, 1.25), Ok(()));
        assert_eq!(compiled(&rack), 1.25);
    }
}
