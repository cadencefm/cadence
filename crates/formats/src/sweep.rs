//! Every value of a file that holds one of everything a format writes, made wrong in
//! turn: what is wrong is found at that value, or at the whole its owner refuses with
//! it. Each format's tests sweep a file of their own through its public reader.

use crate::place::dotted;
use cadence_model::store::{Fault, Place, Step, Why};
use cadence_sound::param::ParamError;
use serde_json::Value;

/// A key no structure has.
const UNKNOWN: &str = "~";

/// What is done to a value of the file.
#[derive(Clone, Copy, Debug)]
enum Change {
    /// Written in its place.
    Replaced(&'static str),
    /// A key no structure has, written inside it.
    Unknown,
    /// Its key written a second time, with it under both.
    Twice,
}

/// `file` written with `change` made to the value at `place`.
fn changed(file: &Value, place: &[Step], change: Change) -> Vec<u8> {
    let mut text = String::new();
    write(file, &mut Vec::new(), (place, change), &mut text);
    text.into_bytes()
}

/// `value`, which is at `at`, written to `text` with `change` made where it says.
fn write(value: &Value, at: &mut Vec<Step>, change: (&[Step], Change), text: &mut String) {
    let (place, how) = change;
    let here = at.as_slice() == place;
    if let (true, Change::Replaced(replaced)) = (here, how) {
        text.push_str(replaced);
        return;
    }
    match value {
        Value::Array(entries) => {
            text.push('[');
            for (index, entry) in entries.iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                at.push(Step::Index(index));
                write(entry, at, change, text);
                at.pop();
            }
            text.push(']');
        }
        Value::Object(entries) => {
            let mut keys = Vec::new();
            for (key, entry) in entries {
                at.push(Step::Key(key.as_str().into()));
                let times = match how {
                    Change::Twice if at.as_slice() == place => 2,
                    _ => 1,
                };
                for _ in 0..times {
                    let mut written = serde_json::to_string(key).unwrap();
                    written.push(':');
                    write(entry, at, change, &mut written);
                    keys.push(written);
                }
                at.pop();
            }
            if let (true, Change::Unknown) = (here, how) {
                keys.push(format!("\"{UNKNOWN}\":0"));
            }
            text.push('{');
            text.push_str(&keys.join(","));
            text.push('}');
        }
        leaf => text.push_str(&leaf.to_string()),
    }
}

/// Every value of the file, each with the place it is at.
fn every_value(value: &Value, at: &mut Vec<Step>, found: &mut Vec<(Vec<Step>, Value)>) {
    found.push((at.clone(), value.clone()));
    match value {
        Value::Array(entries) => {
            for (index, entry) in entries.iter().enumerate() {
                at.push(Step::Index(index));
                every_value(entry, at, found);
                at.pop();
            }
        }
        Value::Object(entries) => {
            for (key, entry) in entries {
                at.push(Step::Key(key.as_str().into()));
                every_value(entry, at, found);
                at.pop();
            }
        }
        _ => {}
    }
}

/// A value of the same kind, which a place holding it may refuse on its own.
fn right_kind(value: &Value) -> &'static [&'static str] {
    match value {
        Value::Number(_) => &["0", "-1", "1e30"],
        Value::String(_) => &["\"\"", "\"~\"", "\" x\""],
        _ => &[],
    }
}

/// A value of another kind than `value`.
fn wrong_kind(value: &Value) -> &'static str {
    match value {
        Value::Bool(_) => "\"x\"",
        _ => "true",
    }
}

/// Sweeps `file`, which `decode` reads, through every change to each of its values:
///
/// - a value of another kind is found at that value;
/// - a value of its kind that its place may refuse on its own (zero, a negative, a
///   number past most ranges, empty text, a name no choice has, text with space
///   around it) is read, or found at that value, or at a whole that holds it which
///   `whole` says its owner refuses with the value;
/// - a key no structure has, written in one, is found under that structure, and in
///   the parameters of something as a parameter it does not have;
/// - a key written twice is found at that key.
pub(crate) fn sweep<T>(
    file: &[u8],
    decode: impl Fn(&[u8]) -> Result<T, Fault>,
    whole: impl Fn(&Place, &Why) -> bool,
) {
    let file: Value = serde_json::from_slice(file).unwrap();
    assert!(decode(&serde_json::to_vec(&file).unwrap()).is_ok());
    let fault = |place: &[Step], change: Change| {
        let read = decode(&changed(&file, place, change));
        read.err().map(|Fault { at, why }| (at, why))
    };
    let mut values = Vec::new();
    every_value(&file, &mut Vec::new(), &mut values);

    let mut misplaced = Vec::new();
    for (place, value) in &values {
        let at: Place = place.iter().cloned().collect();
        let mut wrong = |change: Change, found: Option<(Place, Why)>| {
            misplaced.push(format!("{} {change:?}: {found:?}", dotted(&at)));
        };

        let change = Change::Replaced(wrong_kind(value));
        match fault(place, change) {
            Some((found, Why::Not(_))) if found == at => {}
            found => wrong(change, found),
        }

        for &replaced in right_kind(value) {
            let change = Change::Replaced(replaced);
            match fault(place, change) {
                None => {}
                Some((found, _)) if found == at => {}
                Some((held, why)) if place.starts_with(held.steps()) && whole(&held, &why) => {}
                found => wrong(change, found),
            }
        }

        if value.is_object() {
            let unknown = place.iter().cloned().chain([Step::Key(UNKNOWN.into())]);
            let why = match place.last() {
                Some(Step::Key(key)) if &**key == "params" => Why::Param(ParamError::Absent),
                _ => Why::Unknown,
            };
            let found = fault(place, Change::Unknown);
            if found != Some((unknown.collect(), why)) {
                wrong(Change::Unknown, found);
            }
        }

        if let Some(Step::Key(_)) = place.last() {
            let found = fault(place, Change::Twice);
            if found != Some((at.clone(), Why::Twice)) {
                wrong(Change::Twice, found);
            }
        }
    }
    assert!(misplaced.is_empty(), "{}", misplaced.join("\n"));
}

/// The last key on the way to `place`: what a whole that holds others is named by.
pub(crate) fn named(place: &Place) -> Option<&str> {
    place.steps().iter().rev().find_map(|step| match step {
        Step::Key(key) => Some(&**key),
        Step::Index(_) => None,
    })
}
