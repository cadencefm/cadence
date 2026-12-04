//! Stdio Model Context Protocol (MCP) JSON-RPC 2.0 server bridging directly onto
//! Cadence's live `--ctl` Unix domain socket (`HostRequest` SPOT).
//!
//! Zero external runtime dependencies: reads newline-delimited JSON-RPC 2.0 frames
//! on stdin, dispatches each tool call through [`send_ctl_request`], and returns
//! typed MCP content blocks — including inline `image/png` blocks for live GUI
//! screenshots.
use super::ctl::{resolve_ctl_socket, send_ctl_request};
use super::protocol::{
    read_bounded_line, write_json_line, HostRequest, ListenRequest, PointerRequest, RequestLine,
    ScreenshotRequest, DEFAULT_LISTEN_SAMPLE_RATE, MAX_LIVE_LISTEN_SECS, MAX_SCREENSHOT_HEIGHT,
    MAX_SCREENSHOT_WIDTH, MIN_LIVE_LISTEN_SECS, MIN_SCREENSHOT_DIM,
};
use anyhow::{bail, Context, Result};
use cadence_app::{Action, KeySequence};
use cadence_core::runtime::{MAX_AUDIO_SAMPLE_RATE_HZ, MIN_AUDIO_SAMPLE_RATE_HZ};
use cadence_core::store::MAX_RECOVERY_BYTES;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
const MAX_MCP_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_INLINE_MEDIA_BYTES: u64 = MAX_RECOVERY_BYTES;
const INITIAL_MCP_LINE_CAPACITY: usize = 4096;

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
    let mut line = Vec::with_capacity(INITIAL_MCP_LINE_CAPACITY);
    loop {
        match read_bounded_line(&mut reader, &mut line, MAX_MCP_REQUEST_BYTES, true)
            .context("Reading MCP JSON-RPC message")?
        {
            RequestLine::Eof => break,
            RequestLine::Oversized => {
                let err = jsonrpc_error(
                    Value::Null,
                    -32600,
                    &format!(
                        "MCP JSON-RPC message exceeds {} MiB limit",
                        MAX_MCP_REQUEST_BYTES / (1024 * 1024)
                    ),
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
                    "instructions": "Controls a live Cadence GUI session started with `--ctl`. Use `cadence_keys` for zero-delimiter keyboard strokes/text/events, `cadence_pointer` for typed mouse/trackpad gestures (wheel zoom, map pan, lens back/forward, clicks), `cadence_screenshot` to inspect the live rendered frame inline, `cadence_action` for typed mutations, `cadence_listen` to render/tap stereo audio with telemetry, and `cadence_state`/`cadence_meters` to inspect live Starfield/Lens state and levels."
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
            "description": "Inspect live Cadence session state, revision, Starfield camera/focus, active Lens, Ribbon, Corner Moons, and typography settings.",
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
            "description": "Fetch live Bus peaks, headroom/clip flags, Compressor/Limiter gain reduction, Master levels, transport, and audio health.",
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
                        "description": "Ordered key steps: 1-char string (\"f\", \"e\", \"t\"), named/chord string (\"Enter\", \"Esc\", \"Ctrl+Shift+j\", \"Ctrl+p\"), {\"text\": \"...\"}, or {\"key\": \"z\", \"kind\": \"press\"|\"repeat\"|\"release\"}.",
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
            "description": "Dispatch a typed pointer gesture (move, down, up, click, dblclick, drag, wheel, back, forward) to the live session and return pointer telemetry plus updated Starfield/Lens state.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": {
                        "type": "string",
                        "enum": ["move", "down", "up", "click", "dblclick", "drag", "wheel", "back", "forward"],
                        "description": "Pointer gesture kind."
                    },
                    "x": {
                        "type": "number",
                        "default": 0.0,
                        "description": "Logical viewport X coordinate in pixels."
                    },
                    "y": {
                        "type": "number",
                        "default": 0.0,
                        "description": "Logical viewport Y coordinate in pixels."
                    },
                    "to_x": {
                        "type": "number",
                        "description": "Destination logical X coordinate in pixels (required for kind='drag')."
                    },
                    "to_y": {
                        "type": "number",
                        "description": "Destination logical Y coordinate in pixels (required for kind='drag')."
                    },
                    "delta_y": {
                        "type": "number",
                        "description": "Vertical scroll wheel delta in logical steps (required for kind='wheel')."
                    },
                    "button": {
                        "type": "string",
                        "enum": ["left", "right", "middle"],
                        "default": "left",
                        "description": "Mouse button identifier (default 'left')."
                    },
                    "modifiers": {
                        "type": "object",
                        "properties": {
                            "shift": { "type": "boolean", "default": false },
                            "ctrl": { "type": "boolean", "default": false },
                            "alt": { "type": "boolean", "default": false },
                            "meta": { "type": "boolean", "default": false }
                        },
                        "additionalProperties": false,
                        "description": "Optional keyboard modifier flags."
                    },
                    "expected_revision": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Optional optimistic revision guard."
                    },
                    "compact": {
                        "type": "boolean",
                        "description": "Return compact StateReport instead of full project JSON (default true).",
                        "default": true
                    }
                },
                "required": ["kind"],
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
                        "minimum": MIN_SCREENSHOT_DIM,
                        "maximum": MAX_SCREENSHOT_WIDTH,
                        "description": "Optional pixel width override (defaults to live window width)."
                    },
                    "height": {
                        "type": "integer",
                        "minimum": MIN_SCREENSHOT_DIM,
                        "maximum": MAX_SCREENSHOT_HEIGHT,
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
                        "description": "Typed Action payload (e.g. {\"op\":\"set_play\",\"playing\":true} or {\"op\":\"set_tempo\",\"bpm\":128.0})."
                    },
                    "expected_revision": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Optional optimistic revision guard."
                    },
                    "compact": {
                        "type": "boolean",
                        "description": "Return compact StateReport instead of full project JSON (default true).",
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
                        "description": "Optional temporary solo node/group names or IDs for mode='bars' (never mutates GUI state)."
                    },
                    "seconds": {
                        "type": "number",
                        "minimum": MIN_LIVE_LISTEN_SECS,
                        "maximum": MAX_LIVE_LISTEN_SECS,
                        "description": "Capture duration in seconds (required for mode='live')."
                    },
                    "sample_rate": {
                        "type": "integer",
                        "minimum": MIN_AUDIO_SAMPLE_RATE_HZ,
                        "maximum": MAX_AUDIO_SAMPLE_RATE_HZ,
                        "default": DEFAULT_LISTEN_SAMPLE_RATE,
                        "description": format!("Output WAV sample rate in Hz (default {DEFAULT_LISTEN_SAMPLE_RATE}).")
                    },
                    "out_path": {
                        "type": "string",
                        "description": "Optional destination WAV path (defaults to session ear.wav)."
                    },
                    "include_audio": {
                        "type": "boolean",
                        "description": format!(
                            "Include an inline base64 audio/wav content block in the tool response when within {} MiB (default true).",
                            MAX_INLINE_MEDIA_BYTES / (1024 * 1024)
                        ),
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

fn execute_tool_call(
    explicit_sock: Option<&Path>,
    explicit_session_dir: Option<&Path>,
    name: &str,
    args: Value,
) -> Value {
    let result = (|| -> Result<Value> {
        let sock = resolve_ctl_socket(explicit_sock, explicit_session_dir)?;
        let mut include_screenshot_image = false;
        let mut include_listen_audio = false;

        let request = match name {
            "cadence_state" => {
                let compact = args.get("compact").and_then(Value::as_bool).unwrap_or(true);
                HostRequest {
                    compact,
                    action: Some(Action::GetState { compact }),
                    ..HostRequest::default()
                }
            }
            "cadence_meters" => HostRequest {
                meters: true,
                ..HostRequest::default()
            },
            "cadence_keys" => {
                let raw_keys = args
                    .get("keys")
                    .cloned()
                    .context("cadence_keys requires 'keys' array")?;
                let keys: KeySequence = serde_json::from_value(raw_keys)
                    .context("Decoding cadence_keys 'keys' array")?;
                let expected_revision = args.get("expected_revision").and_then(Value::as_u64);
                let full = args.get("full").and_then(Value::as_bool).unwrap_or(false);
                HostRequest {
                    expected_revision,
                    compact: !full,
                    keys: Some(keys),
                    ..HostRequest::default()
                }
            }
            "cadence_pointer" => {
                let mut obj = args
                    .as_object()
                    .cloned()
                    .context("cadence_pointer arguments must be a JSON object")?;
                let expected_revision = obj.remove("expected_revision").and_then(|v| v.as_u64());
                let compact = obj
                    .remove("compact")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let pointer: PointerRequest = serde_json::from_value(Value::Object(obj))
                    .context("Decoding cadence_pointer request")?;
                HostRequest {
                    expected_revision,
                    compact,
                    pointer: Some(pointer),
                    ..HostRequest::default()
                }
            }
            "cadence_screenshot" => {
                let out_path = args
                    .get("out_path")
                    .and_then(Value::as_str)
                    .map(PathBuf::from);
                let width = args
                    .get("width")
                    .and_then(Value::as_u64)
                    .map(|v| u32::try_from(v).context("width exceeds u32"))
                    .transpose()?;
                let height = args
                    .get("height")
                    .and_then(Value::as_u64)
                    .map(|v| u32::try_from(v).context("height exceeds u32"))
                    .transpose()?;
                include_screenshot_image = args
                    .get("include_image")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                HostRequest {
                    screenshot: Some(ScreenshotRequest {
                        out_path,
                        width,
                        height,
                    }),
                    ..HostRequest::default()
                }
            }
            "cadence_action" => {
                let raw_action = args
                    .get("action")
                    .cloned()
                    .context("cadence_action requires 'action' object")?;
                let action: Action = serde_json::from_value(raw_action)
                    .context("Decoding cadence_action 'action'")?;
                let expected_revision = args.get("expected_revision").and_then(Value::as_u64);
                let compact = args.get("compact").and_then(Value::as_bool).unwrap_or(true);
                HostRequest {
                    expected_revision,
                    compact,
                    action: Some(action),
                    ..HostRequest::default()
                }
            }
            "cadence_listen" => {
                let mode = args
                    .get("mode")
                    .and_then(Value::as_str)
                    .context("cadence_listen requires 'mode' ('bars' or 'live')")?;
                let sample_rate = args
                    .get("sample_rate")
                    .and_then(Value::as_u64)
                    .map(|v| u32::try_from(v).context("sample_rate exceeds u32"))
                    .transpose()?
                    .unwrap_or(DEFAULT_LISTEN_SAMPLE_RATE);
                let out_path = args
                    .get("out_path")
                    .and_then(Value::as_str)
                    .map(PathBuf::from);
                include_listen_audio = args
                    .get("include_audio")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let listen = match mode {
                    "bars" => {
                        let start_bar = args
                            .get("start_bar")
                            .and_then(Value::as_u64)
                            .context("cadence_listen mode='bars' requires 'start_bar'")?;
                        let end_bar = args
                            .get("end_bar")
                            .and_then(Value::as_u64)
                            .context("cadence_listen mode='bars' requires 'end_bar'")?;
                        let solo: Vec<String> = args
                            .get("solo")
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|v| v.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default();
                        ListenRequest::Bars {
                            start_bar: u32::try_from(start_bar).context("start_bar exceeds u32")?,
                            end_bar: u32::try_from(end_bar).context("end_bar exceeds u32")?,
                            solo,
                            sample_rate,
                            out_path,
                        }
                    }
                    "live" => {
                        let seconds = args
                            .get("seconds")
                            .and_then(Value::as_f64)
                            .context("cadence_listen mode='live' requires 'seconds'")?;
                        ListenRequest::Live {
                            seconds,
                            sample_rate,
                            out_path,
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

        let response = send_ctl_request(&sock, &request)?;
        if response["ok"] != true {
            let err_msg = response["error"]
                .as_str()
                .or_else(|| response["audio_error"].as_str())
                .unwrap_or("Cadence control request failed");
            return Ok(tool_error(err_msg.to_owned()));
        }

        if include_screenshot_image {
            return attach_inline_media_or_fallback(response, "screenshot", "image", "image/png");
        }

        if include_listen_audio {
            return attach_inline_media_or_fallback(response, "listen", "audio", "audio/wav");
        }

        Ok(tool_text_ok(&response))
    })();

    match result {
        Ok(val) => val,
        Err(err) => tool_error(format!("{err:#}")),
    }
}

/// Attach an inline base64 media content block (`image/png` or `audio/wav`) when the
/// captured file fits within [`MAX_INLINE_MEDIA_BYTES`]; otherwise omit the inline
/// payload cleanly (`inline_media_omitted: true`) and return `tool_text_ok` so callers
/// can read `path` from disk without failing valid large captures.
fn attach_inline_media_or_fallback(
    mut response: Value,
    section_key: &str,
    media_type: &str,
    mime_type: &str,
) -> Result<Value> {
    let Some(path_str) = response
        .get(section_key)
        .and_then(|s| s.get("path"))
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return Ok(tool_text_ok(&response));
    };
    let path = Path::new(&path_str);
    let file_len = std::fs::metadata(path)
        .with_context(|| format!("Inspecting captured {media_type} {path_str}"))?
        .len();
    if file_len > MAX_INLINE_MEDIA_BYTES {
        if let Some(section) = response.get_mut(section_key).and_then(Value::as_object_mut) {
            section.insert("inline_media_omitted".into(), Value::Bool(true));
            section.insert(
                "inline_media_max_bytes".into(),
                json!(MAX_INLINE_MEDIA_BYTES),
            );
        }
        return Ok(tool_text_ok(&response));
    }
    match cadence_core::store::read_bounded(path, MAX_INLINE_MEDIA_BYTES) {
        Ok(bytes) => {
            let encoded = encode_base64(&bytes);
            let meta_text =
                serde_json::to_string_pretty(&response).unwrap_or_else(|_| response.to_string());
            Ok(json!({
                "content": [
                    { "type": "text", "text": meta_text },
                    { "type": media_type, "data": encoded, "mimeType": mime_type }
                ],
                "isError": false,
            }))
        }
        Err(_)
            if std::fs::metadata(path)
                .map(|m| m.len() > MAX_INLINE_MEDIA_BYTES)
                .unwrap_or(false) =>
        {
            if let Some(section) = response.get_mut(section_key).and_then(Value::as_object_mut) {
                section.insert("inline_media_omitted".into(), Value::Bool(true));
                section.insert(
                    "inline_media_max_bytes".into(),
                    json!(MAX_INLINE_MEDIA_BYTES),
                );
            }
            Ok(tool_text_ok(&response))
        }
        Err(err) => Err(err).with_context(|| format!("Reading captured {media_type} {path_str}")),
    }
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
    fn mcp_omits_inline_media_cleanly_when_capture_exceeds_16_mib() {
        let dir = tempfile::tempdir().unwrap();
        let small_wav = dir.path().join("small.wav");
        std::fs::write(&small_wav, b"RIFFdemo").unwrap();
        let inlined = attach_inline_media_or_fallback(
            json!({
                "ok": true,
                "listen": { "mode": "live", "path": small_wav.display().to_string() }
            }),
            "listen",
            "audio",
            "audio/wav",
        )
        .unwrap();
        assert_eq!(inlined["isError"], false);
        assert_eq!(inlined["content"].as_array().unwrap().len(), 2);
        assert_eq!(inlined["content"][1]["type"], "audio");
        assert_eq!(inlined["content"][1]["mimeType"], "audio/wav");

        let large_wav = dir.path().join("large.wav");
        let file = std::fs::File::create(&large_wav).unwrap();
        file.set_len(MAX_INLINE_MEDIA_BYTES + 1).unwrap();
        drop(file);

        let fallback = attach_inline_media_or_fallback(
            json!({
                "ok": true,
                "listen": { "mode": "live", "path": large_wav.display().to_string() }
            }),
            "listen",
            "audio",
            "audio/wav",
        )
        .unwrap();
        assert_eq!(fallback["isError"], false);
        let content = fallback["content"].as_array().unwrap();
        assert_eq!(content.len(), 1);
        assert_eq!(content[0]["type"], "text");
        let payload: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(payload["listen"]["inline_media_omitted"], true);
        assert_eq!(
            payload["listen"]["inline_media_max_bytes"],
            MAX_INLINE_MEDIA_BYTES
        );
    }
}
