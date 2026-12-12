//! Stdio Model Context Protocol (MCP) JSON-RPC 2.0 server bridging directly onto
//! Cadence's live `--ctl` Unix domain socket (`HostRequest` SPOT).
//!
//! Zero external runtime dependencies: reads newline-delimited JSON-RPC 2.0 frames
//! on stdin, dispatches each tool call through [`send_ctl_request`], and returns
//! typed MCP content blocks — including inline `image/png` blocks for live GUI
//! screenshots.
use super::ctl::{resolve_ctl_socket, send_ctl_request};
use super::protocol::{
    read_bounded_line, wire, HostRequest, ListenRequest, PointerAction, PointerButton,
    PointerRequest, RequestLine, ScreenshotRequest, DEFAULT_LISTEN_SAMPLE_RATE,
};
use anyhow::{bail, Context, Result};
use cadence_app::{Action, KeySequence};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
const MAX_MCP_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_INLINE_MEDIA_BYTES: u64 = 16 * 1024 * 1024;

/// Run the stdio MCP server loop on `stdin`/`stdout` targeting a live `--ctl` socket.
pub fn run_mcp_stdio(
    explicit_sock: Option<&Path>,
    explicit_session_dir: Option<&Path>,
) -> Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    serve_mcp_io(
        explicit_sock,
        explicit_session_dir,
        stdin.lock(),
        stdout.lock(),
    )
}

/// Generic stdio MCP JSON-RPC 2.0 loop over arbitrary `BufRead`/`Write` streams.
pub fn serve_mcp_io<R: BufRead, W: Write>(
    explicit_sock: Option<&Path>,
    explicit_session_dir: Option<&Path>,
    mut reader: R,
    mut writer: W,
) -> Result<()> {
    let mut line = Vec::with_capacity(4096);
    loop {
        match read_bounded_line(&mut reader, &mut line, MAX_MCP_REQUEST_BYTES, true)
            .context("Reading MCP JSON-RPC message")?
        {
            RequestLine::Eof => break,
            RequestLine::Oversized => {
                let err = jsonrpc_error(
                    Value::Null,
                    -32600,
                    "MCP JSON-RPC message exceeds 1 MiB limit",
                );
                write_json_line(&mut writer, &err)?;
            }
            RequestLine::Complete => {
                if line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                let msg: Value = match serde_json::from_slice(&line) {
                    Ok(v) => v,
                    Err(err) => {
                        let resp =
                            jsonrpc_error(Value::Null, -32700, &format!("Parse error: {err}"));
                        write_json_line(&mut writer, &resp)?;
                        continue;
                    }
                };
                if let Some(resp) = handle_jsonrpc_message(explicit_sock, explicit_session_dir, msg)
                {
                    write_json_line(&mut writer, &resp)?;
                }
            }
        }
    }
    Ok(())
}

fn write_json_line<W: Write>(writer: &mut W, value: &Value) -> Result<()> {
    serde_json::to_writer(&mut *writer, value)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    })
}

fn handle_jsonrpc_message(
    explicit_sock: Option<&Path>,
    explicit_session_dir: Option<&Path>,
    msg: Value,
) -> Option<Value> {
    let id = msg.get("id").cloned();
    if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        let req_id = id.unwrap_or(Value::Null);
        return Some(jsonrpc_error(
            req_id,
            -32600,
            "Invalid Request: expected jsonrpc \"2.0\"",
        ));
    }
    let method = msg.get("method").and_then(Value::as_str);

    // JSON-RPC notifications omit `id` and expect no response.
    let req_id = id?;
    let Some(method_name) = method else {
        return Some(jsonrpc_error(
            req_id,
            -32600,
            "Invalid Request: missing string 'method'",
        ));
    };

    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    match method_name {
        "initialize" => {
            let negotiated_version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .filter(|v| matches!(*v, "2024-11-05" | "2025-03-26" | "2025-06-18"))
                .unwrap_or(MCP_PROTOCOL_VERSION);
            Some(jsonrpc_ok(
                req_id,
                json!({
                    "protocolVersion": negotiated_version,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "cadence",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": "Controls a live Cadence GUI session started with `--ctl`. Use `cadence_keys` to drive the keyboard UI with zero-delimiter strokes/text/events, `cadence_pointer` to dispatch mouse/trackpad gestures (move, click, double_click, right_click, drag, wheel, pinch) in logical coordinates, `cadence_screenshot` to inspect the live rendered frame inline, `cadence_action` for typed mutations, `cadence_listen` to render/tap stereo audio with telemetry, and `cadence_state`/`cadence_meters` to inspect state and levels."
                }),
            ))
        }
        "ping" => Some(jsonrpc_ok(req_id, json!({}))),
        "tools/list" => Some(jsonrpc_ok(req_id, json!({ "tools": tool_definitions() }))),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(jsonrpc_error(
                    req_id,
                    -32602,
                    "Invalid params: tools/call requires string 'name'",
                ));
            };
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let result = execute_tool_call(explicit_sock, explicit_session_dir, name, args);
            Some(jsonrpc_ok(req_id, result))
        }
        other => Some(jsonrpc_error(
            req_id,
            -32601,
            &format!("Method not found: {other}"),
        )),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "cadence_state",
            "description": "Inspect the live Cadence session state and revision.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "compact": {
                        "type": "boolean",
                        "description": "Return compact summary instead of the full project JSON dump (default true).",
                        "default": true
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "cadence_meters",
            "description": "Fetch live mixer channel peaks, headroom/clip flags, Compressor/Limiter gain reduction, transport, and audio health.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "cadence_keys",
            "description": "Send zero-delimiter keyboard strokes, chords, literal text runs, or sustained press/repeat/release events to the live GUI.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "keys": {
                        "type": "array",
                        "description": "Ordered key steps: 1-char string (\"q\", \"g\", \"t\", \"z\", \"v\", \"w\", \"s\"), named/chord string (\"Enter\", \"Esc\", \"Tab\", \"Ctrl+z\", \"Ctrl+f\", \"Ctrl+Shift+p\"), {\"text\": \"...\"}, or {\"key\": \"g\", \"kind\": \"press\"|\"repeat\"|\"release\"}.",
                        "items": {
                            "oneOf": [
                                { "type": "string" },
                                {
                                    "type": "object",
                                    "properties": { "text": { "type": "string" } },
                                    "required": ["text"],
                                    "additionalProperties": false
                                },
                                {
                                    "type": "object",
                                    "properties": {
                                        "key": { "type": "string" },
                                        "kind": { "type": "string", "enum": ["press", "repeat", "release"] }
                                    },
                                    "required": ["key"],
                                    "additionalProperties": false
                                }
                            ]
                        }
                    },
                    "expected_revision": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Optional optimistic revision guard."
                    },
                    "full": {
                        "type": "boolean",
                        "description": "Return full project JSON instead of compact UI state (default false).",
                        "default": false
                    }
                },
                "required": ["keys"],
                "additionalProperties": false
            }
        },
        {
            "name": "cadence_pointer",
            "description": "Dispatch a mouse or trackpad pointer gesture (move, click, double_click, right_click, drag, wheel, pinch) in logical viewport coordinates against the live Cadence GUI.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["move", "click", "double_click", "right_click", "drag", "wheel", "pinch"],
                        "description": "Pointer gesture kind."
                    },
                    "x": {
                        "type": "number",
                        "description": "Logical X coordinate (or drag start X)."
                    },
                    "y": {
                        "type": "number",
                        "description": "Logical Y coordinate (or drag start Y)."
                    },
                    "to_x": {
                        "type": "number",
                        "description": "Drag destination logical X coordinate (required for action='drag')."
                    },
                    "to_y": {
                        "type": "number",
                        "description": "Drag destination logical Y coordinate (required for action='drag')."
                    },
                    "button": {
                        "type": "string",
                        "enum": ["left", "right", "middle", "back", "forward"],
                        "default": "left",
                        "description": "Mouse button for click, double_click, or drag gestures (default 'left'; stationary 'middle' click toggles Phrase Bloom Compose Halo on Pattern Notes or opens Target Pie elsewhere while middle-drag pans 2D canvases; 'right' click opens Capsule Radial / Parameter Bind Pie or steps back inside an open sub-ring while right-drag aims/fires radial Marking-Menu rays — Sculpt sliders adjust via explicit Left-Drag)."
                    },
                    "delta_x": {
                        "type": "number",
                        "default": 0,
                        "description": "Horizontal scroll delta in wheel lines (for action='wheel')."
                    },
                    "delta_y": {
                        "type": "number",
                        "default": 0,
                        "description": "Vertical scroll delta in wheel lines (for action='wheel')."
                    },
                    "delta": {
                        "type": "number",
                        "default": 0,
                        "description": "Pinch zoom delta (for action='pinch'; zoom factor is 1 + delta)."
                    },
                    "steps": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 64,
                        "description": "Optional drag interpolation steps (clamped 1..=64)."
                    },
                    "shift": {
                        "type": "boolean",
                        "default": false,
                        "description": "Hold Shift modifier (rubber-band marquee box multi-selection on Pattern/Arrange/Take Left-Drag, range extension on Left-Click, 10x fine drag precision on knobs/faders/handles/radial sliders, or 1D/2D horizontal scroll with Wheel)."
                    },
                    "ctrl": {
                        "type": "boolean",
                        "default": false,
                        "description": "Hold Ctrl modifier (horizontal zoom with Wheel)."
                    },
                    "alt": {
                        "type": "boolean",
                        "default": false,
                        "description": "Hold Alt/Option modifier (reset parameter on Left-Click, duplicate placement/note on Left-Drag, or vertical zoom with Wheel/Pinch)."
                    },
                    "meta": {
                        "type": "boolean",
                        "default": false,
                        "description": "Hold Meta/Command modifier (horizontal zoom with Wheel)."
                    },
                    "width": {
                        "type": "integer",
                        "minimum": 64,
                        "maximum": 7680,
                        "description": "Optional logical viewport width override (defaults to live window width or 1440 headless)."
                    },
                    "height": {
                        "type": "integer",
                        "minimum": 64,
                        "maximum": 4320,
                        "description": "Optional logical viewport height override (defaults to live window height or 900 headless)."
                    },
                    "expected_revision": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Optional optimistic revision guard."
                    },
                    "compact": {
                        "type": "boolean",
                        "default": true,
                        "description": "Return compact UI state instead of full project JSON (default true)."
                    }
                },
                "required": ["action", "x", "y"],
                "additionalProperties": false
            }
        },
        {
            "name": "cadence_screenshot",
            "description": "Render the live Cadence GUI frame to PNG offscreen (works even when unfocused or occluded) and return metadata plus an inline PNG image.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "out_path": {
                        "type": "string",
                        "description": "Optional destination PNG path (defaults to the session's auto-cleaned eye.png)."
                    },
                    "width": {
                        "type": "integer",
                        "minimum": 64,
                        "maximum": 7680,
                        "description": "Optional pixel width override (defaults to live window width)."
                    },
                    "height": {
                        "type": "integer",
                        "minimum": 64,
                        "maximum": 4320,
                        "description": "Optional pixel height override (defaults to live window height)."
                    },
                    "include_image": {
                        "type": "boolean",
                        "description": "Include an inline base64 image/png content block in the tool response (default true).",
                        "default": true
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "cadence_action",
            "description": "Execute a typed cadence_app::Action JSON object on the live GUI session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "object",
                        "description": "Typed Action payload (e.g. {\"op\":\"play\",\"playing\":true})."
                    },
                    "expected_revision": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Optional optimistic revision guard."
                    },
                    "compact": {
                        "type": "boolean",
                        "description": "Return compact telemetry instead of full project JSON (default true).",
                        "default": true
                    }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        },
        {
            "name": "cadence_listen",
            "description": "Capture 16-bit stereo WAV audio (deterministic offline bar window or live speaker tap) with peak/RMS/clip telemetry.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": {
                        "type": "string",
                        "enum": ["bars", "live"],
                        "description": "'bars' renders an exact 1-based [start_bar..end_bar) window offline; 'live' taps real-time speaker output."
                    },
                    "start_bar": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "1-based inclusive start bar (required for mode='bars')."
                    },
                    "end_bar": {
                        "type": "integer",
                        "minimum": 2,
                        "description": "1-based exclusive end bar (required for mode='bars')."
                    },
                    "solo": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional temporary solo racks/lanes for mode='bars' (never mutates GUI flags)."
                    },
                    "seconds": {
                        "type": "number",
                        "minimum": 0.25,
                        "maximum": 30.0,
                        "description": "Capture duration in seconds (required for mode='live')."
                    },
                    "sample_rate": {
                        "type": "integer",
                        "minimum": 8000,
                        "maximum": 192000,
                        "default": DEFAULT_LISTEN_SAMPLE_RATE,
                        "description": "Output WAV sample rate in Hz (default 24000)."
                    },
                    "out_path": {
                        "type": "string",
                        "description": "Optional destination WAV path (defaults to session ear.wav)."
                    },
                    "include_audio": {
                        "type": "boolean",
                        "description": "Include an inline base64 audio/wav content block in the tool response when within 16 MiB (default true).",
                        "default": true
                    }
                },
                "required": ["mode"],
                "additionalProperties": false
            }
        }
    ])
}

fn tool_error(msg: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": msg }],
        "isError": true,
    })
}

fn tool_text_ok(payload: &Value) -> Value {
    let text = serde_json::to_string_pretty(payload).unwrap_or_else(|_| payload.to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false,
    })
}

const fn default_true() -> bool {
    true
}

const fn default_listen_sample_rate() -> u32 {
    DEFAULT_LISTEN_SAMPLE_RATE
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpStateArgs {
    #[serde(default = "default_true")]
    compact: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpMetersArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpKeysArgs {
    #[serde(with = "wire::key_sequence_serde")]
    keys: KeySequence,
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default)]
    full: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpPointerArgs {
    action: PointerAction,
    x: f32,
    y: f32,
    #[serde(default)]
    to_x: Option<f32>,
    #[serde(default)]
    to_y: Option<f32>,
    #[serde(default)]
    button: PointerButton,
    #[serde(default)]
    delta_x: f32,
    #[serde(default)]
    delta_y: f32,
    #[serde(default)]
    delta: f32,
    #[serde(default)]
    steps: Option<u8>,
    #[serde(default)]
    shift: bool,
    #[serde(default)]
    ctrl: bool,
    #[serde(default)]
    alt: bool,
    #[serde(default)]
    meta: bool,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default = "default_true")]
    compact: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpScreenshotArgs {
    #[serde(default)]
    out_path: Option<PathBuf>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default = "default_true")]
    include_image: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpActionArgs {
    #[serde(with = "wire::action_serde")]
    action: Action,
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default = "default_true")]
    compact: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpListenArgs {
    mode: String,
    #[serde(default)]
    start_bar: Option<u32>,
    #[serde(default)]
    end_bar: Option<u32>,
    #[serde(default)]
    solo: Vec<String>,
    #[serde(default)]
    seconds: Option<f64>,
    #[serde(default = "default_listen_sample_rate")]
    sample_rate: u32,
    #[serde(default)]
    out_path: Option<PathBuf>,
    #[serde(default = "default_true")]
    include_audio: bool,
}

fn build_tool_host_request(name: &str, args: Value) -> Result<(HostRequest, bool, bool)> {
    let args = if args.is_null() { json!({}) } else { args };
    let mut include_screenshot_image = false;
    let mut include_listen_audio = false;

    let request = match name {
        "cadence_state" => {
            let parsed: McpStateArgs =
                serde_json::from_value(args).context("Decoding cadence_state arguments")?;
            HostRequest {
                compact: parsed.compact,
                action: Some(Action::GetState),
                ..HostRequest::default()
            }
        }
        "cadence_meters" => {
            let _: McpMetersArgs =
                serde_json::from_value(args).context("Decoding cadence_meters arguments")?;
            HostRequest {
                meters: true,
                ..HostRequest::default()
            }
        }
        "cadence_keys" => {
            let parsed: McpKeysArgs =
                serde_json::from_value(args).context("Decoding cadence_keys arguments")?;
            HostRequest {
                expected_revision: parsed.expected_revision,
                compact: !parsed.full,
                keys: Some(parsed.keys),
                ..HostRequest::default()
            }
        }
        "cadence_pointer" => {
            let parsed: McpPointerArgs =
                serde_json::from_value(args).context("Decoding cadence_pointer arguments")?;
            let pointer = PointerRequest {
                action: parsed.action,
                x: parsed.x,
                y: parsed.y,
                to_x: parsed.to_x,
                to_y: parsed.to_y,
                button: parsed.button,
                delta_x: parsed.delta_x,
                delta_y: parsed.delta_y,
                delta: parsed.delta,
                steps: parsed.steps,
                shift: parsed.shift,
                ctrl: parsed.ctrl,
                alt: parsed.alt,
                meta: parsed.meta,
                width: parsed.width,
                height: parsed.height,
            };
            pointer.validate()?;
            HostRequest {
                expected_revision: parsed.expected_revision,
                compact: parsed.compact,
                pointer: Some(pointer),
                ..HostRequest::default()
            }
        }
        "cadence_screenshot" => {
            let parsed: McpScreenshotArgs =
                serde_json::from_value(args).context("Decoding cadence_screenshot arguments")?;
            include_screenshot_image = parsed.include_image;
            HostRequest {
                screenshot: Some(ScreenshotRequest {
                    out_path: parsed.out_path,
                    width: parsed.width,
                    height: parsed.height,
                }),
                ..HostRequest::default()
            }
        }
        "cadence_action" => {
            let parsed: McpActionArgs =
                serde_json::from_value(args).context("Decoding cadence_action arguments")?;
            HostRequest {
                expected_revision: parsed.expected_revision,
                compact: parsed.compact,
                action: Some(parsed.action),
                ..HostRequest::default()
            }
        }
        "cadence_listen" => {
            let parsed: McpListenArgs =
                serde_json::from_value(args).context("Decoding cadence_listen arguments")?;
            include_listen_audio = parsed.include_audio;
            let listen = match parsed.mode.as_str() {
                "bars" => {
                    let start_bar = parsed
                        .start_bar
                        .context("cadence_listen mode='bars' requires 'start_bar'")?;
                    let end_bar = parsed
                        .end_bar
                        .context("cadence_listen mode='bars' requires 'end_bar'")?;
                    ListenRequest::Bars {
                        start_bar,
                        end_bar,
                        solo: parsed.solo,
                        sample_rate: parsed.sample_rate,
                        out_path: parsed.out_path,
                    }
                }
                "live" => {
                    let seconds = parsed
                        .seconds
                        .context("cadence_listen mode='live' requires 'seconds'")?;
                    ListenRequest::Live {
                        seconds,
                        sample_rate: parsed.sample_rate,
                        out_path: parsed.out_path,
                    }
                }
                other => {
                    bail!("Unknown cadence_listen mode '{other}' (expected 'bars' or 'live')")
                }
            };
            HostRequest {
                listen: Some(listen),
                ..HostRequest::default()
            }
        }
        other => bail!("Unknown MCP tool '{other}'"),
    };

    Ok((request, include_screenshot_image, include_listen_audio))
}

fn execute_tool_call(
    explicit_sock: Option<&Path>,
    explicit_session_dir: Option<&Path>,
    name: &str,
    args: Value,
) -> Value {
    let result = (|| -> Result<Value> {
        let (request, include_screenshot_image, include_listen_audio) =
            build_tool_host_request(name, args)?;
        let sock = resolve_ctl_socket(explicit_sock, explicit_session_dir)?;

        let response = send_ctl_request(&sock, &request)?;
        if response["ok"] != true {
            let err_msg = response["error"]
                .as_str()
                .or_else(|| response["audio_error"].as_str())
                .unwrap_or("Cadence control request failed");
            return Ok(tool_error(err_msg.to_owned()));
        }

        if include_screenshot_image {
            if let Some(path_str) = response
                .get("screenshot")
                .and_then(|s| s.get("path"))
                .and_then(Value::as_str)
            {
                let bytes =
                    cadence_core::store::read_bounded(Path::new(path_str), MAX_INLINE_MEDIA_BYTES)
                        .with_context(|| format!("Reading captured PNG {path_str}"))?;
                let encoded = encode_base64(&bytes);
                let meta_text = serde_json::to_string_pretty(&response)
                    .unwrap_or_else(|_| response.to_string());
                return Ok(json!({
                    "content": [
                        { "type": "text", "text": meta_text },
                        { "type": "image", "data": encoded, "mimeType": "image/png" }
                    ],
                    "isError": false,
                }));
            }
        }

        if include_listen_audio {
            if let Some(path_str) = response
                .get("listen")
                .and_then(|l| l.get("path"))
                .and_then(Value::as_str)
                .map(str::to_owned)
            {
                return format_listen_tool_response(response, Path::new(&path_str));
            }
        }

        Ok(tool_text_ok(&response))
    })();

    match result {
        Ok(val) => val,
        Err(err) => tool_error(format!("{err:#}")),
    }
}

fn format_listen_tool_response(mut response: Value, wav_path: &Path) -> Result<Value> {
    let meta = std::fs::metadata(wav_path)
        .with_context(|| format!("Reading captured WAV metadata {}", wav_path.display()))?;
    if meta.len() > MAX_INLINE_MEDIA_BYTES {
        if let Some(listen) = response.get_mut("listen").and_then(Value::as_object_mut) {
            listen.insert("inline_media_omitted".into(), json!(true));
            listen.insert("inline_media_bytes".into(), json!(meta.len()));
            listen.insert(
                "inline_media_limit_bytes".into(),
                json!(MAX_INLINE_MEDIA_BYTES),
            );
        }
        return Ok(tool_text_ok(&response));
    }
    let bytes = cadence_core::store::read_bounded(wav_path, MAX_INLINE_MEDIA_BYTES)
        .with_context(|| format!("Reading captured WAV {}", wav_path.display()))?;
    let encoded = encode_base64(&bytes);
    let meta_text =
        serde_json::to_string_pretty(&response).unwrap_or_else(|_| response.to_string());
    Ok(json!({
        "content": [
            { "type": "text", "text": meta_text },
            { "type": "audio", "data": encoded, "mimeType": "audio/wav" }
        ],
        "isError": false,
    }))
}

/// Minimal RFC 4648 base64 encoder with zero external dependencies.
pub(crate) fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, remainder) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(TABLE[(n & 0x3F) as usize] as char);
    }
    match remainder {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc_4648_vectors() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
        assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn mcp_handshake_tools_list_and_notifications_follow_jsonrpc() {
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":4,"method":"unknown/method"}"#,
            "\n"
        );
        let mut out = Vec::new();
        serve_mcp_io(None, None, input.as_bytes(), &mut out).unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        // Notification produces zero output lines, so exactly 4 responses.
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[0]["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(lines[0]["result"]["serverInfo"]["name"], "cadence");
        assert_eq!(lines[1]["id"], 2);
        assert_eq!(lines[1]["result"], json!({}));
        assert_eq!(lines[2]["id"], 3);
        let tool_names: Vec<&str> = lines[2]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert_eq!(
            tool_names,
            vec![
                "cadence_state",
                "cadence_meters",
                "cadence_keys",
                "cadence_pointer",
                "cadence_screenshot",
                "cadence_action",
                "cadence_listen",
            ]
        );
        assert_eq!(lines[3]["id"], 4);
        assert_eq!(lines[3]["error"]["code"], -32601);
    }

    #[test]
    fn mcp_rejects_missing_or_wrong_jsonrpc_version() {
        let input = concat!(
            r#"{"id":1,"method":"ping"}"#,
            "\n",
            r#"{"jsonrpc":"1.0","id":2,"method":"ping"}"#,
            "\n"
        );
        let mut out = Vec::new();
        serve_mcp_io(None, None, input.as_bytes(), &mut out).unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[0]["error"]["code"], -32600);
        assert_eq!(lines[1]["id"], 2);
        assert_eq!(lines[1]["error"]["code"], -32600);
    }

    #[test]
    fn mcp_listen_omits_inline_audio_gracefully_above_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let big_wav = dir.path().join("oversized.wav");
        let file = std::fs::File::create(&big_wav).unwrap();
        file.set_len(MAX_INLINE_MEDIA_BYTES + 1).unwrap();
        drop(file);

        let response = json!({
            "ok": true,
            "listen": {
                "mode": "bars",
                "path": big_wav.display().to_string(),
            }
        });
        let tool_resp = format_listen_tool_response(response, &big_wav).unwrap();
        assert_eq!(tool_resp["isError"], false);
        let content = tool_resp["content"].as_array().unwrap();
        assert_eq!(
            content.len(),
            1,
            "oversized WAV must omit inline audio block without failing"
        );
        let parsed: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(parsed["listen"]["inline_media_omitted"], true);
        assert_eq!(
            parsed["listen"]["inline_media_limit_bytes"],
            MAX_INLINE_MEDIA_BYTES
        );
    }

    #[test]
    fn mcp_tool_argument_structs_reject_unknown_fields_and_document_pointer_grammar() {
        let tools = tool_definitions();
        let ptr_tool = tools
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "cadence_pointer")
            .unwrap();
        let shift_desc = ptr_tool["inputSchema"]["properties"]["shift"]["description"]
            .as_str()
            .unwrap();
        let alt_desc = ptr_tool["inputSchema"]["properties"]["alt"]["description"]
            .as_str()
            .unwrap();
        let btn_desc = ptr_tool["inputSchema"]["properties"]["button"]["description"]
            .as_str()
            .unwrap();
        assert!(shift_desc.contains("horizontal scroll"));
        assert!(!shift_desc.contains("vertical zoom"));
        assert!(alt_desc.contains("vertical zoom"));
        assert!(!alt_desc.contains("Shift+Wheel"));
        assert!(btn_desc.contains("middle") && btn_desc.contains("Marking-Menu"));

        for (tool, bad_args) in [
            ("cadence_state", json!({"compact": true, "bogus": 1})),
            ("cadence_meters", json!({"bogus": true})),
            ("cadence_keys", json!({"keys": ["Space"], "bogus": 1})),
            (
                "cadence_pointer",
                json!({"action": "click", "x": 10.0, "y": 20.0, "bogus": true}),
            ),
            ("cadence_screenshot", json!({"width": 800, "bogus": 1})),
            (
                "cadence_action",
                json!({"action": {"op": "get_state"}, "bogus": 1}),
            ),
            (
                "cadence_listen",
                json!({"mode": "bars", "start_bar": 1, "end_bar": 3, "bogus": 1}),
            ),
        ] {
            let err = build_tool_host_request(tool, bad_args).unwrap_err();
            assert!(
                format!("{err:#}").contains("unknown field"),
                "expected {tool} to reject unknown field, got: {err:#}"
            );
        }
    }

    #[test]
    fn serve_mcp_io_aborts_on_unbounded_non_newline_stream() {
        let reader = std::io::BufReader::new(std::io::repeat(b'x'));
        let mut writer = Vec::new();
        let err = serve_mcp_io(None, None, reader, &mut writer).unwrap_err();
        assert!(
            format!("{err:#}").contains("drain limit"),
            "expected bounded drain error from MCP loop, got: {err:#}"
        );
    }
}
