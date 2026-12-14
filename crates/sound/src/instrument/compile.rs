//! A zone's graph put in the order it runs.
//!
//! A [`CompiledGraph`] is made only by a [`Graph`], which keeps its own through every
//! change ([`Graph::compiled`](super::graph::Graph::compiled)). It
//! holds everything inline, so a voice keeps the graph it was struck with by copying
//! the value, and running it touches no heap: the modules in an order in which each
//! comes after what feeds it, the cables grouped by the module they arrive at, a cable
//! that runs backwards marked to carry the sample before, and which envelopes decide
//! when a voice is over.
//!
//! Modules are ordered so that each comes after what feeds it, and among those free to
//! come next by the column they sit in and then by identity, so one graph always
//! compiles the same way. A cable that closes a loop, or runs from a module into
//! itself, is marked as feedback; every other cable runs from an earlier module to a
//! later one.
//!
//! [`Graph`]: super::graph::Graph

use super::cable::{Cable, InPort, OutPort};
use super::graph::{MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE};
use super::modules::{Module, ModuleKindTag};
use cadence_id::{CableId, ModuleId};
use std::fmt;
use std::ops::Range;

/// The column of the patchbay a kind of module sits in, from left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Column {
    /// What makes a signal: oscillators, samplers, noise.
    Sources,
    /// What moves a control: envelopes and LFOs.
    Modulators,
    /// What changes a signal passing through: filters, drive, lo-fi, resonators.
    Processors,
    /// What sets a level on the way out: amplifiers and the output.
    Output,
}

impl Column {
    pub const ALL: [Self; 4] = [
        Self::Sources,
        Self::Modulators,
        Self::Processors,
        Self::Output,
    ];
}

/// Up to `N` things held inline.
#[derive(Clone, Copy)]
struct Inline<T, const N: usize> {
    held: [T; N],
    len: usize,
}

impl<T: Copy, const N: usize> Inline<T, N> {
    /// The first `N` of `things`. `spare` fills the places not taken and is never read.
    fn of(spare: T, things: impl IntoIterator<Item = T>) -> Self {
        let mut held = [spare; N];
        let mut len = 0;
        for (place, thing) in held.iter_mut().zip(things) {
            *place = thing;
            len += 1;
        }
        Self { held, len }
    }

    fn as_slice(&self) -> &[T] {
        &self.held[..self.len]
    }

    fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.held[..self.len]
    }
}

impl<T: Copy + PartialEq, const N: usize> PartialEq for Inline<T, N> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<T: Copy + fmt::Debug, const N: usize> fmt::Debug for Inline<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(f)
    }
}

/// One [module](super::Module) of a graph, in its place in the order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledOp {
    /// Which module it is.
    pub module_id: ModuleId,
    /// Where it is among [`Graph::modules`](super::graph::Graph::modules).
    pub module_index: u8,
    /// What kind of module it is.
    pub kind: ModuleKindTag,
    /// Where the cables that arrive at it begin among [`CompiledGraph::cables`], and
    /// how many there are.
    arriving: (u8, u8),
}

/// One [cable](super::Cable) of a graph, between places in the order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompiledCable {
    /// Which cable it is.
    pub cable_id: CableId,
    /// Where it is among [`Graph::cables`](super::graph::Graph::cables).
    pub cable_index: u8,
    /// The module it leaves, and by which output.
    pub from_slot: u8,
    pub from_port: OutPort,
    /// The module it arrives at, and at which input.
    pub to_slot: u8,
    pub to_port: InPort,
    /// How much of the signal it carries, as the cable is set. A voice may hold another
    /// amount for a note or follow one that moves.
    pub amount: f32,
    /// Whether it runs backwards in the order, from a module to itself or to one that
    /// runs before it, and so carries what its source put out one sample ago.
    pub feedback: bool,
}

/// Places in the order a graph runs in: `0` runs first.
type Slots = Inline<u8, MAX_MODULES_PER_ZONE>;

/// A [`Graph`](super::graph::Graph) in the order it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledGraph {
    ops: Inline<CompiledOp, MAX_MODULES_PER_ZONE>,
    cables: Inline<CompiledCable, MAX_CABLES_PER_ZONE>,
    /// Each module with its place in the order, in order of identity.
    slot_of: Inline<(ModuleId, u8), MAX_MODULES_PER_ZONE>,
    /// Each cable with its place among `cables`, in order of identity.
    index_of: Inline<(CableId, u8), MAX_CABLES_PER_ZONE>,
    out_slot: u8,
    lifetime_envs: Slots,
    out_env_gated: bool,
    env_gated_vcas: Slots,
    post_gate_tail_slots: Slots,
    sampler_slots: Slots,
}

impl CompiledGraph {
    /// The modules in the order they run, each after what feeds it.
    pub fn ops(&self) -> &[CompiledOp] {
        self.ops.as_slice()
    }

    /// The cables, those that arrive at one module together, in the order their modules
    /// run.
    pub fn cables(&self) -> &[CompiledCable] {
        self.cables.as_slice()
    }

    /// Which of [`Self::cables`] arrive at the module in a place. None arrive at a place
    /// the graph does not have.
    pub fn arriving(&self, slot: usize) -> Range<usize> {
        let (start, len) = self.ops().get(slot).map_or((0, 0), |op| op.arriving);
        usize::from(start)..usize::from(start) + usize::from(len)
    }

    /// The place a module runs in.
    pub fn slot_for_module(&self, module_id: ModuleId) -> Option<usize> {
        let slots = self.slot_of.as_slice();
        let found = slots.binary_search_by_key(&module_id, |&(id, _)| id).ok()?;
        Some(usize::from(slots[found].1))
    }

    /// Where a cable is among [`Self::cables`].
    pub fn cable_index_for_id(&self, cable_id: CableId) -> Option<usize> {
        let places = self.index_of.as_slice();
        let found = places.binary_search_by_key(&cable_id, |&(id, _)| id).ok()?;
        Some(usize::from(places[found].1))
    }

    /// The place the zone's output runs in.
    pub fn out_slot(&self) -> usize {
        usize::from(self.out_slot)
    }

    /// The envelopes that decide when a voice is over: each one that is not passed by
    /// and opens an amplifier, or the output, that the sound goes through.
    pub fn lifetime_envs(&self) -> &[u8] {
        self.lifetime_envs.as_slice()
    }

    /// Whether the output itself is opened by those envelopes and nothing else.
    pub fn out_env_gated(&self) -> bool {
        self.out_env_gated
    }

    /// The amplifiers nearest the output that those envelopes and nothing else open:
    /// once the envelopes have finished, nothing behind one of these is heard. None
    /// when the output itself is.
    pub fn env_gated_vcas(&self) -> &[u8] {
        self.env_gated_vcas.as_slice()
    }

    /// The modules that ring on after their input stops and are heard without passing
    /// one of [`Self::env_gated_vcas`]: filters, drives, lo-fi, resonators and the
    /// output. Only the output when it is itself opened by the envelopes.
    pub fn post_gate_tail_slots(&self) -> &[u8] {
        self.post_gate_tail_slots.as_slice()
    }

    /// The samplers, whose samples decide when a voice is over where no envelope does.
    pub fn sampler_slots(&self) -> &[u8] {
        self.sampler_slots.as_slice()
    }

    /// Whether any cable carries the sample before.
    pub fn has_feedback(&self) -> bool {
        self.cables().iter().any(|c| c.feedback)
    }

    /// Whether another graph runs the same modules, of the same kinds, in the same
    /// order: a voice struck again on such a graph carries on from where it is.
    pub fn same_modules(&self, other: &Self) -> bool {
        let same = |(ours, theirs): (&CompiledOp, &CompiledOp)| {
            ours.module_id == theirs.module_id && ours.kind == theirs.kind
        };
        self.ops().len() == other.ops().len() && self.ops().iter().zip(other.ops()).all(same)
    }
}

impl CompiledGraph {
    /// Takes the amount one of its cables was just given. A cable it does not have is
    /// left alone. Nothing is allocated.
    pub(super) fn set_amount(&mut self, cable: CableId, amount: f32) {
        let place = self.cable_index_for_id(cable);
        if let Some(compiled) = place.and_then(|place| self.cables.as_mut_slice().get_mut(place)) {
            compiled.amount = amount;
        }
    }
}

/// The modules and cables of a graph, with its output at `out` among the modules, in
/// the order they run.
pub(super) fn compile(modules: &[Module], cables: &[Cable], out: usize) -> CompiledGraph {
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

    let node_key = |idx: usize| -> (Column, ModuleId) {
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

    // The cables, those that arrive at one module together.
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
    let out_slot = slot_of_orig[out];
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
            arriving: (start as u8, (cable_cursor - start) as u8),
        });
    }

    let arriving = |slot: usize| {
        let (start, len) = ops[slot].arriving;
        &compiled_cables[usize::from(start)..usize::from(start) + usize::from(len)]
    };

    // What the sound goes through: back from the output along the cables into a signal
    // input.
    let mut on_audio_chain = vec![false; n];
    on_audio_chain[usize::from(out_slot)] = true;
    let mut queue = vec![out_slot];
    while let Some(dst) = queue.pop() {
        for c in arriving(usize::from(dst)) {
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

    // The envelopes that decide when a voice is over: each one not passed by that opens
    // an amplifier or the output the sound goes through, itself not passed by.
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

    // Whether a module's level is opened by those envelopes and nothing else. Once they
    // have finished, what is behind such a module is not heard and must not keep the
    // voice alive.
    let slot_cv_strictly_lifetime = |slot: usize| -> bool {
        if slot_bypassed(slot) {
            return false;
        }
        let mut saw_cv = false;
        for c in arriving(slot) {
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
            for c in arriving(dst_idx) {
                if c.to_port == InPort::In && !visited[usize::from(c.from_slot)] {
                    visited[usize::from(c.from_slot)] = true;
                    tail_queue.push(c.from_slot);
                }
            }
        }
        env_gated_vcas.sort_unstable();
        post_gate_tail_slots.sort_unstable();
    }

    let mut slot_of: Vec<(ModuleId, u8)> = ops
        .iter()
        .enumerate()
        .map(|(slot, op)| (op.module_id, slot as u8))
        .collect();
    slot_of.sort_unstable_by_key(|&(id, _)| id);

    let mut index_of: Vec<(CableId, u8)> = compiled_cables
        .iter()
        .enumerate()
        .map(|(idx, c)| (c.cable_id, idx as u8))
        .collect();
    index_of.sort_unstable_by_key(|&(id, _)| id);

    // What fills the places a graph does not take; none of it is read.
    let (module, cable) = (ModuleId::FIRST, CableId::FIRST);
    let spare_op = CompiledOp {
        module_id: module,
        module_index: 0,
        kind: ModuleKindTag::Out,
        arriving: (0, 0),
    };
    let spare_cable = CompiledCable {
        cable_id: cable,
        cable_index: 0,
        from_slot: 0,
        from_port: OutPort::Out,
        to_slot: 0,
        to_port: InPort::In,
        amount: 0.0,
        feedback: false,
    };
    CompiledGraph {
        ops: Inline::of(spare_op, ops),
        cables: Inline::of(spare_cable, compiled_cables),
        slot_of: Inline::of((module, 0), slot_of),
        index_of: Inline::of((cable, 0), index_of),
        out_slot,
        lifetime_envs: Inline::of(0, lifetime_envs),
        out_env_gated,
        env_gated_vcas: Inline::of(0, env_gated_vcas),
        post_gate_tail_slots: Inline::of(0, post_gate_tail_slots),
        sampler_slots: Inline::of(0, sampler_slots),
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
            let graph = rack.zone(z!(1)).unwrap().graph().compiled();
            graph.cables()[graph.cable_index_for_id(cable).unwrap()].amount
        };
        assert_eq!(compiled(&rack), 0.75);

        let amount = InstrumentParam::Cable { zone: z!(1), cable };
        assert_eq!(rack.set_param(amount, 1.25), Ok(()));
        assert_eq!(compiled(&rack), 1.25);
    }
}
