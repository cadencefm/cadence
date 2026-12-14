//! Macros: the eight knobs of a song, each turning whatever is bound to it.

use crate::address::{Address, Target};
use cadence_dsp::math::sanitize_unit;
use cadence_notation::name::Name;
use cadence_notation::spec::{Refusal, Spec};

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

    /// Where along its dial the target is with the macro turned to `turned`.
    pub fn at(&self, turned: f32) -> f32 {
        let along = self.from + (self.to - self.from) * sanitize_unit(turned);
        along.clamp(0.0, 1.0)
    }

    /// Whether the target moves down as the macro is turned up.
    pub fn is_inverted(&self) -> bool {
        self.from > self.to
    }
}

/// Why a macro did not take a binding, or a slot a macro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The slot holds no macro.
    Empty,
    /// The macro turns [`MAX_BINDINGS`] targets already.
    Full,
    /// Another macro turns the target. One knob turns a target.
    Turned { target: Target, by: MacroSlot },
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

    /// Turns it to a value [`Macro::VALUE`] accepts.
    pub fn set_value(&mut self, value: f32) -> Result<(), Refusal> {
        Self::VALUE.check(value)?;
        self.value = value;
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

    /// Lets a target go.
    pub fn unbind(&mut self, target: Target) -> Option<Binding> {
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

    /// A macro, to turn, to rename, or to have let a target go.
    pub fn get_mut(&mut self, slot: MacroSlot) -> Option<&mut Macro> {
        self.slots[slot.index()].as_mut()
    }

    /// The macro that turns a target, when one does.
    pub fn turning(&self, target: Target) -> Option<MacroSlot> {
        let mut held = self.iter();
        held.find_map(|(slot, held)| held.binding(target).map(|_| slot))
    }

    /// Binds a target to the macro in a slot, in place of the binding it already has
    /// there.
    pub fn bind(&mut self, slot: MacroSlot, binding: Binding) -> Result<(), Refused> {
        let target = binding.target;
        if let Some(by) = self.turning(target).filter(|by| *by != slot) {
            return Err(Refused::Turned { target, by });
        }
        self.get_mut(slot).ok_or(Refused::Empty)?.bind(binding)
    }

    /// Puts a macro in a slot or empties the slot, giving back what was there.
    pub fn set(&mut self, slot: MacroSlot, held: Option<Macro>) -> Result<Option<Macro>, Refused> {
        let bound = held.iter().flat_map(|held| &held.bindings);
        let turned = bound.into_iter().find_map(|binding| {
            let by = self.turning(binding.target).filter(|by| *by != slot)?;
            let target = binding.target;
            Some(Refused::Turned { target, by })
        });
        match turned {
            Some(refused) => Err(refused),
            None => Ok(std::mem::replace(&mut self.slots[slot.index()], held)),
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

    #[test]
    fn a_macro_is_turned_within_its_range() {
        let mut knob = Macro::new(name!("Sweep"));
        assert_eq!(knob.value(), 0.0);
        knob.set_value(0.75).unwrap();
        assert!(knob.set_value(1.5).is_err());
        assert!(knob.set_value(f32::NAN).is_err());
        assert_eq!(knob.value(), 0.75);
    }

    #[test]
    fn a_target_is_turned_by_one_macro_and_bound_to_it_once() {
        let [first, second, third, ..] = MacroSlot::ALL;
        let mut macros = Macros::default();
        assert!(macros.is_empty());
        assert_eq!(macros.bind(first, sweep(TEMPO)), Err(Refused::Empty));
        assert_eq!(
            macros.set(first, Some(Macro::new(name!("Sweep")))),
            Ok(None)
        );
        assert_eq!(
            macros.set(second, Some(Macro::new(name!("Filter")))),
            Ok(None)
        );

        macros.bind(first, sweep(TEMPO)).unwrap();
        macros.bind(first, sweep(FEEL)).unwrap();
        macros
            .bind(first, Binding::new(TEMPO, 1.0, 0.0).unwrap())
            .unwrap();
        let knob = macros.get(first).unwrap();
        assert_eq!(knob.bindings().len(), 2);
        assert!(knob.binding(TEMPO).unwrap().is_inverted());
        assert_eq!(macros.turning(TEMPO), Some(first));
        let turned = Refused::Turned {
            target: TEMPO,
            by: first,
        };
        assert_eq!(macros.bind(second, sweep(TEMPO)), Err(turned));

        // A macro lets a target go, and then another may turn it.
        let knob = macros.get_mut(first).unwrap();
        assert_eq!(knob.unbind(TEMPO).map(|binding| binding.from()), Some(1.0));
        assert_eq!(knob.unbind(TEMPO), None);
        macros.bind(second, sweep(TEMPO)).unwrap();

        // A macro put back in a slot brings its bindings, unless another now has one.
        let taken = macros.set(second, None).unwrap().unwrap();
        assert_eq!(macros.turning(TEMPO), None);
        macros.bind(first, sweep(TEMPO)).unwrap();
        assert_eq!(macros.set(third, Some(taken.clone())), Err(turned));
        assert_eq!(
            macros.set(first, Some(taken)).map(|was| was.is_some()),
            Ok(true)
        );
        let held: Vec<_> = macros
            .iter()
            .map(|(slot, held)| (slot.number(), held.value()))
            .collect();
        assert_eq!(held, [(1, 0.0)]);
    }

    #[test]
    fn a_macro_turns_so_many_targets_and_no_more() {
        use crate::material::transform::NodeParam;
        use cadence_id::NodeId;
        let setting = |node: u64| {
            let node = NodeId::new(node).unwrap();
            let param = NodeParam::Transpose;
            sweep(Address::Node { node, param }.into())
        };
        let slot = MacroSlot::ALL[0];
        let mut macros = Macros::default();
        macros.set(slot, Some(Macro::new(name!("Wide")))).unwrap();
        for node in 1..=MAX_BINDINGS as u64 {
            macros.bind(slot, setting(node)).unwrap();
        }
        assert_eq!(macros.bind(slot, setting(99)), Err(Refused::Full));
        assert_eq!(macros.bind(slot, setting(1)), Ok(()));
    }
}
