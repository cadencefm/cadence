//! Unified JSONL host protocol SPOT shared by `--script`, `--stdio`, live GUI
//! `--ctl`, and `cadence mcp`.
//!
//! When connected to a live [`AudioRuntime`] (`--stdio`), a reader thread feeds
//! incoming lines over a bounded channel so the host ticks `observe_live_engine`
//! every ~16 ms while idle, landing section cues, vamp wraps, and capture drains
//! automatically without waiting for another stdin line.

mod capture;
mod io_loop;

pub use capture::LiveListenJob;
pub use io_loop::{
    process_requests, process_requests_with_session, process_requests_with_take, read_bounded_line,
    read_request_line, RequestLine,
};

use super::{EngineRuntimeState, OutcomeHooks};
use anyhow::Result;
use cadence_app::view::AudioTelemetry;
use cadence_app::{Action, App, AppOutcome, HostCommand, KeySequence};
use cadence_core::runtime::AudioSnapshot;
use cadence_engine::audio::AudioRuntime;
use capture::{
    active_tempo_and_meter, audio_health_json, audio_input_json, bus_meters_json,
    effect_meters_json, execute_listen_bars, execute_screenshot, finish_state_response,
    StateResponseOptions, TapBusyGuard,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub const DEFAULT_LISTEN_SAMPLE_RATE: u32 = 24_000;
const MIN_LIVE_LISTEN_SECS: f64 = 0.25;
const MAX_LIVE_LISTEN_SECS: f64 = 30.0;
pub const DEFAULT_SCREENSHOT_WIDTH: u32 = 1440;
pub const DEFAULT_SCREENSHOT_HEIGHT: u32 = 900;
pub const MAX_REQUEST_BYTES: usize = 65_536;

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
/// `WorkspaceView` into a PNG.
pub trait ScreenshotCapture {
    fn capture(
        &mut self,
        app: &App,
        telemetry: &AudioTelemetry,
        out_path: &Path,
        width: Option<u32>,
        height: Option<u32>,
    ) -> Result<CapturedScreenshot>;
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
        + usize::from(request.meters)
        + usize::from(request.listen.is_some())
        + usize::from(request.screenshot.is_some())
        + usize::from(request.quit);
    if op_count == 0 {
        return HostRequestOutcome::Immediate {
            response: error_response(
                id,
                app.revision(),
                "Request must specify one of: action, keys, meters, listen, screenshot, or quit",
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
                "Request may specify only one of: action, keys, meters, listen, screenshot, or quit",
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
            Ok(captured) => HostRequestOutcome::Immediate {
                response: serde_json::json!({
                    "id": id,
                    "ok": true,
                    "revision": app.revision(),
                    "screenshot": {
                        "path": captured.path.display().to_string(),
                        "width": captured.width,
                        "height": captured.height,
                        "scale": captured.scale,
                        "mode": app.mode_name(),
                        "center_node": app.nav().center_id,
                        "active_section": app.nav().active_section,
                        "status": app.status(),
                    },
                }),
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
        let response = if let Some(audio) = ctx.audio.as_deref() {
            let snap = audio.snapshot();
            let telemetry = ctx.runtime_state.build_telemetry(app, audio);
            let plan = ctx.runtime_state.cached_plan();
            let step = telemetry.absolute_step;
            let (active_bpm, active_ts) =
                active_tempo_and_meter(app, plan, step, Some(audio), Some(&snap), false);
            serde_json::json!({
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
                "master": {
                    "peak": telemetry.master_peak,
                    "peak_hold": telemetry.master_peak_hold,
                    "clipped": telemetry.master_clipped,
                },
                "bus_meters": bus_meters_json(app, &telemetry),
                "effect_meters": effect_meters_json(app, &snap, plan),
                "health": audio_health_json(&snap, Some(audio)),
                "audio_input": audio_input_json(&snap),
            })
        } else {
            let empty = AudioSnapshot::default();
            let _ = ctx.runtime_state.ensure_plan(app, 48_000);
            let (active_bpm, active_ts) = active_tempo_and_meter(
                app,
                ctx.runtime_state.cached_plan(),
                app.transport().step,
                None,
                None,
                true,
            );
            serde_json::json!({
                "id": id,
                "ok": true,
                "revision": app.revision(),
                "playing": app.transport().playing,
                "step": app.transport().step,
                "bpm": app.project().meta.bpm,
                "active_bpm": active_bpm,
                "time_signature": app.project().meta.time_signature,
                "active_time_signature": active_ts,
                "status": app.status(),
                "dirty": app.dirty(),
                "master": {
                    "peak": [0.0, 0.0],
                    "peak_hold": [0.0, 0.0],
                    "clipped": false,
                },
                "bus_meters": [],
                "effect_meters": [],
                "health": audio_health_json(&empty, None),
                "audio_input": audio_input_json(&empty),
            })
        };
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
                match execute_listen_bars(
                    app,
                    id.clone(),
                    start_bar,
                    end_bar,
                    &solo,
                    sample_rate,
                    dest,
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
                if !(8_000..=192_000).contains(&sample_rate) {
                    return HostRequestOutcome::Immediate {
                        response: error_response(
                            id,
                            app.revision(),
                            "listen sample_rate must be between 8000 and 192000 Hz",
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
                r#"{{"id":3,"listen":{{"mode":"bars","start_bar":1,"end_bar":3,"solo":["Anthem Lead"],"out_path":{ear:?}}}}}"#,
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
                    length_steps: 20,
                    events: vec![NoteSpan {
                        gate: 8.0,
                        velocity: 0.9,
                        ..NoteSpan::new(0, PitchSpec::Midi(69))
                    }],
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
                WirePayload::Activate,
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
}
