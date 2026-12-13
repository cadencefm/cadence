//! End-to-end integration tests for Cadence's modeless bimanual studio workflow:
//! 1. Hover-first single-key left-hand verbs (`W`, `S`, `E`, `0`, `R`, `A`, `D`, `F`, `X`,
//!    `Q`, `V`, `C`, `Shift+Space`) targeting `HoveredContext` without forcing a click first,
//!    with clean fallback to the active deck's focused selection.
//! 2. Left-hand `Phrase Bloom` Continuation Halo (`C` toggle, `W E R T` Step/Skip/5th/Oct ↑,
//!    `S D F G` Step/Skip/5th/Oct ↓, `A` Repeat, `X` Rest, `1..4` duration, `.` dotted,
//!    `Z` Chord/Triad voicing cycle, `C`/`Esc` close).
//! 3. `Detail::Section` & `Detail::Placement` `Conductor Orbit` polyrhythmic concentric
//!    phase-ring stage, angular `SetPlacementOffset` rotation with drag coalescing,
//!    concurrent placement hopping (`SelectOrbitPlacement`), and `[Orbit | Roll]` toggle.
//! 4. Always-live parameter controls (`SetParamNormalized`, `SetRackFader`, `SetRackPan`,
//!    `SetMacroValue`, `NudgeControlRow`, `ResetControlRow`, `'` From-Here variation scope,
//!    and Parameter Bind Pie -> Macro / Modulation Curve linking).

use super::common::{hermetic_app, snap_view};
use cadence_app::layout::DeckKind;
use cadence_app::pointer::{HoveredContext, HoveredEntity};
use cadence_app::view::{DeckView, PatternContentView, UiModeKind};
use cadence_app::StudioCommand;
use cadence_app::{App, ArrangeView, RackTab, RadialTarget};
use cadence_core::material::{Id, NodeBody, Project};
use cadence_core::mixer::{OutParam, RackRef};
use cadence_core::params::ParamRef;
use cadence_core::rack::{ModuleKind, ModuleParam};

fn temp_demo_app(name: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let app = hermetic_app(Project::demo(), dir.path().join(name));
    (dir, app)
}

fn filter_param_addr(app: &App, rack_id: Id, param: ModuleParam) -> ParamRef {
    let rack = app.document().project().voice_patch(rack_id).unwrap();
    let zone = rack.first_zone().id();
    let module = rack
        .first_zone()
        .modules()
        .iter()
        .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
        .expect("filter module")
        .id;
    ParamRef::Module {
        rack: rack_id,
        zone,
        module,
        param,
    }
}

#[test]
fn hover_first_left_hand_verbs_act_on_hovered_param_and_entity_with_focus_fallback() {
    let (_dir, mut app) = temp_demo_app("hover_first.json");
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.frame_view(&Default::default(), "").chrome.mode_kind,
        UiModeKind::Normal
    );

    // Split layout: Arrange focused on top while hovering Mixer rack 1 in the Mix preset.
    app.press_keys(["z", "d", "3"]).unwrap();
    app.press_keys(["1"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Arrange)
    );

    let r1_id = app.document().project().racks[1].id;
    let r1 = RackRef::Rack(r1_id);
    let r1_gain = ParamRef::Out {
        rack: r1,
        param: OutParam::Gain,
    };

    // 1. Hovering rack 1's fader while Arrange owns focus:
    //    `W` mutes rack 1, `S` solos rack 1, `E` opens exact ValueInput on rack 1 gain,
    //    `0` resets rack 1 gain to unity (0.0 dB = 1.0 linear), and `Q` opens `FocusedParam` Bind Pie!
    app.observe_pointer(cadence_app::pointer::PointerObservation::Contact(
        HoveredContext {
            cursor_pos: [640.0, 620.0],
            deck: Some(DeckKind::Mixer),
            tile: None,
            param: Some(r1_gain),
            entity: Some(HoveredEntity::MixerRack {
                rack: r1,
                slot: None,
            }),
            radial_target: Some(RadialTarget::MixerRack { rack: r1 }),
        },
    ));

    assert!(!app.document().flags().rack_muted(r1));
    app.press_keys(["w"]).unwrap();
    assert!(
        app.document().flags().rack_muted(r1),
        "`W` must mute the hovered Mixer rack even while Arrange owns focus"
    );
    app.press_keys(["s"]).unwrap();
    assert!(
        app.document().flags().rack_solo(r1),
        "`S` must solo the hovered Mixer rack"
    );

    app.author(cadence_app::ParamOp::SetParam {
        address: r1_gain,
        value: 0.42,
    })
    .unwrap();
    assert!((app.parameters().read_param_native(r1_gain).unwrap() - 0.42).abs() < 1e-5);

    app.press_keys(["e", "-", "6", "Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(
        app.parameters().read_param_native(r1_gain).unwrap() < 0.60,
        "`E` must edit the hovered parameter directly"
    );

    app.press_keys(["0"]).unwrap();
    assert!(
        (app.parameters().read_param_native(r1_gain).unwrap() - 1.0).abs() < 1e-5,
        "`0` must reset the hovered parameter to unity default"
    );

    app.press_keys(["q"]).unwrap();
    assert_eq!(
        app.editor().overlays().radial().map(|r| r.target),
        Some(RadialTarget::FocusedParam { address: r1_gain }),
        "`Q` over a parameter control must summon its Parameter Bind Pie"
    );
    app.press_keys(["Esc"]).unwrap();

    // 2. Hovering an Arrange placement and pressing `Shift+Space` cues playback from that placement's bar/step!
    let lane0 = app.document().project().lanes[0].id;
    let pl_on_later_step = app
        .document()
        .project()
        .lanes
        .iter()
        .flat_map(|l| l.placements.iter().map(move |p| (l.id, p)))
        .find(|(_, p)| p.start_step > 0)
        .map(|(lid, p)| (lid, p.id, p.start_step as u32));
    if let Some((lid, pid, start_step)) = pl_on_later_step {
        app.observe_pointer(cadence_app::pointer::PointerObservation::Contact(
            HoveredContext {
                cursor_pos: [480.0, 210.0],
                deck: Some(DeckKind::Arrange),
                tile: None,
                param: None,
                entity: Some(HoveredEntity::ArrangePlacement {
                    lane_id: lid,
                    placement_id: pid,
                    start_step,
                }),
                radial_target: Some(RadialTarget::ArrangePlacement {
                    lane_id: lid,
                    placement_id: pid,
                    start_step,
                }),
            },
        ));
        let out = app.press_keys(["Shift+Space"]).unwrap().pop().unwrap();
        assert!(
            !out.transport.is_empty(),
            "`Shift+Space` must cue transport from the hovered placement step"
        );
        app.live(cadence_app::LiveOp::Play { playing: false })
            .unwrap();
    }

    // 3. Clearing `HoveredContext` falls back cleanly to focused deck selection (`W` mutes lane 0 on Arrange,
    //    `V` opens `LENS · SCORE`).
    app.observe_pointer(cadence_app::pointer::PointerObservation::Leave);
    app.view(cadence_app::Cursor::Score(Some(lane0), 0))
        .unwrap();
    let muted_before = app.document().flags().lane_muted(lane0);
    app.press_keys(["w"]).unwrap();
    assert_ne!(app.document().flags().lane_muted(lane0), muted_before);
    app.press_keys(["w"]).unwrap();

    app.press_keys(["v", "e"]).unwrap();
    assert_eq!(
        app.editor().workspace().arrange().view,
        ArrangeView::Overview
    );
    app.press_keys(["v", "w"]).unwrap();
    assert_eq!(
        app.editor().workspace().arrange().view,
        ArrangeView::Placements
    );
}

#[test]
fn left_hand_phrase_bloom_halo_composes_intervals_durations_voicings_and_rests() {
    let (_dir, mut app) = temp_demo_app("phrase_bloom_left_hand.json");

    // Create a clean 16-step Notes pattern seeded with degree 1 at step 0.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("BloomTest".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![cadence_core::music::NoteEvent::degree(0, 1)],
        },
    })
    .unwrap();
    let bloom_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("BloomTest"))
        .unwrap()
        .id;
    app.view(cadence_app::ViewOp::SelectNode { node: bloom_id })
        .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 0 })
        .unwrap();

    // Toggle `Phrase Bloom` ON with `C`: mode badge reports `COMPOSE` and `PatternComposeView` projects 9 petals.
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "COMPOSE");
    assert_eq!(
        app.frame_view(&Default::default(), "").chrome.mode_kind,
        UiModeKind::Compose
    );
    {
        let fv = snap_view(&app);
        let pat = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Pattern(p) => Some(p),
                _ => None,
            })
            .expect("PatternDeckView");
        match &pat.content {
            PatternContentView::Notes { compose_halo, .. } => {
                let halo = compose_halo.as_ref().expect("Phrase Bloom halo active");
                assert_eq!(halo.petals.len(), 10);
            }
            other => panic!("expected Notes content, got {other:?}"),
        }
    }

    // `2` sets 1/8th-note (2-step) duration; `.` arms dotted; `.` toggles dotted back off.
    app.press_keys(["2", ".", "."]).unwrap();

    // `W` (Step ↑), `E` (Skip ↑), `R` (5th ↑), `T` (Oct ↑), `S` (Step ↓), `A` (Repeat), `X` (Rest).
    app.press_keys(["w", "e", "r", "t", "s", "a", "x"]).unwrap();
    let events = match &app.document().project().node(bloom_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.clone(),
        other => panic!("expected Notes body, got {other:?}"),
    };
    assert!(
        events.len() >= 7,
        "left-hand Phrase Bloom cluster must append melodic phrase steps, got {} events",
        events.len()
    );

    // `Z` cycles Chord/Triad voicing on the active note!
    let count_before_chord = match &app.document().project().node(bloom_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.len(),
        _ => 0,
    };
    app.press_keys(["z"]).unwrap();
    let count_after_chord = match &app.document().project().node(bloom_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.len(),
        _ => 0,
    };
    assert!(
        count_after_chord > count_before_chord,
        "`Z` inside Phrase Bloom must stack chord/triad voicing notes"
    );

    // `C` toggles Phrase Bloom OFF cleanly back to `STUDIO`.
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
}

#[test]
fn conductor_orbit_lens_phase_rotation_hero_highlight_and_material_rack_hop() {
    let (_dir, mut app) = temp_demo_app("conductor_orbit.json");

    // 1. Opening a Section via Arrange section header (`OpenArrangeSection`) opens the standalone
    //    `Orbit` Lens (`DeckKind::Orbit`, `DeckView::Orbit`) with concentric polyrhythmic rings.
    let instance_id = app.document().project().instances[0].id;
    app.pointer_score(cadence_app::pointer::ScoreOp::OpenArrangeSection { instance_id })
        .unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Orbit)
    );

    let (target_lane, target_placement, target_start_step) = {
        let fv = snap_view(&app);
        let orbit = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Orbit(o) => Some(o),
                _ => None,
            })
            .expect("standalone Orbit DeckView");
        assert!(
            !orbit.rings.is_empty(),
            "Section Orbit Lens must populate active placement phase rings"
        );
        let r0 = &orbit.rings[0];
        (r0.lane_id, r0.placement_id, r0.start_step)
    };

    // 2. Angular phase rotation (`SetPlacementOffset`) coalesces drag updates into ONE Undo step!
    let read_ring_offset = |app: &App, pid: Id| -> i32 {
        let fv = snap_view(app);
        let orbit = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Orbit(o) => Some(o),
                _ => None,
            })
            .unwrap();
        orbit
            .rings
            .iter()
            .find(|r| r.placement_id == pid)
            .unwrap()
            .offset_steps
    };
    let orig_offset = read_ring_offset(&app, target_placement);
    app.begin_drag();
    for step_offset in [1, 2, 3, -2, 4] {
        app.pointer_drag(cadence_app::pointer::DragOp::SetPlacementOffset {
            placement_id: target_placement,
            offset_steps: step_offset,
        })
        .unwrap();
    }
    app.end_drag();
    assert_eq!(read_ring_offset(&app, target_placement), 4);
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        read_ring_offset(&app, target_placement),
        orig_offset,
        "single Undo must revert all coalesced OrbitPhase drag updates"
    );

    // 3. `SelectOrbitPlacement { open: false }` highlights that placement as hero ring in Orbit,
    //    and `open: true` focuses its Material Rack while keeping Orbit live!
    app.pointer_score(cadence_app::pointer::ScoreOp::SelectOrbitPlacement {
        lane_id: target_lane,
        placement_id: target_placement,
        start_step: target_start_step,
        open: false,
    })
    .unwrap();
    {
        let fv_pl = snap_view(&app);
        let orbit_pl = fv_pl
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Orbit(o) => Some(o),
                _ => None,
            })
            .unwrap();
        assert!(
            orbit_pl
                .rings
                .iter()
                .any(|r| r.placement_id == target_placement && r.is_hero),
            "selecting an Orbit ring must highlight that placement as hero ring"
        );
    }
    app.pointer_score(cadence_app::pointer::ScoreOp::SelectOrbitPlacement {
        lane_id: target_lane,
        placement_id: target_placement,
        start_step: target_start_step,
        open: true,
    })
    .unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern)
    );

    // 4. `OpenBankSectionDetail` also opens standalone `Orbit` Lens cleanly.
    app.pointer_performance(cadence_app::pointer::PerformanceOp::OpenBankSectionDetail {
        index: 0,
    })
    .unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Orbit)
    );
}

#[test]
fn always_live_pointer_controls_coalesce_drags_and_bind_macros_and_links_cleanly() {
    let (_dir, mut app) = temp_demo_app("always_live_controls.json");
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    let cutoff_addr = filter_param_addr(&app, rack_id, ModuleParam::Cutoff);

    // 1. Modeless rotary knob drag (`SetParamNormalized`) coalesces into a single Undo step,
    //    and `ResetControlRow` / `0` resets back to parameter default.
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    let orig_cutoff = app.parameters().read_param_native(cutoff_addr).unwrap();
    let rev0 = app.document().revision();

    app.begin_drag();
    for i in 1..=6 {
        app.pointer_drag(cadence_app::pointer::DragOp::SetParamNormalized {
            address: cutoff_addr,
            norm: 0.20 + i as f32 * 0.08,
        })
        .unwrap();
    }
    app.end_drag();
    assert!(app.document().revision() > rev0);
    assert_ne!(
        app.parameters().read_param_native(cutoff_addr).unwrap(),
        orig_cutoff
    );

    // A single `Ctrl+Z` reverts all 6 drag steps back to `orig_cutoff`!
    app.press_keys(["Ctrl+z"]).unwrap();
    assert!((app.parameters().read_param_native(cutoff_addr).unwrap() - orig_cutoff).abs() < 1e-4);

    // 2. Parameter Bind Pie (`FocusedParam`) binds Cutoff to Macro 2 in 2 taps (`m -> 2`)
    //    and `G -> F -> D` opens the Links & Modulation sheet cleanly without mutating on cancel.
    app.open_menu(
        RadialTarget::FocusedParam {
            address: cutoff_addr,
        },
        cadence_app::RadialOrigin::Keyboard,
    )
    .unwrap();
    let bind_ring = app
        .editor()
        .overlays()
        .radial()
        .unwrap()
        .active_ring()
        .unwrap();
    let assign_macro_tag = bind_ring
        .petals
        .iter()
        .find(|p| p.label.contains("Assign Macro"))
        .and_then(|p| p.tag)
        .expect("Assign Macro sub-ring tag");
    app.press_keys([&assign_macro_tag.to_string(), "2"])
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(
        app.document()
            .project()
            .macro_control(1)
            .is_some_and(|m| m.bindings.iter().any(|b| b.target == cutoff_addr)),
        "Parameter Bind Pie must bind Cutoff to M2"
    );

    let rev_before_links = app.document().revision();
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(app.document().revision(), rev_before_links);
}

#[test]
fn conductor_orbit_isolates_sections_evaluates_pickups_exposes_chain_stage_pie_and_keeps_fit_zoom_split_safe(
) {
    let (_dir, mut app) = temp_demo_app("orbit_and_stage_pie.json");

    // 1. Out-of-section `selected_placement` isolation:
    //    Select placement 3 (`Bass` at steps 64..256 in section `Motion`, instance 2),
    //    then open standalone `Orbit` Lens for `Seed` (instance 1, steps 0..64).
    app.pointer_score(cadence_app::pointer::ScoreOp::SelectArrangePlacement {
        lane_id: 2,
        placement_id: 3,
        start_step: 64,
    })
    .unwrap();
    app.pointer_score(cadence_app::pointer::ScoreOp::OpenArrangeSection { instance_id: 1 })
        .unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Orbit)
    );
    {
        let fv = snap_view(&app);
        let orbit = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Orbit(o) => Some(o),
                _ => None,
            })
            .expect("Seed Orbit DeckView");
        assert!(
            orbit.rings.iter().all(|r| r.placement_id != 3 && !r.is_hero),
            "Seed section orbit must exclude out-of-section placement 3 and render section peers without hero hijack: {:?}",
            orbit.rings
        );
        assert!(
            orbit.rings.iter().any(|r| r.placement_id == 1),
            "Seed section orbit must include active placement 1"
        );
    }

    // 2. Negative pickup note inclusion & section phase-frame alignment:
    //    Slide placement 2 (`Lead` at start_step = 64 in section `Motion`) to `offset_steps = -2`
    //    so its pickup begins at step 62 (before section start 64), then inspect `Motion` (instance 2).
    app.pointer_drag(cadence_app::pointer::DragOp::SetPlacementOffset {
        placement_id: 2,
        offset_steps: -2,
    })
    .unwrap();
    app.pointer_score(cadence_app::pointer::ScoreOp::OpenArrangeSection { instance_id: 2 })
        .unwrap();
    {
        let fv = snap_view(&app);
        let orbit = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Orbit(o) => Some(o),
                _ => None,
            })
            .expect("Motion Orbit DeckView");
        let lead_ring = orbit
            .rings
            .iter()
            .find(|r| r.placement_id == 2)
            .expect("Lead ring in Motion orbit");
        assert_eq!(lead_ring.offset_steps, -2);
        assert!(
            !lead_ring.notes.is_empty(),
            "negative-offset placement ring must evaluate and display notes in section phase frame"
        );
        assert!(
            lead_ring
                .notes
                .iter()
                .all(|n| (0.0..1.0).contains(&n.angle_norm)),
            "all orbit note angles must normalize cleanly into [0.0, 1.0)"
        );
    }

    // 3. Opening placement 2 focuses Material Rack on its derived chain with stage chips,
    //    Score `Compare` overlay, and `ChainStage` radial still offering `Open Material` & `Bypass`.
    app.studio(StudioCommand::OpenPlacement(2)).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Pattern)
    );
    let (stage_node_id, pat_tile_id) = {
        let fv = snap_view(&app);
        let slot = fv
            .decks
            .iter()
            .find(|d| d.kind == DeckKind::Pattern)
            .expect("Material Rack tile");
        let DeckView::Pattern(ref pat) = slot.view else {
            unreachable!();
        };
        let mr = pat
            .material_rack
            .as_ref()
            .expect("MaterialRackView for placement 2");
        let stage = mr
            .stages
            .iter()
            .find(|s| s.can_bypass)
            .expect("transform stage chip on placement 2");
        (stage.id, slot.id)
    };
    app.pointer_material(cadence_app::pointer::MaterialOp::SelectMaterialStage {
        tile: pat_tile_id,
        node_id: stage_node_id,
        step: None,
    })
    .unwrap();
    app.pointer_score(cadence_app::pointer::ScoreOp::ToggleScoreCompare)
        .unwrap();
    {
        let fv_cmp = snap_view(&app);
        let arr = fv_cmp
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(a) => Some(a),
                _ => None,
            })
            .expect("Score deck");
        assert!(
            arr.compare_active,
            "Compare toggle must activate on transform stage"
        );
    }
    app.open_menu(
        RadialTarget::ChainStage {
            node_id: stage_node_id,
            site: cadence_app::ChainSite::Placement(2),
            curve_id: None,
        },
        cadence_app::RadialOrigin::Keyboard,
    )
    .unwrap();
    let stage_ring = app
        .editor()
        .overlays()
        .radial()
        .unwrap()
        .active_ring()
        .unwrap();
    assert!(
        stage_ring
            .petals
            .iter()
            .any(|p| p.label.contains("Open Material")),
        "ChainStage pie must offer Open Material: {:?}",
        stage_ring.petals
    );
    assert!(
        stage_ring
            .petals
            .iter()
            .any(|p| p.label.contains("Bypass") || p.label.contains("Enable")),
        "ChainStage pie must offer Stage Bypass/Enable"
    );
    app.press_keys(["Esc"]).unwrap();

    // 4. `F` (`Fit / Frame Zoom`) on non-zoomable or zoomed split panes NEVER maximizes/hides split panes!
    app.press_keys(["z", "d", "4"]).unwrap();
    let panes_before = snap_view(&app).decks.len();
    assert!(panes_before >= 2, "Mix preset must show split panes");
    app.press_keys(["4"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Mixer)
    );
    app.press_keys(["f"]).unwrap();
    assert_eq!(
        snap_view(&app).decks.len(),
        panes_before,
        "`F` on Mixer must reset scroll without maximizing the pane or hiding split siblings"
    );

    // 5. Action Palette indexes all project Material Nodes (`Open Material: <name>`) and Sections (`Open Section: ~<name>`),
    //    even while Bank has a restrictive `/search` filter active!
    app.press_keys([
        "/", "z", "z", "z", "n", "o", "m", "a", "t", "c", "h", "Enter",
    ])
    .unwrap();
    app.press_keys(["`"]).unwrap();
    let pal_fv = snap_view(&app);
    let Some(cadence_app::view::OverlayView::Palette(pal)) = pal_fv.overlay else {
        panic!("expected Palette overlay");
    };
    let all_node_titles: Vec<String> = app
        .document()
        .project()
        .nodes
        .iter()
        .map(|n| format!("Open Material: {}", n.display_name()))
        .collect();
    // Querying `"Open Material:"` finds every project Material node regardless of Bank `/search` filter.
    drop(pal);
    for ch in "Open Material:".chars() {
        app.press_keys([ch.to_string()]).unwrap();
    }
    let pal_pat = match snap_view(&app).overlay {
        Some(cadence_app::view::OverlayView::Palette(p)) => p,
        _ => panic!("expected Palette overlay"),
    };
    for expected in &all_node_titles {
        assert!(
            pal_pat.items.iter().any(|it| &it.label == expected),
            "Palette must index `{expected}` independent of Bank search filter, got {:?}",
            pal_pat.items.iter().map(|i| &i.label).collect::<Vec<_>>()
        );
    }
    app.press_keys(["Esc", "`"]).unwrap();
    for ch in "Open Section: ~Seed".chars() {
        app.press_keys([ch.to_string()]).unwrap();
    }
    let pal_sec = match snap_view(&app).overlay {
        Some(cadence_app::view::OverlayView::Palette(p)) => p,
        _ => panic!("expected Palette overlay"),
    };
    assert!(
        pal_sec
            .items
            .iter()
            .any(|it| it.label == "Open Section: ~Seed"),
        "Palette must index `Open Section: ~Seed`"
    );
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(DeckKind::Orbit)
    );
}
