//! Hosting the app: connecting GPU window, scripts, stdio, and live `--ctl`
//! sockets to the session and the audio engine through one authoritative
//! [`apply_outcome_with_hooks`] dispatcher.
pub mod ctl;
#[cfg(feature = "gui")]
mod gui;
mod io;
mod kit_render;
pub mod mcp;
pub mod protocol;
pub mod recording;
mod script;

#[cfg(feature = "gui")]
pub use gui::run_gui;
pub use io::FormatsHostIo;
pub use kit_render::{
    render_kit, ExportedVoicePreset, KitRenderOptions, KitRenderSummary, RenderedVoiceSummary,
};
pub use protocol::{
    execute_host_request, execute_host_request_bytes, process_requests, CapturedScreenshot,
    HostRequest, HostRequestContext, HostRequestOutcome, ListenRequest, LiveListenJob,
    RenderReportDto, ScreenshotCapture, ScreenshotRequest,
};
pub use recording::HostRecorder;
pub use script::{replay_key_script, replay_key_script_str, ScriptStep};

use anyhow::{anyhow, Result};
use cadence_app::{App, FileDialogKind, KeySequence, LiveNoteEvent, Outcome, RecordingHostCommand};
use cadence_core::runtime::{AudioStreamRequest, TransportIntent};
#[cfg(test)]
use cadence_core::store::SessionDir;
use cadence_engine::audio::AudioRuntime;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

mod recovery;
pub use recovery::RecoverySync;
pub fn start_audio(app: &App, silent: bool) -> Result<(AudioRuntime, Option<String>)> {
    start_audio_with_config(app, silent, AudioStreamRequest::default())
}

/// Start the live audio engine using explicit [`AudioStreamRequest`] preferences
/// (from `UserConfig` and/or CLI overrides), falling back cleanly to the silent clock
/// with an actionable warning if hardware audio cannot be opened.
pub fn start_audio_with_config(
    app: &App,
    silent: bool,
    request: AudioStreamRequest,
) -> Result<(AudioRuntime, Option<String>)> {
    let bank = app.assets().resolved().bank();
    match AudioRuntime::start_with_config(
        app.playback().audio_score().clone(),
        bank.clone(),
        silent,
        request.clone(),
    ) {
        Ok(mut engine) => {
            engine.set_rack_activity_watch(app.controls().visible_patchbay());
            // Softly open persisted audio input stream if configured (never fails startup if unplugged,
            // while surfacing an actionable warning if the saved input device is unavailable).
            let mut input_warning = None;
            if !silent && app.config().audio_input_device.is_some() {
                if let Err(err) = engine.configure_input(app.config().audio_input_request()) {
                    input_warning = Some(format!("Saved audio input unavailable: {err:#}"));
                }
            }
            let warning = match (
                (!silent).then(|| engine.last_error()).flatten(),
                input_warning,
            ) {
                (Some(out_w), Some(in_w)) => Some(format!("{out_w} · {in_w}")),
                (Some(w), None) | (None, Some(w)) => Some(w),
                (None, None) => None,
            };
            Ok((engine, warning))
        }
        Err(error) if !silent => {
            let engine = AudioRuntime::start_with_config(
                app.playback().audio_score().clone(),
                bank,
                true,
                request,
            )?;
            engine.set_rack_activity_watch(app.controls().visible_patchbay());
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

/// Tail of the performance, in bars of its final meter.
pub const DEFAULT_TAKE_TAIL_BARS: u32 = 2;

pub fn render_take(
    app: &mut App,
    take: &cadence_core::take::Take,
    tail_bars: u32,
    path: &std::path::Path,
    sample_rate: u32,
    mode: cadence_core::store::WriteMode,
) -> Result<cadence_engine::audio::RenderReport> {
    let scores =
        take.compile_with_grooves(tail_bars, app.assets().filter_grooves().compiled_bank())?;
    let (start_step, steps) = take.render_step_span(tail_bars)?;
    let segment_banks = app.prepare_take_samples(&scores)?;
    let schedule: Vec<_> = scores.iter().map(|(at, c)| (*at, c)).collect();
    cadence_engine::audio::render_schedule_segments_report(
        &schedule,
        segment_banks,
        start_step,
        steps,
        path,
        sample_rate,
        mode,
    )
}

/// Execute a WAV or Master+Stems `ExportRequest` and return rich post-export telemetry.
pub fn execute_export_request(
    app: &mut App,
    export: &cadence_app::ExportRequest,
) -> Result<cadence_app::ExportSummary> {
    use cadence_app::ExportSource;
    let (report, files_written) = match export.source(app)? {
        ExportSource::ActiveTake { take, .. } => {
            let report = render_take(
                app,
                take,
                DEFAULT_TAKE_TAIL_BARS,
                export.path(),
                export.sample_rate(),
                export.write_mode(),
            )?;
            (report, 1usize)
        }
        ExportSource::Arrangement {
            mode,
            start_step,
            steps,
        } => {
            let document = app.durable_document();
            match mode {
                cadence_app::ExportMode::MasterWav => {
                    let report = cadence_engine::audio::render_schedule_report(
                        &[(0, document.score())],
                        *start_step,
                        *steps,
                        document.sample_bank(),
                        export.path(),
                        export.sample_rate(),
                        export.write_mode(),
                    )?;
                    (report, 1usize)
                }
                cadence_app::ExportMode::MasterAndStems => {
                    let stems =
                        cadence_engine::audio::render_stems_with_grooves_and_samples_report(
                            document.project(),
                            document.flags(),
                            &document.score().mixer.filter_grooves,
                            document.sample_bank(),
                            export.path(),
                            *start_step,
                            *steps,
                            export.sample_rate(),
                        )?;
                    let count = 1 + stems.stem_paths.len();
                    (stems.master_report, count)
                }
            }
        }
    };
    let duration_sec = report.frames as f64 / f64::from(report.sample_rate.max(1));
    Ok(cadence_app::ExportSummary {
        target: export.path().display().to_string(),
        files_written,
        duration_sec,
        peak_left_db: cadence_core::dsp::lin_to_db_f64(report.output.peak[0]),
        peak_right_db: cadence_core::dsp::lin_to_db_f64(report.output.peak[1]),
        rms_db: cadence_core::dsp::stereo_rms_db(report.output.rms),
        clips: report.output.full_scale_samples,
        sample_rate: report.sample_rate,
    })
}

/// Execute a resampling `BounceRequest`: render exact stereo 16-bit WAV audio via
/// `cadence_engine::audio::render::render_bounce_wav`, then create & load the
/// playable `Sampler` instrument inside `app`.
pub fn execute_bounce_request(
    app: &mut App,
    bounce: &cadence_app::BounceRequest,
) -> Result<Outcome> {
    let (score, samples) = bounce.render_inputs(app)?;
    let report = cadence_engine::audio::render::render_bounce_wav(
        score,
        samples,
        bounce.start_step(),
        bounce.steps(),
        bounce.output_path(),
        bounce.sample_rate(),
    )?;
    let duration_sec = report.frames as f64 / f64::from(report.sample_rate.max(1));
    app.complete_bounce(bounce, duration_sec)
        .map_err(|err| anyhow!("{err:#} · WAV saved at {}", bounce.output_path().display()))
}

/// Host-mode hooks plugged into the single authoritative [`apply_outcome_with_hooks`] dispatcher.
/// Headless hosts (`--script`, `--stdio`) use [`HeadlessOutcomeHooks`]; GUI supplies MIDI,
/// native file dialog, and crash-recovery sync hooks.
pub trait OutcomeHooks {
    fn handle_midi(&mut self, _app: &mut App, _outcome: &Outcome) -> Vec<cadence_app::RackNoteOff> {
        Vec::new()
    }
    /// Complete a pending hardware transition after the initiating action
    /// returns. Delivery of old input cannot recursively enter this hook.
    fn finish_midi(&mut self, _app: &mut App, _audio: Option<&mut AudioRuntime>) -> Result<bool> {
        Ok(false)
    }

    fn handle_recording(
        &mut self,
        _audio: &mut AudioRuntime,
        cmd: &RecordingHostCommand,
    ) -> Result<()> {
        match cmd {
            RecordingHostCommand::Arm { .. } => {
                anyhow::bail!(
                    "Live audio input recording requires an interactive host recorder (unavailable in headless/--stdio mode)"
                )
            }
            RecordingHostCommand::Stop { .. } | RecordingHostCommand::Cancel { .. } => {
                anyhow::bail!("No host recorder owns this recording")
            }
        }
    }
    fn open_file_dialog(&mut self, _req: &FileDialogKind) -> Result<Option<PathBuf>> {
        anyhow::bail!("Interactive file dialog is unavailable in headless mode")
    }
    fn recovery(&mut self) -> Option<&mut RecoverySync> {
        None
    }
}

/// Default headless host hooks (no MIDI hardware ports or native OS file dialogs).
#[derive(Default)]
pub struct HeadlessOutcomeHooks;

impl OutcomeHooks for HeadlessOutcomeHooks {}

const MAX_OUTCOME_RECURSION: usize = 4;

fn release_notes(engine: &AudioRuntime, notes: &[cadence_app::RackNoteOff]) -> Result<()> {
    dispatch_live_notes(engine, notes.iter().copied().map(LiveNoteEvent::Off))
}

/// Preserve chronology and keep sending releases after a rejected attack.
fn dispatch_live_notes(
    engine: &AudioRuntime,
    events: impl IntoIterator<Item = LiveNoteEvent>,
) -> Result<()> {
    let mut failure = None;
    for event in events {
        let (accepted, rack) = match event {
            LiveNoteEvent::On(note) => (
                engine.live_note_on_rack(
                    note.rack_id,
                    note.midi,
                    note.velocity,
                    note.sustain,
                    note.lane_id,
                ),
                note.rack_id,
            ),
            LiveNoteEvent::Off(note) => (
                engine.live_note_off_rack(note.rack_id, note.midi),
                note.rack_id,
            ),
        };
        if !accepted && failure.is_none() {
            failure = Some(anyhow!(
                "Live note queue is full or rack #{rack} is unavailable"
            ));
        }
    }
    failure.map_or(Ok(()), Err)
}

/// The output can switch successfully even if its paired input cannot reopen.
fn restore_input(app: &App, engine: &mut AudioRuntime) -> Result<()> {
    if app.config().audio_input_device.is_some() {
        engine
            .configure_input(app.config().audio_input_request())
            .map_err(|error| anyhow!("Audio output active, input restore failed: {error:#}"))?;
    }
    Ok(())
}

fn sync_audio_runtime(
    app: &mut App,
    engine: &mut AudioRuntime,
    out: &Outcome,
    hooks: &mut dyn OutcomeHooks,
) -> Result<()> {
    let mut first_error: Option<anyhow::Error> = None;
    fn record_err(slot: &mut Option<anyhow::Error>, err: anyhow::Error) {
        if slot.is_none() {
            *slot = Some(err);
        }
    }

    let mut reconfigured = false;
    let switch = if let Some(request) = &out.audio_reconfigure {
        Some((
            "switch",
            engine.reconfigure_device(
                app.playback().audio_score().clone(),
                app.assets().resolved().bank(),
                request.clone(),
            ),
        ))
    } else if out.audio_restart {
        Some((
            "restart",
            engine.restart_device(
                app.playback().audio_score().clone(),
                app.assets().resolved().bank(),
            ),
        ))
    } else {
        None
    };
    if let Some((operation, result)) = switch {
        match result {
            Ok(()) => {
                reconfigured = true;
                app.set_status(format!("Audio active · {}", engine.description()));
                if out.audio_input_reconfigure.is_none() {
                    if let Err(error) = restore_input(app, engine) {
                        app.set_status(format!("{error:#}"));
                        record_err(&mut first_error, error);
                    }
                }
            }
            Err(err) => {
                app.set_status(format!("Audio {operation} failed: {err:#}"));
                record_err(&mut first_error, err);
            }
        }
        app.observe_audio_inventory(engine.enumerate_inventory());
    }

    if let Some(in_req) = &out.audio_input_reconfigure {
        let res = engine.configure_input(in_req.clone());
        app.observe_audio_inventory(engine.enumerate_inventory());
        if let Err(err) = res {
            app.set_status(format!("Audio input error: {err:#}"));
            record_err(&mut first_error, err);
        }
    }

    if out.audio_rescan {
        let inv = engine.enumerate_inventory();
        let out_count = inv.outputs.len();
        let in_count = inv.inputs.len();
        let silent = inv.silent_mode;
        app.observe_audio_inventory(inv);
        if !out.midi_rescan {
            app.set_status(if silent {
                "Silent audio mode · no hardware devices".into()
            } else {
                format!("Audio devices: {out_count} out · {in_count} in")
            });
        }
    }

    if !reconfigured && (out.changed || out.samples_changed) {
        let bank =
            (out.samples_changed || out.project_boundary).then(|| app.assets().resolved().bank());
        if let Err(err) = engine.replace_project_with_assets(
            app.playback().audio_score().clone(),
            bank,
            out.project_boundary,
        ) {
            record_err(&mut first_error, err);
        }
    }
    engine.set_rack_activity_watch(app.controls().visible_patchbay());
    // Arm audio capture BEFORE dispatching TransportIntent::Play so step 0 is never missed
    // when starting transport from a stopped state.
    let mut rejected_arm = false;
    if let Some(cmd @ RecordingHostCommand::Arm { request }) = &out.recording_command {
        if let Err(error) = app.recording_input().claim(request) {
            record_err(&mut first_error, error);
            rejected_arm = true;
        } else {
            if first_error.is_none() {
                if let Err(err) = hooks.handle_recording(engine, cmd) {
                    record_err(&mut first_error, err);
                }
            }
            if let Some(err) = &first_error {
                app.reject_recording_arm(request, format!("{err:#}"));
                rejected_arm = true;
            }
        }
    }
    for &intent in &out.transport {
        if rejected_arm && matches!(intent, TransportIntent::Play { playing: true }) {
            continue;
        }
        if matches!(intent, TransportIntent::Reset { .. }) {
            if !engine.transport(intent) {
                engine.panic_silence();
            }
        } else if !engine.transport(intent) {
            record_err(
                &mut first_error,
                anyhow!("Transport queue is full or engine unavailable; retry the action"),
            );
        }
    }
    if let Some(channel) = out.clear_mixer_meters {
        engine.clear_mixer_meters(channel);
    }
    if let Some(command) = &out.audition {
        use cadence_app::AuditionCommand;
        let enqueued = match command {
            AuditionCommand::Stop => {
                engine.stop_audition();
                None
            }
            AuditionCommand::RackNote {
                rack_id,
                midi,
                velocity,
            } => Some(
                engine
                    .audition_rack(*rack_id, *midi, *velocity)
                    .then_some(())
                    .ok_or_else(|| {
                        anyhow!("Audition queue is full or rack #{rack_id} is unavailable")
                    }),
            ),
            AuditionCommand::Sample(spec) => {
                engine.preview_sample_spec(spec.clone());
                Some(Ok(()))
            }
            AuditionCommand::Rack {
                patch,
                midi,
                velocity,
            } => Some(engine.preview_rack(patch.clone(), *midi, *velocity)),
        };
        if let Some(result) = enqueued {
            app.preview_enqueued(result.is_ok().then(|| engine.audition_generation()));
            if let Err(err) = result {
                record_err(&mut first_error, err);
            }
        }
    }
    if let Err(err) = dispatch_live_notes(engine, out.live_notes.iter().copied()) {
        record_err(&mut first_error, err);
    }
    if let Some(cmd) = &out.recording_command {
        if !matches!(cmd, RecordingHostCommand::Arm { .. }) {
            if let Err(err) = hooks.handle_recording(engine, cmd) {
                record_err(&mut first_error, err);
            }
        }
    }
    if let Some(err) = first_error {
        return Err(err);
    }
    Ok(())
}

fn apply_outcome_inner(
    app: &mut App,
    mut audio: Option<&mut AudioRuntime>,
    out: &Outcome,
    hooks: &mut dyn OutcomeHooks,
    depth: usize,
) -> Result<bool> {
    let mut quit = out.quit;
    anyhow::ensure!(
        depth < MAX_OUTCOME_RECURSION,
        "Outcome dispatch recursion limit exceeded"
    );
    let mut first_error: Option<anyhow::Error> = None;
    let mut record_err = |err: anyhow::Error| {
        if first_error.is_none() {
            first_error = Some(err);
        }
    };

    if let Some(engine) = audio.as_deref_mut() {
        if let Err(err) = sync_audio_runtime(app, engine, out, hooks) {
            record_err(err);
        }
    } else if let Some(RecordingHostCommand::Arm { request }) = &out.recording_command {
        let error = anyhow!("Audio recording requires an audio runtime");
        if app.recording_input().claim(request).is_ok() {
            app.reject_recording_arm(request, error.to_string());
        }
        record_err(error);
    }

    let released = hooks.handle_midi(app, out);
    if let Some(engine) = audio.as_deref_mut() {
        if let Err(err) = release_notes(engine, &released) {
            record_err(err);
        }
    }

    if let Some(export) = &out.export {
        match execute_export_request(app, export) {
            Ok(summary) => app.record_export(summary),
            Err(err) => {
                app.set_status(format!("Export failed: {err:#}"));
                record_err(err);
            }
        }
    }

    if let Some(ticket) = &out.recording_write {
        match recording::publish(app, ticket) {
            Ok(follow_up) => {
                match apply_outcome_inner(app, audio.as_deref_mut(), &follow_up, hooks, depth + 1) {
                    Ok(requested) => quit |= requested,
                    Err(err) => record_err(err),
                }
            }
            Err(err) => record_err(err),
        }
    }

    if let Some(bounce) = &out.bounce {
        match execute_bounce_request(app, bounce) {
            Ok(follow_up) => {
                match apply_outcome_inner(app, audio.as_deref_mut(), &follow_up, hooks, depth + 1) {
                    Ok(requested) => quit |= requested,
                    Err(err) => {
                        app.set_status(format!("Bounce audio sync failed: {err:#}"));
                        record_err(err);
                    }
                }
            }
            Err(err) => {
                app.set_status(format!("Bounce failed: {err:#}"));
                record_err(err);
            }
        }
    }

    if let Some(request) = out.file_dialog.as_ref().filter(|_| !quit) {
        let selection = if app.is_file_dialog_current(request) {
            hooks.open_file_dialog(request.description())
        } else {
            Ok(None)
        };
        let result = match selection {
            Ok(path) => app.session(request.complete(path)),
            Err(error) => app.session(request.complete(None)).and(Err(error)),
        }
        .and_then(|follow_up| apply_outcome_inner(app, audio, &follow_up, hooks, depth + 1));
        match result {
            Ok(requested) => quit |= requested,
            Err(err) => {
                app.set_status(format!("File error: {err:#}"));
                record_err(err);
            }
        }
    }

    if let Some(recovery) = hooks.recovery() {
        // A rejected command leaves the editor open and still needs its checkpoint.
        if out.discard_recovery && first_error.is_none() {
            recovery.discard().inspect_err(|err| {
                app.set_status(format!("Cannot clear recovery: {err:#}"));
            })?;
        } else {
            recovery.poll(app);
        }
    }

    if let Some(err) = first_error {
        Err(err)
    } else {
        Ok(quit)
    }
}

/// Apply all host effects. Return true when this command or an approved
/// continuation (including a native Save As) has requested a clean exit.
pub fn apply_outcome_with_hooks(
    app: &mut App,
    mut audio: Option<&mut AudioRuntime>,
    out: &Outcome,
    hooks: &mut dyn OutcomeHooks,
) -> Result<bool> {
    let result = apply_outcome_inner(app, audio.as_deref_mut(), out, hooks, 0);
    if matches!(result, Ok(true)) {
        return result;
    }
    result.and(hooks.finish_midi(app, audio))
}

/// Headless convenience wrapper around [`apply_outcome_with_hooks`] (handles audio sync
/// when `audio.is_some()`, plus `Outcome::export` and `Outcome::bounce` even when `audio` is `None`).
pub fn apply_outcome(app: &mut App, audio: Option<&mut AudioRuntime>, out: &Outcome) -> Result<()> {
    apply_outcome_with_hooks(app, audio, out, &mut HeadlessOutcomeHooks).map(|_| ())
}

pub(crate) fn settle_browser_with_hooks(
    app: &mut App,
    mut audio: Option<&mut AudioRuntime>,
    hooks: &mut dyn OutcomeHooks,
    include_preview: bool,
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let outcome = app.poll_browser_updates()?;
        apply_outcome_with_hooks(app, audio.as_deref_mut(), &outcome, hooks)?;
        let pending = if include_preview {
            app.browser_busy()
        } else {
            app.browser_accept_pending()
        };
        if !pending {
            return Ok(());
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "Sample browser preparation exceeded 15 seconds"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(crate) fn settle_browser(app: &mut App, include_preview: bool) -> Result<()> {
    settle_browser_with_hooks(app, None, &mut HeadlessOutcomeHooks, include_preview)
}

pub(crate) fn replay_view_keys(app: &mut App, keys: &KeySequence) -> Result<bool> {
    for &key in keys.decoded() {
        settle_browser(app, false)?;
        let outcome = app.key(key)?;
        apply_outcome(app, None, &outcome)?;
        settle_browser(app, false)?;
        if outcome.quit {
            return Ok(true);
        }
    }
    settle_browser(app, true)?;
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::{ExportMode, ExportScopeKind};
    use cadence_core::domain::{NoteGate, Velocity};
    use cadence_core::material::{Edit, Lane, Node, NodeBody, Placement, Project};
    use cadence_core::mixer::Rack;
    use cadence_core::music::NoteEvent;
    use cadence_core::rack::RackPatch;
    use cadence_core::sampler::{write_wav_with_metadata, SampleLibrary, SampleMetadata};

    #[test]
    fn file_hub_exports_require_a_free_name_until_publication() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new_with_host_io(
            Project::demo(),
            dir.path().join("song.json"),
            FormatsHostIo::default_os(),
        )
        .unwrap();
        app.studio(cadence_app::StudioCommand::FileHub(
            cadence_app::FileHubTarget::Tab(cadence_app::FileHubTab::Export),
        ))
        .unwrap();
        app.press_key("End").unwrap();
        let request = app.press_key("Enter").unwrap().export.unwrap();
        let path = request.path();
        std::fs::write(path, b"other recording").unwrap();
        let err = execute_export_request(&mut app, &request).unwrap_err();
        assert_eq!(
            err.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert!(app.press_key("Enter").is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"other recording");

        let explicit = app
            .session(cadence_app::SessionOp::Export {
                path: path.to_owned(),
                bars: Some(1),
            })
            .unwrap()
            .export
            .unwrap();
        execute_export_request(&mut app, &explicit).unwrap();
        assert!(hound::WavReader::open(path).unwrap().duration() > 0);
    }

    #[test]
    fn native_wav_replacement_applies_only_to_the_chosen_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new_with_host_io(
            Project::empty(),
            dir.path().join("song.json"),
            FormatsHostIo::default_os(),
        )
        .unwrap();
        let chosen = dir.path().join("Mix");
        let sibling = chosen.with_extension("wav");
        std::fs::write(&chosen, b"prior mix").unwrap();
        std::fs::write(&sibling, b"another file").unwrap();
        app.studio(cadence_app::StudioCommand::FileHub(
            cadence_app::FileHubTarget::Tab(cadence_app::FileHubTab::Export),
        ))
        .unwrap();
        let dialog = app.press_key("F").unwrap().file_dialog.unwrap();
        let export = app
            .session(dialog.complete(Some(chosen.clone())))
            .unwrap()
            .export
            .unwrap();
        assert_eq!(export.path(), chosen.canonicalize().unwrap());
        execute_export_request(&mut app, &export).unwrap();
        assert!(hound::WavReader::open(chosen).unwrap().duration() > 0);
        assert_eq!(std::fs::read(sibling).unwrap(), b"another file");
        app.press_key("End").unwrap();
        assert!(app.press_key("Enter").is_err());
    }

    #[test]
    fn stale_exports_cannot_switch_flags_or_take_subjects() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new_with_host_io(
            Project::demo(),
            dir.path().join("song.json"),
            FormatsHostIo::default_os(),
        )
        .unwrap();
        let request = |app: &App, scope| {
            app.build_export_request(
                dir.path().join("mix.wav"),
                ExportMode::MasterWav,
                scope,
                1,
                8_000,
            )
            .unwrap()
        };
        let render = request(&app, ExportScopeKind::CustomBars);
        let revision = app.document().revision();
        app.live(cadence_app::LiveOp::set_lane_muted(
            app.document().project().lanes[0].id,
            true,
        ))
        .unwrap();
        assert_eq!(app.document().revision(), revision);
        assert!(execute_export_request(&mut app, &render).is_err());
        assert!(!render.path().exists());

        let stems = app
            .build_export_request(
                dir.path().join("stems"),
                ExportMode::MasterAndStems,
                ExportScopeKind::CustomBars,
                1,
                8_000,
            )
            .unwrap();
        app.session(cadence_app::SessionOp::ReloadGrooveBank)
            .unwrap();
        assert!(execute_export_request(&mut app, &stems).is_err());
        assert!(!stems.path().exists());

        app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
        app.live(cadence_app::LiveOp::Play { playing: true })
            .unwrap();
        app.live(cadence_app::LiveOp::Advance { steps: 8 }).unwrap();
        let take = request(&app, ExportScopeKind::ActiveTake);
        app.live(cadence_app::LiveOp::Advance { steps: 8 }).unwrap();
        let cadence_app::ExportSource::ActiveTake { take: captured, .. } =
            take.source(&app).unwrap()
        else {
            panic!("Expected a take");
        };
        assert!(captured.end_step < app.playback().current_take().unwrap().end_step);
        app.live(cadence_app::LiveOp::Stop).unwrap();
        app.live(cadence_app::LiveOp::Play { playing: true })
            .unwrap();
        app.live(cadence_app::LiveOp::Advance { steps: 8 }).unwrap();
        assert!(execute_export_request(&mut app, &take).is_err());
        assert!(!take.path().exists());
    }

    #[test]
    fn native_save_before_quit_requires_one_current_chooser_reply() {
        #[derive(Default)]
        struct Chooser {
            path: Option<PathBuf>,
            opened: usize,
        }
        impl OutcomeHooks for Chooser {
            fn open_file_dialog(&mut self, kind: &FileDialogKind) -> Result<Option<PathBuf>> {
                assert!(matches!(kind, FileDialogKind::SaveProjectAs { .. }));
                self.opened += 1;
                Ok(self.path.take())
            }
        }

        let io = std::sync::Arc::new(cadence_app::MemoryHostIo::new("/studio"));
        let mut app =
            App::new_with_host_io(Project::demo(), "/studio/base.json".into(), io.clone()).unwrap();
        app.session(cadence_app::SessionOp::New {
            title: Some("Finale".into()),
        })
        .unwrap();
        app.press_keys(["Ctrl+q", "s"]).unwrap();
        let mut chooser = Chooser::default();
        let headless = app.press_key("F").unwrap();
        assert!(apply_outcome(&mut app, None, &headless).is_err());
        assert!(apply_outcome_with_hooks(&mut app, None, &headless, &mut chooser).is_err());
        assert_eq!(chooser.opened, 0);

        let cancelled = app.press_key("F").unwrap();
        assert!(!apply_outcome_with_hooks(&mut app, None, &cancelled, &mut chooser).unwrap());
        assert!(app.document().dirty());
        let path = PathBuf::from("/studio/finale.json");
        chooser.path = Some(path.clone());
        assert!(apply_outcome_with_hooks(&mut app, None, &cancelled, &mut chooser).is_err());
        assert_eq!(chooser.opened, 1);
        assert!(io.saved_document(&path).is_none());

        let approved = app.press_key("F").unwrap();
        assert!(apply_outcome_with_hooks(&mut app, None, &approved, &mut chooser).unwrap());
        assert_eq!(io.saved_document(&path).unwrap().0.title.as_str(), "Finale");
        assert!(apply_outcome_with_hooks(&mut app, None, &approved, &mut chooser).is_err());
        assert_eq!(chooser.opened, 2);
    }

    #[test]
    fn gui_take_export_loads_samples_from_earlier_segments_after_sampler_removal() {
        let dir = tempfile::tempdir().unwrap();
        let samples_dir = dir.path().join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        let wav_path = samples_dir.join("hit.wav");
        let left: Vec<f32> = (0..1024).map(|i| ((i as f32) * 0.15).sin() * 0.8).collect();
        write_wav_with_metadata(&wav_path, &left, None, 8_000, &SampleMetadata::default()).unwrap();

        let mut proj = Project::empty();
        proj.bpm = cadence_core::domain::Bpm::DEFAULT;
        proj.bars = cadence_core::domain::BarCount::new(2).unwrap();
        let mut rack = RackPatch::default_sampler();
        if let Some((_, _, smp)) = rack.sampler_modules_mut().next() {
            smp.path = Some("./samples/hit.wav".into());
        }
        proj.racks.push(Rack::voice(1, "HitSampler", rack));
        let events: Vec<NoteEvent> = (0..16)
            .step_by(4)
            .map(|i| {
                NoteEvent::degree(i, 1)
                    .with_velocity(Velocity::new(0.9).unwrap())
                    .with_gate(NoteGate::new(1.0).unwrap())
            })
            .collect();
        proj.nodes.push(Node::named(
            1,
            "Beat",
            NodeBody::Notes {
                length_steps: 16,
                events,
            },
        ));
        let mut lane = Lane::new(1, "Hits", 1);
        lane.placements.push(Placement::new(1, 1, 0, 32));
        proj.lanes.push(lane);

        let project_path = dir.path().join("song.json");
        let library = SampleLibrary::from_roots_only(&[], Some(&project_path));
        let mut app = App::with_host_io(
            proj,
            cadence_core::mixer::LiveFlags::default(),
            cadence_app::DocumentPath::Opened(project_path),
            library,
            FormatsHostIo::default_os(),
        )
        .unwrap();
        assert!(!app.assets().resolved().bank().is_empty());

        // Arm live take recording, play bar 1 with the Sampler active, then remove the
        // Sampler instrument mid-take so current `app.sample_bank()` becomes empty!
        app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
        app.live(cadence_app::LiveOp::Play { playing: true })
            .unwrap();
        app.live(cadence_app::LiveOp::Advance { steps: 16 })
            .unwrap();
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::RemoveLane { id: 1 },
        })
        .unwrap();
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::RemoveRack { id: 1 },
        })
        .unwrap();
        assert!(
            app.assets().resolved().bank().is_empty(),
            "current project should no longer hold the removed sampler"
        );
        app.live(cadence_app::LiveOp::Advance { steps: 16 })
            .unwrap();
        app.live(cadence_app::LiveOp::Play { playing: false })
            .unwrap();
        assert!(app.playback().current_take().is_some());

        // Interactive GUI Take Export must load the removed sampler from segment 0 cleanly!
        let export_wav = dir.path().join("exports/take-export.wav");
        let request = app
            .build_export_request(
                export_wav.clone(),
                ExportMode::MasterWav,
                ExportScopeKind::ActiveTake,
                1,
                8_000,
            )
            .unwrap();
        let summary = execute_export_request(&mut app, &request).unwrap();
        assert_eq!(summary.files_written, 1);
        assert!(export_wav.is_file());
        let mut reader = hound::WavReader::open(&export_wav).unwrap();
        let peak = reader
            .samples::<i16>()
            .map(|s| s.unwrap().unsigned_abs())
            .max()
            .unwrap_or(0);
        assert!(
            peak > 1000,
            "GUI exported take must render audible samples from earlier segment (peak={peak})"
        );
    }

    #[test]
    fn merged_midi_reattack_sustains_until_the_final_note_off() {
        use cadence_core::runtime::MidiMessage;
        use std::time::Instant;

        // Wait for more than the synth's release time, measured in actual
        // rendered frames, before testing the final block.
        fn settled_peak(engine: &AudioRuntime) -> f32 {
            let tap = engine.tap_handle();
            let rate = tap.sample_rate() as usize;
            let mut samples = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(4);
            tap.start();
            while samples.len() < rate / 2 {
                assert!(Instant::now() < deadline, "no live sample progress");
                assert_eq!(tap.drain(&mut samples), 0);
                std::thread::sleep(Duration::from_millis(2));
            }
            tap.stop();
            samples
                .iter()
                .rev()
                .take(rate / 20)
                .flatten()
                .fold(0.0_f32, |peak, x| peak.max(x.abs()))
        }

        let mut project = Project::empty();
        project
            .racks
            .push(Rack::voice(1, "Keys", RackPatch::default_synth()));
        let mut app = App::new_in_memory(project, "midi-reattack.json".into()).unwrap();
        app.studio(cadence_app::StudioCommand::OpenRack(
            cadence_core::mixer::RackRef::Rack(1),
        ))
        .unwrap();
        let mut engine = AudioRuntime::start_with_samples(
            app.playback().audio_score().clone(),
            app.assets().resolved().bank(),
            true,
        )
        .unwrap();
        let press = MidiMessage::NoteOn {
            channel: 0,
            note: 60,
            velocity: 100,
        };
        let release = MidiMessage::NoteOff {
            channel: 0,
            note: 60,
        };
        let mut out = app.hardware(press).unwrap();
        out.merge(app.hardware(release).unwrap());
        out.merge(app.hardware(press).unwrap());
        apply_outcome(&mut app, Some(&mut engine), &out).unwrap();
        assert!(
            settled_peak(&engine) > 0.01,
            "reattacked key must still sound"
        );
        let out = app.hardware(release).unwrap();
        apply_outcome(&mut app, Some(&mut engine), &out).unwrap();
        assert!(
            settled_peak(&engine) < 0.001,
            "final release must close the gate"
        );
        engine.shutdown();
    }

    #[test]
    fn headless_hooks_reject_recording_arm_and_sync_runs_cleanup_after_error() {
        use cadence_app::{AuditionCommand, RackNoteOff, RecordingMode};
        use cadence_core::material::Project;
        use cadence_engine::audio::AudioRuntime;
        use std::path::PathBuf;

        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("sync-err.json")).unwrap();
        let mut rt = AudioRuntime::start_with_config(
            app.playback().audio_score().clone(),
            app.assets().resolved().bank(),
            true,
            AudioStreamRequest::default(),
        )
        .unwrap();

        // 1. HeadlessOutcomeHooks rejects RecordingHostCommand::Arm cleanly (never overflowing capture ring).
        let mut hooks = HeadlessOutcomeHooks;
        app.hardware(cadence_app::HardwareOp::ConfigureAudioInput {
            device: cadence_app::AudioInputDeviceChoice::Named("Virtual Input".into()),
            mode: None,
            latency_ms: None,
            monitor: None,
        })
        .unwrap();
        let arm = app
            .hardware(cadence_app::HardwareOp::StartAudioRecord(
                cadence_app::StartRecordingOpts {
                    mode: Some(RecordingMode::Quantized),
                    target: Some(cadence_app::BounceTarget::NewSampler),
                    place_in_arrange: Some(false),
                    bars: None,
                    name: None,
                },
            ))
            .unwrap();
        assert!(app.playback().performance().playing);
        assert!(sync_audio_runtime(&mut app, &mut rt, &arm, &mut hooks).is_err());
        assert!(!app.recording().is_active());
        assert!(!app.playback().performance().playing);

        // 2. sync_audio_runtime executes StopAudition, key releases, and Recording Stop even
        //    when an earlier audio_input_reconfigure error occurs!
        struct RecordingStopSpy {
            stopped: bool,
        }
        impl OutcomeHooks for RecordingStopSpy {
            fn handle_recording(
                &mut self,
                _audio: &mut AudioRuntime,
                cmd: &RecordingHostCommand,
            ) -> Result<()> {
                if matches!(cmd, RecordingHostCommand::Stop { .. }) {
                    self.stopped = true;
                }
                Ok(())
            }
        }

        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        let mut spy = RecordingStopSpy { stopped: false };
        let arm_for_stop = app
            .hardware(cadence_app::HardwareOp::StartAudioRecord(
                cadence_app::StartRecordingOpts {
                    mode: Some(RecordingMode::Free),
                    target: None,
                    place_in_arrange: None,
                    bars: None,
                    name: None,
                },
            ))
            .unwrap();
        sync_audio_runtime(&mut app, &mut rt, &arm_for_stop, &mut spy).unwrap();
        let stop = app
            .hardware(cadence_app::HardwareOp::StopAudioRecord)
            .unwrap();
        let out = Outcome {
            audio_reconfigure: Some(AudioStreamRequest {
                output_device: Some("__nonexistent_cadence_audio_output_device__".into()),
                sample_rate: Some(1),
                buffer_frames: None,
            }),
            audition: Some(AuditionCommand::Stop),
            live_notes: vec![LiveNoteEvent::Off(RackNoteOff { rack_id, midi: 60 })],
            recording_command: stop.recording_command,
            ..Outcome::default()
        };
        let res = sync_audio_runtime(&mut app, &mut rt, &out, &mut spy);
        assert!(
            res.is_err(),
            "earlier audio_reconfigure error must still be returned"
        );
        assert!(
            spy.stopped,
            "RecordingHostCommand::Stop must still execute after an earlier sync error"
        );
        // A failed device switch prevents arming before the host recorder is called.
        app.hardware(cadence_app::HardwareOp::CancelAudioRecord)
            .unwrap();
        let mut request = app
            .hardware(cadence_app::HardwareOp::ToggleAudioRecord)
            .unwrap();
        request.audio_reconfigure = out.audio_reconfigure;
        assert!(app.recording().is_active());
        assert!(sync_audio_runtime(&mut app, &mut rt, &request, &mut spy).is_err());
        assert!(!app.recording().is_active());
        assert!(!app.playback().performance().playing);

        // An old outcome cannot disarm an identical new request.
        let current = app
            .hardware(cadence_app::HardwareOp::ToggleAudioRecord)
            .unwrap();
        assert!(sync_audio_runtime(&mut app, &mut rt, &arm, &mut hooks).is_err());
        assert!(app.recording().is_active());
        assert!(app.playback().performance().playing);
        assert!(apply_outcome(&mut app, None, &current).is_err());
        assert!(!app.recording().is_active());
        assert!(!app.playback().performance().playing);
        rt.shutdown();
    }

    #[test]
    fn listen_bars_slices_mixed_meter_and_tempo_change_bars_accurately() {
        use cadence_core::material::{
            ConductorSlots, Lane, Node, NodeBody, Placement, Project, Section, SectionInstance,
        };
        use cadence_core::mixer::Rack;
        use cadence_core::music::{NoteEvent, TimeSignature};
        use cadence_core::rack::RackPatch;

        // Bar 1: 4/4 (16 steps) @ 120 BPM (2.0s) with an audible synth hit on beat 1.
        // Bar 2: 3/4 (12 steps) @ 60 BPM (3.0s) completely silent.
        // Uniform frame slicing would give Bar 1 2.5s and Bar 2 2.5s; exact slicing gives 2.0s / 3.0s!
        let mut proj = Project::empty();
        proj.bpm = cadence_core::domain::Bpm::DEFAULT;
        proj.bars = cadence_core::domain::BarCount::new(2).unwrap();
        proj.time_signature = TimeSignature::new(4, 4).unwrap();
        proj.master.out.gain = 1.0;
        proj.racks
            .push(Rack::voice(1, "Lead", RackPatch::default_synth()));
        proj.nodes.push(Node::named(
            1,
            "Hit",
            NodeBody::Notes {
                length_steps: 16,
                events: vec![NoteEvent::midi(0, 60)
                    .with_velocity(Velocity::new(0.9).unwrap())
                    .with_gate(NoteGate::new(1.0).unwrap())],
            },
        ));
        let mut lane = Lane::new(1, "Lead", 1);
        lane.placements.push(Placement::new(1, 1, 0, 16));
        proj.lanes.push(lane);
        proj.sections.push(Section {
            id: 10,
            name: "Slow34".into(),
            length_steps: 12,
            conductor: ConductorSlots {
                tempo: Some(60.0),
                time_signature: Some(TimeSignature::new(3, 4).unwrap()),
                ..ConductorSlots::default()
            },
            values: Vec::new(),
            node_overrides: Vec::new(),
            items: Vec::new(),
        });
        proj.instances.push(SectionInstance::new(11, 10, 16));

        let dir = tempfile::tempdir().unwrap();
        let wav_path = dir.path().join("mixed.wav");
        let mut app = App::new_in_memory(proj, dir.path().join("mixed.json")).unwrap();
        let req = protocol::HostRequest {
            listen: Some(protocol::ListenRequest::Bars {
                start_bar: 1,
                end_bar: 3,
                solo: Vec::new(),
                sample_rate: 8_000,
                out_path: Some(wav_path),
            }),
            ..protocol::HostRequest::default()
        };
        let bytes = serde_json::to_vec(&req).unwrap();
        let mut ctx = protocol::HostRequestContext {
            audio: None,
            default_ear_path: dir.path().join("ear.wav"),
            default_eye_path: dir.path().join("eye.png"),
            live_tap_busy: None,
            capture_screenshot: None,
        };
        let mut hooks = HeadlessOutcomeHooks;
        let protocol::HostRequestOutcome::Immediate { response, .. } =
            protocol::execute_host_request_bytes(&mut app, &bytes, &mut ctx, &mut hooks)
        else {
            panic!("expected immediate bars listen response");
        };
        assert_eq!(response["ok"], true, "listen failed: {response}");
        // Total duration must be 2.0s (Bar 1) + 3.0s (Bar 2) = 5.0s = 40_000 frames @ 8 kHz.
        assert_eq!(response["listen"]["frames"], 40_000);
        let bars = response["listen"]["bars"].as_array().unwrap();
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0]["frames"], 16_000);
        assert_eq!(bars[1]["frames"], 24_000);
        let passage = &response["listen"];
        assert_eq!(passage["measurement"], "pre_conversion");
        assert_eq!(passage["peak"], bars[0]["peak"]);
        assert_eq!(passage["peak_db"], bars[0]["peak_db"]);
        for ch in 0..2 {
            let energy: f64 = bars
                .iter()
                .map(|bar| {
                    bar["rms"][ch].as_f64().unwrap().powi(2) * bar["frames"].as_f64().unwrap()
                })
                .sum();
            let expected = (energy / 40_000.0).sqrt();
            assert!((passage["rms"][ch].as_f64().unwrap() - expected).abs() < 1e-12);
        }
        let bar1_peak_db = bars[0]["peak_db"].as_f64().unwrap();
        let bar2_peak_db = bars[1]["peak_db"].as_f64().unwrap();
        assert!(
            bar1_peak_db > -30.0,
            "Bar 1 must be audible ({bar1_peak_db} dB)"
        );
        assert!(
            bar2_peak_db < -60.0,
            "Bar 2 must be silent ({bar2_peak_db} dB)"
        );
    }

    #[test]
    fn mixed_meter_take_export_and_discard_quit_recovery_cleanup() {
        use cadence_core::material::{ConductorSlots, Project, Section, SectionInstance};
        use cadence_core::music::TimeSignature;

        // 1. Take ending inside a 3/4 section (12 steps/bar) on a 4/4 song (16 steps/bar)
        // exports 2 tail bars in the active 3/4 meter (24 tail steps, not 32).
        let mut proj = Project::demo();
        for lane in &mut proj.lanes {
            lane.placements.clear();
        }
        proj.sections.clear();
        proj.instances.clear();
        proj.bars = cadence_core::domain::BarCount::new(2).unwrap();
        proj.time_signature = TimeSignature::new(4, 4).unwrap();
        proj.sections.push(Section {
            id: 90,
            name: "Waltz Tail".into(),
            length_steps: 12,
            conductor: ConductorSlots {
                time_signature: Some(TimeSignature::new(3, 4).unwrap()),
                ..ConductorSlots::default()
            },
            values: Vec::new(),
            node_overrides: Vec::new(),
            items: Vec::new(),
        });
        proj.instances.push(SectionInstance::new(91, 90, 16));

        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new_in_memory(proj, dir.path().join("waltz_take.json")).unwrap();
        app.author(cadence_app::ScoreEdit::SetTempo { bpm: 120.0 })
            .unwrap();
        app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
        app.live(cadence_app::LiveOp::Play { playing: true })
            .unwrap();
        // Bar 1 (16 steps in 4/4) + Bar 2 (12 steps in 3/4) = 28 recorded steps.
        app.live(cadence_app::LiveOp::Advance { steps: 28 })
            .unwrap();
        app.live(cadence_app::LiveOp::Play { playing: false })
            .unwrap();

        let take = app.playback().current_take().expect("sealed take");
        let (start_step, total_steps) = take.render_step_span(2).unwrap();
        assert_eq!(start_step, 0);
        assert_eq!(
            total_steps,
            28 + 2 * 12,
            "2 tail bars inside 3/4 section must span 24 steps (52 total)"
        );

        let export_wav = dir.path().join("take_export.wav");
        let request = app
            .build_export_request(
                export_wav.clone(),
                ExportMode::MasterWav,
                ExportScopeKind::ActiveTake,
                1,
                8_000,
            )
            .unwrap();
        let summary = execute_export_request(&mut app, &request).unwrap();
        assert!(export_wav.exists());
        // 52 steps @ 120 BPM (0.125 s/step) = 6.5 s.
        assert!(
            (summary.duration_sec - 6.5).abs() < 0.02,
            "expected 6.5s mixed-meter take export, got {:.3}s",
            summary.duration_sec
        );

        // 2. Confirming "Discard & Quit" sets `Outcome::discard_recovery` and clears `RecoverySync`.
        let session = SessionDir::at(dir.path().join("session"));
        let _lock = session.acquire_lock().unwrap();
        struct TestHooks {
            recovery: RecoverySync,
        }
        impl OutcomeHooks for TestHooks {
            fn recovery(&mut self) -> Option<&mut RecoverySync> {
                Some(&mut self.recovery)
            }
        }
        let mut hooks = TestHooks {
            recovery: RecoverySync::new(Some(session.clone())),
        };
        hooks.recovery.sync(app.durable_document()).unwrap();
        assert!(session.has_recovery());
        let req_out = app.studio(cadence_app::StudioCommand::Quit).unwrap();
        assert!(!req_out.quit && app.bindings().confirming());
        // A second publication to the occupied WAV cannot complete. The
        // host rejects the combined action and must keep recovery enabled.
        let mut blocked = app.press_key("y").unwrap();
        blocked.export = Some(request);
        assert!(apply_outcome_with_hooks(&mut app, None, &blocked, &mut hooks).is_err());
        assert!(session.has_recovery());
        assert!(!app.studio(cadence_app::StudioCommand::Quit).unwrap().quit);
        let quit_outs = app.press_keys(["y"]).unwrap();
        assert_eq!(quit_outs.len(), 1);
        let quit_out = &quit_outs[0];
        assert!(quit_out.quit && quit_out.discard_recovery);
        assert!(apply_outcome_with_hooks(&mut app, None, quit_out, &mut hooks).unwrap());
        hooks
            .recovery
            .flush_on_exit(app.durable_document())
            .unwrap();
        assert!(
            !session.has_recovery(),
            "Discard & Quit must clear crash-recovery snapshot"
        );
    }
}
