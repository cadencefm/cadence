//! The control protocol as the tools of a Model Context Protocol server, for an agent.
//!
//! This is the server's half that decides what is said: [`Server::hear`] takes one
//! line from the agent and returns the line to answer it with, asking the editor
//! through an [`Editor`] the program supplies. Each tool is one request of the
//! protocol and takes that request's fields as its arguments, read by the same
//! reader, so a tool does nothing a request cannot.
//!
//! It implements revision 2026-07-28 of the specification
//! (<https://modelcontextprotocol.io/specification/2026-07-28>), with JSON-RPC 2.0
//! messages one to a line on standard input and output: every request carries the
//! revision and the client's capabilities in its `_meta`, and `server/discover`
//! describes the server. A client of an earlier revision opens with `initialize`
//! instead, and is then answered as [`EARLIER_REVISIONS`] say, as the specification
//! lets a server do.

use crate::fault::Fault;
use crate::json::{self, Json};
use crate::keys;
use crate::reply::{self, Reply};
use crate::request::{self, Request};
use crate::{base64, Id};
use cadence_view::input::Phase;
use cadence_workspace::command::Command;
use serde_json::{json, Map, Value};

/// The revision of the specification a client names in each request's `_meta`.
pub const REVISION: &str = "2026-07-28";

/// The earlier revisions a client that opens with `initialize` may ask for, latest
/// first. One asking for another is offered the latest.
pub const EARLIER_REVISIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The longest line read from a client, in bytes: 1 MiB. A tool's arguments are a
/// request's fields, and a request is at most [`crate::MAX_REQUEST_LINE`].
pub const MAX_LINE: usize = 1 << 20;

/// How long a client may keep what `server/discover` and `tools/list` say before
/// asking again, in milliseconds: an hour. The tools change only with the program.
const KEEP_FOR_MS: u64 = 60 * 60 * 1000;

/// What `_meta` names the revision a request is made under.
const PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
/// What `_meta` names the capabilities of the client making a request.
const CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
/// What `_meta` names the server's name and version.
const SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// The JSON-RPC errors this server answers with, by the code each has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Error {
    Parse,
    InvalidRequest,
    MethodNotFound,
    InvalidParams,
    /// The request names a revision of the specification this server does not speak.
    UnsupportedVersion,
}

impl Error {
    const fn code(self) -> i64 {
        match self {
            Self::Parse => -32700,
            Self::InvalidRequest => -32600,
            Self::MethodNotFound => -32601,
            Self::InvalidParams => -32602,
            Self::UnsupportedVersion => -32022,
        }
    }

    const fn message(self) -> &'static str {
        match self {
            Self::Parse => "Parse error",
            Self::InvalidRequest => "Invalid Request",
            Self::MethodNotFound => "Method not found",
            Self::InvalidParams => "Invalid params",
            Self::UnsupportedVersion => "Unsupported protocol version",
        }
    }
}

/// The editor a server asks, through the connection the program has to it.
pub trait Editor {
    /// The editor's reply to one request, or why the editor could not be asked.
    fn ask(&mut self, request: &Request) -> Result<Reply, Unreachable>;
}

/// Why the editor could not be asked, as an agent reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreachable(pub String);

/// One agent's server: what it has agreed with the agent so far.
pub struct Server {
    /// The program's version, which the server gives as its own.
    version: &'static str,
    /// The earlier revision agreed by `initialize`, once a client has opened with it.
    earlier: Option<&'static str>,
}

impl Server {
    /// A server that has heard nothing yet, of the program at `version`.
    pub const fn new(version: &'static str) -> Self {
        Self {
            version,
            earlier: None,
        }
    }

    /// The answer to one line from the agent, without its newline, or nothing for a
    /// notification or a response.
    pub fn hear(&mut self, line: &[u8], editor: &mut dyn Editor) -> Option<String> {
        if line.len() > MAX_LINE {
            return Some(self.too_long());
        }
        let Ok(message) = json::parse(line) else {
            return Some(failure(&Value::Null, Error::Parse, None));
        };
        let Json::Object(members) = message else {
            return Some(failure(&Value::Null, Error::InvalidRequest, None));
        };
        let field = |name: &str| {
            members
                .iter()
                .find(|(at, _)| at == name)
                .map(|(_, value)| value)
        };
        let id = match field("id") {
            None => None,
            Some(Json::Integer(number)) => match i64::try_from(*number) {
                Ok(number) => Some(Id::Number(number)),
                Err(_) => return Some(failure(&Value::Null, Error::InvalidRequest, None)),
            },
            Some(Json::Text(text)) => Some(Id::Text(text.clone())),
            Some(_) => return Some(failure(&Value::Null, Error::InvalidRequest, None)),
        };
        let method = match field("method") {
            Some(Json::Text(method)) => method.as_str(),
            // A response to a request this server never makes.
            None if field("result").is_some() || field("error").is_some() => return None,
            _ => {
                let id = id.as_ref().map_or(Value::Null, to_value);
                return Some(failure(&id, Error::InvalidRequest, None));
            }
        };
        let jsonrpc = matches!(field("jsonrpc"), Some(Json::Text(version)) if version == "2.0");
        // A notification is never answered, not even to say it was wrong.
        let id = to_value(&id?);
        if !jsonrpc {
            return Some(failure(&id, Error::InvalidRequest, None));
        }
        let empty = Json::Object(Vec::new());
        let params = match field("params") {
            None => &empty,
            Some(params @ Json::Object(_)) => params,
            Some(_) => return Some(failure(&id, Error::InvalidParams, None)),
        };
        let answer = self.answer(method, params, editor);
        Some(match answer {
            Ok(result) => line_of(&json!({"jsonrpc": "2.0", "id": id, "result": result})),
            Err((error, data)) => failure(&id, error, data),
        })
    }

    /// The answer to a line longer than [`MAX_LINE`], which was not read.
    pub fn too_long(&self) -> String {
        failure(
            &Value::Null,
            Error::InvalidRequest,
            Some(json!({"limit": MAX_LINE})),
        )
    }

    fn answer(
        &mut self,
        method: &str,
        params: &Json,
        editor: &mut dyn Editor,
    ) -> Result<Value, (Error, Option<Value>)> {
        if method == "initialize" {
            return Ok(self.initialize(params));
        }
        let modern = self.earlier.is_none();
        if modern {
            agreed(params)?;
        }
        let mut result = match (method, modern) {
            ("server/discover", true) => self.discover(),
            ("tools/list", _) => {
                let mut list = Map::new();
                list.insert("tools".into(), tools());
                list
            }
            ("tools/call", _) => call(params, editor)?,
            ("ping", false) => Map::new(),
            _ => return Err((Error::MethodNotFound, None)),
        };
        if modern {
            result.insert("resultType".into(), json!("complete"));
            let kept = matches!(method, "server/discover" | "tools/list");
            if kept {
                result.insert("ttlMs".into(), json!(KEEP_FOR_MS));
                result.insert("cacheScope".into(), json!("public"));
            }
            let info = json!({ SERVER_INFO: self.info() });
            result.insert("_meta".into(), info);
        }
        Ok(Value::Object(result))
    }

    fn info(&self) -> Value {
        json!({"name": "cadence", "title": "Cadence", "version": self.version})
    }

    fn discover(&self) -> Map<String, Value> {
        let discovered = json!({
            "supportedVersions": [REVISION],
            "capabilities": {"tools": {}},
            "instructions": INSTRUCTIONS,
        });
        match discovered {
            Value::Object(members) => members,
            _ => Map::new(),
        }
    }

    /// Opens an exchange of an earlier revision: the one the client asks for where
    /// this server speaks it, else the latest earlier one.
    fn initialize(&mut self, params: &Json) -> Value {
        let asked = member(params, "protocolVersion").and_then(|asked| match asked {
            Json::Text(asked) => EARLIER_REVISIONS.iter().find(|known| *known == asked),
            _ => None,
        });
        let revision = asked.copied().unwrap_or(EARLIER_REVISIONS[0]);
        self.earlier = Some(revision);
        json!({
            "protocolVersion": revision,
            "capabilities": {"tools": {}},
            "serverInfo": self.info(),
            "instructions": INSTRUCTIONS,
        })
    }
}

/// Whether a request of the current revision names it, and the client's capabilities,
/// in its `_meta`.
fn agreed(params: &Json) -> Result<(), (Error, Option<Value>)> {
    let meta = member(params, "_meta");
    let revision = meta.and_then(|meta| member(meta, PROTOCOL_VERSION));
    let capabilities = meta.and_then(|meta| member(meta, CLIENT_CAPABILITIES));
    match (revision, capabilities) {
        (Some(Json::Text(revision)), Some(Json::Object(_))) if revision == REVISION => Ok(()),
        (Some(Json::Text(revision)), Some(Json::Object(_))) => {
            let data = json!({"supported": [REVISION], "requested": revision});
            Err((Error::UnsupportedVersion, Some(data)))
        }
        _ => {
            let data = json!({"missing": [PROTOCOL_VERSION, CLIENT_CAPABILITIES]});
            Err((Error::InvalidParams, Some(data)))
        }
    }
}

fn member<'a>(object: &'a Json, name: &str) -> Option<&'a Json> {
    match object {
        Json::Object(members) => members
            .iter()
            .find(|(at, _)| at == name)
            .map(|(_, value)| value),
        _ => None,
    }
}

/// Every tool, each the request of its name.
const TOOLS: [&str; 8] = [
    "state",
    "keys",
    "pointer",
    "scroll",
    "pinch",
    "controller",
    "run",
    "screenshot",
];

/// Calls a tool: the requests it makes of the editor, and what their replies tell.
fn call(
    params: &Json,
    editor: &mut dyn Editor,
) -> Result<Map<String, Value>, (Error, Option<Value>)> {
    let invalid = |data: Value| (Error::InvalidParams, Some(data));
    let Some(Json::Text(name)) = member(params, "name") else {
        return Err(invalid(json!({"missing": ["name"]})));
    };
    let Some(tool) = TOOLS.iter().find(|tool| *tool == name) else {
        return Err(invalid(json!({"unknown_tool": name})));
    };
    let fields = match member(params, "arguments") {
        None | Some(Json::Null) => Vec::new(),
        Some(Json::Object(fields)) => fields.clone(),
        Some(_) => return Err(invalid(json!({"arguments": "not an object"}))),
    };
    let requests = match requests(tool, fields) {
        Ok(requests) => requests,
        Err(fault) => return Ok(told(&Reply::Fault(fault))),
    };
    let mut last = None;
    for request in &requests {
        match editor.ask(request) {
            Ok(reply @ (Reply::Fault(_) | Reply::Stale(_))) => return Ok(told(&reply)),
            Ok(reply) => last = Some(reply),
            Err(Unreachable(reason)) => {
                let text = format!("The editor could not be reached: {reason}");
                return Ok(result(vec![json!({"type": "text", "text": text})], true));
            }
        }
    }
    match last {
        Some(reply) => Ok(told(&reply)),
        None => Ok(result(Vec::new(), true)),
    }
}

/// The requests a tool makes of its arguments. A pointer's `click` is a press and a
/// release at the same point.
fn requests(tool: &str, mut fields: Vec<(String, Json)>) -> Result<Vec<Request>, Fault> {
    let click = tool == "pointer"
        && fields
            .iter_mut()
            .filter(|(name, _)| name == "phase")
            .any(|(_, phase)| match phase {
                Json::Text(text) if text == "click" => {
                    *phase = Json::Text(request::phase_name(Phase::Press).to_owned());
                    true
                }
                _ => false,
            });
    let first = request::request(tool, &fields)?;
    match first {
        Request::Pointer(press) if click => {
            let release = Request::Pointer(cadence_view::input::PointerEvent {
                phase: Phase::Release,
                ..press
            });
            Ok(vec![Request::Pointer(press), release])
        }
        request => Ok(vec![request]),
    }
}

/// What a tool tells of one reply: the reply as the protocol writes it, and for a
/// screenshot the picture itself.
fn told(reply: &Reply) -> Map<String, Value> {
    let error = matches!(reply, Reply::Fault(_) | Reply::Stale(_));
    let Reply::Screenshot(screenshot) = reply else {
        let text = reply::encode(None, reply);
        return result(vec![json!({"type": "text", "text": text})], error);
    };
    let size = json!({
        "width": screenshot.width,
        "height": screenshot.height,
        "points": screenshot.points,
    });
    let image = json!({
        "type": "image",
        "data": base64::encode(&screenshot.png),
        "mimeType": "image/png",
    });
    let text = json!({"type": "text", "text": line_of(&json!({"screenshot": size}))});
    result(vec![image, text], false)
}

fn result(content: Vec<Value>, error: bool) -> Map<String, Value> {
    let mut result = Map::new();
    result.insert("content".into(), Value::Array(content));
    result.insert("isError".into(), Value::Bool(error));
    result
}

fn failure(id: &Value, error: Error, data: Option<Value>) -> String {
    let mut failed = json!({"code": error.code(), "message": error.message()});
    if let (Some(data), Value::Object(members)) = (data, &mut failed) {
        members.insert("data".into(), data);
    }
    line_of(&json!({"jsonrpc": "2.0", "id": id, "error": failed}))
}

fn to_value(id: &Id) -> Value {
    match id {
        Id::Number(number) => json!(number),
        Id::Text(text) => json!(text),
    }
}

fn line_of(value: &Value) -> String {
    value.to_string()
}

/// What an agent is told of the server when it first asks.
const INSTRUCTIONS: &str = "\
Drives a running Cadence editor, a keyboard-driven music workstation, while its user \
watches: the tools act as the user's own keyboard, pointer and MIDI controller would. \
Call `state` first to see the song, the tiles and the viewport. Act with `keys` (the \
editor is driven mostly from the keyboard), `run` (one command by name), `pointer`, \
`scroll` and `pinch` (at points in the viewport), and `controller` (MIDI). Every \
action answers with the state after it: read it to see what happened. Use \
`screenshot` to see the editor as drawn.";

const POINT: &str = "In points from the top-left corner of the editor, x to the right and y down, \
within the viewport that state gives.";

const MODIFIERS: &str = "Modifiers held, joined by '+': any of Cmd, Alt and Shift, as \
'Shift' or 'Cmd+Alt'. Leave out for none.";

/// Every tool's description and the arguments it takes.
fn tools() -> Value {
    let byte =
        |what: &str| json!({"type": "integer", "minimum": 0, "maximum": 127, "description": what});
    let at = |x: &mut Map<String, Value>| {
        x.insert("x".into(), json!({"type": "number", "description": POINT}));
        x.insert("y".into(), json!({"type": "number", "description": POINT}));
        x.insert(
            "modifiers".into(),
            json!({"type": "string", "description": MODIFIERS}),
        );
    };
    let schema = |properties: Map<String, Value>, required: &[&str]| {
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    };
    let mut pointer = Map::new();
    let phases = json!({
        "type": "string",
        "enum": ["press", "move", "release", "cancel", "click"],
        "description": "press, move, release or cancel one step of a gesture; click presses and releases.",
    });
    pointer.insert("phase".into(), phases);
    at(&mut pointer);
    let mut scroll = Map::new();
    at(&mut scroll);
    let along = "How far to move what is under the point, in points: right and down are positive.";
    scroll.insert("dx".into(), json!({"type": "number", "description": along}));
    scroll.insert("dy".into(), json!({"type": "number", "description": along}));
    let mut pinch = Map::new();
    at(&mut pinch);
    let ratio = "The ratio to grow what is under the point by: above 1 zooms in, below 1 out.";
    pinch.insert(
        "by".into(),
        json!({"type": "number", "exclusiveMinimum": 0, "description": ratio}),
    );
    let mut controller = Map::new();
    let messages = json!({"type": "string", "enum": ["note_on", "note_off", "control"]});
    controller.insert("message".into(), messages);
    controller.insert(
        "note".into(),
        byte("For note_on and note_off: the note, 60 being middle C."),
    );
    controller.insert(
        "velocity".into(),
        byte("For note_on: how hard the key was struck."),
    );
    controller.insert(
        "number".into(),
        byte("For control: the controller's number."),
    );
    controller.insert("value".into(), byte("For control: its value."));
    let names: Vec<&str> = Command::ALL
        .iter()
        .map(|command| command.spec().name)
        .collect();
    let mut run = Map::new();
    run.insert("command".into(), json!({"type": "string", "enum": names}));
    let mut keys_taken = Map::new();
    let sequence = "Presses separated by spaces, such as 'g f f' or 'Cmd+Shift+z Space'.";
    keys_taken.insert(
        "keys".into(),
        json!({"type": "string", "description": sequence}),
    );
    let commands: Vec<String> = Command::ALL
        .iter()
        .map(|command| {
            let spec = command.spec();
            match spec.key {
                Some(chord) => format!(
                    "{} ({}, key {})",
                    spec.name,
                    spec.label,
                    keys::write_chord(&chord)
                ),
                None => format!("{} ({})", spec.name, spec.label),
            }
        })
        .collect();
    let read_only = json!({"readOnlyHint": true, "idempotentHint": true, "openWorldHint": false});
    let acts = json!({"readOnlyHint": false, "openWorldHint": false});
    json!([
        {
            "name": "state",
            "title": "Read the editor's state",
            "description": STATE,
            "inputSchema": schema(Map::new(), &[]),
            "annotations": read_only,
        },
        {
            "name": "keys",
            "title": "Press keys",
            "description": KEYS,
            "inputSchema": schema(keys_taken, &["keys"]),
            "annotations": acts,
        },
        {
            "name": "pointer",
            "title": "Press, move or release the pointer",
            "description": POINTER,
            "inputSchema": schema(pointer, &["phase", "x", "y"]),
            "annotations": acts,
        },
        {
            "name": "scroll",
            "title": "Scroll",
            "description": "Scrolls what is under a point by dx and dy points, as a wheel or two fingers would. Answers with the state after.",
            "inputSchema": schema(scroll, &["x", "y", "dx", "dy"]),
            "annotations": acts,
        },
        {
            "name": "pinch",
            "title": "Pinch",
            "description": "Zooms what is under a point by a ratio, as two fingers spreading or closing would. Answers with the state after.",
            "inputSchema": schema(pinch, &["x", "y", "by"]),
            "annotations": acts,
        },
        {
            "name": "controller",
            "title": "Send a MIDI message",
            "description": "Sends one MIDI message as a connected controller would: note_on with note and velocity, note_off with note, or control (a control change) with number and value, each from 0 to 127. Answers with the state after.",
            "inputSchema": schema(controller, &["message"]),
            "annotations": acts,
        },
        {
            "name": "run",
            "title": "Run a command",
            "description": format!("{RUN} The commands: {}.", commands.join(", ")),
            "inputSchema": schema(run, &["command"]),
            "annotations": acts,
        },
        {
            "name": "screenshot",
            "title": "Take a screenshot",
            "description": SCREENSHOT,
            "inputSchema": schema(Map::new(), &[]),
            "annotations": read_only,
        },
    ])
}

const STATE: &str = "Reads what the editor shows, and changes nothing: the song (its file, \
revision, version, unsaved changes, undo and redo depth), the transport, the viewport's \
size in points, each tile with the lens it shows and which has the focus, the subject \
being worked on, the overlays open, whether a gesture or an overlay holds input first, \
and the status line the user reads. Every other tool answers with this state as it is \
after acting.";

const KEYS: &str = "Presses keys as if typed on the editor's keyboard, in order. A sequence \
is presses separated by spaces; a press is a key after any modifiers, each followed by \
'+': 'g f f', 'Cmd+Shift+z', 'Space', 'Alt+Left'. A key is one character as typed ('a', \
'A', '?', '+'), a named key (Space, Enter, Escape, Tab, Backspace, Delete, Left, Right, \
Up, Down, Home, End, PageUp, PageDown), F1 to F24, or U+ and hexadecimal digits for a \
character with no other way to be written. The modifiers are Cmd, Alt and Shift. Write \
the character Shift types ('A', '?'), never 'Shift+a': Shift is written only with Cmd \
or Alt ('Cmd+Shift+z') or with a named key ('Shift+Tab'). A press goes first to \
whatever holds input (an open overlay or a gesture), then to the focused tile, then to \
the editor's commands. Answers with the state after the last press: read its status \
line and overlays to see what the keys did.";

const POINTER: &str = "Presses, moves or releases the pointer (a mouse button or a \
trackpad) over the editor at x and y, in points from the top-left corner of the \
editor, x to the right and y down; the viewport's size is in state. 'click' presses \
and releases at once; a drag is a press, one or more moves, then a release, and \
cancel ends a gesture without finishing it. Take a screenshot to see where things \
are. Answers with the state after.";

const RUN: &str = "Runs one of the editor's commands by its name, as pressing its key \
would. Answers with the state after: read its status line to see what happened.";

const SCREENSHOT: &str = "Takes a picture of the editor as it is drawn, as a PNG, with \
its size in pixels and the viewport's in points: a point is width / points.width \
pixels. Fails when nothing is attached that draws.";

#[cfg(test)]
mod tests;
