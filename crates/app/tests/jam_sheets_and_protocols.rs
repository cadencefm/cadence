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

    // Open Curve Drawer (`o`) first and verify `;` toggles Jam HUD even when `FocusPane::Drawer` is active!
    press_steps(&mut app, &["o", ";"]);
    assert!(app.jam().is_open());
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
    assert_eq!(app.jam().held.len(), 1);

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
    assert!(app.jam().held.is_empty());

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
    assert_eq!(app.jam().chord_latch, ChordVoicing::Triad);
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
    assert!(!app.jam().is_open());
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
    assert!(app.transport().record_armed);
    assert!(app.jam().is_open());

    app.sync_transport_clock(2, 0.25);
    let seq_on = KeySequence::from_steps([KeyStep::event("Shift+z", KeyEventKind::Press)]).unwrap();
    app.handle_key_sequence(&seq_on);

    app.advance("3 steps").unwrap();
    let cur_step = app.transport().step;
    app.sync_transport_clock(cur_step, 0.0);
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
    assert_eq!(ev.step_index(), 2);
    assert_eq!(ev.micro_percent(), 25);
    assert_eq!(ev.primary_pitch(), PitchSpec::Midi(60));
    assert!((ev.velocity - 1.0).abs() < 1e-6);
    assert!((ev.gate_steps() - 3.0).abs() < 1e-4);

    // Bar 2+ (`step = 18 -> 21`, wrapping to `step = 2` on 16-step `Notes`) preserves exact `3.0` gate!
    app.sync_transport_clock(18, 0.0);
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
        .find(|e| e.primary_pitch() == PitchSpec::Midi(64))
        .expect("Bar-2 note recorded at wrapped step 2");
    assert_eq!(ev_bar2.step_index(), 2);
    assert!(
        (ev_bar2.gate_steps() - 3.0).abs() < 1e-4,
        "Bar-2 release must compute gate from absolute press_step (18 -> 21 = 3.0), got {}",
        ev_bar2.gate_steps()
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
    app.sync_transport_clock(20, 0.20);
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
    let cur_step = app.transport().step;
    app.sync_transport_clock(cur_step, 0.0);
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
    assert_eq!(ns.events[0].step_index(), 4);
    assert_eq!(ns.events[0].micro_percent(), 20);
    assert_eq!(ns.events[0].primary_pitch(), PitchSpec::Midi(67));
    assert!((ns.events[0].gate_steps() - 3.0).abs() < 1e-4);

    // Enable Vamp (`t -> v`) and Follow (`t -> f`) at step 60 (inside 4-bar = 64-step `sec_a`):
    // advancing `"8 steps"` wraps back to step 4 inside `sec_a` instead of crossing into `sec_b`!
    app.sync_transport_clock(60, 0.0);
    app.set_active_section(sec_a);
    app.apply(Action::SetFollow { enabled: true }).unwrap();
    app.apply(Action::SetVamp { enabled: true }).unwrap();
    let wrapped_step = app.advance("8 steps").unwrap();
    assert_eq!(
        wrapped_step, 4,
        "Vamp wraps transport step inside active section span"
    );
    assert_eq!(app.nav().active_section, sec_a);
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
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::Settings));

    // Switch to Tab `[2]` Audio I/O, press `'b'` (`SafeTag::B`) to jump straight to Buffer Size in 1 keystroke!
    press_steps(&mut app, &["2", "b"]);
    let focused_tag = match &app.sheet().unwrap().body {
        SheetBody::TaggedForm { rows, focused, .. } => rows[*focused].tag,
        _ => panic!("expected TaggedForm"),
    };
    assert_eq!(
        focused_tag,
        SafeTag::B,
        "1-key SafeTag 'b' jumped straight to Buffer Size row"
    );

    let buf_before = app.config().audio_buffer_size;
    let apply_out = app.handle_key_sequence(&KeySequence::from_steps(["l"]).unwrap());
    assert_ne!(
        app.config().audio_buffer_size,
        buf_before,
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
        app.config().audio_buffer_size,
        "Hot-applied setting persisted immediately via HostIo::save_user_config"
    );

    // Press `'t'` (`SafeTag::T` ActionButton) -> triggers test tone in 1 keystroke!
    let tone_out = app.handle_key_sequence(&KeySequence::from_steps(["t"]).unwrap());
    assert!(tone_out.commands.iter().any(|c| matches!(
        c,
        HostCommand::Audition(cadence_app::AuditionCommand::TestTone)
    )));

    let sheet_vw = app
        .workspace_view(&AudioTelemetry::default())
        .sheet
        .expect("SheetView projected");
    assert_eq!(sheet_vw.tabs.len(), 4);
    press_steps(&mut app, &["Esc"]);
    assert!(app.sheet().is_none());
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
    app.set_project_path(Some("/virtual/song_dir/song.cadence".into()));
    app.commit_center(sampler);

    // Open Sample Browser (`g -> s`): starts List-Focused; `Down` moves selection and auto-auditions; `Ctrl+a` toggles auto-audition!
    press_steps(&mut app, &["g", "s"]);
    let aud_out = app.handle_key_sequence(&KeySequence::from_steps(["Down"]).unwrap());
    assert!(aud_out.commands.iter().any(|c| matches!(
        c,
        HostCommand::Audition(cadence_app::AuditionCommand::Sample(_))
    )));
    press_steps(&mut app, &["Ctrl+a"]);
    assert!(!app.sheet().unwrap().auto_audition);
    let reenable_out = app.handle_key_sequence(&KeySequence::from_steps(["Ctrl+a"]).unwrap());
    assert!(reenable_out.commands.iter().any(|c| matches!(
        c,
        HostCommand::Audition(cadence_app::AuditionCommand::Sample(_))
    )));

    let filter_seq = KeySequence::from_steps([
        KeyStep::stroke("/"),
        KeyStep::text("snare"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    app.handle_key_sequence(&filter_seq);
    assert!(
        app.sheet().is_none(),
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
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::Help));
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

    // 2. Non-Ex Action Palette (`:` -> fuzzy filter) & external song import via `HostIo`.
    let mem_io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut ext_proj = Project::new("Imported External");
    ext_proj.meta.bpm = 142.0;
    mem_io.insert_external_fixture("/virtual/classic.rbs", ext_proj);

    let mut app = App::with_host_io(mem_io);
    let macro_seq = KeySequence::from_steps([
        KeyStep::stroke(":"),
        KeyStep::text("New Macro"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let macro_out = app.handle_key_sequence(&macro_seq);
    assert!(
        macro_out.created_node.is_some(),
        "Action Palette 'New Macro' must create a Macro node via typed Action"
    );

    app.apply(Action::ImportExternal {
        path: "/virtual/classic.rbs".into(),
    })
    .unwrap();
    assert_eq!(app.project().meta.title, "Imported External");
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

    let bundle_dir = dir.path().join("ExportedBundle.cadpkg");
    disk_app
        .apply(Action::SaveBundle {
            dir: bundle_dir.clone(),
        })
        .unwrap();
    let bundled_proj = bundle_dir.join("project.json");
    assert!(bundled_proj.is_file());
    assert!(bundle_dir.join("samples/tone.wav").is_file());
    let NodeBody::Sampler(after_bundle_sm) = &disk_app.project().graph.node(sm_id).unwrap().body
    else {
        unreachable!()
    };
    assert_eq!(
        after_bundle_sm.path.as_deref(),
        Some("./samples/tone.wav"),
        "SaveBundle rewrites Sampler locator via cadence_core::bundle::bundle_graph_project"
    );

    // Load directly from the `.cadpkg` bundle directory (not just inner `project.json`)!
    let mut reloaded = App::from_project(Project::default(), Arc::new(CoreHostIo));
    reloaded.apply(Action::Load { path: bundle_dir }).unwrap();
    assert_eq!(reloaded.project().meta.title, "Disk Song");
    assert!(reloaded.sample_buffer(sm_id).is_some());
}

#[test]
fn preset_discovery_supports_cadpreset_skips_filter_grooves_and_wires_rbs_importer() {
    use cadence_app::HostIo;
    use cadence_core::config::UserConfig;
    use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};
    use cadence_core::graph::{
        save_preset, BusSpec, EventRoute, GroupScope, ProjectGraph, SplitSpec, SubgraphPreset,
    };
    use std::collections::BTreeSet;

    let dir = tempfile::tempdir().unwrap();
    let presets_dir = dir.path().join("presets");
    std::fs::create_dir_all(&presets_dir).unwrap();

    let make_kit = |name: &str| -> SubgraphPreset {
        let mut g = ProjectGraph::new();
        let split = g
            .insert_node("Split", NodeBody::Split(SplitSpec::default()))
            .unwrap();
        let vco = g
            .insert_node(name, NodeBody::Vco(VcoModule::default()))
            .unwrap();
        let bus = g
            .insert_node("Kit Bus", NodeBody::Bus(BusSpec::group()))
            .unwrap();
        g.connect_wire(
            (split, OutPort::Out),
            (vco, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(36)),
        )
        .unwrap();
        g.connect_wire(
            (vco, OutPort::Out),
            (bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
        let members = BTreeSet::from([split, vco, bus]);
        g.create_group(name, GroupScope::Visual, members.clone())
            .unwrap();
        SubgraphPreset::extract(&g, name, Some("Kit".into()), &members).unwrap()
    };

    save_preset(
        &presets_dir.join("tr-808.cadpreset"),
        &make_kit("Studio 808"),
    )
    .unwrap();
    save_preset(&presets_dir.join("lead.json"), &make_kit("Studio Lead")).unwrap();
    FilterGrooveCatalog::save_file(
        &presets_dir.join("filter_grooves.json"),
        &[FilterEnvPreset::neutral(0)],
    )
    .unwrap();
    std::fs::write(presets_dir.join("extra.grooves.json"), b"{}").unwrap();

    let cfg = UserConfig::default();
    let io = CoreHostIo;
    let discovered = io.discover_subgraph_presets(std::slice::from_ref(&presets_dir), None, &cfg);
    let names: Vec<&str> = discovered.iter().map(|e| e.name.as_str()).collect();
    assert!(
        names.contains(&"Studio 808") && names.contains(&"Studio Lead"),
        "discover_subgraph_presets must load both .cadpreset and .json presets, got {names:?}"
    );
    assert!(
        discovered
            .iter()
            .all(|e| !e.path.to_string_lossy().contains("groove")),
        "discover_subgraph_presets must skip filter_grooves.json / *.grooves.json"
    );
    let grooves = io.discover_filter_grooves(std::slice::from_ref(&presets_dir), None, &cfg);
    assert_eq!(grooves.len(), 1);

    let rbs_path = dir.path().join("synthetic.rbs");
    std::fs::write(&rbs_path, build_minimal_rbs_42()).unwrap();
    #[cfg(feature = "rbs")]
    {
        let imported = io
            .import_external(&rbs_path)
            .expect("CoreHostIo must import valid synthetic .rbs when rbs feature is enabled");
        imported.validate().expect("imported .rbs project valid");
    }
    #[cfg(not(feature = "rbs"))]
    {
        let err = io.import_external(&rbs_path).unwrap_err().to_string();
        assert!(
            err.contains("not enabled"),
            "Expected actionable standalone-build diagnostic, got: {err}"
        );
    }
}

#[test]
fn midi_profiles_pickup_pad_modes_feedback_profile_io_and_wire_prune() {
    use cadence_app::{
        FeedbackProtocol, MidiFeedback, MidiPadMode, MidiProfile, MidiSource, MidiTarget,
        MidiTransportAction, MidiValueMode, TransportLedKind,
    };
    use cadence_core::graph::{BusSpec, CombineMode, ParamId, ParamTarget, SectionSpec, WireCurve};
    use cadence_core::rack::{FilterModule, LfoModule};

    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("MIDI Studio");
    let sec_1 = proj.start_section;
    let sec_2 = proj
        .graph
        .insert_node("Drop", NodeBody::Section(SectionSpec::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (sec_1, OutPort::Out),
            (sec_2, InPort::ScoreIn),
            WirePayload::Score(cadence_core::graph::ScoreEdge::default()),
        )
        .unwrap();
    let master = proj.graph.master_bus_id().unwrap();
    let drums_bus = proj
        .graph
        .insert_node("Drums Bus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    proj.graph
        .connect_wire(
            (drums_bus, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    let filter_a = proj
        .graph
        .insert_node("Filter A", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let filter_b = proj
        .graph
        .insert_node("Filter B", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let lfo = proj
        .graph
        .insert_node("LFO", NodeBody::Lfo(LfoModule::default()))
        .unwrap();
    let mod_wire = proj
        .graph
        .connect_wire(
            (lfo, OutPort::Out),
            (filter_a, InPort::Param(ParamId(1))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.3,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    let mut app = App::from_project(proj, io.clone());
    app.set_midi_profile(MidiProfile::minilab3_daw());
    assert_eq!(app.midi().profile.feedback, FeedbackProtocol::ArturiaDaw);

    // 1. Initial `poll_midi_feedback` emits `InitDawMode(true)`, `TransportLed`, `PadRgb`, and `Display`;
    // second poll with unchanged state emits empty delta!
    let first_fb = app.poll_midi_feedback();
    assert!(first_fb.contains(&MidiFeedback::InitDawMode(true)));
    assert!(first_fb.iter().any(|f| matches!(
        f,
        MidiFeedback::TransportLed {
            kind: TransportLedKind::Stop,
            active: true
        }
    )));
    assert!(first_fb
        .iter()
        .any(|f| matches!(f, MidiFeedback::Display { .. })));
    assert!(app.poll_midi_feedback().is_empty());

    // 2. Soft-pickup takeover across focus changes on `FocusedMacro { slot: 1 }` (MiniLab 3 CC 87 -> Cutoff):
    app.commit_center(filter_a);
    let cutoff_a = ParamTarget::node(filter_a, ParamId(1));
    let cutoff_b = ParamTarget::node(filter_b, ParamId(1));
    let orig_b = app.read_param_norm(cutoff_b).unwrap();

    // Sweep CC 87 from 0 -> 127 on Filter A so it crosses Cutoff A and latches onto Filter A!
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 87,
        value: 0,
    });
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 87,
        value: 127,
    });
    assert!(app.read_param_norm(cutoff_a).unwrap() > 0.98);

    // Focus Filter B (`orig_b < 0.9`): sending `value = 120` (~0.94, above `orig_b` without crossing from 1.0)
    // MUST be held by soft-pickup takeover until sweeping down across `orig_b`!
    app.commit_center(filter_b);
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 87,
        value: 120,
    });
    assert!(
        (app.read_param_norm(cutoff_b).unwrap() - orig_b).abs() < 1e-5,
        "Soft-pickup protected Filter B Cutoff from jumping on focus switch"
    );
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 87,
        value: 10,
    });
    assert!(
        app.read_param_norm(cutoff_b).unwrap() < 0.10,
        "Crossing Filter B Cutoff unlocked soft-pickup"
    );

    // 3. `MidiPadMode::Sections` & `MidiPadMode::Mutes` on pads (channel 9, note 36/37):
    app.config_mut().midi_pad_mode = MidiPadMode::Sections;
    app.handle_midi(MidiMessage::NoteOn {
        channel: 9,
        note: 37,
        velocity: 100,
    });
    assert_eq!(app.transport().cued_section, Some((sec_2, Some(1))));

    app.config_mut().midi_pad_mode = MidiPadMode::Mutes;
    app.handle_midi(MidiMessage::NoteOn {
        channel: 9,
        note: 36,
        velocity: 100,
    });
    assert!(app.project().graph.node(drums_bus).unwrap().muted);

    // 4. Transport CC 107 (`PlayPause`) toggles play and updates `poll_midi_feedback()`!
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 107,
        value: 127,
    });
    assert!(app.transport().playing);
    let play_fb = app.poll_midi_feedback();
    assert!(play_fb.contains(&MidiFeedback::TransportLed {
        kind: TransportLedKind::Play,
        active: true,
    }));

    // 5. Bind a MIDI CC onto `ParamTarget::Wire` (`mod_wire` amount), save/load `.midi.json` profile,
    // and verify unplugging `mod_wire` prunes the stale wire `MidiMapping`!
    app.apply(Action::BindMidi {
        source: MidiSource::Cc {
            channel: Some(0),
            cc: 21,
        },
        mode: MidiValueMode::Absolute,
        target: MidiTarget::param(ParamTarget::wire(mod_wire, ParamId(0))),
    })
    .unwrap();
    assert_eq!(app.midi().bindings.len(), 1);

    let profile_path = std::path::Path::new("/virtual/studio.midi.json");
    app.save_midi_profile(profile_path).unwrap();
    app.load_midi_profile(profile_path).unwrap();
    assert_eq!(
        app.config().midi_profile_path.as_deref(),
        Some(profile_path)
    );

    app.apply(Action::DisconnectWire { wire: mod_wire })
        .unwrap();
    assert!(
        app.midi().bindings.is_empty(),
        "Disconnecting wire must prune stale ParamTarget::Wire MIDI mappings"
    );

    // Ensure `MidiTransportAction` cue variant is directly exercisable too.
    app.apply(Action::BindMidi {
        source: MidiSource::Cc {
            channel: Some(0),
            cc: 52,
        },
        mode: MidiValueMode::Trigger,
        target: MidiTarget::Transport {
            action: MidiTransportAction::CueSection(0),
        },
    })
    .unwrap();
    app.set_playing_from_host(false);
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 52,
        value: 127,
    });
    assert_eq!(app.transport().cued_section, Some((sec_1, Some(1))));
}

fn build_minimal_rbs_42() -> Vec<u8> {
    fn chunk(tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len() + 1);
        out.extend_from_slice(tag);
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            out.push(0);
        }
        out
    }
    fn cat(kind: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(kind);
        for c in children {
            body.extend_from_slice(c);
        }
        chunk(b"CAT ", &body)
    }
    fn make_trak(events: &[(u32, u8, u8)]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&(events.len() as u32).to_be_bytes());
        let mut prev = 0u32;
        for &(pos, ctrl, val) in events {
            let mut v = pos - prev;
            prev = pos;
            let mut stack = [0u8; 5];
            let mut n = 1;
            stack[0] = (v & 0x7F) as u8;
            v >>= 7;
            while v > 0 {
                stack[n] = ((v & 0x7F) as u8) | 0x80;
                n += 1;
                v >>= 7;
            }
            for i in (0..n).rev() {
                b.push(stack[i]);
            }
            b.push(ctrl);
            b.push(val);
        }
        chunk(b"TRAK", &b)
    }

    let mut head = vec![0u8; 256];
    head[0..9].copy_from_slice(&[0x5B, 0x54, 0x5B, 0x54, 0xBC, 0x04, 0x02, 0x00, 0x00]);
    let mut glob = vec![0u8; 512];
    glob[0] = 1;
    glob[1] = 1;
    glob[2..6].copy_from_slice(&134_000u32.to_be_bytes());
    glob[10..14].copy_from_slice(&(2 * 768u32).to_be_bytes());
    let mut usri = vec![0u8; 712];
    usri[0..14].copy_from_slice(b"Synthetic Acid");
    let mut mixr = vec![0u8; 64];
    mixr[0] = 110;
    for c in 0..4 {
        let b = 16 + 12 * c;
        mixr[b] = 1;
        mixr[b + 1] = 100;
        mixr[b + 2] = 64;
    }
    let dely = [1u8, 3, 1, 64, 64, 0, 0, 0];
    let pcf = [1u8, 60, 80, 70, 0, 64, 1, 0, 0, 0, 0, 0];
    let dist = [0u8; 8];
    let comp = [0u8; 8];
    let mut tb1 = vec![0u8; 1097];
    tb1[0..9].copy_from_slice(&[1, 0, 64, 48, 96, 80, 70, 100, 0]);
    tb1[10] = 16;
    let mut tb2 = vec![0u8; 1097];
    tb2[10] = 16;
    for s in 0..16 {
        tb2[11 + s * 2 + 1] = 0x10;
    }
    let mut t808 = vec![0u8; 6238];
    t808[0] = 1;
    t808[3] = 110;
    t808[31] = 16;
    t808[32 + 1] = 1;
    let mut t909 = vec![0u8; 6239];
    t909[32] = 16;

    let devl = cat(
        b"DEVL",
        &[
            chunk(b"MIXR", &mixr),
            chunk(b"DELY", &dely),
            chunk(b"PCF ", &pcf),
            chunk(b"DIST", &dist),
            chunk(b"COMP", &comp),
            chunk(b"303 ", &tb1),
            chunk(b"303 ", &tb2),
            chunk(b"808 ", &t808),
            chunk(b"909 ", &t909),
        ],
    );
    let trkl = cat(
        b"TRKL",
        &[
            make_trak(&[(0, 1, 1), (0, 6, 110)]),
            make_trak(&[(0, 0, 1), (0, 1, 0)]),
            make_trak(&[(0, 0, 0)]),
            make_trak(&[(0, 0, 1), (0, 1, 0)]),
            make_trak(&[(0, 0, 0)]),
            make_trak(&[(0, 0, 1)]),
            make_trak(&[(0, 0, 0)]),
            make_trak(&[(0, 0, 1), (0, 4, 0)]),
            make_trak(&[(0, 0, 0)]),
        ],
    );
    cat(
        b"RB40",
        &[
            chunk(b"HEAD", &head),
            chunk(b"GLOB", &glob),
            chunk(b"USRI", &usri),
            devl,
            trkl,
        ],
    )
}

#[test]
fn kit_preset_insertion_serde_roundtrip_drawer_anchor_and_save_prompt() {
    use cadence_app::view::RadialAnchor;
    use cadence_app::SubgraphRef;
    use cadence_core::graph::{
        BusSpec, EventRoute, GroupScope, NoteSpan, NotesSpec, ProjectGraph, SplitSpec,
        SubgraphPreset,
    };
    use cadence_core::rack::{EnvModule, NoiseModule, VcaModule};
    use std::collections::BTreeSet;

    // 1. Build a 3-pad open-modular Split kit preset (`Split -> [Kick, Snare, Hat] -> Kit Bus`,
    //    wrapped in `GroupScope::Visual`) exposing a single clean `Kit Bus` exit.
    let mut g = ProjectGraph::new();
    let split = g
        .insert_node("KitSplit", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let kit_bus = g
        .insert_node("KitBus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let k_vco = g
        .insert_node("KickVco", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let k_env = g
        .insert_node("KickEnv", NodeBody::Env(EnvModule::default()))
        .unwrap();
    let k_vca = g
        .insert_node("KickVca", NodeBody::Vca(VcaModule::default()))
        .unwrap();
    g.connect_wire(
        (split, OutPort::Out),
        (k_vco, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(36)),
    )
    .unwrap();
    g.connect_wire(
        (k_vco, OutPort::Out),
        (k_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .unwrap();
    g.connect_wire(
        (k_env, OutPort::Out),
        (k_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .unwrap();
    g.connect_wire(
        (k_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .unwrap();

    let s_ns = g
        .insert_node("SnareNoise", NodeBody::Noise(NoiseModule::default()))
        .unwrap();
    let s_env = g
        .insert_node("SnareEnv", NodeBody::Env(EnvModule::default()))
        .unwrap();
    let s_vca = g
        .insert_node("SnareVca", NodeBody::Vca(VcaModule::default()))
        .unwrap();
    g.connect_wire(
        (split, OutPort::Out),
        (s_env, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(38)),
    )
    .unwrap();
    g.connect_wire(
        (s_ns, OutPort::Out),
        (s_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .unwrap();
    g.connect_wire(
        (s_env, OutPort::Out),
        (s_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .unwrap();
    g.connect_wire(
        (s_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .unwrap();

    let h_ns = g
        .insert_node("HatNoise", NodeBody::Noise(NoiseModule::default()))
        .unwrap();
    let h_env = g
        .insert_node("HatEnv", NodeBody::Env(EnvModule::default()))
        .unwrap();
    let h_vca = g
        .insert_node("HatVca", NodeBody::Vca(VcaModule::default()))
        .unwrap();
    g.connect_wire(
        (split, OutPort::Out),
        (h_env, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(42)),
    )
    .unwrap();
    g.connect_wire(
        (h_ns, OutPort::Out),
        (h_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .unwrap();
    g.connect_wire(
        (h_env, OutPort::Out),
        (h_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .unwrap();
    g.connect_wire(
        (h_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .unwrap();

    let members = BTreeSet::from([
        split, kit_bus, k_vco, k_env, k_vca, s_ns, s_env, s_vca, h_ns, h_env, h_vca,
    ]);
    g.create_group("TriKit", GroupScope::Visual, members.clone())
        .unwrap();
    let mut preset = SubgraphPreset::extract(&g, "TriKit", Some("Kit".into()), &members).unwrap();
    preset.entry_port = Some((split, InPort::Events));
    preset.exit_port = Some((kit_bus, OutPort::Out));
    preset.validate().unwrap();

    // 2. Round-trip `Action::InsertPreset` through `serde_json::from_str` (internally tagged
    //    `#[serde(tag = "op")]` buffering over `BTreeMap<NodeId/WireId/GroupId, _>`!).
    let mut app = App::with_host_io(Arc::new(MemoryHostIo::new("/virtual")));
    let master = app.project().graph.master_bus_id().unwrap();
    let raw_action = Action::InsertPreset {
        preset,
        attach_to: Some((master, InPort::AudioIn)),
    };
    let encoded = serde_json::to_string(&raw_action).unwrap();
    let decoded: Action = serde_json::from_str(&encoded)
        .expect("Action::InsertPreset must deserialize cleanly via serde_json::from_str");

    // 3. Apply `InsertPreset` -> `created_group` is populated AND `KitBus` is wired to
    //    `(master, InPort::AudioIn)`.
    let out = app.apply(decoded).unwrap();
    let inserted_gid = out
        .created_group
        .expect("InsertPreset on a grouped preset must populate created_group");
    let master_audio_wires: Vec<_> = app
        .project()
        .graph
        .wires()
        .values()
        .filter(|w| w.to == (master, InPort::AudioIn))
        .collect();
    assert_eq!(
        master_audio_wires.len(),
        1,
        "Split kit KitBus exit must wire cleanly to attach_to, got {}",
        master_audio_wires.len()
    );

    // `CloneSubgraph` on that Kit group also populates `created_group` and wires the cloned KitBus!
    let clone_out = app
        .apply(Action::CloneSubgraph {
            source: SubgraphRef::Group {
                group: inserted_gid,
            },
            attach_to: Some((master, InPort::AudioIn)),
        })
        .unwrap();
    assert!(clone_out.created_group.is_some());
    assert_ne!(clone_out.created_group, Some(inserted_gid));
    let master_audio_after_clone = app
        .project()
        .graph
        .wires()
        .values()
        .filter(|w| w.to == (master, InPort::AudioIn))
        .count();
    assert_eq!(master_audio_after_clone, 2);

    // 4. Note Radial inside Piano Roll uses `RadialAnchor::Drawer` and formats Octave as `"oct"`.
    let notes_out = app
        .apply(Action::CreateNode {
            name: "Seq".into(),
            body: NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::degree(1))],
                ..NotesSpec::default()
            }),
            group: None,
        })
        .unwrap();
    let seq_id = notes_out.created_node.unwrap();
    app.commit_center(seq_id);
    // Dive into PhraseBloom Lens (`Enter`), open Note Sculpt radial (`e`), and push `Pitch & Mode` (`m`).
    press_steps(&mut app, &["Enter", "e", "m"]);
    let view = app.workspace_view(&AudioTelemetry::default());
    let halo = view.radial.expect("Note Sculpt radial open");
    assert_eq!(halo.anchor, RadialAnchor::Drawer);
    assert!(
        halo.title.contains("› Pitch & Mode"),
        "expected sub-ring breadcrumb title, got {:?}",
        halo.title
    );
    let oct_petal = halo
        .petals
        .iter()
        .find(|p| p.label == "Octave")
        .expect("Octave petal");
    let oct_label = oct_petal.value_label.as_deref().unwrap_or("");
    assert!(
        oct_label.contains("oct") && !oct_label.contains("st"),
        "Note Radial Octave petal must format in octaves ('oct'), got {oct_label:?}"
    );
    press_steps(&mut app, &["Esc", "Esc", "Esc"]);

    // 5. Interactive Action Palette `Save Project` on an unsaved project emits `HostCommand::PromptSaveProject`.
    let save_seq = KeySequence::from_steps([
        KeyStep::stroke(":"),
        KeyStep::text("Save Project"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let save_out = app.handle_key_sequence(&save_seq);
    assert!(
        save_out
            .commands
            .iter()
            .any(|c| matches!(c, HostCommand::PromptSaveProject)),
        "Action Palette Save Project on unsaved project must emit HostCommand::PromptSaveProject"
    );
}

#[test]
fn browser_sheet_subgraph_preset_insertion_wires_to_master_or_focused_bus() {
    use cadence_app::{AssetRootKind, SubgraphPresetEntry};
    use cadence_core::graph::{
        BusSpec, ClusterEndpoint, EventRoute, GroupScope, ProjectGraph, SplitSpec, SubgraphPreset,
    };
    use cadence_core::rack::{EnvModule, VcaModule};
    use std::collections::BTreeSet;

    let io = Arc::new(MemoryHostIo::new("/virtual"));
    io.insert_sample(
        "/virtual/factory/bd.wav",
        make_mono_sample("bd.wav", 48_000, vec![0.6; 128]),
    );

    // 1. Register an instrument preset (`Acid Lead`, Poly group with explicit `exit_port`)
    //    and a 2-pad `Kit` preset (`Electro Kit`, `exit_port: None`, zone audio outputs + Sampler).
    let mut lead_g = ProjectGraph::new();
    let l_vco = lead_g
        .insert_node("VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let l_env = lead_g
        .insert_node("Env", NodeBody::Env(EnvModule::default()))
        .unwrap();
    let l_vca = lead_g
        .insert_node("VCA", NodeBody::Vca(VcaModule::default()))
        .unwrap();
    lead_g
        .connect_wire(
            (l_vco, OutPort::Out),
            (l_vca, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    lead_g
        .connect_wire(
            (l_env, OutPort::Out),
            (l_vca, InPort::Cv),
            WirePayload::signal_default(),
        )
        .unwrap();
    let lead_members = BTreeSet::from([l_vco, l_env, l_vca]);
    let lead_gid = lead_g
        .create_group(
            "Acid Lead",
            GroupScope::poly_default(),
            lead_members.clone(),
        )
        .unwrap();
    lead_g.group_mut(lead_gid).unwrap().folded = true;
    let mut lead_preset =
        SubgraphPreset::extract(&lead_g, "Acid Lead", Some("Synth".into()), &lead_members).unwrap();
    lead_preset.entry_port = Some((l_vco, InPort::PitchCv));
    lead_preset.exit_port = Some((l_vca, OutPort::Out));
    lead_preset.validate().unwrap();

    let mut kit_g = ProjectGraph::new();
    let k_split = kit_g
        .insert_node("Kit Split", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let k_bus = kit_g
        .insert_node("Kit Bus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let bd_smp = SamplerModule {
        path: Some("/virtual/factory/bd.wav".into()),
        ..SamplerModule::default()
    };
    let b_smp = kit_g.insert_node("BD", NodeBody::Sampler(bd_smp)).unwrap();
    let s_vco = kit_g
        .insert_node("SD", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    kit_g
        .connect_wire(
            (k_split, OutPort::Out),
            (b_smp, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(36)),
        )
        .unwrap();
    kit_g
        .connect_wire(
            (k_split, OutPort::Out),
            (s_vco, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(38)),
        )
        .unwrap();
    kit_g
        .connect_wire(
            (b_smp, OutPort::Out),
            (k_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    kit_g
        .connect_wire(
            (s_vco, OutPort::Out),
            (k_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    let kit_members = BTreeSet::from([k_split, k_bus, b_smp, s_vco]);
    let kit_gid = kit_g
        .create_group("Electro Kit", GroupScope::Visual, kit_members.clone())
        .unwrap();
    kit_g.group_mut(kit_gid).unwrap().folded = true;
    let kit_preset =
        SubgraphPreset::extract(&kit_g, "Electro Kit", Some("Kit".into()), &kit_members).unwrap();

    io.insert_preset(SubgraphPresetEntry {
        name: "Acid Lead".into(),
        category: "Synth".into(),
        path: PathBuf::from("/virtual/presets/acid-lead.json"),
        root: AssetRootKind::Factory,
        preset: lead_preset,
    });
    io.insert_preset(SubgraphPresetEntry {
        name: "Electro Kit".into(),
        category: "Kit".into(),
        path: PathBuf::from("/virtual/presets/electro-kit.json"),
        root: AssetRootKind::Factory,
        preset: kit_preset,
    });

    let mut app = App::with_host_io(io);
    let master = app.project().graph.master_bus_id().unwrap();
    let drums_bus = app
        .apply(Action::CreateNode {
            name: "Drums".into(),
            body: NodeBody::Bus(BusSpec::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    app.apply(Action::ConnectWire {
        from: (drums_bus, OutPort::Out),
        to: (master, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();

    // Case A: Focused on Section (non-Bus) -> `g -> s -> 2 -> Enter` wires `Acid Lead` straight to `Master`!
    assert!(!matches!(
        app.project()
            .graph
            .node(app.nav().center_id)
            .map(|n| &n.body),
        Some(NodeBody::Bus(_))
    ));
    let out_lead =
        app.handle_key_sequence(&KeySequence::from_steps(["g", "s", "2", "Enter"]).unwrap());
    let inserted_lead_gid = out_lead
        .created_group
        .expect("Acid Lead group created via Browser Sheet");
    assert!(
        out_lead.created_wire.is_some(),
        "Browser Sheet preset insertion must auto-wire audio output"
    );
    let lead_group = app.project().graph.group(inserted_lead_gid).unwrap();
    assert!(
        app.project()
            .graph
            .wires()
            .values()
            .any(|w| lead_group.members.contains(&w.from.0) && w.to == (master, InPort::AudioIn)),
        "Instrument preset inserted from non-Bus focus must wire straight to Master AudioIn"
    );
    assert_eq!(
        app.nav().focus,
        ClusterEndpoint::FoldedGroup(inserted_lead_gid)
    );

    // Case B: Focused on `Drums` Bus -> `g -> s -> 2 -> Down -> Enter` wires all `Electro Kit` zones to `Drums` Bus!
    app.commit_center(drums_bus);
    let out_kit = app
        .handle_key_sequence(&KeySequence::from_steps(["g", "s", "2", "Down", "Enter"]).unwrap());
    let inserted_kit_gid = out_kit
        .created_group
        .expect("Electro Kit group created via Browser Sheet");
    let kit_group = app.project().graph.group(inserted_kit_gid).unwrap();
    let drums_wires = app
        .project()
        .graph
        .wires()
        .values()
        .filter(|w| kit_group.members.contains(&w.from.0) && w.to == (drums_bus, InPort::AudioIn))
        .count();
    assert_eq!(
        drums_wires, 1,
        "Split Kit Bus inserted while focused on Drums Bus must wire to Drums Bus AudioIn"
    );
    let bd_nid = kit_group
        .members
        .iter()
        .copied()
        .find(|&nid| {
            matches!(
                app.project().graph.node(nid).map(|n| &n.body),
                Some(NodeBody::Sampler(_))
            )
        })
        .expect("inserted Kit Sampler node");
    assert!(
        app.sample_buffer(bd_nid).is_some(),
        "Inserted preset Sampler buffer must be hydrated immediately"
    );
}

#[test]
fn modal_filter_law_ctrl_alt_guard_and_preview_session_zero_trace_rollback() {
    use cadence_app::view::{AudioTelemetry, SheetBodyView};
    use cadence_app::{AuditionCommand, SubgraphPresetEntry};
    use cadence_core::graph::{SubgraphPreset, WirePayload};
    use cadence_core::rack::{FilterModule, VcoModule};

    let io = Arc::new(MemoryHostIo::new("/virtual/preview_rig"));
    let kick = make_mono_sample("kick_dry.wav", 48_000, vec![0.4; 256]);
    let snare = make_mono_sample("snare_snap.wav", 48_000, vec![0.3; 256]);
    io.insert_sample("/virtual/preview_rig/samples/kick_dry.wav", kick);
    io.insert_sample("/virtual/preview_rig/samples/snare_snap.wav", snare);

    let make_preset = |name: &str, freq: f32| {
        let mut p = Project::new(name);
        let vco = p
            .graph
            .insert_node("VCO", NodeBody::Vco(VcoModule::default()))
            .unwrap();
        let flt = p
            .graph
            .insert_node(
                "Filter",
                NodeBody::Filter(FilterModule {
                    cutoff_hz: freq,
                    ..FilterModule::default()
                }),
            )
            .unwrap();
        p.graph
            .connect_wire(
                (vco, OutPort::Out),
                (flt, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();
        let preset = SubgraphPreset::extract(
            &p.graph,
            name,
            Some("Synth".into()),
            &[vco, flt].into_iter().collect(),
        )
        .unwrap();
        SubgraphPresetEntry {
            name: name.into(),
            category: "Synth".into(),
            root: cadence_app::AssetRootKind::Factory,
            path: PathBuf::from(format!("/virtual/preview_rig/presets/{name}.json")),
            preset,
        }
    };
    io.insert_preset(make_preset("Warm Lead", 900.0));
    io.insert_preset(make_preset("Bright Acid", 3400.0));

    let mut app = App::from_project(Project::new("Clean Baseline"), io);
    app.set_project_path(Some("/virtual/preview_rig/song.cadence".into()));
    let baseline_project = app.project().clone();
    let baseline_rev = app.revision();
    let baseline_dirty = app.dirty();
    assert!(!baseline_dirty);

    // 1. Action Palette (`:`) starts Query-Focused; `Ctrl`/`Alt` chords NEVER leak into query;
    //    `Ctrl+n`/`Ctrl+p`/`Ctrl+j`/`Ctrl+k`/`Tab` move selection while staying query-focused;
    //    `Esc` steps back to List-Focused when query non-empty, and closes when empty.
    press_steps(&mut app, &[":"]);
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::CommandPalette));
    press_steps(
        &mut app,
        &["Ctrl+x", "Alt+q", "Ctrl+a", "Ctrl+j", "Ctrl+n", "Tab"],
    );
    let SheetBody::FilterList {
        query,
        query_focused,
        selected,
        ..
    } = &app.sheet().unwrap().body
    else {
        panic!("expected FilterList");
    };
    assert!(
        query.is_empty(),
        "Ctrl/Alt modifier chords must NEVER leak printable chars into FilterList query (got '{query}')"
    );
    assert!(
        *query_focused,
        "Action Palette stays Query-Focused after Tab/Ctrl+n/j"
    );
    assert_eq!(
        *selected, 3,
        "Ctrl+j + Ctrl+n + Tab moved selection 3 rows down"
    );

    // Typing filters query; first `Esc` steps back to List-Focused; second `Esc` closes.
    app.handle_key_sequence(&KeySequence::from_steps([KeyStep::text("vamp")]).unwrap());
    press_steps(&mut app, &["Esc"]);
    assert!(
        app.sheet().is_some(),
        "First Esc with non-empty query drops to List-Focused"
    );
    if let SheetBody::FilterList { query_focused, .. } = &app.sheet().unwrap().body {
        assert!(!query_focused);
    }
    press_steps(&mut app, &["Esc"]);
    assert!(app.sheet().is_none(), "Second Esc closes sheet");

    // 2. `PreviewSession` on `gs` Browser -> Sub-Graph Presets:
    //    Hot-swapping Preset A -> Preset B -> `Esc` rolls back with ZERO TRACE!
    press_steps(&mut app, &["g", "s", "2"]);
    assert!(app.preview_session().is_some());
    let prev_a = app.handle_key_sequence(&KeySequence::from_steps(["Down"]).unwrap());
    assert!(
        prev_a
            .commands
            .iter()
            .any(|c| matches!(c, HostCommand::Audition(AuditionCommand::Node(_)))),
        "Browsing SubgraphPreset in gs must audition previewed preset node"
    );
    assert!(
        app.project().graph.nodes().len() > baseline_project.graph.nodes().len(),
        "Live preview temporarily inserts preset into working graph"
    );
    // Hot-swap to second preset: must NOT stack both presets together!
    let nodes_after_one = app.project().graph.nodes().len();
    press_steps(&mut app, &["Up"]);
    assert_eq!(
        app.project().graph.nodes().len(),
        nodes_after_one,
        "Hot-swapping presets restores baseline before inserting next preview"
    );

    // Press `Esc`: zero-trace rollback!
    let esc_out = app.handle_key_sequence(&KeySequence::from_steps(["Esc"]).unwrap());
    assert!(app.sheet().is_none());
    assert!(app.preview_session().is_none());
    assert!(
        esc_out
            .commands
            .iter()
            .any(|c| matches!(c, HostCommand::Audition(AuditionCommand::Stop))),
        "Esc rollback must stop active preview audition"
    );
    assert_eq!(
        app.project(),
        &baseline_project,
        "Esc rollback restores exact project"
    );
    assert_eq!(
        app.revision(),
        baseline_rev,
        "Esc rollback restores exact revision"
    );
    assert_eq!(
        app.dirty(),
        baseline_dirty,
        "Esc rollback restores exact dirty state"
    );
    assert!(!app.audition().is_active());

    // 3. `PreviewSession` commit on `Enter`: browsing two presets then pressing `Enter`
    //    commits ONLY the chosen preset as a SINGLE clean undo step!
    press_steps(&mut app, &["g", "s", "2", "Down", "Up", "Enter"]);
    assert!(app.sheet().is_none());
    assert!(app.preview_session().is_none());
    assert!(app.dirty());
    assert_eq!(
        app.project().graph.nodes().len(),
        nodes_after_one,
        "Enter commits only the single chosen preset"
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.project().graph.nodes().len(),
        baseline_project.graph.nodes().len(),
        "Single Undo cleanly reverts the committed preset"
    );

    // 4. Verify `AUDITION` badge flag strictly true ONLY on Browser.
    let tel = AudioTelemetry::default();
    press_steps(&mut app, &["g", "s"]);
    let SheetBodyView::FilterList {
        show_audition_badge,
        ..
    } = app.workspace_view(&tel).sheet.unwrap().body
    else {
        panic!("expected FilterList");
    };
    assert!(show_audition_badge);
    press_steps(&mut app, &["Esc"]);
}

#[test]
fn settings_dirs_midi_unbind_confirm_guards_and_take_journal_sheet() {
    use cadence_app::view::{AudioTelemetry, SheetPreviewView};
    use cadence_app::{ConfirmAction, MidiSource, MidiTarget, MidiValueMode};
    use cadence_core::graph::{MacroSpec, ParamTarget};
    use cadence_core::take::{Take, TakeChange, TakeEvent, TakeHeader};

    let io = Arc::new(MemoryHostIo::new("/virtual/session_dir"));
    let mut take_proj = Project::new("Recorded Jam Take");
    let mac = take_proj
        .graph
        .insert_node("Sweep", NodeBody::Macro(MacroSpec::default()))
        .unwrap();
    let sample_take = Take {
        header: TakeHeader::new(&take_proj, 0),
        events: vec![TakeEvent {
            at: 16,
            label: "set_param".into(),
            change: TakeChange::Param {
                target: ParamTarget::node(mac, MacroSpec::PARAM_VALUE),
                norm: 0.82,
            },
        }],
        end_step: 64,
    };
    io.insert_take(
        "/virtual/session_dir/takes/take-0001.take.jsonl",
        &sample_take,
    );

    let mut app = App::from_project(take_proj, io.clone());
    app.set_project_path(Some("/virtual/session_dir/song.cadence".into()));

    // 1. Settings (`g,`) Tab `[4]` Defaults: edit Sample Directories & Preset Directories inline!
    press_steps(&mut app, &["g", ",", "4", "d", "Enter"]);
    app.handle_key_sequence(
        &KeySequence::from_steps([
            KeyStep::text("~/MySamples, /data/drums"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap(),
    );
    assert_eq!(
        app.config().sample_dirs,
        vec!["~/MySamples".to_string(), "/data/drums".to_string()]
    );
    press_steps(&mut app, &["p", "Enter"]);
    app.handle_key_sequence(
        &KeySequence::from_steps([KeyStep::text("~/MyPresets"), KeyStep::stroke("Enter")]).unwrap(),
    );
    assert_eq!(app.config().preset_dirs, vec!["~/MyPresets".to_string()]);
    assert_eq!(
        io.saved_config().unwrap().preset_dirs,
        vec!["~/MyPresets".to_string()]
    );
    press_steps(&mut app, &["Esc"]);

    // 2. Bind a MIDI CC mapping, open Devices (`gd`) MIDI tab, focus binding row, press `d` to unbind!
    app.apply(Action::BindMidi {
        source: MidiSource::Cc {
            channel: Some(0),
            cc: 74,
        },
        mode: MidiValueMode::Absolute,
        target: MidiTarget::param(ParamTarget::node(mac, MacroSpec::PARAM_VALUE)),
    })
    .unwrap();
    assert_eq!(app.midi().bindings.len(), 1);
    press_steps(&mut app, &["g", "d", "2"]);
    // Walk down past the 6 MIDI config rows onto row 6 (the MIDI binding row) and press `d`.
    press_steps(&mut app, &["j", "j", "j", "j", "j", "j", "d"]);
    assert!(
        app.midi().bindings.is_empty(),
        "Pressing 'd' on a MIDI binding row in Devices MIDI tab must unbind cleanly"
    );
    assert!(io.saved_config().unwrap().midi_mappings.is_empty());
    press_steps(&mut app, &["Esc"]);

    // 3. `gt` Take Journal: opens List-Focused, projects `TakeJournalCard`, and loads take on `Enter`
    //    (with dirty-state `Confirm` guard when project has unsaved edits!).
    app.apply(Action::SetTempo { bpm: 138.0 }).unwrap();
    assert!(app.dirty());
    press_steps(&mut app, &["g", "t"]);
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::TakeJournal));
    let vw = app.workspace_view(&AudioTelemetry::default());
    let SheetPreviewView::TakeJournal(card) = &vw.sheet.as_ref().unwrap().preview else {
        panic!("Expected TakeJournalCard preview");
    };
    assert!(!card.empty_state);
    assert_eq!(card.event_count, 1);
    assert_eq!(card.title, "Recorded Jam Take");

    // Pressing `Enter` while dirty triggers `Confirm` guard; `n` cancels cleanly; confirming loads take!
    press_steps(&mut app, &["Enter"]);
    assert!(matches!(
        app.confirm().map(|c| &c.action),
        Some(ConfirmAction::LoadTake { .. })
    ));
    press_steps(&mut app, &["n"]);
    assert!((app.project().meta.bpm - 138.0).abs() < 1e-6);

    press_steps(&mut app, &["g", "t", "Enter", "y"]);
    assert!(app.confirm().is_none());
    let loaded_norm = app
        .read_param_norm(ParamTarget::node(mac, MacroSpec::PARAM_VALUE))
        .unwrap();
    assert!(
        (loaded_norm - 0.82).abs() < 1e-4,
        "Replayed take state must apply recorded Macro value (got {loaded_norm})"
    );

    // 4. Dirty-state `Confirm` guard across New, Open, Import, and Quit.
    app.apply(Action::SetTempo { bpm: 145.0 }).unwrap();
    assert!(app.dirty());
    for action in [
        ConfirmAction::NewProject { title: None },
        ConfirmAction::LoadProject {
            path: PathBuf::from("/virtual/session_dir/other.json"),
        },
        ConfirmAction::ImportExternal {
            path: PathBuf::from("/virtual/session_dir/classic.rbs"),
        },
        ConfirmAction::Quit,
    ] {
        let rev_before = app.revision();
        let out = app.request_destructive(action.clone());
        assert!(!out.quit);
        assert_eq!(app.confirm().map(|c| &c.action), Some(&action));
        press_steps(&mut app, &["Esc"]);
        assert!(app.confirm().is_none());
        assert_eq!(
            app.revision(),
            rev_before,
            "Cancelling Confirm with Esc must cause zero state mutation"
        );
    }
}
