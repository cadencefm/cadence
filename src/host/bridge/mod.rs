//! Authoritative `AppOutcome` / `HostCommand` runtime bridge connecting
//! `cadence_app::App` to `cadence_engine::audio::AudioRuntime`.

mod telemetry;

pub use telemetry::{
    project_snapshot_telemetry, project_telemetry_from_snapshot, TelemetrySnapshot,
};

use super::recording::{HostRecorder, HostTakeRecorder};
use super::{build_sample_bank_for_plan, build_sample_bank_for_score, execute_export_wav};
use anyhow::Result;
use cadence_app::view::AudioTelemetry;
use cadence_app::{App, AppOutcome, HostCommand};
use cadence_core::eval::{
    compile_audition_plan, compile_execution_plan_with_live, AuditionPlan, ExecutionPlan,
};
use cadence_core::graph::{NodeId, ParamTarget, Project};
use cadence_core::music::EndRule;
use cadence_core::rack::RackPatch;
use cadence_core::runtime::{AudioStreamRequest, TransportIntent};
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

/// Stateful host runtime bridge tracking compiled [`ExecutionPlan`], live node audition
/// (`AuditionPlan`), quantized section cues/vamp, `.take.jsonl` recording, and audio capture.
#[derive(Default)]
pub struct EngineRuntimeState {
    plan: Option<ExecutionPlan>,
    published_revision: Option<u64>,
    published_live: BTreeMap<ParamTarget, f32>,
    published_audition: Option<(NodeId, u64, BTreeMap<ParamTarget, f32>)>,
    active_audition_plan: Option<AuditionPlan>,
    last_observed_step: Option<u64>,
    pub last_export: Option<ExportWavSummary>,
    pub recorder: HostRecorder,
    pub take_recorder: HostTakeRecorder,
}

impl EngineRuntimeState {
    pub fn with_session(session_dir: Option<SessionDir>) -> Self {
        let rec_dir = session_dir.as_ref().map(|d| d.root().to_path_buf());
        Self {
            recorder: HostRecorder::with_session_dir(rec_dir),
            take_recorder: HostTakeRecorder::new(session_dir),
            ..Self::default()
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

    /// Reconfigure the live `AudioRuntime` device/stream while preserving the compiled `ExecutionPlan`.
    pub fn reconfigure_stream(
        &mut self,
        app: &App,
        engine: &mut AudioRuntime,
        req: AudioStreamRequest,
    ) -> Result<()> {
        let sr = engine.sample_rate().max(8_000);
        let plan = self.ensure_plan(app, sr)?.clone();
        let bank = build_sample_bank_for_plan(app, &plan).bank;
        engine.reconfigure_device(plan.score, bank, req)?;
        let new_sr = engine.sample_rate().max(8_000);
        if new_sr != sr {
            if let Ok(recompiled) =
                compile_execution_plan_with_live(app.project(), Some(app.live_values()), new_sr)
            {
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
            let compiled = compile_execution_plan_with_live(
                app.project(),
                Some(app.live_values()),
                sample_rate,
            )?;
            self.plan = Some(compiled);
        }
        Ok(self.plan.as_ref().expect("plan compiled above"))
    }

    /// Synchronize an [`AppOutcome`] and all emitted [`HostCommand`]s against `audio`.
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
        if starts_main_play && app.transport().audition_node.is_some() {
            app.set_audition_node_from_host(None);
        }
        let explicit_audition_cmd = outcome
            .commands
            .iter()
            .any(|cmd| matches!(cmd, HostCommand::AuditionNode(Some(_))));
        let has_explicit_transport = outcome
            .commands
            .iter()
            .any(|cmd| matches!(cmd, HostCommand::Transport(_)));

        let sr = audio.as_deref().map_or(48_000, AudioRuntime::sample_rate);
        let plan_changed = self.plan.is_none()
            || self.published_revision != Some(app.revision())
            || self.published_live != *app.live_values();
        let rev_changed = self.published_revision != Some(app.revision());

        if plan_changed {
            match compile_execution_plan_with_live(app.project(), Some(app.live_values()), sr) {
                Ok(compiled) => self.plan = Some(compiled),
                Err(err) => record_err(err),
            }
        }

        if let Some(engine) = audio.as_deref_mut() {
            let mut stream_reconfigured = false;

            for cmd in &outcome.commands {
                match cmd {
                    HostCommand::ReconfigureAudioStream(req) => {
                        if let Some(plan) = self.plan.as_ref() {
                            let bank = build_sample_bank_for_plan(app, plan).bank;
                            match engine.reconfigure_device(plan.score.clone(), bank, req.clone()) {
                                Ok(()) => {
                                    stream_reconfigured = true;
                                    app.set_status(format!(
                                        "Audio active · {}",
                                        engine.description()
                                    ));
                                    let new_sr = engine.sample_rate();
                                    if new_sr != sr {
                                        if let Ok(recompiled) = compile_execution_plan_with_live(
                                            app.project(),
                                            Some(app.live_values()),
                                            new_sr,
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

            if let Some(nid) = app.transport().audition_node {
                let aud_key = (nid, app.revision(), app.live_values().clone());
                let prev_aud_nid = self.published_audition.as_ref().map(|(id, _, _)| *id);
                if explicit_audition_cmd
                    || stream_reconfigured
                    || self.published_audition.as_ref() != Some(&aud_key)
                {
                    let aud_src = project_with_live_values(app.project(), app.live_values());
                    match compile_audition_plan(&aud_src, nid) {
                        Ok(aud_plan) => {
                            let aud_bank = build_sample_bank_for_score(
                                app,
                                &aud_plan.score,
                                self.plan.as_ref(),
                            )
                            .bank;
                            if let Err(err) = engine.replace_project_with_assets(
                                aud_plan.score.clone(),
                                Some(aud_bank),
                                false,
                            ) {
                                record_err(err);
                            } else {
                                let should_retrigger = explicit_audition_cmd
                                    || prev_aud_nid != Some(nid)
                                    || (aud_plan.score.end_rule == EndRule::Stop
                                        && !engine.snapshot().playing);
                                if should_retrigger {
                                    let _ = engine.transport(TransportIntent::Seek { step: 0 });
                                    let _ =
                                        engine.transport(TransportIntent::Play { playing: true });
                                }
                                self.published_audition = Some(aud_key);
                                self.active_audition_plan = Some(aud_plan);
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
                if let Some(plan) = self.plan.as_ref() {
                    let bank = build_sample_bank_for_plan(app, plan).bank;
                    if let Err(err) =
                        engine.replace_project_with_assets(plan.score.clone(), Some(bank), false)
                    {
                        record_err(err);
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
                if let Some(plan) = self.plan.as_ref() {
                    let bank = rev_changed.then(|| build_sample_bank_for_plan(app, plan).bank);
                    if let Err(err) =
                        engine.replace_project_with_assets(plan.score.clone(), bank, false)
                    {
                        record_err(err);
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
                    HostCommand::AuditionSample(preview) => {
                        engine.preview_sample_spec(preview.clone());
                    }
                    HostCommand::TriggerTestTone => {
                        let _ = engine.preview_rack(RackPatch::default_synth(), 69, 0.72);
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
                    HostCommand::SetCaptureArmed(false) => {
                        if let Err(err) = self.recorder.set_armed(false, app, engine) {
                            record_err(err);
                        }
                    }
                    HostCommand::Quit => {
                        engine.panic_silence();
                        self.recorder.cancel(engine);
                    }
                    HostCommand::AuditionNode(_)
                    | HostCommand::ExportWav { .. }
                    | HostCommand::ReconfigureAudioStream(_)
                    | HostCommand::ReconfigureAudioInput { .. }
                    | HostCommand::SetCaptureArmed(true)
                    | HostCommand::PromptSaveProject => {}
                }
            }
        }

        self.published_revision = Some(app.revision());
        self.published_live = app.live_values().clone();

        for cmd in &outcome.commands {
            if let HostCommand::ExportWav { path, bars, stems } = cmd {
                let export_sr = audio
                    .as_deref()
                    .map(AudioRuntime::sample_rate)
                    .or(app.config().audio_sample_rate)
                    .unwrap_or(48_000);
                match execute_export_wav(app, path, *bars, *stems, export_sr) {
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

        let cur_step = audio
            .as_deref()
            .map_or(app.transport().step, |e| e.snapshot().absolute_step);
        self.take_recorder.observe(app, cur_step);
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
            .find(|n| n.name == "Acid Filter")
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
}
