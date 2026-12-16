//! Resolve mute and solo once per score adoption. A return can restrict the
//! effects in the mix without taking an explicitly soloed source off Master.
use super::{RackPlan, RackSlotRole, MASTER};
use cadence_core::mixer::{LiveFlags, RackRef, MAX_RACKS, MAX_RACK_SLOTS};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Selection(u32);

impl Selection {
    fn resolve(racks: &[RackPlan], flags: &LiveFlags) -> Self {
        let mut enabled = [false; MAX_RACK_SLOTS];
        enabled[MASTER] = !flags.rack_muted(RackRef::Master);
        let mut solo = [false; MAX_RACKS];
        let mut source_solo = false;
        let mut return_solo = false;

        for (slot, plan) in racks.iter().enumerate().take(MAX_RACKS) {
            let Some(rack) = plan.rack else { continue };
            enabled[slot] = !flags.rack_muted(rack);
            solo[slot] = flags.rack_solo(rack);
            match plan.role {
                RackSlotRole::Voice | RackSlotRole::Bus => source_solo |= solo[slot],
                RackSlotRole::Return => return_solo |= solo[slot] && enabled[slot],
                RackSlotRole::Inactive | RackSlotRole::Master => {}
            }
        }

        // A soloed bus keeps all its inputs. A soloed input also needs its
        // output buses, but that must not open their other inputs.
        let mut selected = solo;
        for (slot, plan) in racks.iter().enumerate().take(MAX_RACKS) {
            if !plan.role.is_bus_source() {
                continue;
            }
            let mut next = plan.output_rack_index();
            for _ in 0..MAX_RACKS {
                let Some(bus) = next else { break };
                let Some(parent) = racks.get(bus).filter(|p| p.role == RackSlotRole::Bus) else {
                    break;
                };
                enabled[slot] &= enabled[bus];
                selected[slot] |= solo[bus];
                selected[bus] |= solo[slot];
                next = parent.output_rack_index();
            }
        }
        for (slot, plan) in racks.iter().enumerate().take(MAX_RACKS) {
            enabled[slot] &= match plan.role {
                RackSlotRole::Voice | RackSlotRole::Bus => !source_solo || selected[slot],
                RackSlotRole::Return => !return_solo || solo[slot],
                RackSlotRole::Inactive | RackSlotRole::Master => false,
            };
        }

        let mut bits = 0;
        for (slot, active) in enabled.into_iter().enumerate() {
            if active {
                bits |= 1 << slot;
            }
        }
        if source_solo || !return_solo {
            bits |= 1 << DIRECT;
        }
        Self(bits)
    }

    fn enabled(self, slot: usize) -> bool {
        self.0 & (1 << slot) != 0
    }
}

// One bit per rack and one for the direct mix at Master's input.
const DIRECT: usize = MAX_RACK_SLOTS;
const _: () = assert!(DIRECT < u32::BITS as usize);
const _: () = assert!(super::AUDIO_SUB_BLOCK_FRAMES <= u64::BITS as usize);

/// Keep the selection that belongs to each frame still travelling through
/// the parallel paths. Multiple gestures can land within one lookahead.
pub(super) struct SoloRouting {
    current: Selection,
    history: Box<[Selection]>,
    write: usize,
    latency: usize,
    steady: usize,
}

impl SoloRouting {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            current: Selection::default(),
            history: vec![Selection::default(); capacity].into_boxed_slice(),
            write: 0,
            latency: 0,
            steady: 0,
        }
    }

    pub(super) fn adopt(
        &mut self,
        racks: &[RackPlan],
        previous: &[RackPlan],
        flags: &LiveFlags,
        latency: usize,
        boundary: bool,
    ) {
        let next = Selection::resolve(racks, flags);
        if boundary || latency != self.latency {
            self.latency = latency.min(self.history.len());
            self.current = next;
            self.reset();
            return;
        }

        // A reused slot has no claim on its predecessor's decisions. Keep
        // the direct mix and unchanged paths in flight across graph edits.
        let mut replaced = 0u32;
        for (slot, (plan, old)) in racks.iter().zip(previous).enumerate() {
            if plan.rack != old.rack
                || plan.input_latency != old.input_latency
                || plan.output_latency != old.output_latency
            {
                replaced |= 1 << slot;
            }
        }
        if replaced != 0 {
            for choice in &mut self.history[..self.latency] {
                choice.0 = (choice.0 & !replaced) | (next.0 & replaced);
            }
        }
        if self.current != next {
            self.current = next;
            self.steady = 0;
        }
    }

    pub(super) fn reset(&mut self) {
        self.history[..self.latency].fill(self.current);
        self.steady = self.latency;
        self.write = 0;
    }

    pub(super) fn advance(&mut self, frames: usize) {
        if self.steady == self.latency {
            return;
        }
        let count = frames.min(self.latency - self.steady);
        let first = count.min(self.latency - self.write);
        self.history[self.write..self.write + first].fill(self.current);
        self.history[..count - first].fill(self.current);
        self.write += count;
        if self.write >= self.latency {
            self.write -= self.latency;
        }
        self.steady += count;
    }

    pub(super) fn enabled(&self, slot: usize) -> bool {
        self.current.enabled(slot)
    }

    pub(super) fn direct_to_master(&self) -> bool {
        self.enabled(DIRECT)
    }

    pub(super) fn direct_gate(&self, frames: usize) -> Gate {
        self.gate(DIRECT, self.latency, frames)
    }

    fn gate(&self, slot: usize, delay: usize, frames: usize) -> Gate {
        let delay = delay.min(self.latency);
        if delay <= self.steady {
            return if self.enabled(slot) {
                Gate::OPEN
            } else {
                Gate::CLOSED
            };
        }
        let mut mask = 0;
        for i in 0..frames {
            let selected = if i >= delay {
                self.current
            } else {
                let index = self.write + self.latency - (delay - i);
                self.history[if index >= self.latency {
                    index - self.latency
                } else {
                    index
                }]
            };
            if selected.enabled(slot) {
                mask |= 1 << i;
            }
        }
        Gate(mask)
    }

    pub(super) fn chain(&self, slot: usize, plan: &RackPlan, frames: usize) -> ChainGates {
        ChainGates {
            input: self.gate(slot, plan.input_latency, frames),
            output: self.gate(slot, plan.output_latency, frames),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Gate(u64);

impl Gate {
    pub(super) const OPEN: Self = Self(u64::MAX);
    const CLOSED: Self = Self(0);

    pub(super) fn closed(self) -> bool {
        self.0 == 0
    }

    pub(super) fn apply(self, audio: &mut [[f32; 2]]) {
        if self.0 != Self::OPEN.0 {
            for (i, sample) in audio.iter_mut().enumerate() {
                if self.0 & (1 << i) == 0 {
                    *sample = [0.0; 2];
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ChainGates {
    input: Gate,
    output: Gate,
}

impl ChainGates {
    pub(super) const OPEN: Self = Self {
        input: Gate::OPEN,
        output: Gate::OPEN,
    };

    pub(super) fn closed(self) -> bool {
        self.input.closed() && self.output.closed()
    }

    pub(super) fn before(self, block: &mut [[f32; 2]]) {
        self.input.apply(block);
    }
    pub(super) fn after(self, block: &mut [[f32; 2]]) {
        self.output.apply(block);
    }
}
