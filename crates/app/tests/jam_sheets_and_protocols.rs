//! Integration tests for `JamController` (`;` / `g -> p` / `Ctrl+Shift+j` chromatic &
//! scale-degree performance, `Release` gate tracking, Accent, target cycling, and armed
//! live capture into `Notes`), composable Dual-Pane `Sheet` (`g,`, `gd`, `gs`, `:`, `?`),
//! `KeySequence` serde validation, and `CoreHostIo` / `MemoryHostIo` persistence & `.rbs` import.

use cadence_app::{
    Action, App, AudioTelemetry, CoreHostIo, HostCommand, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, KeySequence, KeyStep, MemoryHostIo, SheetBody, SheetKind,
};
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::graph::{
    ChordVoicing, InPort, NodeBody, OutPort, PitchSpec, Project, SafeTag, WirePayload,
};
use cadence_core::rack::{SamplerModule, VcoModule};
use cadence_core::runtime::{AudioDeviceInfo, AudioInventory, MidiMessage};
use cadence_core::sampler::{SampleData, SampleMetadata, PEAK_BINS};
use std::path::PathBuf;
use std::sync::Arc;

fn make_mono_sample(name: &str, sr: u32, mono: Vec<f32>) -> Arc<SampleData> {
    let frames = mono.len();
    let peaks = compute_waveform_peaks_window(&mono, None, 0, frames, PEAK_BINS).into_boxed_slice();
    Arc::new(SampleData {
        path_label: name.to_string(),
        resolved_path: PathBuf::from(format!("/virtual/song_dir/samples/{name}")),
        name: name.to_string(),
        sample_rate: sr,
        channels: 1,
        frames,
        left: mono.into_boxed_slice(),
        right: None,
        peaks,
        meta: SampleMetadata::default(),
    })
}

fn press_steps(app: &mut App, strokes: &[&str]) {
    let seq = KeySequence::from_steps(strokes.iter().copied()).expect("valid key sequence");
    app.handle_key_sequence(&seq);
}

#[test]
fn jam_chromatic_gate_release_scale_chords_accent_and_target_cycler() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Jam Rig");
    let master = proj.graph.master_bus_id().unwrap();
    let vco_a = proj
        .graph
        .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let vco_b = proj
        .graph
        .insert_node("Bass VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    for v in [vco_a, vco_b] {
        proj.graph
            .connect_wire(
                (v, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
    }

    let mut app = App::from_project(proj, io);
    app.commit_center(vco_a);

    // Open Jam HUD via `;`.
    press_steps(&mut app, &[";"]);
    assert!(app.jam.is_open());
    assert_eq!(app.mode_name(), "JAM");

    // 1. Press `'z'` (C4 = MIDI 60) interactively -> emits LiveNoteOn and holds voice until Release!
    let on_out = app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('z'),
        KeyModifiers::NONE,
        KeyEventKind::Press,
    ));
    assert!(on_out.commands.iter().any(|c| matches!(
        c,
        HostCommand::LiveNoteOn {
            target,
            midi_note: 60,
            velocity,
        } if *target == vco_a && *velocity < 1.0
    )));
    assert_eq!(app.jam.held.len(), 1);

    // OS Repeat on held key must NOT retrigger envelope!
    let rep_out = app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('z'),
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ));
    assert!(rep_out.commands.is_empty());

    // Release `'z'` -> emits LiveNoteOff and clears held map!
    let off_out = app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('z'),
        KeyModifiers::NONE,
        KeyEventKind::Release,
    ));
    assert!(off_out.commands.iter().any(|c| matches!(
        c,
        HostCommand::LiveNoteOff {
            target,
            midi_note: 60,
        } if *target == vco_a
    )));
    assert!(app.jam.held.is_empty());

    // 2. Shift+z triggers full-velocity Accent (`velocity == 1.0`), and `>` shifts octave up (`C5 = 72`)!
    press_steps(&mut app, &[">"]);
    let accent_out = app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('z'),
        KeyModifiers::SHIFT,
        KeyEventKind::Press,
    ));
    assert!(accent_out.commands.iter().any(|c| matches!(
        c,
        HostCommand::LiveNoteOn {
            midi_note: 72,
            velocity,
            ..
        } if (*velocity - 1.0).abs() < 1e-6
    )));
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('z'),
        KeyModifiers::NONE,
        KeyEventKind::Release,
    ));

    // 3. Chord latch (`/`) -> `Triad` + scale degree `'1'` emits 3 triad voices simultaneously!
    press_steps(&mut app, &["/"]);
    assert_eq!(app.jam.chord_latch, ChordVoicing::Triad);
    let chord_out = app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('1'),
        KeyModifiers::NONE,
        KeyEventKind::Press,
    ));
    let chord_on_count = chord_out
        .commands
        .iter()
        .filter(|c| matches!(c, HostCommand::LiveNoteOn { .. }))
        .count();
    assert_eq!(
        chord_on_count, 3,
        "Triad chord latch emits 3 diatonic voices"
    );
    app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('1'),
        KeyModifiers::NONE,
        KeyEventKind::Release,
    ));

    // 4. `Tab` cycles Jam synth target from `vco_a` to `vco_b`!
    press_steps(&mut app, &["Tab"]);
    let target_b_out = app.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('c'),
        KeyModifiers::NONE,
        KeyEventKind::Press,
    ));
    assert!(target_b_out.commands.iter().any(|c| matches!(
        c,
        HostCommand::LiveNoteOn { target, .. } if *target == vco_b
    )));

    // Toggle Jam closed via `Ctrl+Shift+j` -> auto-releases any held notes!
    let close_out = app.handle_key(KeyEvent::new(
        KeyCode::Char('j'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    ));
    assert!(!app.jam.is_open());
    assert!(close_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::LiveNoteOff { .. })));
}

#[test]
fn jam_live_capture_into_notes_and_auto_spawn_on_bare_synth() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Live Capture");
    let master = proj.graph.master_bus_id().unwrap();
    let bare_vco = proj
        .graph
        .insert_node("Bare VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (bare_vco, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let mut app = App::from_project(proj, io);
    app.commit_center(bare_vco);
    assert_eq!(
        app.project()
            .graph
            .nodes()
            .values()
            .filter(|n| matches!(n.body, NodeBody::Notes(_)))
            .count(),
        0
    );

    // Arm Record (`t -> r`), open Jam via `g -> p`, set micro-timing fraction `0.25`, press `'z'`,
    // advance `"3 steps"`, and release `'z'`!
    press_steps(&mut app, &["t", "r", "g", "p"]);
    assert!(app.transport.record_armed);
    assert!(app.jam.is_open());

    app.transport.step = 2;
    app.transport.step_fraction = 0.25;
    let seq_on = KeySequence::from_steps([KeyStep::event("Shift+z", KeyEventKind::Press)]).unwrap();
    app.handle_key_sequence(&seq_on);

    app.advance("3 steps").unwrap();
    app.transport.step_fraction = 0.0;
    let seq_off = KeySequence::from_steps([KeyStep::event("z", KeyEventKind::Release)]).unwrap();
    app.handle_key_sequence(&seq_off);

    // Verify a `Notes` node was auto-spawned, wired to `bare_vco`, and captured step=2, micro=+25, vel=1.0, gate=3.0!
    let notes_id = app
        .project()
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Notes(_)).then_some(id))
        .expect("Live capture auto-spawned Notes node for bare synth");
    assert!(app
        .project()
        .graph
        .wires()
        .values()
        .any(|w| w.from.0 == notes_id && w.to == (bare_vco, InPort::PitchCv)));

    let NodeBody::Notes(ns) = &app.project().graph.node(notes_id).unwrap().body else {
        unreachable!()
    };
    assert_eq!(ns.events.len(), 1);
    let ev = &ns.events[0];
    assert_eq!(ev.step, 2);
    assert_eq!(ev.micro, 25);
    assert_eq!(ev.pitch, PitchSpec::Midi(60));
    assert!((ev.velocity - 1.0).abs() < 1e-6);
    assert!((ev.gate - 3.0).abs() < 1e-4);

    // Bar 2+ (`step = 18 -> 21`, wrapping to `step = 2` on 16-step `Notes`) preserves exact `3.0` gate!
    app.transport.step = 18;
    app.transport.step_fraction = 0.0;
    let bar2_on = KeySequence::from_steps([KeyStep::event("c", KeyEventKind::Press)]).unwrap();
    app.handle_key_sequence(&bar2_on);
    app.advance("3 steps").unwrap();
    let bar2_off = KeySequence::from_steps([KeyStep::event("c", KeyEventKind::Release)]).unwrap();
    app.handle_key_sequence(&bar2_off);

    let NodeBody::Notes(ns_bar2) = &app.project().graph.node(notes_id).unwrap().body else {
        unreachable!()
    };
    let ev_bar2 = ns_bar2
        .events
        .iter()
        .find(|e| e.pitch == PitchSpec::Midi(64))
        .expect("Bar-2 note recorded at wrapped step 2");
    assert_eq!(ev_bar2.step, 2);
    assert!(
        (ev_bar2.gate - 3.0).abs() < 1e-4,
        "Bar-2 release must compute gate from absolute press_step (18 -> 21 = 3.0), got {}",
        ev_bar2.gate
    );
}

#[test]
fn hardware_midi_live_capture_on_bare_synth_and_vamp_transport_wrap() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("MIDI Capture & Vamp");
    let sec_a = proj.start_section;
    let sec_b = proj
        .graph
        .insert_node(
            "Outro",
            NodeBody::Section(cadence_core::graph::SectionSpec::default()),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sec_a, OutPort::Out),
            (sec_b, InPort::ScoreIn),
            WirePayload::Score(cadence_core::graph::ScoreEdge::default()),
        )
        .unwrap();
    let master = proj.graph.master_bus_id().unwrap();
    let bare_vco = proj
        .graph
        .insert_node("MIDI VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (bare_vco, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let mut app = App::from_project(proj, io);
    app.commit_center(bare_vco);
    app.apply(Action::ToggleAudioRecord { armed: Some(true) })
        .unwrap();

    // Send hardware MIDI NoteOn on bar 2 (`step = 20`, `step_fraction = 0.20`), advance 3 steps, then NoteOff!
    app.transport.step = 20;
    app.transport.step_fraction = 0.20;
    let on_out = app.handle_midi(MidiMessage::NoteOn {
        channel: 0,
        note: 67,
        velocity: 100,
    });
    assert!(on_out.commands.iter().any(|c| matches!(
        c,
        HostCommand::LiveNoteOn {
            target,
            midi_note: 67,
            ..
        } if *target == bare_vco
    )));

    app.advance("3 steps").unwrap();
    app.transport.step_fraction = 0.0;
    let off_out = app.handle_midi(MidiMessage::NoteOff {
        channel: 0,
        note: 67,
    });
    assert!(off_out.commands.iter().any(|c| matches!(
        c,
        HostCommand::LiveNoteOff {
            target,
            midi_note: 67,
        } if *target == bare_vco
    )));

    let notes_id = app
        .project()
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Notes(_)).then_some(id))
        .expect("Hardware MIDI live capture auto-spawned Notes node on bare synth");
    let NodeBody::Notes(ns) = &app.project().graph.node(notes_id).unwrap().body else {
        unreachable!()
    };
    assert_eq!(ns.events.len(), 1);
    assert_eq!(ns.events[0].step, 4);
    assert_eq!(ns.events[0].micro, 20);
    assert_eq!(ns.events[0].pitch, PitchSpec::Midi(67));
    assert!((ns.events[0].gate - 3.0).abs() < 1e-4);

    // Enable Vamp (`t -> v`) and Follow (`t -> f`) at step 60 (inside 4-bar = 64-step `sec_a`):
    // advancing `"8 steps"` wraps back to step 4 inside `sec_a` instead of crossing into `sec_b`!
    app.transport.step = 60;
    app.nav.active_section = sec_a;
    app.apply(Action::SetFollow { enabled: true }).unwrap();
    app.apply(Action::SetVamp { enabled: true }).unwrap();
    let wrapped_step = app.advance("8 steps").unwrap();
    assert_eq!(
        wrapped_step, 4,
        "Vamp wraps transport step inside active section span"
    );
    assert_eq!(app.nav.active_section, sec_a);
}

#[test]
fn settings_tagged_form_one_key_safetag_focus_hot_apply_and_test_tone() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    io.set_audio_inventory(AudioInventory {
        outputs: vec![
            AudioDeviceInfo {
                name: "Built-in Output".into(),
                is_default: true,
                default_sample_rate: 48_000,
                supported_sample_rates: vec![44_100, 48_000],
                min_buffer_frames: Some(64),
                max_buffer_frames: Some(2048),
                channels: 2,
            },
            AudioDeviceInfo {
                name: "Studio Interface".into(),
                is_default: false,
                default_sample_rate: 96_000,
                supported_sample_rates: vec![48_000, 96_000],
                min_buffer_frames: Some(64),
                max_buffer_frames: Some(2048),
                channels: 2,
            },
        ],
        inputs: vec![AudioDeviceInfo {
            name: "Studio Mic".into(),
            is_default: true,
            default_sample_rate: 48_000,
            supported_sample_rates: vec![48_000],
            min_buffer_frames: Some(64),
            max_buffer_frames: Some(2048),
            channels: 2,
        }],
        ..AudioInventory::default()
    });
    let mut app = App::with_host_io(io.clone());

    // Open App Settings Sheet (`g -> ,`), verify Dual-Pane `TaggedForm` view!
    press_steps(&mut app, &["g", ","]);
    assert_eq!(app.mode_name(), "SHEET");
    assert_eq!(
        app.sheet.as_ref().map(|s| s.kind),
        Some(SheetKind::Settings)
    );

    // Switch to Tab `[2]` Audio I/O, press `'b'` (`SafeTag::B`) to jump straight to Buffer Size in 1 keystroke!
    press_steps(&mut app, &["2", "b"]);
    let focused_tag = match &app.sheet.as_ref().unwrap().body {
        SheetBody::TaggedForm { rows, focused, .. } => rows[*focused].tag,
        _ => panic!("expected TaggedForm"),
    };
    assert_eq!(
        focused_tag,
        SafeTag::B,
        "1-key SafeTag 'b' jumped straight to Buffer Size row"
    );

    let buf_before = app.config.audio_buffer_size;
    let apply_out = app.handle_key_sequence(&KeySequence::from_steps(["l"]).unwrap());
    assert_ne!(
        app.config.audio_buffer_size, buf_before,
        "h/l on TaggedForm EnumChoice hot-applies immediately"
    );
    assert!(
        apply_out
            .commands
            .iter()
            .any(|c| matches!(c, HostCommand::ReconfigureAudioStream(_))),
        "Audio setting hot-apply emits ReconfigureAudioStream"
    );
    assert_eq!(
        io.saved_config().unwrap().audio_buffer_size,
        app.config.audio_buffer_size,
        "Hot-applied setting persisted immediately via HostIo::save_user_config"
    );

    // Press `'t'` (`SafeTag::T` ActionButton) -> triggers test tone in 1 keystroke!
    let tone_out = app.handle_key_sequence(&KeySequence::from_steps(["t"]).unwrap());
    assert!(tone_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::TriggerTestTone)));

    let sheet_vw = app
        .workspace_view(&AudioTelemetry::default())
        .sheet
        .expect("SheetView projected");
    assert_eq!(sheet_vw.tabs.len(), 4);
    press_steps(&mut app, &["Esc"]);
    assert!(app.sheet.is_none());
}

#[test]
fn browser_filter_list_fuzzy_search_auto_audition_and_help_sheet() {
    let io = Arc::new(MemoryHostIo::new("/virtual/song_dir"));
    let kick = make_mono_sample("kick_punch.wav", 48_000, vec![0.5; 256]);
    let snare = make_mono_sample("snare_crisp.wav", 48_000, vec![0.4; 256]);
    io.insert_sample("/virtual/song_dir/samples/kick_punch.wav", kick);
    io.insert_sample("/virtual/song_dir/samples/snare_crisp.wav", snare);

    let mut proj = Project::new("Browser Rig");
    let sampler = proj
        .graph
        .insert_node("Kit Sampler", NodeBody::Sampler(SamplerModule::default()))
        .unwrap();
    let mut app = App::from_project(proj, io);
    app.doc
        .set_project_path(Some("/virtual/song_dir/song.cadence".into()));
    app.commit_center(sampler);

    // Open Sample Browser (`g -> s`): `Down` moves selection and auto-auditions; `Ctrl+a` toggles auto-audition!
    press_steps(&mut app, &["g", "s"]);
    let aud_out = app.handle_key_sequence(&KeySequence::from_steps(["Down"]).unwrap());
    assert!(aud_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::AuditionSample(_))));
    press_steps(&mut app, &["Ctrl+a"]);
    assert!(!app.sheet.as_ref().unwrap().auto_audition);
    let reenable_out = app.handle_key_sequence(&KeySequence::from_steps(["Ctrl+a"]).unwrap());
    assert!(reenable_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::AuditionSample(_))));

    let filter_seq =
        KeySequence::from_steps([KeyStep::text("snare"), KeyStep::stroke("Enter")]).unwrap();
    app.handle_key_sequence(&filter_seq);
    assert!(
        app.sheet.is_none(),
        "Enter loaded selected sample and closed browser"
    );
    let NodeBody::Sampler(sm) = &app.project().graph.node(sampler).unwrap().body else {
        unreachable!()
    };
    assert!(
        sm.path.as_deref().unwrap_or("").contains("snare_crisp.wav"),
        "Fuzzy-filtered sample loaded onto Sampler: {:?}",
        sm.path
    );

    // `?` opens Searchable Keymap Reference Sheet.
    press_steps(&mut app, &["?"]);
    assert_eq!(app.sheet.as_ref().map(|s| s.kind), Some(SheetKind::Help));
    press_steps(&mut app, &["Esc"]);
}

#[test]
fn command_palette_key_sequence_serde_save_load_bundle_and_rbs_import() {
    // 1. KeySequence serde round-trip & control-char rejection.
    let seq = KeySequence::from_steps([
        KeyStep::stroke("g"),
        KeyStep::stroke(","),
        KeyStep::text("abc"),
        KeyStep::event("Shift+z", KeyEventKind::Press),
        KeyStep::event("z", KeyEventKind::Release),
    ])
    .unwrap();
    let json = serde_json::to_string(&seq).unwrap();
    let round: KeySequence = serde_json::from_str(&json).unwrap();
    assert_eq!(round, seq);
    assert!(
        KeySequence::from_steps([KeyStep::stroke("\n")]).is_err(),
        "Raw control characters must be rejected in favor of named keys"
    );

    // 2. Colon command palette (`:bpm 138`) & `.rbs` import via `HostIo`.
    let mem_io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut rbs_proj = Project::new("Imported RBS");
    rbs_proj.meta.bpm = 142.0;
    mem_io.insert_rbs_fixture("/virtual/classic.rbs", rbs_proj);

    let mut app = App::with_host_io(mem_io);
    let bpm_seq = KeySequence::from_steps([
        KeyStep::stroke(":"),
        KeyStep::text(":bpm 138"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    app.handle_key_sequence(&bpm_seq);
    assert!((app.project().meta.bpm - 138.0).abs() < 1e-6);

    app.apply(Action::ImportRbs {
        path: "/virtual/classic.rbs".into(),
    })
    .unwrap();
    assert_eq!(app.project().meta.title, "Imported RBS");
    assert!((app.project().meta.bpm - 142.0).abs() < 1e-6);

    // 3. Real filesystem `CoreHostIo` Save / Load / SaveBundle in `tempfile::tempdir()`.
    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("tone.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    {
        let mut writer = hound::WavWriter::create(&wav_path, spec).unwrap();
        for i in 0..240 {
            let v = (((i as f32) * 0.1).sin() * 12_000.0) as i16;
            writer.write_sample(v).unwrap();
        }
        writer.finalize().unwrap();
    }

    let mut disk_app = App::from_project(Project::new("Disk Song"), Arc::new(CoreHostIo));
    let sm_id = disk_app
        .apply(Action::CreateNode {
            name: "Disk Sampler".into(),
            body: NodeBody::Sampler(SamplerModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    disk_app
        .apply(Action::LoadSample {
            node: sm_id,
            path: wav_path.to_string_lossy().into_owned(),
        })
        .unwrap();

    let proj_file = dir.path().join("song.cadence");
    disk_app
        .apply(Action::Save {
            path: Some(proj_file),
        })
        .unwrap();
    assert!(!disk_app.dirty());

    let bundle_dir = dir.path().join("ExportedBundle.cadence-bundle");
    disk_app
        .apply(Action::SaveBundle {
            dir: bundle_dir.clone(),
        })
        .unwrap();
    let bundled_proj = bundle_dir.join("project.json");
    assert!(bundled_proj.is_file());
    assert!(bundle_dir.join("samples/tone.wav").is_file());

    let mut reloaded = App::from_project(Project::default(), Arc::new(CoreHostIo));
    reloaded.apply(Action::Load { path: bundled_proj }).unwrap();
    assert_eq!(reloaded.project().meta.title, "Disk Song");
    assert!(reloaded.doc.sample_buffer(sm_id).is_some());
}
