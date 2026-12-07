//! Unified JSONL host protocol SPOT shared by `--script`, `--stdio`, live GUI
//! `--ctl`, and `cadence mcp`.
//!
//! When connected to a live [`AudioRuntime`] (`--stdio`), a reader thread feeds
//! incoming lines over a bounded channel so the host ticks `observe_live_engine`
//! every ~16 ms while idle, landing section cues, vamp wraps, and capture drains
//! automatically without waiting for another stdin line.

mod capture;
mod io_loop;

pub(crate) use capture::{
    insert_meter_telemetry_fields, serialize_compact_state_json, StereoLevelSummary,
};
pub use capture::{
    LiveListenJob, MAX_LISTEN_BARS, MAX_SCREENSHOT_HEIGHT, MAX_SCREENSHOT_WIDTH, MIN_SCREENSHOT_DIM,
};
pub(crate) use io_loop::{oversized_request_message, write_json_line};
pub use io_loop::{
    process_requests, process_requests_with_session, process_requests_with_take, read_bounded_line,
    read_request_line, RequestLine,
};

use super::{EngineRuntimeState, OutcomeHooks};
use anyhow::{bail, ensure, Result};
use cadence_app::view::AudioTelemetry;
use cadence_app::{Action, App, AppOutcome, HostCommand, KeySequence};
use cadence_core::config::{DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH};
use cadence_core::graph::{ClusterEndpoint, GroupId, NodeId};
use cadence_core::runtime::{
    AudioSnapshot, DEFAULT_SAMPLE_RATE_HZ, MAX_AUDIO_SAMPLE_RATE_HZ, MIN_AUDIO_SAMPLE_RATE_HZ,
};
use cadence_engine::audio::AudioRuntime;
#[cfg(feature = "gui")]
use capture::build_request_telemetry;
use capture::{
    active_tempo_and_meter, execute_listen_bars, execute_screenshot, finish_state_response,
    insert_starfield_state_fields, StateResponseOptions, TapBusyGuard,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub const DEFAULT_LISTEN_SAMPLE_RATE: u32 = 24_000;
pub const MIN_LIVE_LISTEN_SECS: f64 = 0.25;
pub const MAX_LIVE_LISTEN_SECS: f64 = 30.0;
pub const DEFAULT_SCREENSHOT_WIDTH: u32 = DEFAULT_WINDOW_WIDTH;
pub const DEFAULT_SCREENSHOT_HEIGHT: u32 = DEFAULT_WINDOW_HEIGHT;
pub const MAX_REQUEST_BYTES: usize = 65_536;
#[cfg(not(feature = "gui"))]
const MAX_POINTER_WHEEL_STEPS: f32 = 6.0;

/// Tagged Starfield cursor endpoint report distinguishing individual nodes from folded groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FocusEndpointReport {
    Node { id: NodeId },
    FoldedGroup { id: GroupId },
}

impl From<ClusterEndpoint> for FocusEndpointReport {
    #[inline]
    fn from(endpoint: ClusterEndpoint) -> Self {
        match endpoint {
            ClusterEndpoint::Node(id) => Self::Node { id },
            ClusterEndpoint::FoldedGroup(id) => Self::FoldedGroup { id },
        }
    }
}

/// Pointer gesture kind accepted by `--ctl`, `--script`, `--stdio`, and `cadence mcp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerKind {
    Move,
    Down,
    Up,
    Click,
    Dblclick,
    Drag,
    Wheel,
    Back,
    Forward,
}

/// Mouse button identifier for [`PointerRequest`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    #[default]
    Left,
    Right,
    Middle,
}

/// Keyboard modifier flags attached to a [`PointerRequest`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerModifiers {
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub meta: bool,
}

/// Typed pointer gesture request dispatched over `--ctl`, `--script`, `--stdio`, and `cadence mcp`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerRequest {
    pub kind: PointerKind,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_y: Option<f32>,
    #[serde(default)]
    pub button: PointerButton,
    #[serde(default)]
    pub modifiers: PointerModifiers,
}

fn default_listen_sample_rate() -> u32 {
    DEFAULT_LISTEN_SAMPLE_RATE
}

/// Listen capture request: deterministic offline bar-range rendering from live
/// in-memory state (`Bars`), or real-time lock-free speaker tap capture (`Live`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum ListenRequest {
    /// Render exact 1-based half-open `[start_bar..end_bar)` window from the live
    /// in-memory `Project` + `live_values` (applying temporary `solo` on a clone).
    Bars {
        start_bar: u32,
        end_bar: u32,
        #[serde(default)]
        solo: Vec<String>,
        #[serde(default = "default_listen_sample_rate")]
        sample_rate: u32,
        #[serde(default)]
        out_path: Option<PathBuf>,
    },
    /// Capture live speaker output via `AudioRuntime`'s lock-free SPSC stereo tap ring.
    Live {
        seconds: f64,
        #[serde(default = "default_listen_sample_rate")]
        sample_rate: u32,
        #[serde(default)]
        out_path: Option<PathBuf>,
    },
}

/// Request to capture a PNG screenshot of the live GUI (or headless GPU) frame.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotRequest {
    /// Destination PNG path (defaults to `<session_dir>/eye.png`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_path: Option<PathBuf>,
    /// Optional pixel width override (`64..=7680`). Defaults to live window width (or `1440` headless).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Optional pixel height override (`64..=4320`). Defaults to live window height (or `900` headless).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// Captured PNG metadata returned by a screenshot provider (`WindowGpu` or `HeadlessGpu`).
#[derive(Clone, Debug)]
pub struct CapturedScreenshot {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

/// Capability supplied by a live GPU host (`WindowGpu` `FrameCapture`) to render the active
/// `WorkspaceView` into a PNG and dispatch live `HitMap` pointer gestures.
pub trait ScreenshotCapture {
    fn capture(
        &mut self,
        app: &App,
        telemetry: &AudioTelemetry,
        out_path: &Path,
        width: Option<u32>,
        height: Option<u32>,
    ) -> Result<CapturedScreenshot>;

    #[cfg(feature = "gui")]
    fn dispatch_pointer(
        &mut self,
        _app: &mut App,
        _telemetry: &AudioTelemetry,
        _gesture: cadence_gui::SyntheticPointerGesture,
    ) -> Option<cadence_gui::PointerDispatchResult> {
        None
    }
}

/// One unified request envelope shared by `--script`, `--stdio`, `--ctl`, and `cadence mcp`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<u64>,
    #[serde(default)]
    pub compact: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<KeySequence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer: Option<PointerRequest>,
    #[serde(default)]
    pub meters: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listen: Option<ListenRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot: Option<ScreenshotRequest>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quit: bool,
}

/// Execution context passed into [`execute_host_request`].
pub struct HostRequestContext<'a, 'c> {
    pub audio: Option<&'a mut AudioRuntime>,
    pub runtime_state: &'a mut EngineRuntimeState,
    pub default_ear_path: PathBuf,
    pub default_eye_path: PathBuf,
    pub live_tap_busy: Option<&'a Arc<AtomicBool>>,
    pub capture_screenshot: Option<&'a mut (dyn ScreenshotCapture + 'c)>,
}

/// Result of dispatching a single [`HostRequest`].
pub enum HostRequestOutcome {
    Immediate {
        response: serde_json::Value,
        mutated: bool,
        quit: bool,
        failed: bool,
    },
    /// Non-blocking live speaker tap job ready to run on a background thread (`--ctl`)
    /// or synchronously (`--stdio`).
    DeferredLiveListen(LiveListenJob),
}

pub(super) fn error_response(
    id: Option<serde_json::Value>,
    revision: u64,
    msg: impl Into<String>,
) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "ok": false,
        "revision": revision,
        "error": msg.into(),
    })
}

fn has_fatal_side_effect(outcome: &AppOutcome) -> bool {
    outcome.commands.iter().any(|cmd| {
        matches!(
            cmd,
            HostCommand::ExportWav { .. }
                | HostCommand::ReconfigureAudioStream(_)
                | HostCommand::ReconfigureAudioInput { .. }
                | HostCommand::SetCaptureArmed(_)
        )
    })
}

/// Dispatch a parsed [`HostRequest`] against `app` using one unified SPOT shared by
/// `--script`, `--stdio`, live GUI `--ctl`, and `cadence mcp`.
pub fn execute_host_request(
    app: &mut App,
    request: HostRequest,
    ctx: &mut HostRequestContext<'_, '_>,
    hooks: &mut dyn OutcomeHooks,
) -> HostRequestOutcome {
    let id = request.id.clone();

    let op_count = usize::from(request.action.is_some())
        + usize::from(request.keys.is_some())
        + usize::from(request.pointer.is_some())
        + usize::from(request.meters)
        + usize::from(request.listen.is_some())
        + usize::from(request.screenshot.is_some())
        + usize::from(request.quit);
    if op_count == 0 {
        return HostRequestOutcome::Immediate {
            response: error_response(
                id,
                app.revision(),
                "Request must specify one of: action, keys, pointer, meters, listen, screenshot, or quit",
            ),
            mutated: false,
            quit: false,
            failed: true,
        };
    }
    if op_count > 1 {
        return HostRequestOutcome::Immediate {
            response: error_response(
                id,
                app.revision(),
                "Request may specify only one of: action, keys, pointer, meters, listen, screenshot, or quit",
            ),
            mutated: false,
            quit: false,
            failed: true,
        };
    }

    if let Some(expected) = request.expected_revision {
        if expected != app.revision() {
            return HostRequestOutcome::Immediate {
                response: error_response(
                    id,
                    app.revision(),
                    format!(
                        "Revision conflict: expected {expected}, current {}",
                        app.revision()
                    ),
                ),
                mutated: false,
                quit: false,
                failed: true,
            };
        }
    }

    if request.quit {
        return HostRequestOutcome::Immediate {
            response: serde_json::json!({
                "id": id,
                "ok": true,
                "revision": app.revision(),
                "quit": true,
            }),
            mutated: false,
            quit: true,
            failed: false,
        };
    }

    if let Some(shot_req) = request.screenshot {
        return match execute_screenshot(app, shot_req, ctx) {
            Ok(captured) => {
                let mut shot_meta = serde_json::json!({
                    "path": captured.path.display().to_string(),
                    "width": captured.width,
                    "height": captured.height,
                    "scale": captured.scale,
                    "mode": app.mode_name(),
                    "center_node": app.nav().center_id,
                    "active_section": app.nav().active_section,
                    "status": app.status(),
                });
                if let Some(obj) = shot_meta.as_object_mut() {
                    insert_starfield_state_fields(obj, app);
                }
                HostRequestOutcome::Immediate {
                    response: serde_json::json!({
                        "id": id,
                        "ok": true,
                        "revision": app.revision(),
                        "screenshot": shot_meta,
                    }),
                    mutated: false,
                    quit: false,
                    failed: false,
                }
            }
            Err(err) => HostRequestOutcome::Immediate {
                response: error_response(id, app.revision(), format!("{err:#}")),
                mutated: false,
                quit: false,
                failed: true,
            },
        };
    }

    if let Some(pointer_req) = request.pointer {
        let prev_rev = app.revision();
        return match execute_pointer_request(app, pointer_req, ctx) {
            Ok((pointer_meta, outcome, mutated)) => {
                let had_export = outcome
                    .commands
                    .iter()
                    .any(|c| matches!(c, HostCommand::ExportWav { .. }));
                let had_fatal_side_effect = has_fatal_side_effect(&outcome);
                let changed =
                    mutated || outcome.revision != prev_rev || !outcome.commands.is_empty();
                let quit = outcome.quit;
                let mut host_error = None;
                if changed {
                    if let Err(err) = ctx.runtime_state.apply_outcome(
                        app,
                        ctx.audio.as_deref_mut(),
                        &outcome,
                        hooks,
                    ) {
                        host_error = Some(format!("{err:#}"));
                    }
                }
                let (mut response, failed) = finish_state_response(
                    app,
                    ctx,
                    hooks,
                    StateResponseOptions {
                        id,
                        compact: request.compact,
                        prefer_model_bpm: changed,
                        had_export,
                        had_fatal_side_effect,
                        host_error,
                        outcome,
                        keys_sent: None,
                    },
                );
                if let Some(obj) = response.as_object_mut() {
                    obj.insert("pointer".into(), pointer_meta);
                }
                HostRequestOutcome::Immediate {
                    response,
                    mutated: changed,
                    quit,
                    failed,
                }
            }
            Err(err) => HostRequestOutcome::Immediate {
                response: error_response(id, app.revision(), format!("{err:#}")),
                mutated: false,
                quit: false,
                failed: true,
            },
        };
    }

    if let Some(keys) = request.keys {
        let mut keys_sent = 0usize;
        let mut combined = AppOutcome {
            revision: app.revision(),
            dirty: app.dirty(),
            ..AppOutcome::default()
        };
        let mut host_error: Option<String> = None;
        let mut had_fatal_side_effect = false;
        let mut had_export = false;

        for &decoded in keys.decoded() {
            let step_out = cadence_app::router::dispatch_decoded_key(app, decoded);
            keys_sent += 1;
            had_export |= step_out
                .commands
                .iter()
                .any(|c| matches!(c, HostCommand::ExportWav { .. }));
            had_fatal_side_effect |= has_fatal_side_effect(&step_out);
            if let Err(err) =
                ctx.runtime_state
                    .apply_outcome(app, ctx.audio.as_deref_mut(), &step_out, hooks)
            {
                if host_error.is_none() {
                    host_error = Some(format!("{err:#}"));
                }
            }
            let quit = step_out.quit;
            combined.merge(step_out);
            if quit {
                break;
            }
        }

        let quit = combined.quit;
        let (response, failed) = finish_state_response(
            app,
            ctx,
            hooks,
            StateResponseOptions {
                id,
                compact: request.compact,
                prefer_model_bpm: keys_sent > 0,
                had_export,
                had_fatal_side_effect,
                host_error,
                outcome: combined,
                keys_sent: Some(keys_sent),
            },
        );
        return HostRequestOutcome::Immediate {
            response,
            mutated: keys_sent > 0,
            quit,
            failed,
        };
    }

    if request.meters {
        let (snap, telemetry, audio_opt, prefer_model) = if let Some(audio) = ctx.audio.as_deref() {
            let snap = audio.snapshot();
            let telemetry = ctx.runtime_state.build_telemetry(app, audio);
            (snap, telemetry, Some(audio), false)
        } else {
            let _ = ctx.runtime_state.ensure_plan(app, DEFAULT_SAMPLE_RATE_HZ);
            let telemetry = AudioTelemetry {
                playing: app.transport().playing,
                absolute_step: app.transport().step,
                ..AudioTelemetry::default()
            };
            (AudioSnapshot::default(), telemetry, None, true)
        };
        let plan = ctx.runtime_state.cached_plan();
        let step = telemetry.absolute_step;
        let (active_bpm, active_ts) = active_tempo_and_meter(
            app,
            plan,
            step,
            audio_opt,
            audio_opt.map(|_| &snap),
            prefer_model,
        );
        let mut response = serde_json::json!({
            "id": id,
            "ok": true,
            "revision": app.revision(),
            "playing": telemetry.playing,
            "step": step,
            "bpm": app.project().meta.bpm,
            "active_bpm": active_bpm,
            "time_signature": app.project().meta.time_signature,
            "active_time_signature": active_ts,
            "status": app.status(),
            "dirty": app.dirty(),
        });
        if let Some(obj) = response.as_object_mut() {
            insert_meter_telemetry_fields(obj, app, &snap, &telemetry, plan, audio_opt, true, None);
        }
        return HostRequestOutcome::Immediate {
            response,
            mutated: false,
            quit: false,
            failed: false,
        };
    }

    if let Some(listen) = request.listen {
        return match listen {
            ListenRequest::Bars {
                start_bar,
                end_bar,
                solo,
                sample_rate,
                out_path,
            } => {
                let dest = out_path.unwrap_or_else(|| ctx.default_ear_path.clone());
                let compile_ctx = ctx.runtime_state.compile_context();
                match execute_listen_bars(
                    app,
                    id.clone(),
                    start_bar,
                    end_bar,
                    &solo,
                    sample_rate,
                    dest,
                    &compile_ctx,
                ) {
                    Ok(response) => HostRequestOutcome::Immediate {
                        response,
                        mutated: false,
                        quit: false,
                        failed: false,
                    },
                    Err(err) => HostRequestOutcome::Immediate {
                        response: error_response(id, app.revision(), format!("{err:#}")),
                        mutated: false,
                        quit: false,
                        failed: true,
                    },
                }
            }
            ListenRequest::Live {
                seconds,
                sample_rate,
                out_path,
            } => {
                let Some(audio) = ctx.audio.as_deref() else {
                    return HostRequestOutcome::Immediate {
                        response: error_response(
                            id,
                            app.revision(),
                            "listen --live requires a running audio engine (use live GUI --ctl or --stdio; use listen --bars for offline rendering)",
                        ),
                        mutated: false,
                        quit: false,
                        failed: true,
                    };
                };
                if !seconds.is_finite() || seconds <= 0.0 {
                    return HostRequestOutcome::Immediate {
                        response: error_response(
                            id,
                            app.revision(),
                            "listen --live seconds must be a positive finite number",
                        ),
                        mutated: false,
                        quit: false,
                        failed: true,
                    };
                }
                if !(MIN_AUDIO_SAMPLE_RATE_HZ..=MAX_AUDIO_SAMPLE_RATE_HZ).contains(&sample_rate) {
                    return HostRequestOutcome::Immediate {
                        response: error_response(
                            id,
                            app.revision(),
                            format!(
                                "listen sample_rate must be between {MIN_AUDIO_SAMPLE_RATE_HZ} and {MAX_AUDIO_SAMPLE_RATE_HZ} Hz"
                            ),
                        ),
                        mutated: false,
                        quit: false,
                        failed: true,
                    };
                }
                if let Some(busy) = ctx.live_tap_busy {
                    if busy
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_err()
                    {
                        return HostRequestOutcome::Immediate {
                            response: error_response(
                                id,
                                app.revision(),
                                "Another live audio capture is already in progress; retry once it finishes",
                            ),
                            mutated: false,
                            quit: false,
                            failed: true,
                        };
                    }
                }
                let guard = TapBusyGuard {
                    tap: audio.tap_handle(),
                    busy: ctx.live_tap_busy.map(Arc::clone),
                };
                let clamped = seconds.clamp(MIN_LIVE_LISTEN_SECS, MAX_LIVE_LISTEN_SECS);
                let dest = out_path.unwrap_or_else(|| ctx.default_ear_path.clone());
                HostRequestOutcome::DeferredLiveListen(LiveListenJob {
                    id,
                    revision: app.revision(),
                    seconds: clamped,
                    sample_rate,
                    out_path: dest,
                    guard,
                })
            }
        };
    }

    let Some(mut action) = request.action else {
        unreachable!("op_count == 1");
    };
    let effective_compact = match &mut action {
        Action::GetState { compact } => {
            *compact |= request.compact;
            *compact
        }
        _ => request.compact,
    };
    let is_get_state = matches!(action, Action::GetState { .. });
    let prev_rev = app.revision();

    match app.apply(action) {
        Ok(outcome) => {
            let mut host_error: Option<String> = None;
            let had_fatal_side_effect = has_fatal_side_effect(&outcome);
            let had_export = outcome
                .commands
                .iter()
                .any(|c| matches!(c, HostCommand::ExportWav { .. }));
            let changed = outcome.revision != prev_rev || !outcome.commands.is_empty();
            let quit = outcome.quit;

            if !is_get_state {
                if let Err(err) =
                    ctx.runtime_state
                        .apply_outcome(app, ctx.audio.as_deref_mut(), &outcome, hooks)
                {
                    host_error = Some(format!("{err:#}"));
                }
            }

            let (response, failed) = finish_state_response(
                app,
                ctx,
                hooks,
                StateResponseOptions {
                    id,
                    compact: effective_compact,
                    prefer_model_bpm: changed,
                    had_export,
                    had_fatal_side_effect,
                    host_error,
                    outcome,
                    keys_sent: None,
                },
            );

            HostRequestOutcome::Immediate {
                response,
                mutated: !is_get_state,
                quit,
                failed,
            }
        }
        Err(error) => HostRequestOutcome::Immediate {
            response: error_response(id, app.revision(), format!("{error:#}")),
            mutated: false,
            quit: false,
            failed: true,
        },
    }
}

#[cfg(feature = "gui")]
fn hit_target_json(target: Option<cadence_gui::hit::HitTarget>) -> serde_json::Value {
    use cadence_gui::hit::HitTarget;
    match target {
        None => serde_json::Value::Null,
        Some(HitTarget::EmptySky) => serde_json::json!({ "kind": "empty_sky" }),
        Some(HitTarget::Node(id)) => serde_json::json!({ "kind": "node", "id": id }),
        Some(HitTarget::FoldedGroup(gid)) => {
            serde_json::json!({ "kind": "folded_group", "id": gid })
        }
        Some(HitTarget::GroupHaloFold(gid)) => {
            serde_json::json!({ "kind": "group_halo_fold", "id": gid })
        }
        Some(HitTarget::Port {
            node,
            port_index,
            is_output,
        }) => serde_json::json!({
            "kind": "port",
            "node": node,
            "port_index": port_index,
            "is_output": is_output,
        }),
        Some(HitTarget::Wire(id)) => serde_json::json!({ "kind": "wire", "id": id }),
        Some(HitTarget::RibbonStage(index)) => {
            serde_json::json!({ "kind": "ribbon_stage", "index": index })
        }
        Some(HitTarget::CornerMoon { quadrant, index }) => serde_json::json!({
            "kind": "corner_moon",
            "quadrant": quadrant,
            "index": index,
        }),
        Some(HitTarget::RadialPetal(index)) => {
            serde_json::json!({ "kind": "radial_petal", "index": index })
        }
        Some(HitTarget::ChromeControl(slot)) => {
            serde_json::json!({ "kind": "chrome_control", "slot": slot })
        }
        Some(HitTarget::LensStage) => serde_json::json!({ "kind": "lens_stage" }),
        Some(HitTarget::LensHandle(handle)) => serde_json::json!({
            "kind": "lens_handle",
            "handle": handle,
        }),
        Some(HitTarget::ModalBackdrop) => serde_json::json!({ "kind": "modal_backdrop" }),
        Some(HitTarget::SheetControl(control)) => {
            use cadence_gui::hit::SheetControl;
            match control {
                SheetControl::Card => {
                    serde_json::json!({ "kind": "sheet_control", "control": "card" })
                }
                SheetControl::Close => {
                    serde_json::json!({ "kind": "sheet_control", "control": "close" })
                }
                SheetControl::Tab(index) => {
                    serde_json::json!({ "kind": "sheet_control", "control": "tab", "index": index })
                }
                SheetControl::Search => {
                    serde_json::json!({ "kind": "sheet_control", "control": "search" })
                }
                SheetControl::ScopeTab(index) => {
                    serde_json::json!({ "kind": "sheet_control", "control": "scope_tab", "index": index })
                }
                SheetControl::AuditionToggle => {
                    serde_json::json!({ "kind": "sheet_control", "control": "audition_toggle" })
                }
                SheetControl::FilterRow(index) => {
                    serde_json::json!({ "kind": "sheet_control", "control": "filter_row", "index": index })
                }
                SheetControl::FormRow(index) => {
                    serde_json::json!({ "kind": "sheet_control", "control": "form_row", "index": index })
                }
            }
        }
        Some(HitTarget::ConfirmAction(button)) => {
            let action = match button {
                cadence_app::ConfirmButton::Accept => "accept",
                cadence_app::ConfirmButton::Cancel => "cancel",
                cadence_app::ConfirmButton::SaveAndContinue => "save_and_continue",
            };
            serde_json::json!({ "kind": "confirm_action", "button": action })
        }
        Some(HitTarget::ProvenanceAction(action)) => {
            serde_json::json!({ "kind": "provenance_action", "action": format!("{action:?}") })
        }
    }
}

#[cfg(feature = "gui")]
fn to_synthetic_gesture(req: PointerRequest) -> Result<cadence_gui::SyntheticPointerGesture> {
    let button = match req.button {
        PointerButton::Left => cadence_gui::PointerButtonKind::Left,
        PointerButton::Right => cadence_gui::PointerButtonKind::Right,
        PointerButton::Middle => cadence_gui::PointerButtonKind::Middle,
    };
    let mods = cadence_gui::PointerMods {
        shift: req.modifiers.shift,
        ctrl: req.modifiers.ctrl,
        alt: req.modifiers.alt,
        meta: req.modifiers.meta,
    };
    let pos = [req.x, req.y];
    Ok(match req.kind {
        PointerKind::Move => cadence_gui::SyntheticPointerGesture::Move { pos, mods },
        PointerKind::Down => cadence_gui::SyntheticPointerGesture::Down { pos, button, mods },
        PointerKind::Up => cadence_gui::SyntheticPointerGesture::Up { pos, button, mods },
        PointerKind::Click => cadence_gui::SyntheticPointerGesture::Click { pos, button, mods },
        PointerKind::Dblclick => {
            cadence_gui::SyntheticPointerGesture::DblClick { pos, button, mods }
        }
        PointerKind::Drag => {
            let (Some(to_x), Some(to_y)) = (req.to_x, req.to_y) else {
                bail!("Pointer kind 'drag' requires finite 'to_x' and 'to_y'");
            };
            cadence_gui::SyntheticPointerGesture::Drag {
                from: pos,
                to: [to_x, to_y],
                button,
                mods,
            }
        }
        PointerKind::Wheel => {
            let Some(delta_y) = req.delta_y else {
                bail!("Pointer kind 'wheel' requires finite 'delta_y'");
            };
            cadence_gui::SyntheticPointerGesture::Wheel { pos, delta_y, mods }
        }
        PointerKind::Back => cadence_gui::SyntheticPointerGesture::Back,
        PointerKind::Forward => cadence_gui::SyntheticPointerGesture::Forward,
    })
}

#[cfg(feature = "gui")]
struct HeadlessPointerSession {
    pointer: cadence_gui::PointerController,
    display_list: cadence_gui::display::DisplayList,
    last_revision: u64,
}

#[cfg(feature = "gui")]
impl Default for HeadlessPointerSession {
    fn default() -> Self {
        Self {
            pointer: cadence_gui::PointerController::default(),
            display_list: cadence_gui::display::DisplayList::new(
                DEFAULT_SCREENSHOT_WIDTH as f32,
                DEFAULT_SCREENSHOT_HEIGHT as f32,
                1.0,
            ),
            last_revision: 0,
        }
    }
}

#[cfg(feature = "gui")]
std::thread_local! {
    static HEADLESS_POINTER: std::cell::RefCell<HeadlessPointerSession> =
        std::cell::RefCell::new(HeadlessPointerSession::default());
}

/// Execute a typed [`PointerRequest`] against the live window's `DisplayList` `HitMap` (or
/// headless `DisplayList` + `HitMap` fallback when `feature = "gui"` is enabled), returning
/// structured pointer telemetry and the resulting [`AppOutcome`].
fn execute_pointer_request(
    app: &mut App,
    req: PointerRequest,
    ctx: &mut HostRequestContext<'_, '_>,
) -> Result<(serde_json::Value, AppOutcome, bool)> {
    ensure!(
        req.x.is_finite() && req.y.is_finite(),
        "Pointer coordinates (x, y) must be finite"
    );
    if let Some(to_x) = req.to_x {
        ensure!(to_x.is_finite(), "Pointer to_x must be finite");
    }
    if let Some(to_y) = req.to_y {
        ensure!(to_y.is_finite(), "Pointer to_y must be finite");
    }
    if let Some(delta_y) = req.delta_y {
        ensure!(delta_y.is_finite(), "Pointer delta_y must be finite");
    }

    #[cfg(feature = "gui")]
    {
        let gesture = to_synthetic_gesture(req)?;
        let telemetry = build_request_telemetry(app, ctx);
        let live_res = ctx
            .capture_screenshot
            .as_deref_mut()
            .and_then(|cap| cap.dispatch_pointer(app, &telemetry, gesture));
        let res = match live_res {
            Some(r) => r,
            None => HEADLESS_POINTER.with(|slot| {
                let mut sess = slot.borrow_mut();
                if app.revision() < sess.last_revision
                    || (app.revision() == 0 && sess.last_revision != 0)
                {
                    *sess = HeadlessPointerSession::default();
                }
                let (w, h) = app.config().window_dimensions();
                let ui_scale = app.config().clamped_ui_scale();
                let HeadlessPointerSession {
                    ref mut pointer,
                    ref mut display_list,
                    ..
                } = *sess;
                let out = pointer.dispatch_gesture(
                    gesture,
                    app,
                    &telemetry,
                    display_list,
                    w.max(MIN_SCREENSHOT_DIM) as f32,
                    h.max(MIN_SCREENSHOT_DIM) as f32,
                    ui_scale,
                );
                sess.last_revision = app.revision();
                out
            }),
        };
        let meta = serde_json::json!({
            "kind": req.kind,
            "x": req.x,
            "y": req.y,
            "to_x": req.to_x,
            "to_y": req.to_y,
            "delta_y": req.delta_y,
            "button": req.button,
            "modifiers": req.modifiers,
            "handled": res.handled,
            "effect": res.effect,
            "target": hit_target_json(res.target),
        });
        Ok((meta, res.outcome, res.mutated))
    }

    #[cfg(not(feature = "gui"))]
    {
        use cadence_app::starfield::{CAM_ZOOM_MAX, CAM_ZOOM_MIN, CAM_ZOOM_STEP_FACTOR};
        use cadence_app::WorkspaceMode;
        let _ = ctx;
        let (w, h) = app.config().window_dimensions();
        let viewport_w = w.max(MIN_SCREENSHOT_DIM) as f32;
        let viewport_h = h.max(MIN_SCREENSHOT_DIM) as f32;
        let (handled, effect, mutated) = match req.kind {
            PointerKind::Back => {
                if app.pop_lens() {
                    (true, "pop_lens", true)
                } else {
                    (false, "noop", false)
                }
            }
            PointerKind::Forward => {
                if let Some(frame) = app.starfield_mut().forward_lens() {
                    app.commit_center(frame.node_id);
                    let proj = app.project_arc();
                    app.lens_mut().on_enter_node(&proj, frame.node_id);
                    (true, "forward_lens", true)
                } else {
                    (false, "noop", false)
                }
            }
            PointerKind::Wheel => {
                let Some(dy) = req.delta_y else {
                    bail!("Pointer kind 'wheel' requires finite 'delta_y'");
                };
                if app.workspace_mode() == WorkspaceMode::Map {
                    if dy.abs() > f32::EPSILON {
                        let steps = dy.clamp(-MAX_POINTER_WHEEL_STEPS, MAX_POINTER_WHEEL_STEPS);
                        let factor = CAM_ZOOM_STEP_FACTOR.powf(steps);
                        app.starfield_mut()
                            .zoom_at_screen_point(factor, req.x, req.y, viewport_w, viewport_h);
                        (true, "map_zoom", true)
                    } else {
                        (false, "noop", false)
                    }
                } else {
                    (false, "lens_firewalled", false)
                }
            }
            PointerKind::Drag => {
                let (Some(to_x), Some(to_y)) = (req.to_x, req.to_y) else {
                    bail!("Pointer kind 'drag' requires finite 'to_x' and 'to_y'");
                };
                if app.workspace_mode() == WorkspaceMode::Map
                    && matches!(req.button, PointerButton::Left | PointerButton::Middle)
                {
                    let zoom = app.starfield().cam_zoom.clamp(CAM_ZOOM_MIN, CAM_ZOOM_MAX);
                    let dx_world = -(to_x - req.x) / zoom;
                    let dy_world = -(to_y - req.y) / zoom;
                    app.starfield_mut().pan_by(dx_world, dy_world);
                    (true, "map_pan", true)
                } else if app.workspace_mode() == WorkspaceMode::Lens {
                    (false, "lens_firewalled", false)
                } else {
                    (false, "noop", false)
                }
            }
            PointerKind::Move
            | PointerKind::Down
            | PointerKind::Up
            | PointerKind::Click
            | PointerKind::Dblclick => (false, "noop", false),
        };

        let outcome = AppOutcome {
            revision: app.revision(),
            dirty: app.dirty(),
            ..AppOutcome::default()
        };
        let meta = serde_json::json!({
            "kind": req.kind,
            "x": req.x,
            "y": req.y,
            "to_x": req.to_x,
            "to_y": req.to_y,
            "delta_y": req.delta_y,
            "button": req.button,
            "modifiers": req.modifiers,
            "handled": handled,
            "effect": effect,
            "target": serde_json::Value::Null,
        });
        Ok((meta, outcome, mutated))
    }
}

/// Parse one newline-delimited JSON [`HostRequest`] and dispatch it via [`execute_host_request`].
pub fn execute_host_request_bytes(
    app: &mut App,
    bytes: &[u8],
    ctx: &mut HostRequestContext<'_, '_>,
    hooks: &mut dyn OutcomeHooks,
) -> HostRequestOutcome {
    match serde_json::from_slice::<HostRequest>(bytes) {
        Ok(request) => execute_host_request(app, request, ctx, hooks),
        Err(error) => HostRequestOutcome::Immediate {
            response: error_response(None, app.revision(), error.to_string()),
            mutated: false,
            quit: false,
            failed: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{default_demo_project, HeadlessOutcomeHooks};
    use cadence_app::MemoryHostIo;
    use cadence_core::config::UserConfig;
    use std::io;

    fn test_app() -> App {
        App::from_project(
            default_demo_project(&UserConfig::default()),
            Arc::new(MemoryHostIo::default()),
        )
    }

    #[test]
    fn dropping_live_listen_job_without_execute_releases_tap_busy_guard() {
        let mut app = test_app();
        let (mut audio, _) = crate::host::start_audio(&app, true).unwrap();
        let mut runtime_state = EngineRuntimeState::default();
        let busy = Arc::new(AtomicBool::new(false));
        let mut ctx = HostRequestContext {
            audio: Some(&mut audio),
            runtime_state: &mut runtime_state,
            default_ear_path: PathBuf::from("/virtual/ear.wav"),
            default_eye_path: PathBuf::from("/virtual/eye.png"),
            live_tap_busy: Some(&busy),
            capture_screenshot: None,
        };
        let mut hooks = HeadlessOutcomeHooks;

        let make_live_req = |id: u64| HostRequest {
            id: Some(serde_json::json!(id)),
            listen: Some(ListenRequest::Live {
                seconds: 0.5,
                sample_rate: DEFAULT_LISTEN_SAMPLE_RATE,
                out_path: None,
            }),
            ..HostRequest::default()
        };

        let first = execute_host_request(&mut app, make_live_req(1), &mut ctx, &mut hooks);
        assert!(matches!(first, HostRequestOutcome::DeferredLiveListen(_)));
        assert!(busy.load(Ordering::Acquire));

        let concurrent = execute_host_request(&mut app, make_live_req(2), &mut ctx, &mut hooks);
        match concurrent {
            HostRequestOutcome::Immediate { failed, .. } => assert!(failed),
            HostRequestOutcome::DeferredLiveListen(_) => panic!("expected busy rejection"),
        }

        drop(first);
        assert!(!busy.load(Ordering::Acquire));
    }

    #[test]
    fn host_protocol_handles_state_action_keys_listen_bars_and_quit() {
        let dir = tempfile::tempdir().unwrap();
        let ear_path = dir.path().join("bars.wav");
        let mut app = test_app();
        let orig_solo_count = app
            .project()
            .graph
            .nodes()
            .values()
            .filter(|n| n.solo)
            .count();

        let script = format!(
            concat!(
                r#"{{"id":1,"compact":true,"action":{{"op":"get_state"}}}}"#,
                "\n",
                r#"{{"id":2,"compact":true,"action":{{"op":"set_tempo","bpm":132.0}}}}"#,
                "\n",
                r#"{{"id":3,"listen":{{"mode":"bars","start_bar":1,"end_bar":3,"solo":["Poly Synth"],"out_path":{ear:?}}}}}"#,
                "\n",
                r#"{{"id":4,"quit":true}}"#,
                "\n"
            ),
            ear = ear_path.display().to_string(),
        );
        let mut out = Vec::new();
        process_requests(
            &mut app,
            io::Cursor::new(script.into_bytes()),
            &mut out,
            None,
        )
        .unwrap();
        let lines: Vec<serde_json::Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["ok"], true);
        assert!(lines[0].get("project").is_none());
        assert_eq!(lines[1]["bpm"], 132.0);
        assert_eq!(lines[2]["listen"]["mode"], "bars");
        assert!(ear_path.is_file());
        assert_eq!(
            app.project()
                .graph
                .nodes()
                .values()
                .filter(|n| n.solo)
                .count(),
            orig_solo_count,
            "temporary solo must not mutate live app project"
        );
        assert_eq!(lines[3]["quit"], true);
    }

    #[test]
    fn execute_listen_bars_slices_mixed_meter_and_tempo_bars_via_bar_map() {
        use cadence_core::graph::{
            InPort, NodeBody, NoteSpan, NotesSpec, OutPort, PitchSpec, Project, ScoreEdge,
            ScoreTransition, SectionSpec, WirePayload,
        };
        use cadence_core::music::TimeSignature;
        use cadence_core::rack::{EnvModule, TriggerMode, VcaModule, VcoModule, Waveform};

        let dir = tempfile::tempdir().unwrap();
        let ear_path = dir.path().join("mixed.wav");

        let mut p = Project::new("Mixed Meter");
        let sec1 = p.start_section;
        if let Some(NodeBody::Section(sec)) = p.graph.node_mut(sec1).map(|n| &mut n.body) {
            sec.bars = 1;
            sec.bpm = Some(180.0);
            sec.time_signature = Some(TimeSignature::new(3, 4).unwrap());
        }
        let sec2 = p
            .graph
            .insert_node(
                "Bar Two",
                NodeBody::Section(SectionSpec {
                    bars: 1,
                    bpm: Some(90.0),
                    time_signature: Some(TimeSignature::new(5, 4).unwrap()),
                    ..SectionSpec::default()
                }),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (sec1, OutPort::Out),
                (sec2, InPort::ScoreIn),
                WirePayload::Score(ScoreEdge {
                    transition: ScoreTransition::Next,
                    pickup_steps: 0,
                }),
            )
            .unwrap();

        let master = p.graph.master_bus_id().unwrap();
        let vco = p
            .graph
            .insert_node(
                "VCO",
                NodeBody::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    ..VcoModule::default()
                }),
            )
            .unwrap();
        let env = p
            .graph
            .insert_node(
                "Env",
                NodeBody::Env(EnvModule {
                    attack_ms: 1.0,
                    decay_ms: 120.0,
                    sustain: 0.6,
                    release_ms: 40.0,
                    trigger_mode: TriggerMode::Gate,
                    ..EnvModule::default()
                }),
            )
            .unwrap();
        let vca = p
            .graph
            .insert_node(
                "VCA",
                NodeBody::Vca(VcaModule {
                    gain: 0.7,
                    ..VcaModule::default()
                }),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (vco, OutPort::Out),
                (vca, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (env, OutPort::Out),
                (vca, InPort::Cv),
                WirePayload::signal_default(),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (vca, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();

        let notes = p
            .graph
            .insert_node(
                "Phrase",
                NodeBody::Notes(NotesSpec {
                    length_bars: 2,
                    events: vec![NoteSpan::at_step(0, PitchSpec::Midi(69))
                        .with_gate_steps(8.0)
                        .with_velocity(0.9)],
                    ..NotesSpec::default()
                }),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (notes, OutPort::Out),
                (vco, InPort::PitchCv),
                WirePayload::signal_default(),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (notes, OutPort::Out),
                (env, InPort::TrigIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        // Activate `notes` strictly in Bar 2 (`sec2`); Bar 1 (`sec1`) is silent.
        p.graph
            .connect_wire(
                (sec2, OutPort::Activate),
                (notes, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .unwrap();

        let mut app = App::from_project(p, Arc::new(MemoryHostIo::default()));
        let mut runtime_state = EngineRuntimeState::default();
        let mut ctx = HostRequestContext {
            audio: None,
            runtime_state: &mut runtime_state,
            default_ear_path: ear_path.clone(),
            default_eye_path: dir.path().join("eye.png"),
            live_tap_busy: None,
            capture_screenshot: None,
        };
        let mut hooks = HeadlessOutcomeHooks;
        let out = execute_host_request(
            &mut app,
            HostRequest {
                id: Some(serde_json::json!(1)),
                listen: Some(ListenRequest::Bars {
                    start_bar: 1,
                    end_bar: 3,
                    solo: Vec::new(),
                    sample_rate: 24_000,
                    out_path: Some(ear_path),
                }),
                ..HostRequest::default()
            },
            &mut ctx,
            &mut hooks,
        );
        let HostRequestOutcome::Immediate {
            response, failed, ..
        } = out
        else {
            panic!("expected immediate listen bars response");
        };
        assert!(!failed);
        let bars = response["listen"]["bars"].as_array().unwrap();
        assert_eq!(bars.len(), 2);
        let bar1_peak_db = bars[0]["peak_db"].as_f64().unwrap();
        let bar2_peak_db = bars[1]["peak_db"].as_f64().unwrap();
        assert!(
            bar1_peak_db <= -110.0,
            "silent 3/4@180bpm bar 1 must not absorb bar 2 audio, got {bar1_peak_db} dB"
        );
        assert!(
            bar2_peak_db > -24.0,
            "5/4@90bpm bar 2 must contain the synth note, got {bar2_peak_db} dB"
        );
    }

    #[test]
    fn host_protocol_reports_starfield_lens_fields_and_executes_typed_pointer_requests() {
        let mut app = test_app();
        let mut runtime_state = EngineRuntimeState::default();
        let mut ctx = HostRequestContext {
            audio: None,
            runtime_state: &mut runtime_state,
            default_ear_path: PathBuf::from("/virtual/ear.wav"),
            default_eye_path: PathBuf::from("/virtual/eye.png"),
            live_tap_busy: None,
            capture_screenshot: None,
        };

        let dispatch = |app: &mut App, ctx: &mut HostRequestContext<'_, '_>, req: HostRequest| {
            let mut h = HeadlessOutcomeHooks;
            match execute_host_request(app, req, ctx, &mut h) {
                HostRequestOutcome::Immediate {
                    response, failed, ..
                } => (response, failed),
                HostRequestOutcome::DeferredLiveListen(_) => panic!("unexpected deferred listen"),
            }
        };

        // 1. Compact `get_state` exposes all live Starfield/Lens fields.
        let (st, failed) = dispatch(
            &mut app,
            &mut ctx,
            HostRequest {
                compact: true,
                action: Some(Action::GetState { compact: true }),
                ..HostRequest::default()
            },
        );
        assert!(!failed);
        assert_eq!(st["title"], "Canonical Open-Graph Studio");
        assert_eq!(st["workspace_mode"], "map");
        assert_eq!(st["focus_id"]["kind"], "node");
        let expected_hero =
            cadence_app::select_boot_hero(app.project(), app.project().start_section);
        assert_eq!(st["center_id"], serde_json::json!(expected_hero));
        assert!((st["cam_zoom"].as_f64().unwrap() - 1.0).abs() < 1e-5);
        assert!(st["pan"][0].as_f64().unwrap().is_finite());
        assert!(st["pan"][1].as_f64().unwrap().is_finite());
        assert!(st["lens_kind"].is_null());
        assert_eq!(st["lens_stack_depth"], 0);
        assert_eq!(st["ribbon_visible"], true);
        assert!(st["focused_moon"].is_null());
        assert_eq!(st["font_family"], "intel_one_mono");
        assert!((st["ui_scale"].as_f64().unwrap() - 1.0).abs() < 1e-5);

        // 2. Wheel mutates Map camera, and Click / Dblclick hit-test against DisplayList::hits!
        let (wheel_resp, failed) = dispatch(
            &mut app,
            &mut ctx,
            HostRequest {
                compact: true,
                pointer: Some(PointerRequest {
                    kind: PointerKind::Wheel,
                    x: 640.0,
                    y: 360.0,
                    to_x: None,
                    to_y: None,
                    delta_y: Some(2.0),
                    button: PointerButton::Left,
                    modifiers: PointerModifiers::default(),
                }),
                ..HostRequest::default()
            },
        );
        assert!(!failed);
        assert_eq!(wheel_resp["pointer"]["effect"], "map_zoom");
        let zoomed = wheel_resp["cam_zoom"].as_f64().unwrap();
        assert!(zoomed > 1.2);

        #[cfg(feature = "gui")]
        {
            use cadence_gui::display::DisplayList;
            use cadence_gui::hit::HitTarget;
            use cadence_gui::theme::Theme;

            let (w, h) = app.config().window_dimensions();
            let view = app.workspace_view(&AudioTelemetry::default());
            let mut dl = DisplayList::new(w as f32, h as f32, 1.0);
            cadence_gui::populate_display_list(
                &mut dl,
                &view,
                w as f32,
                h as f32,
                1.0,
                &Theme::from_id(view.theme),
            );
            let (peer_node, peer_pt) = dl
                .hits
                .regions()
                .iter()
                .find_map(|r| match r.target {
                    HitTarget::Node(id) if id != expected_hero => {
                        let pt = r.shape.anchor_point();
                        (dl.hits.hit_test(pt[0], pt[1]) == Some(HitTarget::Node(id)))
                            .then_some((id, pt))
                    }
                    _ => None,
                })
                .expect("visible unobstructed peer node in demo project");
            let hero_pt = dl
                .hits
                .find_region(HitTarget::Node(expected_hero))
                .expect("hero node hit region")
                .shape
                .anchor_point();

            let (click_resp, failed) = dispatch(
                &mut app,
                &mut ctx,
                HostRequest {
                    compact: true,
                    pointer: Some(PointerRequest {
                        kind: PointerKind::Click,
                        x: peer_pt[0],
                        y: peer_pt[1],
                        to_x: None,
                        to_y: None,
                        delta_y: None,
                        button: PointerButton::Left,
                        modifiers: PointerModifiers {
                            shift: true,
                            ..PointerModifiers::default()
                        },
                    }),
                    ..HostRequest::default()
                },
            );
            assert!(!failed);
            assert_eq!(click_resp["ok"], true);
            assert_eq!(click_resp["pointer"]["kind"], "click");
            assert_eq!(click_resp["pointer"]["handled"], true);
            assert_eq!(click_resp["pointer"]["effect"], "shift_focus_node");
            assert_eq!(click_resp["pointer"]["target"]["kind"], "node");
            assert_eq!(
                click_resp["pointer"]["target"]["id"],
                serde_json::json!(peer_node)
            );
            assert_eq!(click_resp["pointer"]["modifiers"]["shift"], true);
            assert_eq!(click_resp["focus_id"]["id"], serde_json::json!(peer_node));
            assert_eq!(click_resp["center_id"], serde_json::json!(expected_hero));

            let (dbl_resp, failed) = dispatch(
                &mut app,
                &mut ctx,
                HostRequest {
                    compact: true,
                    pointer: Some(PointerRequest {
                        kind: PointerKind::Dblclick,
                        x: hero_pt[0],
                        y: hero_pt[1],
                        to_x: None,
                        to_y: None,
                        delta_y: None,
                        button: PointerButton::Left,
                        modifiers: PointerModifiers::default(),
                    }),
                    ..HostRequest::default()
                },
            );
            assert!(!failed);
            assert_eq!(dbl_resp["pointer"]["handled"], true);
            assert_eq!(dbl_resp["pointer"]["effect"], "dblclick_node");
            assert_eq!(dbl_resp["workspace_mode"], "lens");
            assert_eq!(dbl_resp["lens_kind"], "bode_eq");
            assert_eq!(dbl_resp["lens_stack_depth"], 1);
        }

        #[cfg(not(feature = "gui"))]
        {
            let (click_resp, failed) = dispatch(
                &mut app,
                &mut ctx,
                HostRequest {
                    compact: true,
                    pointer: Some(PointerRequest {
                        kind: PointerKind::Click,
                        x: 320.0,
                        y: 200.0,
                        to_x: None,
                        to_y: None,
                        delta_y: None,
                        button: PointerButton::Left,
                        modifiers: PointerModifiers {
                            shift: true,
                            ..PointerModifiers::default()
                        },
                    }),
                    ..HostRequest::default()
                },
            );
            assert!(!failed);
            assert_eq!(click_resp["ok"], true);
            assert_eq!(click_resp["pointer"]["kind"], "click");
            assert_eq!(click_resp["pointer"]["effect"], "noop");
            assert_eq!(click_resp["pointer"]["modifiers"]["shift"], true);
            assert!(app.dive_active_lens());
        }

        // 3. Inside a Lens, Wheel & Drag are firewalled, and Back/Forward navigate lens_stack!
        let (lens_wheel, failed) = dispatch(
            &mut app,
            &mut ctx,
            HostRequest {
                compact: true,
                pointer: Some(PointerRequest {
                    kind: PointerKind::Wheel,
                    x: 640.0,
                    y: 360.0,
                    to_x: None,
                    to_y: None,
                    delta_y: Some(-3.0),
                    button: PointerButton::Left,
                    modifiers: PointerModifiers::default(),
                }),
                ..HostRequest::default()
            },
        );
        assert!(!failed);
        assert_eq!(lens_wheel["workspace_mode"], "lens");
        assert_eq!(lens_wheel["lens_kind"], "bode_eq");
        assert_eq!(lens_wheel["lens_stack_depth"], 1);
        assert_eq!(lens_wheel["pointer"]["effect"], "lens_firewalled");
        assert!((lens_wheel["cam_zoom"].as_f64().unwrap() - zoomed).abs() < 1e-5);

        let (back_resp, failed) = dispatch(
            &mut app,
            &mut ctx,
            HostRequest {
                compact: true,
                pointer: Some(PointerRequest {
                    kind: PointerKind::Back,
                    x: 0.0,
                    y: 0.0,
                    to_x: None,
                    to_y: None,
                    delta_y: None,
                    button: PointerButton::Left,
                    modifiers: PointerModifiers::default(),
                }),
                ..HostRequest::default()
            },
        );
        assert!(!failed);
        assert_eq!(back_resp["pointer"]["effect"], "pop_lens");
        assert_eq!(back_resp["workspace_mode"], "map");
        assert_eq!(back_resp["lens_stack_depth"], 0);

        let (fwd_resp, failed) = dispatch(
            &mut app,
            &mut ctx,
            HostRequest {
                compact: true,
                pointer: Some(PointerRequest {
                    kind: PointerKind::Forward,
                    x: 0.0,
                    y: 0.0,
                    to_x: None,
                    to_y: None,
                    delta_y: None,
                    button: PointerButton::Left,
                    modifiers: PointerModifiers::default(),
                }),
                ..HostRequest::default()
            },
        );
        assert!(!failed);
        assert_eq!(fwd_resp["pointer"]["effect"], "forward_lens");
        assert_eq!(fwd_resp["workspace_mode"], "lens");
        assert_eq!(fwd_resp["lens_stack_depth"], 1);

        // 4. Invalid pointer requests (`drag` without destination, `wheel` without delta_y) fail cleanly.
        let (bad_drag, failed) = dispatch(
            &mut app,
            &mut ctx,
            HostRequest {
                compact: true,
                pointer: Some(PointerRequest {
                    kind: PointerKind::Drag,
                    x: 10.0,
                    y: 20.0,
                    to_x: None,
                    to_y: None,
                    delta_y: None,
                    button: PointerButton::Left,
                    modifiers: PointerModifiers::default(),
                }),
                ..HostRequest::default()
            },
        );
        assert!(failed);
        assert_eq!(bad_drag["ok"], false);
    }
}
