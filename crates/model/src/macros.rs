//! Macros: the eight knobs of a song, each turning whatever is bound to it.

use crate::address::{Address, Target};
use cadence_dsp::finite::sanitize_unit;
use cadence_notation::name::Name;
use cadence_notation::spec::{Refusal, Spec};
use std::collections::HashSet;

/// The most targets one macro turns.
pub const MAX_BINDINGS: usize = 16;

pub type MacroName = Name<32>;

/// One of the eight places a song has for a macro.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MacroSlot(u8);

impl MacroSlot {
    /// How many macros a song has room for.
    pub const COUNT: usize = 8;

    pub const ALL: [Self; Self::COUNT] = [
        Self(0),
        Self(1),
        Self(2),
        Self(3),
        Self(4),
        Self(5),
        Self(6),
        Self(7),
    ];

    /// The slot with a number, from 1 to 8.
    pub const fn new(number: u8) -> Option<Self> {
        if number >= 1 && number as usize <= Self::COUNT {
            Some(Self(number - 1))
        } else {
            None
        }
    }

    /// Its number, from 1 to 8.
    pub const fn number(self) -> u8 {
        self.0 + 1
    }

    const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Why a target was not bound to a macro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unbindable {
    /// The target is a macro. A macro turns parameters, not macros.
    Macro,
    /// An end of the sweep lies off the target's dial.
    OffTheDial,
}

/// How one target follows a macro: at `from` along its dial with the macro at rest, at
/// `to` with the macro turned all the way. `from` past `to` turns the target the other
/// way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Binding {
    target: Target,
    from: f32,
    to: f32,
}

impl Binding {
    /// A binding whose ends are places along the target's dial, from `0.0` to `1.0`.
    pub fn new(target: Target, from: f32, to: f32) -> Result<Self, Unbindable> {
        if matches!(target, Target::Param(Address::Macro(_))) {
            return Err(Unbindable::Macro);
        }
        if ![from, to].iter().all(|end| (0.0..=1.0).contains(end)) {
            return Err(Unbindable::OffTheDial);
        }
        Ok(Self { target, from, to })
    }

    pub fn target(&self) -> Target {
        self.target
    }

    pub fn from(&self) -> f32 {
        self.from
    }

    pub fn to(&self) -> f32 {
        self.to
    }

    /// Where along its dial the target is with the macro turned to `turned`: `from`
    /// with the macro all the way down and `to` all the way up, each exactly as it was
    /// given, a zero of either sign included, and between them in proportion. Between the ends it is `from` moved on by the share turned of
    /// the way to `to`, so it moves only towards `to` as the macro is turned up, since
    /// each step of the sum rounds the same way at every turn, and not at all where the
    /// two ends are one. Short of all the way up the share is below one, so the way
    /// moved falls at least half a unit in the last place short of the way to `to` as
    /// that is rounded, which is itself at most half a unit long: it never passes `to`,
    /// and is on the dial however the macro is turned.
    pub fn at(&self, turned: f32) -> f32 {
        let turned = sanitize_unit(turned);
        if turned <= 0.0 {
            return self.from;
        }
        if turned >= 1.0 {
            return self.to;
        }
        self.from + (self.to - self.from) * turned
    }

    /// Whether the target moves down as the macro is turned up.
    pub fn is_inverted(&self) -> bool {
        self.from > self.to
    }
}

/// Why a change to a song's macros was not made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// The slot holds no macro.
    Empty,
    /// The slot holds a macro already.
    Taken,
    /// The macro turns [`MAX_BINDINGS`] targets already.
    Full,
    /// Another macro turns the target. One knob turns a target.
    Turned { target: Target, by: MacroSlot },
    /// The macro does not turn the target it was to let go.
    NotBound(Target),
    /// A place to turn the macro to that lies off its dial.
    Value(Refusal),
}

/// One change to a song's macros.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Puts a macro in an empty slot.
    Add {
        slot: MacroSlot,
        held: Macro,
    },
    /// Empties a slot.
    Remove(MacroSlot),
    Rename {
        slot: MacroSlot,
        name: MacroName,
    },
    /// Binds a target to the macro in a slot, in place of the binding the target
    /// already has there.
    Bind {
        slot: MacroSlot,
        binding: Binding,
    },
    /// Has the macro in a slot let a target go.
    Unbind {
        slot: MacroSlot,
        target: Target,
    },
    /// Turns the macro in a slot to a value [`Macro::VALUE`] accepts.
    Turn {
        slot: MacroSlot,
        value: f32,
    },
}

/// A macro: a knob with a name, how far it is turned, and what it turns. No target is
/// bound twice. What it turns is bound through the song's [`Macros`], which see that no
/// other macro turns it.
#[derive(Clone, Debug, PartialEq)]
pub struct Macro {
    pub name: MacroName,
    value: f32,
    bindings: Vec<Binding>,
}

impl Macro {
    /// How far a macro may be turned.
    pub const VALUE: Spec<'static> = Spec::SHARE;

    /// A macro at rest that turns nothing.
    pub fn new(name: MacroName) -> Self {
        Self {
            name,
            value: 0.0,
            bindings: Vec::new(),
        }
    }

    /// How far it is turned.
    pub fn value(&self) -> f32 {
        self.value
    }

    /// The same macro turned to a value [`Macro::VALUE`] accepts.
    pub fn turned(mut self, value: f32) -> Result<Self, Refusal> {
        self.turn(value)?;
        Ok(self)
    }

    fn turn(&mut self, value: f32) -> Result<(), Refusal> {
        self.value = Self::VALUE.check(value)?;
        Ok(())
    }

    /// What it turns, in the order each was first bound.
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// How a target follows it, when the target is bound.
    pub fn binding(&self, target: Target) -> Option<&Binding> {
        self.bindings.iter().find(|held| held.target == target)
    }

    fn bind(&mut self, binding: Binding) -> Result<(), Refused> {
        let held = self
            .bindings
            .iter()
            .position(|held| held.target == binding.target);
        match held {
            Some(at) => self.bindings[at] = binding,
            None if self.bindings.len() >= MAX_BINDINGS => return Err(Refused::Full),
            None => self.bindings.push(binding),
        }
        Ok(())
    }

    fn unbind(&mut self, target: Target) -> Option<Binding> {
        let at = self
            .bindings
            .iter()
            .position(|held| held.target == target)?;
        Some(self.bindings.remove(at))
    }
}

/// The macros of a song, at most one a slot. No target is turned by two of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Macros {
    slots: [Option<Macro>; MacroSlot::COUNT],
}

impl Macros {
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// The macros there are, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (MacroSlot, &Macro)> + '_ {
        let filled = MacroSlot::ALL.into_iter().zip(&self.slots);
        filled.filter_map(|(slot, held)| Some((slot, held.as_ref()?)))
    }

    pub fn get(&self, slot: MacroSlot) -> Option<&Macro> {
        self.slots[slot.index()].as_ref()
    }

    /// The macro that turns a target, when one does.
    pub fn turning(&self, target: Target) -> Option<MacroSlot> {
        let mut held = self.iter();
        held.find_map(|(slot, held)| held.binding(target).map(|_| slot))
    }

    /// What keeps a macro from turning these targets from a slot: another that turns
    /// one of them.
    fn turned_elsewhere<'a>(
        &self,
        slot: MacroSlot,
        targets: impl IntoIterator<Item = &'a Binding>,
    ) -> Result<(), Refused> {
        let taken = targets.into_iter().find_map(|binding| {
            let target = binding.target;
            let by = self.turning(target).filter(|by| *by != slot)?;
            Some(Refused::Turned { target, by })
        });
        taken.map_or(Ok(()), Err)
    }

    fn held_mut(&mut self, slot: MacroSlot) -> Result<&mut Macro, Refused> {
        self.slots[slot.index()].as_mut().ok_or(Refused::Empty)
    }

    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Refused> {
        match edit {
            Edit::Add { slot, held } => {
                if self.get(slot).is_some() {
                    return Err(Refused::Taken);
                }
                self.turned_elsewhere(slot, &held.bindings)?;
                self.slots[slot.index()] = Some(held);
            }
            Edit::Remove(slot) => {
                self.slots[slot.index()].take().ok_or(Refused::Empty)?;
            }
            Edit::Rename { slot, name } => self.held_mut(slot)?.name = name,
            Edit::Bind { slot, binding } => {
                self.turned_elsewhere(slot, [&binding])?;
                self.held_mut(slot)?.bind(binding)?;
            }
            Edit::Unbind { slot, target } => {
                let let_go = self.held_mut(slot)?.unbind(target);
                let_go.ok_or(Refused::NotBound(target))?;
            }
            Edit::Turn { slot, value } => {
                let held = self.held_mut(slot)?;
                held.turn(value).map_err(Refused::Value)?;
            }
        }
        Ok(())
    }

    /// Has no macro turn any of the targets in `gone`.
    pub(crate) fn forget(&mut self, gone: &HashSet<Target>) {
        for held in self.slots.iter_mut().flatten() {
            held.bindings
                .retain(|binding| !gone.contains(&binding.target));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::context::ConductorParam;
    use cadence_notation::name;

    const TEMPO: Target = Target::Param(Address::Song(ConductorParam::Tempo));
    const FEEL: Target = Target::Param(Address::Song(ConductorParam::Feel));

    #[test]
    fn a_slot_is_one_of_eight() {
        assert_eq!(MacroSlot::new(0), None);
        assert_eq!(MacroSlot::new(9), None);
        let numbers: Vec<_> = MacroSlot::ALL.iter().map(|slot| slot.number()).collect();
        assert_eq!(numbers, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(MacroSlot::ALL
            .iter()
            .all(|slot| MacroSlot::new(slot.number()) == Some(*slot)));
    }

    #[test]
    fn a_binding_moves_its_target_one_way_only_and_not_at_all_where_its_ends_are_one() {
        // Ends that no float holds exactly, ends a unit in the last place apart, and ends
        // that are one; turns dense at the bottom, across the dial, and every float in
        // the last stretch below the top.
        let pairs = [
            (0.7, 0.7),
            (0.1, 0.7),
            (0.7, 0.1),
            (0.3, 1.0 / 3.0),
            (1.0 / 3.0, 0.3),
            (0.3, f32::from_bits(0.3_f32.to_bits() + 1)),
            (0.0, 0.999_999_9),
            (0.999_999_9, 0.0),
            (f32::MIN_POSITIVE, 1.0),
            (0.2, 0.9),
            (0.9, 0.2),
            (0.0, 0.0),
            (1.0, 1.0),
        ];
        let low = (0..4096).map(|bits| f32::from_bits(bits << 12));
        let across = (0..=65_536).map(|step| step as f32 / 65_536.0);
        let high = (1..=1 << 14).map(|below| f32::from_bits(1.0_f32.to_bits() - below));
        let mut turns: Vec<f32> = low.chain(across).chain(high).collect();
        turns.sort_by(f32::total_cmp);
        for (from, to) in pairs {
            let swept = Binding::new(TEMPO, from, to).unwrap();
            assert_eq!([swept.at(0.0), swept.at(1.0)], [from, to], "{from} to {to}");
            let at: Vec<f32> = turns.iter().map(|turned| swept.at(*turned)).collect();
            let (lower, upper) = (from.min(to), from.max(to));
            assert!(
                at.iter().all(|at| (lower..=upper).contains(at)),
                "{from} to {to}"
            );
            let onward = |pair: &[f32]| match swept.is_inverted() {
                true => pair[1] <= pair[0],
                false => pair[1] >= pair[0],
            };
            assert!(at.windows(2).all(onward), "{from} to {to}");
            if from == to {
                assert!(at.iter().all(|at| *at == from), "{from}");
            }
        }
    }

    #[test]
    fn a_binding_sweeps_its_target_either_way_along_the_dial() {
        let up = Binding::new(TEMPO, 0.25, 0.75).unwrap();
        assert!(!up.is_inverted());
        assert_eq!([up.at(0.0), up.at(0.5), up.at(1.0)], [0.25, 0.5, 0.75]);
        let down = Binding::new(TEMPO, 0.875, 0.125).unwrap();
        assert!(down.is_inverted());
        assert_eq!(
            [down.at(0.0), down.at(0.5), down.at(1.0)],
            [0.875, 0.5, 0.125]
        );
        // A macro is turned no further than its ends.
        assert_eq!(
            [up.at(-1.0), up.at(2.0), up.at(f32::NAN)],
            [0.25, 0.75, 0.25]
        );
        // Each end is where the binding says, however its ends fall between the
        // numbers a float holds, and every turn between them is on the dial.
        let ends = [0.0, 0.1, 0.2, 0.3, 1.0 / 3.0, 0.7, 0.9, 0.999_999_9, 1.0];
        let turns = (0..=4096).map(|step| step as f32 / 4096.0);
        let turns: Vec<f32> = turns
            .chain([f32::MIN_POSITIVE, 1.0 - f32::EPSILON])
            .collect();
        for from in ends {
            for to in ends {
                let swept = Binding::new(TEMPO, from, to).unwrap();
                assert_eq!([swept.at(0.0), swept.at(1.0)], [from, to], "{from} to {to}");
                let on_the_dial = |turned: &f32| (0.0..=1.0).contains(&swept.at(*turned));
                assert!(turns.iter().all(on_the_dial), "{from} to {to}");
            }
        }

        // An end given as a zero below nought is where the binding puts its target, bit
        // for bit, at its end of the sweep.
        let bits = |at: f32| at.to_bits();
        for (from, to) in [
            (-0.0, 0.5),
            (0.5, -0.0),
            (-0.0, 0.0),
            (0.0, -0.0),
            (-0.0, -0.0),
        ] {
            let swept = Binding::new(TEMPO, from, to).unwrap();
            let ends = [swept.at(0.0), swept.at(-0.0), swept.at(1.0)];
            assert_eq!(ends.map(bits), [from, from, to].map(bits), "{from} to {to}");
        }

        assert_eq!(Binding::new(TEMPO, -0.1, 1.0), Err(Unbindable::OffTheDial));
        assert_eq!(
            Binding::new(TEMPO, 0.0, f32::NAN),
            Err(Unbindable::OffTheDial)
        );
        let knob = Target::Param(Address::Macro(MacroSlot::ALL[0]));
        assert_eq!(Binding::new(knob, 0.0, 1.0), Err(Unbindable::Macro));
    }

    fn sweep(target: Target) -> Binding {
        Binding::new(target, 0.0, 1.0).unwrap()
    }

    fn knob(name: MacroName) -> Macro {
        Macro::new(name)
    }

    fn bind(slot: MacroSlot, binding: Binding) -> Edit {
        Edit::Bind { slot, binding }
    }

    #[test]
    fn a_macro_holds_the_value_its_specification_holds() {
        let turned = knob(name!("Sweep")).turned(-0.0).unwrap();
        assert_eq!(turned.value().to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn a_macro_is_turned_within_its_range() {
        let [first, second, ..] = MacroSlot::ALL;
        let mut macros = Macros::default();
        let held = knob(name!("Sweep")).turned(0.25).unwrap();
        assert!(knob(name!("Sweep")).turned(1.5).is_err());
        assert_eq!(macros.apply(Edit::Add { slot: first, held }), Ok(()));
        assert_eq!(macros.get(first).map(Macro::value), Some(0.25));
        let turn = |value| Edit::Turn { slot: first, value };
        assert_eq!(macros.apply(turn(0.75)), Ok(()));
        for off in [1.5, -0.1, f32::NAN] {
            assert!(matches!(macros.apply(turn(off)), Err(Refused::Value(_))));
        }
        assert_eq!(macros.get(first).map(Macro::value), Some(0.75));
        let elsewhere = Edit::Turn {
            slot: second,
            value: 0.5,
        };
        assert_eq!(macros.apply(elsewhere), Err(Refused::Empty));
    }

    #[test]
    fn a_target_is_turned_by_one_macro_and_bound_to_it_once() {
        let [first, second, third, ..] = MacroSlot::ALL;
        let mut macros = Macros::default();
        assert!(macros.is_empty());
        assert_eq!(macros.apply(bind(first, sweep(TEMPO))), Err(Refused::Empty));
        let add = |slot, name| Edit::Add {
            slot,
            held: knob(name),
        };
        assert_eq!(macros.apply(add(first, name!("Sweep"))), Ok(()));
        assert_eq!(macros.apply(add(second, name!("Filter"))), Ok(()));
        assert_eq!(
            macros.apply(add(first, name!("Again"))),
            Err(Refused::Taken)
        );

        macros.apply(bind(first, sweep(TEMPO))).unwrap();
        macros.apply(bind(first, sweep(FEEL))).unwrap();
        let down = Binding::new(TEMPO, 1.0, 0.0).unwrap();
        macros.apply(bind(first, down)).unwrap();
        let held = macros.get(first).unwrap();
        assert_eq!(held.bindings().len(), 2);
        assert!(held.binding(TEMPO).unwrap().is_inverted());
        assert_eq!(macros.turning(TEMPO), Some(first));
        let turned = Refused::Turned {
            target: TEMPO,
            by: first,
        };
        assert_eq!(macros.apply(bind(second, sweep(TEMPO))), Err(turned));

        // A target let go may be turned by another macro, and is let go once.
        let let_go = |slot| Edit::Unbind {
            slot,
            target: TEMPO,
        };
        assert_eq!(macros.apply(let_go(first)), Ok(()));
        assert_eq!(macros.apply(let_go(first)), Err(Refused::NotBound(TEMPO)));
        assert_eq!(macros.apply(let_go(third)), Err(Refused::Empty));
        macros.apply(bind(second, sweep(TEMPO))).unwrap();
        assert_eq!(macros.turning(TEMPO), Some(second));

        // A macro that comes with what it turns is held to the same rule.
        let taken = macros.get(second).unwrap().clone();
        assert_eq!(macros.apply(Edit::Remove(second)), Ok(()));
        assert_eq!(macros.apply(Edit::Remove(second)), Err(Refused::Empty));
        assert_eq!(macros.turning(TEMPO), None);
        macros.apply(bind(first, sweep(TEMPO))).unwrap();
        let before = macros.clone();
        let third_too = Edit::Add {
            slot: third,
            held: taken,
        };
        assert_eq!(macros.apply(third_too), Err(turned));
        assert_eq!(macros, before);

        let rename = |slot| Edit::Rename {
            slot,
            name: name!("Rise"),
        };
        assert_eq!(macros.apply(rename(first)), Ok(()));
        assert_eq!(macros.apply(rename(third)), Err(Refused::Empty));
        assert_eq!(macros.get(first).unwrap().name.as_str(), "Rise");
        macros.forget(&HashSet::from([FEEL, TEMPO]));
        assert!(macros.get(first).unwrap().bindings().is_empty());
    }

    #[test]
    fn a_macro_turns_only_so_many_targets() {
        let slot = MacroSlot::ALL[0];
        let setting = |node: u64| {
            let target = Target::Param(Address::Node {
                node: cadence_id::NodeId::new(node).unwrap(),
                param: crate::material::transform::NodeParam::Transpose,
            });
            sweep(target)
        };
        let mut macros = Macros::default();
        let wide = Edit::Add {
            slot,
            held: knob(name!("Wide")),
        };
        macros.apply(wide).unwrap();
        for node in 1..=MAX_BINDINGS as u64 {
            macros.apply(bind(slot, setting(node))).unwrap();
        }
        assert_eq!(macros.apply(bind(slot, setting(99))), Err(Refused::Full));
        assert_eq!(macros.apply(bind(slot, setting(1))), Ok(()));
    }
}
