//! Unified JSONL host protocol SPOT shared by `--script`, `--stdio`, and live GUI `--ctl`.
//!
//! When connected to a live [`AudioRuntime`] (`--stdio`), a reader thread feeds
//! incoming lines over a channel so the host ticks `observe_transport` every
//! ~16 ms while idle, landing pending changes and extending the ring window
//! automatically without waiting for another stdin line.
pub mod state_json;
pub mod wire;

use super::{
    apply_outcome_with_hooks, settle_browser_with_hooks, HeadlessOutcomeHooks, OutcomeHooks,
};
use anyhow::{bail, ensure, Context, Result};
use cadence_app::{Action, App, InspectionReport, KeySequence, Outcome};
use cadence_core::dsp::{lin_to_db_f64, resample_stereo};
use cadence_core::mixer::{LiveFlags, RackRef};
use cadence_core::runtime::{
    AudioErrorCode, AudioInputStatus, AudioSnapshot, AudioStreamStatus, CapturePhase,
};
use cadence_engine::audio::{
    render_schedule_f32, write_stereo_wav_16bit, AudioRuntime, AudioTapHandle,
};
use cadence_formats::dto::rack::EffectKindDto;
use cadence_formats::dto::RackRefDto;
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, Instant};

const IDLE_TICK: Duration = Duration::from_millis(16);
pub const DEFAULT_LISTEN_SAMPLE_RATE: u32 = 24_000;
const MIN_LIVE_LISTEN_SECS: f64 = 0.25;
const MAX_LIVE_LISTEN_SECS: f64 = 30.0;
const MAX_LISTEN_BARS: u32 = 256;
pub const DEFAULT_SCREENSHOT_WIDTH: u32 = 1440;
pub const DEFAULT_SCREENSHOT_HEIGHT: u32 = 900;
const MIN_SCREENSHOT_DIM: u32 = 64;
const MAX_SCREENSHOT_WIDTH: u32 = 7680;
const MAX_SCREENSHOT_HEIGHT: u32 = 4320;

fn default_listen_sample_rate() -> u32 {
    DEFAULT_LISTEN_SAMPLE_RATE
}

/// Listen capture request: either deterministic offline bar-range rendering from
/// live in-memory state (`Bars`), or real-time lock-free speaker tap capture (`Live`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum ListenRequest {
    /// Render exact 1-based half-open `[start_bar..end_bar)` window from the live
    /// in-memory `Project` + `Flags` (applying temporary `solo` without mutating GUI state).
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

/// Captured PNG metadata returned by a screenshot provider (live `WindowGpu` or `HeadlessGpu`).
#[derive(Clone, Debug)]
pub struct CapturedScreenshot {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

/// Mouse button targeted by a synthetic [`PointerRequest`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    #[default]
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[cfg(feature = "gui")]
impl PointerButton {
    /// Convert into the GUI pointer controller's normalized button type.
    pub const fn to_gui(self) -> cadence_gui::pointer::PointerButtonKind {
        match self {
            Self::Left => cadence_gui::pointer::PointerButtonKind::Left,
            Self::Right => cadence_gui::pointer::PointerButtonKind::Right,
            Self::Middle => cadence_gui::pointer::PointerButtonKind::Middle,
            Self::Back => cadence_gui::pointer::PointerButtonKind::Back,
            Self::Forward => cadence_gui::pointer::PointerButtonKind::Forward,
        }
    }
}

/// High-level pointer gesture kind supported by [`PointerRequest`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerAction {
    Move,
    Click,
    DoubleClick,
    RightClick,
    Drag,
    Wheel,
    Pinch,
}

/// Synthetic pointer gesture request dispatched against the live GUI or a headless frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerRequest {
    pub action: PointerAction,
    pub x: f32,
    pub y: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_y: Option<f32>,
    #[serde(default)]
    pub button: PointerButton,
    #[serde(default)]
    pub delta_x: f32,
    #[serde(default)]
    pub delta_y: f32,
    #[serde(default)]
    pub delta: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<u8>,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub meta: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

impl PointerRequest {
    /// Validate coordinates, drag endpoints, deltas, and optional viewport dimensions.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.x.is_finite() && self.y.is_finite(),
            "Pointer coordinates (x, y) must be finite"
        );
        ensure!(
            self.delta_x.is_finite() && self.delta_y.is_finite(),
            "Pointer wheel deltas (delta_x, delta_y) must be finite"
        );
        ensure!(self.delta.is_finite(), "Pointer pinch delta must be finite");
        if let Some(to_x) = self.to_x {
            ensure!(to_x.is_finite(), "Pointer drag to_x must be finite");
        }
        if let Some(to_y) = self.to_y {
            ensure!(to_y.is_finite(), "Pointer drag to_y must be finite");
        }
        if self.action == PointerAction::Drag {
            ensure!(
                self.to_x.is_some() && self.to_y.is_some(),
                "Pointer drag action requires both to_x and to_y"
            );
        }
        if let Some(w) = self.width {
            ensure!(
                (MIN_SCREENSHOT_DIM..=MAX_SCREENSHOT_WIDTH).contains(&w),
                "Pointer viewport width {w} must be between {MIN_SCREENSHOT_DIM} and {MAX_SCREENSHOT_WIDTH}"
            );
        }
        if let Some(h) = self.height {
            ensure!(
                (MIN_SCREENSHOT_DIM..=MAX_SCREENSHOT_HEIGHT).contains(&h),
                "Pointer viewport height {h} must be between {MIN_SCREENSHOT_DIM} and {MAX_SCREENSHOT_HEIGHT}"
            );
        }
        Ok(())
    }

    /// Convert this validated request into the GUI's [`cadence_gui::pointer::SyntheticPointerGesture`].
    #[cfg(feature = "gui")]
    pub fn to_synthetic_gesture(&self) -> Result<cadence_gui::pointer::SyntheticPointerGesture> {
        const DEFAULT_DRAG_STEPS: u8 = 8;
        const MIN_DRAG_STEPS: u8 = 1;
        const MAX_DRAG_STEPS: u8 = 64;

        self.validate()?;
        let mods = cadence_gui::pointer::PointerMods {
            shift: self.shift,
            ctrl: self.ctrl,
            alt: self.alt,
            meta: self.meta,
        };
        Ok(match self.action {
            PointerAction::Move => cadence_gui::pointer::SyntheticPointerGesture::Move {
                x: self.x,
                y: self.y,
                mods,
            },
            PointerAction::Click => cadence_gui::pointer::SyntheticPointerGesture::Click {
                x: self.x,
                y: self.y,
                button: self.button.to_gui(),
                mods,
            },
            PointerAction::DoubleClick => {
                cadence_gui::pointer::SyntheticPointerGesture::DoubleClick {
                    x: self.x,
                    y: self.y,
                    button: self.button.to_gui(),
                    mods,
                }
            }
            PointerAction::RightClick => {
                cadence_gui::pointer::SyntheticPointerGesture::RightClick {
                    x: self.x,
                    y: self.y,
                    mods,
                }
            }
            PointerAction::Drag => {
                let to_x = self.to_x.context("Pointer drag action requires to_x")?;
                let to_y = self.to_y.context("Pointer drag action requires to_y")?;
                let steps = usize::from(
                    self.steps
                        .unwrap_or(DEFAULT_DRAG_STEPS)
                        .clamp(MIN_DRAG_STEPS, MAX_DRAG_STEPS),
                );
                cadence_gui::pointer::SyntheticPointerGesture::Drag {
                    from_x: self.x,
                    from_y: self.y,
                    to_x,
                    to_y,
                    button: self.button.to_gui(),
                    mods,
                    steps,
                }
            }
            PointerAction::Wheel => cadence_gui::pointer::SyntheticPointerGesture::Wheel {
                x: self.x,
                y: self.y,
                delta_x: self.delta_x,
                delta_y: self.delta_y,
                mods,
            },
            PointerAction::Pinch => cadence_gui::pointer::SyntheticPointerGesture::Pinch {
                x: self.x,
                y: self.y,
                delta: self.delta,
                mods,
            },
        })
    }
}

/// Structured pointer feedback reported after dispatching a [`PointerRequest`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerOutcomeReport {
    pub cursor: String,
    pub hovered: Option<String>,
    pub radial_target: Option<String>,
    pub redraw: bool,
}

/// Combined domain [`Outcome`] and pointer UI telemetry from live or headless gesture dispatch.
#[derive(Clone, Debug, Default)]
pub struct PointerDispatchResult {
    pub outcome: Outcome,
    pub report: PointerOutcomeReport,
}

#[cfg(feature = "gui")]
fn pointer_cursor_label(cursor: cadence_gui::pointer::PointerCursorKind) -> &'static str {
    match cursor {
        cadence_gui::pointer::PointerCursorKind::Default => "default",
        cadence_gui::pointer::PointerCursorKind::Pointer => "pointer",
        cadence_gui::pointer::PointerCursorKind::EwResize => "ew_resize",
        cadence_gui::pointer::PointerCursorKind::NsResize => "ns_resize",
        cadence_gui::pointer::PointerCursorKind::Grab => "grab",
        cadence_gui::pointer::PointerCursorKind::Grabbing => "grabbing",
        cadence_gui::pointer::PointerCursorKind::Crosshair => "crosshair",
    }
}

#[cfg(feature = "gui")]
impl PointerDispatchResult {
    /// Convert a `cadence-gui` [`PointerResult`](cadence_gui::pointer::PointerResult) into
    /// protocol-level outcome + JSON telemetry.
    pub fn from_gui_result(res: cadence_gui::pointer::PointerResult) -> Self {
        Self {
            outcome: res.outcome,
            report: PointerOutcomeReport {
                cursor: pointer_cursor_label(res.cursor).to_owned(),
                hovered: res.hovered.map(|target| format!("{target:?}")),
                radial_target: res.radial.map(|rad| format!("{:?}", rad.target)),
                redraw: res.redraw,
            },
        }
    }
}

/// Capability supplied by a live GPU host (`WindowGpu`) to render the active `FrameView` into a PNG
/// and dispatch synthetic pointer gestures against the live window's `HitMap`.
pub trait ScreenshotCapture {
    fn capture(
        &mut self,
        app: &App,
        snapshot: &AudioSnapshot,
        out_path: &Path,
        width: Option<u32>,
        height: Option<u32>,
    ) -> Result<CapturedScreenshot>;

    /// Dispatch a synthetic pointer gesture against the live window's pointer controller and hit map.
    /// Returns `Ok(None)` when live pointer dispatch is unavailable (falling back to headless dispatch).
    fn dispatch_pointer(
        &mut self,
        _app: &mut App,
        _snapshot: &AudioSnapshot,
        _req: &PointerRequest,
    ) -> Result<Option<PointerDispatchResult>> {
        Ok(None)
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
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "wire::opt_action_serde"
    )]
    pub action: Option<Action>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "wire::opt_key_sequence_serde"
    )]
    pub keys: Option<KeySequence>,
    #[serde(default)]
    pub meters: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listen: Option<ListenRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot: Option<ScreenshotRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer: Option<PointerRequest>,
}

/// Execution context passed into [`execute_host_request`].
pub struct HostRequestContext<'a, 'c> {
    pub audio: Option<&'a mut AudioRuntime>,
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
        audio_reconfigured: bool,
    },
    /// Non-blocking live speaker tap job ready to run on a background worker thread.
    DeferredLiveListen(LiveListenJob),
}

impl HostRequestOutcome {
    fn immediate_error(response: serde_json::Value) -> Self {
        Self::Immediate {
            response,
            mutated: false,
            quit: false,
            failed: true,
            audio_reconfigured: false,
        }
    }
}

fn outcome_reconfigured_audio(outcome: &Outcome) -> bool {
    outcome.audio_reconfigure.is_some() || outcome.audio_restart || outcome.audio_rescan
}

struct TapBusyGuard {
    tap: AudioTapHandle,
    busy: Option<Arc<AtomicBool>>,
}

impl Drop for TapBusyGuard {
    fn drop(&mut self) {
        self.tap.stop();
        if let Some(busy) = &self.busy {
            busy.store(false, Ordering::Release);
        }
    }
}

/// Self-contained off-GUI live audio tap capture job.
///
/// Owns its [`TapBusyGuard`] from construction so dropping the job without
/// running [`execute`](Self::execute) (for example, if `thread::Builder::spawn`
/// fails) unconditionally stops the tap and releases `live_tap_busy`.
pub struct LiveListenJob {
    id: Option<serde_json::Value>,
    revision: u64,
    seconds: f64,
    sample_rate: u32,
    out_path: PathBuf,
    guard: TapBusyGuard,
}

impl LiveListenJob {
    pub fn request_id(&self) -> Option<&serde_json::Value> {
        self.id.as_ref()
    }

    /// Collect live speaker output from the lock-free tap ring, resample cleanly to
    /// `sample_rate`, write stereo 16-bit WAV atomically, and return structured telemetry.
    pub fn execute(self) -> (serde_json::Value, bool) {
        self.execute_with_cancel(None)
    }

    /// Execute live audio tap capture while aborting promptly if `cancel` becomes `true`.
    pub fn execute_with_cancel(self, cancel: Option<&AtomicBool>) -> (serde_json::Value, bool) {
        let id = self.id.clone();
        let revision = self.revision;
        let _guard = self.guard;
        let tap = &_guard.tap;
        let result: Result<serde_json::Value> = (|| {
            let src_sr = tap.sample_rate();
            let target_src_frames = ((self.seconds * f64::from(src_sr)).round() as usize).max(1);
            let mut captured: Vec<[f32; 2]> = Vec::with_capacity(target_src_frames + 1024);
            let mut dropped_frames = 0u64;
            tap.start();
            let deadline = Instant::now() + Duration::from_secs_f64(self.seconds + 3.0);
            while captured.len() < target_src_frames && Instant::now() < deadline {
                if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                    bail!("Live audio tap capture cancelled by host shutdown");
                }
                dropped_frames = dropped_frames.saturating_add(tap.drain(&mut captured));
                if !tap.is_alive() {
                    break;
                }
                if captured.len() < target_src_frames {
                    std::thread::sleep(Duration::from_millis(12));
                }
            }
            tap.stop();
            dropped_frames = dropped_frames.saturating_add(tap.drain(&mut captured));
            if captured.len() > target_src_frames {
                captured.truncate(target_src_frames);
            }
            ensure!(
                !captured.is_empty(),
                "Live audio tap captured zero frames (audio engine may be stopped or unavailable)"
            );
            let mut raw_peak = 0.0_f64;
            let mut raw_sq = 0.0_f64;
            let mut raw_clipped = false;
            for &[l, r] in &captured {
                if !l.is_finite() || !r.is_finite() || l.abs() > 1.0 || r.abs() > 1.0 {
                    raw_clipped = true;
                }
                let lf = f64::from(cadence_core::dsp::sanitize_sample(l));
                let rf = f64::from(cadence_core::dsp::sanitize_sample(r));
                raw_peak = raw_peak.max(lf.abs()).max(rf.abs());
                raw_sq += 0.5 * (lf * lf + rf * rf);
            }
            let resampled = resample_stereo(&captured, src_sr, self.sample_rate);
            let wav_report =
                write_stereo_wav_16bit(&self.out_path, self.sample_rate, &resampled, true)?;
            let rms = (raw_sq / captured.len().max(1) as f64).sqrt();
            let duration_sec = wav_report.frames as f64 / f64::from(self.sample_rate);
            let clipped = raw_clipped || wav_report.full_scale_samples > 0;
            Ok(serde_json::json!({
                "id": id,
                "ok": true,
                "revision": revision,
                "listen": {
                    "mode": "live",
                    "path": self.out_path.display().to_string(),
                    "sample_rate": self.sample_rate,
                    "source_sample_rate": src_sr,
                    "frames": wav_report.frames,
                    "duration_sec": duration_sec,
                    "peak_db": lin_to_db_f64(raw_peak),
                    "rms_db": lin_to_db_f64(rms),
                    "clipped": clipped,
                    "full_scale_samples": wav_report.full_scale_samples,
                    "dropped_frames": dropped_frames,
                }
            }))
        })();
        match result {
            Ok(resp) => (resp, false),
            Err(err) => (
                serde_json::json!({
                    "id": self.id,
                    "ok": false,
                    "revision": self.revision,
                    "error": format!("{err:#}"),
                }),
                true,
            ),
        }
    }
}

fn rack_meters_json(app: &App, snapshot: &AudioSnapshot) -> Vec<serde_json::Value> {
    snapshot
        .rack_meters
        .iter()
        .map(|m| {
            let name = match m.rack {
                RackRef::Master => "Master",
                RackRef::Rack(id) => app.project().rack(id).map_or("Rack", |r| r.name.as_str()),
            };
            serde_json::json!({
                "rack": RackRefDto::from(m.rack),
                "name": name,
                "input_peak": m.input_peak,
                "input_peak_hold": m.input_peak_hold,
                "output_peak": m.output_peak,
                "output_peak_hold": m.output_peak_hold,
                "output_rms": m.output_rms,
                "stereo_correlation": m.stereo_correlation,
                "hot": m.hot,
                "clipped": m.clipped,
            })
        })
        .collect()
}

fn effect_meters_json(snapshot: &AudioSnapshot) -> Vec<serde_json::Value> {
    let effect_count = snapshot
        .effect_meter_count
        .min(snapshot.effect_meters.len());
    snapshot.effect_meters[..effect_count]
        .iter()
        .map(|e| {
            serde_json::json!({
                "device_id": e.device_id,
                "gain_reduction_db": e.gain_reduction_db,
                "gr_hold_db": e.gr_hold_db,
            })
        })
        .collect()
}

fn audio_stream_status_slug(status: AudioStreamStatus) -> &'static str {
    match status {
        AudioStreamStatus::Silent => "silent",
        AudioStreamStatus::Running => "running",
        AudioStreamStatus::Overloaded => "overloaded",
        AudioStreamStatus::Failed => "failed",
    }
}

fn audio_error_code_slug(code: AudioErrorCode) -> &'static str {
    match code {
        AudioErrorCode::None => "none",
        AudioErrorCode::DeviceUnavailable => "device_unavailable",
        AudioErrorCode::BackendError => "backend_error",
        AudioErrorCode::OverloadCircuitBreaker => "overload_circuit_breaker",
    }
}

fn audio_input_status_slug(status: AudioInputStatus) -> &'static str {
    match status {
        AudioInputStatus::Inactive => "inactive",
        AudioInputStatus::Running => "running",
        AudioInputStatus::Failed => "failed",
    }
}

fn capture_phase_slug(phase: CapturePhase) -> &'static str {
    match phase {
        CapturePhase::Idle => "idle",
        CapturePhase::Armed => "armed",
        CapturePhase::Recording => "recording",
        CapturePhase::Finishing => "finishing",
    }
}

fn audio_health_json(snapshot: &AudioSnapshot, audio: Option<&AudioRuntime>) -> serde_json::Value {
    let h = snapshot.health;
    serde_json::json!({
        "status": audio_stream_status_slug(h.status),
        "cpu_load": h.cpu_load,
        "peak_cpu_load": h.peak_cpu_load,
        "xrun_count": h.xrun_count,
        "sample_rate": snapshot.sample_rate,
        "buffer_frames": h.buffer_frames,
        "buffer_latency_ms": h.buffer_latency_ms(snapshot.sample_rate),
        "pdc_latency_frames": h.pdc_latency_frames,
        "pdc_latency_ms": h.pdc_latency_ms(snapshot.sample_rate),
        "channels": h.channels,
        "bit_depth": h.bit_depth,
        "format": h.format_label(),
        "overloaded": h.overloaded,
        "failed": h.failed,
        "error_code": audio_error_code_slug(h.error_code),
        "description": audio.map(AudioRuntime::description),
        "last_error": audio.and_then(AudioRuntime::last_error),
    })
}

fn audio_input_json(snapshot: &AudioSnapshot) -> serde_json::Value {
    let inp = snapshot.input;
    serde_json::json!({
        "status": audio_input_status_slug(inp.status),
        "sample_rate": inp.sample_rate,
        "channels": inp.channels,
        "buffer_frames": inp.buffer_frames,
        "peak": inp.peak,
        "peak_hold": inp.peak_hold,
        "clipped": inp.clipped,
        "digital_silence": inp.digital_silence,
        "mode": inp.mode.slug(),
        "monitor_mode": inp.monitor_mode.slug(),
        "monitoring": inp.monitoring,
        "capture_phase": capture_phase_slug(inp.capture_phase),
        "captured_frames": inp.captured_frames,
        "dropped_frames": inp.dropped_frames,
    })
}

fn effective_bpm(
    app: &App,
    snapshot: Option<&AudioSnapshot>,
    audio: Option<&AudioRuntime>,
    prefer_model: bool,
) -> f64 {
    if !prefer_model {
        if let Some(rt) = audio {
            if snapshot.is_none_or(|s| !s.pending) {
                return rt.active_bpm();
            }
        }
    }
    let fallback;
    let snap = match snapshot {
        Some(snap) => snap,
        None => {
            fallback = AudioSnapshot::default();
            &fallback
        }
    };
    app.active_bpm(snap)
}

fn transport_json(
    app: &App,
    snapshot: &AudioSnapshot,
    audio: Option<&AudioRuntime>,
) -> serde_json::Value {
    serde_json::json!({
        "rack_meters": rack_meters_json(app, snapshot),
        "effect_meters": effect_meters_json(snapshot),
        "health": audio_health_json(snapshot, audio),
        "audio_input": audio_input_json(snapshot),
        "playing": snapshot.playing,
        "absolute_step": snapshot.absolute_step,
        "pending": snapshot.pending,
        "next_step": snapshot.next_step,
        "active_bpm": effective_bpm(app, Some(snapshot), audio, false),
        "active_time_signature": app.active_time_signature_label(snapshot),
    })
}

fn apply_temporary_solo_flags(app: &App, solo: &[String]) -> Result<LiveFlags> {
    let mut flags = app.flags().clone();
    if solo.is_empty() {
        return Ok(flags);
    }
    let project = app.project();
    flags.solo_racks.clear();
    flags.solo_lanes.clear();
    for raw in solo {
        let token = raw.trim();
        ensure!(!token.is_empty(), "Empty --solo rack/lane specifier");
        let stripped = token.strip_prefix("rack:").unwrap_or(token);
        let parsed_id = stripped.parse::<u64>().ok();

        // 1. Match Sound Rack (ID or case-insensitive name).
        if let Some(rack) = project
            .racks
            .iter()
            .find(|r| parsed_id == Some(r.id) || r.name.eq_ignore_ascii_case(token))
        {
            flags.solo_racks.insert(rack.id);
            flags.muted_racks.remove(&rack.id);
            continue;
        }
        // 2. Match Arrangement lane (ID or case-insensitive name).
        if let Some(lane) = project
            .lanes
            .iter()
            .find(|l| parsed_id == Some(l.id) || l.name.eq_ignore_ascii_case(token))
        {
            flags.solo_lanes.insert(lane.id);
            flags.muted_lanes.remove(&lane.id);
            continue;
        }
        let racks: Vec<&str> = project.racks.iter().map(|r| r.name.as_str()).collect();
        let lanes: Vec<&str> = project.lanes.iter().map(|l| l.name.as_str()).collect();
        bail!(
            "Unknown solo target '{token}' (racks: [{}], lanes: [{}])",
            racks.join(", "),
            lanes.join(", ")
        );
    }
    Ok(flags)
}

fn execute_listen_bars(
    app: &App,
    id: Option<serde_json::Value>,
    start_bar: u32,
    end_bar: u32,
    solo: &[String],
    sample_rate: u32,
    out_path: PathBuf,
) -> Result<serde_json::Value> {
    ensure!(
        start_bar >= 1 && end_bar > start_bar,
        "Invalid bar range {start_bar}..{end_bar}: use 1-based half-open [start_bar..end_bar) (e.g. 1..5)"
    );
    let bar_count = end_bar - start_bar;
    ensure!(
        bar_count <= MAX_LISTEN_BARS,
        "Listen range {start_bar}..{end_bar} exceeds maximum {MAX_LISTEN_BARS} bars"
    );
    ensure!(
        (cadence_core::runtime::MIN_AUDIO_SAMPLE_RATE
            ..=cadence_core::runtime::MAX_AUDIO_SAMPLE_RATE)
            .contains(&sample_rate),
        "Listen sample_rate must be between {} and {} Hz",
        cadence_core::runtime::MIN_AUDIO_SAMPLE_RATE,
        cadence_core::runtime::MAX_AUDIO_SAMPLE_RATE
    );

    let flags = apply_temporary_solo_flags(app, solo)?;
    let grooves = app.filter_grooves().compiled_bank();
    let score = app.project().compile_with_grooves(&flags, &[], grooves)?;
    let bar_map = app.project().bar_map();
    let start_step = bar_map.bar_start((start_bar - 1) as usize);
    let end_step = bar_map.bar_start((end_bar - 1) as usize);
    let steps = end_step.saturating_sub(start_step).max(1);
    let (report, f32_frames) = render_schedule_f32(
        &[(0, &score)],
        start_step,
        steps,
        app.sample_bank(),
        sample_rate,
    )?;
    let wav_stats = write_stereo_wav_16bit(&out_path, sample_rate, &f32_frames, true)?;

    let total_frames = f32_frames.len();
    let score_len = score.step_ranges.len().max(1);
    let mut per_bar = Vec::with_capacity(bar_count as usize);
    let mut any_bar_clipped = false;
    let mut elapsed_sec = 0.0_f64;
    let mut from = 0usize;
    for idx in 0..bar_count as usize {
        let bar_start_step = bar_map.bar_start((start_bar - 1) as usize + idx);
        let bar_end_step = bar_map.bar_start((start_bar - 1) as usize + idx + 1);
        for s in bar_start_step..bar_end_step {
            let slot = (s % score_len as u64) as usize;
            elapsed_sec += cadence_core::dsp::step_seconds_at_bpm(score.bpm_at(slot));
        }
        let to = if idx + 1 == bar_count as usize {
            total_frames
        } else {
            ((elapsed_sec * f64::from(sample_rate)).round() as usize).clamp(from, total_frames)
        };
        let slice = &f32_frames[from..to];
        from = to;
        let mut bar_peak = 0.0_f64;
        let mut bar_sq = 0.0_f64;
        let mut bar_clipped = false;
        for &[l, r] in slice {
            if !l.is_finite() || !r.is_finite() || l.abs() > 1.0 || r.abs() > 1.0 {
                bar_clipped = true;
            }
            let lf = f64::from(cadence_core::dsp::sanitize_sample(l));
            let rf = f64::from(cadence_core::dsp::sanitize_sample(r));
            bar_peak = bar_peak.max(lf.abs()).max(rf.abs());
            bar_sq += 0.5 * (lf * lf + rf * rf);
        }
        any_bar_clipped |= bar_clipped;
        let bar_rms = (bar_sq / slice.len().max(1) as f64).sqrt();
        per_bar.push(serde_json::json!({
            "bar": start_bar + idx as u32,
            "peak_db": lin_to_db_f64(bar_peak),
            "rms_db": lin_to_db_f64(bar_rms),
            "clipped": bar_clipped,
        }));
    }

    let overall_peak = report.output.peak[0].max(report.output.peak[1]);
    let overall_rms = ((report.output.rms[0].powi(2) + report.output.rms[1].powi(2)) * 0.5).sqrt();
    let clipped = any_bar_clipped || report.racks.iter().any(|r| r.clipped);
    let duration_sec = wav_stats.frames as f64 / f64::from(sample_rate);
    let rack_dtos: Vec<RenderRackReportDto<'_>> =
        report.racks.iter().map(RenderRackReportDto::from).collect();
    let effect_dtos: Vec<RenderEffectReportDto> = report
        .effects
        .iter()
        .map(RenderEffectReportDto::from)
        .collect();

    Ok(serde_json::json!({
        "id": id,
        "ok": true,
        "revision": app.revision(),
        "listen": {
            "mode": "bars",
            "path": out_path.display().to_string(),
            "start_bar": start_bar,
            "end_bar": end_bar,
            "solo": solo,
            "sample_rate": sample_rate,
            "frames": wav_stats.frames,
            "duration_sec": duration_sec,
            "clipped": clipped,
            "full_scale_samples": wav_stats.full_scale_samples,
            "peak": report.output.peak,
            "peak_db": lin_to_db_f64(overall_peak),
            "rms": report.output.rms,
            "rms_db": lin_to_db_f64(overall_rms),
            "bars": per_bar,
            "racks": rack_dtos,
            "effects": effect_dtos,
        }
    }))
}

/// Wire/disk JSON serializer for [`cadence_engine::audio::RenderRackReport`].
#[derive(Serialize)]
pub struct RenderRackReportDto<'a> {
    pub rack: RackRefDto,
    pub name: &'a str,
    pub input_peak_hold: [f32; 2],
    pub output_peak_hold: [f32; 2],
    pub output_rms: [f32; 2],
    pub stereo_correlation: f32,
    pub hot: bool,
    pub clipped: bool,
}

impl<'a> From<&'a cadence_engine::audio::RenderRackReport> for RenderRackReportDto<'a> {
    fn from(r: &'a cadence_engine::audio::RenderRackReport) -> Self {
        Self {
            rack: RackRefDto::from(r.rack),
            name: &r.name,
            input_peak_hold: r.input_peak_hold,
            output_peak_hold: r.output_peak_hold,
            output_rms: r.output_rms,
            stereo_correlation: r.stereo_correlation,
            hot: r.hot,
            clipped: r.clipped,
        }
    }
}

/// Wire/disk JSON serializer for [`cadence_engine::audio::RenderEffectReport`].
#[derive(Serialize)]
pub struct RenderEffectReportDto {
    pub device_id: u64,
    pub rack: RackRefDto,
    pub kind: EffectKindDto,
    pub max_gr_db: f32,
    pub avg_gr_db: f32,
}

impl From<&cadence_engine::audio::RenderEffectReport> for RenderEffectReportDto {
    fn from(fx: &cadence_engine::audio::RenderEffectReport) -> Self {
        Self {
            device_id: fx.device_id,
            rack: RackRefDto::from(fx.rack),
            kind: EffectKindDto::from(fx.kind),
            max_gr_db: fx.max_gr_db,
            avg_gr_db: fx.avg_gr_db,
        }
    }
}

/// Wire/disk JSON serializer for [`cadence_engine::audio::RenderSignalReport`].
#[derive(Serialize)]
pub struct RenderSignalReportDto {
    pub frames: u64,
    pub peak: [f64; 2],
    pub rms: [f64; 2],
    pub dc: [f64; 2],
    pub full_scale_samples: u64,
}

impl From<&cadence_engine::audio::RenderSignalReport> for RenderSignalReportDto {
    fn from(sig: &cadence_engine::audio::RenderSignalReport) -> Self {
        Self {
            frames: sig.frames,
            peak: sig.peak,
            rms: sig.rms,
            dc: sig.dc,
            full_scale_samples: sig.full_scale_samples,
        }
    }
}

/// Wire/disk JSON serializer for [`cadence_engine::audio::RenderReport`].
#[derive(Serialize)]
pub struct RenderReportDto<'a> {
    pub bars: u32,
    pub sample_rate: u32,
    pub frames: u64,
    pub racks: Vec<RenderRackReportDto<'a>>,
    pub effects: Vec<RenderEffectReportDto>,
    pub output: RenderSignalReportDto,
    pub tail: RenderSignalReportDto,
    pub tail_start_frame: u64,
    pub tail_end_frame: u64,
}

impl<'a> From<&'a cadence_engine::audio::RenderReport> for RenderReportDto<'a> {
    fn from(report: &'a cadence_engine::audio::RenderReport) -> Self {
        Self {
            bars: report.bars,
            sample_rate: report.sample_rate,
            frames: report.frames,
            racks: report.racks.iter().map(RenderRackReportDto::from).collect(),
            effects: report
                .effects
                .iter()
                .map(RenderEffectReportDto::from)
                .collect(),
            output: RenderSignalReportDto::from(&report.output),
            tail: RenderSignalReportDto::from(&report.tail),
            tail_start_frame: report.tail_start_frame,
            tail_end_frame: report.tail_end_frame,
        }
    }
}

fn error_response(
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

fn focused_deck_label(app: &App) -> Option<String> {
    app.focused_deck_kind()
        .map(|kind| format!("{kind:?}").to_ascii_lowercase())
}

fn has_fatal_side_effect(outcome: &Outcome) -> bool {
    outcome.export.is_some()
        || outcome.bounce.is_some()
        || outcome.file_dialog.is_some()
        || outcome.audio_reconfigure.is_some()
        || outcome.audio_input_reconfigure.is_some()
        || outcome.recording_command.is_some()
        || outcome.audio_restart
}

struct StateResponseOptions {
    id: Option<serde_json::Value>,
    compact: bool,
    inspection: Option<InspectionReport>,
    prefer_model_bpm: bool,
    had_export: bool,
    had_fatal_side_effect: bool,
    host_error: Option<String>,
    keys_meta: Option<(usize, bool)>,
    pointer_meta: Option<(PointerOutcomeReport, bool)>,
}

/// Shared response-shaping tail for `keys` and `action` host requests.
fn finish_state_response(
    app: &mut App,
    ctx: &mut HostRequestContext<'_, '_>,
    hooks: &mut dyn OutcomeHooks,
    opts: StateResponseOptions,
) -> (serde_json::Value, bool) {
    let mut host_error = opts.host_error;
    let mut had_fatal_side_effect = opts.had_fatal_side_effect;

    let snapshot = if let Some(audio) = ctx.audio.as_deref_mut() {
        let snap = audio.snapshot();
        let observed = app.observe_snapshot(&snap);
        had_fatal_side_effect |= has_fatal_side_effect(&observed);
        let observed_needs_sync = observed.changed
            || observed.samples_changed
            || observed.project_boundary
            || !observed.transport.is_empty()
            || observed.audition.is_some()
            || !observed.live_notes_on.is_empty()
            || !observed.live_notes_off.is_empty()
            || observed.clear_mixer_meters.is_some()
            || observed.recording_command.is_some()
            || observed.audio_reconfigure.is_some()
            || observed.audio_input_reconfigure.is_some()
            || observed.audio_restart
            || observed.audio_rescan
            || observed.export.is_some()
            || observed.bounce.is_some();
        if observed_needs_sync {
            if let Err(err) = apply_outcome_with_hooks(app, Some(audio), &observed, hooks) {
                if host_error.is_none() {
                    host_error = Some(format!("{err:#}"));
                }
            }
            Some(audio.snapshot())
        } else {
            Some(snap)
        }
    } else {
        None
    };

    let mut response = if opts.compact {
        state_json::compact_state_response_json(app, opts.id, opts.inspection.as_ref())
    } else {
        state_json::full_state_response_json(app, opts.id, opts.inspection.as_ref())
    };
    if let Some((keys_sent, quit)) = opts.keys_meta {
        response["keys_sent"] = serde_json::json!(keys_sent);
        response["quit"] = serde_json::json!(quit);
        response["mode"] = serde_json::json!(app.mode_name());
        response["workspace"] = state_json::workspace_json(app.workspace());
        response["focused_deck"] = serde_json::json!(focused_deck_label(app));
    }
    if let Some((report, quit)) = opts.pointer_meta {
        response["pointer"] = serde_json::json!({
            "cursor": report.cursor,
            "hovered": report.hovered,
            "radial_target": report.radial_target,
            "redraw": report.redraw,
        });
        response["quit"] = serde_json::json!(quit);
        response["mode"] = serde_json::json!(app.mode_name());
        response["workspace"] = state_json::workspace_json(app.workspace());
        response["focused_deck"] = serde_json::json!(focused_deck_label(app));
    }
    response["active_bpm"] = serde_json::json!(effective_bpm(
        app,
        snapshot.as_ref(),
        ctx.audio.as_deref(),
        opts.prefer_model_bpm,
    ));
    let fallback_snap;
    let meter_snap = match snapshot.as_ref() {
        Some(snap) => snap,
        None => {
            fallback_snap = AudioSnapshot::default();
            &fallback_snap
        }
    };
    response["active_time_signature"] =
        serde_json::json!(app.active_time_signature_label(meter_snap));

    if let Some(snap) = snapshot.as_ref() {
        if opts.compact {
            response["playing"] = serde_json::json!(snap.playing);
            response["step"] = serde_json::json!(snap.absolute_step);
            response["rack_meters"] = serde_json::json!(rack_meters_json(app, snap));
            response["effect_meters"] = serde_json::json!(effect_meters_json(snap));
        }
        response["transport"] = transport_json(app, snap, ctx.audio.as_deref());
    }

    if opts.had_export {
        if let Some(summary) = &app.last_export_summary() {
            response["export"] = serde_json::json!({
                "target": summary.target,
                "files_written": summary.files_written,
                "duration_sec": summary.duration_sec,
                "peak_left_db": summary.peak_left_db,
                "peak_right_db": summary.peak_right_db,
                "rms_db": summary.rms_db,
                "clips": summary.clips,
                "sample_rate": summary.sample_rate,
            });
        }
    }

    let failed = host_error.is_some();
    if let Some(err_text) = host_error {
        response["audio_error"] = serde_json::json!(err_text);
        if had_fatal_side_effect {
            response["ok"] = serde_json::json!(false);
            response["error"] = serde_json::json!(err_text);
        }
    }

    (response, failed)
}

fn execute_screenshot(
    app: &App,
    req: ScreenshotRequest,
    ctx: &mut HostRequestContext<'_, '_>,
) -> Result<CapturedScreenshot> {
    if let Some(w) = req.width {
        ensure!(
            (MIN_SCREENSHOT_DIM..=MAX_SCREENSHOT_WIDTH).contains(&w),
            "Screenshot width {w} must be between {MIN_SCREENSHOT_DIM} and {MAX_SCREENSHOT_WIDTH}"
        );
    }
    if let Some(h) = req.height {
        ensure!(
            (MIN_SCREENSHOT_DIM..=MAX_SCREENSHOT_HEIGHT).contains(&h),
            "Screenshot height {h} must be between {MIN_SCREENSHOT_DIM} and {MAX_SCREENSHOT_HEIGHT}"
        );
    }
    let dest = req.out_path.unwrap_or_else(|| ctx.default_eye_path.clone());
    let snapshot = ctx
        .audio
        .as_deref()
        .map(AudioRuntime::snapshot)
        .unwrap_or_default();
    if let Some(capture) = ctx.capture_screenshot.as_deref_mut() {
        return capture.capture(app, &snapshot, &dest, req.width, req.height);
    }
    #[cfg(feature = "gui")]
    {
        use std::sync::Mutex;

        static HEADLESS_GPU_POOL: Mutex<Vec<cadence_gui::headless::HeadlessGpu>> =
            Mutex::new(Vec::new());

        let width = req.width.unwrap_or(DEFAULT_SCREENSHOT_WIDTH);
        let height = req.height.unwrap_or(DEFAULT_SCREENSHOT_HEIGHT);
        let audio_status = ctx
            .audio
            .as_deref()
            .map_or("headless", AudioRuntime::description);
        let frame_view = app.frame_view(&snapshot, audio_status);
        let theme = cadence_gui::theme::Theme::from_id(frame_view.chrome.theme);
        let mut gpu = match HEADLESS_GPU_POOL
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop()
        {
            Some(mut cached) => {
                cached.resize(width, height);
                cached
            }
            None => cadence_gui::headless::HeadlessGpu::new(width, height)?,
        };
        let render_res = gpu.render_frame_rgba8(&frame_view, &theme);
        {
            let mut pool = HEADLESS_GPU_POOL.lock().unwrap_or_else(|e| e.into_inner());
            if pool.len() < 2 {
                pool.push(gpu);
            }
        }
        let rgba = render_res?;
        cadence_gui::headless::save_rgba8_png(&dest, width, height, &rgba)?;
        Ok(CapturedScreenshot {
            path: dest,
            width,
            height,
            scale: 1.0,
        })
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = (&dest, &snapshot);
        bail!("This build has no GUI renderer; build with the gui feature to capture screenshots")
    }
}

/// Build a CPU `DisplayList` + `HitMap` at `(logical_width, logical_height)` and dispatch one
/// validated [`PointerRequest`] through a fresh `PointerController`.
#[cfg(feature = "gui")]
pub(crate) fn dispatch_pointer_on_frame(
    app: &mut App,
    snapshot: &AudioSnapshot,
    audio_status: &str,
    req: &PointerRequest,
    logical_width: f32,
    logical_height: f32,
) -> Result<PointerDispatchResult> {
    let gesture = req.to_synthetic_gesture()?;
    let viewport = cadence_gui::display::Rect::new(0.0, 0.0, logical_width, logical_height);
    let metrics = cadence_gui::layout::compute_pane_metrics_scaled(
        app.layout(),
        viewport,
        app.config().ui_scale,
    );
    app.set_viewport_metrics(metrics.mixer_inner_w, metrics.mixer_inner_h);
    app.set_bank_viewport_rows(metrics.bank_lane_rows, metrics.bank_material_rows);
    let frame_view = app.frame_view(snapshot, audio_status);
    let mut controller = cadence_gui::pointer::PointerController::new();
    let res = cadence_gui::pointer::dispatch_pointer_gesture_on_frame(
        &mut controller,
        gesture,
        app,
        &frame_view,
        logical_width,
        logical_height,
        1.0,
    );
    Ok(PointerDispatchResult::from_gui_result(res))
}

fn execute_pointer(
    app: &mut App,
    req: &PointerRequest,
    ctx: &mut HostRequestContext<'_, '_>,
) -> Result<PointerDispatchResult> {
    req.validate()?;
    let snapshot = ctx
        .audio
        .as_deref()
        .map(AudioRuntime::snapshot)
        .unwrap_or_default();
    if let Some(capture) = ctx.capture_screenshot.as_deref_mut() {
        if let Some(live_result) = capture.dispatch_pointer(app, &snapshot, req)? {
            return Ok(live_result);
        }
    }
    #[cfg(feature = "gui")]
    {
        let width = req.width.unwrap_or(DEFAULT_SCREENSHOT_WIDTH) as f32;
        let height = req.height.unwrap_or(DEFAULT_SCREENSHOT_HEIGHT) as f32;
        let audio_status = ctx
            .audio
            .as_deref()
            .map_or("headless", AudioRuntime::description);
        dispatch_pointer_on_frame(app, &snapshot, audio_status, req, width, height)
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = &snapshot;
        bail!("Pointer dispatch requires building with the 'gui' feature")
    }
}

/// Dispatch a parsed [`HostRequest`] against `app` using ONE unified SPOT shared by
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
        + usize::from(request.pointer.is_some());
    if op_count == 0 {
        return HostRequestOutcome::immediate_error(error_response(
            id,
            app.revision(),
            "Request must specify one of: action, keys, meters, listen, screenshot, or pointer",
        ));
    }
    if op_count > 1 {
        return HostRequestOutcome::immediate_error(error_response(
            id,
            app.revision(),
            "Request may specify only one of: action, keys, meters, listen, screenshot, or pointer",
        ));
    }

    if let Some(expected) = request.expected_revision {
        if expected != app.revision() {
            return HostRequestOutcome::immediate_error(error_response(
                id,
                app.revision(),
                format!(
                    "Revision conflict: expected {expected}, current {}",
                    app.revision()
                ),
            ));
        }
    }

    if let Some(ptr_req) = request.pointer {
        if let Err(err) = ptr_req.validate() {
            return HostRequestOutcome::immediate_error(error_response(
                id,
                app.revision(),
                format!("{err:#}"),
            ));
        }
        if let Err(err) = settle_browser_with_hooks(app, ctx.audio.as_deref_mut(), hooks, false) {
            return HostRequestOutcome::immediate_error(error_response(
                id,
                app.revision(),
                format!("Browser settle before pointer failed: {err:#}"),
            ));
        }
        return match execute_pointer(app, &ptr_req, ctx) {
            Ok(dispatched) => {
                let outcome = dispatched.outcome;
                let report = dispatched.report;
                let mut host_error: Option<String> = None;
                let had_fatal_side_effect = has_fatal_side_effect(&outcome);
                let had_export = outcome.export.is_some();
                let quit = outcome.quit;
                let audio_reconfigured = outcome_reconfigured_audio(&outcome);
                let mutated = outcome.changed
                    || outcome.samples_changed
                    || !outcome.transport.is_empty()
                    || report.redraw;

                if let Err(err) =
                    apply_outcome_with_hooks(app, ctx.audio.as_deref_mut(), &outcome, hooks)
                {
                    host_error = Some(format!("{err:#}"));
                }
                if !quit {
                    if let Err(err) =
                        settle_browser_with_hooks(app, ctx.audio.as_deref_mut(), hooks, false)
                    {
                        if host_error.is_none() {
                            host_error = Some(format!("{err:#}"));
                        }
                    }
                }

                let (response, failed) = finish_state_response(
                    app,
                    ctx,
                    hooks,
                    StateResponseOptions {
                        id,
                        compact: request.compact,
                        inspection: outcome.inspection.clone(),
                        prefer_model_bpm: outcome.changed || !outcome.transport.is_empty(),
                        had_export,
                        had_fatal_side_effect,
                        host_error,
                        keys_meta: None,
                        pointer_meta: Some((report, quit)),
                    },
                );

                HostRequestOutcome::Immediate {
                    response,
                    mutated,
                    quit,
                    failed,
                    audio_reconfigured,
                }
            }
            Err(err) => HostRequestOutcome::immediate_error(error_response(
                id,
                app.revision(),
                format!("{err:#}"),
            )),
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
                        "workspace": state_json::workspace_json(app.workspace()),
                        "focused_deck": focused_deck_label(app),
                        "status": app.status(),
                    },
                }),
                mutated: false,
                quit: false,
                failed: false,
                audio_reconfigured: false,
            },
            Err(err) => HostRequestOutcome::immediate_error(error_response(
                id,
                app.revision(),
                format!("{err:#}"),
            )),
        };
    }

    if let Some(keys) = request.keys {
        let mut keys_sent = 0usize;
        let mut quit = false;
        let mut audio_reconfigured = false;
        let mut host_error: Option<String> = None;
        let mut had_fatal_side_effect = false;
        let mut last_inspection: Option<InspectionReport> = None;
        let mut had_export = false;

        for (idx, &decoded) in keys.decoded().iter().enumerate() {
            if let Err(err) = settle_browser_with_hooks(app, ctx.audio.as_deref_mut(), hooks, false)
            {
                return HostRequestOutcome::Immediate {
                    response: error_response(
                        id,
                        app.revision(),
                        format!("Browser settle before key {} failed: {err:#}", idx + 1),
                    ),
                    mutated: keys_sent > 0,
                    quit,
                    failed: true,
                    audio_reconfigured,
                };
            }
            let outcome = match app.dispatch_decoded_key(decoded) {
                Ok(out) => out,
                Err(err) => {
                    return HostRequestOutcome::Immediate {
                        response: error_response(
                            id,
                            app.revision(),
                            format!("Key {} failed: {err:#}", idx + 1),
                        ),
                        mutated: keys_sent > 0,
                        quit,
                        failed: true,
                        audio_reconfigured,
                    };
                }
            };
            keys_sent += 1;
            had_export |= outcome.export.is_some();
            audio_reconfigured |= outcome_reconfigured_audio(&outcome);
            if outcome.inspection.is_some() {
                last_inspection = outcome.inspection.clone();
            }
            had_fatal_side_effect |= has_fatal_side_effect(&outcome);
            if let Err(err) =
                apply_outcome_with_hooks(app, ctx.audio.as_deref_mut(), &outcome, hooks)
            {
                if host_error.is_none() {
                    host_error = Some(format!("{err:#}"));
                }
            }
            if let Err(err) = settle_browser_with_hooks(app, ctx.audio.as_deref_mut(), hooks, false)
            {
                if host_error.is_none() {
                    host_error = Some(format!("{err:#}"));
                }
            }
            if outcome.quit {
                quit = true;
                break;
            }
        }
        if !quit {
            if let Err(err) = settle_browser_with_hooks(app, ctx.audio.as_deref_mut(), hooks, false)
            {
                if host_error.is_none() {
                    host_error = Some(format!("{err:#}"));
                }
            }
        }

        let (response, failed) = finish_state_response(
            app,
            ctx,
            hooks,
            StateResponseOptions {
                id,
                compact: request.compact,
                inspection: last_inspection,
                prefer_model_bpm: keys_sent > 0,
                had_export,
                had_fatal_side_effect,
                host_error,
                keys_meta: Some((keys_sent, quit)),
                pointer_meta: None,
            },
        );

        return HostRequestOutcome::Immediate {
            response,
            mutated: keys_sent > 0,
            quit,
            failed,
            audio_reconfigured,
        };
    }

    if request.meters {
        let (playing, step, active_bpm, rack_meters, effect_meters, health, audio_input) =
            if let Some(audio) = ctx.audio.as_deref() {
                let snap = audio.snapshot();
                (
                    snap.playing,
                    snap.absolute_step,
                    effective_bpm(app, Some(&snap), Some(audio), false),
                    rack_meters_json(app, &snap),
                    effect_meters_json(&snap),
                    audio_health_json(&snap, Some(audio)),
                    audio_input_json(&snap),
                )
            } else {
                let empty = AudioSnapshot::default();
                (
                    app.playing(),
                    app.transport_step(),
                    effective_bpm(app, Some(&empty), None, false),
                    Vec::new(),
                    Vec::new(),
                    audio_health_json(&empty, None),
                    audio_input_json(&empty),
                )
            };
        return HostRequestOutcome::Immediate {
            response: serde_json::json!({
                "id": id,
                "ok": true,
                "revision": app.revision(),
                "playing": playing,
                "step": step,
                "bpm": app.project().bpm.as_f64(),
                "active_bpm": active_bpm,
                "time_signature": app.project().time_signature.label(),
                "active_time_signature": app.project().time_signature_at(app.song_position(step)).label(),
                "status": app.status(),
                "dirty": app.dirty(),
                "rack_meters": rack_meters,
                "effect_meters": effect_meters,
                "health": health,
                "audio_input": audio_input,
            }),
            mutated: false,
            quit: false,
            failed: false,
            audio_reconfigured: false,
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
                        audio_reconfigured: false,
                    },
                    Err(err) => HostRequestOutcome::immediate_error(error_response(
                        id,
                        app.revision(),
                        format!("{err:#}"),
                    )),
                }
            }
            ListenRequest::Live {
                seconds,
                sample_rate,
                out_path,
            } => {
                let Some(audio) = ctx.audio.as_deref() else {
                    return HostRequestOutcome::immediate_error(error_response(
                        id,
                        app.revision(),
                        "listen --live requires a running audio engine (use live GUI --ctl or --stdio; use listen --bars for offline rendering)",
                    ));
                };
                if !seconds.is_finite() || seconds <= 0.0 {
                    return HostRequestOutcome::immediate_error(error_response(
                        id,
                        app.revision(),
                        "listen --live seconds must be a positive finite number",
                    ));
                };
                if !(cadence_core::runtime::MIN_AUDIO_SAMPLE_RATE
                    ..=cadence_core::runtime::MAX_AUDIO_SAMPLE_RATE)
                    .contains(&sample_rate)
                {
                    return HostRequestOutcome::immediate_error(error_response(
                        id,
                        app.revision(),
                        format!(
                            "listen sample_rate must be between {} and {} Hz",
                            cadence_core::runtime::MIN_AUDIO_SAMPLE_RATE,
                            cadence_core::runtime::MAX_AUDIO_SAMPLE_RATE
                        ),
                    ));
                }
                if let Some(busy) = ctx.live_tap_busy {
                    if busy
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_err()
                    {
                        return HostRequestOutcome::immediate_error(error_response(
                            id,
                            app.revision(),
                            "Another live audio capture is already in progress; retry once it finishes",
                        ));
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

    let Some(action) = request.action else {
        unreachable!("op_count == 1");
    };
    let is_get_state = matches!(action, Action::GetState);

    match app.apply(action) {
        Ok(outcome) => {
            let mut host_error: Option<String> = None;
            let had_fatal_side_effect = has_fatal_side_effect(&outcome);
            let audio_reconfigured = outcome_reconfigured_audio(&outcome);

            if let Err(err) =
                apply_outcome_with_hooks(app, ctx.audio.as_deref_mut(), &outcome, hooks)
            {
                host_error = Some(format!("{err:#}"));
            }

            let (response, failed) = finish_state_response(
                app,
                ctx,
                hooks,
                StateResponseOptions {
                    id,
                    compact: request.compact,
                    inspection: outcome.inspection.clone(),
                    prefer_model_bpm: outcome.changed || !outcome.transport.is_empty(),
                    had_export: outcome.export.is_some(),
                    had_fatal_side_effect,
                    host_error,
                    keys_meta: None,
                    pointer_meta: None,
                },
            );

            HostRequestOutcome::Immediate {
                response,
                mutated: !is_get_state || outcome.changed || outcome.samples_changed,
                quit: outcome.quit,
                failed,
                audio_reconfigured,
            }
        }
        Err(error) => HostRequestOutcome::immediate_error(error_response(
            id,
            app.revision(),
            format!("{error:#}"),
        )),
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
        Err(error) => HostRequestOutcome::immediate_error(error_response(
            None,
            app.revision(),
            error.to_string(),
        )),
    }
}

enum OwnedRequestLine {
    Eof,
    Complete(Vec<u8>),
    Oversized,
}

fn default_headless_ear_path() -> PathBuf {
    std::env::temp_dir().join(format!("cadence-ear-{}.wav", std::process::id()))
}

fn default_headless_eye_path() -> PathBuf {
    std::env::temp_dir().join(format!("cadence-eye-{}.png", std::process::id()))
}

fn tick_live(app: &mut App, audio: &mut AudioRuntime) -> Result<()> {
    audio.set_rack_activity_watch(app.active_patchbay_target());
    let mut hooks = HeadlessOutcomeHooks;
    match app.poll_browser_updates() {
        Ok(outcome) => apply_outcome_with_hooks(app, Some(audio), &outcome, &mut hooks)?,
        Err(error) => app.set_status(format!("{error:#}")),
    }
    let snapshot = audio.snapshot();
    let observed = app.observe_snapshot(&snapshot);
    apply_outcome_with_hooks(app, Some(audio), &observed, &mut hooks)?;
    Ok(())
}

struct TempMediaCleanup {
    ear: PathBuf,
    eye: PathBuf,
}

impl Drop for TempMediaCleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.ear);
        let _ = std::fs::remove_file(&self.eye);
    }
}

fn run_live_listen_with_ticks(
    app: &mut App,
    audio: &mut AudioRuntime,
    job: LiveListenJob,
) -> Result<(serde_json::Value, bool)> {
    struct LiveListenWorkerGuard {
        cancel: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }
    impl Drop for LiveListenWorkerGuard {
        fn drop(&mut self) {
            self.cancel.store(true, Ordering::Release);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    let req_id = job.request_id().cloned();
    let rev = app.revision();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let (done_tx, done_rx) = mpsc::sync_channel::<(serde_json::Value, bool)>(1);
    let handle = match std::thread::Builder::new()
        .name("cadence-stdio-live-listen".into())
        .spawn(move || {
            let _ = done_tx.send(job.execute_with_cancel(Some(&worker_cancel)));
        }) {
        Ok(handle) => handle,
        Err(err) => {
            return Ok((
                error_response(
                    req_id,
                    rev,
                    format!("Failed to spawn live listen worker: {err}"),
                ),
                true,
            ));
        }
    };
    let mut guard = LiveListenWorkerGuard {
        cancel,
        handle: Some(handle),
    };
    let result = loop {
        tick_live(app, audio)?;
        match done_rx.recv_timeout(IDLE_TICK) {
            Ok(done) => break done,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break (
                    error_response(req_id, rev, "Live listen worker terminated unexpectedly"),
                    true,
                );
            }
        }
    };
    if let Some(handle) = guard.handle.take() {
        let _ = handle.join();
    }
    Ok(result)
}

/// Read requests from `input` until it ends, writing one JSON response per
/// line to `output`. Successful requests stay applied when a later one fails.
pub fn process_requests<R: BufRead + Send + 'static, W: Write>(
    app: &mut App,
    mut input: R,
    mut stdout: W,
    engine: Option<&mut AudioRuntime>,
) -> Result<()> {
    let default_ear = default_headless_ear_path();
    let default_eye = default_headless_eye_path();
    let _media_cleanup = TempMediaCleanup {
        ear: default_ear.clone(),
        eye: default_eye.clone(),
    };
    let tap_busy = Arc::new(AtomicBool::new(false));
    let mut hooks = HeadlessOutcomeHooks;

    if let Some(audio) = engine {
        let (tx, rx) = mpsc::sync_channel::<io::Result<OwnedRequestLine>>(STDIO_QUEUE_CAPACITY);
        std::thread::Builder::new()
            .name("cadence-stdio-reader".into())
            .spawn(move || {
                let mut line = Vec::with_capacity(MAX_REQUEST_BYTES);
                loop {
                    match read_request_line(&mut input, &mut line) {
                        Ok(RequestLine::Eof) => {
                            let _ = tx.send(Ok(OwnedRequestLine::Eof));
                            break;
                        }
                        Ok(RequestLine::Oversized) => {
                            if tx.send(Ok(OwnedRequestLine::Oversized)).is_err() {
                                break;
                            }
                        }
                        Ok(RequestLine::Complete) => {
                            if tx
                                .send(Ok(OwnedRequestLine::Complete(line.clone())))
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(err) => {
                            let _ = tx.send(Err(err));
                            break;
                        }
                    }
                }
            })
            .context("Spawning stdio reader thread")?;
        let mut failed = false;
        loop {
            tick_live(app, audio)?;
            match rx.recv_timeout(IDLE_TICK) {
                Ok(Ok(OwnedRequestLine::Eof)) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(Err(err)) => return Err(err.into()),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Ok(Ok(OwnedRequestLine::Oversized)) => {
                    failed = true;
                    let response =
                        error_response(None, app.revision(), "JSONL request exceeds 64 KiB");
                    serde_json::to_writer(&mut stdout, &response)?;
                    writeln!(stdout)?;
                    stdout.flush()?;
                }
                Ok(Ok(OwnedRequestLine::Complete(bytes))) => {
                    if bytes.iter().all(u8::is_ascii_whitespace) {
                        continue;
                    }
                    tick_live(app, audio)?;
                    let mut ctx = HostRequestContext {
                        audio: Some(&mut *audio),
                        default_ear_path: default_ear.clone(),
                        default_eye_path: default_eye.clone(),
                        live_tap_busy: Some(&tap_busy),
                        capture_screenshot: None,
                    };
                    let (response, req_failed, quit) =
                        match execute_host_request_bytes(app, &bytes, &mut ctx, &mut hooks) {
                            HostRequestOutcome::Immediate {
                                response,
                                failed,
                                quit,
                                ..
                            } => (response, failed, quit),
                            HostRequestOutcome::DeferredLiveListen(job) => {
                                let (resp, fail) = run_live_listen_with_ticks(app, audio, job)?;
                                (resp, fail, false)
                            }
                        };
                    failed |= req_failed;
                    serde_json::to_writer(&mut stdout, &response)?;
                    writeln!(stdout)?;
                    stdout.flush()?;
                    if quit {
                        break;
                    }
                }
            }
        }
        let shutdown = app.shutdown();
        let _ = apply_outcome_with_hooks(app, Some(audio), &shutdown, &mut hooks);
        if failed {
            bail!("one or more JSONL requests failed; successful requests remain applied");
        }
        return Ok(());
    }

    let mut line = Vec::with_capacity(MAX_REQUEST_BYTES);
    let mut failed = false;
    loop {
        match app.poll_browser_updates() {
            Ok(outcome) => {
                if let Err(error) = apply_outcome_with_hooks(app, None, &outcome, &mut hooks) {
                    app.set_status(format!("{error:#}"));
                }
            }
            Err(error) => app.set_status(format!("{error:#}")),
        }
        let mut quit = false;
        let response = match read_request_line(&mut input, &mut line)? {
            RequestLine::Eof => break,
            RequestLine::Oversized => {
                failed = true;
                error_response(None, app.revision(), "JSONL request exceeds 64 KiB")
            }
            RequestLine::Complete if line.iter().all(u8::is_ascii_whitespace) => continue,
            RequestLine::Complete => {
                let mut ctx = HostRequestContext {
                    audio: None,
                    default_ear_path: default_ear.clone(),
                    default_eye_path: default_eye.clone(),
                    live_tap_busy: Some(&tap_busy),
                    capture_screenshot: None,
                };
                let (response, req_failed, req_quit) =
                    match execute_host_request_bytes(app, &line, &mut ctx, &mut hooks) {
                        HostRequestOutcome::Immediate {
                            response,
                            failed,
                            quit,
                            ..
                        } => (response, failed, quit),
                        HostRequestOutcome::DeferredLiveListen(job) => {
                            let (resp, fail) = job.execute();
                            (resp, fail, false)
                        }
                    };
                failed |= req_failed;
                quit = req_quit;
                response
            }
        };
        serde_json::to_writer(&mut stdout, &response)?;
        writeln!(stdout)?;
        stdout.flush()?;
        if quit {
            break;
        }
    }
    let shutdown = app.shutdown();
    let _ = apply_outcome_with_hooks(app, None, &shutdown, &mut hooks);
    if failed {
        bail!("one or more JSONL requests failed; successful requests remain applied");
    }
    Ok(())
}

pub const MAX_REQUEST_BYTES: usize = 65_536;
const STDIO_QUEUE_CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestLine {
    Eof,
    Complete,
    Oversized,
}

/// Maximum total bytes drained after exceeding `max_bytes` while searching for `\n`
/// before aborting an unbounded frame with an `InvalidData` I/O error.
pub const MAX_OVERSIZED_DRAIN_BYTES: usize = 4 * 1024 * 1024;

/// Read one newline-delimited frame bounded to `max_bytes`.
///
/// When `drain_oversized` is true, bytes past `max_bytes` are discarded up to
/// `max_bytes.saturating_mul(64).min(MAX_OVERSIZED_DRAIN_BYTES)` until the terminating
/// `\n` (or EOF) so streaming JSONL sessions recover on the next line while terminating
/// cleanly with an error on unbounded non-newline streams.
/// When false, returns [`RequestLine::Oversized`] immediately without waiting for `\n`.
pub fn read_bounded_line<R: BufRead>(
    input: &mut R,
    line: &mut Vec<u8>,
    max_bytes: usize,
    drain_oversized: bool,
) -> io::Result<RequestLine> {
    line.clear();
    let drain_cap = max_bytes.saturating_mul(64).min(MAX_OVERSIZED_DRAIN_BYTES);
    let mut saw_bytes = false;
    let mut oversized = false;
    let mut drained_bytes: usize = 0;
    loop {
        let available = input.fill_buf()?;
        if available.is_empty() {
            return Ok(if !saw_bytes {
                RequestLine::Eof
            } else if oversized {
                RequestLine::Oversized
            } else {
                RequestLine::Complete
            });
        }
        saw_bytes = true;
        let newline = available.iter().position(|&byte| byte == b'\n');
        let length = newline.unwrap_or(available.len());
        if !oversized {
            if length <= max_bytes.saturating_sub(line.len()) {
                line.extend_from_slice(&available[..length]);
            } else {
                let overflow = length.saturating_sub(max_bytes.saturating_sub(line.len()));
                oversized = true;
                line.clear();
                if !drain_oversized {
                    input.consume(length + usize::from(newline.is_some()));
                    return Ok(RequestLine::Oversized);
                }
                drained_bytes = drained_bytes.saturating_add(overflow);
            }
        } else {
            drained_bytes = drained_bytes.saturating_add(length);
        }
        input.consume(length + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(if oversized {
                RequestLine::Oversized
            } else {
                RequestLine::Complete
            });
        }
        if oversized && drained_bytes > drain_cap {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "oversized frame exceeded {drain_cap}-byte drain limit without terminating newline"
                ),
            ));
        }
    }
}

pub fn read_request_line<R: BufRead>(input: &mut R, line: &mut Vec<u8>) -> io::Result<RequestLine> {
    read_bounded_line(input, line, MAX_REQUEST_BYTES, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::MemoryHostIo;
    use cadence_core::material::Project;

    #[test]
    fn dropping_live_listen_job_without_execute_releases_tap_busy_guard() {
        let mut app = App::new_with_host_io(
            Project::demo(),
            PathBuf::from("/virtual/project.json"),
            Arc::new(MemoryHostIo::default()),
        )
        .unwrap();
        let mut audio =
            AudioRuntime::start_with_samples(app.audio_project().clone(), app.sample_bank(), true)
                .unwrap();
        let busy = Arc::new(AtomicBool::new(false));
        let mut ctx = HostRequestContext {
            audio: Some(&mut audio),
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

        let outcome = execute_host_request(&mut app, make_live_req(42), &mut ctx, &mut hooks);
        let HostRequestOutcome::DeferredLiveListen(job) = outcome else {
            panic!("expected DeferredLiveListen");
        };
        assert_eq!(job.request_id(), Some(&serde_json::json!(42)));
        assert!(
            busy.load(Ordering::Acquire),
            "live_tap_busy must be true while job is alive"
        );

        // Second concurrent request is cleanly rejected while job holds the guard.
        let busy_outcome = execute_host_request(&mut app, make_live_req(43), &mut ctx, &mut hooks);
        assert!(matches!(
            busy_outcome,
            HostRequestOutcome::Immediate { failed: true, .. }
        ));

        // Simulating a thread::Builder::spawn failure: drop `job` without calling `execute()`.
        drop(job);
        assert!(
            !busy.load(Ordering::Acquire),
            "dropping LiveListenJob without execute() must release live_tap_busy"
        );

        // Subsequent request immediately acquires the guard again.
        let outcome3 = execute_host_request(&mut app, make_live_req(44), &mut ctx, &mut hooks);
        assert!(matches!(
            outcome3,
            HostRequestOutcome::DeferredLiveListen(_)
        ));
        assert!(busy.load(Ordering::Acquire));
        drop(outcome3);
        assert!(
            !busy.load(Ordering::Acquire),
            "dropping outcome3 immediately clears live_tap_busy again"
        );
    }

    #[test]
    fn meters_and_state_responses_expose_audio_health_and_dispatch_audio_actions() {
        let mut app = App::new_with_host_io(
            Project::demo(),
            PathBuf::from("/virtual/project.json"),
            Arc::new(MemoryHostIo::default()),
        )
        .unwrap();
        let mut audio =
            AudioRuntime::start_with_samples(app.audio_project().clone(), app.sample_bank(), true)
                .unwrap();
        let mut ctx = HostRequestContext {
            audio: Some(&mut audio),
            default_ear_path: PathBuf::from("/virtual/ear.wav"),
            default_eye_path: PathBuf::from("/virtual/eye.png"),
            live_tap_busy: None,
            capture_screenshot: None,
        };
        let mut hooks = HeadlessOutcomeHooks;

        let meters = execute_host_request(
            &mut app,
            HostRequest {
                id: Some(serde_json::json!(1)),
                meters: true,
                ..HostRequest::default()
            },
            &mut ctx,
            &mut hooks,
        );
        let HostRequestOutcome::Immediate {
            response, failed, ..
        } = meters
        else {
            panic!("expected Immediate meters response");
        };
        assert!(!failed);
        assert_eq!(response["ok"], true);
        assert_eq!(response["bpm"], app.project().bpm.as_f64());
        assert_eq!(response["active_bpm"], app.project().bpm.as_f64());
        assert_eq!(response["health"]["status"], "silent");
        assert_eq!(response["health"]["overloaded"], false);
        assert_eq!(response["health"]["failed"], false);
        assert_eq!(response["health"]["xrun_count"], 0);
        assert!(response["health"]["description"]
            .as_str()
            .is_some_and(|d| d.contains("Silent")));

        let rescan = execute_host_request(
            &mut app,
            HostRequest {
                id: Some(serde_json::json!(2)),
                compact: true,
                action: Some(Action::RescanAudio),
                ..HostRequest::default()
            },
            &mut ctx,
            &mut hooks,
        );
        let HostRequestOutcome::Immediate {
            response: rescan_resp,
            failed: rescan_failed,
            ..
        } = rescan
        else {
            panic!("expected Immediate rescan response");
        };
        assert!(!rescan_failed);
        assert_eq!(rescan_resp["ok"], true);
        assert_eq!(rescan_resp["active_bpm"], app.project().bpm.as_f64());
        assert_eq!(
            rescan_resp["transport"]["active_bpm"],
            app.project().bpm.as_f64()
        );
        assert_eq!(rescan_resp["transport"]["health"]["status"], "silent");
        assert!(app.devices().inventory.silent_mode);
        assert_eq!(app.devices().inventory.active_sample_rate, 48_000);

        let panic_res = execute_host_request(
            &mut app,
            HostRequest {
                id: Some(serde_json::json!(3)),
                compact: true,
                action: Some(Action::AudioPanic),
                ..HostRequest::default()
            },
            &mut ctx,
            &mut hooks,
        );
        let HostRequestOutcome::Immediate {
            response: panic_resp,
            failed: panic_failed,
            ..
        } = panic_res
        else {
            panic!("expected Immediate panic response");
        };
        assert!(!panic_failed);
        assert_eq!(panic_resp["ok"], true);
        assert_eq!(panic_resp["playing"], false);
    }

    #[test]
    fn host_request_validates_op_count_and_rejects_unknown_fields() {
        let mut app = App::new_with_host_io(
            Project::demo(),
            PathBuf::from("/virtual/project.json"),
            Arc::new(MemoryHostIo::default()),
        )
        .unwrap();
        let mut ctx = HostRequestContext {
            audio: None,
            default_ear_path: PathBuf::from("/virtual/ear.wav"),
            default_eye_path: PathBuf::from("/virtual/eye.png"),
            live_tap_busy: None,
            capture_screenshot: None,
        };
        let mut hooks = HeadlessOutcomeHooks;

        let empty = execute_host_request_bytes(&mut app, b"{}", &mut ctx, &mut hooks);
        let HostRequestOutcome::Immediate {
            response: empty_resp,
            failed: empty_failed,
            ..
        } = empty
        else {
            panic!("expected Immediate error for empty request");
        };
        assert!(empty_failed);
        assert_eq!(empty_resp["ok"], false);
        assert_eq!(
            empty_resp["error"],
            "Request must specify one of: action, keys, meters, listen, screenshot, or pointer"
        );

        let multi = execute_host_request(
            &mut app,
            HostRequest {
                meters: true,
                action: Some(Action::GetState),
                ..HostRequest::default()
            },
            &mut ctx,
            &mut hooks,
        );
        let HostRequestOutcome::Immediate {
            response: multi_resp,
            failed: multi_failed,
            ..
        } = multi
        else {
            panic!("expected Immediate error for multiple ops");
        };
        assert!(multi_failed);
        assert_eq!(
            multi_resp["error"],
            "Request may specify only one of: action, keys, meters, listen, screenshot, or pointer"
        );

        let unknown =
            execute_host_request_bytes(&mut app, br#"{"unknown_op":true}"#, &mut ctx, &mut hooks);
        let HostRequestOutcome::Immediate {
            response: unknown_resp,
            failed: unknown_failed,
            ..
        } = unknown
        else {
            panic!("expected Immediate parse error for unknown field");
        };
        assert!(unknown_failed);
        assert_eq!(unknown_resp["ok"], false);
        assert!(unknown_resp["error"]
            .as_str()
            .is_some_and(|e| e.contains("unknown field `unknown_op`")));
    }

    #[test]
    fn has_fatal_side_effect_covers_audio_input_and_recording_commands() {
        use cadence_app::RecordingHostCommand;
        use cadence_core::runtime::{AudioInputRequest, AudioStreamRequest};

        assert!(!has_fatal_side_effect(&Outcome::default()));
        assert!(!has_fatal_side_effect(&Outcome {
            changed: true,
            ..Outcome::default()
        }));
        assert!(has_fatal_side_effect(&Outcome {
            audio_reconfigure: Some(AudioStreamRequest::default()),
            ..Outcome::default()
        }));
        assert!(has_fatal_side_effect(&Outcome {
            audio_input_reconfigure: Some(AudioInputRequest::default()),
            ..Outcome::default()
        }));
        assert!(has_fatal_side_effect(&Outcome {
            recording_command: Some(RecordingHostCommand::Cancel),
            ..Outcome::default()
        }));
        assert!(has_fatal_side_effect(&Outcome {
            audio_restart: true,
            ..Outcome::default()
        }));
    }

    #[test]
    fn audio_input_and_recording_errors_mark_action_and_keys_responses_failed() {
        struct FailingRecordingHooks;
        impl OutcomeHooks for FailingRecordingHooks {
            fn handle_recording(
                &mut self,
                _audio: &mut AudioRuntime,
                _cmd: &cadence_app::RecordingHostCommand,
            ) -> Result<()> {
                bail!("synthetic recorder failure");
            }
        }

        let mut app = App::new_with_host_io(
            Project::demo(),
            PathBuf::from("/virtual/project.json"),
            Arc::new(MemoryHostIo::default()),
        )
        .unwrap();
        let mut audio =
            AudioRuntime::start_with_samples(app.audio_project().clone(), app.sample_bank(), true)
                .unwrap();
        let mut ctx = HostRequestContext {
            audio: Some(&mut audio),
            default_ear_path: PathBuf::from("/virtual/ear.wav"),
            default_eye_path: PathBuf::from("/virtual/eye.png"),
            live_tap_busy: None,
            capture_screenshot: None,
        };
        let mut hooks = FailingRecordingHooks;

        // Configure a virtual audio input so `ToggleAudioRecord` emits `recording_command`.
        app.set_audio_inventory(cadence_core::runtime::AudioInventory {
            active_input: Some("Virtual Mic".into()),
            active_input_sample_rate: 48_000,
            active_input_channels: 2,
            inputs: vec![cadence_core::runtime::AudioDeviceInfo {
                name: "Virtual Mic".into(),
                is_default: true,
                default_sample_rate: 48_000,
                supported_sample_rates: vec![44_100, 48_000],
                min_buffer_frames: Some(64),
                max_buffer_frames: Some(2048),
                channels: 2,
            }],
            ..Default::default()
        });
        app.apply_config(cadence_core::config::UserConfig {
            audio_input_device: Some("Virtual Mic".into()),
            show_output_monitor: app.monitor_visible(),
            ..app.config().clone()
        })
        .unwrap();
        app.set_config_persist_on_change(false);

        // 1. Failing `recording_command` via `Action` flips `ok: false` and sets `error`.
        let rec_act = execute_host_request(
            &mut app,
            HostRequest {
                id: Some(serde_json::json!("rec-act-fail")),
                compact: true,
                action: Some(Action::ToggleAudioRecord),
                ..HostRequest::default()
            },
            &mut ctx,
            &mut hooks,
        );
        let HostRequestOutcome::Immediate {
            response: act_resp,
            failed: act_failed,
            ..
        } = rec_act
        else {
            panic!("expected Immediate response");
        };
        assert!(act_failed);
        assert_eq!(act_resp["ok"], false);
        assert!(act_resp["error"]
            .as_str()
            .is_some_and(|e| e.contains("synthetic recorder failure")));
        assert_eq!(act_resp["error"], act_resp["audio_error"]);

        // 2. Failing `recording_command` via `keys` (`t` -> `a`) also flips `ok: false` and sets
        // `error` through the shared response helper.
        let rec_keys = execute_host_request(
            &mut app,
            HostRequest {
                id: Some(serde_json::json!("rec-keys-fail")),
                compact: true,
                keys: Some(KeySequence::from_steps(["t", "r", "r"]).unwrap()),
                ..HostRequest::default()
            },
            &mut ctx,
            &mut hooks,
        );
        let HostRequestOutcome::Immediate {
            response: rec_resp,
            failed: rec_failed,
            ..
        } = rec_keys
        else {
            panic!("expected Immediate response");
        };
        assert!(rec_failed);
        assert_eq!(rec_resp["ok"], false);
        assert!(rec_resp["error"]
            .as_str()
            .is_some_and(|e| e.contains("synthetic recorder failure")));
        assert_eq!(rec_resp["error"], rec_resp["audio_error"]);
        assert_eq!(rec_resp["keys_sent"], 3);

        // 3. `finish_state_response` marks `audio_input_reconfigure` errors fatal (`ok: false`).
        let in_outcome = Outcome {
            audio_input_reconfigure: Some(cadence_core::runtime::AudioInputRequest::default()),
            ..Outcome::default()
        };
        let (in_resp, in_failed) = finish_state_response(
            &mut app,
            &mut ctx,
            &mut hooks,
            StateResponseOptions {
                id: Some(serde_json::json!("in-fail")),
                compact: true,
                inspection: None,
                prefer_model_bpm: false,
                had_export: false,
                had_fatal_side_effect: has_fatal_side_effect(&in_outcome),
                host_error: Some("input open failed".into()),
                keys_meta: None,
                pointer_meta: None,
            },
        );
        assert!(in_failed);
        assert_eq!(in_resp["ok"], false);
        assert_eq!(in_resp["error"], "input open failed");
        assert_eq!(in_resp["audio_error"], "input open failed");
    }

    #[test]
    fn live_listen_job_aborts_immediately_when_cancel_flag_is_set() {
        let mut app = App::new_in_memory(
            cadence_core::material::Project::demo(),
            PathBuf::from("cancel_listen.json"),
        )
        .unwrap();
        let mut audio =
            AudioRuntime::start_with_samples(app.audio_project().clone(), app.sample_bank(), true)
                .unwrap();
        let mut hooks = HeadlessOutcomeHooks;
        let busy = Arc::new(AtomicBool::new(false));
        let ear =
            std::env::temp_dir().join(format!("cadence-cancel-test-{}.wav", std::process::id()));
        let mut ctx = HostRequestContext {
            audio: Some(&mut audio),
            default_ear_path: ear.clone(),
            default_eye_path: PathBuf::from("unused.png"),
            live_tap_busy: Some(&busy),
            capture_screenshot: None,
        };
        let out = execute_host_request(
            &mut app,
            HostRequest {
                id: Some(serde_json::json!("live-cancel")),
                listen: Some(ListenRequest::Live {
                    seconds: 20.0,
                    sample_rate: 24_000,
                    out_path: Some(ear.clone()),
                }),
                ..HostRequest::default()
            },
            &mut ctx,
            &mut hooks,
        );
        let HostRequestOutcome::DeferredLiveListen(job) = out else {
            panic!("expected DeferredLiveListen");
        };
        assert!(busy.load(Ordering::Acquire));

        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let started = Instant::now();
        let handle = std::thread::spawn(move || job.execute_with_cancel(Some(&worker_cancel)));
        std::thread::sleep(Duration::from_millis(25));
        cancel.store(true, Ordering::Release);
        let (resp, failed) = handle.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(failed);
        assert_eq!(resp["ok"], false);
        assert!(!busy.load(Ordering::Acquire));
        let _ = std::fs::remove_file(&ear);
    }

    #[test]
    fn read_bounded_line_aborts_unbounded_non_newline_stream_and_recovers_bounded_oversized() {
        use std::io::{BufReader, Cursor, Read};

        struct ChunkedRepeat {
            byte: u8,
            chunk: usize,
        }
        impl Read for ChunkedRepeat {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = buf.len().min(self.chunk);
                buf[..n].fill(self.byte);
                Ok(n)
            }
        }

        // 1. Infinite single-buffer non-newline stream terminates cleanly with InvalidData.
        let mut line = Vec::new();
        let mut infinite = BufReader::new(io::repeat(b'x'));
        let err = read_bounded_line(&mut infinite, &mut line, 64, true).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("drain limit"), "unexpected: {err}");

        // 2. Small-chunk unbounded non-newline stream terminates promptly once past drain cap.
        let mut chunked = BufReader::with_capacity(
            16,
            ChunkedRepeat {
                byte: b'y',
                chunk: 16,
            },
        );
        let err = read_bounded_line(&mut chunked, &mut line, 64, true).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);

        // 3. Moderately oversized frame with terminating `\n` inside drain cap recovers on next line.
        let mut data = vec![b'z'; 96];
        data.push(b'\n');
        data.extend_from_slice(b"{\"ok\":true}\n");
        let mut cursor = BufReader::new(Cursor::new(data));
        assert_eq!(
            read_bounded_line(&mut cursor, &mut line, 64, true).unwrap(),
            RequestLine::Oversized
        );
        assert_eq!(
            read_bounded_line(&mut cursor, &mut line, 64, true).unwrap(),
            RequestLine::Complete
        );
        assert_eq!(line, b"{\"ok\":true}");
    }
}
