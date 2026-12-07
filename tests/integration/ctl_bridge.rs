//! Integration tests for live Unix `--ctl` (`CtlServer` + `cadence ctl`) and stdio
//! `cadence mcp` JSON-RPC 2.0 (`cadence_state`, `cadence_keys`, `cadence_pointer`,
//! `cadence_action`, `cadence_meters`, `cadence_listen`, and `cadence_screenshot`).

#![cfg(unix)]

use crate::common;
use cadence::host::{
    ctl::CtlServer,
    default_demo_project,
    mcp::serve_mcp_io,
    protocol::{DEFAULT_SCREENSHOT_HEIGHT, DEFAULT_SCREENSHOT_WIDTH},
    CapturedScreenshot, EngineRuntimeState, HeadlessOutcomeHooks, ScreenshotCapture,
};
use cadence_app::{view::AudioTelemetry, App, CoreHostIo};
use cadence_core::config::UserConfig;
use cadence_engine::audio::AudioRuntime;
use serde_json::{json, Value};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Minimal valid 1x1 RGBA PNG bytes for deterministic headless `ScreenshotCapture` testing
/// across both default builds and `--no-default-features` builds.
const MINIMAL_PNG_1X1: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, // PNG signature
    0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D', b'R', // IHDR length + type
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, // 1x1
    0x08, 0x06, 0x00, 0x00, 0x00, // 8-bit RGBA
    0x1F, 0x15, 0xC4, 0x89, // CRC
    0x00, 0x00, 0x00, 0x0A, b'I', b'D', b'A', b'T', // IDAT
    0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, // zlib stream
    0x0D, 0x0A, 0x2D, 0xB4, // CRC
    0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', // IEND
    0xAE, 0x42, 0x60, 0x82, // CRC
];

struct DeterministicPngCapture;

impl ScreenshotCapture for DeterministicPngCapture {
    fn capture(
        &mut self,
        app: &App,
        telemetry: &AudioTelemetry,
        out_path: &Path,
        width: Option<u32>,
        height: Option<u32>,
    ) -> anyhow::Result<CapturedScreenshot> {
        // Project the full `WorkspaceView` on every screenshot request to verify view projection!
        let view = app.workspace_view(telemetry);
        assert!(!view.chrome.title.is_empty());
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(out_path, MINIMAL_PNG_1X1)?;
        Ok(CapturedScreenshot {
            path: out_path.to_path_buf(),
            width: width.unwrap_or(DEFAULT_SCREENSHOT_WIDTH),
            height: height.unwrap_or(DEFAULT_SCREENSHOT_HEIGHT),
            scale: app.config().clamped_ui_scale(),
        })
    }
}

struct LiveCtlHarness {
    _tmp: tempfile::TempDir,
    sock_path: PathBuf,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl LiveCtlHarness {
    fn spawn() -> Self {
        let tmp = tempfile::Builder::new()
            .prefix("cdctl-")
            .tempdir_in("/tmp")
            .expect("short /tmp socket dir");
        let sock_path = tmp.path().join("ctl.sock");
        let ear_path = tmp.path().join("ear.wav");
        let eye_path = tmp.path().join("eye.png");

        let server =
            CtlServer::bind(sock_path.clone(), ear_path, eye_path).expect("bind CtlServer");
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);

        let worker = thread::Builder::new()
            .name("test-ctl-host".into())
            .spawn(move || {
                let project = default_demo_project(&UserConfig::default());
                let mut app = App::from_project(project, Arc::new(CoreHostIo));
                let mut audio = AudioRuntime::start_graph(app.project(), true)
                    .expect("start silent AudioRuntime");
                let mut runtime_state = EngineRuntimeState::default();
                let mut hooks = HeadlessOutcomeHooks;
                let mut capture = DeterministicPngCapture;

                while !worker_stop.load(Ordering::Acquire) {
                    let summary = server.poll_and_dispatch(
                        &mut app,
                        &mut audio,
                        &mut runtime_state,
                        &mut hooks,
                        Some(&mut capture),
                    );
                    if summary.quit {
                        break;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                audio.shutdown();
            })
            .expect("spawn ctl host thread");

        Self {
            _tmp: tmp,
            sock_path,
            stop,
            worker: Some(worker),
        }
    }
}

impl Drop for LiveCtlHarness {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn run_ctl_cli(sock: &Path, args: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_cadence"))
        .current_dir(common::repo_root())
        .arg("ctl")
        .arg("--sock")
        .arg(sock)
        .args(args)
        .output()
        .expect("spawn cadence ctl");
    assert!(
        out.status.success(),
        "cadence ctl {:?} failed: stdout={} stderr={}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("parse cadence ctl JSON response")
}

#[test]
fn ctl_cli_drives_state_keys_action_meters_listen_and_screenshot() {
    let harness = LiveCtlHarness::spawn();
    let sock = &harness.sock_path;

    // 1. `cadence ctl state --compact` (opens canonical open-graph showcase + Starfield/Lens fields)
    let st = run_ctl_cli(sock, &["state", "--compact"]);
    assert_eq!(st["ok"], true);
    let rev0 = st["revision"].as_u64().expect("initial revision");
    assert_eq!(st["title"], "Canonical Open-Graph Studio");
    assert_eq!(st["workspace_mode"], "map");
    assert_eq!(st["focus_id"]["kind"], "node");
    assert!(st["center_id"].as_u64().is_some());
    assert!((st["cam_zoom"].as_f64().unwrap() - 1.0).abs() < 1e-5);
    assert_eq!(st["pan"].as_array().unwrap().len(), 2);
    assert!(st["lens_kind"].is_null());
    assert_eq!(st["lens_stack_depth"], 0);
    assert_eq!(st["ribbon_visible"], true);
    assert!(st["focused_moon"].is_null());
    assert_eq!(st["font_family"], "intel_one_mono");
    assert!((st["ui_scale"].as_f64().unwrap() - 1.0).abs() < 1e-5);

    // 2. `cadence ctl action` with optimistic `--expected-revision`
    let act = run_ctl_cli(
        sock,
        &[
            "action",
            r#"{"op":"set_tempo","bpm":132.0}"#,
            "--expected-revision",
            &rev0.to_string(),
            "--compact",
        ],
    );
    assert_eq!(act["ok"], true);
    let rev1 = act["revision"].as_u64().unwrap();
    assert_eq!(rev1, rev0 + 1);
    assert!((act["bpm"].as_f64().unwrap() - 132.0).abs() < 1e-6);

    // Stale `--expected-revision` must fail cleanly without mutating state.
    let stale_out = Command::new(env!("CARGO_BIN_EXE_cadence"))
        .current_dir(common::repo_root())
        .args([
            "ctl",
            "--sock",
            sock.to_str().unwrap(),
            "action",
            r#"{"op":"set_tempo","bpm":90.0}"#,
            "--expected-revision",
            &rev0.to_string(),
        ])
        .output()
        .unwrap();
    assert!(
        !stale_out.status.success(),
        "stale expected_revision must fail"
    );

    // 3. `cadence ctl keys` (`t p` starts playback via Transport radial!)
    let keys_resp = run_ctl_cli(sock, &["keys", "t", "p"]);
    assert_eq!(keys_resp["ok"], true);
    thread::sleep(Duration::from_millis(25)); // allow paced silent audio worker to latch Play intent

    // 4. `cadence ctl meters`
    let meters = run_ctl_cli(sock, &["meters"]);
    assert_eq!(meters["ok"], true);
    assert_eq!(meters["playing"], true);
    assert!(meters["bus_meters"].is_array());
    assert!(meters["health"]["sample_rate"].as_u64().unwrap() >= 24_000);

    // 5. `cadence ctl listen --bars 1..2` (offline bar render) AND `--live 0.25` (real-time speaker tap!)
    let bars_wav = harness._tmp.path().join("bars.wav");
    let listen_bars = run_ctl_cli(
        sock,
        &[
            "listen",
            "--bars",
            "1..2",
            "--sr",
            "24000",
            "--out",
            bars_wav.to_str().unwrap(),
        ],
    );
    assert_eq!(listen_bars["ok"], true);
    assert!(bars_wav.is_file());

    let live_wav = harness._tmp.path().join("live.wav");
    let listen_live = run_ctl_cli(
        sock,
        &[
            "listen",
            "--live",
            "0.25",
            "--out",
            live_wav.to_str().unwrap(),
        ],
    );
    assert_eq!(listen_live["ok"], true);
    assert!(live_wav.is_file());

    // 6. `cadence ctl screenshot` (includes Starfield/Lens telemetry metadata)
    let shot_png = harness._tmp.path().join("frame.png");
    let shot = run_ctl_cli(
        sock,
        &[
            "screenshot",
            "--width",
            "1280",
            "--height",
            "800",
            "--out",
            shot_png.to_str().unwrap(),
        ],
    );
    assert_eq!(shot["ok"], true);
    assert!(shot_png.is_file());
    assert_eq!(shot["screenshot"]["width"], 1280);
    assert_eq!(shot["screenshot"]["height"], 800);
    assert_eq!(shot["screenshot"]["workspace_mode"], "map");
    assert_eq!(shot["screenshot"]["font_family"], "intel_one_mono");

    // 7. `cadence ctl pointer` (wheel zoom + drag pan + Enter Lens + pointer back/forward)
    let wheel = run_ctl_cli(
        sock,
        &[
            "pointer",
            r#"{"kind":"wheel","x":640.0,"y":360.0,"delta_y":1.0}"#,
        ],
    );
    assert_eq!(wheel["ok"], true);
    assert_eq!(wheel["pointer"]["handled"], true);
    assert_eq!(wheel["pointer"]["effect"], "map_zoom");
    assert!(wheel["cam_zoom"].as_f64().unwrap() > 1.05);

    let drag = run_ctl_cli(
        sock,
        &[
            "pointer",
            r#"{"kind":"drag","x":640.0,"y":360.0,"to_x":520.0,"to_y":300.0,"button":"left"}"#,
        ],
    );
    assert_eq!(drag["ok"], true);
    assert_eq!(drag["pointer"]["handled"], true);
    assert_eq!(drag["pointer"]["effect"], "map_pan");
    assert!(drag["pan"][0].as_f64().unwrap().abs() > 1.0);

    // Dive into the boot Hero's BodeEq Lens via `Enter`, then test pointer `back` & `forward`.
    let in_lens = run_ctl_cli(sock, &["keys", "Enter"]);
    assert_eq!(in_lens["workspace_mode"], "lens");
    assert_eq!(in_lens["lens_kind"], "bode_eq");
    assert_eq!(in_lens["lens_stack_depth"], 1);

    let back = run_ctl_cli(sock, &["pointer", r#"{"kind":"back"}"#]);
    assert_eq!(back["ok"], true);
    assert_eq!(back["pointer"]["effect"], "pop_lens");
    assert_eq!(back["workspace_mode"], "map");
    assert_eq!(back["lens_stack_depth"], 0);
    assert!(back["lens_kind"].is_null());

    let forward = run_ctl_cli(sock, &["pointer", r#"{"kind":"forward"}"#]);
    assert_eq!(forward["ok"], true);
    assert_eq!(forward["pointer"]["effect"], "forward_lens");
    assert_eq!(forward["workspace_mode"], "lens");
    assert_eq!(forward["lens_kind"], "bode_eq");
    assert_eq!(forward["lens_stack_depth"], 1);

    // Toggle Ribbon visibility (`g r`) and Corner Moon focus (`Alt+1` -> TR) and verify live telemetry.
    let ribbon_off = run_ctl_cli(sock, &["keys", "g", "r"]);
    assert_eq!(ribbon_off["ribbon_visible"], false);
    let moon_tr = run_ctl_cli(sock, &["keys", "Alt+1"]);
    assert_eq!(moon_tr["focused_moon"], "top_right");
}

#[test]
fn mcp_jsonrpc_stdio_serves_all_seven_cadence_tools_end_to_end() {
    let harness = LiveCtlHarness::spawn();
    let sock = &harness.sock_path;
    let mcp_wav = harness._tmp.path().join("mcp_ear.wav");
    let mcp_png = harness._tmp.path().join("mcp_eye.png");

    let requests = [
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {}
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "cadence_state", "arguments": { "compact": true } }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "cadence_action",
                "arguments": {
                    "action": { "op": "set_title", "title": "MCP Driven Song" },
                    "compact": true
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "cadence_keys",
                "arguments": { "keys": ["t", "v"] }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "cadence_pointer",
                "arguments": {
                    "kind": "wheel",
                    "x": 640.0,
                    "y": 360.0,
                    "delta_y": 1.0,
                    "modifiers": { "shift": false }
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": { "name": "cadence_meters", "arguments": {} }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": {
                "name": "cadence_listen",
                "arguments": {
                    "mode": "bars",
                    "start_bar": 1,
                    "end_bar": 2,
                    "sample_rate": 24000,
                    "out_path": mcp_wav.to_str().unwrap()
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {
                "name": "cadence_screenshot",
                "arguments": {
                    "width": DEFAULT_SCREENSHOT_WIDTH,
                    "height": DEFAULT_SCREENSHOT_HEIGHT,
                    "out_path": mcp_png.to_str().unwrap()
                }
            }
        }),
    ];

    let mut stdin_bytes = Vec::new();
    for req in &requests {
        serde_json::to_writer(&mut stdin_bytes, req).unwrap();
        stdin_bytes.push(b'\n');
    }

    let mut stdout_bytes = Vec::new();
    serve_mcp_io(
        Some(sock),
        None,
        Cursor::new(stdin_bytes),
        &mut stdout_bytes,
    )
    .expect("serve_mcp_io");

    let responses: Vec<Value> = String::from_utf8(stdout_bytes)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(responses.len(), 9, "expected 9 JSON-RPC responses");

    // Verify `tools/list` advertises all 7 MCP tools including `cadence_pointer`.
    let tool_names: Vec<&str> = responses[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for expected in [
        "cadence_state",
        "cadence_meters",
        "cadence_keys",
        "cadence_pointer",
        "cadence_screenshot",
        "cadence_action",
        "cadence_listen",
    ] {
        assert!(
            tool_names.contains(&expected),
            "MCP tools/list missing {expected}: {tool_names:?}"
        );
    }

    // Every `tools/call` response (`id` 3..=9) must succeed (`isError != true`).
    for resp in &responses[2..9] {
        assert_ne!(
            resp["result"]["isError"],
            json!(true),
            "MCP tool call failed: {resp}"
        );
    }

    // Verify `cadence_state` includes Starfield/Lens telemetry fields.
    let state_payload: Value = serde_json::from_str(
        responses[2]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(state_payload["title"], "Canonical Open-Graph Studio");
    assert_eq!(state_payload["workspace_mode"], "map");
    assert_eq!(state_payload["ribbon_visible"], true);
    assert_eq!(state_payload["font_family"], "intel_one_mono");

    // Verify `cadence_pointer` updated `cam_zoom` cleanly and returned structured telemetry.
    let pointer_payload: Value = serde_json::from_str(
        responses[5]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(pointer_payload["pointer"]["kind"], "wheel");
    assert_eq!(pointer_payload["pointer"]["handled"], true);
    assert!(pointer_payload["cam_zoom"].as_f64().unwrap() > 1.05);

    // Verify `cadence_action` updated title and `cadence_listen` + `cadence_screenshot` wrote files & inline PNG!
    let action_text = responses[3]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(action_text.contains("MCP Driven Song"));
    assert!(mcp_wav.is_file());
    assert!(mcp_png.is_file());
    let shot_blocks = responses[8]["result"]["content"].as_array().unwrap();
    assert!(
        shot_blocks
            .iter()
            .any(|b| b["type"] == "image" && b["mimeType"] == "image/png"),
        "cadence_screenshot must return an inline image/png MCP content block"
    );

    // Also smoke-test the `cadence mcp --sock <sock>` subprocess binary entrypoint.
    let mut child = Command::new(env!("CARGO_BIN_EXE_cadence"))
        .current_dir(common::repo_root())
        .args(["mcp", "--sock", sock.to_str().unwrap()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn cadence mcp");
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":99,"method":"tools/call","params":{{"name":"cadence_state","arguments":{{"compact":true}}}}}}"#
        )
        .unwrap();
    }
    let mcp_out = child.wait_with_output().unwrap();
    assert!(mcp_out.status.success());
    let mcp_line: Value = serde_json::from_slice(&mcp_out.stdout).unwrap();
    assert_eq!(mcp_line["id"], 99);
    assert!(mcp_line["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("MCP Driven Song"));
}
