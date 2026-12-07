//! Audio tap capture (`LiveListenJob`), offline bar-window rendering (`execute_listen_bars`),
//! live meter/health JSON projection, `StateReport` enrichment, and GPU screenshot capture.

use super::{
    error_response, CapturedScreenshot, FocusEndpointReport, HostRequestContext, ScreenshotRequest,
};
use crate::host::{build_sample_bank_for_plan, project_snapshot_telemetry, OutcomeHooks};
use anyhow::{bail, ensure, Result};
use cadence_app::view::AudioTelemetry;
use cadence_app::{App, AppOutcome, StateReport};
use cadence_core::config::{MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH};
use cadence_core::dsp::{lin_to_db_f64, resample_stereo, sanitize_sample};
use cadence_core::eval::{
    compile_execution_plan_with_context, CompileContext, ExecutionPlan, StreamOp,
};
use cadence_core::graph::{GroupId, NodeBody, NodeId, Project};
use cadence_core::music::TimeSignature;
use cadence_core::runtime::{
    AudioSnapshot, DEFAULT_SAMPLE_RATE_HZ, MAX_AUDIO_SAMPLE_RATE_HZ, MIN_AUDIO_SAMPLE_RATE_HZ,
};
use cadence_engine::audio::{
    render_schedule_f32, write_stereo_wav_16bit, AudioRuntime, AudioTapHandle, FLOAT_CLIP_THRESHOLD,
};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

pub const MAX_LISTEN_BARS: u32 = 256;
pub const MIN_SCREENSHOT_DIM: u32 = 64;
pub const MAX_SCREENSHOT_WIDTH: u32 = MAX_WINDOW_WIDTH;
pub const MAX_SCREENSHOT_HEIGHT: u32 = MAX_WINDOW_HEIGHT;

const TAP_RESERVE_FRAMES: usize = 1024;
const TAP_DEADLINE_SLACK_SECS: f64 = 3.0;
const TAP_POLL_INTERVAL: Duration = Duration::from_millis(12);

/// Authoritative stereo peak, stereo power RMS, dBFS, and clipping summary shared by
/// `listen --live`, `listen --bars`, and offline WAV export telemetry.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StereoLevelSummary {
    pub peak_db: f64,
    pub rms_db: f64,
    pub clipped: bool,
}

impl StereoLevelSummary {
    pub(crate) fn from_frames(frames: &[[f32; 2]]) -> Self {
        let mut peak = 0.0_f64;
        let mut sq_sum = 0.0_f64;
        let mut clipped = false;
        for &[l, r] in frames {
            if !l.is_finite()
                || !r.is_finite()
                || l.abs() > FLOAT_CLIP_THRESHOLD
                || r.abs() > FLOAT_CLIP_THRESHOLD
            {
                clipped = true;
            }
            let lf = f64::from(sanitize_sample(l));
            let rf = f64::from(sanitize_sample(r));
            peak = peak.max(lf.abs()).max(rf.abs());
            sq_sum += 0.5 * (lf * lf + rf * rf);
        }
        let rms = (sq_sum / frames.len().max(1) as f64).sqrt();
        Self {
            peak_db: lin_to_db_f64(peak),
            rms_db: lin_to_db_f64(rms),
            clipped,
        }
    }

    pub(crate) fn from_channel_stats(
        peak_lr: [f64; 2],
        rms_lr: [f64; 2],
        clipped: bool,
    ) -> (Self, [f64; 2]) {
        let overall_peak = peak_lr[0].max(peak_lr[1]);
        let overall_rms = (0.5 * (rms_lr[0] * rms_lr[0] + rms_lr[1] * rms_lr[1])).sqrt();
        let peak_lr_db = [lin_to_db_f64(peak_lr[0]), lin_to_db_f64(peak_lr[1])];
        (
            Self {
                peak_db: lin_to_db_f64(overall_peak),
                rms_db: lin_to_db_f64(overall_rms),
                clipped,
            },
            peak_lr_db,
        )
    }
}

pub(super) struct TapBusyGuard {
    pub tap: AudioTapHandle,
    pub busy: Option<Arc<AtomicBool>>,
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
/// running [`execute`](Self::execute) unconditionally stops the tap and releases
/// `live_tap_busy`.
pub struct LiveListenJob {
    pub(super) id: Option<serde_json::Value>,
    pub(super) revision: u64,
    pub(super) seconds: f64,
    pub(super) sample_rate: u32,
    pub(super) out_path: PathBuf,
    pub(super) guard: TapBusyGuard,
}

impl LiveListenJob {
    pub fn request_id(&self) -> Option<&serde_json::Value> {
        self.id.as_ref()
    }

    /// Collect live speaker output from the lock-free tap ring, resample cleanly to
    /// `sample_rate`, write stereo 16-bit WAV atomically, and return structured telemetry.
    pub fn execute(self) -> (serde_json::Value, bool) {
        let id = self.id.clone();
        let revision = self.revision;
        let _guard = self.guard;
        let tap = &_guard.tap;
        let result: Result<serde_json::Value> = (|| {
            let src_sr = tap.sample_rate();
            let target_src_frames = ((self.seconds * f64::from(src_sr)).round() as usize).max(1);
            let mut captured: Vec<[f32; 2]> =
                Vec::with_capacity(target_src_frames + TAP_RESERVE_FRAMES);
            let mut dropped_frames = 0u64;
            tap.start();
            let deadline =
                Instant::now() + Duration::from_secs_f64(self.seconds + TAP_DEADLINE_SLACK_SECS);
            while captured.len() < target_src_frames && Instant::now() < deadline {
                dropped_frames = dropped_frames.saturating_add(tap.drain(&mut captured));
                if !tap.is_alive() {
                    break;
                }
                if captured.len() < target_src_frames {
                    std::thread::sleep(TAP_POLL_INTERVAL);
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
            let summary = StereoLevelSummary::from_frames(&captured);
            let resampled = resample_stereo(&captured, src_sr, self.sample_rate);
            let wav_report =
                write_stereo_wav_16bit(&self.out_path, self.sample_rate, &resampled, true)?;
            let duration_sec = wav_report.frames as f64 / f64::from(self.sample_rate);
            let clipped = summary.clipped || wav_report.full_scale_samples > 0;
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
                    "peak_db": summary.peak_db,
                    "rms_db": summary.rms_db,
                    "clipped": clipped,
                    "full_scale_samples": wav_report.full_scale_samples,
                    "dropped_frames": dropped_frames,
                }
            }))
        })();
        match result {
            Ok(resp) => (resp, false),
            Err(err) => (
                error_response(self.id, self.revision, format!("{err:#}")),
                true,
            ),
        }
    }
}

pub(super) fn bus_meters_json(app: &App, telemetry: &AudioTelemetry) -> Vec<serde_json::Value> {
    telemetry
        .bus_meters
        .iter()
        .map(|(&nid, m)| {
            let (name, role) = app
                .project()
                .graph
                .node(nid)
                .map(|n| {
                    let role = match &n.body {
                        NodeBody::Bus(b) => Some(b.role),
                        _ => None,
                    };
                    (n.name.as_str(), role)
                })
                .unwrap_or(("Bus", None));
            serde_json::json!({
                "node_id": nid,
                "name": name,
                "role": role,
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

pub(super) fn effect_meters_json(
    app: &App,
    snapshot: &AudioSnapshot,
    plan: Option<&ExecutionPlan>,
) -> Vec<serde_json::Value> {
    let effect_count = snapshot
        .effect_meter_count
        .min(snapshot.effect_meters.len());
    let active_effects = &snapshot.effect_meters[..effect_count];
    if let Some(exec) = plan {
        let mut out = Vec::new();
        for op in &exec.stream_ops {
            if let StreamOp::EffectInsert {
                node_id, device_id, ..
            } = *op
            {
                if let Some(em) = active_effects.iter().find(|e| e.device_id == device_id) {
                    let name = app
                        .project()
                        .graph
                        .node(node_id)
                        .map_or("Effect", |n| n.name.as_str());
                    out.push(serde_json::json!({
                        "node_id": node_id,
                        "name": name,
                        "device_id": device_id,
                        "gain_reduction_db": em.gain_reduction_db,
                        "gr_hold_db": em.gr_hold_db,
                    }));
                }
            }
        }
        return out;
    }
    active_effects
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

pub(super) fn audio_health_json(
    snapshot: &AudioSnapshot,
    audio: Option<&AudioRuntime>,
) -> serde_json::Value {
    let h = snapshot.health;
    serde_json::json!({
        "status": h.status,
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
        "error_code": h.error_code,
        "description": audio.map(AudioRuntime::description),
        "last_error": audio.and_then(AudioRuntime::last_error),
    })
}

pub(super) fn audio_input_json(snapshot: &AudioSnapshot) -> serde_json::Value {
    let inp = snapshot.input;
    serde_json::json!({
        "status": inp.status,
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
        "capture_phase": inp.capture_phase,
        "captured_frames": inp.captured_frames,
        "dropped_frames": inp.dropped_frames,
    })
}

pub(super) fn active_tempo_and_meter(
    app: &App,
    plan: Option<&ExecutionPlan>,
    step: u64,
    audio: Option<&AudioRuntime>,
    snapshot: Option<&AudioSnapshot>,
    prefer_model: bool,
) -> (f64, TimeSignature) {
    let p = app.project();
    let span = plan.and_then(|pl| {
        let total = pl.timeline.total_steps.max(1);
        pl.timeline.span_at_step(step % total)
    });
    let resolved = p.resolve_section(app.nav().active_section).ok();
    let model_bpm = span.map_or_else(
        || resolved.as_ref().map_or(p.meta.bpm, |r| r.bpm),
        |s| s.bpm,
    );
    let ts = span.map_or_else(
        || {
            resolved
                .as_ref()
                .map_or(p.meta.time_signature, |r| r.time_signature)
        },
        |s| s.time_signature,
    );
    let bpm = if !prefer_model {
        if let Some(rt) = audio {
            if snapshot.is_none_or(|s| !s.pending) {
                rt.active_bpm()
            } else {
                model_bpm
            }
        } else {
            model_bpm
        }
    } else {
        model_bpm
    };
    (bpm, ts)
}

fn apply_temporary_solo(project: &Project, solo: &[String]) -> Result<Project> {
    let mut cloned = project.clone();
    if solo.is_empty() {
        return Ok(cloned);
    }
    let mut keep = BTreeSet::new();
    for raw in solo {
        let token = raw.trim();
        ensure!(!token.is_empty(), "Empty --solo node/group specifier");
        let node_token = token.strip_prefix("node:").unwrap_or(token);
        let parsed_nid = node_token.parse::<u64>().ok().and_then(NodeId::new);

        if let Some(nid) = cloned
            .graph
            .nodes()
            .values()
            .find(|n| parsed_nid == Some(n.id) || n.name.eq_ignore_ascii_case(token))
            .map(|n| n.id)
        {
            keep.insert(nid);
            continue;
        }

        let group_token = token.strip_prefix("group:").unwrap_or(token);
        let parsed_gid = group_token.parse::<u64>().ok().and_then(GroupId::new);
        if let Some(members) = cloned
            .graph
            .groups()
            .values()
            .find(|g| parsed_gid == Some(g.id) || g.name.eq_ignore_ascii_case(token))
            .map(|g| &g.members)
        {
            keep.extend(members.iter().copied());
            continue;
        }

        let nodes: Vec<&str> = cloned
            .graph
            .nodes()
            .values()
            .map(|n| n.name.as_str())
            .collect();
        let groups: Vec<&str> = cloned
            .graph
            .groups()
            .values()
            .map(|g| g.name.as_str())
            .collect();
        bail!(
            "Unknown solo target '{token}' (nodes: [{}], groups: [{}])",
            nodes.join(", "),
            groups.join(", ")
        );
    }
    cloned.graph.solo_only_nodes(&keep);
    Ok(cloned)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_listen_bars(
    app: &App,
    id: Option<serde_json::Value>,
    start_bar: u32,
    end_bar: u32,
    solo: &[String],
    sample_rate: u32,
    out_path: PathBuf,
    compile_ctx: &CompileContext<'_>,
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
        (MIN_AUDIO_SAMPLE_RATE_HZ..=MAX_AUDIO_SAMPLE_RATE_HZ).contains(&sample_rate),
        "Listen sample_rate must be between {MIN_AUDIO_SAMPLE_RATE_HZ} and {MAX_AUDIO_SAMPLE_RATE_HZ} Hz"
    );

    let solo_project = apply_temporary_solo(app.project(), solo)?;
    let plan = compile_execution_plan_with_context(
        &solo_project,
        Some(app.live_values()),
        sample_rate,
        compile_ctx,
    )?;
    let start_step = plan.timeline.bar_map.bar_start((start_bar - 1) as usize);
    let end_step = plan.timeline.bar_map.bar_start((end_bar - 1) as usize);
    let steps = end_step.saturating_sub(start_step).max(1);
    let bank = build_sample_bank_for_plan(app, &plan).bank;
    let (report, f32_frames) =
        render_schedule_f32(&[(0, &plan.score)], start_step, steps, bank, sample_rate)?;
    let wav_stats = write_stereo_wav_16bit(&out_path, sample_rate, &f32_frames, true)?;

    let total_frames = f32_frames.len();
    let base_frame = plan
        .timeline
        .bar_map
        .step_to_frame(start_step as f64, sample_rate);
    let mut per_bar = Vec::with_capacity(bar_count as usize);
    let mut any_bar_clipped = false;
    for idx in 0..bar_count as usize {
        let bar_idx = (start_bar - 1) as usize + idx;
        let bar_start_step = plan.timeline.bar_map.bar_start(bar_idx);
        let bar_end_step = plan.timeline.bar_map.bar_end(bar_idx);
        let from = (plan
            .timeline
            .bar_map
            .step_to_frame(bar_start_step as f64, sample_rate)
            .saturating_sub(base_frame) as usize)
            .min(total_frames);
        let to = (plan
            .timeline
            .bar_map
            .step_to_frame(bar_end_step as f64, sample_rate)
            .saturating_sub(base_frame) as usize)
            .clamp(from, total_frames);
        let bar_summary = StereoLevelSummary::from_frames(&f32_frames[from..to]);
        any_bar_clipped |= bar_summary.clipped;
        per_bar.push(serde_json::json!({
            "bar": start_bar + idx as u32,
            "peak_db": bar_summary.peak_db,
            "rms_db": bar_summary.rms_db,
            "clipped": bar_summary.clipped,
        }));
    }

    let clipped = any_bar_clipped || report.channels.iter().any(|c| c.clipped);
    let (overall, _) =
        StereoLevelSummary::from_channel_stats(report.output.peak, report.output.rms, clipped);
    let duration_sec = wav_stats.frames as f64 / f64::from(sample_rate);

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
            "clipped": overall.clipped,
            "full_scale_samples": wav_stats.full_scale_samples,
            "peak": report.output.peak,
            "peak_db": overall.peak_db,
            "rms": report.output.rms,
            "rms_db": overall.rms_db,
            "bars": per_bar,
            "channels": report.channels,
            "effects": report.effects,
        }
    }))
}

fn build_state_report(app: &App, compact: bool) -> StateReport {
    let p = app.project();
    let resolved = p.resolve_section(app.nav().active_section).ok();
    StateReport {
        revision: app.revision(),
        dirty: app.dirty(),
        mode: app.mode_name().to_string(),
        title: p.meta.title.clone(),
        bpm: p.meta.bpm,
        active_bpm: resolved.as_ref().map_or(p.meta.bpm, |r| r.bpm),
        time_signature: p.meta.time_signature,
        active_time_signature: resolved
            .as_ref()
            .map_or(p.meta.time_signature, |r| r.time_signature),
        playing: app.transport().playing,
        step: app.transport().step,
        center_node: app.nav().center_id,
        active_section: app.nav().active_section,
        nodes: p.graph.nodes().len(),
        wires: p.graph.wires().len(),
        groups: p.graph.groups().len(),
        project: (!compact).then(|| p.clone()),
    }
}

/// Populate live Starfield, Lens, Ribbon, Corner Moon, and typography telemetry fields
/// onto a `--ctl` / MCP JSON response object from one single point of truth.
pub(super) fn insert_starfield_state_fields(
    obj: &mut serde_json::Map<String, serde_json::Value>,
    app: &App,
) {
    let sf = app.starfield();
    obj.insert("workspace_mode".into(), serde_json::json!(sf.mode));
    obj.insert(
        "focus_id".into(),
        serde_json::json!(FocusEndpointReport::from(sf.focus_id)),
    );
    obj.insert("center_id".into(), serde_json::json!(sf.center_id));
    obj.insert("cam_zoom".into(), serde_json::json!(sf.cam_zoom));
    obj.insert("pan".into(), serde_json::json!([sf.pan_x, sf.pan_y]));
    obj.insert(
        "lens_kind".into(),
        serde_json::json!(sf.active_lens().map(|f| f.lens_kind)),
    );
    obj.insert(
        "lens_stack_depth".into(),
        serde_json::json!(sf.lens_stack.len()),
    );
    obj.insert("ribbon_visible".into(), serde_json::json!(sf.show_ribbon));
    obj.insert("focused_moon".into(), serde_json::json!(sf.focused_moon));
    obj.insert("mix_focus".into(), serde_json::json!(sf.mix_focus));
    obj.insert(
        "provenance_open".into(),
        serde_json::json!(sf.provenance.is_some()),
    );
    obj.insert(
        "provenance_node".into(),
        serde_json::json!(sf.provenance.map(|p| p.node_id)),
    );
    obj.insert(
        "font_family".into(),
        serde_json::json!(app.config().font_family),
    );
    obj.insert(
        "ui_scale".into(),
        serde_json::json!(app.config().clamped_ui_scale()),
    );
}

fn insert_session_transport_fields(
    obj: &mut serde_json::Map<String, serde_json::Value>,
    app: &App,
) {
    obj.insert("status".into(), serde_json::json!(app.status()));
    obj.insert("vamp".into(), serde_json::Value::Bool(app.transport().vamp));
    obj.insert(
        "follow".into(),
        serde_json::Value::Bool(app.transport().follow),
    );
    obj.insert(
        "record_armed".into(),
        serde_json::Value::Bool(app.transport().record_armed),
    );
    obj.insert(
        "audition_node".into(),
        serde_json::json!(app.transport().audition_node),
    );
    obj.insert(
        "cued_section".into(),
        serde_json::json!(app
            .transport()
            .cued_section
            .map(|(section, pass)| serde_json::json!({ "section": section, "pass": pass }))),
    );
}

/// Serialize the canonical compact session state JSON shared by `--key-script` `expect`
/// assertions and compact host protocol responses.
pub(crate) fn serialize_compact_state_json(app: &App) -> serde_json::Value {
    let report = build_state_report(app, true);
    let mut state = serde_json::to_value(&report).unwrap_or_else(|_| serde_json::json!({}));
    if let Some(obj) = state.as_object_mut() {
        obj.insert("mode_badge".into(), serde_json::json!(app.mode_badge()));
        obj.insert(
            "sheet_open".into(),
            serde_json::Value::Bool(app.sheet().is_some()),
        );
        obj.insert(
            "radial_open".into(),
            serde_json::Value::Bool(app.radial().is_some()),
        );
        obj.insert(
            "jam_open".into(),
            serde_json::Value::Bool(app.jam().is_open()),
        );
        insert_session_transport_fields(obj, app);
        insert_starfield_state_fields(obj, app);
    }
    state
}

/// Populate `bus_meters`, `effect_meters`, `health`, `audio_input` (and optional `master` or
/// `transport` envelope) from a single computation of bus and dynamics meters.
#[allow(clippy::too_many_arguments)]
pub(crate) fn insert_meter_telemetry_fields(
    obj: &mut serde_json::Map<String, serde_json::Value>,
    app: &App,
    snap: &AudioSnapshot,
    telemetry: &AudioTelemetry,
    plan: Option<&ExecutionPlan>,
    audio: Option<&AudioRuntime>,
    include_master: bool,
    transport_envelope: Option<(f64, TimeSignature)>,
) {
    let buses = serde_json::Value::Array(bus_meters_json(app, telemetry));
    let effects = serde_json::Value::Array(effect_meters_json(app, snap, plan));
    let health = audio_health_json(snap, audio);
    let audio_input = audio_input_json(snap);

    if include_master {
        obj.insert(
            "master".into(),
            serde_json::json!({
                "peak": telemetry.master_peak,
                "peak_hold": telemetry.master_peak_hold,
                "clipped": telemetry.master_clipped,
            }),
        );
    }

    if let Some((active_bpm, active_ts)) = transport_envelope {
        obj.insert(
            "transport".into(),
            serde_json::json!({
                "bus_meters": buses.clone(),
                "effect_meters": effects.clone(),
                "health": health,
                "audio_input": audio_input,
                "playing": telemetry.playing,
                "absolute_step": telemetry.absolute_step,
                "pending": snap.pending,
                "next_step": snap.next_step,
                "active_bpm": active_bpm,
                "active_time_signature": active_ts,
            }),
        );
        obj.insert("bus_meters".into(), buses);
        obj.insert("effect_meters".into(), effects);
    } else {
        obj.insert("bus_meters".into(), buses);
        obj.insert("effect_meters".into(), effects);
        obj.insert("health".into(), health);
        obj.insert("audio_input".into(), audio_input);
    }
}

pub(super) struct StateResponseOptions {
    pub id: Option<serde_json::Value>,
    pub compact: bool,
    pub prefer_model_bpm: bool,
    pub had_export: bool,
    pub had_fatal_side_effect: bool,
    pub host_error: Option<String>,
    pub outcome: AppOutcome,
    pub keys_sent: Option<usize>,
}

pub(super) fn finish_state_response(
    app: &mut App,
    ctx: &mut HostRequestContext<'_, '_>,
    hooks: &mut dyn OutcomeHooks,
    opts: StateResponseOptions,
) -> (serde_json::Value, bool) {
    let mut host_error = opts.host_error;
    if let Some(audio) = ctx.audio.as_deref_mut() {
        if let Err(err) = ctx.runtime_state.observe_live_engine(app, audio, hooks) {
            if host_error.is_none() {
                host_error = Some(format!("{err:#}"));
            }
        }
    }

    let report = opts
        .outcome
        .state
        .clone()
        .unwrap_or_else(|| build_state_report(app, opts.compact));
    let mut response = serde_json::to_value(&report).unwrap_or_else(|_| serde_json::json!({}));
    if let Some(obj) = response.as_object_mut() {
        obj.insert("id".into(), opts.id.unwrap_or(serde_json::Value::Null));
        obj.insert("ok".into(), serde_json::Value::Bool(true));
        insert_session_transport_fields(obj, app);
        insert_starfield_state_fields(obj, app);
        if let Some(nid) = opts.outcome.created_node {
            obj.insert("created_node".into(), serde_json::json!(nid));
        }
        if let Some(wid) = opts.outcome.created_wire {
            obj.insert("created_wire".into(), serde_json::json!(wid));
        }
        if let Some(gid) = opts.outcome.created_group {
            obj.insert("created_group".into(), serde_json::json!(gid));
        }
        if let Some(keys_sent) = opts.keys_sent {
            obj.insert("keys_sent".into(), serde_json::json!(keys_sent));
            obj.insert("quit".into(), serde_json::Value::Bool(opts.outcome.quit));
        } else if opts.outcome.quit {
            obj.insert("quit".into(), serde_json::Value::Bool(true));
        }
    }

    if let Some(audio) = ctx.audio.as_deref() {
        let snap = audio.snapshot();
        let telemetry = ctx.runtime_state.build_telemetry(app, audio);
        let plan = ctx.runtime_state.cached_plan();
        let live_step = telemetry.absolute_step;
        let (active_bpm, active_ts) = active_tempo_and_meter(
            app,
            plan,
            live_step,
            Some(audio),
            Some(&snap),
            opts.prefer_model_bpm,
        );
        if let Some(obj) = response.as_object_mut() {
            obj.insert("playing".into(), serde_json::json!(telemetry.playing));
            obj.insert("step".into(), serde_json::json!(live_step));
            obj.insert("active_bpm".into(), serde_json::json!(active_bpm));
            obj.insert("active_time_signature".into(), serde_json::json!(active_ts));
            insert_meter_telemetry_fields(
                obj,
                app,
                &snap,
                &telemetry,
                plan,
                Some(audio),
                false,
                Some((active_bpm, active_ts)),
            );
        }
    } else {
        let _ = ctx.runtime_state.ensure_plan(app, DEFAULT_SAMPLE_RATE_HZ);
        let (active_bpm, active_ts) = active_tempo_and_meter(
            app,
            ctx.runtime_state.cached_plan(),
            app.transport().step,
            None,
            None,
            true,
        );
        response["active_bpm"] = serde_json::json!(active_bpm);
        response["active_time_signature"] = serde_json::json!(active_ts);
    }

    if opts.had_export {
        if let Some(summary) = &ctx.runtime_state.last_export {
            response["export"] = serde_json::to_value(summary).unwrap_or_default();
        }
    }

    let mut failed = false;
    if let Some(err_text) = host_error {
        response["audio_error"] = serde_json::json!(err_text);
        if opts.had_fatal_side_effect {
            response["ok"] = serde_json::json!(false);
            response["error"] = serde_json::json!(err_text);
            failed = true;
        }
    }

    (response, failed)
}

pub(super) fn build_request_telemetry(
    app: &App,
    ctx: &mut HostRequestContext<'_, '_>,
) -> AudioTelemetry {
    if let Some(audio) = ctx.audio.as_deref() {
        ctx.runtime_state.build_telemetry(app, audio)
    } else {
        let _ = ctx.runtime_state.ensure_plan(app, DEFAULT_SAMPLE_RATE_HZ);
        project_snapshot_telemetry(
            app,
            &AudioSnapshot::default(),
            ctx.runtime_state.cached_plan(),
            None,
        )
    }
}

pub(super) fn execute_screenshot(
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
    let telemetry = build_request_telemetry(app, ctx);
    if let Some(capture) = ctx.capture_screenshot.as_deref_mut() {
        return capture.capture(app, &telemetry, &dest, req.width, req.height);
    }
    #[cfg(feature = "gui")]
    {
        let (cfg_w, cfg_h) = app.config().window_dimensions();
        let width = req.width.unwrap_or(cfg_w);
        let height = req.height.unwrap_or(cfg_h);
        let scale = app.config().clamped_ui_scale();
        let view = app.workspace_view(&telemetry);
        let theme = cadence_gui::theme::Theme::from_id(view.theme);
        let mut gpu = cadence_gui::headless::HeadlessGpu::new(width, height)?;
        let rgba = gpu.render_frame_rgba8(&view, &theme)?;
        cadence_gui::headless::save_rgba8_png(&dest, width, height, &rgba)?;
        Ok(CapturedScreenshot {
            path: dest,
            width,
            height,
            scale,
        })
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = (&dest, &telemetry);
        bail!("This build has no GUI renderer; build with the gui feature to capture screenshots")
    }
}
