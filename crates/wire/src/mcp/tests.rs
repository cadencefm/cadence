use super::*;
use crate::reply::{Screenshot, Size, Song, State, Subject, Transport};
use cadence_view::input::{Key, Modifiers, Point, PointerEvent};
use cadence_workspace::command::Chord;

/// An editor that answers every request with the state it has, and remembers what it
/// was asked.
struct Recorder {
    asked: Vec<Request>,
    reachable: bool,
}

fn told() -> State {
    State {
        song: Song {
            path: None,
            revision: 3,
            version: 2,
            dirty: true,
            undo: 1,
            redo: 0,
            trials: 0,
        },
        transport: Transport {
            playing: false,
            playhead: None,
        },
        viewport: Size {
            width: 800.0,
            height: 600.0,
        },
        tiles: Vec::new(),
        subject: Subject::default(),
        overlays: Vec::new(),
        held: false,
        status: Some("Nothing to undo".into()),
    }
}

impl Editor for Recorder {
    fn ask(&mut self, request: &Request) -> Result<Reply, Unreachable> {
        if !self.reachable {
            return Err(Unreachable("the socket is gone".into()));
        }
        self.asked.push(request.clone());
        Ok(match request {
            Request::Screenshot => Reply::Screenshot(Screenshot {
                width: 2,
                height: 2,
                points: Size {
                    width: 1.0,
                    height: 1.0,
                },
                png: b"\x89PNG".to_vec(),
            }),
            Request::Run(Command::Redo) => Reply::Fault(Fault::Undrawn),
            _ => Reply::State(told()),
        })
    }
}

fn editor() -> Recorder {
    Recorder {
        asked: Vec::new(),
        reachable: true,
    }
}

const META: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;

fn hear(server: &mut Server, editor: &mut Recorder, line: &str) -> Option<Value> {
    let answer = server.hear(line.as_bytes(), editor)?;
    assert!(!answer.contains('\n'), "{answer}");
    serde_json::from_str(&answer).ok()
}

fn ask(editor: &mut Recorder, method: &str, params: &str) -> Value {
    let mut server = Server::new("1.2.3");
    let separator = if params.is_empty() { "" } else { "," };
    let line = format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"{method}","params":{{{params}{separator}{META}}}}}"#
    );
    hear(&mut server, editor, &line).expect("a request is answered")
}

fn call(editor: &mut Recorder, tool: &str, arguments: &str) -> Value {
    let params = format!(r#""name":"{tool}","arguments":{arguments}"#);
    let answer = ask(editor, "tools/call", &params);
    answer["result"].clone()
}

#[test]
fn discovery_names_the_revision_the_tools_and_the_server() {
    let answer = ask(&mut editor(), "server/discover", "");
    assert_eq!(answer["id"], 7);
    let result = &answer["result"];
    assert_eq!(result["resultType"], "complete");
    assert_eq!(result["supportedVersions"], json!([REVISION]));
    assert_eq!(result["capabilities"], json!({"tools": {}}));
    assert_eq!(result["cacheScope"], "public");
    assert_eq!(result["ttlMs"], KEEP_FOR_MS);
    let info = &result["_meta"][SERVER_INFO];
    assert_eq!(
        (&info["name"], &info["version"]),
        (&json!("cadence"), &json!("1.2.3"))
    );
    assert!(result["instructions"]
        .as_str()
        .is_some_and(|text| text.contains("state")));
}

#[test]
fn every_tool_is_a_request_and_takes_nothing_but_its_fields() {
    let result = ask(&mut editor(), "tools/list", "")["result"].clone();
    let tools = result["tools"].as_array().cloned().unwrap_or_default();
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert_eq!(names, TOOLS);
    for tool in &tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        let described = tool["description"].as_str().unwrap_or_default();
        assert!(described.len() > 60, "{}", tool["name"]);
    }
    let run = &tools[6];
    let commands = run["inputSchema"]["properties"]["command"]["enum"]
        .as_array()
        .map(Vec::len);
    assert_eq!(commands, Some(Command::ALL.len()));
    assert!(run["description"]
        .as_str()
        .is_some_and(|text| text.contains("redo (Redo, key Cmd+Shift+z)")));
    assert_eq!(result["ttlMs"], KEEP_FOR_MS);
}

#[test]
fn a_tool_asks_the_editor_its_request_and_tells_the_state_after() {
    let mut editor = editor();
    let result = call(&mut editor, "keys", r#"{"keys":"Cmd+z"}"#);
    let undo = Chord {
        key: Key::Char('z'),
        modifiers: Modifiers {
            command: true,
            ..Modifiers::default()
        },
    };
    assert_eq!(editor.asked, [Request::Keys(vec![undo])]);
    assert_eq!(result["isError"], false);
    assert_eq!(result["resultType"], "complete");
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert_eq!(text, reply::encode(None, &Reply::State(told())));
}

#[test]
fn a_click_is_a_press_then_a_release_at_one_point() {
    let mut editor = editor();
    let result = call(
        &mut editor,
        "pointer",
        r#"{"phase":"click","x":10,"y":20.5,"modifiers":"Shift"}"#,
    );
    assert_eq!(result["isError"], false);
    let at = Point { x: 10.0, y: 20.5 };
    let modifiers = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let event = |phase| {
        Request::Pointer(PointerEvent {
            phase,
            at,
            modifiers,
        })
    };
    assert_eq!(editor.asked, [event(Phase::Press), event(Phase::Release)]);
}

#[test]
fn arguments_a_request_refuses_are_told_as_its_fault_and_nothing_is_asked() {
    let mut editor = editor();
    let result = call(&mut editor, "keys", r#"{"keys":"Shift+a"}"#);
    assert!(editor.asked.is_empty());
    assert_eq!(result["isError"], true);
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert_eq!(
        text,
        r#"{"fault":{"kind":"shifted_character","at":"keys[0]"}}"#
    );
    let result = call(&mut editor, "state", r#"{"verbose":true}"#);
    assert_eq!(result["isError"], true);
    let result = call(&mut editor, "run", r#"{"command":"redo"}"#);
    assert_eq!(result["isError"], true);
    assert_eq!(
        result["content"][0]["text"],
        r#"{"fault":{"kind":"undrawn"}}"#
    );
}

#[test]
fn a_screenshot_is_an_image_and_its_size() {
    let result = call(&mut editor(), "screenshot", "{}");
    let content = &result["content"];
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[0]["mimeType"], "image/png");
    assert_eq!(content[0]["data"], base64::encode(b"\x89PNG"));
    let size = r#"{"screenshot":{"height":2,"points":{"height":1.0,"width":1.0},"width":2}}"#;
    assert_eq!(content[1]["text"], size);
}

#[test]
fn an_editor_out_of_reach_is_a_tool_that_failed() {
    let mut editor = Recorder {
        asked: Vec::new(),
        reachable: false,
    };
    let result = call(&mut editor, "state", "{}");
    assert_eq!(result["isError"], true);
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert!(text.contains("the socket is gone"), "{text}");
}

#[test]
fn what_is_not_a_request_of_this_revision_is_answered_with_its_error() {
    let mut server = Server::new("1");
    let mut editor = editor();
    let mut code = |line: &str| {
        hear(&mut server, &mut editor, line).map(|answer| answer["error"]["code"].clone())
    };
    assert_eq!(code("{"), Some(json!(-32700)));
    assert_eq!(code("[]"), Some(json!(-32600)));
    assert_eq!(
        code(r#"{"jsonrpc":"2.0","id":null,"method":"tools/list"}"#),
        Some(json!(-32600))
    );
    assert_eq!(
        code(r#"{"jsonrpc":"1.0","id":1,"method":"tools/list"}"#),
        Some(json!(-32600))
    );
    assert_eq!(
        code(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#),
        Some(json!(-32602))
    );
    let old = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2099-01-01","io.modelcontextprotocol/clientCapabilities":{}}}}"#;
    assert_eq!(code(old), Some(json!(-32022)));
    let method = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{{{META}}}}}"#);
    assert_eq!(code(&method), Some(json!(-32601)));
    let tool = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"dance",{META}}}}}"#
    );
    assert_eq!(code(&tool), Some(json!(-32602)));
    assert_eq!(
        code(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{}}"#),
        None
    );
    assert_eq!(code(r#"{"jsonrpc":"2.0","id":3,"result":{}}"#), None);
    let long = vec![b' '; MAX_LINE + 1];
    let answer = server.hear(&long, &mut editor).unwrap_or_default();
    assert!(
        answer.contains("-32600") && answer.contains(r#""id":null"#),
        "{answer}"
    );
}

#[test]
fn a_client_that_opens_with_initialize_is_answered_in_its_revision() {
    let mut server = Server::new("1.2.3");
    let mut editor = editor();
    let open = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"a","version":"1"}}}"#;
    let opened = hear(&mut server, &mut editor, open).unwrap_or_default();
    let result = &opened["result"];
    assert_eq!(result["protocolVersion"], "2025-06-18");
    assert_eq!(result["capabilities"], json!({"tools": {}}));
    assert_eq!(result["serverInfo"]["name"], "cadence");
    let initialized = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
    assert_eq!(hear(&mut server, &mut editor, initialized), None);
    let ping = hear(
        &mut server,
        &mut editor,
        r#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#,
    );
    assert_eq!(
        ping,
        Some(json!({"jsonrpc": "2.0", "id": "p", "result": {}}))
    );
    let call = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"state"}}"#;
    let called = hear(&mut server, &mut editor, call).unwrap_or_default();
    assert_eq!(called["result"]["isError"], false);
    assert_eq!(called["result"].get("resultType"), None);
    assert_eq!(editor.asked, [Request::State]);

    let mut later = Server::new("1");
    let open = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2099-01-01"}}"#;
    let opened = hear(&mut later, &mut editor, open).unwrap_or_default();
    assert_eq!(opened["result"]["protocolVersion"], EARLIER_REVISIONS[0]);
}
