//! What a client is told, as a line of the protocol, both ways: [`encode`] for the
//! editor, [`decode`] for a client. And the greeting that opens every connection.

use crate::fault::Fault;
use crate::json::{self, Json};
use crate::{base64, line, Id, MAX_REPLY_LINE, MAX_REQUEST_LINE, MAX_SCREENSHOT_BYTES};
use cadence_session::capability::Read;
use cadence_workspace::lens::LensKind;
use cadence_workspace::Workspace;
use serde::ser::{SerializeMap, Serializer};
use serde::{de, Deserialize, Deserializer, Serialize};
use std::collections::HashSet;

/// What the protocol is called in its greeting.
pub const PROTOCOL: &str = "cadence";

/// The version of the protocol this crate speaks. A change a client of the version
/// before could misread is a new version.
pub const VERSION: u64 = 1;

/// Everything a client is told in answer to a request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    /// Every request that was done is answered with the state after it.
    State(State),
    /// A change named a version of the song that is no longer the recorded one, and
    /// was not made: the state as it is.
    Stale(State),
    Screenshot(Screenshot),
    /// The request was not done, and why.
    Fault(Fault),
}

/// The session and the workspace as a client sees them: enough to drive the editor
/// and check what it did without a screenshot. Fields are written in this order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub song: Song,
    pub transport: Transport,
    /// The room the editor is drawn in, in points: where a pointer can be.
    pub viewport: Size,
    /// Every tile, in the order the workspace has them.
    pub tiles: Vec<Tile>,
    /// What the user is working on.
    pub subject: Subject,
    /// The name of each overlay open, innermost last.
    pub overlays: Vec<String>,
    /// Whether a gesture or an overlay is at the head of the chain, so that input goes
    /// to it before anything else.
    pub held: bool,
    /// The one line of feedback, as the user reads it.
    pub status: Option<String>,
}

/// The song as a client sees it. The song itself is read from its file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Song {
    /// Where the song is kept, which is where a save goes, once it has been saved or
    /// opened. A path that is not UTF-8 has U+FFFD in place of what is not.
    pub path: Option<String>,
    /// Counts every change to what is heard and seen: an edit, a trial's proposal, an
    /// undo.
    pub revision: u64,
    /// The recorded version of the song; undo returns to an earlier one by its number.
    pub version: u64,
    /// Whether the song differs from what was last saved or opened.
    pub dirty: bool,
    /// How many steps undo and redo can take.
    pub undo: usize,
    pub redo: usize,
    /// Changes heard and seen but not yet part of the song, such as a drag in flight.
    pub trials: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transport {
    pub playing: bool,
    /// The step of the song playing, while it plays.
    pub playhead: Option<u32>,
}

/// A size in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    #[serde(deserialize_with = "finite")]
    pub width: f32,
    #[serde(deserialize_with = "finite")]
    pub height: f32,
}

/// One tile and the lens it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tile {
    pub tile: u32,
    #[serde(with = "lens")]
    pub lens: LensKind,
    /// Whether keys and commands go to this tile.
    pub focused: bool,
}

/// What the user is working on, by the identity each thing has in the song's file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    pub item: Option<u64>,
    pub rack: Option<u64>,
}

/// The editor as it is drawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Screenshot {
    /// Its size in pixels.
    pub width: u32,
    pub height: u32,
    /// The room it shows, in points; a point is `width / points.width` pixels.
    pub points: Size,
    /// The image as a PNG, written in Base64.
    #[serde(serialize_with = "base64::serialize", deserialize_with = "png_bytes")]
    pub png: Vec<u8>,
}

/// What a client is told of the session and the workspace as they stand, with the
/// editor drawn in `viewport`.
pub fn state(session: &dyn Read, workspace: &Workspace, viewport: Size) -> State {
    let document = session.document();
    let focused = workspace.focused();
    let subject = workspace.subject();
    State {
        song: Song {
            path: session
                .path()
                .map(|path| path.to_string_lossy().into_owned()),
            revision: document.revision().get(),
            version: document.version().get(),
            dirty: session.dirty(),
            undo: document.undo_depth(),
            redo: document.redo_depth(),
            trials: document.trials_open(),
        },
        transport: Transport {
            playing: session.telemetry().transport.playing,
            playhead: session.playhead(),
        },
        viewport,
        tiles: workspace
            .tiles()
            .map(|(tile, lens)| Tile {
                tile: tile.get(),
                lens,
                focused: tile == focused,
            })
            .collect(),
        subject: Subject {
            item: subject.item.map(|item| item.get()),
            rack: subject.rack.map(|rack| rack.get()),
        },
        overlays: workspace.overlays().map(str::to_owned).collect(),
        held: workspace.held(),
        status: workspace.status().map(str::to_owned),
    }
}

/// The line that tells a client `reply`, carrying the `id` of the request it answers,
/// without its newline.
pub fn encode(id: Option<&Id>, reply: &Reply) -> String {
    line(&Line { id, reply })
}

/// A reply as the protocol writes it: the id first, then what it is.
struct Line<'a> {
    id: Option<&'a Id>,
    reply: &'a Reply,
}

impl Serialize for Line<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        if let Some(id) = self.id {
            map.serialize_entry("id", id)?;
        }
        match self.reply {
            Reply::State(state) => map.serialize_entry("state", state)?,
            Reply::Stale(state) => map.serialize_entry("stale", state)?,
            Reply::Screenshot(screenshot) => map.serialize_entry("screenshot", screenshot)?,
            Reply::Fault(fault) => map.serialize_entry("fault", fault)?,
        }
        map.end()
    }
}

/// A reply, with the id of the request it answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub id: Option<Id>,
    pub reply: Reply,
}

/// Why a line from the editor is not what the protocol says it sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unheard {
    /// The line is not a greeting or a reply of this version of the protocol.
    Malformed,
    /// The editor speaks another protocol, or another version of this one.
    Version { protocol: String, version: u64 },
}

/// The reply one line from the editor tells, without its newline.
pub fn decode(line: &[u8]) -> Result<Answer, Unheard> {
    if line.len() > MAX_REPLY_LINE {
        return Err(Unheard::Malformed);
    }
    let parsed = json::parse(line).map_err(|_| Unheard::Malformed)?;
    if has_duplicate_key(&parsed) {
        return Err(Unheard::Malformed);
    }
    let value = serde_json::from_slice(line).map_err(|_| Unheard::Malformed)?;
    let serde_json::Value::Object(mut members) = value else {
        return Err(Unheard::Malformed);
    };
    let id = match members.remove("id") {
        Some(id) => Some(serde_json::from_value(id).map_err(|_| Unheard::Malformed)?),
        None => None,
    };
    let fault_fields = members
        .get("fault")
        .and_then(|value| value.as_object())
        .map(serde_json::Map::len);
    let reply: Reply = serde_json::from_value(serde_json::Value::Object(members))
        .map_err(|_| Unheard::Malformed)?;
    if matches!(&reply, Reply::Fault(fault) if fault.bare()) && fault_fields != Some(1) {
        return Err(Unheard::Malformed);
    }
    Ok(Answer { id, reply })
}

/// What opens every connection, from the editor: which protocol it speaks, and which
/// version.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Greeting {
    protocol: String,
    version: u64,
}

/// The line that opens a connection, without its newline.
pub fn greeting() -> String {
    line(&Greeting {
        protocol: PROTOCOL.to_owned(),
        version: VERSION,
    })
}

/// Whether the line that opened a connection greets a client of this version.
pub fn greeted(line: &[u8]) -> Result<(), Unheard> {
    if line.len() > MAX_REQUEST_LINE {
        return Err(Unheard::Malformed);
    }
    let parsed = json::parse(line).map_err(|_| Unheard::Malformed)?;
    if has_duplicate_key(&parsed) {
        return Err(Unheard::Malformed);
    }
    let greeting: Greeting = serde_json::from_slice(line).map_err(|_| Unheard::Malformed)?;
    if greeting.protocol == PROTOCOL && greeting.version == VERSION {
        Ok(())
    } else {
        let Greeting { protocol, version } = greeting;
        Err(Unheard::Version { protocol, version })
    }
}

/// Whether any object in `value` writes the same field name twice.
fn has_duplicate_key(value: &Json) -> bool {
    match value {
        Json::Object(members) => {
            let mut seen = HashSet::with_capacity(members.len());
            for (name, child) in members {
                if !seen.insert(name.as_str()) || has_duplicate_key(child) {
                    return true;
                }
            }
            false
        }
        Json::List(items) => items.iter().any(has_duplicate_key),
        Json::Null | Json::Bool(_) | Json::Integer(_) | Json::Float(_) | Json::Text(_) => false,
    }
}

fn finite<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    let number = f32::deserialize(deserializer)?;
    if number.is_finite() {
        Ok(number)
    } else {
        Err(de::Error::custom("number is not finite"))
    }
}

fn png_bytes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    let bytes = base64::deserialize(deserializer)?;
    if bytes.len() > MAX_SCREENSHOT_BYTES {
        return Err(de::Error::custom(
            "screenshot is larger than the protocol carries",
        ));
    }
    Ok(bytes)
}

/// A lens written by its name in the protocol.
mod lens {
    use cadence_workspace::lens::LensKind;
    use serde::{de, Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        kind: &LensKind,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(kind.name())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<LensKind, D::Error> {
        let name = String::deserialize(deserializer)?;
        LensKind::named(&name).ok_or_else(|| de::Error::custom("not the name of a lens"))
    }
}

#[cfg(test)]
mod tests;
