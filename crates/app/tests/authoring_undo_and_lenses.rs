//! Integration tests for graph topology authoring (`a` Attach, `i` Splice <-> `X` Dissolve,
//! `y/p` Share Cord vs `Y/P` Clone Blueprint), coalesced `u`/`U` undo/redo, and Full-Stage
//! Lenses (`PhraseBloom`, `ConductorOrbit`, `AdsrCurve`, `BodeEq`, `WaveformSlice`, `SoundstageMacro`).

use cadence_app::{
    Action, App, AudioTelemetry, BusMeterTelemetry, DynamicsMeterTelemetry, KeySequence,
    LensBodyView, MemoryHostIo, SoundstageMacroLensView,
};
use cadence_core::dsp::{compute_waveform_peaks_window, eq_response_db, filter_mix_magnitude_db};
use cadence_core::graph::{
    ClusterEndpoint, CombineMode, CurveSpec, InPort, NodeBody, NoteSpan, NotesSpec, OutPort,
    ParamId, ParamTarget, PitchSpec, Project, WireCurve, WirePayload,
};
use cadence_core::mixer::EqPatch;
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, SamplerModule, VcoModule,
};
use cadence_core::sampler::{SampleData, SampleMetadata, PEAK_BINS};
use std::path::PathBuf;
use std::sync::Arc;

fn press_steps(app: &mut App, strokes: &[&str]) {
    let seq = KeySequence::from_steps(strokes.iter().copied()).expect("valid key sequence");
    app.handle_key_sequence(&seq);
}

fn make_mono_sample(name: &str, sr: u32, mono: Vec<f32>) -> Arc<SampleData> {
    let frames = mono.len();
    let peaks = compute_waveform_peaks_window(&mono, None, 0, frames, PEAK_BINS).into_boxed_slice();
    Arc::new(SampleData {
        path_label: name.to_string(),
        resolved_path: PathBuf::from(format!("/virtual/samples/{name}")),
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

fn peak_abs(sample: &SampleData) -> f32 {
    sample.left.iter().fold(0.0_f32, |acc, &x| acc.max(x.abs()))
}

fn synthetic_transient_sample() -> Arc<SampleData> {
    let sr = 48_000u32;
    let frames = 4_800usize;
    let mut mono = vec![0.0f32; frames];
    for hit in [400usize, 1500, 2600, 3700] {
        for i in 0..220 {
            let env = (1.0 - i as f32 / 220.0).powi(2);
            let osc = ((i as f32) * 0.25).sin();
            mono[hit + i] = 0.45 * env * osc;
        }
    }
    make_mono_sample("transients.wav", sr, mono)
}

#[test]
fn attach_sector_splice_inline_and_dissolve_heal_roundtrip() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::with_host_io(io);
    let master = app.project().graph.master_bus_id().unwrap();

    // Center Master and attach a VCO to West (`a -> h -> v`).
    app.commit_center(master);
    press_steps(&mut app, &["a", "h", "v"]);
    let vco_id = app
        .project()
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Vco(_)).then_some(id))
        .expect("VCO attached West of Master");
    assert!(
        app.project()
            .graph
            .wires()
            .values()
            .any(|w| w.from == (vco_id, OutPort::Out) && w.to == (master, InPort::AudioIn)),
        "Attached VCO wired straight into Master"
    );

    // Center VCO, focus Master, press `i -> f` to Splice a Filter inline!
    app.commit_center(vco_id);
    app.set_focus(ClusterEndpoint::Node(master));
    press_steps(&mut app, &["i", "f"]);

    let filter_id = app
        .project()
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Filter(_)).then_some(id))
        .expect("Filter spliced inline");
    assert_eq!(
        app.nav().center_id,
        filter_id,
        "Splicing inline centers the newly spliced node"
    );
    assert!(
        app.radial().is_some(),
        "Splicing inline immediately opens the new node's 'e' Sculpt Radial"
    );
    press_steps(&mut app, &["Esc"]);

    assert!(app
        .project()
        .graph
        .wires()
        .values()
        .any(|w| w.from.0 == vco_id && w.to.0 == filter_id));
    assert!(app
        .project()
        .graph
        .wires()
        .values()
        .any(|w| w.from.0 == filter_id && w.to.0 == master));

    // Dissolve (`x -> x`) the spliced Filter -> heals `VCO -> Master` cleanly!
    press_steps(&mut app, &["x", "x"]);
    assert!(app.project().graph.node(filter_id).is_none());
    assert!(
        app.project()
            .graph
            .wires()
            .values()
            .any(|w| w.from == (vco_id, OutPort::Out) && w.to == (master, InPort::AudioIn)),
        "Dissolving spliced node heals upstream -> downstream wire"
    );
}

#[test]
fn coalesced_undo_redo_monotonic_watermarks_and_optimistic_concurrency() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Undo Rig");
    let filter = proj
        .graph
        .insert_node("Filter", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let mut app = App::from_project(proj, io);
    app.commit_center(filter);
    assert!(!app.dirty(), "Fresh baseline is clean");

    let target = ParamTarget::node(filter, ParamId(1));
    let initial_norm = app.read_param_norm(target).unwrap();

    // Four consecutive `k` nudges on Cutoff inside `e` radial coalesce into ONE undo entry!
    press_steps(&mut app, &["e", "c", "k", "k", "k", "k", "Esc"]);
    let nudged_norm = app.read_param_norm(target).unwrap();
    assert!(nudged_norm > initial_norm);
    assert!(app.dirty());

    // Single `u` restores the pre-gesture value and marks the document clean again!
    press_steps(&mut app, &["u"]);
    let undone_norm = app.read_param_norm(target).unwrap();
    assert!(
        (undone_norm - initial_norm).abs() < 1e-6,
        "4 consecutive k nudges must collapse into 1 undo step"
    );
    assert!(
        !app.dirty(),
        "Undoing back to initial saved revision clears dirty()"
    );

    // `U` redoes the coalesced gesture!
    press_steps(&mut app, &["U"]);
    assert!((app.read_param_norm(target).unwrap() - nudged_norm).abs() < 1e-6);

    // Optimistic concurrency check (`apply_checked`) rejects stale expected_revision.
    let stale_rev = app.revision().saturating_sub(1);
    assert!(app
        .apply_checked(Some(stale_rev), Action::SetTempo { bpm: 132.0 })
        .is_err());

    // Monotonic ID watermark: create node -> undo -> create node must allocate a strictly higher NodeId!
    let first_id = app
        .apply(Action::CreateNode {
            name: "First".into(),
            body: NodeBody::Vco(VcoModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    app.apply(Action::Undo).unwrap();
    let second_id = app
        .apply(Action::CreateNode {
            name: "Second".into(),
            body: NodeBody::Vco(VcoModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    assert!(
        second_id.0 > first_id.0,
        "Monotonic ID watermark must never recycle undone IDs ({first_id} vs {second_id})"
    );
}

#[test]
fn share_cord_yank_plug_versus_clone_blueprint_attach() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Cord vs Clone");
    let master = proj.graph.master_bus_id().unwrap();
    let lfo = proj
        .graph
        .insert_node("Shared LFO", NodeBody::Lfo(LfoModule::default()))
        .unwrap();
    let f1 = proj
        .graph
        .insert_node("Filter A", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let f2 = proj
        .graph
        .insert_node("Filter B", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (lfo, OutPort::Out),
            (f1, InPort::Param(ParamId(1))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.4,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    let mut app = App::from_project(proj, io);
    let nodes_before = app.project().graph.nodes().len();

    // 1. `y` on LFO -> `p` on Filter B shares the SAME LFO node (zero node duplication!)
    //    and projects `shared_consumer_count` on shared Material nodes.
    app.commit_center(f1);
    app.set_focus(ClusterEndpoint::Node(lfo));
    press_steps(&mut app, &["y"]);
    app.commit_center(f2);
    press_steps(&mut app, &["e", "c", "Esc", "p"]);
    assert_eq!(
        app.project().graph.nodes().len(),
        nodes_before,
        "y/p Share Cord must never duplicate source node"
    );
    assert!(
        app.project()
            .graph
            .wires()
            .values()
            .any(|w| w.from == (lfo, OutPort::Out) && w.to == (f2, InPort::Param(ParamId(1)))),
        "p plugged shared LFO cord into Filter B Cutoff"
    );

    // 2. `Y` on Filter A -> `P` on Master clones an independent Filter with fresh NodeId and wires into Master!
    app.set_focus(ClusterEndpoint::Node(f1));
    press_steps(&mut app, &["Y"]);
    app.commit_center(master);
    press_steps(&mut app, &["P"]);
    assert_eq!(
        app.project().graph.nodes().len(),
        nodes_before + 1,
        "Y/P Clone & Attach spawns an independent cloned node"
    );
    let cloned_filter = app
        .project()
        .graph
        .nodes()
        .keys()
        .copied()
        .find(|&nid| {
            nid != f1
                && nid != f2
                && matches!(
                    app.project().graph.node(nid).unwrap().body,
                    NodeBody::Filter(_)
                )
        })
        .expect("independent cloned Filter");
    assert!(
        app.project()
            .graph
            .wires()
            .values()
            .any(|w| w.from == (cloned_filter, OutPort::Out) && w.to == (master, InPort::AudioIn)),
        "Cloned blueprint auto-attached into focused Master bus"
    );
}

#[test]
fn phrase_bloom_note_sculpt_ghost_hits_and_conductor_orbit_lens() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Phrase & Orbit Lenses");
    let sec = proj.start_section;
    let mut sibling_spec = NotesSpec::default();
    sibling_spec.events.push(
        NoteSpan::at_step(4, PitchSpec::Midi(48))
            .with_gate_steps(1.0)
            .with_velocity(0.9),
    );
    let bass_notes = proj
        .graph
        .insert_node("Bass Notes", NodeBody::Notes(sibling_spec))
        .unwrap();
    let lead_notes = proj
        .graph
        .insert_node("Lead Notes", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    for nid in [bass_notes, lead_notes] {
        proj.graph
            .connect_wire(
                (sec, OutPort::Activate),
                (nid, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .unwrap();
    }

    let mut app = App::from_project(proj, io);
    // Center `lead_notes`, dive into PhraseBloom (`o`), toggle a note at step 0 (`Enter`), then sculpt via `e`!
    app.commit_center(lead_notes);
    press_steps(&mut app, &["o", "Enter"]);
    press_steps(
        &mut app,
        &[
            "e", "a", "v", "k", "r", "k", "g", "k", "s", "k", "Esc", "Esc",
        ],
    );

    let NodeBody::Notes(ns) = &app.project().graph.node(lead_notes).unwrap().body else {
        panic!("expected Notes");
    };
    assert_eq!(ns.events.len(), 1);
    let ev = &ns.events[0];
    assert!(ev.ratchet >= 2, "Note Radial sculpted Ratchet");
    assert!(ev.slide, "Note Radial toggled Slide");

    let view = app.workspace_view(&AudioTelemetry::default());
    let Some(LensBodyView::PhraseBloom(pb)) = view.lens.map(|l| l.body) else {
        panic!("expected PhraseBloom lens view");
    };
    assert!(
        pb.ghost_steps.iter().any(|&(step, _)| step == 4),
        "PhraseBloom renders ghost reference hits from sibling generator in active_section"
    );

    // Pop PhraseBloom (`o`) and dive `sec` into `ConductorOrbit`!
    press_steps(&mut app, &["o"]);
    app.dive_lens_to(sec);
    let sec_view = app.workspace_view(&AudioTelemetry::default());
    let Some(LensBodyView::ConductorOrbit(orbit)) = sec_view.lens.map(|l| l.body) else {
        panic!("expected ConductorOrbit lens on Section");
    };
    assert_eq!(orbit.parts.len(), 2);
}

#[test]
fn adsr_curve_lens_breakpoints_and_authoritative_dsp_transfer_curves() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Transfer Curves");
    let curve_id = proj
        .graph
        .insert_node("Mod Curve", NodeBody::Curve(CurveSpec::default()))
        .unwrap();
    let filter_id = proj
        .graph
        .insert_node("SVF", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let eq_id = proj
        .graph
        .insert_node("Param EQ", NodeBody::Eq(EqPatch::default()))
        .unwrap();
    let env_id = proj
        .graph
        .insert_node("ADSR", NodeBody::Env(EnvModule::default()))
        .unwrap();
    let drive_id = proj
        .graph
        .insert_node("Saturator", NodeBody::Drive(DriveModule::default()))
        .unwrap();

    let mut app = App::from_project(proj, io);
    app.commit_center(curve_id);
    let pts_before = match &app.project().graph.node(curve_id).unwrap().body {
        NodeBody::Curve(c) => c.points.len(),
        _ => 0,
    };
    press_steps(&mut app, &["o", "Enter"]);
    let pts_after = match &app.project().graph.node(curve_id).unwrap().body {
        NodeBody::Curve(c) => c.points.len(),
        _ => 0,
    };
    assert_eq!(
        pts_after,
        pts_before + 1,
        "Enter inserts Curve breakpoint in AdsrCurve lens"
    );
    press_steps(&mut app, &["e", "v", "k", "Esc"]);

    // Verify Filter, EQ, Env, and Drive project authoritative `cadence_core::dsp::*` transfer curves!
    for nid in [filter_id, eq_id, env_id, drive_id] {
        app.dive_lens_to(nid);
        let vw = app.workspace_view(&AudioTelemetry::default());
        let samples = match vw.lens.expect("active lens").body {
            LensBodyView::BodeEq(dv)
            | LensBodyView::TransferGr(dv)
            | LensBodyView::Oscilloscope(dv)
            | LensBodyView::SpaceTapModal(dv) => dv.curve_samples,
            LensBodyView::AdsrCurve(ac) => ac.curve_samples,
            other => panic!("unexpected lens body for {nid}: {other:?}"),
        };
        assert!(
            samples.len() >= 64,
            "DSP transfer curve populated for {nid}"
        );
        assert!(samples.iter().all(|&[x, y]| x.is_finite() && y.is_finite()));
    }

    let NodeBody::Filter(fm) = &app.project().graph.node(filter_id).unwrap().body else {
        unreachable!()
    };
    let ref_db =
        filter_mix_magnitude_db(fm.mode, fm.cutoff_hz, fm.resonance, 1.0, 1000.0, 48_000.0);
    assert!(ref_db.is_finite());
    let NodeBody::Eq(eqp) = &app.project().graph.node(eq_id).unwrap().body else {
        unreachable!()
    };
    assert!(eq_response_db(eqp, 1000.0, 48_000.0).is_finite());
}

#[test]
fn waveform_slice_lens_slicing_and_undoable_destructive_buffer_ops() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    io.insert_sample(
        "/virtual/samples/transients.wav",
        synthetic_transient_sample(),
    );

    let mut proj = Project::new("Waveform Ops");
    let sampler_id = proj
        .graph
        .insert_node("Break Sampler", NodeBody::Sampler(SamplerModule::default()))
        .unwrap();
    let mut app = App::from_project(proj, io);
    app.apply(Action::LoadSample {
        node: sampler_id,
        path: "/virtual/samples/transients.wav".into(),
    })
    .unwrap();

    let orig_peak = peak_abs(app.sample_buffer(sampler_id).unwrap());
    let orig_frames = app.sample_buffer(sampler_id).unwrap().frames;

    app.commit_center(sampler_id);
    press_steps(&mut app, &["o"]);
    assert!(matches!(
        app.workspace_view(&AudioTelemetry::default())
            .lens
            .map(|l| l.body),
        Some(LensBodyView::WaveformSlice(_))
    ));

    // `s` runs `dsp::slice::detect_transient_slices`; `e -> r -> n -> J` narrows region end; `N` normalizes; `T` trims!
    press_steps(&mut app, &["s"]);
    let slices_detected = match &app.project().graph.node(sampler_id).unwrap().body {
        NodeBody::Sampler(sm) => sm.slices.len(),
        _ => 0,
    };
    assert!(
        slices_detected >= 2,
        "Transient detector populated Sampler slices"
    );

    press_steps(&mut app, &["e", "r", "n", "J", "J", "Esc", "Esc"]);
    press_steps(&mut app, &["N"]);
    let norm_peak = peak_abs(app.sample_buffer(sampler_id).unwrap());
    assert!(
        norm_peak > orig_peak + 0.3,
        "Normalize destructive op boosted sample buffer peak ({orig_peak} -> {norm_peak})"
    );

    press_steps(&mut app, &["T"]);
    let trimmed_frames = app.sample_buffer(sampler_id).unwrap().frames;
    assert!(
        trimmed_frames < orig_frames,
        "Trim Silence reduced frame count"
    );

    // Undo (`u` twice) restores exact pre-normalize sample peak and frame count!
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.sample_buffer(sampler_id).unwrap().frames, orig_frames);
    app.apply(Action::Undo).unwrap();
    assert!((peak_abs(app.sample_buffer(sampler_id).unwrap()) - orig_peak).abs() < 1e-5);
}

#[test]
fn soundstage_bus_fader_mute_solo_and_meter_telemetry() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::with_host_io(io);
    let master = app.project().graph.master_bus_id().unwrap();
    let gain_before = app
        .read_param_norm(ParamTarget::node(master, ParamId(0)))
        .unwrap();

    // `g -> b` dives directly to Master SoundstageMacro Lens!
    press_steps(&mut app, &["g", "b", "k", "m"]);
    let gain_after = app
        .read_param_norm(ParamTarget::node(master, ParamId(0)))
        .unwrap();
    assert!(gain_after > gain_before);
    assert!(app.project().graph.node(master).unwrap().muted);

    let mut telemetry = AudioTelemetry {
        master_peak: [0.72, 0.68],
        ..AudioTelemetry::default()
    };
    let upstream_bus = app
        .apply(Action::CreateNode {
            name: "Synth Bus".into(),
            body: NodeBody::Bus(cadence_core::graph::BusSpec::group()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    app.apply(Action::ConnectWire {
        from: (upstream_bus, OutPort::Out),
        to: (master, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();
    telemetry.bus_meters.insert(
        master,
        BusMeterTelemetry {
            output_peak: [0.72, 0.68],
            output_rms: [0.50, 0.44],
            stereo_correlation: 0.65,
            ..BusMeterTelemetry::default()
        },
    );
    telemetry.bus_meters.insert(
        upstream_bus,
        BusMeterTelemetry {
            output_peak: [0.75, 0.40],
            output_rms: [0.55, 0.25],
            stereo_correlation: 0.42,
            ..BusMeterTelemetry::default()
        },
    );
    telemetry.dynamics_meters.insert(
        master,
        DynamicsMeterTelemetry {
            gain_reduction_db: 3.5,
            gr_hold_db: 4.0,
        },
    );

    let vw = app.workspace_view(&telemetry);
    let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
        gr_db,
        stereo_correlation,
        bus_strips,
        ..
    })) = vw.lens.map(|l| l.body)
    else {
        panic!("expected SoundstageMacro::Bus view");
    };
    assert!((gr_db - 3.5).abs() < 1e-5);
    assert!((stereo_correlation - 0.65).abs() < 1e-5);
    let strip = bus_strips
        .iter()
        .find(|s| s.node_id == upstream_bus)
        .expect("upstream bus appears in Master bus_strips");
    assert!(
        strip.rms_l > strip.rms_r && strip.rms_r > 0.0,
        "independent L/R RMS must project distinctly: rms_l={}, rms_r={}",
        strip.rms_l,
        strip.rms_r
    );

    // Live modulation SPOT on `SoundstageMacro::Bus`: `Action::LiveValue` on Master gain projects into `gain_norm`!
    app.apply(Action::LiveValue {
        target: ParamTarget::node(master, ParamId(0)),
        norm: 0.95,
    })
    .unwrap();
    let live_vw = app.workspace_view(&telemetry);
    let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus { gain_norm, .. })) =
        live_vw.lens.map(|l| l.body)
    else {
        panic!("expected SoundstageMacro::Bus view");
    };
    assert!((gain_norm - 0.95).abs() < 1e-5);
}

#[test]
fn element_radials_track_polyphonic_note_pitch_sorted_curve_points_and_live_curve_mod() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Element Multi-Nudge");
    let mut ns = NotesSpec::default();
    ns.events.push(
        NoteSpan::at_step(0, PitchSpec::Midi(60))
            .with_gate_steps(1.0)
            .with_velocity(0.8),
    );
    ns.events.push(
        NoteSpan::at_step(0, PitchSpec::Midi(64))
            .with_gate_steps(1.0)
            .with_velocity(0.8),
    );
    let notes_id = proj
        .graph
        .insert_node("Poly Step Notes", NodeBody::Notes(ns))
        .unwrap();

    let curve_spec = CurveSpec {
        points: vec![
            cadence_core::graph::CurvePoint {
                step_pos: 1.0,
                value: 0.2,
                shape: cadence_core::graph::SegmentShape::Linear,
            },
            cadence_core::graph::CurvePoint {
                step_pos: 3.0,
                value: 0.8,
                shape: cadence_core::graph::SegmentShape::Linear,
            },
        ],
        ..CurveSpec::default()
    };
    let curve_id = proj
        .graph
        .insert_node("Crossing Curve", NodeBody::Curve(curve_spec))
        .unwrap();
    let filter_id = proj
        .graph
        .insert_node(
            "Modulated Filter",
            NodeBody::Filter(FilterModule::default()),
        )
        .unwrap();

    let mut app = App::from_project(proj, io);

    // 1. Polyphonic step 0 inside PhraseBloom: focus Midi(60), open Pitch & Mode sub-ring (`m`), nudge Octave (`o`) UP twice (`k`, `k`)!
    app.dive_lens_to(notes_id);
    app.lens_mut().phrase_cursor_tick = 0;
    app.lens_mut().phrase_cursor_midi = 60;
    press_steps(&mut app, &["e", "m", "o", "k", "k", "Esc", "Esc"]);
    let NodeBody::Notes(after_ns) = &app.project().graph.node(notes_id).unwrap().body else {
        unreachable!()
    };
    let pitches: Vec<PitchSpec> = after_ns
        .events
        .iter()
        .map(NoteSpan::primary_pitch)
        .collect();
    assert!(
        pitches.contains(&PitchSpec::Midi(84)) && pitches.contains(&PitchSpec::Midi(64)),
        "Multi-nudge Octave tracked moved note to Midi(84) without corrupting sibling Midi(64): {pitches:?}"
    );

    // 2. Curve point #0 (`step_pos = 1.0`, `value = 0.2`) nudged past `3.0` (`p -> K -> K`) then `v -> k`!
    app.dive_lens_to(curve_id);
    app.lens_mut().selected_breakpoint = 0;
    press_steps(&mut app, &["e", "p", "K", "K", "v", "k", "Esc"]);
    assert_eq!(
        app.lens().selected_breakpoint,
        1,
        "Selected curve breakpoint index followed breakpoint across sort"
    );
    let NodeBody::Curve(after_c) = &app.project().graph.node(curve_id).unwrap().body else {
        unreachable!()
    };
    assert!(
        (after_c.points[0].value - 0.8).abs() < 1e-5 && after_c.points[1].value > 0.21,
        "Subsequent Value nudge hit moved breakpoint at index 1 rather than stationary index 0: {:?}",
        after_c.points
    );

    // 3. Live modulation SPOT on `BodeEq`: `LiveValue` on Filter cutoff updates `curve_samples`!
    app.dive_lens_to(filter_id);
    let base_curve = match app
        .workspace_view(&AudioTelemetry::default())
        .lens
        .map(|l| l.body)
    {
        Some(LensBodyView::BodeEq(dv)) => dv.curve_samples,
        _ => panic!("expected Filter BodeEq LensBodyView"),
    };
    app.apply(Action::LiveValue {
        target: ParamTarget::node(filter_id, ParamId(1)),
        norm: 0.05,
    })
    .unwrap();
    let mod_curve = match app
        .workspace_view(&AudioTelemetry::default())
        .lens
        .map(|l| l.body)
    {
        Some(LensBodyView::BodeEq(dv)) => dv.curve_samples,
        _ => panic!("expected Filter BodeEq LensBodyView"),
    };
    assert_ne!(
        base_curve, mod_curve,
        "Filter transfer curve reflects live-modulated effective cutoff"
    );
}
