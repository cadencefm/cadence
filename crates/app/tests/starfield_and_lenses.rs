//! Comprehensive test suite covering:
//! - Derived Stationary 4-Quadrant Causal Starfield (`solve_starfield`) & zero persisted world coords
//! - Two-stage selection (`focus_id` vs `center_id`), stationary roaming (`0.0 px` camera motion),
//!   `Esc` snap-back, `Enter` promote / Lens dive, `Shift+Enter`, `H/J/K/L`, `[`/`]`, and zoom controls
//! - Orthogonal `WorkspaceMode::{Map, Lens}`, `lens_stack` exact save/restore, `g 0` / `g 1` Lens pop
//! - Local `±X` (`>= 80 px` corridors) & `±Y` Hero breathing preserving canonical `world_x`/`world_y`
//! - Large-graph (`> 50` nodes) broadcast wire collapsing, hover/focus reveal, & Rank-0 West-margin routing
//! - Ephemeral folded-group peeking with zero `Document::dirty()` and zero Undo entries
//! - Slim Floating Arrangement Ribbon (`g r`, pass superscripts `Verse¹/²`, slivers, Vamp lock, cross-illumination)
//! - 4 Symmetrical Corner Moons (`Alt+1..4`/`Tab`, `TR` Tonnetz `P`/`L`/`R`, `BL` Downstream Auto-Follow,
//!   auto-ghosting `0.14` alpha in Map, tucked `0.75×` scale in Lens)
//! - All 11 Full-Stage Graphic Lenses across all 25 `NodeBody` kinds + strict Lens input firewall
//! - Composable 4–8 petal Radials, `x` Node Ops vs non-destructive `e` Sculpt, `--empty` Starter Rigs,
//!   `A -> B` wire titles, `[r] Score Jump >` strictly on Score wires, `=` enum hints, `t` ON/OFF pills,
//!   `i` on Hub guidance, signal-compatible `w` picker
//! - Case-insensitive 1-char (~20) + 2-char lowercase (`sa`, `sb`, …) Flash tags
//! - `Split`-capable Jam HUD + inline `[key]` Chord & Scale hints
//! - Top Chrome bar extensions (`001.1.1`, `48k · 256` / `!XRUN`, `cam_zoom`) & auto-expiring status toasts
//! - Strict 7-stage keyboard dispatch precedence

use cadence_app::lens::dsp_eval::{
    bode_freq_to_norm, bode_norm_to_freq, BODE_MAX_HZ, BODE_MIN_HZ, EQ_PLOT_DB_MIN,
    EQ_PLOT_DB_SPAN, FILTER_PLOT_DB_MIN, FILTER_PLOT_DB_SPAN,
};
use cadence_app::radial::{global_menus, menus, topology_menus};
use cadence_app::starfield::{
    classify_causal_rank, solve_starfield, BROADCAST_COLLAPSE_NODE_THRESHOLD, CAM_ZOOM_DEFAULT,
    CAM_ZOOM_MAX, CAM_ZOOM_MIN, CORNER_MOON_GHOST_ALPHA, CORNER_MOON_TUCKED_SCALE,
    HERO_WIRE_CORRIDOR_MIN_PX,
};
use cadence_app::view::{
    AudioTelemetry, LensBodyView, RadialAnchor, SoundstageMacroLensView, GROUP_BUS_CONTROLS_HINT,
    MASTER_OUT_CONTROLS_HINT,
};
use cadence_app::{
    lens_kind_for_body, Action, App, CausalRank, KeyCode, KeyEvent, KeyModifiers, KeySequence,
    KeyStep, LensKind, MemoryHostIo, MoonCorner, PetalRole, RadialEffect, RadialKind,
    WireRouteKind, WorkspaceMode, DEFAULT_TOAST_TTL_SECS, FLASH_SINGLE_CHAR_CAP, MAX_RADIAL_PETALS,
};
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::graph::{
    ArpMode, AudioInSpec, BusRole, BusSpec, ClusterEndpoint, CurveSpec, EuclidSpec, EventRoute,
    GroupScope, InPort, MacroSpec, NodeBody, NodeId, NoteSpan, NotesSpec, OutPort, ParamId,
    ParamTarget, PitchSpec, ScoreEdge, ScoreTransition, SectionSpec, SplitSpec, TransformOp,
    WirePayload, TICKS_PER_BEAT, TICKS_PER_STEP,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayPatch, EqPatch, LimiterPatch, ReverbPatch,
};
use cadence_core::music::{Triad, TriadQuality};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
    SamplerModule, VcaModule, VcoModule,
};
use cadence_core::sampler::{SampleData, SampleMetadata, PEAK_BINS};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

fn press_steps(app: &mut App, strokes: &[&str]) -> cadence_app::AppOutcome {
    let steps: Vec<_> = strokes.iter().copied().map(KeyStep::stroke).collect();
    let seq = KeySequence::from_steps(steps).expect("valid key sequence");
    app.handle_key_sequence(&seq)
}

fn fresh_app() -> App {
    App::with_host_io(Arc::new(MemoryHostIo::new("/virtual")))
}

struct FullVoiceRig {
    sec_a: NodeId,
    sec_b: NodeId,
    notes: NodeId,
    transform: NodeId,
    vco: NodeId,
    sampler: NodeId,
    filter: NodeId,
    env: NodeId,
    vca: NodeId,
    group_bus: NodeId,
    macro_node: NodeId,
    master: NodeId,
    score_wire: cadence_core::graph::WireId,
    audio_wire: cadence_core::graph::WireId,
}

fn build_full_voice_rig_app() -> (App, FullVoiceRig) {
    let mut app = fresh_app();
    let sec_a = app.project().start_section;
    let master = app.project().graph.master_bus_id().unwrap();

    let sec_b = app
        .apply(Action::CreateNode {
            name: "Chorus".into(),
            body: NodeBody::Section(SectionSpec {
                bars: 2,
                ..SectionSpec::default()
            }),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    let notes = app
        .apply(Action::CreateNode {
            name: "Lead Notes".into(),
            body: NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![
                    NoteSpan::at_step(0, PitchSpec::Midi(60)),
                    NoteSpan::at_step(4, PitchSpec::Midi(64)),
                    NoteSpan::at_step(8, PitchSpec::Midi(67)),
                ],
                ..NotesSpec::default()
            }),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    let transform = app
        .apply(Action::CreateNode {
            name: "Arp Tx".into(),
            body: NodeBody::Transform(TransformOp::Arp {
                mode: ArpMode::Up,
                rate_div: 1,
                octaves: 1,
                gate: 0.75,
            }),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    let vco = app
        .apply(Action::CreateNode {
            name: "Lead VCO".into(),
            body: NodeBody::Vco(VcoModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    let sampler = app
        .apply(Action::CreateNode {
            name: "Vox Sampler".into(),
            body: NodeBody::Sampler(SamplerModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    let filter = app
        .apply(Action::CreateNode {
            name: "Main Filter".into(),
            body: NodeBody::Filter(FilterModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    let env = app
        .apply(Action::CreateNode {
            name: "Amp Env".into(),
            body: NodeBody::Env(EnvModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    let vca = app
        .apply(Action::CreateNode {
            name: "Main VCA".into(),
            body: NodeBody::Vca(VcaModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    let group_bus = app
        .apply(Action::CreateNode {
            name: "Synth Bus".into(),
            body: NodeBody::Bus(BusSpec::group()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    let macro_node = app
        .apply(Action::CreateNode {
            name: "Macro 1".into(),
            body: NodeBody::Macro(MacroSpec::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();

    // Score loop on sec_a (×2 -> Verse¹ / Verse²) then Next -> sec_b (Chorus).
    app.apply(Action::ConnectWire {
        from: (sec_a, OutPort::Out),
        to: (sec_a, InPort::ScoreIn),
        payload: WirePayload::Score(ScoreEdge::loop_back(1)),
    })
    .unwrap();
    let score_wire = app
        .apply(Action::ConnectWire {
            from: (sec_a, OutPort::Out),
            to: (sec_b, InPort::ScoreIn),
            payload: WirePayload::Score(ScoreEdge::next()),
        })
        .unwrap()
        .created_wire
        .unwrap();

    // Activation & Rank-0 internal Material wire (`notes -> transform -> vco`).
    app.apply(Action::ConnectWire {
        from: (sec_a, OutPort::Activate),
        to: (notes, InPort::ScoreActivate),
        payload: WirePayload::activate_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (notes, OutPort::Out),
        to: (transform, InPort::MainIn),
        payload: WirePayload::events_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (transform, OutPort::Out),
        to: (vco, InPort::Events),
        payload: WirePayload::events_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (notes, OutPort::Out),
        to: (env, InPort::Events),
        payload: WirePayload::events_default(),
    })
    .unwrap();

    // Audio chain: vco & sampler -> filter -> vca (modulated by env) -> group_bus -> master.
    let audio_wire = app
        .apply(Action::ConnectWire {
            from: (vco, OutPort::Out),
            to: (filter, InPort::AudioIn),
            payload: WirePayload::signal_default(),
        })
        .unwrap()
        .created_wire
        .unwrap();
    app.apply(Action::ConnectWire {
        from: (sampler, OutPort::Out),
        to: (filter, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (filter, OutPort::Out),
        to: (vca, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (env, OutPort::Out),
        to: (vca, InPort::Cv),
        payload: WirePayload::signal_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (vca, OutPort::Out),
        to: (group_bus, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (group_bus, OutPort::Out),
        to: (master, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();
    app.apply(Action::ConnectWire {
        from: (macro_node, OutPort::Out),
        to: (filter, InPort::Param(ParamId(1))),
        payload: WirePayload::signal_default(),
    })
    .unwrap();

    // Install a synthetic 4800-frame sine sample buffer onto `sampler` (100% synthetic).
    let pcm: Vec<f32> = (0..4_800)
        .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.6)
        .collect();
    let frames = pcm.len();
    let peaks = compute_waveform_peaks_window(&pcm, None, 0, frames, PEAK_BINS).into_boxed_slice();
    app.install_sample_buffer(
        sampler,
        Arc::new(SampleData {
            path_label: "synthetic_sine.wav".into(),
            resolved_path: PathBuf::from("/virtual/samples/synthetic_sine.wav"),
            name: "Synthetic Sine".into(),
            sample_rate: 48_000,
            channels: 1,
            frames,
            left: pcm.into_boxed_slice(),
            right: None,
            peaks,
            meta: SampleMetadata::default(),
        }),
    );

    (
        app,
        FullVoiceRig {
            sec_a,
            sec_b,
            notes,
            transform,
            vco,
            sampler,
            filter,
            env,
            vca,
            group_bus,
            macro_node,
            master,
            score_wire,
            audio_wire,
        },
    )
}

fn all_25_node_bodies() -> Vec<(&'static str, NodeBody, CausalRank, LensKind)> {
    vec![
        (
            "Section",
            NodeBody::Section(SectionSpec::default()),
            CausalRank::Score,
            LensKind::ConductorOrbit,
        ),
        (
            "Notes",
            NodeBody::Notes(NotesSpec::default()),
            CausalRank::Material,
            LensKind::PhraseBloom,
        ),
        (
            "Euclidean",
            NodeBody::Euclidean(EuclidSpec::default()),
            CausalRank::Material,
            LensKind::PolyrhythmMatrix,
        ),
        (
            "Transform",
            NodeBody::Transform(TransformOp::Reverse),
            CausalRank::Material,
            LensKind::TransformDiff,
        ),
        (
            "Curve",
            NodeBody::Curve(CurveSpec::default()),
            CausalRank::Material,
            LensKind::AdsrCurve,
        ),
        (
            "Lfo",
            NodeBody::Lfo(LfoModule::default()),
            CausalRank::Material,
            LensKind::AdsrCurve,
        ),
        (
            "Macro",
            NodeBody::Macro(MacroSpec::default()),
            CausalRank::Material,
            LensKind::SoundstageMacro,
        ),
        (
            "Vco",
            NodeBody::Vco(VcoModule::default()),
            CausalRank::Voices,
            LensKind::Oscilloscope,
        ),
        (
            "Sampler",
            NodeBody::Sampler(SamplerModule::default()),
            CausalRank::Voices,
            LensKind::WaveformSlice,
        ),
        (
            "Noise",
            NodeBody::Noise(NoiseModule::default()),
            CausalRank::Voices,
            LensKind::Oscilloscope,
        ),
        (
            "Resonator",
            NodeBody::Resonator(ResonatorModule::default()),
            CausalRank::Voices,
            LensKind::SpaceTapModal,
        ),
        (
            "Split",
            NodeBody::Split(SplitSpec::default()),
            CausalRank::Voices,
            LensKind::SoundstageMacro,
        ),
        (
            "AudioIn",
            NodeBody::AudioIn(AudioInSpec::default()),
            CausalRank::Voices,
            LensKind::Oscilloscope,
        ),
        (
            "Filter",
            NodeBody::Filter(FilterModule::default()),
            CausalRank::Processing,
            LensKind::BodeEq,
        ),
        (
            "Eq",
            NodeBody::Eq(EqPatch::default()),
            CausalRank::Processing,
            LensKind::BodeEq,
        ),
        (
            "Env",
            NodeBody::Env(EnvModule::default()),
            CausalRank::Processing,
            LensKind::AdsrCurve,
        ),
        (
            "Vca",
            NodeBody::Vca(VcaModule::default()),
            CausalRank::Processing,
            LensKind::TransferGr,
        ),
        (
            "Drive",
            NodeBody::Drive(DriveModule::default()),
            CausalRank::Processing,
            LensKind::TransferGr,
        ),
        (
            "LoFi",
            NodeBody::LoFi(LoFiModule::default()),
            CausalRank::Processing,
            LensKind::TransferGr,
        ),
        (
            "Compressor",
            NodeBody::Compressor(CompressorPatch::default()),
            CausalRank::Processing,
            LensKind::TransferGr,
        ),
        (
            "Limiter",
            NodeBody::Limiter(LimiterPatch::default()),
            CausalRank::Processing,
            LensKind::TransferGr,
        ),
        (
            "Chorus",
            NodeBody::Chorus(ChorusPatch::default()),
            CausalRank::Processing,
            LensKind::SpaceTapModal,
        ),
        (
            "Delay",
            NodeBody::Delay(DelayPatch::default()),
            CausalRank::Processing,
            LensKind::SpaceTapModal,
        ),
        (
            "Reverb",
            NodeBody::Reverb(ReverbPatch::default()),
            CausalRank::Processing,
            LensKind::SpaceTapModal,
        ),
        (
            "GroupBus",
            NodeBody::Bus(BusSpec::group()),
            CausalRank::Buses,
            LensKind::SoundstageMacro,
        ),
    ]
}

#[test]
fn starfield_is_deterministic_zero_persisted_coords_and_classifies_all_25_node_bodies() {
    let (mut app, rig) = build_full_voice_rig_app();

    // 1. Project serialization carries ZERO persisted world pixel coordinates.
    let json = serde_json::to_string(app.project()).unwrap();
    assert!(!json.contains("world_x"));
    assert!(!json.contains("world_y"));

    // 2. Deterministic solver output across repeated invocations.
    let layout_a = solve_starfield(app.project(), app.nav().active_section, app.starfield());
    let layout_b = solve_starfield(app.project(), app.nav().active_section, app.starfield());
    assert_eq!(layout_a.nodes.len(), layout_b.nodes.len());
    for (na, nb) in layout_a.nodes.iter().zip(&layout_b.nodes) {
        assert_eq!(na.endpoint, nb.endpoint);
        assert_eq!(na.world_x.to_bits(), nb.world_x.to_bits());
        assert_eq!(na.world_y.to_bits(), nb.world_y.to_bits());
        assert_eq!(na.breath_dx.to_bits(), nb.breath_dx.to_bits());
        assert_eq!(na.breath_dy.to_bits(), nb.breath_dy.to_bits());
    }

    // 3. Exhaustive causal rank & LensKind classification across all 25 NodeBody kinds.
    for (name, body, expected_rank, expected_lens) in all_25_node_bodies() {
        assert_eq!(
            classify_causal_rank(&body),
            expected_rank,
            "Rank mismatch for {name}"
        );
        assert_eq!(
            lens_kind_for_body(&body),
            expected_lens,
            "LensKind mismatch for {name}"
        );
    }

    // 4. Causal West -> East x ordering: Material < Voices < Processing < Output, and Score sits South.
    let x_of = |nid: NodeId| {
        layout_a
            .node_for(ClusterEndpoint::Node(nid))
            .unwrap()
            .world_x
    };
    let y_of = |nid: NodeId| {
        layout_a
            .node_for(ClusterEndpoint::Node(nid))
            .unwrap()
            .world_y
    };
    assert!(x_of(rig.sec_a) < x_of(rig.notes));
    assert_eq!(x_of(rig.sec_a), x_of(rig.sec_b));
    assert!(
        y_of(rig.sec_a) < y_of(rig.sec_b),
        "Column 0 West Score sections must flow strictly Top -> Bottom"
    );
    assert!(
        x_of(rig.notes) < x_of(rig.transform),
        "MaterialSource (`Notes`) must sit strictly West of MaterialTransform (`Transform`)"
    );
    assert!(x_of(rig.transform) < x_of(rig.vco));
    assert!(x_of(rig.vco) < x_of(rig.filter));
    assert!(x_of(rig.filter) < x_of(rig.group_bus));
    assert!(x_of(rig.group_bus) < x_of(rig.master));

    // 5. Material -> Transform wire (`notes -> transform`) flows West -> East (`CausalBezier`).
    let mat_wire = layout_a
        .wires
        .iter()
        .find(|w| {
            w.from == ClusterEndpoint::Node(rig.notes)
                && w.to == ClusterEndpoint::Node(rig.transform)
        })
        .expect("MaterialSource -> MaterialTransform wire present");
    assert_eq!(mat_wire.route_kind, WireRouteKind::CausalBezier);
    assert!(mat_wire.p0[0] < mat_wire.p3[0]);

    // 6. Activate wires (`sec_a -> notes`) route as `WireRouteKind::Activate` with corridor pill `t = 0.28`.
    let act_wire = layout_a
        .wires
        .iter()
        .find(|w| w.route_kind == WireRouteKind::Activate)
        .expect("Section -> Material Activate wire present");
    assert!((act_wire.label_t - 0.28).abs() < 1e-4);

    // 7. `zoom_one_to_one` resets zoom to 1.00× and centers on `focus_id`.
    app.starfield_mut().set_zoom(0.5);
    app.starfield_mut().pan_by(999.0, -777.0);
    app.starfield_mut().zoom_one_to_one(&layout_a);
    let foc_center = layout_a
        .node_for(app.starfield().focus_id)
        .unwrap()
        .canonical_rect()
        .center();
    assert!((app.starfield().cam_zoom - 1.0).abs() < 1e-6);
    assert!((app.starfield().pan_x - foc_center[0]).abs() < 1e-3);
    assert!((app.starfield().pan_y - foc_center[1]).abs() < 1e-3);
}

#[test]
fn two_stage_selection_zero_px_roam_esc_snap_zoom_stack_and_hero_breathing() {
    let (mut app, rig) = build_full_voice_rig_app();
    app.commit_center(rig.vco);

    // Apply custom non-default zoom and pan before roaming.
    app.starfield_mut().set_zoom(1.45);
    app.starfield_mut().pan_by(42.0, -18.0);
    let cam_before = (
        app.starfield().cam_zoom,
        app.starfield().pan_x,
        app.starfield().pan_y,
    );

    // Record canonical world coordinates BEFORE promoting a different Hero.
    let before_world: Vec<(ClusterEndpoint, f32, f32)> =
        solve_starfield(app.project(), app.nav().active_section, app.starfield())
            .nodes
            .iter()
            .map(|n| (n.endpoint, n.world_x, n.world_y))
            .collect();

    // Roam focus (`l` to Filter) -> 0.0 px camera motion and `center_id` stays `vco`!
    press_steps(&mut app, &["l"]);
    assert_eq!(app.starfield().center_id, rig.vco);
    assert_eq!(app.starfield().focus_id, ClusterEndpoint::Node(rig.filter));
    assert_eq!(
        (
            app.starfield().cam_zoom,
            app.starfield().pan_x,
            app.starfield().pan_y
        ),
        cam_before,
        "hjkl roam must produce 0.0 px camera motion"
    );

    // `[` / `]` cycle siblings with 0.0 px camera motion.
    let prev_focus = app.starfield().focus_id;
    press_steps(&mut app, &["]"]);
    assert_ne!(app.starfield().focus_id, prev_focus);
    assert_eq!(app.starfield().center_id, rig.vco);
    assert_eq!(app.starfield().pan_x, cam_before.1);

    // `Esc` snaps `focus_id` cleanly back onto `center_id`.
    press_steps(&mut app, &["Esc"]);
    assert_eq!(app.starfield().focus_id, ClusterEndpoint::Node(rig.vco));

    // Roam East to Filter and press `Enter` -> promotes `center_id = filter` preserving exact `1.45×` zoom!
    press_steps(&mut app, &["l", "Enter"]);
    assert_eq!(app.starfield().center_id, rig.filter);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Map);
    assert!((app.starfield().cam_zoom - 1.45).abs() < 1e-6);

    // Hero breathing opens >= 80 px corridors around active Hero WITHOUT moving canonical `world_x`/`world_y`!
    let after_layout = solve_starfield(app.project(), app.nav().active_section, app.starfield());
    let after_world: Vec<(ClusterEndpoint, f32, f32)> = after_layout
        .nodes
        .iter()
        .map(|n| (n.endpoint, n.world_x, n.world_y))
        .collect();
    assert_eq!(
        before_world, after_world,
        "Hero breathing must never mutate canonical (world_x, world_y)"
    );
    for w in after_layout.wires.iter().filter(|w| {
        (w.from == ClusterEndpoint::Node(rig.filter) || w.to == ClusterEndpoint::Node(rig.filter))
            && w.route_kind == WireRouteKind::CausalBezier
    }) {
        assert!(
            w.corridor_px >= HERO_WIRE_CORRIDOR_MIN_PX,
            "Active Hero wire corridor must be >= {HERO_WIRE_CORRIDOR_MIN_PX}px, got {}",
            w.corridor_px
        );
    }

    // `Enter` on active Hero (`filter`) dives into `BodeEq` Lens and pushes exact camera onto `lens_stack`!
    let pre_dive = (
        app.starfield().cam_zoom,
        app.starfield().pan_x,
        app.starfield().pan_y,
        app.starfield().center_id,
        app.starfield().focus_id,
    );
    press_steps(&mut app, &["Enter"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    assert_eq!(app.mode_name(), "LENS");
    assert_eq!(app.starfield().lens_stack.len(), 1);
    assert_eq!(
        app.starfield().active_lens().unwrap().lens_kind,
        LensKind::BodeEq
    );

    // Strict Lens Input Firewall: `0`, `1`, `-`, `=`, `[`, `]`, `Home` never mutate Map camera!
    press_steps(&mut app, &["0", "1", "-", "=", "[", "]", "Home"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    assert!((app.starfield().cam_zoom - pre_dive.0).abs() < 1e-6);
    assert!((app.starfield().pan_x - pre_dive.1).abs() < 1e-6);
    assert!((app.starfield().pan_y - pre_dive.2).abs() < 1e-6);

    // `Backspace` pops `lens_stack` restoring exact pre-dive zoom, pan, center, and focus!
    press_steps(&mut app, &["Backspace"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Map);
    assert_eq!(app.starfield().lens_stack.len(), 0);
    assert!((app.starfield().cam_zoom - pre_dive.0).abs() < 1e-6);
    assert!((app.starfield().pan_x - pre_dive.1).abs() < 1e-6);
    assert!((app.starfield().pan_y - pre_dive.2).abs() < 1e-6);
    assert_eq!(app.starfield().center_id, pre_dive.3);
    assert_eq!(app.starfield().focus_id, pre_dive.4);

    // `Shift+Enter` on non-center neighbor promotes + dives in one chord!
    press_steps(&mut app, &["h", "Shift+Enter"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    assert_ne!(app.starfield().center_id, rig.filter);

    // `g 1` pops `Lens -> Map` BEFORE resetting zoom to `1.00×`!
    press_steps(&mut app, &["g", "1"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Map);
    assert!(app.starfield().lens_stack.is_empty());
    assert!((app.starfield().cam_zoom - CAM_ZOOM_DEFAULT).abs() < 1e-6);

    // Re-dive Lens and test `g 0` popping `Lens -> Map` BEFORE fitting!
    press_steps(&mut app, &["Enter"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    press_steps(&mut app, &["g", "0"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Map);
    assert!(app.starfield().cam_zoom >= CAM_ZOOM_MIN && app.starfield().cam_zoom <= CAM_ZOOM_MAX);

    // `-` / `=` step zoom strictly within `[0.35, 2.20]`, `1` resets to `1.00×`.
    press_steps(&mut app, &["1", "=", "="]);
    assert!(app.starfield().cam_zoom > CAM_ZOOM_DEFAULT);
    for _ in 0..20 {
        press_steps(&mut app, &["="]);
    }
    assert!((app.starfield().cam_zoom - CAM_ZOOM_MAX).abs() < 1e-5);
    for _ in 0..30 {
        press_steps(&mut app, &["-"]);
    }
    assert!((app.starfield().cam_zoom - CAM_ZOOM_MIN).abs() < 1e-5);
    press_steps(&mut app, &["1"]);
    assert!((app.starfield().cam_zoom - CAM_ZOOM_DEFAULT).abs() < 1e-6);

    // `H/J/K/L` shift-roam + promote preserving exact zoom!
    app.commit_center(rig.vco);
    app.starfield_mut().set_zoom(1.33);
    press_steps(&mut app, &["L"]);
    assert_eq!(app.starfield().center_id, rig.filter);
    assert!((app.starfield().cam_zoom - 1.33).abs() < 1e-6);
}

#[test]
fn large_graph_broadcast_collapse_and_ephemeral_fold_peek_never_dirties_document() {
    let mut app = fresh_app();
    let master = app.project().graph.master_bus_id().unwrap();

    // Build a > 50-node synthetic graph with a Rank-0 Macro -> Rank-3 Group Bus broadcast wire (rank_span = 3).
    let macro_id = app
        .apply(Action::CreateNode {
            name: "Global Macro".into(),
            body: NodeBody::Macro(MacroSpec::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let bus_id = app
        .apply(Action::CreateNode {
            name: "Far Bus".into(),
            body: NodeBody::Bus(BusSpec::group()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let broadcast_wire = app
        .apply(Action::ConnectWire {
            from: (macro_id, OutPort::Out),
            to: (bus_id, InPort::Param(ParamId(0))),
            payload: WirePayload::signal_default(),
        })
        .unwrap()
        .created_wire
        .unwrap();

    let mut extra_vcos = Vec::new();
    for i in 0..(BROADCAST_COLLAPSE_NODE_THRESHOLD + 4) {
        let nid = app
            .apply(Action::CreateNode {
                name: format!("Osc {i:02}"),
                body: NodeBody::Vco(VcoModule::default()),
                group: None,
            })
            .unwrap()
            .created_node
            .unwrap();
        extra_vcos.push(nid);
    }
    assert!(app.project().graph.nodes().len() > BROADCAST_COLLAPSE_NODE_THRESHOLD);

    // Center an unrelated node (`extra_vcos[0]`) -> broadcast wire spanning >= 3 ranks collapses!
    app.commit_center(extra_vcos[0]);
    let layout = solve_starfield(app.project(), app.nav().active_section, app.starfield());
    let bw = layout
        .wires
        .iter()
        .find(|w| w.wire_id == broadcast_wire)
        .expect("broadcast wire present");
    assert!(bw.rank_span >= 3);
    assert!(
        bw.collapsed,
        "Non-1-hop broadcast wire spanning >= 3 ranks must collapse when nodes > 50"
    );
    assert!(layout.broadcast_collapsed_count >= 1);

    // Hovering the broadcast wire reveals it immediately!
    app.set_hovered_wire(Some(broadcast_wire));
    let hovered = solve_starfield(app.project(), app.nav().active_section, app.starfield());
    assert!(
        !hovered
            .wires
            .iter()
            .find(|w| w.wire_id == broadcast_wire)
            .unwrap()
            .collapsed
    );
    app.set_hovered_wire(None);

    // Focusing either endpoint also reveals it!
    app.set_focus(ClusterEndpoint::Node(macro_id));
    let focused = solve_starfield(app.project(), app.nav().active_section, app.starfield());
    assert!(
        !focused
            .wires
            .iter()
            .find(|w| w.wire_id == broadcast_wire)
            .unwrap()
            .collapsed
    );

    // Ephemeral fold peek: wrap two VCOs into a folded group, mark saved (clean), then peek!
    let grp_id = app
        .apply(Action::WrapGroup {
            name: "Synth Bank".into(),
            scope: GroupScope::Visual,
            members: BTreeSet::from([extra_vcos[1], extra_vcos[2]]),
        })
        .unwrap()
        .created_group
        .unwrap();
    app.apply(Action::ToggleGroupFold { group: grp_id })
        .unwrap();
    assert!(app.project().graph.group(grp_id).unwrap().folded);
    app.mark_saved(None);
    assert!(!app.dirty());
    let undo_before = app.undo_depth();

    app.commit_center(master);
    let folded_layout = solve_starfield(app.project(), app.nav().active_section, app.starfield());
    assert!(folded_layout
        .node_for(ClusterEndpoint::FoldedGroup(grp_id))
        .is_some());
    assert!(folded_layout
        .node_for(ClusterEndpoint::Node(extra_vcos[1]))
        .is_none());

    // Ephemeral peek unfolds members visually with ZERO dirty flag and ZERO Undo push!
    assert!(app.toggle_peek_folded_group(grp_id));
    assert!(
        !app.dirty(),
        "Ephemeral fold peek must never dirty Document"
    );
    assert_eq!(
        app.undo_depth(),
        undo_before,
        "Ephemeral fold peek must never push Undo"
    );
    assert!(app.project().graph.group(grp_id).unwrap().folded);
    let peeked_layout = solve_starfield(app.project(), app.nav().active_section, app.starfield());
    assert!(peeked_layout
        .node_for(ClusterEndpoint::Node(extra_vcos[1]))
        .is_some());
    assert!(peeked_layout
        .node_for(ClusterEndpoint::Node(extra_vcos[2]))
        .is_some());
}

#[test]
fn arrangement_ribbon_and_four_corner_moons_tonnetz_autofollow_ghost_and_tuck() {
    let (mut app, rig) = build_full_voice_rig_app();
    let tel = AudioTelemetry::default();

    // 1. Slim Floating Arrangement Ribbon: default visible, proportional pass spans (`Section 1¹`, `Section 1²`, `Chorus`),
    //    2 px slivers, Vamp lock on exact unrolled pass bar span, and hover Starfield cross-illumination!
    let view = app.workspace_view(&tel);
    assert!(view.arrangement_ribbon.visible);
    assert_eq!(view.arrangement_ribbon.spans.len(), 3);
    assert!(view.arrangement_ribbon.spans[0].display_label.contains('¹'));
    assert!(view.arrangement_ribbon.spans[1].display_label.contains('²'));
    assert_eq!(view.arrangement_ribbon.spans[2].display_label, "Chorus");
    assert!(
        !view.arrangement_ribbon.spans[0].slivers.is_empty(),
        "Active pass must emit 2px rig density slivers from active_parts"
    );

    // Advance into pass #2 (`Section 1` defaults to 4 bars), then lock Vamp on pass #2!
    let pass1_bars = view.arrangement_ribbon.spans[0].bars;
    app.advance(&format!("{pass1_bars} bars")).unwrap();
    app.apply(Action::SetVamp { enabled: true }).unwrap();
    let vamp_view = app.workspace_view(&tel);
    assert!(!vamp_view.arrangement_ribbon.spans[0].is_vamped);
    assert!(vamp_view.arrangement_ribbon.spans[1].is_vamped);
    let pass2 = &vamp_view.arrangement_ribbon.spans[1];
    assert_eq!(pass2.start_bar, u32::from(pass1_bars));
    assert_eq!(
        pass2.vamp_bar_span,
        Some((pass2.start_bar, pass2.start_bar + u32::from(pass2.bars)))
    );

    // Hovering ribbon span #0 cross-illuminates active Starfield nodes!
    app.set_hovered_ribbon_span(Some(0));
    let hover_view = app.workspace_view(&tel);
    assert!(hover_view
        .starfield
        .nodes
        .iter()
        .any(|n| n.endpoint == ClusterEndpoint::Node(rig.notes) && n.is_illuminated));
    app.set_hovered_ribbon_span(None);

    // `g r` toggles Arrangement Ribbon visibility cleanly.
    press_steps(&mut app, &["g", "r"]);
    assert!(!app.workspace_view(&tel).arrangement_ribbon.visible);
    press_steps(&mut app, &["g", "r"]);
    assert!(app.workspace_view(&tel).arrangement_ribbon.visible);

    // 2. TR Corner Moon (`Alt+1`): direct `P` / `L` / `R` Neo-Riemannian flips via `transform_midi_triad`!
    app.starfield_mut().tonnetz_triad = Triad::new(0, TriadQuality::Major); // C Major
    press_steps(&mut app, &["Alt+1"]);
    assert_eq!(app.starfield().focused_moon, Some(MoonCorner::TopRight));
    let flip_out = press_steps(&mut app, &["P"]);
    assert!(
        flip_out
            .commands
            .iter()
            .any(|c| matches!(c, cadence_app::HostCommand::LiveNotePreview { .. })),
        "TR Tonnetz flip must audition chord notes via LiveNotePreview"
    );
    assert_eq!(
        app.starfield().tonnetz_triad,
        Triad::new(0, TriadQuality::Minor)
    ); // C Minor
    press_steps(&mut app, &["L"]);
    assert_eq!(
        app.starfield().tonnetz_triad,
        Triad::new(8, TriadQuality::Major)
    ); // Ab Major
    press_steps(&mut app, &["R"]);
    assert_eq!(
        app.starfield().tonnetz_triad,
        Triad::new(5, TriadQuality::Minor)
    ); // F Minor
    press_steps(&mut app, &["Esc"]);
    assert_eq!(app.starfield().focused_moon, None);

    // 3. BL Corner Moon Auto-Follow inside `PhraseBloom` (`Notes`) AND `WaveformSlice` (`Sampler`):
    //    deterministically surfaces downstream Filter, Amp Env, and Group Bus AND moons tuck to 0.75×!
    app.commit_center(rig.notes);
    press_steps(&mut app, &["Enter"]);
    let notes_lens_view = app.workspace_view(&tel);
    assert_eq!(notes_lens_view.moons.auto_follow_source, Some(rig.notes));
    assert!(notes_lens_view
        .moons
        .auto_follow_chain
        .contains(&rig.filter));
    assert!(notes_lens_view.moons.auto_follow_chain.contains(&rig.env));
    assert!(notes_lens_view
        .moons
        .auto_follow_chain
        .contains(&rig.group_bus));
    assert!(notes_lens_view.moons.bottom_left.tucked);
    assert!((notes_lens_view.moons.bottom_left.scale - CORNER_MOON_TUCKED_SCALE).abs() < 1e-6);

    // Sculpting downstream Filter cutoff directly from tucked BL Moon (`Alt+2` -> `k` -> `Esc`)!
    let cutoff_target = ParamTarget::node(rig.filter, ParamId(1));
    let cutoff_before = app.read_param_norm(cutoff_target).unwrap();
    press_steps(&mut app, &["Alt+2", "k", "k", "Esc"]);
    let cutoff_after = app.read_param_norm(cutoff_target).unwrap();
    assert!(
        cutoff_after > cutoff_before,
        "BL Auto-Follow Moon must sculpt downstream Filter cutoff directly ({cutoff_before} -> {cutoff_after})"
    );
    press_steps(&mut app, &["Backspace"]); // back to Map

    // Verify BL Auto-Follow inside `WaveformSlice` (`Sampler`) too!
    app.commit_center(rig.sampler);
    press_steps(&mut app, &["Enter"]);
    let smp_lens_view = app.workspace_view(&tel);
    assert_eq!(smp_lens_view.moons.auto_follow_source, Some(rig.sampler));
    assert!(smp_lens_view.moons.auto_follow_chain.contains(&rig.filter));
    assert!(smp_lens_view.moons.auto_follow_chain.contains(&rig.env));
    assert!(smp_lens_view
        .moons
        .auto_follow_chain
        .contains(&rig.group_bus));
    press_steps(&mut app, &["Backspace"]);

    // 4. Auto-ghosting (`0.14` alpha) in Map mode whenever `focus_id` screen rect overlaps a corner moon!
    let layout = solve_starfield(app.project(), app.nav().active_section, app.starfield());
    let focused_node = layout
        .node_for(app.starfield().focus_id)
        .expect("focused node in layout");
    let r = focused_node.projected_rect();
    // Pan so the focused card lands right over Top-Right corner (screen x ~ 1230, y ~ 50).
    app.starfield_mut().zoom_one_to_one(&layout);
    app.starfield_mut().pan_x = r.x + 640.0 - 1230.0;
    app.starfield_mut().pan_y = r.y + 360.0 - 50.0;
    let ghost_view = app.workspace_view(&tel);
    assert!(
        ghost_view.moons.top_right.ghosted,
        "TR Moon must auto-ghost when Map focus rect overlaps top-right corner"
    );
    assert!((ghost_view.moons.top_right.alpha - CORNER_MOON_GHOST_ALPHA).abs() < 1e-6);
}

#[test]
fn all_graphic_lenses_phrase_bloom_waveform_z_soundstage_and_bode_spot() {
    let (mut app, rig) = build_full_voice_rig_app();
    let tel = AudioTelemetry::default();

    // 1. Verify Bode axis SPOT round-trip constants from `lens::dsp_eval`.
    assert_eq!(BODE_MIN_HZ, 20.0);
    assert_eq!(BODE_MAX_HZ, 20_000.0);
    assert_eq!(EQ_PLOT_DB_MIN, -18.0);
    assert_eq!(EQ_PLOT_DB_SPAN, 36.0);
    assert_eq!(FILTER_PLOT_DB_MIN, -36.0);
    assert_eq!(FILTER_PLOT_DB_SPAN, 54.0);
    let mid_hz = 1_000.0;
    let roundtrip = bode_norm_to_freq(bode_freq_to_norm(mid_hz));
    assert!((roundtrip - mid_hz).abs() < 0.01);

    // 2. `PhraseBloom` (960 PPQ, `/` rational tuplet split, `c` chord voicing, `=` span-merging tie, P/L/R flip, velocity lane `v`).
    app.commit_center(rig.notes);
    press_steps(&mut app, &["Enter"]);
    assert_eq!(app.lens().phrase_grid_ticks, TICKS_PER_STEP);
    // `c` on C4 (60) in default C Minor scale builds a diatonic C Minor triad `[60, 63, 67]`;
    // `P` flips to C Major `[60, 64, 67]`.
    press_steps(&mut app, &["c"]);
    let chord_tones = match &app.project().graph.node(rig.notes).unwrap().body {
        NodeBody::Notes(ns) => ns.events[0].notes.clone(),
        _ => Vec::new(),
    };
    assert_eq!(
        chord_tones,
        vec![
            PitchSpec::Midi(60),
            PitchSpec::Midi(63),
            PitchSpec::Midi(67)
        ],
        "`c` must voice a diatonic triad in the active scale from the focused note"
    );
    press_steps(&mut app, &["P"]);
    let flipped_tones = match &app.project().graph.node(rig.notes).unwrap().body {
        NodeBody::Notes(ns) => ns.events[0].notes.clone(),
        _ => Vec::new(),
    };
    assert_eq!(
        flipped_tones,
        vec![
            PitchSpec::Midi(60),
            PitchSpec::Midi(64),
            PitchSpec::Midi(67)
        ],
        "`P` inside PhraseBloom must perform Neo-Riemannian Parallel flip (C Min -> C Maj)"
    );
    // `=` performs true span-merging tie, absorbing the next span's duration!
    let (count_before, dur_before) = match &app.project().graph.node(rig.notes).unwrap().body {
        NodeBody::Notes(ns) => (ns.events.len(), ns.events[0].dur_tick),
        _ => (0, 0),
    };
    press_steps(&mut app, &["="]);
    let (count_after, dur_after) = match &app.project().graph.node(rig.notes).unwrap().body {
        NodeBody::Notes(ns) => (ns.events.len(), ns.events[0].dur_tick),
        _ => (0, 0),
    };
    assert_eq!(count_after, count_before - 1);
    assert!(
        dur_after > dur_before,
        "`=` must absorb the next span's duration into the focused span"
    );
    // `/` -> `3` subdivides the merged span into 3 rational triplet sub-spans!
    press_steps(&mut app, &["/", "3"]);
    assert_eq!(app.lens().phrase_grid_ticks, TICKS_PER_BEAT / 3);
    let after_split_count = match &app.project().graph.node(rig.notes).unwrap().body {
        NodeBody::Notes(ns) => ns.events.len(),
        _ => 0,
    };
    assert_eq!(after_split_count, count_after + 2);

    // Toggle velocity lane (`v`) and nudge velocity up (`k`), then `Esc` exits velocity lane before popping Lens!
    press_steps(&mut app, &["v"]);
    assert!(app.lens().phrase_velocity_lane);
    let vel_before = match &app.project().graph.node(rig.notes).unwrap().body {
        NodeBody::Notes(ns) => ns.events[0].velocity,
        _ => 0.0,
    };
    press_steps(&mut app, &["k"]);
    let vel_after = match &app.project().graph.node(rig.notes).unwrap().body {
        NodeBody::Notes(ns) => ns.events[0].velocity,
        _ => 0.0,
    };
    assert!(vel_after > vel_before);
    press_steps(&mut app, &["Esc"]);
    assert!(!app.lens().phrase_velocity_lane);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    press_steps(&mut app, &["Backspace"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Map);

    // 3. `WaveformSlice`: `Z` (`Shift+Z`) toggles Zero-Snap while lowercase `z` stays Global Pin/Group Leader!
    app.commit_center(rig.sampler);
    press_steps(&mut app, &["Enter"]);
    let zsnap_before = app.lens().zero_snap;
    press_steps(&mut app, &["Z"]);
    assert_eq!(app.lens().zero_snap, !zsnap_before);
    assert!(
        app.radial().is_none(),
        "`Z` must toggle Zero-Snap directly inside WaveformSlice"
    );
    press_steps(&mut app, &["z"]);
    assert_eq!(
        app.radial().map(|r| r.kind),
        Some(RadialKind::GroupMenu),
        "Lowercase `z` must ALWAYS stay reserved as Global Pin/Group Leader"
    );
    press_steps(&mut app, &["Esc", "Backspace"]);

    // 4. `SoundstageMacro`: Master Out shows `L / R / Ceiling` while Group Bus shows `Reverb / Delay Sends`!
    app.commit_center(rig.master);
    press_steps(&mut app, &["Enter"]);
    let master_lens = app.workspace_view(&tel).lens.expect("Master lens active");
    match &master_lens.body {
        LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
            role,
            controls_hint,
            ..
        }) => {
            assert_eq!(*role, BusRole::Master);
            assert_eq!(*controls_hint, MASTER_OUT_CONTROLS_HINT);
        }
        other => panic!("expected SoundstageMacro::Bus for Master Out, got {other:?}"),
    }
    press_steps(&mut app, &["Backspace"]);

    app.commit_center(rig.group_bus);
    press_steps(&mut app, &["Enter"]);
    let bus_lens = app
        .workspace_view(&tel)
        .lens
        .expect("Group Bus lens active");
    match &bus_lens.body {
        LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
            role,
            controls_hint,
            ..
        }) => {
            assert_eq!(*role, BusRole::Group);
            assert_eq!(*controls_hint, GROUP_BUS_CONTROLS_HINT);
        }
        other => panic!("expected SoundstageMacro::Bus for Group Bus, got {other:?}"),
    }
    press_steps(&mut app, &["Backspace"]);

    // 5. Project ALL 25 NodeBody kinds through Full-Stage Graphic Lenses cleanly without panic!
    for (name, body, _, expected_kind) in all_25_node_bodies() {
        let nid = app
            .apply(Action::CreateNode {
                name: format!("All25 {name}"),
                body,
                group: None,
            })
            .unwrap()
            .created_node
            .unwrap();
        app.commit_center(nid);
        assert!(app.dive_active_lens());
        let lv = app
            .workspace_view(&tel)
            .lens
            .unwrap_or_else(|| panic!("Lens view missing for {name}"));
        assert_eq!(lv.kind, expected_kind, "LensView kind mismatch for {name}");
        assert!(app.pop_lens());
    }
}

#[test]
fn radials_node_ops_starter_rigs_wire_titles_score_jump_hints_pills_and_w_safety() {
    let (mut app, rig) = build_full_voice_rig_app();
    let tel = AudioTelemetry::default();

    // 1. Zero `Delete Node` in `e` Sculpt across ALL nodes; destructive ops live strictly in `x` Node Ops!
    for (&nid, node) in app.project().graph.nodes() {
        let sculpt = menus::build_node_sculpt_radial(
            app.project(),
            nid,
            RadialAnchor::Cluster([0.0, 0.0]),
            None,
        )
        .unwrap();
        assert!(sculpt.petals.len() <= MAX_RADIAL_PETALS);
        assert!(
            !sculpt.petals.iter().any(|p| matches!(
                p.role,
                PetalRole::Action(RadialEffect::DeleteNode(_) | RadialEffect::DissolveNode(_))
            )),
            "Node '{}' `e` Sculpt radial must never expose destructive Delete/Dissolve",
            node.name
        );
    }

    // `x -> r` Rename, `x -> x` Dissolve, `x -> d` Delete on non-Master; Master has zero Delete/Dissolve!
    let master_ops = menus::build_node_ops_radial(
        app.project(),
        rig.master,
        None,
        RadialAnchor::Cluster([0.0, 0.0]),
    )
    .unwrap();
    assert!(!master_ops.petals.iter().any(|p| matches!(
        p.role,
        PetalRole::Action(RadialEffect::DeleteNode(_) | RadialEffect::DissolveNode(_))
    )));

    let flt_ops = menus::build_node_ops_radial(
        app.project(),
        rig.filter,
        Some(rig.audio_wire),
        RadialAnchor::Cluster([0.0, 0.0]),
    )
    .unwrap();
    assert!(flt_ops.petals.iter().any(|p| p.label == "Dissolve Node"));
    assert!(flt_ops.petals.iter().any(|p| p.label == "Delete Node"));
    assert!(flt_ops.petals.iter().any(|p| p.label == "Rename Node"));
    assert!(flt_ops.petals.iter().any(|p| p.label == "Unplug Wire"));

    // Interactive `x -> d` deletes focused non-Master node cleanly!
    app.commit_center(rig.macro_node);
    press_steps(&mut app, &["x", "d"]);
    assert!(app.project().graph.node(rig.macro_node).is_none());
    press_steps(&mut app, &["u"]); // Undo delete
    assert!(app.project().graph.node(rig.macro_node).is_some());

    // 2. Human `A -> B` wire radial titles (never `Wire · N`) and `[r] Score Jump >` strictly on Score wires!
    let score_rad =
        topology_menus::build_wire_sculpt_radial(app.project(), rig.score_wire, [0.0, 0.0])
            .unwrap();
    assert!(
        score_rad.title.contains("->") && !score_rad.title.starts_with("Wire ·"),
        "Wire radial title must be human `A -> B`, got {:?}",
        score_rad.title
    );
    assert!(
        score_rad.petals.iter().any(|p| p.label == "Score Jump >"),
        "Score wire radial must expose `[r] Score Jump >`"
    );

    let audio_rad =
        topology_menus::build_wire_sculpt_radial(app.project(), rig.audio_wire, [0.0, 0.0])
            .unwrap();
    assert!(audio_rad.title.contains("->") && !audio_rad.title.starts_with("Wire ·"));
    assert!(
        !audio_rad.petals.iter().any(|p| p.label == "Score Jump >"),
        "Audio wire radial must NOT expose Score Jump"
    );

    // Execute `[r] Score Jump >` -> `[s]` Dal Segno on Score wire!
    app.commit_center(rig.sec_a);
    app.set_focus(ClusterEndpoint::Node(rig.sec_b));
    press_steps(&mut app, &["w", "r", "s"]);
    assert_eq!(
        app.project().graph.wire(rig.score_wire).unwrap().payload,
        WirePayload::Score(ScoreEdge {
            transition: ScoreTransition::DalSegno,
            pickup_steps: 0
        })
    );

    // 3. `=` exact input surfaces enum / unit hints in `RadialHaloView.title`!
    app.commit_center(rig.filter);
    press_steps(&mut app, &["e", "c", "="]);
    let eq_view = app.workspace_view(&tel).radial.expect("Sculpt radial open");
    assert!(
        eq_view.title.contains("Hz"),
        "Exact input title must include scale/unit hint, got {:?}",
        eq_view.title
    );
    press_steps(&mut app, &["Esc", "Esc"]);

    // 4. `t` Transport radial displays explicit `[ON]` / `[OFF]` pills!
    app.apply(Action::SetPlay { playing: true }).unwrap();
    app.apply(Action::SetVamp { enabled: false }).unwrap();
    let tr =
        global_menus::build_transport_radial(app.transport(), RadialAnchor::Cluster([0.0, 0.0]));
    assert!(tr.petals.len() <= MAX_RADIAL_PETALS);
    assert!(tr.petals.iter().any(|p| p.label == "Play [ON]"));
    assert!(tr.petals.iter().any(|p| p.label == "Vamp [OFF]"));

    // 5. `i` on Hub shows guidance toast + explicit `A -> B >` wire picker!
    app.commit_center(rig.filter);
    press_steps(&mut app, &["i"]);
    assert!(app.status_toast().is_some());
    assert!(app
        .radial()
        .unwrap()
        .petals
        .iter()
        .all(|p| p.label.contains("->")));
    press_steps(&mut app, &["Esc"]);

    // 6. Signal-compatible `w` Hub Connect Picker: Master Out NEVER sources outgoing wires, and
    //    Audio sources NEVER offer CV-only or cyclic feedback targets!
    let master_picker = topology_menus::build_hub_wire_picker_radial(
        app.project(),
        rig.master,
        RadialAnchor::Cluster([0.0, 0.0]),
    );
    assert!(master_picker.petals.len() <= MAX_RADIAL_PETALS);
    assert!(
        !master_picker.petals.iter().any(|p| matches!(
            p.role,
            PetalRole::Action(RadialEffect::ConnectHubTarget { .. })
        )),
        "Master Out must never offer outgoing wire connections"
    );
    let bus_picker = topology_menus::build_hub_wire_picker_radial(
        app.project(),
        rig.group_bus,
        RadialAnchor::Cluster([0.0, 0.0]),
    );
    assert!(
        !bus_picker.petals.iter().any(|p| matches!(
            p.role,
            PetalRole::Action(RadialEffect::ConnectHubTarget { target, .. })
                if target == rig.vco || target == rig.filter || target == rig.vca
        )),
        "Group Bus must not offer cyclic audio feedback wires back upstream"
    );

    // 7. `--empty` Starter Rigs (`Synth Voice`, `Sampler Voice`, `Percussion Kit`)!
    for (key, expected_kind) in [("v", "VCO"), ("s", "Sampler"), ("p", "Split")] {
        let mut empty = fresh_app();
        press_steps(&mut empty, &["a", "l", "g", key]);
        empty.project().validate().unwrap();
        let has_expected = empty
            .project()
            .graph
            .nodes()
            .values()
            .any(|n| n.body.kind_label() == expected_kind);
        assert!(
            has_expected,
            "Starter rig '{key}' must create {expected_kind}"
        );
    }
}

#[test]
fn flash_case_insensitive_two_char_jam_split_chrome_toasts_and_7_stage_precedence() {
    let mut app = fresh_app();
    let master = app.project().graph.master_bus_id().unwrap();

    // Create 26 nodes so Starfield Flash spans BOTH 1-char lowercase (~18-20) and 2-char lowercase (`sa`, `sb`, ...).
    let mut created = Vec::new();
    for i in 0..26 {
        let nid = app
            .apply(Action::CreateNode {
                name: format!("Node {i:02}"),
                body: NodeBody::Vco(VcoModule::default()),
                group: None,
            })
            .unwrap()
            .created_node
            .unwrap();
        created.push(nid);
    }
    app.commit_center(master);
    press_steps(&mut app, &["f"]);
    let rad = app.radial().expect("Flash radial active");
    assert!(
        rad.petals.len() > FLASH_SINGLE_CHAR_CAP,
        "Starfield Flash must cover > 20 targets"
    );
    assert!(
        !rad.flash_pairs.is_empty(),
        "Flash targets beyond {FLASH_SINGLE_CHAR_CAP} must allocate 2-char lowercase prefixes (`sa`, `sb`, ...)"
    );
    let (&pair_idx, &(lead, second)) = rad.flash_pairs.iter().next().unwrap();
    let expected_ep = match rad.petals[pair_idx].role {
        PetalRole::Action(RadialEffect::CommitEndpoint(ep)) => ep,
        _ => panic!("expected CommitEndpoint"),
    };
    assert!(lead.is_ascii_lowercase() && second.is_ascii_lowercase());

    // Case-insensitive 2-char Flash jump using UPPERCASE input (`SA` matches `sa`)!
    let k1 = lead.to_ascii_uppercase().to_string();
    let k2 = second.to_ascii_uppercase().to_string();
    press_steps(&mut app, &[&k1, &k2]);
    assert!(app.radial().is_none());
    assert_eq!(app.starfield().focus_id, expected_ep);

    // Jam HUD (`;`): directly targets `NodeBody::Split` percussion kit AND includes inline `[key]` Chord & Scale hints!
    let split = app
        .apply(Action::CreateNode {
            name: "Percussion Kit".into(),
            body: NodeBody::Split(SplitSpec::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    let kick = app
        .apply(Action::CreateNode {
            name: "Kick".into(),
            body: NodeBody::Sampler(SamplerModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    app.apply(Action::ConnectWire {
        from: (split, OutPort::Out),
        to: (kick, InPort::Events),
        payload: WirePayload::Events(EventRoute {
            low_midi: 36,
            high_midi: 36,
            ..EventRoute::default()
        }),
    })
    .unwrap();
    app.commit_center(split);
    press_steps(&mut app, &[";"]);
    let mut tel = AudioTelemetry {
        sample_rate: 48_000,
        ..AudioTelemetry::default()
    };
    tel.health.buffer_frames = 256;
    let jam_view = app.workspace_view(&tel);
    let jh = jam_view.jam_hud.expect("Jam HUD open");
    assert_eq!(
        jh.target_node,
        Some(split),
        "Jam HUD must directly target NodeBody::Split drum kits"
    );
    assert!(
        jh.scale_label.contains("[1..8]") && jh.scale_label.contains("[/]"),
        "Jam HUD must include inline [key] Chord & Scale hints, got {:?}",
        jh.scale_label
    );
    press_steps(&mut app, &["Esc"]); // Close Jam HUD

    // Chrome bar extensions: `001.1.1`, `48k · 256`, `!XRUN`, `cam_zoom`.
    assert_eq!(jam_view.chrome.playhead_label, "001.1.1");
    assert_eq!(jam_view.chrome.audio_pill, "48k · 256");
    assert!(!jam_view.chrome.xrun_warning);
    tel.health.xrun_count = 3;
    let xrun_view = app.workspace_view(&tel);
    assert!(xrun_view.chrome.xrun_warning);
    assert!(xrun_view.chrome.audio_pill.contains("!XRUN"));

    // Auto-expiring status toasts: `set_status_toast`, `tick_status_toast`, and clear on navigation!
    app.set_status_toast("Transient notice", DEFAULT_TOAST_TTL_SECS);
    assert_eq!(app.status_toast(), Some("Transient notice"));
    assert!(!app.tick_status_toast(1.0));
    assert_eq!(app.status_toast(), Some("Transient notice"));
    assert!(app.tick_status_toast(3.0));
    assert_eq!(app.status_toast(), None);

    app.set_status_toast("Clears on nav", 10.0);
    assert_eq!(app.status_toast(), Some("Clears on nav"));
    press_steps(&mut app, &["l"]);
    assert_eq!(
        app.status_toast(),
        None,
        "Map navigation must clear transient status toast immediately"
    );

    // Strict 7-stage precedence: Confirm > Radial Value Entry > Radial > Sheet > Active Lens > Corner Moons > Global > Map.
    app.commit_center(created[0]);
    press_steps(&mut app, &["Enter"]); // Enter Lens
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    // Open Radial (`e`) over Lens -> `Esc` closes Radial ONLY, Lens stays open!
    press_steps(&mut app, &["e"]);
    assert!(app.radial().is_some());
    press_steps(&mut app, &["Esc"]);
    assert!(app.radial().is_none());
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    // Open Sheet (`:`) over Lens -> `Esc` closes Sheet ONLY, Lens stays open!
    press_steps(&mut app, &[":"]);
    assert!(app.sheet().is_some());
    press_steps(&mut app, &["Esc"]);
    assert!(app.sheet().is_none());
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    // Open Confirm over dirty app -> `Space` is blocked by Confirm, `n` cancels Confirm ONLY!
    let playing_before = app.transport().playing;
    let _ = app.request_destructive(cadence_app::ConfirmAction::Quit);
    assert!(app.confirm().is_some());
    let space_out = app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    assert!(!space_out.quit);
    assert_eq!(app.transport().playing, playing_before);
    press_steps(&mut app, &["n"]);
    assert!(app.confirm().is_none());
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
}

#[test]
fn lens_local_flash_compose_radial_subrings_pointer_ops_and_boot_framing() {
    use cadence_app::{
        ChromeSlot, ContextRadialTarget, LensBodyView, LensHandle, LensPointerOp,
        RadialActivateResult, SoundstageMacroLensView,
    };
    use cadence_core::graph::demo::canonical_open_graph_project;

    let project = canonical_open_graph_project();
    let poly_filter = project
        .graph
        .nodes()
        .values()
        .find(|n| n.name == "Poly Filter")
        .unwrap()
        .id;
    let synth_notes = project
        .graph
        .nodes()
        .values()
        .find(|n| matches!(n.body, NodeBody::Notes(_)))
        .unwrap()
        .id;
    let synth_bus = project
        .graph
        .nodes()
        .values()
        .find(|n| n.name == "Synth Bus")
        .unwrap()
        .id;
    let synth_duck = project
        .graph
        .nodes()
        .values()
        .find(|n| n.name == "Synth Duck")
        .unwrap()
        .id;
    let master = project.graph.master_bus_id().unwrap();
    let start_sec = project.start_section;

    let mut app = App::from_project(project, Arc::new(MemoryHostIo::default()));
    let tel = AudioTelemetry::default();

    // 1. Smart Boot Framing & Dynamic Mode Badges:
    assert_eq!(app.nav().active_section, start_sec);
    assert_eq!(app.starfield().center_id, poly_filter);
    assert_eq!(app.nav().center_id, poly_filter);
    assert_eq!(app.mode_name(), "MAP");
    assert_eq!(app.workspace_view(&tel).mode_badge, "MAP");

    press_steps(&mut app, &["l"]);
    assert_eq!(app.workspace_view(&tel).mode_badge, "MAP · CURSOR");
    press_steps(&mut app, &["Esc"]);
    assert_eq!(app.workspace_view(&tel).mode_badge, "MAP");

    // 2. `g b` dives directly to Master SoundstageMacro Lens (`LENS · MIX`) with `aux_send_arcs` & `bus_feeder_counts`.
    press_steps(&mut app, &["g", "b"]);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
    assert_eq!(
        app.starfield().active_lens().map(|f| f.node_id),
        Some(master)
    );
    let mix_vw = app.workspace_view(&tel);
    assert_eq!(mix_vw.mode_badge, "LENS · MIX");
    let Some(LensBodyView::SoundstageMacro(SoundstageMacroLensView::Bus {
        aux_send_arcs,
        bus_feeder_counts,
        ..
    })) = mix_vw.lens.as_ref().map(|l| &l.body)
    else {
        panic!("expected SoundstageMacro::Bus view");
    };
    assert!(
        !aux_send_arcs.is_empty(),
        "Master Out view must project glowing Aux Send arcs from Group to Return buses"
    );
    assert!(bus_feeder_counts.get(&synth_bus).copied().unwrap_or(0) >= 1);

    // 3. Lens-local `f`-Flash: never opens Map `StarfieldFlash` radial, stamps `flash_badges`,
    //    `1..4` focuses Corner Moons, and uppercase `Shift+tag` dives via `dive_lens_to`!
    press_steps(&mut app, &["f"]);
    assert!(app.lens().flash_open);
    assert!(
        app.radial().is_none(),
        "`f` inside a Lens must NEVER open Map StarfieldFlash radial"
    );
    let flash_vw = app.workspace_view(&tel);
    assert_eq!(flash_vw.mode_badge, "FLASH");
    let badges = &flash_vw.lens.as_ref().unwrap().flash_badges;
    assert!(!badges.is_empty());
    assert!(badges
        .iter()
        .any(|b| matches!(b.handle, LensHandle::CornerMoon(_)) && b.tag == "1"));
    let duck_badge = badges
        .iter()
        .find(|b| matches!(b.handle, LensHandle::BusInsert { .. }) && b.label == "Synth Duck")
        .expect("Synth Duck inline insert badge present in Master f-Flash")
        .tag
        .clone();

    // `1` inside Lens `f`-Flash focuses TR Corner Moon (`MOON · TR`), and `e` on Moon opens contextual Moon radial!
    press_steps(&mut app, &["1"]);
    assert!(!app.lens().flash_open);
    assert_eq!(app.starfield().focused_moon, Some(MoonCorner::TopRight));
    assert_eq!(app.workspace_view(&tel).mode_badge, "MOON · TR");
    press_steps(&mut app, &["e"]);
    assert!(app.radial().is_some());
    press_steps(&mut app, &["Esc", "Esc"]); // Close Moon radial, then clear Moon focus.
    assert_eq!(app.starfield().focused_moon, None);
    assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);

    // Re-open `f`-Flash and `Shift+tag` dive straight into `Synth Duck` inline insert FX Lens!
    press_steps(&mut app, &["f"]);
    let upper_tag = duck_badge.to_ascii_uppercase();
    press_steps(&mut app, &[&upper_tag]);
    assert_eq!(
        app.starfield().active_lens().map(|f| f.node_id),
        Some(synth_duck)
    );
    assert_eq!(app.starfield().lens_stack.len(), 2);
    press_steps(&mut app, &["Backspace"]);
    assert_eq!(
        app.starfield().active_lens().map(|f| f.node_id),
        Some(master)
    );

    // 4. Adaptive sub-ring radials, `RadialAnchor::Drawer`, `active_radial_target`, `"Root › SubRing"` breadcrumbs, and `z` Pin-in-Radial!
    press_steps(&mut app, &["e"]);
    let rad_vw = app.workspace_view(&tel);
    assert_eq!(rad_vw.radial.as_ref().unwrap().anchor, RadialAnchor::Drawer);
    assert_eq!(
        rad_vw.lens.as_ref().unwrap().active_radial_target,
        Some(LensHandle::BusStrip(0))
    );
    // Press `z` inside Sculpt Radial to pin active Gain parameter to Corner Moon!
    let pins_before = app.starfield().pinned_params.len();
    press_steps(&mut app, &["z"]);
    assert_eq!(app.starfield().pinned_params.len(), pins_before + 1);
    assert!(app.radial().is_some());
    // Enter `[s] Sends ▸` sub-ring and verify `"<Root> › Sends"` breadcrumb!
    press_steps(&mut app, &["s"]);
    let sub_title = app
        .workspace_view(&tel)
        .radial
        .as_ref()
        .unwrap()
        .title
        .clone();
    assert!(
        sub_title.contains(" › Sends"),
        "expected sub-ring breadcrumb title, got {sub_title:?}"
    );
    assert!(app.pointer_pop_or_close_radial()); // pops sub-ring
    assert!(app.radial().is_some());
    assert!(app.pointer_pop_or_close_radial()); // closes root ring
    assert!(app.radial().is_none());
    assert_eq!(app.lens().active_radial_target, None);

    // 5. `PhraseBloom` `COMPOSE` Continuation Radial (`a` -> `uiopymnbr`, `1..4`, `.`, `Esc` -> `u` Undo) + degree punch/stack!
    assert!(app.dive_lens_to(synth_notes));
    assert_eq!(app.workspace_view(&tel).mode_badge, "LENS · PHRASE");
    press_steps(&mut app, &["a"]);
    assert!(app.lens().compose_mode);
    let comp_vw = app.workspace_view(&tel);
    assert_eq!(comp_vw.mode_badge, "LENS · COMPOSE");
    let LensBodyView::PhraseBloom(pb) = &comp_vw.lens.as_ref().unwrap().body else {
        panic!("expected PhraseBloom view");
    };
    let compose_rad = pb
        .compose_radial
        .as_ref()
        .expect("compose radial projected");
    assert_eq!(compose_rad.petals.len(), 9);

    // Set dotted quarter (`4` + `.` = `1440t`) then eighth (`2`, `.` off = `480t`) and write `u` (`Step ↑`)!
    let undo_before_compose = app.undo_depth();
    press_steps(&mut app, &["4", "."]);
    assert_eq!(app.lens().compose_effective_dur_ticks(), 1440);
    press_steps(&mut app, &["2", "."]);
    assert_eq!(app.lens().compose_effective_dur_ticks(), 480);
    press_steps(&mut app, &["u"]);
    assert!(
        app.undo_depth() > undo_before_compose,
        "`u` inside COMPOSE mode must write Step ↑ rather than undoing"
    );
    // `Esc` exits COMPOSE mode back to Browse mode where `u` executes Undo!
    press_steps(&mut app, &["Esc"]);
    assert!(!app.lens().compose_mode);
    assert_eq!(app.workspace_view(&tel).mode_badge, "LENS · PHRASE");
    let depth_before_undo = app.undo_depth();
    press_steps(&mut app, &["u"]);
    assert_eq!(app.undo_depth(), depth_before_undo - 1);

    // Degree punch (`1`) and `Shift+3` (`#`) + `Shift+5` (`%`) + `Shift+7` (`&`) + `c` -> extended 9th chord + `P` flip!
    app.lens_mut().phrase_cursor_tick = 0;
    press_steps(&mut app, &["1", "#", "%", "&", "c"]);
    let span0_label = match &app.workspace_view(&tel).lens.unwrap().body {
        LensBodyView::PhraseBloom(pbv) => pbv.spans[0].chord_label.clone(),
        _ => None,
    };
    assert!(
        span0_label.is_some(),
        "4+ note stacked chord must resolve extended chord_label"
    );
    press_steps(&mut app, &["P"]);

    // Moon-inside-Lens `dive_lens_to` preserves full `lens_stack`!
    press_steps(&mut app, &["Alt+2", "Enter"]);
    assert!(
        app.starfield().lens_stack.len() >= 3,
        "diving from BL Auto-Follow Moon inside Lens must preserve lens_stack"
    );

    // 6. Pointer Controller API (`pointer_ops.rs`) + Undo coalescing!
    let _ = app.pointer_click_chrome(ChromeSlot::Mode); // pops 1 lens frame
    let _ = app.pointer_click_chrome(ChromeSlot::PlayStop);
    assert!(app.transport().playing);
    let _ = app.pointer_click_chrome(ChromeSlot::PlayStop);
    assert!(!app.transport().playing);

    // Open node context radial via pointer, scrub continuously in 1 coalesced Undo step!
    let _ = app.pointer_open_context_radial(ContextRadialTarget::Node {
        endpoint: ClusterEndpoint::Node(poly_filter),
        anchor: [400.0, 300.0],
    });
    assert!(matches!(
        app.pointer_activate_radial_petal(1),
        RadialActivateResult::SelectedParam
    ));
    let undo_before_scrub = app.undo_depth();
    app.begin_continuous_gesture();
    let _ = app.pointer_scrub_radial_petal(1, 0.05, false);
    let _ = app.pointer_scrub_radial_petal(1, 0.05, false);
    let _ = app.pointer_scrub_radial_petal(1, 0.05, true);
    app.end_continuous_gesture();
    assert_eq!(
        app.undo_depth(),
        undo_before_scrub + 1,
        "continuous radial pointer scrub must coalesce into one Undo entry"
    );
    assert!(app.pointer_pop_or_close_radial());

    // `pointer_lens_action` Bode 2D drag coalesces cutoff + resonance into clean Undo state!
    assert!(app.dive_lens_to(poly_filter));
    assert_eq!(app.workspace_view(&tel).mode_badge, "LENS · BODE");
    app.begin_continuous_gesture();
    let _ = app.pointer_lens_action(LensPointerOp::Dsp2dDrag {
        handle_index: 0,
        x_norm: 0.42,
        y_norm: 0.68,
    });
    let _ = app.pointer_lens_action(LensPointerOp::Dsp2dDrag {
        handle_index: 0,
        x_norm: 0.55,
        y_norm: 0.72,
    });
    app.end_continuous_gesture();
    assert!(
        (app.read_param_norm(ParamTarget::node(poly_filter, ParamId(1)))
            .unwrap()
            - 0.55)
            .abs()
            < 1e-4
    );
    assert!(
        (app.read_param_norm(ParamTarget::node(poly_filter, ParamId(2)))
            .unwrap()
            - 0.72)
            .abs()
            < 1e-4
    );

    // 1:1 4-Band EQ Handle Mapping (`0: HPF Hz X`, `1: Low Gain Y`, `2: (Mid Freq X, Mid Gain Y)`, `3: High Gain Y`).
    let eq_id = app
        .project()
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Eq(_)).then_some(id))
        .unwrap_or_else(|| {
            let mut p = app.project().clone();
            let id = p
                .graph
                .insert_node("Test EQ", NodeBody::Eq(EqPatch::default()))
                .expect("insert Test EQ");
            app = App::from_project(p, Arc::new(MemoryHostIo::new("/virtual/studio")));
            id
        });
    assert!(app.dive_lens_to(eq_id));
    let eq_view = app.workspace_view(&tel);
    let Some(LensBodyView::BodeEq(eq_dsp)) = eq_view.lens.as_ref().map(|l| &l.body) else {
        panic!("expected BodeEq Lens for EQ node");
    };
    assert_eq!(
        eq_dsp.plot.handles.len(),
        4,
        "EQ must expose 4 band handles"
    );

    // Reset all 6 EQ params to known distinct baselines so cross-band leaks are impossible to miss.
    let baseline = [0.10_f32, 0.50, 0.50, 0.45, 0.30, 0.50];
    for (idx, &norm) in baseline.iter().enumerate() {
        app.apply(Action::SetParam {
            target: ParamTarget::node(eq_id, ParamId(idx as u16)),
            value: cadence_app::ParamValueInput::Norm(norm),
        })
        .expect("seed EQ baseline");
    }

    // Handle 0 -> HPF Hz (`ParamId(0)` via X; Y jitter ignored, `Low` untouched!)
    let _ = app.pointer_lens_action(LensPointerOp::Dsp2dDrag {
        handle_index: 0,
        x_norm: 0.64,
        y_norm: 0.91,
    });
    assert!(
        (app.read_param_norm(ParamTarget::node(eq_id, ParamId(0)))
            .unwrap()
            - 0.64)
            .abs()
            < 1e-4
    );
    assert!(
        (app.read_param_norm(ParamTarget::node(eq_id, ParamId(1)))
            .unwrap()
            - 0.50)
            .abs()
            < 1e-4
    );

    // Handle 1 -> Low Gain dB (`ParamId(1)` via Y; X jitter ignored, `Mid` untouched!)
    let _ = app.pointer_lens_action(LensPointerOp::Dsp2dDrag {
        handle_index: 1,
        x_norm: 0.12,
        y_norm: 0.78,
    });
    assert!(
        (app.read_param_norm(ParamTarget::node(eq_id, ParamId(0)))
            .unwrap()
            - 0.64)
            .abs()
            < 1e-4
    );
    assert!(
        (app.read_param_norm(ParamTarget::node(eq_id, ParamId(1)))
            .unwrap()
            - 0.78)
            .abs()
            < 1e-4
    );
    assert!(
        (app.read_param_norm(ParamTarget::node(eq_id, ParamId(2)))
            .unwrap()
            - 0.50)
            .abs()
            < 1e-4
    );

    // Handle 2 -> Mid Freq Hz (`ParamId(3)` via X) + Mid Gain dB (`ParamId(2)` via Y); `Mid Q` untouched!
    let _ = app.pointer_lens_action(LensPointerOp::Dsp2dDrag {
        handle_index: 2,
        x_norm: 0.73,
        y_norm: 0.22,
    });
    assert!(
        (app.read_param_norm(ParamTarget::node(eq_id, ParamId(3)))
            .unwrap()
            - 0.73)
            .abs()
            < 1e-4
    );
    assert!(
        (app.read_param_norm(ParamTarget::node(eq_id, ParamId(2)))
            .unwrap()
            - 0.22)
            .abs()
            < 1e-4
    );
    assert!(
        (app.read_param_norm(ParamTarget::node(eq_id, ParamId(4)))
            .unwrap()
            - 0.30)
            .abs()
            < 1e-4
    );

    // Handle 3 -> High Gain dB (`ParamId(5)` via Y; X jitter ignored, `Mid Q` untouched!)
    let _ = app.pointer_lens_action(LensPointerOp::Dsp2dDrag {
        handle_index: 3,
        x_norm: 0.88,
        y_norm: 0.84,
    });
    assert!(
        (app.read_param_norm(ParamTarget::node(eq_id, ParamId(4)))
            .unwrap()
            - 0.30)
            .abs()
            < 1e-4
    );
    assert!(
        (app.read_param_norm(ParamTarget::node(eq_id, ParamId(5)))
            .unwrap()
            - 0.84)
            .abs()
            < 1e-4
    );
}

#[test]
fn live_playback_clock_sync_tracks_active_section_and_preserves_stopped_selection() {
    use cadence_core::graph::demo::canonical_open_graph_project;

    let project = canonical_open_graph_project();
    let intro = project.start_section;
    let verse = project
        .graph
        .nodes()
        .values()
        .find(|n| n.name == "Verse")
        .expect("Verse section present")
        .id;
    let turnaround = project
        .graph
        .nodes()
        .values()
        .find(|n| n.name == "Turnaround")
        .expect("Turnaround section present")
        .id;

    let mut app = App::from_project(project, Arc::new(MemoryHostIo::default()));
    let tel = AudioTelemetry::default();
    assert_eq!(app.nav().active_section, intro);

    // Stopped editing: `sync_transport_clock` while `!playing` never overwrites manual section selection.
    app.set_active_section(verse);
    app.sync_transport_clock(0, 0.0);
    assert_eq!(
        app.nav().active_section,
        verse,
        "Stopped clock sync at step 0 must preserve explicit active_section"
    );

    // Live playback: `Intro` spans `0..16`, `Verse` pass 1 spans `16..32`, `Turnaround` spans `32..48`,
    // and `Verse` pass 2 spans `48..64` (1 bar = 16 steps each).
    app.set_active_section(intro);
    app.set_playing_from_host(true);
    app.sync_transport_clock(4, 0.25);
    assert_eq!(app.nav().active_section, intro);
    assert_eq!(app.workspace_view(&tel).chrome.active_section_name, "Intro");

    app.sync_transport_clock(20, 0.0);
    assert_eq!(
        app.nav().active_section,
        verse,
        "Live playback clock sync at step 20 must advance active_section from Intro to Verse"
    );
    let verse_view = app.workspace_view(&tel);
    assert_eq!(verse_view.chrome.active_section_name, "Verse");
    assert!(verse_view
        .arrangement_ribbon
        .spans
        .iter()
        .any(|sp| sp.section_id == verse && sp.is_active));

    app.sync_transport_clock(36, 0.5);
    assert_eq!(app.nav().active_section, turnaround);
    assert_eq!(
        app.workspace_view(&tel).chrome.active_section_name,
        "Turnaround"
    );

    app.sync_transport_clock(52, 0.0);
    assert_eq!(app.nav().active_section, verse);

    // Stopping playback and manually selecting `Verse` stays preserved across stopped clock updates.
    app.set_playing_from_host(false);
    app.set_active_section(verse);
    app.sync_transport_clock(0, 0.0);
    assert_eq!(app.nav().active_section, verse);
}

#[test]
fn conductor_orbit_radial_formats_part_phase_in_signed_steps_and_toast_isolation() {
    use cadence_core::graph::demo::canonical_open_graph_project;

    let project = canonical_open_graph_project();
    let verse = project
        .graph
        .nodes()
        .values()
        .find(|n| n.name == "Verse")
        .expect("Verse section present")
        .id;

    let mut app = App::from_project(project, Arc::new(MemoryHostIo::default()));
    let tel = AudioTelemetry::default();
    assert!(app.dive_lens_to(verse));
    assert_eq!(app.workspace_view(&tel).mode_badge, "LENS · ORBIT");

    // Open Orbit Ring Radial (`e`) and inspect `[t] § Transpose` ("st") vs `[p] § Phase Shift` ("steps").
    press_steps(&mut app, &["e"]);
    let view0 = app.workspace_view(&tel);
    let rad0 = view0.radial.as_ref().expect("Orbit Ring Radial open");
    let transpose_petal = rad0
        .petals
        .iter()
        .find(|p| p.label == "§ Transpose")
        .expect("§ Transpose petal");
    assert_eq!(transpose_petal.value_label.as_deref(), Some("0 st"));

    let phase_petal = rad0
        .petals
        .iter()
        .find(|p| p.label == "§ Phase Shift")
        .expect("§ Phase Shift petal");
    let phase_val0 = phase_petal.value_label.as_deref().expect("phase value");
    assert_eq!(phase_val0, "0 steps");
    assert!(
        !phase_val0.ends_with(" st"),
        "§ Phase Shift must never format semitone unit 'st': {phase_val0}"
    );

    // Select `[p] § Phase Shift` and sculpt `+2 steps`, `-1 step`, and `=` exact-input hint!
    press_steps(&mut app, &["p", "k", "k"]);
    let phase_plus2 = app
        .workspace_view(&tel)
        .radial
        .unwrap()
        .petals
        .into_iter()
        .find(|p| p.label == "§ Phase Shift")
        .unwrap()
        .value_label
        .unwrap();
    assert_eq!(phase_plus2, "+2 steps");
    assert!(!phase_plus2.ends_with(" st"));

    press_steps(&mut app, &["j", "j", "j"]);
    let phase_minus1 = app
        .workspace_view(&tel)
        .radial
        .unwrap()
        .petals
        .into_iter()
        .find(|p| p.label == "§ Phase Shift")
        .unwrap()
        .value_label
        .unwrap();
    assert_eq!(phase_minus1, "-1 step");
    assert!(!phase_minus1.ends_with(" st"));

    press_steps(&mut app, &["="]);
    let hint = app
        .radial()
        .and_then(|r| r.exact_input_hint())
        .expect("exact input hint");
    assert!(hint.contains("steps"), "expected steps hint, got {hint}");
    assert!(!hint.ends_with(" st"), "hint must not use 'st': {hint}");
    press_steps(&mut app, &["Esc", "Esc"]);

    // Startup-style 6s recovery toast auto-expires cleanly and never leaks into `prepend_status`.
    app.set_status_toast(
        "Crash-recovery snapshot found · restart with --recover to restore",
        6.0,
    );
    assert_eq!(
        app.status_toast(),
        Some("Crash-recovery snapshot found · restart with --recover to restore")
    );
    app.prepend_status("Audio fallback active");
    assert_eq!(app.status(), Some("Audio fallback active"));
    assert!(!app.tick_status_toast(5.5));
    assert!(app.tick_status_toast(1.0));
    assert_eq!(app.status_toast(), None);
    assert_eq!(app.status(), Some("Audio fallback active"));
}

#[test]
fn mix_focus_and_inline_event_provenance_catch_workflow() {
    let (mut app, rig) = build_full_voice_rig_app();
    let tel = AudioTelemetry::default();

    // 1. In-Graph Mix Focus (`X`, `g x`, `ChromeSlot::MixFocus`, and `Esc` exit).
    assert!(!app.workspace_view(&tel).starfield.mix_focus);
    press_steps(&mut app, &["X"]);
    let mix_vw = app.workspace_view(&tel);
    assert!(mix_vw.starfield.mix_focus);
    assert!(mix_vw.chrome.mix_focus);
    assert_eq!(mix_vw.mode_badge, "MAP · MIX");
    press_steps(&mut app, &["Esc"]);
    assert!(!app.workspace_view(&tel).starfield.mix_focus);

    press_steps(&mut app, &["g", "x"]);
    assert!(app.workspace_view(&tel).starfield.mix_focus);
    let _ = app.pointer_click_chrome(cadence_app::ChromeSlot::MixFocus);
    assert!(!app.workspace_view(&tel).starfield.mix_focus);

    // 2. Inline Event Provenance (`Catch ⇧C`) on a multi-hop Transform node.
    let arp_id = rig.transform;
    app.commit_center(arp_id);
    press_steps(&mut app, &["C"]);
    let prov_vw = app.workspace_view(&tel);
    assert_eq!(prov_vw.mode_badge, "CATCH");
    let prov = prov_vw
        .provenance
        .expect("Catch ⇧C must project InlineProvenanceView");
    assert_eq!(prov.node_id, arp_id);
    assert!(
        prov.chain.len() >= 2,
        "chain must include upstream root -> transform"
    );
    assert!(prov.can_freeze);
    assert!(!prov.compare_root_a);

    // `a` / `b` A/B audition switches between Root A and Evaluated Output B!
    let a_out = press_steps(&mut app, &["a"]);
    assert!(a_out
        .commands
        .iter()
        .any(|c| matches!(c, cadence_app::HostCommand::Audition(_))));
    assert!(app.workspace_view(&tel).provenance.unwrap().compare_root_a);
    let b_out = press_steps(&mut app, &["b"]);
    assert!(b_out
        .commands
        .iter()
        .any(|c| matches!(c, cadence_app::HostCommand::Audition(_))));
    assert!(!app.workspace_view(&tel).provenance.unwrap().compare_root_a);

    // `s` Keep Shared dives straight to the upstream Root source Lens and closes Catch.
    let root_id = prov.root_id.expect("Transform has upstream root source");
    press_steps(&mut app, &["s"]);
    assert!(app.workspace_view(&tel).provenance.is_none());
    assert_eq!(
        app.starfield().active_lens().map(|f| f.node_id),
        Some(root_id)
    );
    press_steps(&mut app, &["Backspace"]);

    // Re-open Catch on Transform and press `k` (Keep Here) to freeze into Notes cleanly!
    app.commit_center(arp_id);
    press_steps(&mut app, &["C", "k"]);
    assert!(app.workspace_view(&tel).provenance.is_none());
    assert!(
        matches!(
            app.project().graph.node(arp_id).map(|n| &n.body),
            Some(NodeBody::Notes(_))
        ),
        "Keep Here (`k`) inside Catch must freeze Transform into an editable Notes node"
    );
}
