//! A file's text read into the plain structures that say what it holds, each fault of
//! its shape found by its place and said as a fact.
//!
//! The JSON reader parses the text, and every value it finds passes through here on
//! its way to the structure that holds it, where it is checked against what its place
//! holds: a switch, a number, text, a list, a structure, or a choice written as its
//! name or as a structure under its name. A number is read as the nearest value its
//! place holds; one of another sign or wholeness than its place holds, or past the
//! range of its place, is a fault there. A key written twice, a key a structure has no
//! place for and a key it needs that is not written are each a fault at their own
//! place.
//!
//! What the JSON reader refuses as it reads the text is found by the line and column
//! where it stopped, and why: the text ended before a value was whole, or it holds what
//! JSON does not, a number past the range of an `f64` (`1e400`) or text that escapes
//! half of a character (`"\ud800"`) among it.

use crate::place::At;
use cadence_model::store::{Fault, Kind, Unparsed, Why};
use serde::de::{
    self, DeserializeSeed, Deserializer, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor,
};
use serde::Deserialize;
use std::cell::Cell;
use std::collections::HashSet;
use std::fmt::{self, Display};
use std::marker::PhantomData;

/// What `bytes` hold, read as `T`.
pub(crate) fn read<'de, T: Deserialize<'de>>(bytes: &'de [u8]) -> Result<T, Fault> {
    let held = Held::default();
    let mut json = serde_json::Deserializer::from_slice(bytes);
    let whole = Inward {
        seed: PhantomData::<T>,
        at: At::ROOT,
        held: &held,
    };
    let read = whole.deserialize(&mut json);
    let read = read.and_then(|value| json.end().map(|()| value));
    read.map_err(|error| match held.take() {
        // A file is a structure at its root, so a refusal no nearer place found is
        // found there.
        Some(shape) => shape.found_at(&At::ROOT, Kind::Structure),
        None => not_json(&error),
    })
}

/// What the JSON reader refused as it read the text: where it stopped, and why. The
/// reader counts a column as the bytes of its line up to the one it stopped at, which is
/// none where the text ends at the start of a line: there it stopped at the line's first
/// column. A slice is read with no input or output to fail, and every refusal of what a
/// value holds is found at its place, so what stops the reader here is the text itself.
fn not_json(error: &serde_json::Error) -> Fault {
    use serde_json::error::Category;
    let stopped = match error.classify() {
        Category::Eof => Unparsed::Ended,
        Category::Syntax | Category::Data | Category::Io => Unparsed::Invalid,
    };
    At::ROOT.fault(Why::NotJson {
        line: error.line(),
        column: error.column().max(1),
        stopped,
    })
}

/// A fault of shape on its way to where it is found.
#[derive(Debug)]
enum Shape {
    Found(Fault),
    /// What is written is not what its place holds. The nearest place that knows what
    /// it holds finds it there.
    Wrong,
    /// A key a structure has no place for, or one it needs that is not written. The
    /// structure finds it under itself.
    Key {
        why: Why,
        key: Box<str>,
    },
}

impl Shape {
    /// The fault, found at `at`, which holds a value of `kind`, if nothing nearer
    /// found it.
    fn found_at(self, at: &At<'_>, kind: Kind) -> Fault {
        match self {
            Self::Found(fault) => fault,
            Self::Wrong => at.fault(Why::Not(kind)),
            Self::Key { why, key } => at.key(&key).fault(why),
        }
    }
}

/// A fault of shape kept aside while the JSON reader hands back the error that stands
/// for it.
type Held = Cell<Option<Shape>>;

/// Why reading stopped: a fault of the file's shape, or the JSON reader's own error.
#[derive(Debug)]
enum Stop<E> {
    Shape(Shape),
    Json(E),
}

impl<E> Stop<E> {
    /// What a call into the JSON reader ended in: a fault of shape kept aside within
    /// it, or its own error.
    fn from_json(held: &Held, error: E) -> Self {
        match held.take() {
            Some(shape) => Self::Shape(shape),
            None => Self::Json(error),
        }
    }
}

impl<E: de::Error> Stop<E> {
    /// The error handed back to the JSON reader: its own, or one that stands for a
    /// fault of shape, which is kept aside.
    fn into_json(self, held: &Held) -> E {
        match self {
            Self::Json(error) => error,
            Self::Shape(shape) => {
                held.set(Some(shape));
                E::custom("")
            }
        }
    }
}

impl<E: Display> Display for Stop<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(error) => error.fmt(f),
            Self::Shape(shape) => fmt::Debug::fmt(shape, f),
        }
    }
}

impl<E: de::Error> std::error::Error for Stop<E> {}

impl<E: de::Error> de::Error for Stop<E> {
    /// A refusal that says no more than that what is written is not what its place
    /// holds: a value of another kind, a choice under a name it does not have, or one
    /// written another way than its own.
    fn custom<T: Display>(_: T) -> Self {
        Self::Shape(Shape::Wrong)
    }

    fn unknown_field(field: &str, _: &'static [&'static str]) -> Self {
        let key = field.into();
        Self::Shape(Shape::Key {
            why: Why::Unknown,
            key,
        })
    }

    fn missing_field(field: &'static str) -> Self {
        let key = field.into();
        Self::Shape(Shape::Key {
            why: Why::Missing,
            key,
        })
    }
}

/// The nearest `f32` to `number`, unless it is past the range of an `f32`.
pub(crate) fn single(number: f64) -> Option<f32> {
    Some(number as f32).filter(|single| single.is_finite())
}

/// What is written is not what its place holds.
fn wrong<E>() -> Stop<E> {
    Stop::Shape(Shape::Wrong)
}

/// What a place holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    /// A value of one kind.
    Of(Kind),
    /// A number an `f32` holds the nearest of: one not past its range.
    Single,
    /// Whatever is written: a value its structure reads as it finds it.
    Any,
    /// A value or nothing.
    Option,
    /// Whatever is written, passed over.
    Ignored,
}

/// What is written at a place.
#[derive(Clone, Copy)]
enum Found {
    Switch,
    Number,
    Text,
    Null,
    List,
    Structure,
}

impl Want {
    /// The kind of value this place holds, if it holds one kind.
    fn holds(self) -> Option<Kind> {
        match self {
            Self::Of(kind) => Some(kind),
            Self::Single => Some(Kind::Number),
            Self::Any | Self::Option | Self::Ignored => None,
        }
    }

    /// Whether what is written can be what this place holds.
    fn takes(self, found: Found) -> bool {
        match (self, found) {
            (Self::Any | Self::Option | Self::Ignored, _) => true,
            (Self::Single, found) => matches!(found, Found::Number),
            (Self::Of(kind), found) => matches!(
                (kind, found),
                (Kind::Switch, Found::Switch)
                    | (Kind::Number, Found::Number)
                    | (Kind::Text, Found::Text)
                    | (Kind::List, Found::List)
                    | (Kind::Structure, Found::Structure)
                    | (Kind::Choice, Found::Text | Found::Structure)
            ),
        }
    }
}

/// A value being read at its place.
struct Reader<'p, D> {
    inner: D,
    at: At<'p>,
    held: &'p Held,
}

impl<'de, D: Deserializer<'de>> Reader<'_, D> {
    fn want<V: Visitor<'de>>(self, want: Want, visitor: V) -> Result<V::Value, Stop<D::Error>> {
        let held = self.held;
        let here = Here {
            want,
            at: self.at,
            held,
        };
        let wrap = Wrap { visitor, here };
        let read = match want {
            Want::Option => self.inner.deserialize_option(wrap),
            Want::Ignored => self.inner.deserialize_ignored_any(wrap),
            _ => self.inner.deserialize_any(wrap),
        };
        read.map_err(|error| Stop::from_json(held, error))
    }
}

macro_rules! wanting {
    ($($method:ident => $want:expr),+ $(,)?) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            self.want($want, visitor)
        })+
    };
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for Reader<'_, D> {
    type Error = Stop<D::Error>;

    wanting! {
        deserialize_any => Want::Any,
        deserialize_ignored_any => Want::Ignored,
        deserialize_option => Want::Option,
        deserialize_unit => Want::Any,
        deserialize_bool => Want::Of(Kind::Switch),
        deserialize_i8 => Want::Of(Kind::Number),
        deserialize_i16 => Want::Of(Kind::Number),
        deserialize_i32 => Want::Of(Kind::Number),
        deserialize_i64 => Want::Of(Kind::Number),
        deserialize_u8 => Want::Of(Kind::Number),
        deserialize_u16 => Want::Of(Kind::Number),
        deserialize_u32 => Want::Of(Kind::Number),
        deserialize_u64 => Want::Of(Kind::Number),
        deserialize_f32 => Want::Single,
        deserialize_f64 => Want::Of(Kind::Number),
        deserialize_char => Want::Of(Kind::Text),
        deserialize_str => Want::Of(Kind::Text),
        deserialize_string => Want::Of(Kind::Text),
        deserialize_identifier => Want::Of(Kind::Text),
        deserialize_bytes => Want::Of(Kind::Text),
        deserialize_byte_buf => Want::Of(Kind::Text),
        deserialize_seq => Want::Of(Kind::List),
        deserialize_map => Want::Of(Kind::Structure),
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.want(Want::Any, visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        _: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.want(Want::Of(Kind::List), visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.want(Want::Of(Kind::List), visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.want(Want::Of(Kind::Structure), visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.want(Want::Of(Kind::Choice), visitor)
    }
}

/// A place, what it holds, and where a fault of shape is kept aside.
#[derive(Clone, Copy)]
struct Here<'p> {
    want: Want,
    at: At<'p>,
    held: &'p Held,
}

impl Here<'_> {
    /// Refuses what is written here when it is not what the place holds.
    fn check<E: de::Error>(self, found: Found) -> Result<(), E> {
        match self.want.holds() {
            Some(kind) if !self.want.takes(found) => Err(self.found(Why::Not(kind))),
            _ => Ok(()),
        }
    }

    /// Refuses a number past the range of what this place holds.
    fn check_range<E: de::Error>(self, number: f64) -> Result<(), E> {
        match self.want {
            Want::Single if single(number).is_none() => Err(self.found(Why::Not(Kind::Number))),
            _ => Ok(()),
        }
    }

    /// What is wrong here, as the JSON reader takes it.
    fn found<E: de::Error>(self, why: Why) -> E {
        Stop::Shape(Shape::Found(self.at.fault(why))).into_json(self.held)
    }

    /// What reading the value here ended in, as the JSON reader takes it, with a fault
    /// placed here if nothing nearer placed it.
    fn answer<T, E: de::Error>(self, answer: Result<T, Stop<E>>) -> Result<T, E> {
        answer.map_err(|stop| {
            let stop = match (stop, self.want.holds()) {
                (Stop::Shape(shape), Some(kind)) => {
                    Stop::Shape(Shape::Found(shape.found_at(&self.at, kind)))
                }
                (stop, _) => stop,
            };
            stop.into_json(self.held)
        })
    }

    /// A choice written as a structure under its name, read by `visitor`.
    fn chosen<'de, V: Visitor<'de>, A: MapAccess<'de>>(
        self,
        visitor: V,
        mut map: A,
    ) -> Result<V::Value, A::Error> {
        let Some(name) = map.next_key::<String>()? else {
            return Err(self.found(Why::Not(Kind::Choice)));
        };
        let tagged = Tagged {
            map: &mut map,
            name: &name,
            at: self.at,
            held: self.held,
        };
        let chosen = self.answer(visitor.visit_enum(tagged))?;
        match map.next_key::<String>()? {
            None => Ok(chosen),
            Some(more) => {
                let why = if more == name {
                    Why::Twice
                } else {
                    Why::Unknown
                };
                let fault = self.at.key(&more).fault(why);
                Err(Stop::Shape(Shape::Found(fault)).into_json(self.held))
            }
        }
    }
}

/// What the JSON reader found at a place, checked against what the place holds before
/// it is handed on.
struct Wrap<'p, V> {
    visitor: V,
    here: Here<'p>,
}

impl<'de, V: Visitor<'de>> Visitor<'de> for Wrap<'_, V> {
    type Value = V::Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.visitor.expecting(f)
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<V::Value, E> {
        let Self { visitor, here } = self;
        here.check(Found::Switch)?;
        here.answer(visitor.visit_bool(value))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<V::Value, E> {
        let Self { visitor, here } = self;
        here.check(Found::Number)?;
        here.answer(visitor.visit_i64(value))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<V::Value, E> {
        let Self { visitor, here } = self;
        here.check(Found::Number)?;
        here.answer(visitor.visit_u64(value))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<V::Value, E> {
        let Self { visitor, here } = self;
        here.check(Found::Number)?;
        here.check_range(value)?;
        here.answer(visitor.visit_f64(value))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<V::Value, E> {
        let Self { visitor, here } = self;
        here.check(Found::Text)?;
        match here.want {
            Want::Of(Kind::Choice) => here.answer(visitor.visit_enum(Named::new(value))),
            _ => here.answer(visitor.visit_str(value)),
        }
    }

    fn visit_borrowed_str<E: de::Error>(self, value: &'de str) -> Result<V::Value, E> {
        let Self { visitor, here } = self;
        here.check(Found::Text)?;
        match here.want {
            Want::Of(Kind::Choice) => here.answer(visitor.visit_enum(Named::new(value))),
            _ => here.answer(visitor.visit_borrowed_str(value)),
        }
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<V::Value, E> {
        let Self { visitor, here } = self;
        here.check(Found::Text)?;
        match here.want {
            Want::Of(Kind::Choice) => here.answer(visitor.visit_enum(Named::new(&value))),
            _ => here.answer(visitor.visit_string(value)),
        }
    }

    fn visit_unit<E: de::Error>(self) -> Result<V::Value, E> {
        let Self { visitor, here } = self;
        here.check(Found::Null)?;
        here.answer(visitor.visit_unit())
    }

    fn visit_none<E: de::Error>(self) -> Result<V::Value, E> {
        let Self { visitor, here } = self;
        here.check(Found::Null)?;
        here.answer(visitor.visit_none())
    }

    fn visit_some<D: Deserializer<'de>>(self, inner: D) -> Result<V::Value, D::Error> {
        let Self { visitor, here } = self;
        let at = here.at;
        let held = here.held;
        here.answer(visitor.visit_some(Reader { inner, at, held }))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, list: A) -> Result<V::Value, A::Error> {
        let Self { visitor, here } = self;
        here.check(Found::List)?;
        let entries = Entries {
            inner: list,
            at: here.at,
            index: 0,
            held: here.held,
        };
        here.answer(visitor.visit_seq(entries))
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<V::Value, A::Error> {
        let Self { visitor, here } = self;
        here.check(Found::Structure)?;
        if here.want == Want::Of(Kind::Choice) {
            return here.chosen(visitor, map);
        }
        let keys = Keys {
            inner: map,
            at: here.at,
            key: String::new(),
            seen: HashSet::new(),
            held: here.held,
        };
        here.answer(visitor.visit_map(keys))
    }
}

/// A value read at its place: what is handed to the JSON reader to read a file, an
/// entry of a list or the value under a key.
struct Inward<'p, S> {
    seed: S,
    at: At<'p>,
    held: &'p Held,
}

impl<'de, S: DeserializeSeed<'de>> DeserializeSeed<'de> for Inward<'_, S> {
    type Value = S::Value;

    fn deserialize<D: Deserializer<'de>>(self, inner: D) -> Result<S::Value, D::Error> {
        let (at, held) = (self.at, self.held);
        let read = self.seed.deserialize(Reader { inner, at, held });
        read.map_err(|stop| stop.into_json(held))
    }
}

/// The entries of a list, each at its place.
struct Entries<'p, A> {
    inner: A,
    at: At<'p>,
    index: usize,
    held: &'p Held,
}

impl<'de, A: SeqAccess<'de>> SeqAccess<'de> for Entries<'_, A> {
    type Error = Stop<A::Error>;

    fn next_element_seed<S: DeserializeSeed<'de>>(
        &mut self,
        seed: S,
    ) -> Result<Option<S::Value>, Self::Error> {
        let held = self.held;
        let at = self.at.index(self.index);
        self.index += 1;
        let next = self.inner.next_element_seed(Inward { seed, at, held });
        next.map_err(|error| Stop::from_json(held, error))
    }

    fn size_hint(&self) -> Option<usize> {
        self.inner.size_hint()
    }
}

/// The keys of a structure and what is under each. A key written twice is a fault.
struct Keys<'p, A> {
    inner: A,
    at: At<'p>,
    /// The key whose value is read next.
    key: String,
    seen: HashSet<String>,
    held: &'p Held,
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for Keys<'_, A> {
    type Error = Stop<A::Error>;

    fn next_key_seed<S: DeserializeSeed<'de>>(
        &mut self,
        seed: S,
    ) -> Result<Option<S::Value>, Self::Error> {
        let held = self.held;
        let next = self.inner.next_key::<String>();
        let Some(key) = next.map_err(|error| Stop::from_json(held, error))? else {
            return Ok(None);
        };
        if !self.seen.insert(key.clone()) {
            let fault = self.at.key(&key).fault(Why::Twice);
            return Err(Stop::Shape(Shape::Found(fault)));
        }
        let read = seed.deserialize(Named::new(&key));
        self.key = key;
        read.map(Some)
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(
        &mut self,
        seed: S,
    ) -> Result<S::Value, Self::Error> {
        let held = self.held;
        let at = self.at.key(&self.key);
        let read = self.inner.next_value_seed(Inward { seed, at, held });
        read.map_err(|error| Stop::from_json(held, error))
    }

    fn size_hint(&self) -> Option<usize> {
        self.inner.size_hint()
    }
}

/// A key of a structure, or a choice written as its name.
struct Named<'n, E> {
    name: &'n str,
    error: PhantomData<E>,
}

impl<'n, E> Named<'n, E> {
    fn new(name: &'n str) -> Self {
        Self {
            name,
            error: PhantomData,
        }
    }
}

impl<'de, E: de::Error> Deserializer<'de> for Named<'_, E> {
    type Error = Stop<E>;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_str(self.name)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
        byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct map
        struct enum identifier ignored_any
    }
}

impl<'de, E: de::Error> EnumAccess<'de> for Named<'_, E> {
    type Error = Stop<E>;
    type Variant = Self;

    fn variant_seed<S: DeserializeSeed<'de>>(
        self,
        seed: S,
    ) -> Result<(S::Value, Self), Self::Error> {
        let chosen = seed.deserialize(Named::new(self.name))?;
        Ok((chosen, self))
    }
}

/// A choice written as its name alone holds nothing.
impl<'de, E: de::Error> VariantAccess<'de> for Named<'_, E> {
    type Error = Stop<E>;

    fn unit_variant(self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn newtype_variant_seed<S: DeserializeSeed<'de>>(self, _: S) -> Result<S::Value, Self::Error> {
        Err(wrong())
    }

    fn tuple_variant<V: Visitor<'de>>(self, _: usize, _: V) -> Result<V::Value, Self::Error> {
        Err(wrong())
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Self::Error> {
        Err(wrong())
    }
}

/// A choice written as a structure under its name: what it holds is under that key.
struct Tagged<'p, 'm, A> {
    map: &'m mut A,
    name: &'m str,
    at: At<'p>,
    held: &'p Held,
}

impl<'de, A: MapAccess<'de>> Tagged<'_, '_, A> {
    fn value<S: DeserializeSeed<'de>>(self, seed: S) -> Result<S::Value, Stop<A::Error>> {
        let held = self.held;
        let at = self.at.key(self.name);
        let read = self.map.next_value_seed(Inward { seed, at, held });
        read.map_err(|error| Stop::from_json(held, error))
    }
}

impl<'de, A: MapAccess<'de>> EnumAccess<'de> for Tagged<'_, '_, A> {
    type Error = Stop<A::Error>;
    type Variant = Self;

    fn variant_seed<S: DeserializeSeed<'de>>(
        self,
        seed: S,
    ) -> Result<(S::Value, Self), Self::Error> {
        let chosen = seed.deserialize(Named::new(self.name))?;
        Ok((chosen, self))
    }
}

/// A choice written as a structure under its name holds a value or a structure there.
/// One that holds nothing is written as its name alone, and a file holds no choice that
/// holds a list.
impl<'de, A: MapAccess<'de>> VariantAccess<'de> for Tagged<'_, '_, A> {
    type Error = Stop<A::Error>;

    fn unit_variant(self) -> Result<(), Self::Error> {
        Err(wrong())
    }

    fn newtype_variant_seed<S: DeserializeSeed<'de>>(
        self,
        seed: S,
    ) -> Result<S::Value, Self::Error> {
        self.value(seed)
    }

    fn tuple_variant<V: Visitor<'de>>(self, _: usize, _: V) -> Result<V::Value, Self::Error> {
        Err(wrong())
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.value(AsStructure { fields, visitor })
    }
}

/// What a choice holds, read as a structure.
struct AsStructure<V> {
    fields: &'static [&'static str],
    visitor: V,
}

impl<'de, V: Visitor<'de>> DeserializeSeed<'de> for AsStructure<V> {
    type Value = V::Value;

    fn deserialize<D: Deserializer<'de>>(self, inner: D) -> Result<V::Value, D::Error> {
        inner.deserialize_struct("", self.fields, self.visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_no_nearer_place_finds_is_found_at_the_root_which_holds_a_structure() {
        let unit = read::<()>(b"[]").unwrap_err();
        assert_eq!(unit, At::ROOT.fault(Kind::Structure));
    }
}
