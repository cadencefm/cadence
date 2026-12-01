//! Strongly typed graph identifiers, unified parameter targets, and the
//! `{h, j, k, l}`-free [`SafeTag`] alphabet and deterministic allocator.

use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::num::NonZeroU64;

/// Maximum permitted identifier value (`2^53 - 1`, exact IEEE-754 integer ceiling for portable
/// JSON tooling and monotonic allocation headroom preventing `u64::MAX` saturation collisions).
pub const MAX_SAFE_ID: u64 = (1_u64 << 53) - 1;

macro_rules! define_nonzero_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
        #[serde(transparent)]
        pub struct $name(pub NonZeroU64);

        impl $name {
            #[inline]
            pub const fn new(raw: u64) -> Option<Self> {
                match NonZeroU64::new(raw) {
                    Some(nz) => Some(Self(nz)),
                    None => None,
                }
            }

            #[inline]
            pub const fn get(self) -> u64 {
                self.0.get()
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct IdVisitor;

                impl Visitor<'_> for IdVisitor {
                    type Value = $name;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("a positive non-zero u64 integer or numeric string")
                    }

                    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                        $name::new(v).ok_or_else(|| {
                            E::invalid_value(de::Unexpected::Unsigned(v), &self)
                        })
                    }

                    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                        u64::try_from(v)
                            .ok()
                            .and_then($name::new)
                            .ok_or_else(|| E::invalid_value(de::Unexpected::Signed(v), &self))
                    }

                    fn visit_u128<E: de::Error>(self, v: u128) -> Result<Self::Value, E> {
                        u64::try_from(v)
                            .ok()
                            .and_then($name::new)
                            .ok_or_else(|| E::custom("ID overflows u64"))
                    }

                    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                        v.parse::<u64>()
                            .ok()
                            .and_then($name::new)
                            .ok_or_else(|| E::invalid_value(de::Unexpected::Str(v), &self))
                    }
                }

                deserializer.deserialize_any(IdVisitor)
            }
        }

        impl From<NonZeroU64> for $name {
            #[inline]
            fn from(value: NonZeroU64) -> Self {
                Self(value)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

define_nonzero_id!(
    /// Monotonically allocated identifier for a [`crate::graph::Node`].
    NodeId
);
define_nonzero_id!(
    /// Monotonically allocated identifier for a [`crate::graph::SmartWire`].
    WireId
);
define_nonzero_id!(
    /// Monotonically allocated identifier for a [`crate::graph::Group`].
    GroupId
);

/// Zero-based parameter slot identifier within a node's or wire's [`crate::graph::ParamSpec`] table.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ParamId(pub u16);

impl ParamId {
    #[inline]
    pub const fn new(raw: u16) -> Self {
        Self(raw)
    }

    #[inline]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for ParamId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Unified typed parameter target across nodes and smart wires.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ParamTarget {
    Node { node: NodeId, param: ParamId },
    Wire { wire: WireId, param: ParamId },
}

impl ParamTarget {
    #[inline]
    pub const fn node(node: NodeId, param: ParamId) -> Self {
        Self::Node { node, param }
    }

    #[inline]
    pub const fn wire(wire: WireId, param: ParamId) -> Self {
        Self::Wire { wire, param }
    }
}

/// The 22-letter radial and flash-jump tag alphabet `{A..G, I, M..Z}`.
///
/// Excludes `{h, j, k, l}` at the type level so spatial rotation (`h/l`) and
/// scalar sculpting (`k/j`) never collide with radial petals or flash tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum SafeTag {
    #[serde(alias = "A")]
    A = 0,
    #[serde(alias = "B")]
    B = 1,
    #[serde(alias = "C")]
    C = 2,
    #[serde(alias = "D")]
    D = 3,
    #[serde(alias = "E")]
    E = 4,
    #[serde(alias = "F")]
    F = 5,
    #[serde(alias = "G")]
    G = 6,
    #[serde(alias = "I")]
    I = 7,
    #[serde(alias = "M")]
    M = 8,
    #[serde(alias = "N")]
    N = 9,
    #[serde(alias = "O")]
    O = 10,
    #[serde(alias = "P")]
    P = 11,
    #[serde(alias = "Q")]
    Q = 12,
    #[serde(alias = "R")]
    R = 13,
    #[serde(alias = "S")]
    S = 14,
    #[serde(alias = "T")]
    T = 15,
    #[serde(alias = "U")]
    U = 16,
    #[serde(alias = "V")]
    V = 17,
    #[serde(alias = "W")]
    W = 18,
    #[serde(alias = "X")]
    X = 19,
    #[serde(alias = "Y")]
    Y = 20,
    #[serde(alias = "Z")]
    Z = 21,
}

impl SafeTag {
    pub const ALL: [Self; 22] = [
        Self::A,
        Self::B,
        Self::C,
        Self::D,
        Self::E,
        Self::F,
        Self::G,
        Self::I,
        Self::M,
        Self::N,
        Self::O,
        Self::P,
        Self::Q,
        Self::R,
        Self::S,
        Self::T,
        Self::U,
        Self::V,
        Self::W,
        Self::X,
        Self::Y,
        Self::Z,
    ];

    /// Lowercase ASCII key character (`'a'..='z'` excluding `'h'`, `'j'`, `'k'`, `'l'`).
    #[inline]
    pub const fn as_char(self) -> char {
        match self {
            Self::A => 'a',
            Self::B => 'b',
            Self::C => 'c',
            Self::D => 'd',
            Self::E => 'e',
            Self::F => 'f',
            Self::G => 'g',
            Self::I => 'i',
            Self::M => 'm',
            Self::N => 'n',
            Self::O => 'o',
            Self::P => 'p',
            Self::Q => 'q',
            Self::R => 'r',
            Self::S => 's',
            Self::T => 't',
            Self::U => 'u',
            Self::V => 'v',
            Self::W => 'w',
            Self::X => 'x',
            Self::Y => 'y',
            Self::Z => 'z',
        }
    }

    /// Uppercase ASCII badge character (`'A'..='Z'` excluding `'H'`, `'J'`, `'K'`, `'L'`).
    #[inline]
    pub const fn as_upper_char(self) -> char {
        self.as_char().to_ascii_uppercase()
    }

    /// Parse a case-insensitive ASCII character into a [`SafeTag`], returning `None`
    /// for `{h, j, k, l}` and non-alphabetic characters.
    #[inline]
    pub const fn from_char(ch: char) -> Option<Self> {
        match ch.to_ascii_lowercase() {
            'a' => Some(Self::A),
            'b' => Some(Self::B),
            'c' => Some(Self::C),
            'd' => Some(Self::D),
            'e' => Some(Self::E),
            'f' => Some(Self::F),
            'g' => Some(Self::G),
            'i' => Some(Self::I),
            'm' => Some(Self::M),
            'n' => Some(Self::N),
            'o' => Some(Self::O),
            'p' => Some(Self::P),
            'q' => Some(Self::Q),
            'r' => Some(Self::R),
            's' => Some(Self::S),
            't' => Some(Self::T),
            'u' => Some(Self::U),
            'v' => Some(Self::V),
            'w' => Some(Self::W),
            'x' => Some(Self::X),
            'y' => Some(Self::Y),
            'z' => Some(Self::Z),
            _ => None,
        }
    }

    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
}

impl fmt::Display for SafeTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::A => "a",
            Self::B => "b",
            Self::C => "c",
            Self::D => "d",
            Self::E => "e",
            Self::F => "f",
            Self::G => "g",
            Self::I => "i",
            Self::M => "m",
            Self::N => "n",
            Self::O => "o",
            Self::P => "p",
            Self::Q => "q",
            Self::R => "r",
            Self::S => "s",
            Self::T => "t",
            Self::U => "u",
            Self::V => "v",
            Self::W => "w",
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
        })
    }
}

/// Zero-allocation bitmask allocator assigning unique [`SafeTag`]s by trying mnemonic
/// label letters first, then falling back deterministically across [`SafeTag::ALL`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SafeTagAllocator {
    used_mask: u32,
}

impl SafeTagAllocator {
    #[inline]
    pub const fn new() -> Self {
        Self { used_mask: 0 }
    }

    #[inline]
    pub const fn is_used(self, tag: SafeTag) -> bool {
        (self.used_mask & (1u32 << (tag as u32))) != 0
    }

    #[inline]
    pub const fn used_count(self) -> usize {
        self.used_mask.count_ones() as usize
    }

    #[inline]
    pub const fn remaining(self) -> usize {
        SafeTag::ALL.len().saturating_sub(self.used_count())
    }

    /// Reserve an explicit [`SafeTag`] if still unused.
    #[inline]
    pub fn reserve(&mut self, tag: SafeTag) -> bool {
        if self.is_used(tag) {
            false
        } else {
            self.used_mask |= 1u32 << (tag as u32);
            true
        }
    }

    /// Allocate a [`SafeTag`] for `label`: scans `label`'s characters in order for the
    /// first unused [`SafeTag`] mnemonic, falling back deterministically to the first
    /// free entry in [`SafeTag::ALL`]. Returns `None` only when all 22 tags are taken.
    pub fn allocate(&mut self, label: &str) -> Option<SafeTag> {
        for ch in label.chars() {
            if let Some(tag) = SafeTag::from_char(ch) {
                if self.reserve(tag) {
                    return Some(tag);
                }
            }
        }
        SafeTag::ALL.into_iter().find(|&tag| self.reserve(tag))
    }

    /// Try `preferred` first, then fall back to `allocate(fallback_label)`.
    pub fn allocate_preferred(
        &mut self,
        preferred: Option<SafeTag>,
        fallback_label: &str,
    ) -> Option<SafeTag> {
        if let Some(tag) = preferred {
            if self.reserve(tag) {
                return Some(tag);
            }
        }
        self.allocate(fallback_label)
    }

    #[inline]
    pub fn reset(&mut self) {
        self.used_mask = 0;
    }
}
