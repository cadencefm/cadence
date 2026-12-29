//! Host bridge connecting `AudioRuntime`, bi-directional MIDI I/O, and optional
//! live `--ctl` control socket to `cadence-gui` through the single authoritative
//! [`apply_outcome_with_hooks`] dispatcher.
use super::ctl::CtlServer;
use super::protocol::{
    dispatch_pointer_on_frame, CapturedScreenshot, PointerDispatchResult, PointerRequest,
    ScreenshotCapture, DEFAULT_SCREENSHOT_HEIGHT, DEFAULT_SCREENSHOT_WIDTH,
};
use super::{apply_outcome_with_hooks, HostRecorder, OutcomeHooks, RecoverySync};
use anyhow::Result;
use cadence_app::{App, FileDialogRequest, Outcome, RackNoteOff, RecordingHostCommand};
#[cfg(feature = "midi")]
use cadence_app::{MidiConnectRequest, MidiPort};
use cadence_core::runtime::{AudioSnapshot, AudioStreamRequest, MidiInputEvent};
#[cfg(feature = "midi")]
use cadence_core::{midi_map::MidiFeedback, runtime::MidiPortScan};
use cadence_engine::audio::{
    probe_audio_device_change, AudioDeviceChange, AudioHotplugProbeSpec, AudioRuntime,
};
#[cfg(feature = "midi")]
use cadence_engine::midi::{MidiPortScanner, MidiPortWatch, ReceivedMidi};
use cadence_gui::{FrameCapture, GuiOptions, HostBridge, HostPollResult};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const DEVICE_POLL_INTERVAL: Duration = Duration::from_millis(1500);
/// A controller that goes and comes back between two looks seems never to have left, and nothing
/// lights it again. This is quicker than a hand can unplug one and plug it back in.
#[cfg(feature = "midi")]
const MIDI_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// A held note sounds on after its controller is unplugged until a scan finds it gone.
#[cfg(feature = "midi")]
const HELD_NOTE_POLL_INTERVAL: Duration = Duration::from_millis(100);
const MAX_HOTPLUG_BACKOFF: Duration = Duration::from_secs(10);

struct HotplugProbeWorker<S, R> {
    req_tx: Option<mpsc::SyncSender<S>>,
    res_rx: Option<mpsc::Receiver<R>>,
    pending: bool,
    thread: Option<JoinHandle<()>>,
}

impl<S: Send + 'static, R: Send + 'static> HotplugProbeWorker<S, R> {
    fn spawn(name: &str, mut probe: impl FnMut(S) -> R + Send + 'static) -> Result<Self> {
        let (req_tx, req_rx) = mpsc::sync_channel::<S>(1);
        let (res_tx, res_rx) = mpsc::sync_channel::<R>(1);
        let thread = thread::Builder::new().name(name.into()).spawn(move || {
            while let Ok(spec) = req_rx.recv() {
                let change = probe(spec);
                if res_tx.send(change).is_err() {
                    break;
                }
            }
        })?;
        Ok(Self {
            req_tx: Some(req_tx),
            res_rx: Some(res_rx),
            pending: false,
            thread: Some(thread),
        })
    }

    fn is_pending(&self) -> bool {
        self.pending
    }

    fn request(&mut self, spec: S) {
        if !self.pending
            && self
                .req_tx
                .as_ref()
                .is_some_and(|tx| tx.try_send(spec).is_ok())
        {
            self.pending = true;
        }
    }

    fn poll_result(&mut self) -> Option<R> {
        match self.res_rx.as_ref()?.try_recv() {
            Ok(res) => {
                self.pending = false;
                Some(res)
            }
            Err(_) => None,
        }
    }
}

impl<S, R> Drop for HotplugProbeWorker<S, R> {
    fn drop(&mut self) {
        self.req_tx.take();
        self.res_rx.take();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(feature = "midi")]
struct MidiInventory {
    inputs: MidiPortScan,
    outputs: MidiPortScan,
}

#[cfg(feature = "midi")]
impl MidiInventory {
    fn probe(scanner: &mut MidiPortScanner, watch: &MidiPortWatch) -> Result<Self> {
        Ok(Self {
            inputs: scanner.inputs(watch)?,
            outputs: scanner.outputs(watch)?,
        })
    }
}

#[cfg(feature = "midi")]
struct RetiringInput {
    events: Vec<MidiInputEvent>,
    request: MidiConnectRequest,
}

struct GuiOutcomeHooks {
    #[cfg(feature = "midi")]
    last_midi_change: Instant,

    #[cfg(feature = "midi")]
    midi_in: Option<cadence_engine::midi::MidiInput>,
    #[cfg(feature = "midi")]
    retiring: Option<RetiringInput>,
    #[cfg(feature = "midi")]
    midi_out: Option<cadence_engine::midi::MidiOutput>,
    recovery: RecoverySync,
    recorder: HostRecorder,
}

impl GuiOutcomeHooks {
    #[cfg(feature = "midi")]
    fn midi_watch(&self) -> MidiPortWatch {
        MidiPortWatch::new(self.midi_in.as_ref(), self.midi_out.as_ref())
    }

    #[cfg(feature = "midi")]
    fn refresh_midi(
        &mut self,
        app: &mut App,
        inventory: MidiInventory,
    ) -> Option<MidiConnectRequest> {
        let changed = inventory.inputs.names != app.midi().input_ports()
            || inventory.outputs.names != app.midi().output_ports();
        // Capture reconciles every successful scan, including a replacement with
        // the same display name and a retry after a transient connection failure.
        let request = app.observe_midi_ports(inventory.inputs, inventory.outputs);
        (changed || !request.is_empty()).then_some(request)
    }

    #[cfg(feature = "midi")]
    fn sync_midi_out_error(&self, app: &mut App) -> bool {
        // Without a connection, the error says why there is none.
        let Some(output) = &self.midi_out else {
            return false;
        };
        let next = output.last_error().map(str::to_owned);
        if app.devices().midi_out_error != next {
            app.set_midi_out_error(next);
            true
        } else {
            false
        }
    }

    #[cfg(not(feature = "midi"))]
    fn sync_midi_out_error(&self, _app: &mut App) -> bool {
        false
    }

    /// Switch the controller's display and lights on, and show it where everything stands.
    #[cfg(feature = "midi")]
    fn greet_controller(&mut self, app: &mut App) {
        if let Some(output) = &mut self.midi_out {
            let sync = app.force_midi_feedback_sync();
            output.send_feedback(app.active_midi_feedback_protocol(), &sync);
            self.sync_midi_out_error(app);
        }
    }

    /// Greet a controller again once it starts listening. One that has just been plugged in
    /// misses the greeting it gets on connecting.
    #[cfg(feature = "midi")]
    fn greet_started_controller(&mut self, app: &mut App) {
        let protocol = app.active_midi_feedback_protocol();
        if self
            .midi_out
            .as_mut()
            .is_some_and(|output| output.has_started(protocol))
        {
            self.greet_controller(app);
        }
    }

    #[cfg(feature = "midi")]
    fn apply_midi_ports(&mut self, app: &mut App, req: &MidiConnectRequest) -> Vec<RackNoteOff> {
        self.last_midi_change = Instant::now();
        if let Some(pending) = &mut self.retiring {
            pending.request.merge(req.clone());
            return Vec::new();
        }
        if req.input.is_some() {
            if let Some(previous) = self.midi_in.take() {
                let events: Vec<MidiInputEvent> = previous
                    .close_and_drain()
                    .into_iter()
                    .map(ReceivedMidi::without_time)
                    .collect();
                if !events.is_empty() {
                    self.retiring = Some(RetiringInput {
                        events,
                        request: req.clone(),
                    });
                    return Vec::new();
                }
            }
        }
        let mut released = Vec::new();
        if let Some(target) = &req.input {
            let state = match target {
                MidiPort::Off => {
                    app.set_status("MIDI IN disconnected");
                    MidiPort::Off
                }
                MidiPort::Missing(name) => {
                    app.set_status(format!("MIDI IN unplugged · {name}"));
                    target.clone()
                }
                MidiPort::Connected(name) => match cadence_engine::midi::connect_exact(name) {
                    Ok(conn) => {
                        app.set_status(format!("MIDI IN connected · {name}"));
                        self.midi_in = Some(conn);
                        target.clone()
                    }
                    Err(err) => {
                        app.set_status(format!("MIDI IN error: {err:#}"));
                        MidiPort::Missing(name.clone())
                    }
                },
            };
            released = app.replace_midi_input(state);
        }
        if let Some(target) = &req.output {
            if let Some(old) = self
                .midi_out
                .as_mut()
                .filter(|_| !matches!(target, MidiPort::Missing(_)))
            {
                old.send_feedback(
                    app.active_midi_feedback_protocol(),
                    &[MidiFeedback::InitDawMode(false)],
                );
            }
            self.midi_out = None;
            app.set_midi_out_error(None);
            let state = match target {
                MidiPort::Off => {
                    app.set_status("MIDI OUT disconnected");
                    MidiPort::Off
                }
                MidiPort::Missing(name) => {
                    app.set_status(format!("MIDI OUT unplugged · {name}"));
                    target.clone()
                }
                MidiPort::Connected(name) => match cadence_engine::midi::connect_output_exact(name)
                {
                    Ok(conn) => {
                        app.set_status(format!("MIDI OUT connected · {name}"));
                        self.midi_out = Some(conn);
                        target.clone()
                    }
                    Err(err) => {
                        app.set_midi_out_error(Some(format!("{err:#}")));
                        app.set_status(format!("MIDI OUT error: {err:#}"));
                        MidiPort::Missing(name.clone())
                    }
                },
            };
            app.set_midi_out_port(state);
        }
        if !req.is_empty() {
            self.greet_controller(app);
        }
        released
    }

    #[cfg(feature = "midi")]
    fn handle_midi_impl(&mut self, app: &mut App, outcome: &Outcome) -> Vec<RackNoteOff> {
        let mut request = MidiConnectRequest::default();
        if outcome.midi_rescan {
            match MidiInventory::probe(&mut MidiPortScanner::default(), &self.midi_watch()) {
                Err(err) => app.set_status(format!("MIDI rescan failed: {err:#}")),
                Ok(ports) => {
                    let midi = format!(
                        "{} in · {} out",
                        ports.inputs.names.len(),
                        ports.outputs.names.len()
                    );
                    app.set_status(if outcome.audio_rescan {
                        format!(
                            "Devices rescanned · Audio: {} out, {} in · MIDI: {midi}",
                            app.devices().inventory.outputs.len(),
                            app.devices().inventory.inputs.len()
                        )
                    } else {
                        format!("MIDI ports: {midi}")
                    });
                    request = app.observe_midi_ports(ports.inputs, ports.outputs);
                }
            }
        }
        request.merge(outcome.midi_connect.clone());
        let released = if outcome.midi_rescan || !request.is_empty() {
            self.apply_midi_ports(app, &request)
        } else {
            Vec::new()
        };
        if !outcome.midi_feedback.is_empty() {
            if let Some(out) = &mut self.midi_out {
                let had_err = out.last_error().is_some();
                out.send_feedback(app.active_midi_feedback_protocol(), &outcome.midi_feedback);
                let next_err = out.last_error().map(str::to_owned);
                if !had_err {
                    if let Some(err) = &next_err {
                        app.set_status(err.clone());
                    }
                }
                app.set_midi_out_error(next_err);
            }
        }
        released
    }

    #[cfg(not(feature = "midi"))]
    fn handle_midi_impl(&mut self, app: &mut App, outcome: &Outcome) -> Vec<RackNoteOff> {
        if outcome.midi_rescan || !outcome.midi_connect.is_empty() {
            app.set_status("This build has no MIDI support; build with the midi feature");
        }
        Vec::new()
    }
}

impl OutcomeHooks for GuiOutcomeHooks {
    fn handle_midi(&mut self, app: &mut App, outcome: &Outcome) -> Vec<RackNoteOff> {
        self.handle_midi_impl(app, outcome)
    }

    #[cfg(feature = "midi")]
    fn finish_midi(&mut self, app: &mut App, mut audio: Option<&mut AudioRuntime>) -> Result<()> {
        let Some(pending) = &mut self.retiring else {
            return Ok(());
        };
        // Keep the change pending while dispatching every accepted event.
        // Further device requests can only update the pending destination.
        let tail = std::mem::take(&mut pending.events);
        cadence_gui::dispatch_midi_events(app, tail, |app, out| {
            super::apply_outcome_inner(app, audio.as_deref_mut(), out, self, 0)
        });
        if let Some(pending) = self.retiring.take() {
            let released = self.apply_midi_ports(app, &pending.request);
            if let Some(engine) = audio {
                super::release_notes(engine, &released)?;
            }
        }
        Ok(())
    }

    fn handle_recording(
        &mut self,
        audio: &mut AudioRuntime,
        cmd: &RecordingHostCommand,
    ) -> Result<()> {
        self.recorder.handle_command(cmd, audio)
    }

    fn supports_file_dialogs(&self) -> bool {
        true
    }

    fn open_file_dialog(&mut self, req: &FileDialogRequest) -> Option<PathBuf> {
        run_native_file_dialog(req)
    }

    fn on_state_synced(&mut self, app: &App) {
        self.recovery.sync(app);
    }

    fn on_discard_recovery(&mut self, app: &App) {
        self.recovery.discard(app);
    }
}

struct EngineBridge<'a> {
    engine: &'a mut AudioRuntime,
    hooks: GuiOutcomeHooks,
    audio_status: String,
    ctl: Option<CtlServer>,
    hotplug_worker: HotplugProbeWorker<AudioHotplugProbeSpec, Option<AudioDeviceChange>>,
    #[cfg(feature = "midi")]
    midi_probe: HotplugProbeWorker<(Instant, MidiPortWatch), (Instant, Result<MidiInventory>)>,
    #[cfg(feature = "midi")]
    last_midi_poll: Instant,
    last_device_poll: Instant,
    device_poll_interval: Duration,
    last_device_change_notice: Option<String>,
}

impl EngineBridge<'_> {
    fn format_audio_status(engine: &AudioRuntime, has_ctl: bool) -> String {
        if has_ctl {
            format!("{} · wgpu · ctl", engine.description())
        } else {
            format!("{} · wgpu", engine.description())
        }
    }

    fn refresh_audio_status(&mut self) -> bool {
        let next = Self::format_audio_status(self.engine, self.ctl.is_some());
        if self.audio_status != next {
            self.audio_status = next;
            true
        } else {
            false
        }
    }

    fn dispatch_outcome(&mut self, app: &mut App, outcome: &Outcome) -> Result<bool> {
        if outcome.audio_reconfigure.is_some() || outcome.audio_restart || outcome.audio_rescan {
            self.device_poll_interval = DEVICE_POLL_INTERVAL;
            self.last_device_poll = Instant::now();
            self.last_device_change_notice = None;
        }
        let res = apply_outcome_with_hooks(app, Some(self.engine), outcome, &mut self.hooks);
        self.refresh_audio_status();
        res
    }

    fn handle_device_change(&mut self, app: &mut App, change: AudioDeviceChange) -> bool {
        let was_playing = app.playing();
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
        let mut result = self.engine.reconfigure_device(
            app.audio_project().clone(),
            app.sample_bank(),
            primary_req.clone(),
        );
        if result.is_err() && primary_req.output_device.is_some() {
            let fallback = AudioStreamRequest {
                output_device: None,
                ..primary_req
            };
            result = self.engine.reconfigure_device(
                app.audio_project().clone(),
                app.sample_bank(),
                fallback,
            );
        }
        if result.is_ok() && app.config().audio_input_device.is_some() {
            let _ = self
                .engine
                .configure_input(app.config().audio_input_request());
        }
        app.set_audio_inventory(self.engine.enumerate_inventory());
        self.refresh_audio_status();
        match result {
            Ok(()) => {
                self.device_poll_interval = DEVICE_POLL_INTERVAL;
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

impl HostBridge for EngineBridge<'_> {
    fn snapshot(&self) -> AudioSnapshot {
        self.engine.snapshot()
    }

    fn apply_outcome(&mut self, app: &mut App, outcome: &Outcome) -> Result<bool> {
        self.dispatch_outcome(app, outcome)
    }

    fn poll_midi(&mut self) -> Vec<MidiInputEvent> {
        #[cfg(feature = "midi")]
        if let Some(input) = &mut self.hooks.midi_in {
            return input
                .drain()
                .into_iter()
                .map(ReceivedMidi::without_time)
                .collect();
        }
        Vec::new()
    }

    fn audio_status(&self) -> &str {
        &self.audio_status
    }

    fn set_wake_callback(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Some(ctl) = &self.ctl {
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
            status_label: String,
        }
        impl ScreenshotCapture for LiveCapture<'_> {
            fn capture(
                &mut self,
                app_ref: &App,
                snap: &AudioSnapshot,
                out_path: &Path,
                width: Option<u32>,
                height: Option<u32>,
            ) -> Result<CapturedScreenshot> {
                let frame_view = app_ref.frame_view(snap, &self.status_label);
                let cap = self
                    .capture
                    .as_deref_mut()
                    .ok_or_else(|| anyhow::anyhow!("Live GPU window is not initialized yet"))?;
                let captured = cap.capture_png(&frame_view, out_path, width, height)?;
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
                snap: &AudioSnapshot,
                req: &PointerRequest,
            ) -> Result<Option<PointerDispatchResult>> {
                if req.width.is_some() || req.height.is_some() {
                    let live_size = self.capture.as_deref().map(|cap| {
                        let (lw, lh, _) = cap.viewport_info();
                        (lw.max(64.0), lh.max(64.0))
                    });
                    let (base_w, base_h) = live_size.unwrap_or((
                        DEFAULT_SCREENSHOT_WIDTH as f32,
                        DEFAULT_SCREENSHOT_HEIGHT as f32,
                    ));
                    let w = req.width.map_or(base_w, |v| v as f32);
                    let h = req.height.map_or(base_h, |v| v as f32);
                    let result =
                        dispatch_pointer_on_frame(app_mut, snap, &self.status_label, req, w, h);
                    if let Some((lw, lh)) = live_size {
                        let viewport = cadence_gui::display::Rect::new(0.0, 0.0, lw, lh);
                        cadence_gui::layout::apply_pane_metrics(app_mut, viewport);
                    }
                    return result.map(Some);
                }
                let gesture = req.to_synthetic_gesture()?;
                let cap = self
                    .capture
                    .as_deref_mut()
                    .ok_or_else(|| anyhow::anyhow!("Live GPU window is not initialized yet"))?;
                let frame_view = app_mut.frame_view(snap, &self.status_label);
                let res = if let cadence_gui::pointer::SyntheticPointerGesture::DoubleClick {
                    x,
                    y,
                    button,
                    mods,
                } = gesture
                {
                    let click =
                        cadence_gui::pointer::SyntheticPointerGesture::Click { x, y, button, mods };
                    let mut r1 = cap
                        .apply_pointer_gesture(app_mut, &frame_view, click)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "Live GUI frame capture does not support pointer dispatch"
                            )
                        })?;
                    let frame_view2 = app_mut.frame_view(snap, &self.status_label);
                    let r2 = cap
                        .apply_pointer_gesture(app_mut, &frame_view2, click)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "Live GUI frame capture does not support pointer dispatch"
                            )
                        })?;
                    r1.merge(r2);
                    r1
                } else {
                    cap.apply_pointer_gesture(app_mut, &frame_view, gesture)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "Live GUI frame capture does not support pointer dispatch"
                            )
                        })?
                };
                Ok(Some(PointerDispatchResult::from_gui_result(res)))
            }
        }
        self.engine
            .set_rack_activity_watch(app.active_patchbay_target());
        let mut redraw = false;
        if let Some(ctl) = &self.ctl {
            let mut live_capture = LiveCapture {
                capture,
                status_label: self.audio_status.clone(),
            };
            let summary =
                ctl.poll_and_dispatch(app, self.engine, &mut self.hooks, Some(&mut live_capture));
            if summary.audio_reconfigured {
                self.device_poll_interval = DEVICE_POLL_INTERVAL;
                self.last_device_poll = Instant::now();
                self.last_device_change_notice = None;
            }
            redraw |= summary.mutated;
            if summary.quit {
                return HostPollResult { redraw, quit: true };
            }
        }
        #[cfg(feature = "midi")]
        {
            // A manual choice made while a scan was in flight takes precedence.
            if let Some((started, Ok(ports))) = self.midi_probe.poll_result() {
                if started >= self.hooks.last_midi_change {
                    if let Some(midi_connect) = self.hooks.refresh_midi(app, ports) {
                        if !midi_connect.is_empty() {
                            let out = Outcome {
                                midi_connect,
                                ..Outcome::default()
                            };
                            if let Err(err) = self.dispatch_outcome(app, &out) {
                                app.set_status(format!("MIDI release: {err:#}"));
                            }
                        }
                        redraw = true;
                    }
                }
            }
            let midi_poll_interval = if app.held_midi_notes().is_empty() {
                MIDI_POLL_INTERVAL
            } else {
                HELD_NOTE_POLL_INTERVAL
            };
            if self.last_midi_poll.elapsed() >= midi_poll_interval && !self.midi_probe.is_pending()
            {
                self.last_midi_poll = Instant::now();
                self.midi_probe
                    .request((self.last_midi_poll, self.hooks.midi_watch()));
            }
            self.hooks.greet_started_controller(app);
        }
        // Drain any completed off-GUI CoreAudio hot-plug probe results and trigger the next
        // periodic background probe without blocking the GUI event loop.
        while let Some(probed) = self.hotplug_worker.poll_result() {
            if !self.hooks.recorder.is_active() {
                if let Some(change) = probed {
                    redraw |= self.handle_device_change(app, change);
                } else {
                    self.device_poll_interval = DEVICE_POLL_INTERVAL;
                    self.last_device_change_notice = None;
                }
            }
        }
        if self.last_device_poll.elapsed() >= self.device_poll_interval {
            if self.engine.is_failed() {
                self.last_device_poll = Instant::now();
                let message = self
                    .engine
                    .last_error()
                    .unwrap_or_else(|| "Audio stream failed".into());
                redraw |=
                    self.handle_device_change(app, AudioDeviceChange::StreamFailed { message });
            } else if !self.hooks.recorder.is_active() && !self.hotplug_worker.is_pending() {
                self.last_device_poll = Instant::now();
                if let Some(spec) = self.engine.hotplug_probe_spec() {
                    self.hotplug_worker.request(spec);
                }
            }
        }
        if self.hooks.recorder.is_active() {
            // Routine capture ring drains are painted at paced 60 Hz by `about_to_wait`
            // (`active_input`); only recording finalization/failure requests an immediate redraw
            // so we never bypass `ACTIVE_FRAME_INTERVAL` and stall the Metal swapchain.
            let (_rec_drained, rec_follow_up) = self.hooks.recorder.poll(app, self.engine);
            if let Some(follow_up) = rec_follow_up {
                if let Err(err) = self.dispatch_outcome(app, &follow_up) {
                    app.set_status(format!("Audio: {err:#}"));
                }
                redraw = true;
            } else if !self.hooks.recorder.is_active() {
                redraw = true;
            }
        }
        redraw |= self.refresh_audio_status();
        redraw |= self.hooks.sync_midi_out_error(app);
        HostPollResult {
            redraw,
            quit: false,
        }
    }
}

pub fn run_gui(
    app: &mut App,
    engine: &mut AudioRuntime,
    midi_in: Option<&str>,
    midi_out: Option<&str>,
    recovery: RecoverySync,
    ctl: Option<CtlServer>,
) -> Result<()> {
    #[cfg(feature = "midi")]
    let (midi_in_conn, midi_out_conn) = {
        let ins = cadence_engine::midi::list_ports().unwrap_or_default();
        let outs = cadence_engine::midi::list_output_ports().unwrap_or_default();
        let _ = app.observe_midi_ports(ins, outs);

        // Explicit CLI --midi-in fails loudly if requested & unavailable; saved config port auto-connects softly
        // while surfacing a diagnostic status warning when unplugged.
        let mut midi_startup_notes: Vec<String> = Vec::new();
        let already_said = app.status().to_owned();
        let in_conn = if let Some(filter) = midi_in {
            let input = cadence_engine::midi::connect(filter)?;
            midi_startup_notes.push(format!("MIDI IN: {}", input.port));
            Some(input)
        } else if let Some(saved) = app.config().midi_in_port.clone() {
            match cadence_engine::midi::connect_exact(&saved) {
                Ok(input) => Some(input),
                Err(err) => {
                    midi_startup_notes
                        .push(format!("Saved MIDI IN '{saved}' unavailable ({err:#})"));
                    None
                }
            }
        } else {
            None
        };

        let input_state = match &in_conn {
            Some(input) => MidiPort::Connected(input.port.clone()),
            None => app
                .config()
                .midi_in_port
                .clone()
                .map_or(MidiPort::Off, MidiPort::Missing),
        };
        let released = app.replace_midi_input(input_state);
        super::release_notes(engine, &released)?;

        let out_conn = if let Some(filter) = midi_out {
            Some(cadence_engine::midi::connect_output(filter)?)
        } else if let Some(saved) = app.config().midi_out_port.as_deref() {
            match cadence_engine::midi::connect_output_exact(saved) {
                Ok(output) => Some(output),
                Err(err) => {
                    midi_startup_notes
                        .push(format!("Saved MIDI OUT '{saved}' unavailable ({err:#})"));
                    app.set_midi_out_error(Some(format!("{err:#}")));
                    None
                }
            }
        } else {
            app.midi()
                .input_port()
                .and_then(|name| cadence_engine::midi::connect_output_exact(name).ok())
        };
        if let Some(output) = &out_conn {
            app.set_midi_out_port(MidiPort::Connected(output.port.clone()));
        } else if let Some(saved) = app.config().midi_out_port.clone() {
            app.set_midi_out_port(MidiPort::Missing(saved));
        }
        if !midi_startup_notes.is_empty() {
            midi_startup_notes.extend(Some(already_said).filter(|said| !said.is_empty()));
            app.set_status(midi_startup_notes.join(" · "));
        }
        (in_conn, out_conn)
    };
    #[cfg(not(feature = "midi"))]
    if midi_in.is_some() || midi_out.is_some() {
        anyhow::bail!("This build has no MIDI support; build with the midi feature");
    }

    let audio_status = EngineBridge::format_audio_status(engine, ctl.is_some());
    let hooks = GuiOutcomeHooks {
        #[cfg(feature = "midi")]
        last_midi_change: Instant::now(),
        #[cfg(feature = "midi")]
        midi_in: midi_in_conn,
        #[cfg(feature = "midi")]
        retiring: None,
        #[cfg(feature = "midi")]
        midi_out: midi_out_conn,
        recovery,
        recorder: HostRecorder::default(),
    };
    #[cfg(feature = "midi")]
    let mut midi_scanner = MidiPortScanner::default();
    let mut bridge = EngineBridge {
        engine,
        hooks,
        audio_status,
        ctl,
        hotplug_worker: HotplugProbeWorker::spawn("cadence-audio-hotplug", |spec| {
            probe_audio_device_change(&spec)
        })?,
        #[cfg(feature = "midi")]
        midi_probe: HotplugProbeWorker::spawn("cadence-midi-hotplug", move |(started, watch)| {
            (started, MidiInventory::probe(&mut midi_scanner, &watch))
        })?,
        #[cfg(feature = "midi")]
        last_midi_poll: Instant::now(),
        last_device_poll: Instant::now(),
        device_poll_interval: DEVICE_POLL_INTERVAL,
        last_device_change_notice: None,
    };
    #[cfg(feature = "midi")]
    bridge.hooks.greet_controller(app);
    let options = GuiOptions {
        title: format!("Cadence — {}", app.project().title),
    };
    let res = cadence_gui::run_gui(app, &mut bridge, &options);
    #[cfg(feature = "midi")]
    if let Some(out) = &mut bridge.hooks.midi_out {
        out.send_feedback(
            app.active_midi_feedback_protocol(),
            &[MidiFeedback::InitDawMode(false)],
        );
    }
    bridge.hooks.recovery.finish(app);
    drop(bridge.ctl);
    res
}

fn open_project_dialog_spec() -> (String, String, Vec<&'static str>) {
    let formats = cadence_formats::supported_import_formats();
    let mut exts: Vec<&'static str> = vec!["json"];
    for fmt in formats {
        for &ext in fmt.extensions {
            if !exts.contains(&ext) {
                exts.push(ext);
            }
        }
    }
    exts.push("jsonl");

    if formats.is_empty() {
        (
            "Open Cadence Project, Take, or Preset".into(),
            "Cadence / Take".into(),
            exts,
        )
    } else {
        let labels: Vec<&str> = formats.iter().map(|f| f.label).collect();
        let badges: Vec<&str> = formats.iter().map(|f| f.badge).collect();
        (
            format!(
                "Open Cadence Project, Take, Preset, or {}",
                labels.join(", ")
            ),
            format!("Cadence / {} / Take", badges.join(" / ")),
            exts,
        )
    }
}

fn import_asset_dialog_spec() -> (String, String, Vec<&'static str>) {
    let formats = cadence_formats::supported_import_formats();
    let mut exts: Vec<&'static str> = Vec::new();
    for fmt in formats {
        for &ext in fmt.extensions {
            if !exts.contains(&ext) {
                exts.push(ext);
            }
        }
    }
    exts.push("json");
    exts.push("jsonl");

    let dot_exts: Vec<String> = exts.iter().map(|e| format!(".{e}")).collect();
    let filter_label = format!("Supported Imports ({})", dot_exts.join(", "));
    let title = if formats.is_empty() {
        "Import Preset, Groove Bank, MIDI Profile, or Take".into()
    } else {
        let labels: Vec<&str> = formats.iter().map(|f| f.label).collect();
        format!(
            "Import {}, Preset, Groove Bank, MIDI Profile, or Take",
            labels.join(", ")
        )
    };
    (title, filter_label, exts)
}

fn save_dialog(title: &str, suggested: &Path, kind: &str, extension: &str) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title(title)
        .add_filter(kind, &[extension]);
    if let Some(name) = suggested.file_name() {
        dialog = dialog.set_file_name(name.to_string_lossy());
    }
    if let Some(folder) = nearest_folder(suggested) {
        dialog = dialog.set_directory(folder);
    }
    dialog.save_file()
}

/// The folder `file` is in, or the closest one above it that is there.
fn nearest_folder(file: &Path) -> Option<PathBuf> {
    let above = file.ancestors().skip(1);
    above
        .map(|dir| match dir.as_os_str().is_empty() {
            true => Path::new("."),
            false => dir,
        })
        .find_map(|dir| dir.canonicalize().ok().filter(|dir| dir.is_dir()))
}

fn run_native_file_dialog(req: &FileDialogRequest) -> Option<PathBuf> {
    match req {
        FileDialogRequest::OpenProject => {
            let (title, filter_label, exts) = open_project_dialog_spec();
            rfd::FileDialog::new()
                .set_title(&title)
                .add_filter(&filter_label, &exts)
                .pick_file()
        }
        FileDialogRequest::SaveProjectAs { suggested, .. } => save_dialog(
            "Save Cadence Project As",
            suggested,
            "Cadence Project",
            "json",
        ),
        FileDialogRequest::SaveBundleDir => rfd::FileDialog::new()
            .set_title("Choose Folder for Portable Project Bundle")
            .pick_folder(),
        FileDialogRequest::SaveRackPreset { suggested } => save_dialog(
            "Save Instrument Preset As",
            suggested,
            "Cadence Instrument Preset",
            "json",
        ),
        FileDialogRequest::SaveMidiProfile { suggested } => save_dialog(
            "Save MIDI Profile As",
            suggested,
            "Cadence MIDI Profile",
            "json",
        ),
        FileDialogRequest::SaveTake { suggested } => {
            save_dialog("Save Live Take As", suggested, "Cadence Live Take", "jsonl")
        }
        FileDialogRequest::ImportAsset => {
            let (title, filter_label, exts) = import_asset_dialog_spec();
            rfd::FileDialog::new()
                .set_title(&title)
                .add_filter(&filter_label, &exts)
                .pick_file()
        }
        FileDialogRequest::ExportWav { suggested } => {
            save_dialog("Export Stereo WAV", suggested, "WAV Audio", "wav")
        }
        FileDialogRequest::ExportStemsDir => rfd::FileDialog::new()
            .set_title("Choose Folder for Master + Voice Rack Stems")
            .pick_folder(),
        FileDialogRequest::PickSampleDir => rfd::FileDialog::new()
            .set_title("Add Sample Library Directory")
            .pick_folder(),
        FileDialogRequest::PickPresetDir => rfd::FileDialog::new()
            .set_title("Add External Preset Directory")
            .pick_folder(),
        FileDialogRequest::PickWorkflowSampleFolder => rfd::FileDialog::new()
            .set_title("Choose Sample Folder to Import")
            .pick_folder(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_dialog_starts_in_the_closest_folder_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let song = dir.path().canonicalize().unwrap();
        for file in ["mix.wav", "takes/one.take.jsonl", "a/b/c.json"] {
            assert_eq!(nearest_folder(&song.join(file)), Some(song.clone()));
        }
        let here = Path::new(".").canonicalize().unwrap();
        assert_eq!(nearest_folder(Path::new("song.json")), Some(here));
    }

    #[cfg(feature = "midi")]
    #[test]
    fn retiring_input_commits_queued_chord_and_accounts_for_gaps_before_disconnect() {
        use cadence_core::material::{NodeBody, Project};
        use cadence_core::runtime::MidiMessage;
        use std::num::NonZeroU64;

        let mut app = App::new_in_memory(Project::demo(), "midi-tail.json".into()).unwrap();
        let node = app
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Notes { .. }))
            .unwrap()
            .id;
        app.apply(cadence_app::Action::SelectNode { node }).unwrap();
        assert!(app
            .replace_midi_input(MidiPort::Connected("Keys".into()))
            .is_empty());
        app.toggle_midi_record();
        app.apply(cadence_app::Action::Play { playing: true })
            .unwrap();
        let note = |note| {
            MidiInputEvent::Message(MidiMessage::NoteOn {
                channel: 0,
                note,
                velocity: 91,
            })
        };
        let gap = |n| MidiInputEvent::Lost(NonZeroU64::new(n).unwrap());
        app.handle_midi(note(60)).unwrap();
        let mut hooks = GuiOutcomeHooks {
            last_midi_change: Instant::now(),
            midi_in: None,
            midi_out: None,
            retiring: Some(RetiringInput {
                events: vec![gap(1), note(64), note(67), gap(2)],
                request: MidiConnectRequest {
                    input: Some(MidiPort::Off),
                    output: None,
                },
            }),
            recovery: RecoverySync::default(),
            recorder: HostRecorder::default(),
        };
        apply_outcome_with_hooks(&mut app, None, &Outcome::default(), &mut hooks).unwrap();
        assert!(hooks.retiring.is_none());
        assert!(app.midi().input_port().is_none());
        assert!(app.held_midi_notes().is_empty());
        assert!(app.midi().input_warning().unwrap().contains("3 events"));
        let NodeBody::Notes { events, .. } = &app.node(node).unwrap().body else {
            panic!()
        };
        assert_eq!(events.iter().find(|e| e.step == 0).unwrap().chord.len(), 2);
        let revision = app.revision();
        apply_outcome_with_hooks(&mut app, None, &Outcome::default(), &mut hooks).unwrap();
        assert_eq!(app.revision(), revision);
    }

    #[test]
    fn native_file_dialog_filters_reflect_enabled_import_formats() {
        let (open_title, open_filter, open_exts) = open_project_dialog_spec();
        let (import_title, import_filter, import_exts) = import_asset_dialog_spec();

        assert!(open_exts.contains(&"json"));
        assert!(open_exts.contains(&"jsonl"));
        assert!(import_exts.contains(&"json"));
        assert!(import_exts.contains(&"jsonl"));

        #[cfg(feature = "rbs")]
        {
            assert!(open_exts.contains(&"rbs"));
            assert!(import_exts.contains(&"rbs"));
            assert!(open_title.contains("ReBirth .rbs"));
            assert!(open_filter.contains("RBS"));
            assert!(import_title.contains("ReBirth .rbs"));
            assert!(import_filter.contains(".rbs"));
        }
        #[cfg(not(feature = "rbs"))]
        {
            assert!(!open_exts.contains(&"rbs"));
            assert!(!import_exts.contains(&"rbs"));
            assert!(!open_title.contains("rbs") && !open_title.contains("ReBirth"));
            assert!(!open_filter.contains("RBS"));
            assert!(!import_title.contains("rbs") && !import_title.contains("ReBirth"));
            assert!(!import_filter.contains(".rbs"));
        }
    }
}
