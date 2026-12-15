//! What a client asks, as a line of the protocol, both ways: [`decode`] for the
//! editor, [`encode`] for a client.

use crate::fault::{Expected, Fault};
use crate::json::{self, wrong, Json};
use crate::{keys, line, Id, MAX_ID, MAX_REQUEST_LINE};
use cadence_playback::link::{ControllerEvent, U7};
use cadence_session::song::document::{Change, VersionId};
use cadence_view::input::{Modifiers, Offset, Phase, Pinch, Point, PointerEvent, Scroll};
use cadence_workspace::command::{Chord, Command};
use serde::ser::{Serialize, SerializeMap, Serializer};

/// One thing a client asks.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// What the editor shows. Nothing changes.
    State,
    /// Keys pressed in order, each as the window delivers a press. A client's press is
    /// never one the system repeats while a key is held.
    Keys(Vec<Chord>),
    Pointer(PointerEvent),
    Scroll(Scroll),
    Pinch(Pinch),
    Controller(ControllerEvent),
    /// A command, named as the catalog names it.
    Run(Command),
    /// A change to the song. It is refused unless the client names the recorded version
    /// of the song it was made against; a drag in flight does not make it stale.
    Change {
        expecting: VersionId,
        change: Change,
    },
    /// The editor as it is drawn.
    Screenshot,
}

impl Request {
    /// What the protocol calls a request of its kind.
    pub const fn name(&self) -> &'static str {
        match self {
            Self::State => "state",
            Self::Keys(_) => "keys",
            Self::Pointer(_) => "pointer",
            Self::Scroll(_) => "scroll",
            Self::Pinch(_) => "pinch",
            Self::Controller(_) => "controller",
            Self::Run(_) => "run",
            Self::Change { .. } => "change",
            Self::Screenshot => "screenshot",
        }
    }
}

/// A request, with the id its client gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub id: Option<Id>,
    pub request: Request,
}

/// A line that is not a request: why, and the id its client gave it where that much
/// could be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub id: Option<Id>,
    pub fault: Fault,
}

/// The request one line asks, without its newline. A line is read in time in
/// proportion to its length, and none longer than [`MAX_REQUEST_LINE`] is read at all.
pub fn decode(line: &[u8]) -> Result<Asked, Refused> {
    let unnamed = |fault| Refused { id: None, fault };
    if line.len() > MAX_REQUEST_LINE {
        let limit = MAX_REQUEST_LINE;
        return Err(unnamed(Fault::LineTooLong { limit }));
    }
    let Json::Object(members) = json::parse(line).map_err(unnamed)? else {
        return Err(unnamed(Fault::NotAnObject));
    };
    let mut id = Vec::new();
    let mut kind = Vec::new();
    let mut rest = Vec::new();
    for (name, value) in members {
        match name.as_str() {
            "id" => id.push(value),
            "request" => kind.push(value),
            _ => rest.push((name, value)),
        }
    }
    let id = match id.as_slice() {
        [] => None,
        [given] => read_id(given).map_err(unnamed)?,
        [..] => return Err(unnamed(repeated("id"))),
    };
    let refused = |fault| Refused {
        id: id.clone(),
        fault,
    };
    let kind = match kind.as_slice() {
        [] => return Err(refused(missing("request"))),
        [kind] => kind.text("request").map_err(refused)?,
        [..] => return Err(refused(repeated("request"))),
    };
    match request(kind, &rest) {
        Ok(request) => Ok(Asked { id, request }),
        Err(fault) => Err(refused(fault)),
    }
}

/// A request of the kind named, from the fields beside its name.
pub(crate) fn request(kind: &str, fields: &[(String, Json)]) -> Result<Request, Fault> {
    match kind {
        "state" => {
            let [] = members(fields, [])?;
            Ok(Request::State)
        }
        "keys" => {
            let [keys] = members(fields, ["keys"])?;
            let text = required(keys, "keys")?.text("keys")?;
            Ok(Request::Keys(keys::read(text, "keys")?))
        }
        "pointer" => {
            let [phase, x, y, modifiers] = members(fields, ["phase", "x", "y", "modifiers"])?;
            Ok(Request::Pointer(PointerEvent {
                phase: read_phase(required(phase, "phase")?)?,
                at: point(x, y)?,
                modifiers: held(modifiers)?,
            }))
        }
        "scroll" => {
            let names = ["x", "y", "dx", "dy", "modifiers"];
            let [x, y, dx, dy, modifiers] = members(fields, names)?;
            Ok(Request::Scroll(Scroll {
                at: point(x, y)?,
                by: Offset {
                    x: number(dx, "dx")?,
                    y: number(dy, "dy")?,
                },
                modifiers: held(modifiers)?,
            }))
        }
        "pinch" => {
            let [x, y, by, modifiers] = members(fields, ["x", "y", "by", "modifiers"])?;
            let ratio = number(by, "by")?;
            if ratio <= 0.0 {
                return Err(Fault::OutOfRange {
                    at: "by".to_owned(),
                });
            }
            Ok(Request::Pinch(Pinch {
                at: point(x, y)?,
                by: ratio,
                modifiers: held(modifiers)?,
            }))
        }
        "controller" => controller(fields).map(Request::Controller),
        "run" => {
            let [command] = members(fields, ["command"])?;
            let name = required(command, "command")?.text("command")?;
            let command = Command::named(name).ok_or_else(|| unknown("command"))?;
            Ok(Request::Run(command))
        }
        "change" => {
            let [expecting, change] = members(fields, ["expecting", "change"])?;
            let version = required(expecting, "expecting")?.integer("expecting")?;
            let version = u64::try_from(version).map_err(|_| Fault::OutOfRange {
                at: "expecting".to_owned(),
            })?;
            let _ = (version, required(change, "change")?);
            unwritten()
        }
        "screenshot" => {
            let [] = members(fields, [])?;
            Ok(Request::Screenshot)
        }
        _ => Err(unknown("request")),
    }
}

/// What a change to the song is as text, which the model's edits do not say yet.
fn unwritten() -> ! {
    todo!("the text of a change to the song and of the version it expects: cadence-model's edits have none yet")
}

/// Every phase of a pointer's gesture.
const PHASES: [Phase; 4] = [Phase::Press, Phase::Move, Phase::Release, Phase::Cancel];

/// What the protocol calls a phase of a pointer's gesture.
pub const fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Press => "press",
        Phase::Move => "move",
        Phase::Release => "release",
        Phase::Cancel => "cancel",
    }
}

/// The phase a protocol name names, if any.
pub fn phase_named(name: &str) -> Option<Phase> {
    PHASES.into_iter().find(|&phase| phase_name(phase) == name)
}

fn controller(fields: &[(String, Json)]) -> Result<ControllerEvent, Fault> {
    let names = ["message", "note", "velocity", "number", "value"];
    let [message, note, velocity, number, value] = members(fields, names)?;
    let absent = |found: &[(Option<&Json>, &str)]| match found.iter().find(|(at, _)| at.is_some()) {
        Some((_, at)) => Err(Fault::UnknownField {
            at: (*at).to_owned(),
        }),
        None => Ok(()),
    };
    match required(message, "message")?.text("message")? {
        "note_on" => {
            absent(&[(number, "number"), (value, "value")])?;
            Ok(ControllerEvent::NoteOn {
                note: byte(note, "note")?.into(),
                velocity: byte(velocity, "velocity")?,
            })
        }
        "note_off" => {
            absent(&[(velocity, "velocity"), (number, "number"), (value, "value")])?;
            let note = byte(note, "note")?.into();
            Ok(ControllerEvent::NoteOff { note })
        }
        "control" => {
            absent(&[(note, "note"), (velocity, "velocity")])?;
            Ok(ControllerEvent::Control {
                number: byte(number, "number")?,
                value: byte(value, "value")?,
            })
        }
        _ => Err(unknown("message")),
    }
}

/// The fields a request has, each at most once, in the order of `names`. A field of
/// another name is refused.
fn members<'a, const N: usize>(
    fields: &'a [(String, Json)],
    names: [&str; N],
) -> Result<[Option<&'a Json>; N], Fault> {
    let mut found = [None; N];
    for (name, value) in fields {
        let Some(at) = names.iter().position(|known| known == name) else {
            return Err(Fault::UnknownField { at: name.clone() });
        };
        if found[at].replace(value).is_some() {
            return Err(repeated(name));
        }
    }
    Ok(found)
}

fn required<'a>(found: Option<&'a Json>, at: &str) -> Result<&'a Json, Fault> {
    found.ok_or_else(|| missing(at))
}

fn missing(at: &str) -> Fault {
    Fault::MissingField { at: at.to_owned() }
}

fn repeated(at: &str) -> Fault {
    Fault::RepeatedField { at: at.to_owned() }
}

fn unknown(at: &str) -> Fault {
    Fault::UnknownName { at: at.to_owned() }
}

fn read_id(given: &Json) -> Result<Option<Id>, Fault> {
    match given {
        Json::Null => Ok(None),
        Json::Integer(number) => match i64::try_from(*number) {
            Ok(number) => Ok(Some(Id::Number(number))),
            Err(_) => Err(Fault::OutOfRange {
                at: "id".to_owned(),
            }),
        },
        Json::Text(text) if text.len() <= MAX_ID => Ok(Some(Id::Text(text.clone()))),
        Json::Text(_) => Err(Fault::TooLong {
            at: "id".to_owned(),
            limit: MAX_ID,
        }),
        Json::Bool(_) | Json::Float(_) | Json::List(_) | Json::Object(_) => {
            Err(wrong("id", Expected::IntegerOrString))
        }
    }
}

fn read_phase(value: &Json) -> Result<Phase, Fault> {
    let name = value.text("phase")?;
    phase_named(name).ok_or_else(|| unknown("phase"))
}

fn number(found: Option<&Json>, at: &str) -> Result<f32, Fault> {
    required(found, at)?.number(at)
}

fn point(x: Option<&Json>, y: Option<&Json>) -> Result<Point, Fault> {
    let (x, y) = (number(x, "x")?, number(y, "y")?);
    Ok(Point { x, y })
}

fn held(modifiers: Option<&Json>) -> Result<Modifiers, Fault> {
    match modifiers {
        Some(text) => keys::read_modifiers(text.text("modifiers")?, "modifiers"),
        None => Ok(Modifiers::default()),
    }
}

/// A MIDI data byte: a whole number from 0 to 127.
fn byte(found: Option<&Json>, at: &str) -> Result<U7, Fault> {
    let number = required(found, at)?.integer(at)?;
    let byte = u8::try_from(number).ok().and_then(U7::new);
    byte.ok_or_else(|| Fault::OutOfRange { at: at.to_owned() })
}

/// The line that asks `request`, carrying `id` where there is one, without its
/// newline.
pub fn encode(id: Option<&Id>, request: &Request) -> String {
    line(&Line { id, request })
}

/// A request as the protocol writes it: the id first, then what is asked, then its
/// fields.
struct Line<'a> {
    id: Option<&'a Id>,
    request: &'a Request,
}

impl Serialize for Line<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        if let Some(id) = self.id {
            map.serialize_entry("id", id)?;
        }
        map.serialize_entry("request", self.request.name())?;
        let point = |map: &mut S::SerializeMap, at: Point| {
            map.serialize_entry("x", &at.x)?;
            map.serialize_entry("y", &at.y)
        };
        let held = |map: &mut S::SerializeMap, modifiers: Modifiers| {
            if modifiers == Modifiers::default() {
                return Ok(());
            }
            map.serialize_entry("modifiers", &keys::write_modifiers(modifiers))
        };
        match self.request {
            Request::State | Request::Screenshot => {}
            Request::Keys(chords) => map.serialize_entry("keys", &keys::write(chords))?,
            Request::Pointer(event) => {
                map.serialize_entry("phase", phase_name(event.phase))?;
                point(&mut map, event.at)?;
                held(&mut map, event.modifiers)?;
            }
            Request::Scroll(scroll) => {
                point(&mut map, scroll.at)?;
                map.serialize_entry("dx", &scroll.by.x)?;
                map.serialize_entry("dy", &scroll.by.y)?;
                held(&mut map, scroll.modifiers)?;
            }
            Request::Pinch(pinch) => {
                point(&mut map, pinch.at)?;
                map.serialize_entry("by", &pinch.by)?;
                held(&mut map, pinch.modifiers)?;
            }
            Request::Controller(event) => match *event {
                ControllerEvent::NoteOn { note, velocity } => {
                    map.serialize_entry("message", "note_on")?;
                    map.serialize_entry("note", &note.get())?;
                    map.serialize_entry("velocity", &velocity.get())?;
                }
                ControllerEvent::NoteOff { note } => {
                    map.serialize_entry("message", "note_off")?;
                    map.serialize_entry("note", &note.get())?;
                }
                ControllerEvent::Control { number, value } => {
                    map.serialize_entry("message", "control")?;
                    map.serialize_entry("number", &number.get())?;
                    map.serialize_entry("value", &value.get())?;
                }
            },
            Request::Run(command) => map.serialize_entry("command", command.spec().name)?,
            Request::Change { .. } => unwritten(),
        }
        map.end()
    }
}

#[cfg(test)]
mod tests;
