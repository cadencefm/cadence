//! Authoritative `AppOutcome` / `HostCommand` runtime bridge connecting
//! `cadence_app::App` to `cadence_engine::audio::AudioRuntime`.

mod telemetry;

pub use telemetry::{
    project_snapshot_telemetry, project_telemetry_from_snapshot, TelemetrySnapshot,
};

use super::recording::{HostRecorder, HostTakeRecorder};
use super::{build_sample_bank_for_score_with_lib, execute_export_wav_with_context};
use anyhow::Result;
use cadence_app::view::AudioTelemetry;
use cadence_app::{App, AppOutcome, AuditionCommand, HostCommand};
use cadence_core::eval::{
    compile_audition_plan_in, compile_execution_plan_with_context, patch_execution_plan_param,
    AuditionPlan, CompileContext, ExecutionPlan, PlanPatchOutcome,
};
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::graph::{NodeId, ParamTarget, Project};
use cadence_core::music::EndRule;
use cadence_core::rack::RackPatch;
use cadence_core::runtime::{AudioStreamRequest, SampleBank, TransportIntent};
use cadence_core::sampler::SampleLibrary;
use cadence_core::store::SessionDir;
use cadence_engine::audio::AudioRuntime;
use serde::Serialize;
use std::collections::BTreeMap;

/// Post-export WAV / Stems telemetry summary surfaced in JSONL / `--ctl` responses.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ExportWavSummary {
    pub target: String,
    pub files_written: usize,
    pub duration_sec: f64,
    pub peak_left_db: f64,
    pub peak_right_db: f64,
    pub rms_db: f64,
    pub clips: u64,
    pub sample_rate: u32,
}

/// Host-mode hooks plugged into [`EngineRuntimeState::apply_outcome`].
pub trait OutcomeHooks {
    fn on_midi_feedback(&mut self, _app: &App) {}
    fn on_state_synced(&mut self, _app: &App) {}
}

/// Default headless host hooks (no hardware MIDI feedback or crash-recovery files).
#[derive(Default)]
pub struct HeadlessOutcomeHooks;

impl OutcomeHooks for HeadlessOutcomeHooks {}

/// Stateful host runtime bridge tracking compiled [`ExecutionPlan`], persistent
/// `SampleLibrary` / `SampleBank` cache, explicit `FilterGrooveCatalog`, live node
/// audition (`AuditionPlan` + `audition_generation`), quantized section cues/vamp,
/// `.take.jsonl` recording, and audio capture.
#[derive(Default)]
pub struct EngineRuntimeState {
    plan: Option<ExecutionPlan>,
    published_revision: Option<u64>,
    published_live: BTreeMap<ParamTarget, f32>,
    published_audition: Option<(NodeId, u64, BTreeMap<ParamTarget, f32>)>,
    active_audition_plan: Option<AuditionPlan>,
    expected_audition_generation: u64,
    sample_library: Option<SampleLibrary>,
    cached_sample_bank: Option<SampleBank>,
    filter_grooves: FilterGrooveCatalog,
    last_observed_step: Option<u64>,
    pub last_export: Option<ExportWavSummary>,
    pub recorder: HostRecorder,
    pub take_recorder: HostTakeRecorder,
}

impl EngineRuntimeState {
    pub fn with_session(session_dir: Option<SessionDir>) -> Self {
        Self::with_session_and_grooves(session_dir, FilterGrooveCatalog::empty())
    }

    pub fn with_session_and_grooves(
        session_dir: Option<SessionDir>,
        filter_grooves: FilterGrooveCatalog,
    ) -> Self {
        let rec_dir = session_dir.as_ref().map(|d| d.root().to_path_buf());
        Self {
            filter_grooves,
            recorder: HostRecorder::with_session_dir(rec_dir),
            take_recorder: HostTakeRecorder::new(session_dir),
            ..Self::default()
        }
    }

    pub fn set_filter_grooves(&mut self, grooves: FilterGrooveCatalog) {
        self.filter_grooves = grooves;
    }

    #[inline]
    fn compile_ctx(&self) -> CompileContext<'_> {
        if self.filter_grooves.is_empty() {
            CompileContext::default()
        } else {
            CompileContext::with_filter_grooves(&self.filter_grooves)
        }
    }

    #[inline]
    pub fn cached_plan(&self) -> Option<&ExecutionPlan> {
        self.plan.as_ref()
    }

    #[inline]
    pub fn active_audition_plan(&self) -> Option<&AuditionPlan> {
        self.active_audition_plan.as_ref()
    }

    /// Rebuild `SampleLibrary` + `SampleBank` only when `force_rebuild` is true or
    /// no cached bank exists yet; otherwise reuse the cached `SampleBank` with zero disk I/O.
    fn resolve_sample_bank(
        &mut self,
        app: &App,
        plan: &ExecutionPlan,
        force_rebuild: bool,
    ) -> SampleBank {
        if !force_rebuild {
            if let Some(bank) = &self.cached_sample_bank {
                return bank.clone();
            }
        }
        if force_rebuild || self.sample_library.is_none() {
            self.sample_library = Some(app.host_io().discover_samples(
                &[],
                app.project_path(),
                app.config(),
            ));
        }
        let lib = self
            .sample_library
            .as_mut()
            .expect("sample_library initialized above");
        let bank = build_sample_bank_for_score_with_lib(app, &plan.score, Some(plan), lib).bank;
        self.cached_sample_bank = Some(bank.clone());
        bank
    }

    fn resolve_audition_sample_bank(
        &mut self,
        app: &App,
        aud_score: &cadence_core::score::ScoreWindow,
    ) -> SampleBank {
        if self.sample_library.is_none() {
            self.sample_library = Some(app.host_io().discover_samples(
                &[],
                app.project_path(),
                app.config(),
            ));
        }
        let lib = self
            .sample_library
            .as_mut()
            .expect("sample_library initialized above");
        build_sample_bank_for_score_with_lib(app, aud_score, self.plan.as_ref(), lib).bank
    }

    /// Reconfigure the live `AudioRuntime` device/stream while preserving the compiled `ExecutionPlan`.
    pub fn reconfigure_stream(
        &mut self,
        app: &App,
        engine: &mut AudioRuntime,
        req: AudioStreamRequest,
    ) -> Result<()> {
        let sr = engine.sample_rate().max(8_000);
        let plan = self.ensure_plan(app, sr)?.clone();
        let bank = self.resolve_sample_bank(app, &plan, false);
        engine.reconfigure_device(plan.score, bank, req)?;
        let new_sr = engine.sample_rate().max(8_000);
        if new_sr != sr {
            let ctx = self.compile_ctx();
            if let Ok(recompiled) = compile_execution_plan_with_context(
                app.project(),
                Some(app.live_values()),
                new_sr,
                &ctx,
            ) {
                let _ = engine.replace_project(recompiled.score.clone());
                self.plan = Some(recompiled);
            }
        }
        Ok(())
    }

    pub fn ensure_plan(&mut self, app: &App, sample_rate: u32) -> Result<&ExecutionPlan> {
        let needs_compile = self.plan.is_none()
            || self.published_revision != Some(app.revision())
            || self.published_live != *app.live_values();
        if needs_compile {
            let ctx = self.compile_ctx();
            let compiled = compile_execution_plan_with_context(
                app.project(),
                Some(app.live_values()),
                sample_rate,
                &ctx,
            )?;
            self.plan = Some(compiled);
        }
        Ok(self.plan.as_ref().expect("plan compiled above"))
    }

    /// Synchronize an [`AppOutcome`] and all emitted [`HostCommand`]s against `audio`
    /// using the 3-tier `UpdatePolicy` fast path (Tier 0 lock-free RT push, Tier 1
    /// in-place score patch, Tier 2 full compile with cached `SampleBank`).
    pub fn apply_outcome(
        &mut self,
        app: &mut App,
        mut audio: Option<&mut AudioRuntime>,
        outcome: &AppOutcome,
        hooks: &mut dyn OutcomeHooks,
    ) -> Result<()> {
        let mut first_error: Option<anyhow::Error> = None;
        let mut record_err = |err: anyhow::Error| {
            if first_error.is_none() {
                first_error = Some(err);
            }
        };

        let starts_main_play = outcome.commands.iter().any(|cmd| {
            matches!(
                cmd,
                HostCommand::Transport(TransportIntent::Play { playing: true })
            )
        });
        if starts_main_play && app.audition().is_active() {
            app.clear_audition_from_host();
        }

        // Unified last-write-wins audition command extraction.
        let latest_audition_cmd: Option<&AuditionCommand> =
            outcome.commands.iter().rev().find_map(|cmd| match cmd {
                HostCommand::Audition(aud) => Some(aud),
                _ => None,
            });
        let explicit_node_audition = matches!(latest_audition_cmd, Some(AuditionCommand::Node(_)));
        let has_explicit_transport = outcome
            .commands
            .iter()
            .any(|cmd| matches!(cmd, HostCommand::Transport(_)));

        let sr = audio.as_deref().map_or(48_000, AudioRuntime::sample_rate);
        let plan_changed = self.plan.is_none()
            || self.published_revision != Some(app.revision())
            || self.published_live != *app.live_values();

        // ---------------------------------------------------------------------
        // 3-Tier `UpdatePolicy` Execution:
        //   Tier 0 (Continuous): lock-free `set_live_param` + in-place `ScoreWindow` patch
        //   Tier 1 (OnTrigger):  in-place `patch_execution_plan_param` (no DFS / no SampleBank)
        //   Tier 2 (Structural): full compile + SampleBank rebuild only when `samples_changed`
        // ---------------------------------------------------------------------
        let mut tier0_patches: Option<Vec<cadence_core::runtime::LiveParamPatch>> = None;
        let mut tier1_patched = false;
        let mut did_full_compile = false;

        if plan_changed {
            let can_fast_patch = !outcome.samples_changed
                && self.plan.is_some()
                && self.published_live == *app.live_values()
                && self.published_audition.is_none();

            if can_fast_patch {
                if let Some((target, _, _)) = outcome.mutated_param {
                    if let Some(plan) = self.plan.as_mut() {
                        match patch_execution_plan_param(
                            plan,
                            app.project(),
                            Some(app.live_values()),
                            target,
                        ) {
                            PlanPatchOutcome::Tier0Live(patches) => {
                                tier0_patches = Some(patches);
                            }
                            PlanPatchOutcome::Tier1ScorePatched => {
                                tier1_patched = true;
                            }
                            PlanPatchOutcome::NeedsFullCompile => {}
                        }
                    }
                }
            }

            if tier0_patches.is_none() && !tier1_patched {
                let ctx = self.compile_ctx();
                match compile_execution_plan_with_context(
                    app.project(),
                    Some(app.live_values()),
                    sr,
                    &ctx,
                ) {
                    Ok(compiled) => {
                        self.plan = Some(compiled);
                        did_full_compile = true;
                    }
                    Err(err) => record_err(err),
                }
            }
        }

        if outcome.samples_changed {
            // Invalidate cached library/bank so the next rebuild picks up newly loaded/processed samples.
            self.cached_sample_bank = None;
        }

        if let Some(engine) = audio.as_deref_mut() {
            let mut stream_reconfigured = false;

            for cmd in &outcome.commands {
                match cmd {
                    HostCommand::ReconfigureAudioStream(req) => {
                        if let Some(plan) = self.plan.clone() {
                            let bank = self.resolve_sample_bank(app, &plan, false);
                            match engine.reconfigure_device(plan.score.clone(), bank, req.clone()) {
                                Ok(()) => {
                                    stream_reconfigured = true;
                                    app.set_status(format!(
                                        "Audio active · {}",
                                        engine.description()
                                    ));
                                    let new_sr = engine.sample_rate();
                                    if new_sr != sr {
                                        let ctx = self.compile_ctx();
                                        if let Ok(recompiled) = compile_execution_plan_with_context(
                                            app.project(),
                                            Some(app.live_values()),
                                            new_sr,
                                            &ctx,
                                        ) {
                                            self.plan = Some(recompiled);
                                        }
                                    }
                                }
                                Err(err) => {
                                    app.set_status(format!("Audio switch failed: {err:#}"));
                                    record_err(err);
                                }
                            }
                        }
                    }
                    HostCommand::ReconfigureAudioInput { request, .. } => {
                        if let Err(err) = engine.configure_input(request.clone()) {
                            app.set_status(format!("Audio input error: {err:#}"));
                            record_err(err);
                        }
                    }
                    _ => {}
                }
            }

            // Handle unified last-write-wins `AuditionCommand` transitions.
            if let Some(aud_cmd) = latest_audition_cmd {
                match aud_cmd {
                    AuditionCommand::Stop => {
                        engine.stop_audition();
                        self.expected_audition_generation = engine.audition_generation();
                        if self.published_audition.take().is_some() {
                            self.active_audition_plan = None;
                            if let Some(plan) = self.plan.clone() {
                                let bank = outcome
                                    .samples_changed
                                    .then(|| self.resolve_sample_bank(app, &plan, true));
                                match engine.replace_audition_project(plan.score, bank, false) {
                                    Ok(gen) => self.expected_audition_generation = gen,
                                    Err(err) => record_err(err),
                                }
                            }
                            if !has_explicit_transport {
                                let _ = engine.transport(TransportIntent::Seek {
                                    step: app.transport().step,
                                });
                                let _ = engine.transport(TransportIntent::Play {
                                    playing: app.transport().playing,
                                });
                            }
                        }
                    }
                    AuditionCommand::Sample(preview) => {
                        if self.published_audition.take().is_some() {
                            self.active_audition_plan = None;
                            if let Some(plan) = self.plan.as_ref() {
                                if let Ok(gen) =
                                    engine.replace_audition_project(plan.score.clone(), None, false)
                                {
                                    self.expected_audition_generation = gen;
                                }
                            }
                        }
                        engine.preview_sample_spec(preview.clone());
                        self.expected_audition_generation = engine.audition_generation();
                    }
                    AuditionCommand::TestTone => {
                        if self.published_audition.take().is_some() {
                            self.active_audition_plan = None;
                            if let Some(plan) = self.plan.as_ref() {
                                if let Ok(gen) =
                                    engine.replace_audition_project(plan.score.clone(), None, false)
                                {
                                    self.expected_audition_generation = gen;
                                }
                            }
                        }
                        let _ = engine.preview_rack(RackPatch::default_synth(), 69, 0.72);
                        self.expected_audition_generation = engine.audition_generation();
                    }
                    AuditionCommand::Node(_) => {}
                }
            }

            if let Some(nid) = app.transport().audition_node {
                let aud_key = (nid, app.revision(), app.live_values().clone());
                let prev_aud_nid = self.published_audition.as_ref().map(|(id, _, _)| *id);
                if explicit_node_audition
                    || stream_reconfigured
                    || self.published_audition.as_ref() != Some(&aud_key)
                {
                    let aud_src = project_with_live_values(app.project(), app.live_values());
                    let ctx = self.compile_ctx();
                    match compile_audition_plan_in(&aud_src, nid, &ctx) {
                        Ok(aud_plan) => {
                            let aud_bank = self.resolve_audition_sample_bank(app, &aud_plan.score);
                            match engine.replace_audition_project(
                                aud_plan.score.clone(),
                                Some(aud_bank),
                                true,
                            ) {
                                Err(err) => record_err(err),
                                Ok(aud_gen) => {
                                    self.expected_audition_generation = aud_gen;
                                    let should_retrigger = explicit_node_audition
                                        || prev_aud_nid != Some(nid)
                                        || (aud_plan.score.end_rule == EndRule::Stop
                                            && !engine.snapshot().playing);
                                    if should_retrigger {
                                        let _ = engine.transport(TransportIntent::Seek { step: 0 });
                                        let _ = engine
                                            .transport(TransportIntent::Play { playing: true });
                                    }
                                    self.published_audition = Some(aud_key);
                                    self.active_audition_plan = Some(aud_plan);
                                }
                            }
                        }
                        Err(err) => {
                            app.set_status(format!("Audition failed: {err:#}"));
                            record_err(err);
                        }
                    }
                }
            } else if self.published_audition.take().is_some() {
                self.active_audition_plan = None;
                if let Some(plan) = self.plan.clone() {
                    let bank = self.resolve_sample_bank(app, &plan, outcome.samples_changed);
                    match engine.replace_audition_project(plan.score, Some(bank), false) {
                        Ok(gen) => self.expected_audition_generation = gen,
                        Err(err) => record_err(err),
                    }
                }
                if !has_explicit_transport {
                    let _ = engine.transport(TransportIntent::Seek {
                        step: app.transport().step,
                    });
                    let _ = engine.transport(TransportIntent::Play {
                        playing: app.transport().playing,
                    });
                }
            } else if !stream_reconfigured && plan_changed {
                if let Some(patches) = tier0_patches {
                    // Tier 0 (`Continuous`): lock-free RT parameter push, zero score publish.
                    let all_pushed = patches.iter().all(|&p| engine.set_live_param(p));
                    if !all_pushed {
                        if let Some(plan) = self.plan.as_ref() {
                            if let Err(err) =
                                engine.replace_project_with_assets(plan.score.clone(), None, false)
                            {
                                record_err(err);
                            }
                        }
                    }
                } else if tier1_patched {
                    // Tier 1 (`OnTrigger`): in-place score publish with zero `SampleBank` rebuild.
                    if let Some(plan) = self.plan.as_ref() {
                        if let Err(err) =
                            engine.replace_project_with_assets(plan.score.clone(), None, false)
                        {
                            record_err(err);
                        }
                    }
                } else if did_full_compile {
                    // Tier 2 (`Structural`): rebuild `SampleBank` strictly when `samples_changed`.
                    if let Some(plan) = self.plan.clone() {
                        let bank = (outcome.samples_changed || self.cached_sample_bank.is_none())
                            .then(|| self.resolve_sample_bank(app, &plan, outcome.samples_changed));
                        if let Err(err) =
                            engine.replace_project_with_assets(plan.score, bank, false)
                        {
                            record_err(err);
                        }
                    }
                }
            }

            if let Some(plan) = self.plan.as_ref() {
                engine.set_rack_activity_watch(resolve_rack_watch_target(plan, app));
            }

            for cmd in &outcome.commands {
                if let HostCommand::SetCaptureArmed(true) = cmd {
                    if let Err(err) = self.recorder.set_armed(true, app, engine) {
                        app.set_record_armed_from_host(false);
                        app.set_status(format!("Recording arm failed: {err:#}"));
                        record_err(err);
                    }
                }
            }

            for cmd in &outcome.commands {
                match cmd {
                    HostCommand::Transport(intent) => {
                        if matches!(intent, TransportIntent::Reset { .. }) {
                            if !engine.transport(*intent) {
                                engine.panic_silence();
                            }
                        } else if !engine.transport(*intent) {
                            record_err(anyhow::anyhow!(
                                "Transport queue is full or engine unavailable; retry the action"
                            ));
                        }
                    }
                    HostCommand::LiveNoteOn {
                        target,
                        midi_note,
                        velocity,
                    } => {
                        if let Some(inst_id) = self
                            .plan
                            .as_ref()
                            .and_then(|p| resolve_voice_inst_id(p, app.project(), *target))
                        {
                            engine.live_note_on_instrument(
                                inst_id, *midi_note, *velocity, true, None,
                            );
                        }
                    }
                    HostCommand::LiveNoteOff { target, midi_note } => {
                        if let Some(inst_id) = self
                            .plan
                            .as_ref()
                            .and_then(|p| resolve_voice_inst_id(p, app.project(), *target))
                        {
                            engine.live_note_off_instrument(inst_id, *midi_note);
                        }
                    }
                    HostCommand::AllNotesOff => {
                        if let Some(plan) = self.plan.as_ref() {
                            for vg in &plan.voice_groups {
                                for m in 0..=127 {
                                    engine.live_note_off_instrument(vg.inst_id, m);
                                }
                            }
                        }
                        engine.stop_audition();
                    }
                    HostCommand::ClearClips => {
                        engine.clear_clips();
                    }
                    HostCommand::SetCaptureArmed(false) => {
                        if let Err(err) = self.recorder.set_armed(false, app, engine) {
                            record_err(err);
                        }
                    }
                    HostCommand::Quit => {
                        engine.stop_audition();
                        engine.panic_silence();
                        self.recorder.cancel(engine);
                    }
                    HostCommand::Audition(_)
                    | HostCommand::ExportWav { .. }
                    | HostCommand::ReconfigureAudioStream(_)
                    | HostCommand::ReconfigureAudioInput { .. }
                    | HostCommand::SetCaptureArmed(true)
                    | HostCommand::PromptOpenProject
                    | HostCommand::PromptSaveProject
                    | HostCommand::PromptSaveProjectAs
                    | HostCommand::PromptExportWav { .. }
                    | HostCommand::PromptImportExternal
                    | HostCommand::PromptPickFolder => {}
                }
            }
        }

        self.published_revision = Some(app.revision());
        if self.published_live != *app.live_values() {
            self.published_live = app.live_values().clone();
        }

        for cmd in &outcome.commands {
            if let HostCommand::ExportWav { path, bars, stems } = cmd {
                let export_sr = audio
                    .as_deref()
                    .map(AudioRuntime::sample_rate)
                    .or(app.config().audio_sample_rate)
                    .unwrap_or(48_000);
                let compile_ctx = self.compile_ctx();
                match execute_export_wav_with_context(
                    app,
                    path,
                    *bars,
                    *stems,
                    export_sr,
                    &compile_ctx,
                ) {
                    Ok(summary) => {
                        app.set_status(format!(
                            "Exported {} file(s) ({:.1}s @ {} Hz) -> {}",
                            summary.files_written,
                            summary.duration_sec,
                            summary.sample_rate,
                            summary.target
                        ));
                        self.last_export = Some(summary);
                    }
                    Err(err) => {
                        app.set_status(format!("Export failed: {err:#}"));
                        record_err(err);
                    }
                }
            }
        }

        let cur_step = if self.take_recorder.is_recording() {
            audio
                .as_deref()
                .map_or(app.transport().step, |e| e.snapshot().absolute_step)
        } else {
            app.transport().step
        };
        self.take_recorder
            .observe_with_outcome(app, cur_step, Some(outcome));
        hooks.on_midi_feedback(app);
        hooks.on_state_synced(app);

        if let Some(err) = first_error {
            Err(err)
        } else {
            Ok(())
        }
    }

    /// Observe live `AudioRuntime` transport progress, quantized section cues, `Vamp` loops,
    /// `Follow` tracking, and completed off-RT audio input recordings.
    pub fn observe_live_engine(
        &mut self,
        app: &mut App,
        engine: &mut AudioRuntime,
        hooks: &mut dyn OutcomeHooks,
    ) -> Result<bool> {
        let snap = engine.snapshot();
        let mut mutated = false;

        if self.published_audition.is_none() {
            let prev_step = self.last_observed_step.unwrap_or(snap.absolute_step);
            self.last_observed_step = Some(snap.absolute_step);

            if snap.playing && !snap.pending {
                app.sync_transport_clock(snap.absolute_step, snap.step_fraction);

                let sr = engine.sample_rate();
                if let Ok(plan) = self.ensure_plan(app, sr) {
                    let total_steps = plan.timeline.total_steps.max(1);
                    let wrapped_cur = snap.absolute_step % total_steps;
                    let wrapped_prev = prev_step % total_steps;
                    let cur_bar = plan.timeline.bar_map.bar_at_step(wrapped_cur).bar;
                    let prev_bar = plan.timeline.bar_map.bar_at_step(wrapped_prev).bar;
                    let crossed_bar = snap.absolute_step != prev_step && cur_bar != prev_bar;

                    if crossed_bar {
                        if let Some((cued_sid, cued_pass)) = app.transport().cued_section {
                            let matched = plan.timeline.spans.iter().find(|sp| {
                                sp.section_id == cued_sid
                                    && cued_pass.is_none_or(|p| u16::from(p) == sp.pass_index)
                            });
                            if let Some(sp) = matched {
                                let target_step = sp.start_step;
                                app.set_cued_section_from_host(None);
                                app.set_active_section(cued_sid);
                                app.sync_transport_clock(
                                    target_step,
                                    app.transport().step_fraction,
                                );
                                let _ =
                                    engine.transport(TransportIntent::Seek { step: target_step });
                                mutated = true;
                            }
                        }
                    }

                    if !mutated && app.transport().vamp && snap.absolute_step != prev_step {
                        let active_sec = app.nav().active_section;
                        if let Some(sp) = plan.timeline.span_at_step(wrapped_prev).or_else(|| {
                            plan.timeline
                                .spans
                                .iter()
                                .find(|s| s.section_id == active_sec)
                        }) {
                            let left_span =
                                wrapped_cur < sp.start_step || wrapped_cur >= sp.end_step;
                            if left_span {
                                let target_step = sp.start_step;
                                app.sync_transport_clock(
                                    target_step,
                                    app.transport().step_fraction,
                                );
                                let _ =
                                    engine.transport(TransportIntent::Seek { step: target_step });
                                mutated = true;
                            }
                        }
                    }

                    if !mutated && app.transport().follow {
                        if let Some(sp) = plan.timeline.span_at_step(wrapped_cur) {
                            if app.nav().active_section != sp.section_id {
                                app.set_active_section(sp.section_id);
                                mutated = true;
                            }
                        }
                    }
                }
            } else if app.transport().playing && !snap.pending {
                app.set_playing_from_host(false);
                app.sync_transport_clock(snap.absolute_step, 0.0);
                mutated = true;
            }
            if app.audition().is_active()
                && app.transport().audition_node.is_none()
                && snap.audition_generation >= self.expected_audition_generation
                && !snap.pending
                && !snap.has_visual_activity()
            {
                // Sample or TestTone preview decayed to silence after its generation was committed.
                app.clear_audition_from_host();
                mutated = true;
            }
        } else if snap.audition_generation >= self.expected_audition_generation
            && !snap.playing
            && !snap.pending
            && self
                .active_audition_plan
                .as_ref()
                .is_some_and(|p| p.score.end_rule == EndRule::Stop)
            && !snap.has_visual_activity()
        {
            // One-shot node audition finished cleanly on the audio thread (verified via
            // monotonic `audition_generation`, preventing frame-0 premature clearing).
            self.published_audition = None;
            self.active_audition_plan = None;
            app.clear_audition_from_host();
            if let Some(plan) = self.plan.as_ref() {
                if let Ok(aud_gen) =
                    engine.replace_audition_project(plan.score.clone(), None, false)
                {
                    self.expected_audition_generation = aud_gen;
                }
            }
            mutated = true;
        }

        if self.recorder.is_active() {
            if let Some(rec_outcome) = self.recorder.poll(app, engine)? {
                self.apply_outcome(app, Some(engine), &rec_outcome, hooks)?;
                mutated = true;
            }
        }

        self.take_recorder.observe(app, app.transport().step);
        Ok(mutated)
    }

    /// Project a lock-free `AudioSnapshot` + compiled `ExecutionPlan` into `AudioTelemetry`
    /// for `App::workspace_view` and `--ctl meters`.
    pub fn build_telemetry(&mut self, app: &App, engine: &AudioRuntime) -> AudioTelemetry {
        let snap = engine.snapshot();
        let sr = snap.sample_rate.max(8_000);
        let _ = self.ensure_plan(app, sr);
        project_snapshot_telemetry(
            app,
            &snap,
            self.plan.as_ref(),
            self.active_audition_plan.as_ref(),
        )
    }
}

fn project_with_live_values(
    project: &Project,
    live_values: &BTreeMap<ParamTarget, f32>,
) -> Project {
    if live_values.is_empty() {
        return project.clone();
    }
    let mut copy = project.clone();
    for (&target, &norm) in live_values {
        match target {
            ParamTarget::Node { node, param } => {
                if let Some(n) = copy.graph.node_mut(node) {
                    let _ = n.body.write_param_norm(param, norm);
                }
            }
            ParamTarget::Wire { wire, param } => {
                if let Some(w) = copy.graph.wire_mut(wire) {
                    let _ = w.write_param_norm(param, norm);
                }
            }
        }
    }
    copy
}

fn resolve_voice_inst_id(
    plan: &ExecutionPlan,
    project: &Project,
    target_node: NodeId,
) -> Option<u64> {
    if let Some(vg) = plan
        .voice_groups
        .iter()
        .find(|vg| vg.node_to_module.contains_key(&target_node))
    {
        return Some(vg.inst_id);
    }
    let gid = project.graph.node(target_node)?.group?;
    plan.voice_groups
        .iter()
        .find(|vg| vg.group_id == Some(gid))
        .map(|vg| vg.inst_id)
}

fn resolve_rack_watch_target(plan: &ExecutionPlan, app: &App) -> Option<(u64, u16)> {
    let probe = app.nav().focus.as_node().unwrap_or(app.nav().center_id);
    for vg in &plan.voice_groups {
        if let Some(&(zid, _)) = vg.node_to_module.get(&probe) {
            return Some((vg.inst_id, zid));
        }
    }
    if let Some(gid) = app
        .nav()
        .focus
        .as_group()
        .or_else(|| app.project().graph.node(probe).and_then(|n| n.group))
    {
        if let Some(vg) = plan.voice_groups.iter().find(|vg| vg.group_id == Some(gid)) {
            return Some((vg.inst_id, 1));
        }
        if let Some(grp) = app.project().graph.group(gid) {
            for &member in &grp.members {
                for vg in &plan.voice_groups {
                    if let Some(&(zid, _)) = vg.node_to_module.get(&member) {
                        return Some((vg.inst_id, zid));
                    }
                }
            }
        }
    }
    None
}

/// Apply an [`AppOutcome`] using custom [`OutcomeHooks`].
pub fn apply_outcome_with_hooks(
    app: &mut App,
    audio: Option<&mut AudioRuntime>,
    outcome: &AppOutcome,
    hooks: &mut dyn OutcomeHooks,
) -> Result<()> {
    let mut state = EngineRuntimeState::default();
    state.apply_outcome(app, audio, outcome, hooks)
}

/// Headless convenience wrapper around [`apply_outcome_with_hooks`].
pub fn apply_outcome(
    app: &mut App,
    audio: Option<&mut AudioRuntime>,
    outcome: &AppOutcome,
) -> Result<()> {
    apply_outcome_with_hooks(app, audio, outcome, &mut HeadlessOutcomeHooks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{default_demo_project, start_audio};
    use cadence_app::{Action, MemoryHostIo, ParamValueInput};
    use cadence_core::config::UserConfig;
    use cadence_core::graph::ParamId;
    use std::sync::Arc;

    #[test]
    fn live_audition_routes_compiled_audition_plan_and_restores_main_score_on_stop() {
        let mut app = App::from_project(
            default_demo_project(&UserConfig::default()),
            Arc::new(MemoryHostIo::default()),
        );
        let (mut engine, _) = start_audio(&app, true).unwrap();
        let mut state = EngineRuntimeState::default();
        let mut hooks = HeadlessOutcomeHooks;

        let flt_id = app
            .project()
            .graph
            .nodes()
            .values()
            .find(|n| n.name == "Poly Filter")
            .unwrap()
            .id;

        let start_out = app
            .apply(Action::AuditionNode { node: Some(flt_id) })
            .unwrap();
        state
            .apply_outcome(&mut app, Some(&mut engine), &start_out, &mut hooks)
            .unwrap();
        assert!(state.active_audition_plan().is_some());

        let sculpt_out = app
            .apply(Action::SetParam {
                target: ParamTarget::node(flt_id, ParamId(1)),
                value: ParamValueInput::Norm(0.75),
            })
            .unwrap();
        state
            .apply_outcome(&mut app, Some(&mut engine), &sculpt_out, &mut hooks)
            .unwrap();
        assert!(state.active_audition_plan().is_some());

        let stop_out = app.apply(Action::AuditionNode { node: None }).unwrap();
        state
            .apply_outcome(&mut app, Some(&mut engine), &stop_out, &mut hooks)
            .unwrap();
        assert!(state.active_audition_plan().is_none());
        engine.shutdown();
    }

    #[test]
    fn sculpt_100_set_param_nudges_on_60_node_wav_project_under_1ms_zero_rescans() {
        use cadence_app::{
            AssetRootKind, CoreHostIo, GraphBundleReport, HostIo, SampleCatalogEntry,
            SubgraphPresetEntry,
        };
        use cadence_core::dsp::AUDIO_SUB_BLOCK_FRAMES;
        use cadence_core::graph::{
            BusSpec, InPort, MacroSpec, NodeBody, NoteSpan, NotesSpec, OutPort, PitchSpec, Project,
            WirePayload,
        };
        use cadence_core::mixer::DelayPatch;
        use cadence_core::rack::{EnvModule, FilterModule, SamplerModule, VcaModule, VcoModule};
        use cadence_core::runtime::AudioInventory;
        use cadence_core::sampler::{
            encode_wav_with_metadata_bytes, SampleData, SampleLibrary, SampleMetadata,
        };
        use cadence_core::store::DirEntryInfo;
        use std::collections::BTreeMap;
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Instant;

        struct CountingHostIo {
            inner: CoreHostIo,
            discover_calls: Arc<AtomicUsize>,
        }

        impl HostIo for CountingHostIo {
            fn current_dir(&self) -> Result<PathBuf> {
                self.inner.current_dir()
            }
            fn home_dir(&self) -> Option<PathBuf> {
                self.inner.home_dir()
            }
            fn exists(&self, path: &Path) -> bool {
                self.inner.exists(path)
            }
            fn is_dir(&self, path: &Path) -> bool {
                self.inner.is_dir(path)
            }
            fn is_file(&self, path: &Path) -> bool {
                self.inner.is_file(path)
            }
            fn file_len(&self, path: &Path) -> Result<u64> {
                self.inner.file_len(path)
            }
            fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
                self.inner.canonicalize(path)
            }
            fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>> {
                self.inner.read_dir(path)
            }
            fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
                self.inner.read_bounded(path, max_bytes)
            }
            fn write_atomic(&self, path: &Path, max_bytes: u64, payload: &[u8]) -> Result<()> {
                self.inner.write_atomic(path, max_bytes, payload)
            }
            fn create_dir_all(&self, path: &Path) -> Result<()> {
                self.inner.create_dir_all(path)
            }
            fn remove_file(&self, path: &Path) -> Result<()> {
                self.inner.remove_file(path)
            }
            fn config_path(&self) -> PathBuf {
                self.inner.config_path()
            }
            fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf> {
                self.inner.save_user_config(config)
            }
            fn audio_inventory(&self) -> AudioInventory {
                self.inner.audio_inventory()
            }
            fn discover_samples(
                &self,
                extra_dirs: &[PathBuf],
                project_path: Option<&Path>,
                config: &UserConfig,
            ) -> SampleLibrary {
                self.discover_calls.fetch_add(1, Ordering::Relaxed);
                self.inner
                    .discover_samples(extra_dirs, project_path, config)
            }
            fn discover_sample_entries(
                &self,
                extra_dirs: &[PathBuf],
                project_path: Option<&Path>,
                config: &UserConfig,
            ) -> Vec<SampleCatalogEntry> {
                let _ = AssetRootKind::Project;
                self.inner
                    .discover_sample_entries(extra_dirs, project_path, config)
            }
            fn discover_subgraph_presets(
                &self,
                extra_dirs: &[PathBuf],
                project_path: Option<&Path>,
                config: &UserConfig,
            ) -> Vec<SubgraphPresetEntry> {
                self.inner
                    .discover_subgraph_presets(extra_dirs, project_path, config)
            }
            fn load_sample_file(
                &self,
                path: &Path,
                label: Option<String>,
            ) -> Result<Arc<SampleData>> {
                self.inner.load_sample_file(path, label)
            }
            fn load_project_or_bundle(&self, path: &Path) -> Result<(Project, PathBuf)> {
                self.inner.load_project_or_bundle(path)
            }
            fn bundle_project(
                &self,
                project: &Project,
                asset_base: &Path,
                library: &SampleLibrary,
                resolved_samplers: &BTreeMap<cadence_core::graph::NodeId, PathBuf>,
                target_dir: &Path,
            ) -> Result<(Project, GraphBundleReport)> {
                self.inner.bundle_project(
                    project,
                    asset_base,
                    library,
                    resolved_samplers,
                    target_dir,
                )
            }
            fn save_portable_bundle(
                &self,
                project: &Project,
                library: &SampleLibrary,
                target_dir: &Path,
            ) -> Result<GraphBundleReport> {
                self.inner
                    .save_portable_bundle(project, library, target_dir)
            }
            fn import_external(&self, path: &Path) -> Result<Project> {
                self.inner.import_external(path)
            }
        }

        // Write synthetic WAV samples to a tempdir (zero dependency on private `./samples/`).
        let dir = tempfile::tempdir().unwrap();
        let samples_dir = dir.path().join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        let wav_bytes = encode_wav_with_metadata_bytes(
            &vec![0.15_f32; AUDIO_SUB_BLOCK_FRAMES * 8],
            None,
            48_000,
            &SampleMetadata::default(),
        )
        .unwrap();
        let wav_a = samples_dir.join("kick.wav");
        let wav_b = samples_dir.join("snare.wav");
        std::fs::write(&wav_a, &wav_bytes).unwrap();
        std::fs::write(&wav_b, &wav_bytes).unwrap();

        // Build an 80+ node project with sequenced Notes patterns, synth chains, sampler chains
        // with WAV files, buses, FX, and macros.
        let mut proj = Project::new("Bench 80 Nodes");
        let start_sec = proj.start_section;
        let master = proj.graph.master_bus_id().unwrap();
        let mut first_flt = None;
        let mut first_bus = None;
        let mut first_delay = None;
        let mut first_env = None;
        let mut first_sampler = None;

        for idx in 0..12 {
            let notes_spec = NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Midi(48 + (idx as u8 % 12))),
                    NoteSpan::at_step(4, PitchSpec::Midi(55 + (idx as u8 % 12))),
                    NoteSpan::at_step(8, PitchSpec::Midi(60 + (idx as u8 % 12))),
                    NoteSpan::at_step(12, PitchSpec::Midi(63 + (idx as u8 % 12))),
                ],
                ..NotesSpec::default()
            };
            let notes = proj
                .graph
                .insert_node(format!("Pat {idx}"), NodeBody::Notes(notes_spec))
                .unwrap();
            let bus = proj
                .graph
                .insert_node(format!("Bus {idx}"), NodeBody::Bus(BusSpec::group()))
                .unwrap();
            let dly = proj
                .graph
                .insert_node(format!("Dly {idx}"), NodeBody::Delay(DelayPatch::default()))
                .unwrap();
            let flt = proj
                .graph
                .insert_node(
                    format!("Flt {idx}"),
                    NodeBody::Filter(FilterModule::default()),
                )
                .unwrap();
            let env = proj
                .graph
                .insert_node(format!("Env {idx}"), NodeBody::Env(EnvModule::default()))
                .unwrap();
            let vca = proj
                .graph
                .insert_node(format!("Vca {idx}"), NodeBody::Vca(VcaModule::default()))
                .unwrap();
            let src = if idx % 3 == 0 {
                let smp = SamplerModule {
                    path: Some(if idx % 2 == 0 {
                        wav_a.to_string_lossy().into_owned()
                    } else {
                        wav_b.to_string_lossy().into_owned()
                    }),
                    ..SamplerModule::default()
                };
                let id = proj
                    .graph
                    .insert_node(format!("Smp {idx}"), NodeBody::Sampler(smp))
                    .unwrap();
                if first_sampler.is_none() {
                    first_sampler = Some(id);
                }
                id
            } else {
                proj.graph
                    .insert_node(format!("Vco {idx}"), NodeBody::Vco(VcoModule::default()))
                    .unwrap()
            };
            proj.graph
                .connect_wire(
                    (start_sec, OutPort::Activate),
                    (notes, InPort::ScoreActivate),
                    WirePayload::Activate,
                )
                .unwrap();
            proj.graph
                .connect_wire(
                    (notes, OutPort::Out),
                    (src, InPort::Events),
                    WirePayload::events_default(),
                )
                .unwrap();
            proj.graph
                .connect_wire(
                    (src, OutPort::Out),
                    (flt, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            proj.graph
                .connect_wire(
                    (flt, OutPort::Out),
                    (vca, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            proj.graph
                .connect_wire(
                    (env, OutPort::Out),
                    (vca, InPort::Cv),
                    WirePayload::signal_default(),
                )
                .unwrap();
            proj.graph
                .connect_wire(
                    (vca, OutPort::Out),
                    (dly, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            proj.graph
                .connect_wire(
                    (dly, OutPort::Out),
                    (bus, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            proj.graph
                .connect_wire(
                    (bus, OutPort::Out),
                    (master, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
            if first_flt.is_none() {
                first_flt = Some(flt);
                first_bus = Some(bus);
                first_delay = Some(dly);
                first_env = Some(env);
            }
        }
        for m in 0..4 {
            proj.graph
                .insert_node(format!("Macro {m}"), NodeBody::Macro(MacroSpec::default()))
                .unwrap();
        }
        assert!(
            proj.graph.nodes().len() >= 60,
            "expected >= 60 nodes, got {}",
            proj.graph.nodes().len()
        );

        let discover_calls = Arc::new(AtomicUsize::new(0));
        let io = Arc::new(CountingHostIo {
            inner: CoreHostIo,
            discover_calls: Arc::clone(&discover_calls),
        });
        let mut app = App::from_project(proj, io);
        let (mut engine, _) = start_audio(&app, true).unwrap();
        let mut state = EngineRuntimeState::default();
        let mut hooks = HeadlessOutcomeHooks;

        // Prime initial compilation & SampleBank cache once.
        let init_out = AppOutcome {
            samples_changed: true,
            non_param_mutation: true,
            ..AppOutcome::default()
        };
        state
            .apply_outcome(&mut app, Some(&mut engine), &init_out, &mut hooks)
            .unwrap();
        discover_calls.store(0, Ordering::Relaxed);

        let targets = [
            ParamTarget::node(first_bus.unwrap(), ParamId(0)), // Tier 0: Bus Gain
            ParamTarget::node(first_flt.unwrap(), ParamId(1)), // Tier 0: Filter Cutoff
            ParamTarget::node(first_delay.unwrap(), ParamId(3)), // Tier 0: Delay FX Mix
        ];
        // Confirm all 3 targets hit Tier-0 lock-free RT patch and Env.Attack hits Tier-1 in-place patch.
        {
            let mut probe = state.cached_plan().cloned().expect("primed cached plan");
            for &t in &targets {
                assert!(
                    matches!(
                        cadence_core::eval::patch_execution_plan_param(
                            &mut probe,
                            app.project(),
                            Some(app.live_values()),
                            t
                        ),
                        cadence_core::eval::PlanPatchOutcome::Tier0Live(ref p) if !p.is_empty()
                    ),
                    "expected Tier0Live patch for {t:?}"
                );
            }
            assert_eq!(
                cadence_core::eval::patch_execution_plan_param(
                    &mut probe,
                    app.project(),
                    Some(app.live_values()),
                    ParamTarget::node(first_env.unwrap(), ParamId(0)),
                ),
                cadence_core::eval::PlanPatchOutcome::Tier1ScorePatched
            );
        }

        // Measure 100 consecutive SetParam nudges across Bus gain, Filter cutoff, and FX param.
        let t0 = Instant::now();
        for i in 0..100usize {
            let target = targets[i % targets.len()];
            let norm = 0.15 + 0.70 * ((i as f32) / 99.0);
            let out = app
                .apply(Action::SetParam {
                    target,
                    value: ParamValueInput::Norm(norm),
                })
                .unwrap();
            state
                .apply_outcome(&mut app, Some(&mut engine), &out, &mut hooks)
                .unwrap();
        }
        let elapsed = t0.elapsed();
        let avg_us = elapsed.as_secs_f64() * 1_000_000.0 / 100.0;
        eprintln!(
            "Tier-0 100x SetParam on {} nodes (with WAVs): total={:.2} ms, avg={:.1} us/op",
            app.project().graph.nodes().len(),
            elapsed.as_secs_f64() * 1_000.0,
            avg_us
        );
        assert_eq!(
            discover_calls.load(Ordering::Relaxed),
            0,
            "Tier-0 SetParam nudges must perform zero disk sample rescans"
        );
        assert!(
            avg_us < 1_000.0,
            "100 consecutive SetParam nudges must average < 1 ms/op, got {avg_us:.1} us/op"
        );

        // Tier-1 OnTrigger param (Env attack) also skips disk rescans and stays < 1 ms/op.
        let t1 = Instant::now();
        for i in 0..20usize {
            let norm = 0.1 + 0.7 * ((i as f32) / 19.0);
            let tier1_out = app
                .apply(Action::SetParam {
                    target: ParamTarget::node(first_env.unwrap(), ParamId(0)),
                    value: ParamValueInput::Norm(norm),
                })
                .unwrap();
            state
                .apply_outcome(&mut app, Some(&mut engine), &tier1_out, &mut hooks)
                .unwrap();
        }
        let tier1_avg_us = t1.elapsed().as_secs_f64() * 1_000_000.0 / 20.0;
        eprintln!(
            "Tier-1 20x SetParam (OnTrigger) on {} nodes: avg={:.1} us/op",
            app.project().graph.nodes().len(),
            tier1_avg_us
        );
        assert_eq!(
            discover_calls.load(Ordering::Relaxed),
            0,
            "Tier-1 SetParam patch must perform zero disk sample rescans"
        );
        assert!(
            tier1_avg_us < 1_000.0,
            "Tier-1 SetParam patches must average < 1 ms/op, got {tier1_avg_us:.1} us/op"
        );

        // Structural sample mutation (LoadSample) refreshes SampleBank.
        let load_out = app
            .apply(Action::LoadSample {
                node: first_sampler.unwrap(),
                path: wav_b.to_string_lossy().into_owned(),
            })
            .unwrap();
        assert!(load_out.samples_changed);
        state
            .apply_outcome(&mut app, Some(&mut engine), &load_out, &mut hooks)
            .unwrap();

        engine.shutdown();
    }

    #[test]
    fn unified_audition_session_space_stops_audition_and_advances_generation() {
        use cadence_app::{AuditionCommand, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

        let mut app = App::from_project(
            default_demo_project(&UserConfig::default()),
            Arc::new(MemoryHostIo::default()),
        );
        let (mut engine, _) = start_audio(&app, true).unwrap();
        let mut state = EngineRuntimeState::default();
        let mut hooks = HeadlessOutcomeHooks;

        let gen0 = engine.snapshot().audition_generation;
        let flt_id = app
            .project()
            .graph
            .nodes()
            .values()
            .find(|n| n.name == "Poly Filter")
            .unwrap()
            .id;

        // Start node audition via unified AuditionSession.
        let start_out = app
            .apply(Action::AuditionNode { node: Some(flt_id) })
            .unwrap();
        assert!(app.audition().is_active());
        assert!(start_out.commands.iter().any(
            |c| matches!(c, HostCommand::Audition(AuditionCommand::Node(node)) if *node == flt_id)
        ));
        state
            .apply_outcome(&mut app, Some(&mut engine), &start_out, &mut hooks)
            .unwrap();
        let gen1 = engine.audition_generation();
        assert!(
            gen1 > gen0,
            "starting audition must advance audition_generation"
        );

        // Pressing Space while audition is active cleanly stops audition instead of starting song playback!
        let space_out = app.handle_key(KeyEvent {
            code: KeyCode::Char(' '),
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
        });
        assert!(
            !app.transport().playing,
            "Space during audition must not start song playback"
        );
        assert!(
            !app.audition().is_active(),
            "Space during audition must clear AuditionSession"
        );
        assert!(space_out
            .commands
            .iter()
            .any(|c| matches!(c, HostCommand::Audition(AuditionCommand::Stop))));
        state
            .apply_outcome(&mut app, Some(&mut engine), &space_out, &mut hooks)
            .unwrap();
        assert!(state.active_audition_plan().is_none());

        // AudioSnapshot::has_visual_activity reflects playing/peak/meter activity accurately.
        let mut snap = cadence_core::runtime::AudioSnapshot::default();
        assert!(!snap.has_visual_activity());
        snap.peak = 0.2;
        assert!(snap.has_visual_activity());

        engine.shutdown();
    }
}
