//! Hosting the app: connecting GPU window, scripts, stdio, and live `--ctl`
//! sockets to `cadence_app::App` and `AudioRuntime`.

pub mod bridge;
pub mod ctl;
pub mod export;
#[cfg(feature = "gui")]
pub mod gui;
mod kit_render;
pub mod mcp;
pub mod protocol;
pub mod recording;
mod script;
pub mod session;

pub use bridge::{
    apply_outcome, apply_outcome_with_hooks, project_snapshot_telemetry,
    project_telemetry_from_snapshot, EngineRuntimeState, ExportWavSummary, HeadlessOutcomeHooks,
    OutcomeHooks, TelemetrySnapshot,
};
pub use export::{
    default_demo_project, execute_export_wav, execute_export_wav_with_context, render_graph_stems,
    render_graph_stems_with_context, render_take_wav, render_take_wav_with_context,
    GraphStemExportSummary,
};
#[cfg(feature = "gui")]
pub use gui::run_gui;
pub use kit_render::{
    render_kit, ExportedVoicePreset, KitRenderOptions, KitRenderSummary, RenderedVoiceSummary,
};
pub use protocol::{
    execute_host_request, execute_host_request_bytes, process_requests,
    process_requests_with_session, process_requests_with_take, CapturedScreenshot,
    FocusEndpointReport, HostRequest, HostRequestContext, HostRequestOutcome, ListenRequest,
    LiveListenJob, PointerButton, PointerKind, PointerModifiers, PointerRequest, ScreenshotCapture,
    ScreenshotRequest,
};
pub use recording::{replay_take_into_app, HostRecorder, HostTakeRecorder};
pub use script::{replay_key_script, replay_key_script_str, ScriptStep};
pub use session::{HostOsIo, HostSession};

use anyhow::Result;
use cadence_app::App;
use cadence_core::assets::{load_graph_samples_with, SampleIssue, SampleLoadReport};
use cadence_core::bundle::{load_bundle, BUNDLE_EXTENSION, BUNDLE_PROJECT_FILE};
use cadence_core::eval::{compile_execution_plan_with_context, CompileContext, ExecutionPlan};
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::graph::{load_project, NodeBody, Project};
use cadence_core::rack::module_sample_key;
use cadence_core::runtime::{sort_sample_bank, AudioStreamRequest};
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::score::ScoreWindow;
use cadence_core::store::SessionDir;
use cadence_engine::audio::AudioRuntime;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Throttled atomic crash-recovery autosave tied to a [`SessionDir`].
pub struct RecoverySync {
    session: Option<SessionDir>,
    last_revision: Option<u64>,
    last_write: Instant,
    has_written: bool,
}

impl RecoverySync {
    pub fn new(session: Option<SessionDir>) -> Self {
        let has_written = session.as_ref().is_some_and(SessionDir::has_recovery);
        Self {
            session,
            last_revision: None,
            last_write: Instant::now() - Duration::from_secs(10),
            has_written,
        }
    }

    pub fn session_dir(&self) -> Option<&SessionDir> {
        self.session.as_ref()
    }

    pub fn sync(&mut self, app: &App) {
        let Some(session) = &self.session else {
            return;
        };
        if app.dirty() {
            let rev = app.revision();
            if self.last_revision != Some(rev)
                && self.last_write.elapsed() >= Duration::from_secs(2)
                && session.write_recovery(app.project()).is_ok()
            {
                self.last_revision = Some(rev);
                self.last_write = Instant::now();
                self.has_written = true;
            }
        } else if self.has_written {
            session.clear_recovery();
            self.last_revision = None;
            self.has_written = false;
        }
    }

    /// Force an immediate recovery flush on exit: persists dirty edits unconditionally
    /// (bypassing the 2-second live throttle) or removes any stale snapshot when clean.
    pub fn flush_on_exit(&mut self, app: &App) -> Result<()> {
        let Some(session) = &self.session else {
            return Ok(());
        };
        if app.dirty() {
            let rev = app.revision();
            if self.last_revision != Some(rev) || !self.has_written {
                session.write_recovery(app.project())?;
                self.last_revision = Some(rev);
                self.last_write = Instant::now();
                self.has_written = true;
            }
        } else {
            session.clear_recovery();
            self.last_revision = None;
            self.has_written = false;
        }
        Ok(())
    }
}

/// Load a saved `.json` graph [`Project`] or a `.cadpkg` portable bundle directory,
/// returning `(project, canonical_project_json_path)`.
pub fn load_graph_project_or_bundle(path: &Path) -> Result<(Project, PathBuf)> {
    let is_bundle = path.is_dir()
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case(BUNDLE_EXTENSION));
    if is_bundle {
        let (project, bundle_dir) = load_bundle(path)?;
        Ok((project, bundle_dir.join(BUNDLE_PROJECT_FILE)))
    } else {
        let project = load_project(path)?;
        Ok((project, path.to_path_buf()))
    }
}

/// Load a crash-recovery graph [`Project`] snapshot from `session` if present.
pub fn load_session_recovery_project(session: &SessionDir) -> Result<Option<Project>> {
    session.load_recovery()
}

/// Build a sorted [`SampleBank`] + readiness diagnostics for an [`ExecutionPlan`],
/// prioritizing in-memory `app.doc.sample_buffers()` (e.g. unsaved `ProcessSample` edits)
/// over disk lookups through `app.host_io`.
pub fn build_sample_bank_for_plan(app: &App, plan: &ExecutionPlan) -> SampleLoadReport {
    build_sample_bank_for_score(app, &plan.score, Some(plan))
}

/// Build a sorted [`SampleBank`] + readiness diagnostics for any [`ScoreWindow`]
/// (including isolated `AuditionPlan` scores).
pub fn build_sample_bank_for_score(
    app: &App,
    score: &ScoreWindow,
    plan: Option<&ExecutionPlan>,
) -> SampleLoadReport {
    let mut lib = app
        .host_io()
        .discover_samples(&[], app.project_path(), app.config());
    build_sample_bank_for_score_with_lib(app, score, plan, &mut lib)
}

/// Build a sorted [`SampleBank`] reusing a caller-cached [`SampleLibrary`] so repeated
/// compilations avoid redundant filesystem rescans.
pub fn build_sample_bank_for_score_with_lib(
    app: &App,
    score: &ScoreWindow,
    plan: Option<&ExecutionPlan>,
    lib: &mut SampleLibrary,
) -> SampleLoadReport {
    let mut by_path: BTreeMap<String, Arc<SampleData>> = BTreeMap::new();
    for (&nid, sample) in app.sample_buffers() {
        if let Some(NodeBody::Sampler(sm)) = app.project().graph.node(nid).map(|n| &n.body) {
            if let Some(p) = &sm.path {
                by_path.insert(p.clone(), Arc::clone(sample));
            }
        }
    }

    let mut base = load_graph_samples_with(
        app.project(),
        lib,
        |p| app.host_io().is_file(p),
        |p| app.host_io().canonicalize(p),
        |p, lbl| app.host_io().load_sample_file(p, lbl),
    );

    if let Some(exec) = plan {
        for vg in &exec.voice_groups {
            for (&nid, &(zid, mid)) in &vg.node_to_module {
                if let Some(buf) = app.sample_buffer(nid) {
                    let key = module_sample_key(vg.inst_id, zid, mid);
                    base.bank.retain(|(k, _)| *k != key);
                    base.bank.push((key, Arc::clone(buf)));
                }
            }
        }
    }

    let mut issues: Vec<SampleIssue> = Vec::new();
    for inst in &score.instruments {
        let zone_count = inst.rack.zones.len();
        for (zid, zone, mid, smp) in inst.rack.sampler_modules() {
            let key = module_sample_key(inst.id, zid, mid);
            if base.bank.iter().any(|(k, _)| *k == key) {
                continue;
            }
            if let Some(path) = smp.path.as_deref() {
                if let Some(mem_sample) = by_path.get(path) {
                    base.bank.push((key, Arc::clone(mem_sample)));
                    continue;
                }
                match lib.load_with(
                    path,
                    |p| app.host_io().is_file(p),
                    |p| app.host_io().canonicalize(p),
                    |p, lbl| app.host_io().load_sample_file(p, lbl),
                ) {
                    Ok(loaded) => {
                        base.bank.push((key, loaded));
                        continue;
                    }
                    Err(err) => {
                        issues.push(SampleIssue {
                            instrument_id: inst.id,
                            instrument_name: if zone_count <= 1 {
                                inst.name.clone()
                            } else {
                                format!("{} [{}]", inst.name, zone.name)
                            },
                            path: Some(path.to_string()),
                            message: format!("{err:#}"),
                        });
                    }
                }
            } else {
                issues.push(SampleIssue {
                    instrument_id: inst.id,
                    instrument_name: if zone_count <= 1 {
                        inst.name.clone()
                    } else {
                        format!("{} [{}]", inst.name, zone.name)
                    },
                    path: None,
                    message: "No sample assigned; load a sample before rendering".into(),
                });
            }
        }
    }

    for (&nid, buf) in app.sample_buffers() {
        let standalone_key = module_sample_key(nid.get() & 0x3FFF_FFFF, 1, 1);
        base.bank.retain(|(k, _)| *k != standalone_key);
        base.bank.push((standalone_key, Arc::clone(buf)));
    }

    sort_sample_bank(&mut base.bank);
    SampleLoadReport {
        bank: base.bank,
        issues,
    }
}

/// Inspect sample readiness across the current `App` project without starting audio.
pub fn inspect_app_samples(app: &App) -> Result<(ExecutionPlan, SampleLoadReport)> {
    inspect_app_samples_with_grooves(app, None)
}

/// Inspect sample readiness using an optional explicit [`FilterGrooveCatalog`].
pub fn inspect_app_samples_with_grooves(
    app: &App,
    grooves: Option<&FilterGrooveCatalog>,
) -> Result<(ExecutionPlan, SampleLoadReport)> {
    let ctx = CompileContext {
        filter_grooves: grooves,
    };
    let plan =
        compile_execution_plan_with_context(app.project(), Some(app.live_values()), 48_000, &ctx)?;
    let report = build_sample_bank_for_plan(app, &plan);
    Ok((plan, report))
}

pub fn start_audio(app: &App, silent: bool) -> Result<(AudioRuntime, Option<String>)> {
    start_audio_with_config(app, silent, AudioStreamRequest::default())
}

/// Start the live audio engine using explicit [`AudioStreamRequest`] preferences,
/// falling back cleanly to the silent clock with an actionable warning if hardware
/// audio cannot be opened.
pub fn start_audio_with_config(
    app: &App,
    silent: bool,
    request: AudioStreamRequest,
) -> Result<(AudioRuntime, Option<String>)> {
    start_audio_with_config_and_grooves(app, silent, request, None)
}

/// Start the live audio engine with explicit [`AudioStreamRequest`] and optional
/// [`FilterGrooveCatalog`] threaded through [`CompileContext`].
pub fn start_audio_with_config_and_grooves(
    app: &App,
    silent: bool,
    request: AudioStreamRequest,
    grooves: Option<&FilterGrooveCatalog>,
) -> Result<(AudioRuntime, Option<String>)> {
    let ctx = CompileContext {
        filter_grooves: grooves,
    };
    let target_sr = request.sample_rate.unwrap_or(48_000);
    let plan = compile_execution_plan_with_context(
        app.project(),
        Some(app.live_values()),
        target_sr,
        &ctx,
    )?;
    let bank = build_sample_bank_for_plan(app, &plan).bank;

    match AudioRuntime::start_with_config(plan.score.clone(), bank.clone(), silent, request.clone())
    {
        Ok(mut engine) => {
            if engine.sample_rate() != target_sr {
                if let Ok(recompiled) = compile_execution_plan_with_context(
                    app.project(),
                    Some(app.live_values()),
                    engine.sample_rate(),
                    &ctx,
                ) {
                    let _ = engine.replace_project(recompiled.score);
                }
            }
            if !silent && app.config().audio_input_device.is_some() {
                let _ = engine.configure_input(app.config().audio_input_request());
            }
            let warning = (!silent).then(|| engine.last_error()).flatten();
            Ok((engine, warning))
        }
        Err(error) if !silent => {
            let engine = AudioRuntime::start_with_config(plan.score, bank, true, request)?;
            Ok((
                engine,
                Some(format!(
                    "Audio unavailable ({error}); silent synth active. WAV export still works."
                )),
            ))
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::{Action, CoreHostIo};
    use cadence_core::bundle::export_bundle;
    use cadence_core::config::UserConfig;
    use cadence_core::graph::{InPort, NoteSpan, NotesSpec, OutPort, PitchSpec, WirePayload};
    use cadence_core::rack::SamplerModule;
    use cadence_core::sampler::{write_wav_with_metadata, SampleLibrary, SampleMetadata};

    #[test]
    fn default_demo_bundle_and_recovery_roundtrip_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = UserConfig::default();
        let demo = default_demo_project(&cfg);
        demo.validate().unwrap();

        let bundle_dir = dir.path().join("demo.cadpkg");
        let lib = SampleLibrary::from_roots_only(&[], None);
        export_bundle(&demo, dir.path(), &lib, &bundle_dir).unwrap();
        let (reloaded, proj_json) = load_graph_project_or_bundle(&bundle_dir).unwrap();
        assert_eq!(reloaded.meta.title, "Canonical Open-Graph Studio");
        assert!(proj_json.ends_with("project.json"));

        let session = SessionDir::at(dir.path().join("session"));
        let mut sync = RecoverySync::new(Some(session.clone()));
        let mut app = App::from_project(demo, Arc::new(CoreHostIo));
        app.apply(Action::SetTempo { bpm: 138.0 }).unwrap();
        sync.sync(&app);
        let recovered = load_session_recovery_project(&session).unwrap().unwrap();
        assert_eq!(recovered.meta.bpm, 138.0);
    }

    #[test]
    fn take_wav_export_retains_samples_from_earlier_segments_after_sampler_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let samples_dir = dir.path().join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        let wav_path = samples_dir.join("hit.wav");
        let left: Vec<f32> = (0..1024).map(|i| ((i as f32) * 0.15).sin() * 0.8).collect();
        write_wav_with_metadata(&wav_path, &left, None, 8_000, &SampleMetadata::default()).unwrap();

        let mut proj = Project::new("Take Sample Retention");
        let sec = proj.start_section;
        let master = proj.graph.master_bus_id().unwrap();
        let smp = proj
            .graph
            .insert_node(
                "HitSampler",
                NodeBody::Sampler(SamplerModule {
                    path: Some("./samples/hit.wav".into()),
                    one_shot: true,
                    ..SamplerModule::default()
                }),
            )
            .unwrap();
        proj.graph
            .connect_wire(
                (smp, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        let events: Vec<NoteSpan> = (0..16)
            .step_by(4)
            .map(|st| NoteSpan::at_step(st, PitchSpec::Midi(60)))
            .collect();
        let notes = proj
            .graph
            .insert_node(
                "Beat",
                NodeBody::Notes(NotesSpec {
                    length_bars: 1,
                    events,
                    ..NotesSpec::default()
                }),
            )
            .unwrap();
        proj.graph
            .connect_wire(
                (sec, OutPort::Activate),
                (notes, InPort::ScoreActivate),
                WirePayload::Activate,
            )
            .unwrap();
        proj.graph
            .connect_wire(
                (notes, OutPort::Out),
                (smp, InPort::PitchCv),
                WirePayload::signal_default(),
            )
            .unwrap();

        let proj_path = dir.path().join("song.json");
        cadence_core::graph::save_project(&proj_path, &proj).unwrap();
        let mut app = App::from_project(proj, Arc::new(CoreHostIo));
        app.set_project_path(Some(proj_path));
        app.apply(Action::LoadSample {
            node: smp,
            path: "./samples/hit.wav".into(),
        })
        .unwrap();

        let take_path = dir.path().join("live.take.jsonl");
        let mut rec = HostTakeRecorder::new(None);
        rec.start_explicit_path(take_path, &app).unwrap();
        rec.observe(&mut app, 16);

        app.apply(Action::DeleteNode { node: smp }).unwrap();
        rec.observe(&mut app, 16);
        let take = rec.seal_all(32).unwrap().unwrap();

        let out_wav = dir.path().join("take-out.wav");
        let report = render_take_wav(&take, 1, &app, &out_wav, 8_000).unwrap();
        assert!(out_wav.is_file());
        assert!(
            report.output.peak[0].max(report.output.peak[1]) > 0.05,
            "exported take must render audible audio from segment 0 before Sampler deletion"
        );
    }
}
