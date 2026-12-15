//! What tells the things of a song apart.
//!
//! An identity is a number given to a thing when it is made. It is never zero, and it
//! is never given twice, so an identity kept in a file or by an undone change still
//! names what it named. Each kind of thing has a type of its own, and one kind is not
//! accepted where another is meant:
//!
//! ```compile_fail
//! use cadence_id::{LaneId, RackId};
//! let lane = LaneId::new(7).unwrap();
//! let rack: RackId = lane;
//! ```
//!
//! This crate knows the kinds by name and nothing of what any of them holds.

use std::fmt;
use std::num::{NonZeroU16, NonZeroU64};

/// What every kind of identity is: something made from a number that is not zero and
/// written as that number, in a file or a control message.
pub trait Identity: Copy + Eq + fmt::Debug {
    /// The numbers this kind is written as.
    type Number: Copy;

    /// The identity with this number. Zero names nothing.
    fn numbered(number: Self::Number) -> Option<Self>;

    /// Its number.
    fn number(self) -> Self::Number;
}

macro_rules! identity {
    ($(#[$doc:meta])* $name:ident: $number:ty as $raw:ty) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name($number);

        impl $name {
            /// The lowest identity there is.
            pub const FIRST: Self = Self(<$number>::MIN);

            /// The identity with this number. Zero names nothing.
            pub const fn new(number: $raw) -> Option<Self> {
                match <$number>::new(number) {
                    Some(number) => Some(Self(number)),
                    None => None,
                }
            }

            /// Its number, as a file or a control message writes it.
            pub const fn get(self) -> $raw {
                self.0.get()
            }

            /// The identity after this one, unless the numbers have run out.
            pub const fn next(self) -> Option<Self> {
                match self.0.checked_add(1) {
                    Some(number) => Some(Self(number)),
                    None => None,
                }
            }

            /// The lowest identity none of `taken` has.
            pub fn after(taken: impl IntoIterator<Item = Self>) -> Option<Self> {
                match taken.into_iter().max() {
                    Some(highest) => highest.next(),
                    None => Some(Self::FIRST),
                }
            }
        }

        impl Identity for $name {
            type Number = $raw;

            fn numbered(number: $raw) -> Option<Self> {
                Self::new(number)
            }

            fn number(self) -> $raw {
                self.get()
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

/// Identities given from the one count a song keeps, so that no two things in it share
/// a number whatever kind they are.
macro_rules! in_the_song {
    ($($(#[$doc:meta])* $name:ident;)+) => {
        $(identity!($(#[$doc])* $name: NonZeroU64 as u64);)+
    };
}

/// Identities told apart only among their siblings: the zones of one rack, the modules
/// of one zone.
macro_rules! among_siblings {
    ($($(#[$doc:meta])* $name:ident;)+) => {
        $(identity!($(#[$doc])* $name: NonZeroU16 as u16);)+
    };
}

in_the_song! {
    /// A rack.
    RackId;
    /// An effect in a strip's chain.
    EffectId;
    /// A duck: one line of notes pressing a strip down.
    DuckId;
    /// A lane: one line of the arrangement, played into a rack.
    LaneId;
    /// A node of the material graph.
    NodeId;
    /// A modulation: a curve moving one parameter as the song plays.
    ModulationId;
    /// A section: a stretch of music defined once and placed on the song.
    SectionId;
    /// One placing of a section on the song.
    InstanceId;
    /// An item on a sheet: a stretch of a lane that plays a node or is silent.
    ItemId;
}

among_siblings! {
    /// A modulator, among those of its strip.
    ModulatorId;
    /// A modulation link, among those of its strip.
    LinkId;
    /// A zone, among those of its rack.
    ZoneId;
    /// A module, among those of its zone.
    ModuleId;
    /// A cable, among those of its zone.
    CableId;
}

/// An identity written out in the source, as `id!(ModuleId(3))`. It is made when the
/// program is built, so a zero does not compile:
///
/// ```compile_fail
/// use cadence_id::id;
/// let nothing = id!(ZoneId(0));
/// ```
#[macro_export]
macro_rules! id {
    ($kind:ident($number:expr)) => {
        const {
            match $crate::$kind::new($number) {
                Some(id) => id,
                None => panic!("an identity is never zero"),
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_names_nothing_and_every_other_number_names_one_thing() {
        assert_eq!(RackId::new(0), None);
        assert_eq!(ZoneId::new(0), None);
        let rack = RackId::new(7).unwrap();
        assert_eq!((rack.get(), rack.to_string()), (7, "7".to_string()));
        assert_eq!(format!("{rack:?}"), "RackId(7)");
        assert_eq!(id!(ModuleId(3)), ModuleId::new(3).unwrap());
        assert_eq!(std::mem::size_of::<Option<RackId>>(), 8);
    }

    #[test]
    fn any_kind_of_identity_is_made_from_its_number_and_gives_it_back() {
        fn round<I: Identity>(number: I::Number) -> Option<I::Number> {
            I::numbered(number).map(I::number)
        }
        assert_eq!(round::<NodeId>(9), Some(9));
        assert_eq!(round::<CableId>(3), Some(3));
        assert_eq!(round::<LaneId>(0), None);
    }

    #[test]
    fn the_next_identity_is_one_no_sibling_has() {
        fn ids(numbers: &[u16]) -> impl Iterator<Item = LinkId> + '_ {
            numbers.iter().map(|&n| LinkId::new(n).unwrap())
        }
        assert_eq!(LinkId::after(ids(&[])), Some(LinkId::FIRST));
        assert_eq!(LinkId::after(ids(&[2, 9, 4])), LinkId::new(10));
        assert_eq!(LinkId::after(ids(&[u16::MAX])), None);
        assert_eq!(LinkId::FIRST.next(), LinkId::new(2));
    }
}
