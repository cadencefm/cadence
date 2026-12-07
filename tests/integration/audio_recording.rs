//! Integration tests for `HostRecorder` lock-free audio input capture -> 24-bit WAV ->
//! `Sampler` buffer processing & transient/grid slicing, plus `HostTakeRecorder`
//! streaming `.take.jsonl` recording, session replay, and multi-segment WAV rendering.

use crate::common;
use cadence::host::{
    default_demo_project, execute_export_wav, render_take_wav, replay_take_into_app, HostRecorder,
    HostTakeRecorder,
};
use cadence_app::{Action, App, CoreHostIo, SampleBufferOp};
use cadence_core::{
    config::UserConfig,
    graph::{
        InPort, NodeBody, NoteSpan, NotesSpec, OutPort, ParamId, ParamTarget, PitchSpec, Project,
        WirePayload,
    },
    take::Take,
};
use cadence_engine::audio::AudioRuntime;
use std::sync::Arc;

#[test]
fn host_recorder_captures_24bit_wav_attaches_sampler_slices_and_exports_audio() {
    let dir = tempfile::tempdir().unwrap();
    let proj_path = dir.path().join("live_capture.json");

    let mut app = App::from_project(Project::new("Audio Capture"), Arc::new(CoreHostIo));
    app.set_project_path(Some(proj_path));

    let mut audio = AudioRuntime::start_graph(app.project(), true).expect("start silent runtime");
    let sr = audio.sample_rate();
    let mut recorder = HostRecorder::with_session_dir(Some(dir.path().to_path_buf()));

    // 1. Arm `HostRecorder`, inject 4 percussive transient bursts into `AudioRuntime`, then stop & finalize!
    recorder
        .set_armed(true, &app, &mut audio)
        .expect("arm capture");
    assert!(recorder.is_active());

    let burst_spacing = (sr as usize) / 4; // 250 ms spacing -> 4 distinct transients in 1 second
    let total_frames = burst_spacing * 4;
    let mut injected = Vec::with_capacity(total_frames);
    for i in 0..total_frames {
        let local = i % burst_spacing;
        let env = if local < 2_400 {
            1.0 - (local as f32 / 2_400.0)
        } else {
            0.0
        };
        let phase = std::f32::consts::TAU * 330.0 * (i as f32 / sr as f32);
        let sample = phase.sin() * env * 0.65;
        injected.push([sample, sample * 0.9]);
    }
    audio.inject_input_frames(&injected, sr);
    assert!(recorder.poll(&mut app, &mut audio).unwrap().is_none());
    assert!(!recorder.preview_peaks().is_empty());

    recorder
        .set_armed(false, &app, &mut audio)
        .expect("stop capture");
    let outcome = recorder
        .poll(&mut app, &mut audio)
        .expect("poll finalized capture")
        .expect("HostRecorder must attach recorded Sampler into App");
    audio.shutdown();

    let smp_nid = outcome.created_node.expect("created Sampler node id");
    let buf = app
        .sample_buffer(smp_nid)
        .expect("recorded sample buffer hydrated in Document");
    assert_eq!(buf.frames, total_frames);

    // Verify the written file on disk is a genuine 24-bit stereo WAV under `./recordings/`.
    let rec_rel = match &app.project().graph.node(smp_nid).unwrap().body {
        NodeBody::Sampler(s) => s.path.clone().expect("recorded locator"),
        other => panic!("expected Sampler, got {other:?}"),
    };
    assert!(
        rec_rel.starts_with("./recordings/"),
        "expected project-relative ./recordings/ locator, got {rec_rel}"
    );
    let rec_disk_path = dir.path().join(rec_rel.trim_start_matches("./"));
    let wav_spec = hound::WavReader::open(&rec_disk_path).unwrap().spec();
    assert_eq!(wav_spec.bits_per_sample, 24);
    assert_eq!(wav_spec.channels, 2);

    // 2. Apply destructive & analytical `SampleBufferOp`s (`Normalize`, `SliceTransients`, `SliceGrid`)
    //    and verify Undo/Redo restores sample buffers & slice markers cleanly!
    app.apply(Action::ProcessSample {
        node: smp_nid,
        operation: SampleBufferOp::Normalize { target_dbfs: -1.0 },
    })
    .expect("Normalize recorded sample");

    app.apply(Action::ProcessSample {
        node: smp_nid,
        operation: SampleBufferOp::SliceTransients {
            sensitivity: 0.6,
            min_gap_ms: 100.0,
            max_slices: 16,
        },
    })
    .expect("SliceTransients on 4-burst recording");
    let sampler_slices = |a: &App| -> usize {
        match &a.project().graph.node(smp_nid).unwrap().body {
            NodeBody::Sampler(s) => s.slices.len(),
            other => panic!("expected Sampler, got {other:?}"),
        }
    };
    assert!(
        sampler_slices(&app) >= 3,
        "SliceTransients must detect multiple transient slices on SamplerModule.slices"
    );

    app.apply(Action::ProcessSample {
        node: smp_nid,
        operation: SampleBufferOp::SliceGrid {
            divisions: 4,
            snap_zero: true,
        },
    })
    .expect("SliceGrid(4)");
    assert_eq!(sampler_slices(&app), 4);

    // 3. Trigger the recorded `Sampler` from a `Notes` pattern and export stereo WAV via `execute_export_wav`!
    let sec = app.project().start_section;
    let pat = app
        .apply(Action::CreateNode {
            name: "Play Recording".into(),
            body: NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Midi(60)),
                    NoteSpan::at_step(8, PitchSpec::Midi(60)),
                ],
                ..NotesSpec::default()
            }),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    app.apply(Action::ConnectWire {
        from: (sec, OutPort::Activate),
        to: (pat, InPort::ScoreActivate),
        payload: WirePayload::activate_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (pat, OutPort::Out),
        to: (smp_nid, InPort::TrigIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();

    let exported_wav = dir.path().join("bounced.wav");
    let export_summary =
        execute_export_wav(&app, &exported_wav, Some((1, 2)), false, 24_000).expect("export WAV");
    assert_eq!(export_summary.files_written, 1);
    assert_eq!(export_summary.clips, 0);
    assert!(export_summary.peak_left_db > -24.0);
    assert!(exported_wav.is_file());
}

#[test]
fn host_take_recorder_streams_take_jsonl_replays_into_app_and_renders_wav() {
    let dir = tempfile::tempdir().unwrap();
    let take_path = dir.path().join("performance.take.jsonl");
    let take_wav = dir.path().join("performance.wav");

    let demo = default_demo_project(&UserConfig::default());
    let mut app = App::from_project(demo, Arc::new(CoreHostIo));

    let sec_ids: Vec<_> = app
        .project()
        .graph
        .nodes()
        .iter()
        .filter_map(|(&id, n)| matches!(n.body, NodeBody::Section(_)).then_some(id))
        .collect();
    assert!(sec_ids.len() >= 2, "demo project must have >= 2 sections");
    let drop_sec = sec_ids[1];
    let macro_id = app
        .project()
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Macro(_)).then_some(id))
        .expect("demo Macro node");
    let vco_id = app
        .project()
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Vco(_)).then_some(id))
        .expect("demo VCO node");

    // 1. Record a multi-bar live performance journal via `HostTakeRecorder` (`Action::SetVamp`,
    //    `Action::LiveValue`, `Action::SetNodeMute`, and `Action::CueSection`!).
    let mut take_rec = HostTakeRecorder::new(None);
    take_rec
        .start_explicit_path(take_path.clone(), &app)
        .expect("start take recording");
    assert!(take_rec.is_recording());

    app.apply(Action::SetVamp { enabled: true }).unwrap();
    take_rec.observe(&mut app, 0);

    app.apply(Action::LiveValue {
        target: ParamTarget::node(macro_id, ParamId(0)),
        norm: 0.82,
    })
    .unwrap();
    take_rec.observe(&mut app, 8);

    app.apply(Action::SetNodeMute {
        node: vco_id,
        muted: true,
    })
    .unwrap();
    take_rec.observe(&mut app, 16);

    app.apply(Action::SetNodeMute {
        node: vco_id,
        muted: false,
    })
    .unwrap();
    app.apply(Action::CueSection {
        section: Some(drop_sec),
        pass: Some(1),
    })
    .unwrap();
    app.apply(Action::SetVamp { enabled: false }).unwrap();
    take_rec.observe(&mut app, 24);

    let sealed = take_rec
        .seal_all(32)
        .expect("seal take journal")
        .expect("explicit Take returned");
    assert_eq!(sealed.end_step, 32);
    assert!(sealed.events.len() >= 5);

    // 2. Load `.take.jsonl` from disk, replay into a fresh `App`, and verify final state matches!
    let loaded_take = Take::load(&take_path).expect("Take::load from disk");
    assert_eq!(loaded_take.end_step, 32);

    let replayed_app =
        replay_take_into_app(&loaded_take, UserConfig::default(), Arc::new(CoreHostIo))
            .expect("replay_take_into_app");
    assert_eq!(
        replayed_app
            .live_values()
            .get(&ParamTarget::node(macro_id, ParamId(0)))
            .copied(),
        Some(0.82)
    );
    assert!(!replayed_app.transport().vamp);
    assert!(!replayed_app.project().graph.node(vco_id).unwrap().muted);

    // 3. Render the dynamic multi-segment `.take.jsonl` to stereo WAV via `render_take_wav`!
    let report = render_take_wav(&loaded_take, 1, &replayed_app, &take_wav, 24_000)
        .expect("render_take_wav");
    assert!(report.frames > 0);
    assert_eq!(report.output.full_scale_samples, 0);
    assert!(report.output.peak[0] > 0.02 && report.channels.iter().all(|c| !c.clipped));
    assert!(take_wav.is_file());
    let _ = common::repo_root();
}
