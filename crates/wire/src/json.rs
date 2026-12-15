//! A line of JSON as it was written: the members of an object in their order, and a
//! name written twice kept twice, so that a request can be refused for it.

use crate::fault::{Expected, Fault};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use std::fmt;

/// One JSON value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    /// A number written without a fraction or an exponent, that fits in 64 bits.
    Integer(i128),
    /// Any other number.
    Float(f64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

/// The value one line holds, or where it stops being JSON. A line nests at most 128
/// deep, so reading one never runs out of stack.
pub(crate) fn parse(line: &[u8]) -> Result<Json, Fault> {
    serde_json::from_slice(line).map_err(|error| Fault::Syntax {
        column: error.column(),
    })
}

impl Json {
    /// The text this is, or a fault at `at` that says a text was wanted.
    pub(crate) fn text(&self, at: &str) -> Result<&str, Fault> {
        match self {
            Self::Text(text) => Ok(text),
            _ => Err(wrong(at, Expected::String)),
        }
    }

    /// The whole number this is, or a fault at `at` that says one was wanted.
    pub(crate) fn integer(&self, at: &str) -> Result<i128, Fault> {
        match self {
            Self::Integer(number) => Ok(*number),
            _ => Err(wrong(at, Expected::Integer)),
        }
    }

    /// The number this is, held to what a 32-bit float holds, or a fault at `at`: one
    /// that is not a number, or is too large to be finite there.
    pub(crate) fn number(&self, at: &str) -> Result<f32, Fault> {
        let number = match self {
            Self::Integer(number) => *number as f32,
            Self::Float(number) => *number as f32,
            _ => return Err(wrong(at, Expected::Number)),
        };
        if number.is_finite() {
            Ok(number)
        } else {
            Err(Fault::OutOfRange { at: at.to_owned() })
        }
    }
}

/// A fault at `at` saying what kind of value was wanted there.
pub(crate) fn wrong(at: &str, expected: Expected) -> Fault {
    Fault::WrongType {
        at: at.to_owned(),
        expected,
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(Values)
    }
}

/// Makes a [`Json`] of whatever is read.
struct Values;

impl<'de> Visitor<'de> for Values {
    type Value = Json;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Json, E> {
        Ok(Json::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Json, E> {
        Ok(Json::Integer(i128::from(value)))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Json, E> {
        Ok(Json::Integer(i128::from(value)))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Json, E> {
        Ok(Json::Float(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Json, E> {
        Ok(Json::Text(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Json, E> {
        Ok(Json::Text(value))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Json, A::Error> {
        let mut list = Vec::new();
        while let Some(item) = items.next_element()? {
            list.push(item);
        }
        Ok(Json::List(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut members: A) -> Result<Json, A::Error> {
        let mut object = Vec::new();
        while let Some(name) = members.next_key::<String>()? {
            let value = members.next_value()?;
            object.push((name, value));
        }
        Ok(Json::Object(object))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_keeps_its_members_in_order_and_a_name_written_twice_twice() {
        let line = br#"{"b":1,"a":-2,"b":2.5,"c":[null,true,"x"]}"#;
        let Ok(Json::Object(members)) = parse(line) else {
            panic!("an object");
        };
        let names: Vec<_> = members.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["b", "a", "b", "c"]);
        assert_eq!(members[1].1, Json::Integer(-2));
        assert_eq!(members[2].1, Json::Float(2.5));
        let list = Json::List(vec![Json::Null, Json::Bool(true), Json::Text("x".into())]);
        assert_eq!(members[3].1, list);
    }

    #[test]
    fn what_is_not_one_json_value_says_where_it_stops_being_one() {
        assert_eq!(parse(br#"{"a":1} x"#), Err(Fault::Syntax { column: 9 }));
        assert!(matches!(
            parse(b"{\"a\":\"\xff\"}"),
            Err(Fault::Syntax { .. })
        ));
        assert!(matches!(parse(b""), Err(Fault::Syntax { .. })));
        let deep = [vec![b'['; 200], vec![b']'; 200]].concat();
        assert!(matches!(parse(&deep), Err(Fault::Syntax { .. })));
    }
}
