//! End-to-end integration tests for live audio input recording:
//! input configuration, software monitoring, quantized & count-in & free-time capture,
//! atomic 24-bit WAV writing, Sampler Rack + Arrange Placement + RackZone landing,
//! undo/redo, Record workflow dialog (`t A`), and control protocol telemetry.
use cadence::host::{
    apply_outcome_with_hooks, execute_host_request_bytes, HostRecorder, HostRequestContext,
    HostRequestOutcome, OutcomeHooks,
};
use cadence_app::{
    App, BounceTarget, HardwareOp, Outcome, RecordingHostCommand, RecordingMode, StartRecordingOpts,
};
use cadence_core::material::Project;
use cadence_core::rack::ModuleKind;
use cadence_core::runtime::{AudioInputMode, AudioInputStatus, CapturePhase, InputMonitorMode};
use cadence_engine::audio::{render_measure_report, AudioRuntime};
use std::time::{Duration, Instant};

#[derive(Default)]
struct RecordingTestHooks {
    recorder: HostRecorder,
}

impl OutcomeHooks for RecordingTestHooks {
    fn handle_recording(
        &mut self,
        audio: &mut AudioRuntime,
        cmd: &RecordingHostCommand,
    ) -> anyhow::Result<()> {
        self.recorder.handle_command(cmd, audio)
    }
}

fn synthetic_stereo_sine(frames: usize, sample_rate: u32, freq_hz: f64, amp: f32) -> Vec<[f32; 2]> {
    (0..frames)
        .map(|i| {
            let s = (std::f64::consts::TAU * freq_hz * i as f64 / f64::from(sample_rate)).sin()
                as f32
                * amp;
            [s, s * 0.8]
        })
        .collect()
}

fn press_merged<I, S>(app: &mut App, keys: I) -> Outcome
where
    I: IntoIterator<Item = S>,
    S: Into<cadence_app::KeyStep>,
{
    let mut merged = Outcome::default();
    for out in app.press_keys(keys).unwrap() {
        merged.merge(out);
    }
    merged
}

fn dispatch(
    app: &mut App,
    engine: &mut AudioRuntime,
    hooks: &mut RecordingTestHooks,
    out: Outcome,
) {
    apply_outcome_with_hooks(app, Some(engine), &out, hooks).unwrap();
}

fn poll_until_recorded(
    app: &mut App,
    engine: &mut AudioRuntime,
    hooks: &mut RecordingTestHooks,
    inject_chunk: &[[f32; 2]],
    timeout: Duration,
) {
    let deadline = Instant::now() + timeout;
    while hooks.recorder.is_active() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for HostRecorder finalization (phase={:?}, step={})",
            engine.input_telemetry().capture_phase,
            engine.snapshot().absolute_step
        );
        engine.inject_input_frames(inject_chunk, 48_000);
        let snap = engine.snapshot();
        app.observe_snapshot(&snap);
        let (_, follow_up) = hooks.recorder.poll(app, engine);
        if let Some(out) = follow_up {
            dispatch(app, engine, hooks, out);
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

fn input_session(root: &std::path::Path) -> (App, AudioRuntime, RecordingTestHooks) {
    let path = root.join("capture.json");
    let lib = cadence_core::sampler::SampleLibrary::from_roots_only(&[], Some(&path));
    let mut app = crate::common::app_with_os_io(Project::empty(), path, lib);
    let mut engine = AudioRuntime::start_with_samples(
        app.playback().audio_score().clone(),
        app.assets().resolved().bank(),
        true,
    )
    .unwrap();
    let mut hooks = RecordingTestHooks::default();
    let input = app
        .hardware(cadence_app::HardwareOp::ConfigureAudioInput {
            device: cadence_app::AudioInputDeviceChoice::Named("Studio input".into()),
            mode: None,
            latency_ms: None,
            monitor: None,
        })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, input);
    (app, engine, hooks)
}

fn free_arm() -> HardwareOp {
    HardwareOp::StartAudioRecord(StartRecordingOpts {
        mode: Some(RecordingMode::Free),
        target: None,
        place_in_arrange: Some(false),
        bars: None,
        name: Some("Phrase".into()),
    })
}

fn capture_phrase(
    app: &mut App,
    engine: &mut AudioRuntime,
    hooks: &mut RecordingTestHooks,
) -> std::path::PathBuf {
    let arm = app.hardware(free_arm()).unwrap();
    let path = app
        .recording()
        .active_request()
        .unwrap()
        .output_path
        .clone();
    dispatch(app, engine, hooks, arm);
    engine.inject_input_frames(&synthetic_stereo_sine(4_410, 44_100, 330.0, 0.5), 44_100);
    path
}

fn stop_and_drain(
    app: &mut App,
    engine: &mut AudioRuntime,
    hooks: &mut RecordingTestHooks,
) -> Outcome {
    let stop = app
        .hardware(cadence_app::HardwareOp::StopAudioRecord)
        .unwrap();
    dispatch(app, engine, hooks, stop);
    let (_, sealed) = hooks.recorder.poll(app, engine);
    assert!(!hooks.recorder.is_active());
    assert!(app.recording().needs_recovery());
    sealed.unwrap()
}

#[test]
fn recording_collision_retry_writes_the_original_frames_once() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, mut engine, mut hooks) = input_session(dir.path());
    let before = app.document().project().clone();
    let path = capture_phrase(&mut app, &mut engine, &mut hooks);
    assert!(!app.studio(cadence_app::StudioCommand::Quit).unwrap().quit);
    assert!(app
        .session(cadence_app::SessionOp::New { title: None })
        .is_err());
    assert!(app.recording().is_active());
    let sealed = stop_and_drain(&mut app, &mut engine, &mut hooks);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"prior recording").unwrap();
    let result = apply_outcome_with_hooks(&mut app, Some(&mut engine), &sealed, &mut hooks);
    let error = result.unwrap_err();
    app.set_status(format!("Audio: {error:#}"));
    let frame = app.frame_view(&engine.snapshot(), "");
    assert!(frame.chrome.status.contains("held in memory"));
    assert_eq!(frame.chrome.status.matches("phrase.wav").count(), 1);
    assert!(app.bindings().confirming());
    assert_eq!(app.document().revision(), 0);
    assert_eq!(app.assets().sample_count(), 0);
    app.press_key("Esc").unwrap();
    assert!(app.hardware(free_arm()).is_err());
    assert!(app
        .session(cadence_app::SessionOp::New { title: None })
        .is_err());
    assert!(app
        .session(cadence_app::SessionOp::Save {
            path: dir.path().join("elsewhere/song.json")
        })
        .is_err());
    assert!(app
        .live(cadence_app::LiveOp::AudioPanic)
        .unwrap()
        .recording_command
        .is_none());
    assert!(!app.studio(cadence_app::StudioCommand::Quit).unwrap().quit);
    assert!(app.bindings().confirming());
    let retry = app.press_key("Enter").unwrap();
    assert!(retry.recording_write.is_some());
    assert!(apply_outcome_with_hooks(&mut app, Some(&mut engine), &sealed, &mut hooks).is_err());
    assert!(app.recording().needs_recovery());
    engine.inject_input_frames(&[[1.0, 1.0]; 100], 96_000);
    dispatch(&mut app, &mut engine, &mut hooks, retry.clone());
    assert!(!app.recording().needs_recovery());
    assert!(apply_outcome_with_hooks(&mut app, Some(&mut engine), &retry, &mut hooks).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"prior recording");
    assert_eq!(app.document().revision(), 1);
    let bank = app.assets().resolved().bank();
    assert_eq!(bank.len(), 1);
    let expected = dir.path().join("expected.wav");
    cadence_engine::audio::finalize_recording_wav(
        &synthetic_stereo_sine(4_410, 44_100, 330.0, 0.5),
        44_100,
        0,
        &expected,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(&bank[0].1.resolved_path).unwrap(),
        std::fs::read(expected).unwrap()
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &before);
    engine.shutdown();
}

#[test]
fn failed_folder_keeps_audio_through_multiple_attempts_until_confirmed_discard() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, mut engine, mut hooks) = input_session(dir.path());
    let path = capture_phrase(&mut app, &mut engine, &mut hooks);
    let sealed = stop_and_drain(&mut app, &mut engine, &mut hooks);
    let blocked = dir.path().join("samples");
    std::fs::write(&blocked, b"occupied").unwrap();
    assert!(apply_outcome_with_hooks(&mut app, Some(&mut engine), &sealed, &mut hooks).is_err());
    let retry = app.press_key("s").unwrap();
    assert!(apply_outcome_with_hooks(&mut app, Some(&mut engine), &retry, &mut hooks).is_err());
    app.press_key("Esc").unwrap();
    app.hardware(cadence_app::HardwareOp::CancelAudioRecord)
        .unwrap();
    assert!(app.bindings().confirming());
    assert!(app.recording().needs_recovery());
    app.press_key("y").unwrap();
    assert!(!app.recording().needs_recovery());
    assert!(app.studio(cadence_app::StudioCommand::Quit).unwrap().quit);
    assert_eq!(std::fs::read(blocked).unwrap(), b"occupied");
    assert!(!path.exists());
    assert!(apply_outcome_with_hooks(&mut app, Some(&mut engine), &retry, &mut hooks).is_err());
    engine.shutdown();
}

#[test]
fn a_rate_change_seals_a_single_clock_even_before_the_first_drain() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, mut engine, mut hooks) = input_session(dir.path());
    let path = capture_phrase(&mut app, &mut engine, &mut hooks);
    engine.inject_input_frames(&[[0.8, 0.8]; 512], 96_000);
    let (_, sealed) = hooks.recorder.poll(&mut app, &mut engine);
    dispatch(&mut app, &mut engine, &mut hooks, sealed.unwrap());
    let wav = hound::WavReader::open(path).unwrap();
    assert_eq!(wav.spec().sample_rate, 44_100);
    assert_eq!(wav.duration(), 4_410);
    assert!(app.status().contains("interrupted"), "{}", app.status());
    engine.shutdown();
}

#[test]
fn stale_commands_cannot_stop_another_recording_and_panic_preserves_audio() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, mut engine, mut hooks) = input_session(dir.path());
    let prior = app.hardware(free_arm()).unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, prior.clone());
    let stop = app
        .hardware(cadence_app::HardwareOp::StopAudioRecord)
        .unwrap();
    let cancel = app
        .hardware(cadence_app::HardwareOp::CancelAudioRecord)
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, cancel.clone());
    let path = capture_phrase(&mut app, &mut engine, &mut hooks);
    let Some(RecordingHostCommand::Arm { request }) = &prior.recording_command else {
        panic!("expected an arm request")
    };
    app.recording_input()
        .update_peaks(request, vec![(0.2, 0.4)]);
    assert!(app.recording().live_peaks().is_empty());
    for old in [prior, stop, cancel] {
        assert!(apply_outcome_with_hooks(&mut app, Some(&mut engine), &old, &mut hooks).is_err());
        assert_eq!(
            engine.input_telemetry().capture_phase,
            CapturePhase::Recording
        );
        assert!(app.recording().is_active());
    }
    let panic = app.live(cadence_app::LiveOp::AudioPanic).unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, panic);
    assert!(!app.studio(cadence_app::StudioCommand::Quit).unwrap().quit);
    let (_, sealed) = hooks.recorder.poll(&mut app, &mut engine);
    dispatch(&mut app, &mut engine, &mut hooks, sealed.unwrap());
    assert_eq!(hound::WavReader::open(path).unwrap().duration(), 4_410);
    engine.shutdown();
}

#[test]
fn abrupt_window_exit_flushes_a_recording_before_project_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, mut engine, mut hooks) = input_session(dir.path());
    let path = capture_phrase(&mut app, &mut engine, &mut hooks);
    hooks
        .recorder
        .finish_on_exit(&mut app, &mut engine)
        .unwrap();
    assert_eq!(hound::WavReader::open(path).unwrap().duration(), 4_410);
    assert!(app.document().dirty());
    assert!(!app.recording().needs_recovery());
    engine.shutdown();
}

#[test]
fn quantized_audio_recording_lands_24bit_wav_sampler_placement_audibly_and_undoes() {
    let dir = tempfile::tempdir().unwrap();
    let project_path = dir.path().join("session.json");
    let mut project = Project::empty();
    project.bpm = cadence_core::domain::Bpm::new(300.0).unwrap(); // Fast tempo: 1 bar (16 steps) = 0.8s wall clock.
    project.bars = cadence_core::domain::BarCount::new(4).unwrap();

    let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&project_path));
    let mut app = crate::common::app_with_os_io(project, project_path, lib);
    let mut engine = AudioRuntime::start_with_samples(
        app.playback().audio_score().clone(),
        app.assets().resolved().bank(),
        true,
    )
    .unwrap();
    let mut hooks = RecordingTestHooks::default();

    // 1. Toggling audio recording before selecting an audio input device gives actionable guidance.
    let no_input_out = app
        .hardware(cadence_app::HardwareOp::ToggleAudioRecord)
        .unwrap();
    assert!(no_input_out.recording_command.is_none());
    assert!(
        app.status().contains("Select an Audio Input") || app.status().contains("Ctrl+d"),
        "expected actionable no-input guidance, got {:?}",
        app.status()
    );

    // 2. Configure input device, channel mode, software monitor, and latency trim.
    let out = app
        .hardware(cadence_app::HardwareOp::ConfigureAudioInput {
            device: cadence_app::AudioInputDeviceChoice::Named("Test Interface".into()),
            mode: None,
            latency_ms: None,
            monitor: None,
        })
        .unwrap();
    assert!(out.audio_reconfigure.is_none());
    assert!(out.audio_input_reconfigure.is_some());
    dispatch(&mut app, &mut engine, &mut hooks, out);
    assert_eq!(
        app.config().audio_input_device.as_deref(),
        Some("Test Interface")
    );

    let out = app
        .hardware(cadence_app::HardwareOp::ConfigureAudioInput {
            device: cadence_app::AudioInputDeviceChoice::Unchanged,
            mode: Some(AudioInputMode::Stereo),
            latency_ms: None,
            monitor: None,
        })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, out);
    assert_eq!(app.config().audio_input_mode, AudioInputMode::Stereo);

    // CycleInputMonitor cycles Off -> Auto -> On -> Off without disturbing output.
    let out = app
        .hardware(cadence_app::HardwareOp::CycleInputMonitor)
        .unwrap();
    assert!(out.audio_reconfigure.is_none());
    assert!(out.audio_input_reconfigure.is_some());
    dispatch(&mut app, &mut engine, &mut hooks, out);
    assert_eq!(app.config().audio_input_monitor, InputMonitorMode::Auto);

    let out = app
        .hardware(cadence_app::HardwareOp::ConfigureAudioInput {
            device: cadence_app::AudioInputDeviceChoice::Unchanged,
            mode: None,
            latency_ms: Some(2.5),
            monitor: None,
        })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, out);
    assert!((app.config().audio_input_latency_ms - 2.5).abs() < 1e-4);

    // Prime synthetic input stream so telemetry reports Running at 48 kHz.
    let chunk = synthetic_stereo_sine(512, 48_000, 440.0, 0.55);
    engine.inject_input_frames(&chunk, 48_000);
    app.observe_snapshot(&engine.snapshot());
    assert_eq!(engine.input_telemetry().status, AudioInputStatus::Running);

    // 3. Arm quantized 1-bar recording from stopped state.
    let arm_out = app
        .hardware(cadence_app::HardwareOp::StartAudioRecord(
            cadence_app::StartRecordingOpts {
                mode: None,
                target: None,
                place_in_arrange: None,
                bars: Some(1),
                name: Some("LeadTake".into()),
            },
        ))
        .unwrap();
    assert!(matches!(
        arm_out.recording_command,
        Some(RecordingHostCommand::Arm { .. })
    ));
    dispatch(&mut app, &mut engine, &mut hooks, arm_out);
    assert!(hooks.recorder.is_active());

    // Drive input frames across the 1-bar capture until punch-out + tail finalize cleanly.
    poll_until_recorded(
        &mut app,
        &mut engine,
        &mut hooks,
        &chunk,
        Duration::from_secs(6),
    );
    assert_eq!(app.recording().phase(), CapturePhase::Idle);

    // 4. Verify 24-bit stereo WAV on disk, Sampler Rack + trigger Node + Lane Placement at step 0.
    let rec_dir = dir.path().join("samples").join("recordings");
    let wavs: Vec<_> = std::fs::read_dir(&rec_dir)
        .expect("samples/recordings directory must exist")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "wav"))
        .collect();
    assert_eq!(wavs.len(), 1, "expected 1 recorded WAV file, got {wavs:?}");

    let wav_reader = hound::WavReader::open(&wavs[0]).unwrap();
    assert_eq!(wav_reader.spec().channels, 2);
    assert_eq!(wav_reader.spec().sample_rate, 48_000);
    assert_eq!(wav_reader.spec().bits_per_sample, 24);
    assert_eq!(wav_reader.spec().sample_format, hound::SampleFormat::Int);

    let rack = app
        .document()
        .project()
        .voice_racks()
        .find(|r| r.name == "LeadTake")
        .expect("LeadTake Sampler Voice Rack must be created");
    let sampler_path = rack
        .voice_patch()
        .expect("LeadTake voice patch")
        .first_zone()
        .modules()
        .iter()
        .find_map(|m| match &m.kind {
            ModuleKind::Sampler(smp) => smp.path.clone(),
            _ => None,
        })
        .expect("LeadTake zone must hold Sampler module with sample path");
    assert!(sampler_path.contains("samples/recordings/"));
    assert!(
        !app.assets().resolved().bank().is_empty(),
        "recorded WAV must be loaded into live SampleBank"
    );

    // Verify arranged Placement landed on bar 1 (step 0) on LeadTake's lane.
    let lane = app
        .document()
        .project()
        .lanes
        .iter()
        .find(|l| l.rack == rack.id)
        .expect("lane must be created for LeadTake");
    let placement = lane
        .placements
        .first()
        .expect("arranged Placement must exist for LeadTake");
    assert!(
        app.document().project().node(placement.node).is_some(),
        "trigger Node must exist for LeadTake placement"
    );
    assert_eq!(placement.start_step, 0);

    // 5. Offline-render the project and confirm the recorded clip plays back audibly!
    let compiled = app.document().project().compile().unwrap();
    let report =
        render_measure_report(&compiled, app.assets().resolved().bank(), 1, 24_000).unwrap();
    assert!(
        report.output.peak[0] > 0.05 && report.output.peak[1] > 0.05,
        "recorded 24-bit clip must play back audibly through Sampler Rack: peak={:?}",
        report.output.peak
    );

    // 6. Verify single-transaction Undo and Redo.
    let undo_out = app.author(cadence_app::HistoryStep::Undo).unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, undo_out);
    assert!(
        app.document()
            .project()
            .voice_racks()
            .all(|r| r.name != "LeadTake"),
        "Undo must cleanly remove recorded LeadTake Voice Rack"
    );
    let redo_out = app.author(cadence_app::HistoryStep::Redo).unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, redo_out);
    assert!(
        app.document()
            .project()
            .voice_racks()
            .any(|r| r.name == "LeadTake"),
        "Redo must cleanly restore recorded LeadTake Voice Rack"
    );

    // 7. Verify control protocol `meters` & action responses expose `audio_input` JSON.
    let mut ctx = HostRequestContext {
        audio: Some(&mut engine),
        default_ear_path: dir.path().join("ear.wav"),
        default_eye_path: dir.path().join("eye.png"),
        live_tap_busy: None,
        capture_screenshot: None,
    };
    let meters_val =
        match execute_host_request_bytes(&mut app, br#"{"meters":true}"#, &mut ctx, &mut hooks) {
            HostRequestOutcome::Immediate { response, .. } => response,
            _ => panic!("expected Immediate meters response"),
        };
    assert_eq!(meters_val["ok"], true);
    assert_eq!(meters_val["audio_input"]["status"], "running");
    assert_eq!(meters_val["audio_input"]["sample_rate"], 48_000);
    assert_eq!(meters_val["audio_input"]["mode"], "stereo");
    assert_eq!(meters_val["audio_input"]["monitor_mode"], "auto");

    let action_val = match execute_host_request_bytes(
        &mut app,
        br#"{"action":{"op":"configure_audio_input","monitor":"on"}}"#,
        &mut ctx,
        &mut hooks,
    ) {
        HostRequestOutcome::Immediate { response, .. } => response,
        _ => panic!("expected Immediate action response"),
    };
    assert_eq!(action_val["ok"], true);
    assert_eq!(action_val["transport"]["audio_input"]["status"], "running");
    assert_eq!(action_val["transport"]["audio_input"]["monitor_mode"], "on");
    assert_eq!(
        action_val["transport"]["audio_input"]["capture_phase"],
        "idle"
    );
}

#[test]
fn free_time_count_in_rack_zone_and_record_workflow_dialog_all_work() {
    let dir = tempfile::tempdir().unwrap();
    let project_path = dir.path().join("modes.json");
    let mut project = Project::empty();
    project.bpm = cadence_core::domain::Bpm::new(300.0).unwrap();
    project.bars = cadence_core::domain::BarCount::new(4).unwrap();

    let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&project_path));
    let mut app = crate::common::app_with_os_io(project, project_path, lib);
    let mut engine = AudioRuntime::start_with_samples(
        app.playback().audio_score().clone(),
        app.assets().resolved().bank(),
        true,
    )
    .unwrap();
    let mut hooks = RecordingTestHooks::default();

    let out = app
        .hardware(cadence_app::HardwareOp::ConfigureAudioInput {
            device: cadence_app::AudioInputDeviceChoice::Named("Test Interface".into()),
            mode: None,
            latency_ms: Some(40.0),
            monitor: None,
        })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, out);

    let chunk = synthetic_stereo_sine(600, 48_000, 330.0, 0.5);
    engine.inject_input_frames(&chunk, 48_000);
    app.observe_snapshot(&engine.snapshot());

    // 1. Free-time recording does NOT start transport and preserves exact frames.
    assert!(!app.playback().playing());
    let out = app
        .hardware(cadence_app::HardwareOp::StartAudioRecord(
            cadence_app::StartRecordingOpts {
                mode: Some(RecordingMode::Free),
                target: None,
                place_in_arrange: None,
                bars: None,
                name: Some("FreeClip".into()),
            },
        ))
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, out);
    assert!(
        !app.playback().playing(),
        "free-time recording must not force transport play"
    );
    assert_eq!(
        engine.input_telemetry().capture_phase,
        CapturePhase::Recording
    );

    // Inject 4 exact chunks (2400 frames) then toggle recording off!
    for _ in 0..4 {
        engine.inject_input_frames(&chunk, 48_000);
        let (_, fu) = hooks.recorder.poll(&mut app, &mut engine);
        if let Some(o) = fu {
            dispatch(&mut app, &mut engine, &mut hooks, o);
        }
    }
    let stop_out = app
        .hardware(cadence_app::HardwareOp::ToggleAudioRecord)
        .unwrap();
    assert!(matches!(
        stop_out.recording_command,
        Some(RecordingHostCommand::Stop { .. })
    ));
    dispatch(&mut app, &mut engine, &mut hooks, stop_out);

    // Drain any Finishing tail cleanly and finalize.
    engine.force_seal_capture();
    let (_, fu) = hooks.recorder.poll(&mut app, &mut engine);
    if let Some(o) = fu {
        dispatch(&mut app, &mut engine, &mut hooks, o);
    }
    assert!(!hooks.recorder.is_active());
    let free_rack = app
        .document()
        .project()
        .voice_racks()
        .find(|r| r.name == "FreeClip")
        .expect("FreeClip Sampler Voice Rack must be created");
    let free_rack_id = free_rack.id;
    let free_smp_frames = free_rack
        .voice_patch()
        .expect("FreeClip voice patch")
        .first_zone()
        .modules()
        .iter()
        .find_map(|m| match &m.kind {
            ModuleKind::Sampler(smp) => Some(smp.sample_end),
            _ => None,
        })
        .expect("FreeClip sampler frames");
    assert_eq!(
        free_smp_frames, 2400,
        "Free mode must preserve full captured frame count without latency trimming"
    );

    // Reset latency trim back to 0 for subsequent tests.
    let out = app
        .hardware(cadence_app::HardwareOp::ConfigureAudioInput {
            device: cadence_app::AudioInputDeviceChoice::Unchanged,
            mode: None,
            latency_ms: Some(0.0),
            monitor: None,
        })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, out);

    // 2. Count-in recording: stays Armed across 1 bar, then records 1 bar.
    let out = app
        .hardware(cadence_app::HardwareOp::StartAudioRecord(
            cadence_app::StartRecordingOpts {
                mode: Some(RecordingMode::CountIn),
                target: None,
                place_in_arrange: None,
                bars: Some(1),
                name: Some("CountTake".into()),
            },
        ))
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, out);
    assert_eq!(engine.input_telemetry().capture_phase, CapturePhase::Armed);
    poll_until_recorded(
        &mut app,
        &mut engine,
        &mut hooks,
        &chunk,
        Duration::from_secs(8),
    );
    assert!(
        app.document()
            .project()
            .voice_racks()
            .any(|r| r.name == "CountTake"),
        "CountTake must land after 1-bar count-in + 1-bar capture"
    );
    let stop_transport = app
        .live(cadence_app::LiveOp::Play { playing: false })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, stop_transport);

    // 3. Target RackZone recording replaces the existing zone sample in place.
    let rack_count_before = app.document().project().voice_rack_count();
    let zone_out = app
        .hardware(cadence_app::HardwareOp::StartAudioRecord(
            cadence_app::StartRecordingOpts {
                mode: None,
                target: Some(BounceTarget::ReplaceZone {
                    rack: free_rack_id,
                    zone_id: app
                        .document()
                        .project()
                        .voice_patch(free_rack_id)
                        .unwrap()
                        .first_zone()
                        .id(),
                    zone_name: None,
                }),
                place_in_arrange: Some(false),
                bars: None,
                name: None,
            },
        ))
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, zone_out);
    // Inject frames and stop after a few blocks.
    for _ in 0..8 {
        engine.inject_input_frames(&chunk, 48_000);
        app.observe_snapshot(&engine.snapshot());
        let (_, fu) = hooks.recorder.poll(&mut app, &mut engine);
        if let Some(o) = fu {
            dispatch(&mut app, &mut engine, &mut hooks, o);
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    let stop_out = app
        .hardware(cadence_app::HardwareOp::StopAudioRecord)
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, stop_out);
    engine.force_seal_capture();
    let (_, fu) = hooks.recorder.poll(&mut app, &mut engine);
    if let Some(o) = fu {
        dispatch(&mut app, &mut engine, &mut hooks, o);
    }
    assert!(!hooks.recorder.is_active());
    assert_eq!(
        app.document().project().voice_rack_count(),
        rack_count_before,
        "recording into an existing RackZone must update in place without spawning a new Voice Rack"
    );
    let stop_transport = app
        .live(cadence_app::LiveOp::Play { playing: false })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, stop_transport);

    // 4. `t r e` opens the Record workflow dialog (`WorkflowKind::Record`) and Enter arms cleanly!
    let dlg_out = press_merged(&mut app, ["t", "r", "e"]);
    assert!(dlg_out.recording_command.is_none());
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    let commit_out = press_merged(&mut app, ["Enter"]);
    assert!(matches!(
        commit_out.recording_command,
        Some(RecordingHostCommand::Arm { .. })
    ));
    dispatch(&mut app, &mut engine, &mut hooks, commit_out);
    assert!(hooks.recorder.is_active());
    // Cancel via `Action::CancelAudioRecord` discards cleanly.
    let cancel_out = app
        .hardware(cadence_app::HardwareOp::CancelAudioRecord)
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, cancel_out);
    assert!(!hooks.recorder.is_active());
    assert_eq!(engine.input_telemetry().capture_phase, CapturePhase::Idle);
}

#[test]
fn stopped_transport_recording_preserves_active_loop_region_across_quantized_and_count_in() {
    let dir = tempfile::tempdir().unwrap();
    let project_path = dir.path().join("loop_rec.json");
    let mut project = Project::empty();
    project.bpm = cadence_core::domain::Bpm::new(300.0).unwrap();
    project.bars = cadence_core::domain::BarCount::new(4).unwrap();

    let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&project_path));
    let mut app = crate::common::app_with_os_io(project, project_path, lib);
    let mut engine = AudioRuntime::start_with_samples(
        app.playback().audio_score().clone(),
        app.assets().resolved().bank(),
        true,
    )
    .unwrap();
    let mut hooks = RecordingTestHooks::default();

    let out = app
        .hardware(cadence_app::HardwareOp::ConfigureAudioInput {
            device: cadence_app::AudioInputDeviceChoice::Named("Test Interface".into()),
            mode: None,
            latency_ms: None,
            monitor: None,
        })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, out);
    let chunk = synthetic_stereo_sine(512, 48_000, 440.0, 0.5);
    engine.inject_input_frames(&chunk, 48_000);
    app.observe_snapshot(&engine.snapshot());

    // 1. Set and activate a 1-bar loop on bar 2 ([16, 32)) while stopped, then arm quantized recording.
    let loop_out = app
        .live(cadence_app::LoopChange::Span {
            start: 16,
            length: 16,
        })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, loop_out);
    assert_eq!(app.playback().playing_loop(), Some((16, 32)));
    assert!(!app.playback().playing());

    let arm_out = app
        .hardware(cadence_app::HardwareOp::ToggleAudioRecord)
        .unwrap();
    let req = match &arm_out.recording_command {
        Some(RecordingHostCommand::Arm { request }) => (**request).clone(),
        other => panic!("expected RecordingHostCommand::Arm, got {other:?}"),
    };
    assert_eq!(req.punch_in_song_step, 16);
    assert_eq!(req.punch_out_abs_step, Some(req.punch_in_abs_step + 16));
    assert_eq!(
        app.playback().playing_loop(),
        Some((16, 32)),
        "starting quantized recording from stopped transport must preserve active loop region"
    );
    dispatch(&mut app, &mut engine, &mut hooks, arm_out);

    poll_until_recorded(
        &mut app,
        &mut engine,
        &mut hooks,
        &chunk,
        Duration::from_secs(8),
    );
    assert_eq!(
        app.playback().playing_loop(),
        Some((16, 32)),
        "active loop region must remain intact after quantized loop recording finishes"
    );
    let landed_placement = app
        .document()
        .project()
        .lanes
        .iter()
        .flat_map(|l| l.placements.iter())
        .next()
        .expect("landed loop recording placement");
    assert_eq!(landed_placement.start_step, 16);

    // Stop transport cleanly before testing 1-bar count-in on bar 2.
    let stop_out = app
        .live(cadence_app::LiveOp::Play { playing: false })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, stop_out);
    assert!(!app.playback().playing());
    assert_eq!(app.playback().playing_loop(), Some((16, 32)));

    // 2. Count-in recording on bar 2 leads in from bar 1 (step 0), preserves loop [16, 32),
    //    and punches in right at bar 2 (step 16).
    let ci_out = app
        .hardware(cadence_app::HardwareOp::StartAudioRecord(
            cadence_app::StartRecordingOpts {
                mode: Some(RecordingMode::CountIn),
                target: None,
                place_in_arrange: None,
                bars: None,
                name: Some("LoopCountIn".into()),
            },
        ))
        .unwrap();
    let ci_req = match &ci_out.recording_command {
        Some(RecordingHostCommand::Arm { request }) => (**request).clone(),
        other => panic!("expected RecordingHostCommand::Arm, got {other:?}"),
    };
    assert_eq!(ci_req.punch_in_song_step, 16);
    assert_eq!(
        ci_req.punch_out_abs_step,
        Some(ci_req.punch_in_abs_step + 16)
    );
    assert_eq!(app.playback().playing_loop(), Some((16, 32)));
    assert_eq!(
        app.playback().song_step_heard(),
        0,
        "count-in before bar 2 loop must cue bar 1 (step 0) as lead-in"
    );
    let cancel_out = app
        .hardware(cadence_app::HardwareOp::CancelAudioRecord)
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, cancel_out);
    let stop_out = app
        .live(cadence_app::LiveOp::Play { playing: false })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, stop_out);

    // 3. Count-in recording on bar 1–2 loop ([0, 32)) cues bar 2 (step 16) so the 1-bar count-in
    //    wraps directly onto bar 1 (step 0) while preserving loop [0, 32).
    let loop_bar1 = app
        .live(cadence_app::LoopChange::Span {
            start: 0,
            length: 32,
        })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, loop_bar1);
    assert_eq!(app.playback().playing_loop(), Some((0, 32)));
    assert!(!app.playback().playing());

    let bar1_ci = app
        .hardware(cadence_app::HardwareOp::StartAudioRecord(
            cadence_app::StartRecordingOpts {
                mode: Some(RecordingMode::CountIn),
                target: None,
                place_in_arrange: None,
                bars: None,
                name: Some("Bar1Loop".into()),
            },
        ))
        .unwrap();
    let bar1_req = match &bar1_ci.recording_command {
        Some(RecordingHostCommand::Arm { request }) => (**request).clone(),
        other => panic!("expected RecordingHostCommand::Arm, got {other:?}"),
    };
    assert_eq!(app.playback().playing_loop(), Some((0, 32)));
    assert_eq!(
        app.playback().song_step_heard(),
        16,
        "count-in into bar 1–2 loop must cue bar 2 (step 16) to wrap onto bar 1"
    );
    assert_eq!(bar1_req.punch_in_song_step, 0);
    assert_eq!(
        bar1_req.punch_out_abs_step,
        Some(bar1_req.punch_in_abs_step + 32)
    );
    let cancel_out = app
        .hardware(cadence_app::HardwareOp::CancelAudioRecord)
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, cancel_out);
    let stop_out = app
        .live(cadence_app::LiveOp::Play { playing: false })
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, stop_out);

    // 4. All-zero capture surfaces an actionable OS Microphone permission warning,
    //    and opening Sample Browser from the landed Sampler jumps straight to the file.
    let out = app
        .hardware(cadence_app::HardwareOp::StartAudioRecord(
            cadence_app::StartRecordingOpts {
                mode: Some(RecordingMode::Free),
                target: None,
                place_in_arrange: None,
                bars: None,
                name: Some("SilentTake".into()),
            },
        ))
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, out);
    let zeros = vec![[0.0_f32, 0.0_f32]; 512];
    for _ in 0..4 {
        engine.inject_input_frames(&zeros, 48_000);
        let (_, fu) = hooks.recorder.poll(&mut app, &mut engine);
        if let Some(o) = fu {
            dispatch(&mut app, &mut engine, &mut hooks, o);
        }
    }
    let stop_rec = app
        .hardware(cadence_app::HardwareOp::StopAudioRecord)
        .unwrap();
    dispatch(&mut app, &mut engine, &mut hooks, stop_rec);
    engine.force_seal_capture();
    let (_, fu) = hooks.recorder.poll(&mut app, &mut engine);
    if let Some(o) = fu {
        dispatch(&mut app, &mut engine, &mut hooks, o);
    }
    assert!(
        app.status().contains("all zeros") && app.status().contains("Microphone"),
        "expected actionable all-zeros microphone permission warning, got {:?}",
        app.status()
    );
    // `Ctrl+b` on the opened Sampler Rack opens Sample Browser positioned on the recorded WAV!
    let _ = press_merged(&mut app, ["Ctrl+b"]);
    let bv = app
        .projection(&Default::default())
        .sample_browser()
        .expect("Sample Browser must open");
    let selected_label = bv
        .entries
        .iter()
        .find(|e| e.selected)
        .map(|e| e.label.clone())
        .expect("recorded WAV must be highlighted in Sample Browser");
    assert!(
        selected_label.contains("silenttake"),
        "expected Sample Browser cursor on silenttake WAV, got {:?}",
        selected_label
    );
}
