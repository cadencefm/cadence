//! Parameters as a file holds them: each under its table's name, in the form its
//! specification keeps it in.

use crate::place::{At, Placed};
use crate::shape;
use cadence_model::store::{Fault, Kind};
use cadence_notation::spec::{Param, Spec};
use cadence_notation::unit::Kept;
use cadence_sound::param::ParamError;
use serde::de::{Deserialize, Deserializer, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, Serializer};
use std::fmt;

/// One parameter's value as a file holds it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Switch(bool),
    Number(f32),
    Name(String),
    /// Something no parameter is kept as: nothing, a list, a structure, or a number
    /// past the range of an `f32`.
    Other,
}

impl Value {
    /// `value` in the form `spec` keeps it in.
    pub(crate) fn keep(spec: &Spec<'_>, value: f32) -> Self {
        match spec.keep(value) {
            Kept::Number(number) => Self::Number(number),
            Kept::Name(name) => Self::Name(name.to_owned()),
            Kept::Switch(on) => Self::Switch(on),
        }
    }

    /// The value this stands for under `spec`. A value in another form than `spec`
    /// keeps is not of the kind its place holds.
    pub(crate) fn read(&self, spec: &Spec<'_>, at: &At<'_>) -> Result<f32, Fault> {
        let kept = match (self, spec.keep(spec.default())) {
            (Self::Number(number), Kept::Number(_)) => Kept::Number(*number),
            (Self::Name(name), Kept::Name(_)) => Kept::Name(name),
            (Self::Switch(on), Kept::Switch(_)) => Kept::Switch(*on),
            (_, form) => return Err(at.fault(written_as(form))),
        };
        spec.kept(kept).at(at)
    }
}

/// The kind of value a parameter kept in `form` is written as.
fn written_as(form: Kept<'_>) -> Kind {
    match form {
        Kept::Number(_) => Kind::Number,
        Kept::Name(_) => Kind::Choice,
        Kept::Switch(_) => Kind::Switch,
    }
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Switch(on) => serializer.serialize_bool(*on),
            Self::Number(number) => serializer.serialize_f32(*number),
            Self::Name(name) => serializer.serialize_str(name),
            Self::Other => serializer.serialize_unit(),
        }
    }
}

impl<'de> Deserialize<'de> for Value {
    /// Whatever is written: a parameter's specification says whether it is a value.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Written;

        impl<'de> Visitor<'de> for Written {
            type Value = Value;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a parameter's value")
            }

            fn visit_bool<E: Error>(self, on: bool) -> Result<Value, E> {
                Ok(Value::Switch(on))
            }

            fn visit_i64<E: Error>(self, number: i64) -> Result<Value, E> {
                Ok(Value::Number(number as f32))
            }

            fn visit_u64<E: Error>(self, number: u64) -> Result<Value, E> {
                Ok(Value::Number(number as f32))
            }

            fn visit_f64<E: Error>(self, number: f64) -> Result<Value, E> {
                Ok(shape::single(number).map_or(Value::Other, Value::Number))
            }

            fn visit_str<E: Error>(self, name: &str) -> Result<Value, E> {
                Ok(Value::Name(name.to_owned()))
            }

            fn visit_unit<E: Error>(self) -> Result<Value, E> {
                Ok(Value::Other)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Value, A::Error> {
                while list.next_element::<IgnoredAny>()?.is_some() {}
                Ok(Value::Other)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(Value::Other)
            }
        }

        deserializer.deserialize_any(Written)
    }
}

/// The values of something's parameters, each under its parameter's name, in the
/// order they are written.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Params(Vec<(String, Value)>);

impl Params {
    /// Whether no parameter is written.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every parameter `table` lists that `held` has a value for.
    pub(crate) fn keep<P: Param>(table: &[P], held: impl Fn(P) -> Option<f32>) -> Self {
        let kept = |&param: &P| {
            let value = Value::keep(param.spec(), held(param)?);
            Some((param.slug().to_owned(), value))
        };
        Self(table.iter().filter_map(kept).collect())
    }

    /// Gives each value written here to `set`, with the parameter of `table` it is
    /// written under. A name `table` does not have, a value kept in another form than
    /// its parameter's, and a value its specification or `set` refuses are faults.
    pub(crate) fn read<P: Param, E: Into<ParamError>>(
        &self,
        table: &[P],
        at: &At<'_>,
        mut set: impl FnMut(P, f32) -> Result<(), E>,
    ) -> Result<(), Fault> {
        for (name, value) in &self.0 {
            let at = at.key(name);
            let named = table.iter().find(|param| param.slug() == name);
            let &param = named.ok_or_else(|| at.fault(ParamError::Absent))?;
            let value = value.read(param.spec(), &at)?;
            set(param, value).map_err(Into::into).at(&at)?;
        }
        Ok(())
    }

    /// The value of each parameter of a table every one of which its owner has:
    /// what is written here, or where the parameter rests when nothing is.
    pub(crate) fn all<P: Param>(&self, at: &At<'_>) -> Result<impl Fn(P) -> f32, Fault> {
        let mut values: Vec<f32> = P::ALL.iter().map(|param| param.spec().default()).collect();
        self.read(P::ALL, at, |param: P, value| {
            values[param.to_index()] = value;
            Ok::<(), ParamError>(())
        })?;
        Ok(move |param: P| values[param.to_index()])
    }
}

impl Serialize for Params {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(name, value)| (name, value)))
    }
}

impl<'de> Deserialize<'de> for Params {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries;

        impl<'de> Visitor<'de> for Entries {
            type Value = Params;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("parameters by name")
            }

            /// The entries in the order they are written. A name written twice is a
            /// fault of the structure they are written in.
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Params, A::Error> {
                let mut entries: Vec<(String, Value)> = Vec::new();
                while let Some(entry) = map.next_entry::<String, Value>()? {
                    entries.push(entry);
                }
                Ok(Params(entries))
            }
        }

        deserializer.deserialize_map(Entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::dotted;
    use crate::shape;
    use cadence_model::store::Why;
    use cadence_sound::instrument::{ModuleKindTag, ModuleParam, ZoneParam};

    fn written(json: &str) -> Params {
        shape::read(json.as_bytes()).unwrap()
    }

    #[test]
    fn each_parameter_is_kept_under_its_name_as_a_number_a_name_or_a_switch() {
        let filter = ModuleKindTag::Filter.default_kind();
        let kept = Params::keep(filter.params(), |param| filter.param(param));
        let json = serde_json::to_string(&kept).unwrap();
        assert!(json.starts_with("{\"filter_mode\":\"low_pass\""), "{json}");
        assert!(json.contains("\"cutoff\":"), "{json}");
        assert_eq!(written(&json), kept);

        let mut read = ModuleKindTag::Filter.default_kind();
        let given = written("{\"cutoff\": 440, \"resonance\": 0.5}");
        let params = read.params();
        given
            .read(params, &At::ROOT, |param, value| {
                read.set_param(param, value)
            })
            .unwrap();
        assert_eq!(read.param(ModuleParam::Cutoff), Some(440.0));
        assert_eq!(read.param(ModuleParam::Resonance), Some(0.5));
        assert_eq!(
            read.param(ModuleParam::FilterMode),
            filter.param(ModuleParam::FilterMode)
        );
    }

    #[test]
    fn what_a_table_does_not_have_or_a_specification_refuses_is_a_fault_at_its_name() {
        let mut filter = ModuleKindTag::Filter.default_kind();
        let params = filter.params();
        let mut read = |json: &str| {
            let set = |param, value| filter.set_param(param, value);
            written(json).read(params, &At::ROOT, set).unwrap_err()
        };
        let absent = Why::Param(ParamError::Absent);
        let unknown = read("{\"cutof\": 440}");
        assert_eq!(
            (dotted(&unknown.at).as_str(), unknown.why),
            ("cutof", absent.clone())
        );
        let another_kinds = read("{\"waveform\": \"saw\"}");
        assert_eq!(
            (dotted(&another_kinds.at).as_str(), another_kinds.why),
            ("waveform", absent)
        );
        let out_of_range = read("{\"cutoff\": 5}");
        assert_eq!(dotted(&out_of_range.at), "cutoff");
        assert!(matches!(
            out_of_range.why,
            Why::Param(ParamError::Refused(_))
        ));
        let a_place_in_a_list = read("{\"filter_mode\": 2}");
        assert_eq!(
            (
                dotted(&a_place_in_a_list.at).as_str(),
                a_place_in_a_list.why
            ),
            ("filter_mode", Why::Not(Kind::Choice))
        );
        for other in ["null", "[1]", "{\"hz\": 440}", "true", "\"440 Hz\"", "1e39"] {
            let listed = read(&format!("{{\"cutoff\": {other}}}"));
            assert_eq!(
                (dotted(&listed.at).as_str(), listed.why),
                ("cutoff", Why::Not(Kind::Number))
            );
        }
        let twice = shape::read::<Params>(b"{\"cutoff\": 1, \"cutoff\": 2}").unwrap_err();
        assert_eq!(
            (dotted(&twice.at).as_str(), twice.why),
            ("cutoff", Why::Twice)
        );
    }

    #[test]
    fn a_table_every_owner_has_all_of_rests_where_nothing_is_written() {
        let values = written("{\"gain\": -6, \"legato\": true}");
        let value = values.all::<ZoneParam>(&At::ROOT).unwrap();
        assert_eq!(value(ZoneParam::Gain), -6.0);
        assert_eq!(value(ZoneParam::Legato), 1.0);
        assert_eq!(value(ZoneParam::PhaseReset), 1.0);

        let numbered = written("{\"legato\": 1}").all::<ZoneParam>(&At::ROOT);
        let numbered = numbered.err().map(|fault| (dotted(&fault.at), fault.why));
        assert_eq!(numbered, Some(("legato".into(), Why::Not(Kind::Switch))));
    }
}
