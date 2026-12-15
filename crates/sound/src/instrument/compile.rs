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

/// A set of places in a [`CompiledGraph`], up to [`MAX_MODULES_PER_ZONE`].
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct SlotSet(u32);

const _: () = assert!(MAX_MODULES_PER_ZONE <= u32::BITS as usize);

impl SlotSet {
    /// No places.
    pub const EMPTY: Self = Self(0);

    #[inline]
    const fn bit(slot: usize) -> u32 {
        if slot < MAX_MODULES_PER_ZONE {
            1u32 << slot
        } else {
            0
        }
    }

    /// A set holding one place, or empty when `slot` is past [`MAX_MODULES_PER_ZONE`].
    #[inline]
    pub const fn singleton(slot: usize) -> Self {
        Self(Self::bit(slot))
    }

    #[inline]
    pub fn insert(&mut self, slot: usize) {
        self.0 |= Self::bit(slot);
    }

    #[inline]
    pub fn remove(&mut self, slot: usize) {
        self.0 &= !Self::bit(slot);
    }

    #[inline]
    pub const fn contains(self, slot: usize) -> bool {
        (self.0 & Self::bit(slot)) != 0
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    #[inline]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    #[inline]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Every place in the set, from lowest to highest.
    #[inline]
    pub const fn iter(self) -> SlotIter {
        SlotIter(self.0)
    }
}

impl IntoIterator for SlotSet {
    type Item = usize;
    type IntoIter = SlotIter;

    #[inline]
    fn into_iter(self) -> SlotIter {
        self.iter()
    }
}

impl fmt::Debug for SlotSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// The places held in a [`SlotSet`], from lowest to highest.
#[derive(Clone, Copy, Debug)]
pub struct SlotIter(u32);

impl Iterator for SlotIter {
    type Item = usize;

    #[inline]
    fn next(&mut self) -> Option<usize> {
        if self.0 == 0 {
            return None;
        }
        let slot = self.0.trailing_zeros() as usize;
        self.0 &= self.0 - 1;
        Some(slot)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.0.count_ones() as usize;
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for SlotIter {}

/// A [`Graph`](super::graph::Graph) in the order it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledGraph {
    ops: Inline<CompiledOp, MAX_MODULES_PER_ZONE>,
    cables: Inline<CompiledCable, MAX_CABLES_PER_ZONE>,
    /// Each module with its place in the order, in order of identity.
    slot_of: Inline<(ModuleId, u8), MAX_MODULES_PER_ZONE>,
    /// Each cable with its place among `cables`, in order of identity.
    index_of: Inline<(CableId, u8), MAX_CABLES_PER_ZONE>,
    /// For each place, the places whose cables arrive on [`InPort::In`].
    audio_in: [SlotSet; MAX_MODULES_PER_ZONE],
    /// For each place, the places whose cables arrive on [`InPort::Cv`].
    cv_in: [SlotSet; MAX_MODULES_PER_ZONE],
    out_slot: u8,
    lifetime_envs: Slots,
    lifetime_env_set: SlotSet,
    /// Non-bypassed `Vca` and `Out` places on the signal chain whose `Cv` input is
    /// driven by at least one of `lifetime_envs`.
    env_gates: SlotSet,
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

    /// The envelopes that decide when a voice is over: each note-triggered one that is
    /// not passed by and opens an amplifier, or the output, that the sound goes through.
    pub fn lifetime_envs(&self) -> &[u8] {
        self.lifetime_envs.as_slice()
    }

    /// [`Self::lifetime_envs`] as a [`SlotSet`].
    #[inline]
    pub fn lifetime_env_set(&self) -> SlotSet {
        self.lifetime_env_set
    }

    /// Every `Vca` or `Out` on the signal chain (not passed by in the graph) whose `Cv`
    /// input is driven by at least one of [`Self::lifetime_envs`].
    #[inline]
    pub fn env_gates(&self) -> SlotSet {
        self.env_gates
    }

    /// Which of [`Self::env_gates`] seal their signal input to silence given which slots
    /// carry no control signal (`silent_cv`, such as finished envelopes and bypassed
    /// modulators) and which amplifiers are held open (`open_vcas`, by a non-zero bias
    /// or by being passed by).
    ///
    /// A gate seals only when it is not held open and every module cabled to its `Cv`
    /// input is in `silent_cv`.
    #[inline]
    pub fn sealed_gates(&self, silent_cv: SlotSet, open_vcas: SlotSet) -> SlotSet {
        let mut sealed = SlotSet::EMPTY;
        for slot in self.env_gates.without(open_vcas) {
            if let Some(&cv) = self.cv_in.get(slot) {
                if !cv.is_empty() && cv.without(silent_cv).is_empty() {
                    sealed.insert(slot);
                }
            }
        }
        sealed
    }

    /// Every place whose output can reach [`Self::out_slot`] along signal cables
    /// (`InPort::In`) without crossing a place in `sealed`.
    ///
    /// A place in `sealed` blocks its signal input and is not itself included. When the
    /// output itself is in `sealed`, nothing can reach it and the returned set is empty.
    #[inline]
    pub fn audible_without(&self, sealed: SlotSet) -> SlotSet {
        let out = usize::from(self.out_slot);
        if sealed.contains(out) {
            return SlotSet::EMPTY;
        }
        let mut reached = SlotSet::EMPTY;
        let mut frontier = SlotSet::singleton(out);
        while !frontier.is_empty() {
            let slot = frontier.0.trailing_zeros() as usize;
            frontier.remove(slot);
            if reached.contains(slot) || sealed.contains(slot) {
                continue;
            }
            reached.insert(slot);
            if let Some(&inputs) = self.audio_in.get(slot) {
                frontier = frontier.union(inputs.without(reached).without(sealed));
            }
        }
        reached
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

    let mut audio_in = [SlotSet::EMPTY; MAX_MODULES_PER_ZONE];
    let mut cv_in = [SlotSet::EMPTY; MAX_MODULES_PER_ZONE];
    let mut has_trig_in = SlotSet::EMPTY;
    for c in &compiled_cables {
        let src = usize::from(c.from_slot);
        let dst = usize::from(c.to_slot);
        match c.to_port {
            InPort::In => audio_in[dst].insert(src),
            InPort::Cv => cv_in[dst].insert(src),
            InPort::TrigIn => has_trig_in.insert(dst),
            InPort::PitchCv | InPort::FmIn | InPort::PwCv => {}
        }
    }

    // What the sound goes through: back from the output along the cables into a signal
    // input.
    let mut on_audio_chain = SlotSet::EMPTY;
    let mut frontier = SlotSet::singleton(usize::from(out_slot));
    while !frontier.is_empty() {
        let dst = frontier.0.trailing_zeros() as usize;
        frontier.remove(dst);
        if on_audio_chain.contains(dst) {
            continue;
        }
        on_audio_chain.insert(dst);
        frontier = frontier.union(audio_in[dst].without(on_audio_chain));
    }

    let slot_bypassed = |slot: usize| -> bool {
        modules
            .get(usize::from(ops[slot].module_index))
            .is_some_and(|m| m.bypassed)
    };

    // The envelopes that decide when a voice is over: each note-triggered one (no
    // external trigger cable) not passed by that opens an amplifier or the output the
    // sound goes through, itself not passed by.
    let mut lifetime_env_set = SlotSet::EMPTY;
    for c in &compiled_cables {
        let dst = usize::from(c.to_slot);
        let src = usize::from(c.from_slot);
        if c.to_port == InPort::Cv
            && on_audio_chain.contains(dst)
            && !slot_bypassed(dst)
            && !slot_bypassed(src)
            && !has_trig_in.contains(src)
            && matches!(ops[dst].kind, ModuleKindTag::Vca | ModuleKindTag::Out)
            && ops[src].kind == ModuleKindTag::Env
        {
            lifetime_env_set.insert(src);
        }
    }
    let lifetime_envs: Vec<u8> = lifetime_env_set.iter().map(|slot| slot as u8).collect();

    let mut env_gates = SlotSet::EMPTY;
    for slot in on_audio_chain {
        if !slot_bypassed(slot)
            && matches!(ops[slot].kind, ModuleKindTag::Vca | ModuleKindTag::Out)
            && cv_in[slot].intersects(lifetime_env_set)
        {
            env_gates.insert(slot);
        }
    }

    // Whether a module's level is opened by those envelopes and nothing else. Once they
    // have finished, what is behind such a module is not heard and must not keep the
    // voice alive.
    let slot_cv_strictly_lifetime = |slot: usize| -> bool {
        if !env_gates.contains(slot) {
            return false;
        }
        let mut saw_cv = false;
        for c in arriving(slot) {
            if c.to_port == InPort::Cv {
                if slot_bypassed(usize::from(c.from_slot)) {
                    continue;
                }
                saw_cv = true;
                if !lifetime_env_set.contains(usize::from(c.from_slot)) {
                    return false;
                }
            }
        }
        saw_cv
    };

    let mut is_env_gated_vca = vec![false; n];
    for slot in 0..n {
        if on_audio_chain.contains(slot)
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
        audio_in,
        cv_in,
        out_slot,
        lifetime_envs: Inline::of(0, lifetime_envs),
        lifetime_env_set,
        env_gates,
        out_env_gated,
        env_gated_vcas: Inline::of(0, env_gated_vcas),
        post_gate_tail_slots: Inline::of(0, post_gate_tail_slots),
        sampler_slots: Inline::of(0, sampler_slots),
    }
}

#[cfg(test)]
mod tests {
    use super::{CompiledGraph, SlotSet};
    use crate::control::InstrumentParam;
    use crate::instrument::{
        Cable, Graph, InPort, Instrument, LoFiModule, Module, ModuleKind, ModuleKindTag,
        MAX_MODULES_PER_ZONE,
    };
    use cadence_id::ModuleId;
    use cadence_notation::name;

    fn compiled(modules: &[(ModuleId, ModuleKindTag)], cables: Vec<Cable>) -> CompiledGraph {
        let modules = modules
            .iter()
            .map(|&(id, tag)| Module::new(id, name!("Part"), tag.default_kind()))
            .collect();
        Graph::new(modules, cables).unwrap().compiled().clone()
    }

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

    #[test]
    fn a_slot_set_tracks_places_in_order_and_ignores_places_past_the_limit() {
        let mut set = SlotSet::EMPTY;
        assert!(set.is_empty());
        set.insert(5);
        set.insert(2);
        set.insert(MAX_MODULES_PER_ZONE - 1);
        set.insert(MAX_MODULES_PER_ZONE);
        set.insert(99);
        assert_eq!(set.len(), 3);
        assert!(set.contains(2) && set.contains(5) && !set.contains(MAX_MODULES_PER_ZONE));
        assert_eq!(
            set.iter().collect::<Vec<_>>(),
            [2, 5, MAX_MODULES_PER_ZONE - 1]
        );
        set.remove(5);
        assert_eq!(
            set.iter().collect::<Vec<_>>(),
            [2, MAX_MODULES_PER_ZONE - 1]
        );
    }

    #[test]
    fn sealed_gates_and_reachability_follow_live_open_amplifiers_and_parallel_paths() {
        use ModuleKindTag::{Env, Lfo, Out, Resonator, Vca, Vco};

        // Two amplifiers in series around a resonator: Vco -> Vca1(Env1) -> Res -> Vca2(Env2) -> Out.
        let series = compiled(
            &[
                (m!(1), Vco),
                (m!(2), Vca),
                (m!(3), Env),
                (m!(4), Resonator),
                (m!(5), Vca),
                (m!(6), Env),
                (m!(7), Out),
            ],
            vec![
                Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                Cable::new(c!(2), m!(3), m!(2), InPort::Cv, 1.0),
                Cable::new(c!(3), m!(2), m!(4), InPort::In, 1.0),
                Cable::new(c!(4), m!(4), m!(5), InPort::In, 1.0),
                Cable::new(c!(5), m!(6), m!(5), InPort::Cv, 1.0),
                Cable::new(c!(6), m!(5), m!(7), InPort::In, 1.0),
            ],
        );
        let slot = |id| series.slot_for_module(id).unwrap();
        let (vco, vca1, res, vca2, out) = (
            slot(m!(1)),
            slot(m!(2)),
            slot(m!(4)),
            slot(m!(5)),
            slot(m!(7)),
        );
        assert!(series.env_gates().contains(vca1) && series.env_gates().contains(vca2));

        // When both amplifiers seal, only Out is reachable.
        let sealed_both = series.sealed_gates(series.lifetime_env_set(), SlotSet::EMPTY);
        assert!(sealed_both.contains(vca1) && sealed_both.contains(vca2));
        let reached = series.audible_without(sealed_both);
        assert_eq!(reached, SlotSet::singleton(out));

        // When the outer amplifier is held open (non-zero bias or live bypass), the resonator
        // still reaches Out while the sealed inner amplifier still blocks the oscillator.
        let sealed_inner = series.sealed_gates(series.lifetime_env_set(), SlotSet::singleton(vca2));
        assert!(sealed_inner.contains(vca1) && !sealed_inner.contains(vca2));
        let reached = series.audible_without(sealed_inner);
        assert!(reached.contains(out) && reached.contains(vca2) && reached.contains(res));
        assert!(!reached.contains(vca1) && !reached.contains(vco));

        // When both amplifiers are held open, the oscillator reaches Out.
        let sealed_none = series.sealed_gates(
            series.lifetime_env_set(),
            SlotSet::singleton(vca1).union(SlotSet::singleton(vca2)),
        );
        assert!(sealed_none.is_empty());
        assert!(series.audible_without(sealed_none).contains(vco));

        // A parallel un-gated oscillator beside a sealed VCA still reaches Out.
        let parallel = compiled(
            &[
                (m!(1), Vco),
                (m!(2), Vca),
                (m!(3), Env),
                (m!(4), Vco),
                (m!(5), Out),
            ],
            vec![
                Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                Cable::new(c!(2), m!(3), m!(2), InPort::Cv, 1.0),
                Cable::new(c!(3), m!(2), m!(5), InPort::In, 1.0),
                Cable::new(c!(4), m!(4), m!(5), InPort::In, 1.0),
            ],
        );
        let p_sealed = parallel.sealed_gates(parallel.lifetime_env_set(), SlotSet::EMPTY);
        let p_reached = parallel.audible_without(p_sealed);
        assert!(!p_reached.contains(parallel.slot_for_module(m!(1)).unwrap()));
        assert!(p_reached.contains(parallel.slot_for_module(m!(4)).unwrap()));

        // An envelope driven by an external trigger input does not decide voice lifetime.
        let clocked = compiled(
            &[
                (m!(1), Vco),
                (m!(2), Lfo),
                (m!(3), Env),
                (m!(4), Vca),
                (m!(5), Out),
            ],
            vec![
                Cable::new(c!(1), m!(2), m!(3), InPort::TrigIn, 1.0),
                Cable::new(c!(2), m!(1), m!(4), InPort::In, 1.0),
                Cable::new(c!(3), m!(3), m!(4), InPort::Cv, 1.0),
                Cable::new(c!(4), m!(4), m!(5), InPort::In, 1.0),
            ],
        );
        assert!(clocked.lifetime_envs().is_empty());
        assert!(clocked.env_gates().is_empty());

        // An LFO also opening a VCA prevents it from sealing unless that LFO is silent.
        let mixed = compiled(
            &[
                (m!(1), Vco),
                (m!(2), Vca),
                (m!(3), Env),
                (m!(4), Lfo),
                (m!(5), Out),
            ],
            vec![
                Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
                Cable::new(c!(2), m!(3), m!(2), InPort::Cv, 1.0),
                Cable::new(c!(3), m!(4), m!(2), InPort::Cv, 0.5),
                Cable::new(c!(4), m!(2), m!(5), InPort::In, 1.0),
            ],
        );
        let lfo_slot = mixed.slot_for_module(m!(4)).unwrap();
        let vca_slot = mixed.slot_for_module(m!(2)).unwrap();
        assert!(mixed
            .sealed_gates(mixed.lifetime_env_set(), SlotSet::EMPTY)
            .is_empty());
        let with_silent_lfo = mixed.sealed_gates(
            mixed.lifetime_env_set().union(SlotSet::singleton(lfo_slot)),
            SlotSet::EMPTY,
        );
        assert_eq!(with_silent_lfo, SlotSet::singleton(vca_slot));

        // When Out itself is sealed, nothing can reach it.
        let out_gated = compiled(
            &[(m!(1), Vco), (m!(2), Env), (m!(3), Out)],
            vec![
                Cable::new(c!(1), m!(1), m!(3), InPort::In, 1.0),
                Cable::new(c!(2), m!(2), m!(3), InPort::Cv, 1.0),
            ],
        );
        let out_sealed = out_gated.sealed_gates(out_gated.lifetime_env_set(), SlotSet::EMPTY);
        assert_eq!(out_sealed, SlotSet::singleton(out_gated.out_slot()));
        assert!(out_gated.audible_without(out_sealed).is_empty());
    }
}
