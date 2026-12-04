//! Interactive GPU host bridge connecting `AudioRuntime`, bi-directional MIDI I/O,
//! native `rfd` file dialogs, `.take.jsonl` recording, and optional live `--ctl`
//! Unix control socket to `cadence-gui`.

use super::protocol::{CapturedScreenshot, ScreenshotCapture};
use super::session::HostSession;
use super::{
    project_telemetry_from_snapshot, slugify_filename, OutcomeHooks, RecoverySync,
    TelemetrySnapshot,
};
use anyhow::Result;
use cadence_app::view::AudioTelemetry;
use cadence_app::{Action, App, AppOutcome, ConfirmAction, HostCommand};
use cadence_core::bundle::BUNDLE_EXTENSION;
use cadence_core::filter_patterns::{is_filter_groove_bank_path, FilterGrooveCatalog};
use cadence_core::graph::{load_preset, InPort, NodeBody, NodeId, SubgraphPreset};
#[cfg(feature = "midi")]
use cadence_core::midi_map::{FeedbackProtocol, MidiFeedback, MidiProfile, TransportLedKind};
use cadence_core::runtime::{AudioStreamRequest, MidiMessage, MIN_AUDIO_SAMPLE_RATE_HZ};
use cadence_core::store::is_native_project_path;
use cadence_engine::audio::{AudioDeviceChange, AudioRuntime};
use cadence_gui::{FrameCapture, GuiOptions, HostBridge, HostPollResult};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const AUDIO_HOTPLUG_POLL_INTERVAL: Duration = Duration::from_millis(1500);
const MAX_HOTPLUG_BACKOFF: Duration = Duration::from_secs(10);
const NATIVE_OPEN_EXTENSIONS: &[&str] = &["json", "cadence", BUNDLE_EXTENSION, "cadpreset"];
const SUPPORTED_EXTERNAL_EXTENSIONS: &[&str] = &[];

#[derive(Default)]
struct GuiMidiPorts {
    #[cfg(feature = "midi")]
    midi_in: Option<cadence_engine::midi::MidiInput>,
    #[cfg(feature = "midi")]
    midi_in_filter: Option<String>,
    #[cfg(feature = "midi")]
    midi_out: Option<cadence_engine::midi::MidiOutput>,
    #[cfg(feature = "midi")]
    midi_out_filter: Option<String>,
}

impl GuiMidiPorts {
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

struct GuiHooks<'a> {
    midi: &'a mut GuiMidiPorts,
    recovery: &'a mut RecoverySync,
}

impl OutcomeHooks for GuiHooks<'_> {
    fn on_midi_feedback(&mut self, app: &App) {
        #[cfg(feature = "midi")]
        if let Some(out) = &mut self.midi.midi_out {
            let proto = GuiMidiPorts::active_protocol(app);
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
        let _ = (&mut self.midi, app);
    }

    fn on_state_synced(&mut self, app: &App) {
        self.recovery.sync(app);
    }
}

fn infer_preset_attach_target(app: &App, preset: &SubgraphPreset) -> Option<(NodeId, InPort)> {
    if preset.terminal_audio_outputs().is_empty() {
        return None;
    }
    let project = app.project();
    let focused_bus = app.nav().focus.as_node().filter(|&nid| {
        matches!(
            project.graph.node(nid).map(|n| &n.body),
            Some(NodeBody::Bus(_))
        )
    });
    focused_bus
        .or_else(|| project.graph.master_bus_id())
        .map(|bus_id| (bus_id, InPort::AudioIn))
}

/// Route a path selected in `PromptOpenProject` cleanly across:
/// - `filter_grooves.json` / `*-grooves.json` banks (`FilterGrooveCatalog::load_file`)
/// - `.cadpreset` subgraph presets (`Action::InsertPreset`)
/// - native Cadence projects & `.cadpkg` bundles (`ConfirmAction::LoadProject`)
/// - external song files (`ConfirmAction::ImportExternal`)
pub(crate) fn apply_open_dialog_selection(
    app: &mut App,
    session: &mut HostSession,
    chosen: PathBuf,
) -> Option<AppOutcome> {
    if is_filter_groove_bank_path(&chosen) {
        match FilterGrooveCatalog::load_file(&chosen) {
            Ok(catalog) => {
                let count = catalog.len();
                session.runtime_state.replace_filter_grooves(catalog);
                app.set_status(format!(
                    "Loaded {count} filter groove(s) from {}",
                    chosen.display()
                ));
                Some(AppOutcome {
                    revision: app.revision(),
                    dirty: app.dirty(),
                    non_param_mutation: true,
                    ..AppOutcome::default()
                })
            }
            Err(err) => {
                app.set_status(format!("Filter groove load failed: {err:#}"));
                None
            }
        }
    } else if chosen
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cadpreset"))
    {
        match load_preset(&chosen) {
            Ok(preset) => {
                let attach_to = infer_preset_attach_target(app, &preset);
                match app.apply(Action::InsertPreset { preset, attach_to }) {
                    Ok(out) => Some(out),
                    Err(err) => {
                        app.set_status(format!("Preset insert failed: {err:#}"));
                        None
                    }
                }
            }
            Err(err) => {
                app.set_status(format!("Preset load failed: {err:#}"));
                None
            }
        }
    } else if is_native_project_path(&chosen) {
        Some(app.request_destructive(ConfirmAction::LoadProject { path: chosen }))
    } else {
        Some(app.request_destructive(ConfirmAction::ImportExternal { path: chosen }))
    }
}

pub(crate) fn open_dialog_extensions() -> Vec<&'static str> {
    let mut exts =
        Vec::with_capacity(NATIVE_OPEN_EXTENSIONS.len() + SUPPORTED_EXTERNAL_EXTENSIONS.len());
    exts.extend_from_slice(NATIVE_OPEN_EXTENSIONS);
    exts.extend_from_slice(SUPPORTED_EXTERNAL_EXTENSIONS);
    exts
}

struct GuiHostBridge<'a> {
    engine: &'a mut AudioRuntime,
    session: HostSession,
    telemetry_ctx: TelemetrySnapshot,
    midi: GuiMidiPorts,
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
            for cmd in &outcome.commands {
                let follow_up: Option<AppOutcome> = match cmd {
                    HostCommand::PromptOpenProject => {
                        if let Some(chosen) = pick_open_project_dialog() {
                            apply_open_dialog_selection(app, &mut self.session, chosen)
                        } else {
                            app.set_status("Open cancelled");
                            None
                        }
                    }
                    HostCommand::PromptSaveProject | HostCommand::PromptSaveProjectAs => {
                        let default_name = format!(
                            "{}.cadence.json",
                            slugify_filename(&app.project().meta.title, "untitled", true)
                        );
                        if let Some(chosen) = pick_save_project_dialog(&default_name) {
                            Some(app.apply(Action::Save { path: Some(chosen) })?)
                        } else {
                            app.set_status("Save cancelled");
                            None
                        }
                    }
                    HostCommand::PromptExportWav { stems } => {
                        let default_name = format!(
                            "{}.wav",
                            slugify_filename(&app.project().meta.title, "untitled", true)
                        );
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
                        if SUPPORTED_EXTERNAL_EXTENSIONS.is_empty() {
                            app.set_status(
                                "External song format importers are not enabled in this standalone build",
                            );
                            None
                        } else if let Some(chosen) = pick_import_external_dialog() {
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
                    self.midi.sync_midi_ports(app);
                    let mut hooks = GuiHooks {
                        midi: &mut self.midi,
                        recovery: &mut self.session.recovery,
                    };
                    let res = self.session.runtime_state.apply_outcome(
                        app,
                        Some(self.engine),
                        &next_out,
                        &mut hooks,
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
        self.midi.sync_midi_ports(app);
        let mut hooks = GuiHooks {
            midi: &mut self.midi,
            recovery: &mut self.session.recovery,
        };
        let res =
            self.session
                .runtime_state
                .apply_outcome(app, Some(self.engine), outcome, &mut hooks);
        self.telemetry_ctx.sync_from_app(app);
        res
    }

    fn poll_midi(&mut self) -> Vec<MidiMessage> {
        #[cfg(feature = "midi")]
        if let Some(input) = &self.midi.midi_in {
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

            fn dispatch_pointer(
                &mut self,
                app_mut: &mut App,
                telemetry: &AudioTelemetry,
                gesture: cadence_gui::SyntheticPointerGesture,
            ) -> Option<cadence_gui::PointerDispatchResult> {
                self.capture
                    .as_deref_mut()?
                    .dispatch_pointer(app_mut, telemetry, gesture)
            }
        }

        let mut redraw = false;
        let mut quit = false;

        {
            let mut hooks = GuiHooks {
                midi: &mut self.midi,
                recovery: &mut self.session.recovery,
            };
            match self
                .session
                .runtime_state
                .observe_live_engine(app, self.engine, &mut hooks)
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
                    &mut hooks,
                    Some(&mut live_capture),
                );
                redraw |= summary.mutated;
                quit |= summary.quit;
            }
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

/// Launch the interactive GPU window bridged onto `engine`, MIDI ports, and a
/// cohesive [`HostSession`] carrying explicit `FilterGrooveCatalog`, `InstanceLock`,
/// `RecoverySync`, and optional `--ctl` `CtlServer`.
pub fn run_gui(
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

        let proto = GuiMidiPorts::active_protocol(app);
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
        .ensure_plan(app, engine.sample_rate().max(MIN_AUDIO_SAMPLE_RATE_HZ));
    if let Some(take_path) = record_take {
        host_session.start_take(take_path.to_path_buf(), app)?;
    }

    let midi = GuiMidiPorts {
        #[cfg(feature = "midi")]
        midi_in: midi_in_conn,
        #[cfg(feature = "midi")]
        midi_in_filter,
        #[cfg(feature = "midi")]
        midi_out: midi_out_conn,
        #[cfg(feature = "midi")]
        midi_out_filter,
    };

    let mut bridge = GuiHostBridge {
        telemetry_ctx: TelemetrySnapshot::from_app(app),
        engine,
        session: host_session,
        midi,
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
    if let Some(out) = &mut bridge.midi.midi_out {
        out.send_feedback(
            GuiMidiPorts::active_protocol(app),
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
        .add_filter("Cadence Project", &["json", "cadence"])
        .save_file()
}

/// Native OS Open Project / Bundle / Preset / Groove Bank dialog (`rfd`).
pub fn pick_open_project_dialog() -> Option<PathBuf> {
    let exts = open_dialog_extensions();
    rfd::FileDialog::new()
        .set_title("Open Cadence Project, Bundle, Preset, or Groove Bank")
        .add_filter("Cadence Documents", &exts)
        .pick_file()
}

/// Native OS Portable Bundle folder picker (`rfd`).
pub fn pick_bundle_dir_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Choose Folder for Portable Project Bundle")
        .pick_folder()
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
///
/// Returns `None` without advertising disabled extensions when no external song
/// format importers are enabled in this build.
pub fn pick_import_external_dialog() -> Option<PathBuf> {
    if SUPPORTED_EXTERNAL_EXTENSIONS.is_empty() {
        return None;
    }
    rfd::FileDialog::new()
        .set_title("Import External Song")
        .add_filter("External Songs", SUPPORTED_EXTERNAL_EXTENSIONS)
        .pick_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::CoreHostIo;
    use cadence_core::filter_patterns::FilterEnvPreset;
    use cadence_core::graph::{save_preset, OutPort, ProjectGraph, SUBGRAPH_PRESET_VERSION};
    use cadence_core::rack::VcoModule;

    #[test]
    fn open_dialog_routes_cadpreset_groove_bank_and_native_projects_cleanly() {
        assert_eq!(
            open_dialog_extensions(),
            vec!["json", "cadence", BUNDLE_EXTENSION, "cadpreset"]
        );
        assert!(pick_import_external_dialog().is_none());

        let dir = tempfile::tempdir().unwrap();
        let mut app = App::from_project(
            cadence_core::graph::Project::new("Dialog Route Test"),
            Arc::new(CoreHostIo),
        );
        let mut session = HostSession::headless(FilterGrooveCatalog::empty());

        // 1. `.cadpreset` inserts into the live graph instead of misrouting to `ImportExternal`.
        let mut preset_graph = ProjectGraph::new();
        let vco = preset_graph
            .insert_node("Preset VCO", NodeBody::Vco(VcoModule::default()))
            .unwrap();
        let preset = SubgraphPreset {
            version: SUBGRAPH_PRESET_VERSION,
            name: "Warm VCO".into(),
            category: Some("Synth".into()),
            graph: preset_graph,
            entry_port: Some((vco, InPort::Events)),
            exit_port: Some((vco, OutPort::Out)),
        };
        let preset_path = dir.path().join("warm-vco.cadpreset");
        save_preset(&preset_path, &preset).unwrap();

        let nodes_before = app.project().graph.nodes().len();
        let out_preset = apply_open_dialog_selection(&mut app, &mut session, preset_path)
            .expect("cadpreset selection produces InsertPreset outcome");
        assert!(out_preset.created_node.is_some());
        assert_eq!(app.project().graph.nodes().len(), nodes_before + 1);

        // 2. `*-grooves.json` / `filter_grooves.json` loads into `HostSession` without misrouting to `LoadProject`.
        let groove_path = dir.path().join("acid-grooves.json");
        FilterGrooveCatalog::save_file(&groove_path, &[FilterEnvPreset::neutral(1)]).unwrap();
        let out_groove = apply_open_dialog_selection(&mut app, &mut session, groove_path)
            .expect("groove bank selection triggers recompile outcome");
        assert!(out_groove.non_param_mutation);
        assert!(
            app.status()
                .is_some_and(|s| s.contains("Loaded 1 filter groove(s)")),
            "expected groove load status, got {:?}",
            app.status()
        );
        assert!(session
            .runtime_state
            .compile_context()
            .filter_grooves
            .is_some());
    }
}
