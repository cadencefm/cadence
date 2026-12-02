//! Interactive GPU host bridge connecting `AudioRuntime`, bi-directional MIDI I/O,
//! native `rfd` file dialogs, `.take.jsonl` recording, and optional live `--ctl`
//! Unix control socket to `cadence-gui`.

use super::ctl::CtlServer;
use super::protocol::{CapturedScreenshot, ScreenshotCapture};
use super::session::HostSession;
use super::{project_telemetry_from_snapshot, OutcomeHooks, RecoverySync, TelemetrySnapshot};
use anyhow::Result;
use cadence_app::view::AudioTelemetry;
use cadence_app::{Action, App, AppOutcome, ConfirmAction, HostCommand};
use cadence_core::filter_patterns::FilterGrooveCatalog;
#[cfg(feature = "midi")]
use cadence_core::midi_map::{FeedbackProtocol, MidiFeedback, MidiProfile, TransportLedKind};
use cadence_core::runtime::{AudioStreamRequest, MidiMessage};
use cadence_core::store::SessionDir;
use cadence_engine::audio::{AudioDeviceChange, AudioRuntime};
use cadence_gui::{FrameCapture, GuiOptions, HostBridge, HostPollResult};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const AUDIO_HOTPLUG_POLL_INTERVAL: Duration = Duration::from_millis(1500);
const MAX_HOTPLUG_BACKOFF: Duration = Duration::from_secs(10);

struct GuiOutcomeHooks {
    #[cfg(feature = "midi")]
    midi_in: Option<cadence_engine::midi::MidiInput>,
    #[cfg(feature = "midi")]
    midi_in_filter: Option<String>,
    #[cfg(feature = "midi")]
    midi_out: Option<cadence_engine::midi::MidiOutput>,
    #[cfg(feature = "midi")]
    midi_out_filter: Option<String>,
    recovery: RecoverySync,
}

impl GuiOutcomeHooks {
    #[cfg(feature = "midi")]
    fn active_protocol(app: &App) -> FeedbackProtocol {
        MidiProfile::by_id(&app.config().midi_profile).feedback
    }

    #[cfg(feature = "midi")]
    fn sync_midi_ports(&mut self, app: &mut App) {
        if self.midi_in_filter != app.config().midi_in_port {
            self.midi_in = None;
            self.midi_in_filter = app.config().midi_in_port.clone();
            if let Some(filter) = &self.midi_in_filter {
                match cadence_engine::midi::connect(filter) {
                    Ok(conn) => {
                        app.set_status(format!("MIDI IN connected: {}", conn.port));
                        self.midi_in = Some(conn);
                    }
                    Err(err) => {
                        app.set_status(format!("MIDI IN error: {err:#}"));
                    }
                }
            } else {
                app.set_status("MIDI IN disconnected");
            }
        }

        if self.midi_out_filter != app.config().midi_out_port {
            let proto = Self::active_protocol(app);
            if let Some(old_out) = &mut self.midi_out {
                old_out.send_feedback(proto, &[MidiFeedback::InitDawMode(false)]);
            }
            self.midi_out = None;
            self.midi_out_filter = app.config().midi_out_port.clone();
            if let Some(filter) = &self.midi_out_filter {
                match cadence_engine::midi::connect_output(filter) {
                    Ok(mut conn) => {
                        conn.send_feedback(proto, &[MidiFeedback::InitDawMode(true)]);
                        app.set_status(format!("MIDI OUT connected: {}", conn.port));
                        self.midi_out = Some(conn);
                    }
                    Err(err) => {
                        app.set_status(format!("MIDI OUT error: {err:#}"));
                    }
                }
            } else {
                app.set_status("MIDI OUT disconnected");
            }
        }
    }

    #[cfg(not(feature = "midi"))]
    fn sync_midi_ports(&mut self, _app: &mut App) {}
}

impl OutcomeHooks for GuiOutcomeHooks {
    fn on_midi_feedback(&mut self, app: &App) {
        #[cfg(feature = "midi")]
        if let Some(out) = &mut self.midi_out {
            let proto = Self::active_protocol(app);
            out.send_feedback(
                proto,
                &[
                    MidiFeedback::TransportLed {
                        kind: TransportLedKind::Play,
                        active: app.transport().playing,
                    },
                    MidiFeedback::TransportLed {
                        kind: TransportLedKind::Record,
                        active: app.transport().record_armed,
                    },
                ],
            );
        }
        #[cfg(not(feature = "midi"))]
        let _ = app;
    }

    fn on_state_synced(&mut self, app: &App) {
        self.recovery.sync(app);
    }
}

struct GuiHostBridge<'a> {
    engine: &'a mut AudioRuntime,
    session: HostSession,
    telemetry_ctx: TelemetrySnapshot,
    hooks: GuiOutcomeHooks,
    last_device_poll: Instant,
    device_poll_interval: Duration,
    last_device_change_notice: Option<String>,
}

impl GuiHostBridge<'_> {
    fn handle_device_change(&mut self, app: &mut App, change: AudioDeviceChange) -> bool {
        let was_playing = app.transport().playing;
        let active_req = self.engine.active_request().clone();
        let primary_req = match &change {
            AudioDeviceChange::DeviceLost { .. } if active_req.output_device.is_some() => {
                AudioStreamRequest {
                    output_device: None,
                    ..active_req.clone()
                }
            }
            _ => active_req.clone(),
        };
        let mut result =
            self.session
                .runtime_state
                .reconfigure_stream(app, self.engine, primary_req.clone());
        if result.is_err() && primary_req.output_device.is_some() {
            let fallback = AudioStreamRequest {
                output_device: None,
                ..primary_req
            };
            result = self
                .session
                .runtime_state
                .reconfigure_stream(app, self.engine, fallback);
        }
        self.telemetry_ctx.sync_from_app(app);
        match result {
            Ok(()) => {
                self.device_poll_interval = AUDIO_HOTPLUG_POLL_INTERVAL;
                self.last_device_change_notice = None;
                app.set_status(if was_playing {
                    format!("{} · paused safely", change.summary())
                } else {
                    change.summary()
                });
                true
            }
            Err(err) => {
                self.device_poll_interval =
                    (self.device_poll_interval.saturating_mul(2)).min(MAX_HOTPLUG_BACKOFF);
                let notice = format!("{} ({err:#})", change.summary());
                if self.last_device_change_notice.as_deref() != Some(notice.as_str()) {
                    app.set_status(notice.clone());
                    self.last_device_change_notice = Some(notice);
                    true
                } else {
                    false
                }
            }
        }
    }
}

impl HostBridge for GuiHostBridge<'_> {
    fn telemetry(&self) -> AudioTelemetry {
        let snap = self.engine.snapshot();
        project_telemetry_from_snapshot(
            &self.telemetry_ctx,
            &snap,
            self.session.runtime_state.cached_plan(),
            self.session.runtime_state.active_audition_plan(),
        )
    }

    fn apply_outcome(&mut self, app: &mut App, outcome: &AppOutcome) -> Result<()> {
        if std::env::var_os("CADENCE_NO_FILE_DIALOG").is_none() {
            let slug = |title: &str| {
                let raw = title
                    .trim()
                    .replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "-")
                    .to_ascii_lowercase();
                if raw.is_empty() {
                    "untitled".to_string()
                } else {
                    raw
                }
            };
            for cmd in &outcome.commands {
                let follow_up: Option<AppOutcome> = match cmd {
                    HostCommand::PromptOpenProject => {
                        if let Some(chosen) = pick_open_project_dialog() {
                            let is_native = chosen.is_dir()
                                || chosen
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .is_some_and(|ext| {
                                        ext.eq_ignore_ascii_case("json")
                                            || ext.eq_ignore_ascii_case("cadence")
                                            || ext.eq_ignore_ascii_case(
                                                cadence_core::bundle::BUNDLE_EXTENSION,
                                            )
                                    });
                            let action = if is_native {
                                ConfirmAction::LoadProject { path: chosen }
                            } else {
                                ConfirmAction::ImportExternal { path: chosen }
                            };
                            Some(app.request_destructive(action))
                        } else {
                            app.set_status("Open cancelled");
                            None
                        }
                    }
                    HostCommand::PromptSaveProject | HostCommand::PromptSaveProjectAs => {
                        let default_name =
                            format!("{}.cadence.json", slug(&app.project().meta.title));
                        if let Some(chosen) = pick_save_project_dialog(&default_name) {
                            Some(app.apply(Action::Save { path: Some(chosen) })?)
                        } else {
                            app.set_status("Save cancelled");
                            None
                        }
                    }
                    HostCommand::PromptExportWav { stems } => {
                        let default_name = format!("{}.wav", slug(&app.project().meta.title));
                        if let Some(chosen) = pick_export_wav_dialog(&default_name) {
                            Some(app.apply(Action::Export {
                                path: chosen,
                                bars: None,
                                stems: *stems,
                            })?)
                        } else {
                            app.set_status("Export cancelled");
                            None
                        }
                    }
                    HostCommand::PromptImportExternal => {
                        if let Some(chosen) = pick_import_external_dialog() {
                            Some(app.request_destructive(ConfirmAction::ImportExternal {
                                path: chosen,
                            }))
                        } else {
                            app.set_status("Import cancelled");
                            None
                        }
                    }
                    HostCommand::PromptPickFolder => {
                        if let Some(chosen) = pick_bundle_dir_dialog() {
                            Some(app.apply(Action::SaveBundle { dir: chosen })?)
                        } else {
                            app.set_status("Bundle folder selection cancelled");
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(next_out) = follow_up {
                    self.hooks.sync_midi_ports(app);
                    let res = self.session.runtime_state.apply_outcome(
                        app,
                        Some(self.engine),
                        &next_out,
                        &mut self.hooks,
                    );
                    self.telemetry_ctx.sync_from_app(app);
                    return res;
                }
            }
        }

        if outcome
            .commands
            .iter()
            .any(|c| matches!(c, HostCommand::ReconfigureAudioStream(_)))
        {
            self.device_poll_interval = AUDIO_HOTPLUG_POLL_INTERVAL;
            self.last_device_poll = Instant::now();
            self.last_device_change_notice = None;
        }
        self.hooks.sync_midi_ports(app);
        let res = self.session.runtime_state.apply_outcome(
            app,
            Some(self.engine),
            outcome,
            &mut self.hooks,
        );
        self.telemetry_ctx.sync_from_app(app);
        res
    }

    fn poll_midi(&mut self) -> Vec<MidiMessage> {
        #[cfg(feature = "midi")]
        if let Some(input) = &self.hooks.midi_in {
            return input.drain();
        }
        Vec::new()
    }

    fn set_wake_callback(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Some(ctl) = &self.session.ctl {
            ctl.set_wake(wake);
        }
    }

    fn poll_host(
        &mut self,
        app: &mut App,
        capture: Option<&mut dyn FrameCapture>,
    ) -> HostPollResult {
        struct LiveCapture<'a> {
            capture: Option<&'a mut dyn FrameCapture>,
        }
        impl ScreenshotCapture for LiveCapture<'_> {
            fn capture(
                &mut self,
                app_ref: &App,
                telemetry: &AudioTelemetry,
                out_path: &Path,
                width: Option<u32>,
                height: Option<u32>,
            ) -> Result<CapturedScreenshot> {
                let view = app_ref.workspace_view(telemetry);
                let cap = self
                    .capture
                    .as_deref_mut()
                    .ok_or_else(|| anyhow::anyhow!("Live GPU window is not initialized yet"))?;
                let captured = cap.capture_png(&view, out_path, width, height)?;
                Ok(CapturedScreenshot {
                    path: out_path.to_path_buf(),
                    width: captured.width,
                    height: captured.height,
                    scale: captured.scale,
                })
            }
        }

        let mut redraw = false;
        let mut quit = false;

        match self
            .session
            .runtime_state
            .observe_live_engine(app, self.engine, &mut self.hooks)
        {
            Ok(changed) => redraw |= changed,
            Err(err) => {
                app.set_status(format!("Audio: {err:#}"));
                redraw = true;
            }
        }

        if let Some(ctl) = &self.session.ctl {
            let mut live_capture = LiveCapture { capture };
            let summary = ctl.poll_and_dispatch(
                app,
                self.engine,
                &mut self.session.runtime_state,
                &mut self.hooks,
                Some(&mut live_capture),
            );
            redraw |= summary.mutated;
            quit |= summary.quit;
        }

        if (!self.session.runtime_state.recorder.is_active() || self.engine.is_failed())
            && self.last_device_poll.elapsed() >= self.device_poll_interval
        {
            self.last_device_poll = Instant::now();
            if let Some(change) = self.engine.detect_device_change() {
                redraw |= self.handle_device_change(app, change);
            } else {
                self.device_poll_interval = AUDIO_HOTPLUG_POLL_INTERVAL;
                self.last_device_change_notice = None;
            }
        }

        self.telemetry_ctx.sync_from_app(app);
        HostPollResult { redraw, quit }
    }
}

/// Launch the interactive GPU window bridged onto `engine`, MIDI ports, crash-recovery,
/// `.take.jsonl` recording, and optional `--ctl` control socket.
pub fn run_gui(
    app: &mut App,
    engine: &mut AudioRuntime,
    midi_in: Option<&str>,
    midi_out: Option<&str>,
    session: Option<SessionDir>,
    record_take: Option<&Path>,
    ctl: Option<CtlServer>,
) -> Result<()> {
    let host_session = HostSession::new(session, FilterGrooveCatalog::empty(), None, ctl);
    run_gui_with_session(app, engine, midi_in, midi_out, record_take, host_session)
}

/// Launch the interactive GPU window using a pre-constructed [`HostSession`] carrying
/// explicit `FilterGrooveCatalog`, `InstanceLock`, `RecoverySync`, and optional `CtlServer`.
pub fn run_gui_with_session(
    app: &mut App,
    engine: &mut AudioRuntime,
    midi_in: Option<&str>,
    midi_out: Option<&str>,
    record_take: Option<&Path>,
    mut host_session: HostSession,
) -> Result<()> {
    #[cfg(feature = "midi")]
    let (midi_in_conn, midi_in_filter, midi_out_conn, midi_out_filter) = {
        let in_conn = if let Some(filter) = midi_in {
            let input = cadence_engine::midi::connect(filter)?;
            app.set_status(format!("MIDI IN: {}", input.port));
            Some((input, filter.to_owned()))
        } else if let Some(saved) = app.config().midi_in_port.clone() {
            cadence_engine::midi::connect(&saved)
                .ok()
                .map(|input| (input, saved))
        } else {
            None
        };

        let proto = GuiOutcomeHooks::active_protocol(app);
        let out_conn = if let Some(filter) = midi_out {
            let mut output = cadence_engine::midi::connect_output(filter)?;
            output.send_feedback(proto, &[MidiFeedback::InitDawMode(true)]);
            Some((output, filter.to_owned()))
        } else if let Some(saved) = app.config().midi_out_port.clone() {
            cadence_engine::midi::connect_output(&saved)
                .ok()
                .map(|mut output| {
                    output.send_feedback(proto, &[MidiFeedback::InitDawMode(true)]);
                    (output, saved)
                })
        } else if let Some(filter) =
            midi_in.or_else(|| in_conn.as_ref().map(|(c, _)| c.port.as_str()))
        {
            cadence_engine::midi::connect_output(filter)
                .ok()
                .map(|mut output| {
                    output.send_feedback(proto, &[MidiFeedback::InitDawMode(true)]);
                    (output, filter.to_owned())
                })
        } else {
            None
        };

        let (mi, mf) = match in_conn {
            Some((c, f)) => (Some(c), Some(f)),
            None => (None, app.config().midi_in_port.clone()),
        };
        let (mo, mof) = match out_conn {
            Some((c, f)) => (Some(c), Some(f)),
            None => (None, app.config().midi_out_port.clone()),
        };
        (mi, mf, mo, mof)
    };
    #[cfg(not(feature = "midi"))]
    if midi_in.is_some() || midi_out.is_some() {
        anyhow::bail!("This build has no MIDI support; build with the midi feature");
    }

    let _ = host_session
        .runtime_state
        .ensure_plan(app, engine.sample_rate().max(8_000));
    if let Some(take_path) = record_take {
        host_session.start_take(take_path.to_path_buf(), app)?;
    }

    let recovery_dir = host_session.recovery.session_dir().cloned();
    let hooks = GuiOutcomeHooks {
        #[cfg(feature = "midi")]
        midi_in: midi_in_conn,
        #[cfg(feature = "midi")]
        midi_in_filter,
        #[cfg(feature = "midi")]
        midi_out: midi_out_conn,
        #[cfg(feature = "midi")]
        midi_out_filter,
        recovery: RecoverySync::new(recovery_dir),
    };

    let mut bridge = GuiHostBridge {
        telemetry_ctx: TelemetrySnapshot::from_app(app),
        engine,
        session: host_session,
        hooks,
        last_device_poll: Instant::now(),
        device_poll_interval: AUDIO_HOTPLUG_POLL_INTERVAL,
        last_device_change_notice: None,
    };
    let options = GuiOptions {
        title: format!("Cadence — {}", app.project().meta.title),
    };
    let gui_res = cadence_gui::run_gui(app, &mut bridge, &options);
    if let Err(err) = gui_res {
        bridge.session.record_error(err);
    }

    #[cfg(feature = "midi")]
    if let Some(out) = &mut bridge.hooks.midi_out {
        out.send_feedback(
            GuiOutcomeHooks::active_protocol(app),
            &[MidiFeedback::InitDawMode(false)],
        );
    }
    bridge.session.shutdown(app, Some(bridge.engine))
}

/// Native OS Save Project dialog (`rfd`).
pub fn pick_save_project_dialog(default_name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Save Cadence Project As")
        .set_file_name(default_name)
        .add_filter("Cadence Project", &["json"])
        .save_file()
}

/// Native OS Open Project / Bundle / ReBirth `.rbs` dialog (`rfd`).
pub fn pick_open_project_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Open Cadence Project, Bundle, Preset, or ReBirth .rbs")
        .add_filter("Cadence / ReBirth", &["json", "cadpkg", "cadpreset", "rbs"])
        .pick_file()
}

/// Native OS Portable Bundle folder picker (`rfd`).
pub fn pick_bundle_dir_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Choose Folder for Portable Project Bundle")
        .pick_folder()
}

/// Native OS Audio Sample picker (`rfd`).
pub fn pick_sample_file_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Select Audio Sample")
        .add_filter("Audio Files", &["wav", "aif", "aiff", "flac", "ogg", "mp3"])
        .pick_file()
}

/// Native OS Stereo WAV Export dialog (`rfd`).
pub fn pick_export_wav_dialog(default_name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Export Stereo WAV")
        .set_file_name(default_name)
        .add_filter("WAV Audio", &["wav"])
        .save_file()
}

/// Native OS External Song Import dialog (`rfd`).
pub fn pick_import_external_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Import External Song")
        .add_filter("External Songs", &["rbs", "mid", "midi"])
        .pick_file()
}
