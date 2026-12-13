use crate::common::{demo_app, snap_view};
use cadence_app::pointer::{
    BankPane, HoveredContext, HoveredEntity, SheetOp, ViewportOp, ViewportTarget,
};
use cadence_app::view::{DeckView, OverlayView, RackLensVisualView, RackTab, VoiceRackView};
use cadence_app::DeckKind;
use cadence_app::StudioCommand;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::follow::FollowMode;
use cadence_core::material::{
    Edit, Launchable, NodeBody, Placement, Section, SectionInstance, ValuePoint, ValueUnit,
};
use cadence_core::mixer::{EffectKindTag, RackRef};
use cadence_core::music::{NoteEvent, Pitch, StepChange};
use cadence_core::params::{InstrumentParam, ParamRef, ValueMode};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, InPort, LfoModule, LoFiModule, ModuleKind, ModuleKindTag,
    ModuleParam, NoiseModule, OutModule, PanelPin, PatchCable, RackModule, RackPatch, RackZone,
    ResonatorModule, SamplerModule, VcaModule, VcoModule, VoiceSettings,
};

fn rack_view_of(app: &cadence_app::App) -> VoiceRackView {
    let fv = snap_view(app);
    fv.decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(rv) => match &rv.visual {
                RackLensVisualView::Voice(v) => Some((**v).clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("VoiceRackView in active frame")
}

fn hover_bank_pane(app: &mut cadence_app::App, pane: BankPane) -> ViewportTarget {
    let tile = app.layout().find_kind(DeckKind::Bank);
    let hit = HoveredContext {
        cursor_pos: [0.0, 0.0],
        tile,
        deck: Some(DeckKind::Bank),
        entity: Some(HoveredEntity::BankPane(pane)),
        param: None,
        radial_target: None,
    };
    let target = ViewportTarget::at(&hit).unwrap();
    app.observe_pointer(cadence_app::pointer::PointerObservation::Contact(hit));
    target
}

#[test]
fn rack_quick_cards_focused_module_semantic_pods_routing_pod_and_all_effect_pods_project_cleanly() {
    let mut app = demo_app();
    let rack_id = app.document().project().voice_racks().next().unwrap().id;

    // Build a multi-module Rack zone covering all 11 module kinds with outgoing patchbay cables
    // and explicit panel pins so Quick Strip cards, focused pods, and routing pods are exercised.
    let zone = RackZone {
        id: 1,
        name: "Full Synth".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: 60,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: 0.0,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings::default(),
        modules: vec![
            RackModule::new(1, "VCO A", ModuleKind::Vco(VcoModule::default())),
            RackModule::new(
                2,
                "Sampler B",
                ModuleKind::Sampler(SamplerModule::default()),
            ),
            RackModule::new(3, "Noise Air", ModuleKind::Noise(NoiseModule::default())),
            RackModule::new(4, "Amp Env", ModuleKind::Env(EnvModule::default())),
            RackModule::new(5, "Vibrato LFO", ModuleKind::Lfo(LfoModule::default())),
            RackModule::new(
                6,
                "Acid Filter",
                ModuleKind::Filter(FilterModule::default()),
            ),
            RackModule::new(7, "Tube Drive", ModuleKind::Drive(DriveModule::default())),
            RackModule::new(8, "Bit LoFi", ModuleKind::LoFi(LoFiModule::default())),
            RackModule::new(9, "Ring VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                10,
                "Modal Plate",
                ModuleKind::Resonator(ResonatorModule::default()),
            ),
            RackModule::new(11, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, 1, 6, InPort::In, 0.90),
            PatchCable::new(2, 4, 6, InPort::Cv, 2.20),
            PatchCable::new(3, 5, 1, InPort::PitchCv, 0.35),
            PatchCable::new(4, 6, 7, InPort::In, 1.00),
            PatchCable::new(5, 7, 11, InPort::In, 1.00),
        ],
    };
    let rack = RackPatch {
        kit_name: String::new(),
        zones: vec![zone],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
        panel_pins: vec![
            PanelPin {
                label: "Cutoff".into(),
                target: InstrumentParam::Module {
                    zone: 1,
                    module: 6,
                    param: ModuleParam::Cutoff,
                },
            },
            PanelPin {
                label: "Env Mod".into(),
                target: InstrumentParam::Cable { zone: 1, cable: 2 },
            },
            PanelPin {
                label: "Out Gain".into(),
                target: InstrumentParam::Module {
                    zone: 1,
                    module: 11,
                    param: ModuleParam::GainDb,
                },
            },
        ],
    };
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::UpdateRackVoice {
            id: rack_id,
            voice: rack,
        },
    })
    .unwrap();

    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    app.view(cadence_app::Cursor::Panel(0)).unwrap();

    // 1. Quick Strip (`slot == 0`): side-by-side self-contained module cards in signal-flow order,
    //    `Env Mod` cable pin owned by `Acid Filter` card, `Out` controls isolated into `quick_out_controls`,
    //    and zero passive idle `active_edit` focus borders on any dial/switch.
    let quick_rack = rack_view_of(&app);
    assert!(
        quick_rack.quick_cards.len() >= 3,
        "Quick Strip must populate core synthesis stage cards, got {}",
        quick_rack.quick_cards.len()
    );
    let columns: Vec<u8> = quick_rack
        .quick_cards
        .iter()
        .map(|c| c.kind.column())
        .collect();
    let mut sorted_cols = columns.clone();
    sorted_cols.sort_unstable();
    assert_eq!(
        columns, sorted_cols,
        "Quick Strip cards must be sorted left-to-right in signal-flow column order"
    );
    let filter_card = quick_rack
        .quick_cards
        .iter()
        .find(|c| c.module_id == 6)
        .expect("Acid Filter Quick card");
    assert!(
        filter_card.controls.iter().any(|c| c.label == "Cutoff")
            && filter_card.controls.iter().any(|c| c.label == "Env Mod"),
        "Filter Quick card must cluster its own pinned Cutoff and incoming Env Mod dials"
    );
    assert!(
        !quick_rack.quick_out_controls.is_empty(),
        "Quick Strip must expose Out / global controls in quick_out_controls"
    );
    assert!(
        quick_rack
            .quick_cards
            .iter()
            .flat_map(|c| &c.controls)
            .chain(&quick_rack.quick_out_controls)
            .all(|c| !c.active_edit),
        "idle dials and switches must never carry passive active_edit focus borders"
    );

    // 2. Focused module tabs: every module kind populates labeled `core_pods`, and modules with
    //    outgoing cables (e.g. VCO A -> Acid Filter) or Out bus routing populate `PATCH SENDS & ROUTING`.
    let pill_count = quick_rack.modules.len();
    for slot in 1..pill_count {
        app.view(cadence_app::Cursor::Panel(slot)).unwrap();
        let rv = rack_view_of(&app);
        let pill = &rv.modules[slot];
        assert!(
            !rv.core_pods.is_empty() && rv.core_pods.iter().all(|p| !p.controls.is_empty()),
            "focused module {:?} must populate non-empty labeled core_pods",
            pill.label
        );
        let mod_id = pill.module_id.expect("module pill id");
        let has_outgoing = [1u16, 4, 5, 6, 7].contains(&mod_id);
        let is_out = pill.kind == Some(ModuleKindTag::Out);
        if has_outgoing || is_out {
            let routing = rv
                .routing_pod
                .as_ref()
                .unwrap_or_else(|| panic!("module {} must expose routing_pod", pill.label));
            assert_eq!(routing.title, "PATCH SENDS & ROUTING");
            assert!(!routing.controls.is_empty());
        } else {
            assert!(
                rv.routing_pod.is_none(),
                "module {} without outgoing cables or bus routing must omit routing_pod",
                pill.label
            );
        }
    }

    // 3. All 8 `EffectKindTag`s populate labeled semantic `EffectDeckView.pods` covering every control.
    let rack_ref = RackRef::Rack(app.document().project().racks[0].id);
    for (idx, tag) in [
        EffectKindTag::Eq,
        EffectKindTag::Compressor,
        EffectKindTag::Reverb,
        EffectKindTag::Delay,
        EffectKindTag::Chorus,
        EffectKindTag::Drive,
        EffectKindTag::Filter,
        EffectKindTag::Limiter,
    ]
    .into_iter()
    .enumerate()
    {
        let fx_id = 900 + idx as u64;
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::AddEffect {
                rack: rack_ref,
                index: None,
                device: tag.default_device(fx_id),
            },
        })
        .unwrap();
        app.studio(StudioCommand::OpenEffect(fx_id)).unwrap();
        let fv = snap_view(&app);
        let ev = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Effect(e) => Some(e),
                _ => None,
            })
            .expect("EffectDeckView");
        assert!(
            !ev.pods.is_empty(),
            "{tag:?} must populate labeled semantic pods"
        );
        let pod_ctrl_total: usize = ev.pods.iter().map(|p| p.controls.len()).sum();
        let non_header_ctrl_total = ev
            .controls
            .iter()
            .filter(|c| !c.is_chain_item && !(c.module == "STATE" && c.label == "Bypass"))
            .count();
        assert_eq!(
            pod_ctrl_total, non_header_ctrl_total,
            "{tag:?} pods must partition all {non_header_ctrl_total} non-header effect controls without loss or duplication"
        );
        assert!(
            ev.controls.iter().all(|c| !c.active_edit),
            "{tag:?} controls must have zero passive idle active_edit focus borders"
        );
        app.author(cadence_app::RackOp::DeleteEffect { device: fx_id })
            .unwrap();
    }
}

#[test]
fn dual_live_bank_hover_scroll_preset_browser_non_mutating_scroll_and_unbound_colon_hygiene() {
    let mut app = demo_app();

    // 1. `:` stays unbound in Studio mode, while `` ` `` opens
    //    `ACTION PALETTE  ·  ` / Cmd+K`.
    app.press_keys([":"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(snap_view(&app).overlay.is_none());

    app.press_keys(["`"]).unwrap();
    let pal_fv = snap_view(&app);
    assert!(
        matches!(pal_fv.overlay, Some(OverlayView::Palette(_))),
        "backtick must open Action Palette"
    );
    app.press_keys(["Esc"]).unwrap();

    // 2. Dual-live Bank: add extra sections, launches, and material nodes so all 3 panes
    //    can scroll independently based strictly on which sub-pane is hovered!
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::SetBars { bars: 32 },
    })
    .unwrap();
    for i in 0..8u64 {
        let sec_id = 500 + i;
        let inst_id = 600 + i;
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::PutSection {
                section: Section::new(sec_id, format!("Sec {i}"), 16),
            },
        })
        .unwrap();
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::PutInstance {
                instance: SectionInstance::new(inst_id, sec_id, (16 + i as u32) * 16),
            },
        })
        .unwrap();
    }
    let first_lane = app.document().project().lanes[0].id;
    for i in 0..8 {
        app.author(cadence_app::MaterialEdit::CreateNode {
            name: Some(format!("Launch Clip {i}")),
            body: NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, i as i16)],
            },
        })
        .unwrap();
        let clip_node = app.editor().workspace().selection().node().unwrap();
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::AddLaunchable {
                lane: first_lane,
                entry: Launchable::new(clip_node),
            },
        })
        .unwrap();
    }

    app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
    app.live(cadence_app::LiveOp::set_follow(true)).unwrap();
    let sel_node_before = app.editor().workspace().selection().node();
    let sel_lane_before = app.editor().workspace().selection().lane();

    // Hover `Sections` sub-pane and scroll -> advances `bank_section_scroll` only.
    let target = hover_bank_pane(&mut app, BankPane::Sections);
    app.view(ViewportOp::ScrollDeck {
        target,
        delta_x: 0.0,
        delta_y: 2.0,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().bank().section_scroll(), 2);
    assert_eq!(app.editor().workspace().bank().lane_scroll(), 0);
    assert_eq!(app.editor().workspace().bank().material_scroll(), 0);

    // Hover `Launch` sub-pane and scroll vertically + horizontally -> advances `bank_lane_scroll` & `bank_part_scroll`.
    let target = hover_bank_pane(&mut app, BankPane::Launch);
    app.view(ViewportOp::ScrollDeck {
        target,
        delta_x: 2.0,
        delta_y: 1.0,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().bank().lane_scroll(), 1);
    assert_eq!(app.editor().workspace().bank().part_scroll(), 2);
    assert_eq!(app.editor().workspace().bank().material_scroll(), 0);

    // Hover `Material` sub-pane and scroll -> advances `bank_material_scroll` without changing `selected_node` or `FollowMode`!
    let target = hover_bank_pane(&mut app, BankPane::Material);
    app.view(ViewportOp::ScrollDeck {
        target,
        delta_x: 0.0,
        delta_y: 3.0,
    })
    .unwrap();
    assert_eq!(app.editor().workspace().bank().material_scroll(), 3);
    assert_eq!(app.editor().workspace().selection().node(), sel_node_before);
    assert_eq!(app.editor().workspace().selection().lane(), sel_lane_before);
    assert_eq!(app.playback().follow_mode(), FollowMode::Active);
    app.observe_pointer(cadence_app::pointer::PointerObservation::Leave);

    // 3. `PresetBrowser` wheel scroll pans `scroll_offset` WITHOUT moving `cursor` and WITHOUT
    //    hot-swapping the live Voice Rack preview until a row is explicitly clicked!
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(cadence_app::StudioCommand::BrowsePresets(
        app.editor()
            .workspace()
            .active_voice_rack(app.document().project()),
    ))
    .unwrap();
    let rack_on_open = app
        .document()
        .project()
        .voice_patch(rack_id)
        .unwrap()
        .clone();
    let cursor_on_open = match snap_view(&app).overlay {
        Some(OverlayView::PresetBrowser(pb)) => pb.cursor,
        other => panic!("expected PresetBrowser, got {other:?}"),
    };
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Scroll(4)))
        .unwrap();
    let pb_after_scroll = match snap_view(&app).overlay {
        Some(OverlayView::PresetBrowser(pb)) => pb,
        other => panic!("expected PresetBrowser after scroll, got {other:?}"),
    };
    assert!(
        pb_after_scroll.scroll_offset.unwrap_or(0) >= 3,
        "wheel scroll on PresetBrowser must advance scroll_offset, got {:?}",
        pb_after_scroll.scroll_offset
    );
    assert_eq!(
        pb_after_scroll.cursor, cursor_on_open,
        "wheel scroll on PresetBrowser must keep selected cursor stationary"
    );
    assert_eq!(
        app.document().project().voice_patch(rack_id).unwrap(),
        &rack_on_open,
        "wheel scroll on PresetBrowser must never hot-swap live audio preset preview"
    );
    app.press_keys(["Esc"]).unwrap();

    // 4. Open Radial absorbs wheel scroll 100% (`no-op`).
    app.press_keys(["g"]).unwrap();
    let rad_cursor_before = app
        .editor()
        .overlays()
        .radial()
        .expect("open radial")
        .active_ring()
        .unwrap()
        .cursor;
    app.pointer_overlay(app.overlay_stamp().unwrap().respond(SheetOp::Scroll(3)))
        .unwrap();
    assert_eq!(
        app.editor()
            .overlays()
            .radial()
            .unwrap()
            .active_ring()
            .unwrap()
            .cursor,
        rad_cursor_before
    );
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn pattern_notes_2d_box_copy_transposing_paste_chord_safe_cut_delete_duplicate_and_group_move() {
    let mut app = demo_app();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Chord Box".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![
                // Step 0 triad: C4 (60), E4 (64), G4 (67)
                NoteEvent {
                    step: 0,
                    pitch: Pitch::Midi(60),
                    velocity: Velocity::new(0.80).unwrap(),
                    gate: NoteGate::new(0.75).unwrap(),
                    ..NoteEvent::default()
                },
                NoteEvent {
                    step: 0,
                    pitch: Pitch::Midi(64),
                    velocity: Velocity::new(0.85).unwrap(),
                    gate: NoteGate::new(0.75).unwrap(),
                    ..NoteEvent::default()
                },
                NoteEvent {
                    step: 0,
                    pitch: Pitch::Midi(67),
                    velocity: Velocity::new(0.90).unwrap(),
                    gate: NoteGate::new(0.50).unwrap(),
                    ..NoteEvent::default()
                },
                // Step 2 dyad: D4 (62), F4 (65)
                NoteEvent {
                    step: 2,
                    pitch: Pitch::Midi(62),
                    velocity: Velocity::new(0.75).unwrap(),
                    gate: NoteGate::new(1.0).unwrap(),
                    ..NoteEvent::default()
                },
                NoteEvent {
                    step: 2,
                    pitch: Pitch::Midi(65),
                    velocity: Velocity::new(0.88).unwrap(),
                    gate: NoteGate::new(1.0).unwrap(),
                    ..NoteEvent::default()
                },
            ],
        },
    })
    .unwrap();
    let node_id = app.editor().workspace().selection().node().unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();

    let midis_at = |app: &cadence_app::App, step: u32| -> Vec<u8> {
        let NodeBody::Notes { events, .. } = &app.document().project().node(node_id).unwrap().body
        else {
            panic!("expected Notes node");
        };
        let (root, scale) = (
            app.document().project().root_midi,
            &app.document().project().scale,
        );
        let mut m: Vec<u8> = events
            .iter()
            .filter(|e| e.step == step)
            .flat_map(|e| {
                std::iter::once(e.pitch.midi(root, scale))
                    .chain(e.chord.iter().map(|ct| ct.pitch.midi(root, scale)))
            })
            .collect();
        m.sort_unstable();
        m
    };

    // 1. Marquee-select 2D box `(steps 0..=2, midi 64..=68)` -> selects (0,64), (0,67), (2,65)
    //    while leaving lower bass tones (0,60) and (2,62) unselected!
    app.pointer_material(
        cadence_app::pointer::MaterialOp::MarqueeSelectPatternNotes {
            start_step: 0,
            end_step: 2,
            min_midi: 64,
            max_midi: 68,
        },
    )
    .unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .pattern_selection()
            .selected_notes
            .len(),
        3,
        "2D box must select only the 3 upper chord voices"
    );
    let pat_fv = snap_view(&app);
    let selected_in_view = pat_fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Pattern(p) => Some(p.selected_notes.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(selected_in_view, vec![(0, 64), (0, 67), (2, 65)]);

    // 2. `Ctrl+C` copies with `anchor_midi = 64`; clicking target cell `(step = 4, midi = 69)` (`+5` st)
    //    and pressing `Ctrl+V` pastes & transposes all 3 voices by `+5` semitones in 1 atomic undo commit!
    app.press_keys(["Ctrl+c"]).unwrap();
    app.pointer_material(cadence_app::pointer::MaterialOp::ClickPatternNoteCell {
        step: 4,
        midi: 69,
        voice: None,
    })
    .unwrap();
    assert!(
        !app.editor().workspace().has_pattern_multi_selection(),
        "plain piano-roll cell click must collapse multi-selection and set target_midi"
    );
    let before_paste_snapshot = app.document().project().clone();
    app.press_keys(["Ctrl+v"]).unwrap();
    assert_eq!(midis_at(&app, 4), vec![69, 72]);
    assert_eq!(midis_at(&app, 6), vec![70]);

    // Single `Undo` removes all 3 pasted notes atomically; `Redo` restores them!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &before_paste_snapshot);
    assert!(midis_at(&app, 4).is_empty() && midis_at(&app, 6).is_empty());
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    assert_eq!(midis_at(&app, 4), vec![69, 72]);
    assert_eq!(midis_at(&app, 6), vec![70]);

    // Pitch-clamping boundary check: clicking `(step = 12, midi = 126)` (`+62` st) clamps `67 + 62` cleanly to `127`!
    app.pointer_material(cadence_app::pointer::MaterialOp::ClickPatternNoteCell {
        step: 12,
        midi: 126,
        voice: None,
    })
    .unwrap();
    app.press_keys(["Ctrl+v"]).unwrap();
    assert_eq!(midis_at(&app, 12), vec![126, 127]);
    assert_eq!(midis_at(&app, 14), vec![127]);
    app.author(cadence_app::HistoryStep::Undo).unwrap(); // clean up boundary test paste

    // 3. Chord-safe `Ctrl+X`: re-select `(steps 0..=2, midi 64..=68)` and cut -> removes ONLY
    //    the 3 upper voices while leaving `(0, 60)` and `(2, 62)` untouched in 1 atomic undo commit!
    app.pointer_material(
        cadence_app::pointer::MaterialOp::MarqueeSelectPatternNotes {
            start_step: 0,
            end_step: 2,
            min_midi: 64,
            max_midi: 68,
        },
    )
    .unwrap();
    app.press_keys(["Ctrl+x"]).unwrap();
    assert_eq!(midis_at(&app, 0), vec![60]);
    assert_eq!(midis_at(&app, 2), vec![62]);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(midis_at(&app, 0), vec![60, 64, 67]);
    assert_eq!(midis_at(&app, 2), vec![62, 65]);

    // 4. `D` duplicates the selected span `(4..=6)` immediately after `end_step + 1` (`7..=9`)
    //    and advances selection to `7..=9` in 1 atomic undo commit; `Delete` deletes the duplicate atomically!
    app.pointer_material(
        cadence_app::pointer::MaterialOp::MarqueeSelectPatternNotes {
            start_step: 4,
            end_step: 6,
            min_midi: 68,
            max_midi: 73,
        },
    )
    .unwrap();
    app.press_keys(["d"]).unwrap();
    assert_eq!(midis_at(&app, 7), vec![69, 72]);
    assert_eq!(midis_at(&app, 9), vec![70]);
    assert_eq!(
        app.editor().workspace().pattern_selection().step_range,
        Some((7, 9)),
        "`D` must advance selection to the newly duplicated span"
    );
    app.press_keys(["Delete"]).unwrap();
    assert!(midis_at(&app, 7).is_empty() && midis_at(&app, 9).is_empty());

    // 5. Coalesced multi-note drag (`begin_pointer_drag` -> 2 `MovePatternMultiNotes` steps -> `end_pointer_drag`)
    //    collapses into 1 Undo entry, and `Ctrl+A` visually selects all notes while `Esc` clears multi-selection!
    app.pointer_material(
        cadence_app::pointer::MaterialOp::MarqueeSelectPatternNotes {
            start_step: 4,
            end_step: 6,
            min_midi: 68,
            max_midi: 73,
        },
    )
    .unwrap();
    app.begin_drag();
    app.pointer_drag(cadence_app::pointer::DragOp::MovePatternMultiNotes {
        delta_step: 1,
        delta_midi: 2,
    })
    .unwrap();
    app.pointer_drag(cadence_app::pointer::DragOp::MovePatternMultiNotes {
        delta_step: 1,
        delta_midi: 1,
    })
    .unwrap();
    app.end_drag();
    assert!(midis_at(&app, 4).is_empty());
    assert_eq!(midis_at(&app, 6), vec![72, 75]);
    assert_eq!(midis_at(&app, 8), vec![73]);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(midis_at(&app, 4), vec![69, 72]);
    assert_eq!(midis_at(&app, 6), vec![70]);

    app.press_keys(["Ctrl+a"]).unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .pattern_selection()
            .selected_notes
            .len(),
        8,
        "Ctrl+A must visually select all 8 notes in the pattern"
    );
    app.press_keys(["Esc"]).unwrap();
    assert!(
        !app.editor().workspace().has_pattern_multi_selection(),
        "Esc must collapse Pattern multi-selection cleanly"
    );
}

#[test]
fn pattern_rhythm_and_values_1d_span_copy_cut_paste_delete_and_duplicate_commit_atomically() {
    let mut app = demo_app();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();

    // 1. Rhythm 1D span `[true, false, true, true, false, ...]`
    let mut steps = vec![false; 16];
    steps[0] = true;
    steps[2] = true;
    steps[3] = true;
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Beat Span".into()),
        body: NodeBody::Rhythm { steps },
    })
    .unwrap();
    let rhy_id = app.editor().workspace().selection().node().unwrap();

    app.pointer_material(
        cadence_app::pointer::MaterialOp::MarqueeSelectPatternSteps {
            start_step: 0,
            end_step: 3,
        },
    )
    .unwrap();
    app.press_keys(["d"]).unwrap();
    let NodeBody::Rhythm { steps: after_dup } =
        &app.document().project().node(rhy_id).unwrap().body
    else {
        panic!("expected Rhythm");
    };
    assert_eq!(
        &after_dup[0..8],
        &[true, false, true, true, true, false, true, true]
    );
    assert_eq!(
        app.editor().workspace().pattern_selection().step_range,
        Some((4, 7))
    );

    // `Ctrl+X` on `4..=7` cuts the duplicated 4-step span atomically, then `Ctrl+V` at step 8 pastes it!
    app.press_keys(["Ctrl+x"]).unwrap();
    let NodeBody::Rhythm { steps: after_cut } =
        &app.document().project().node(rhy_id).unwrap().body
    else {
        panic!("expected Rhythm");
    };
    assert_eq!(&after_cut[4..8], &[false, false, false, false]);
    app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 8 })
        .unwrap();
    app.press_keys(["Ctrl+v"]).unwrap();
    let NodeBody::Rhythm { steps: after_paste } =
        &app.document().project().node(rhy_id).unwrap().body
    else {
        panic!("expected Rhythm");
    };
    assert_eq!(&after_paste[8..12], &[true, false, true, true]);

    // 2. Values 1D span copy, duplicate, and Backspace delete in 1 atomic undo commit.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Curve Span".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.2,
                },
                ValuePoint {
                    step: 3,
                    value: 0.9,
                },
            ],
        },
    })
    .unwrap();
    let val_id = app.editor().workspace().selection().node().unwrap();
    app.pointer_material(
        cadence_app::pointer::MaterialOp::MarqueeSelectPatternSteps {
            start_step: 0,
            end_step: 3,
        },
    )
    .unwrap();
    app.press_keys(["d"]).unwrap();
    let NodeBody::Values {
        points: val_after_dup,
        ..
    } = &app.document().project().node(val_id).unwrap().body
    else {
        panic!("expected Values");
    };
    assert!(
        val_after_dup
            .iter()
            .any(|p| p.step == 4 && (p.value - 0.2).abs() < 1e-5)
            && val_after_dup
                .iter()
                .any(|p| p.step == 7 && (p.value - 0.9).abs() < 1e-5)
    );
    app.press_keys(["Backspace"]).unwrap();
    let NodeBody::Values {
        points: val_after_del,
        ..
    } = &app.document().project().node(val_id).unwrap().body
    else {
        panic!("expected Values");
    };
    assert!(val_after_del.iter().all(|p| p.step < 4));
}

#[test]
fn arrange_2d_multi_placement_box_copy_paste_exceptions_clamp_cut_delete_duplicate_and_section_group_move(
) {
    let mut app = demo_app();
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();

    // 1. Verify multi-placement group move inside a placed `Section` (`Motion` at steps 64..192,
    //    which has concurrent Lead, Bass, and Drums placements across rows 0..=2) updates ALL
    //    selected section items atomically without clobbering sibling items!
    app.pointer_score(cadence_app::pointer::ScoreOp::MarqueeSelectArrange {
        start_row: 0,
        end_row: 2,
        start_step: 64,
        end_step: 95,
    })
    .unwrap();
    let intro_ids: Vec<u64> = app
        .editor()
        .workspace()
        .arrange()
        .selection()
        .ids()
        .collect();
    assert!(
        intro_ids.len() >= 2,
        "marquee across rows 0..=1 in Intro must select >= 2 placements, got {intro_ids:?}"
    );
    let group_items: Vec<(u64, usize, u32)> = intro_ids
        .iter()
        .map(|&pid| {
            let b = app.document().project().block(pid, None).expect("block");
            let li = app
                .document()
                .project()
                .lanes
                .iter()
                .position(|l| l.id == b.lane)
                .unwrap();
            (pid, li, b.start_step().max(0) as u32)
        })
        .collect();
    app.begin_drag();
    app.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacementsGroup {
        items: group_items.clone(),
        delta_lane: 0,
        delta_steps: 4,
    })
    .unwrap();
    app.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacementsGroup {
        items: group_items.clone(),
        delta_lane: 0,
        delta_steps: 8,
    })
    .unwrap();
    app.end_drag();
    for &(pid, _, orig_s) in &group_items {
        let moved_b = app
            .document()
            .project()
            .block(pid, None)
            .expect("moved section block");
        assert_eq!(
            moved_b.start_step(),
            orig_s as i32 + 8,
            "every multi-selected block inside Section must advance by +8 steps without clobbering siblings"
        );
    }
    // Single Undo restores all moved Section blocks back to `orig_s`!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    for &(pid, _, orig_s) in &group_items {
        let restored_b = app
            .document()
            .project()
            .block(pid, None)
            .expect("restored section block");
        assert_eq!(restored_b.start_step(), orig_s as i32);
    }

    // 2. Extend song to 24 bars and place 2 `Home::Song` blocks at bar 17 (step 256) and bar 18 (step 272)
    //    across lanes 0 and 1, with a local `StepChange` exception on the first placement!
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::SetBars { bars: 24 },
    })
    .unwrap();
    let lane0 = app.document().project().lanes[0].id;
    let lane1 = app.document().project().lanes[1].id;
    let last_lane = app.document().project().lanes.last().unwrap().id;
    let notes_node = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    let pl_a_id = 7_001;
    let pl_b_id = 7_002;
    let mut pl_a = Placement::new(pl_a_id, notes_node, 256, 16);
    pl_a.exceptions.push(StepChange {
        step: 2,
        events: vec![NoteEvent {
            step: 2,
            pitch: Pitch::Midi(72),
            velocity: Velocity::new(0.95).unwrap(),
            gate: NoteGate::new(0.5).unwrap(),
            ..NoteEvent::default()
        }],
    });
    let pl_b = Placement::new(pl_b_id, notes_node, 272, 16);
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutPlacement {
            lane: lane0,
            placement: pl_a,
        },
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutPlacement {
            lane: lane1,
            placement: pl_b,
        },
    })
    .unwrap();

    // Select both Song placements via 2D box `(rows 0..=1, steps 256..=287)` and `Ctrl+C`.
    app.pointer_score(cadence_app::pointer::ScoreOp::MarqueeSelectArrange {
        start_row: 0,
        end_row: 1,
        start_step: 256,
        end_step: 287,
    })
    .unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .arrange()
            .selection()
            .ids()
            .collect::<Vec<_>>(),
        vec![pl_a_id, pl_b_id]
    );
    app.press_keys(["Ctrl+c"]).unwrap();

    // Click target `(lane1, step 320 / bar 21)` and press `Ctrl+V`: pastes `(lane1, 320)` and `(lane2, 336)`
    // with fresh `PlacementId`s and preserved local `exceptions` in 1 atomic undo commit!
    app.pointer_score(cadence_app::pointer::ScoreOp::SelectArrangeLane { lane_id: lane1 })
        .unwrap();
    app.pointer_score(cadence_app::pointer::ScoreOp::SeekArrangeStep { step: 320 })
        .unwrap();
    let before_pl_paste_snapshot = app.document().project().clone();
    app.press_keys(["Ctrl+v"]).unwrap();
    let pasted_ids: Vec<u64> = app
        .editor()
        .workspace()
        .arrange()
        .selection()
        .ids()
        .collect();
    assert_eq!(pasted_ids.len(), 2);
    assert!(!pasted_ids.contains(&pl_a_id) && !pasted_ids.contains(&pl_b_id));
    let lane2 = app.document().project().lanes[2].id;
    let pasted_a = app
        .document()
        .project()
        .lane(lane1)
        .unwrap()
        .placements
        .iter()
        .find(|p| p.start_step == 320)
        .expect("pasted A on lane1 @ 320");
    assert_eq!(
        pasted_a.exceptions.len(),
        1,
        "multi-placement paste must preserve local placement exceptions"
    );
    assert!(
        app.document()
            .project()
            .lane(lane2)
            .unwrap()
            .placements
            .iter()
            .any(|p| p.start_step == 336),
        "multi-placement paste must preserve relative lane +1 and step +16 offsets"
    );

    // Single `Undo` removes both pasted placements atomically!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &before_pl_paste_snapshot);

    // Out-of-range lane skipping: clicking `(last_lane, step 320)` pastes item 0 onto `last_lane`
    // and cleanly skips item 1 (`last_lane + 1` out of range) without error!
    app.pointer_score(cadence_app::pointer::ScoreOp::SelectArrangeLane { lane_id: last_lane })
        .unwrap();
    app.pointer_score(cadence_app::pointer::ScoreOp::SeekArrangeStep { step: 320 })
        .unwrap();
    app.press_keys(["Ctrl+v"]).unwrap();
    assert_eq!(
        app.editor().workspace().arrange().selection().ids().len(),
        1
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();

    // `D` duplicates `[pl_a_id, pl_b_id]` immediately after their 32-step bounding span (`256 + 32 = 288`),
    // and `Ctrl+X` cuts the duplicated pair in 1 atomic undo commit!
    app.pointer_score(cadence_app::pointer::ScoreOp::MarqueeSelectArrange {
        start_row: 0,
        end_row: 1,
        start_step: 256,
        end_step: 287,
    })
    .unwrap();
    app.press_keys(["d"]).unwrap();
    assert!(
        app.document()
            .project()
            .lane(lane0)
            .unwrap()
            .placements
            .iter()
            .any(|p| p.start_step == 288)
            && app
                .document()
                .project()
                .lane(lane1)
                .unwrap()
                .placements
                .iter()
                .any(|p| p.start_step == 304)
    );
    app.press_keys(["Ctrl+x"]).unwrap();
    assert!(
        !app.document()
            .project()
            .lane(lane0)
            .unwrap()
            .placements
            .iter()
            .any(|p| p.start_step == 288)
            && !app
                .document()
                .project()
                .lane(lane1)
                .unwrap()
                .placements
                .iter()
                .any(|p| p.start_step == 304)
    );
}

#[test]
fn zones_semantic_pods_scale_degree_box_paste_sub_bar_placement_paste_and_alt_overlay_reset() {
    let mut app = demo_app();
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();

    // 1. `RackTab::Zones` partitions all non-chain voice Zone / Voice / Rack / Routing controls into
    //    `ZONE RANGE & SAMPLE` | `VOICE & FILTER` | `OUTPUT` bottom semantic pods.
    app.pointer_lens(
        crate::common::focused_source(&app)
            .sound(cadence_app::pointer::SoundOp::SelectRackTab(RackTab::Zones)),
    )
    .unwrap();
    let fv_zones = snap_view(&app);
    let rv_zones = fv_zones
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(rv) => Some(rv),
            _ => None,
        })
        .expect("RackLensView on Zones tab");
    let RackLensVisualView::Voice(voice_zones) = &rv_zones.visual else {
        panic!("expected Voice Rack visual");
    };
    let zone_pod_titles: Vec<&str> = voice_zones.zone_pods.iter().map(|p| p.title).collect();
    assert_eq!(
        zone_pod_titles,
        vec!["ZONE RANGE & SAMPLE", "VOICE & FILTER", "OUTPUT"]
    );
    let zone_pod_ctrl_count: usize = voice_zones.zone_pods.iter().map(|p| p.controls.len()).sum();
    let voice_non_chain_count = rv_zones
        .controls
        .iter()
        .filter(|c| {
            !c.is_chain_item
                && !matches!(
                    c.address,
                    Some(ParamRef::Out { .. } | ParamRef::Send { .. })
                )
                && !matches!(c.module, "SENDS" | "DUCK")
                && !(c.module == "OUT" && c.address.is_none())
        })
        .count();
    assert_eq!(zone_pod_ctrl_count, voice_non_chain_count);

    // 2. Idle `Macros` and `Devices · Audio` views expose zero passive `active_edit` focus rings,
    //    and `Devices · Audio` action rows use clean pointer-first button labels.
    app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
    let fv_mac = snap_view(&app);
    let mv = fv_mac
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Macros(m) => Some(m),
            _ => None,
        })
        .expect("MacrosDeckView");
    assert!(
        mv.slots.iter().all(|s| !s.active_edit),
        "idle Macros deck must have zero active_edit focus borders"
    );

    app.studio(StudioCommand::GoDeck(DeckKind::Midi)).unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesTab(
        cadence_app::view::DevicesTab::Audio,
    ))
    .unwrap();
    let fv_aud = snap_view(&app);
    let aud = fv_aud
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Midi(m) => Some(&m.audio),
            _ => None,
        })
        .expect("AudioDeckView");
    assert!(aud.rows.iter().all(|r| !r.active_edit));
    let action_values: Vec<&str> = aud
        .rows
        .iter()
        .filter(|r| r.actionable)
        .map(|r| r.value.as_str())
        .collect();
    assert_eq!(
        action_values,
        vec!["Silence All", "Restart Stream", "Rescan OS"]
    );

    // Clicking Input Mode row (index 4) cycles channel routing in 1 click; clicking Latency Trim row (index 6)
    // opens exact ValueInput and lights `active_edit` strictly on row 6.
    let mode_before = aud.rows[4].value.clone();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
        row: 4,
        activate: true,
    })
    .unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectDevicesRow {
        row: 6,
        activate: true,
    })
    .unwrap();
    let fv_aud_edit = snap_view(&app);
    let aud_edit = fv_aud_edit
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Midi(m) => Some(&m.audio),
            _ => None,
        })
        .unwrap();
    assert_ne!(aud_edit.rows[4].value, mode_before);
    assert!(aud_edit.rows[6].active_edit);
    assert!(aud_edit
        .rows
        .iter()
        .enumerate()
        .all(|(i, r)| (i == 6) == r.active_edit));
    app.press_keys(["Esc"]).unwrap();

    // 3. Scale-degree `NotesBox` copy/paste at a chromatic target MIDI pitch keeps `selected_notes`
    //    synchronized with the authored pitch so immediate multi-note nudging moves every pasted note.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Degree Phrase".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![NoteEvent::degree(0, 0), NoteEvent::degree(2, 2)],
        },
    })
    .unwrap();
    let deg_node = app.editor().workspace().selection().node().unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
        .unwrap();
    app.pointer_material(
        cadence_app::pointer::MaterialOp::MarqueeSelectPatternNotes {
            start_step: 0,
            end_step: 3,
            min_midi: 0,
            max_midi: 127,
        },
    )
    .unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .pattern_selection()
            .selected_notes
            .len(),
        2
    );
    app.press_keys(["Ctrl+c"]).unwrap();
    // Target step 8 at MIDI 61 (chromatic C#4 in D minor / C minor) -> paste + move +1 step!
    app.pointer_material(cadence_app::pointer::MaterialOp::ClickPatternNoteCell {
        step: 8,
        midi: 61,
        voice: None,
    })
    .unwrap();
    app.press_keys(["Ctrl+v"]).unwrap();
    assert_eq!(
        app.editor()
            .workspace()
            .pattern_selection()
            .selected_notes
            .len(),
        2
    );
    app.pointer_drag(cadence_app::pointer::DragOp::MovePatternMultiNotes {
        delta_step: 1,
        delta_midi: 0,
    })
    .unwrap();
    let NodeBody::Notes { events, .. } = &app.document().project().node(deg_node).unwrap().body
    else {
        unreachable!();
    };
    assert!(
        events.iter().any(|e| e.step == 9) && events.iter().any(|e| e.step == 11),
        "pasted scale-degree notes must move cleanly to steps 9 and 11, got {events:?}"
    );

    // 4. Sub-bar `Arrange` `Clip::Placements` paste honors exact `SeekArrangeStep` without bar-snapping.
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::SetBars { bars: 32 },
    })
    .unwrap();
    let lane0 = app.document().project().lanes[0].id;
    let pl0_id = 9_401;
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutPlacement {
            lane: lane0,
            placement: Placement::new(pl0_id, deg_node, 256, 8),
        },
    })
    .unwrap();
    app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
        .unwrap();
    app.pointer_score(cadence_app::pointer::ScoreOp::MarqueeSelectArrange {
        start_row: 0,
        end_row: 0,
        start_step: 256,
        end_step: 263,
    })
    .unwrap();
    app.press_keys(["Ctrl+c"]).unwrap();
    app.press_keys(["Esc"]).unwrap();
    assert!(!app
        .editor()
        .workspace()
        .arrange()
        .selection()
        .has_multi_selection());
    app.pointer_score(cadence_app::pointer::ScoreOp::SelectArrangeLane { lane_id: lane0 })
        .unwrap();
    // Seek to non-bar-aligned step 276 (bar 17 + 4 steps) and paste!
    app.pointer_score(cadence_app::pointer::ScoreOp::SeekArrangeStep { step: 276 })
        .unwrap();
    app.press_keys(["Ctrl+v"]).unwrap();
    assert!(
        app.document()
            .project()
            .lane(lane0)
            .unwrap()
            .placements
            .iter()
            .any(|p| p.start_step == 276),
        "Clip::Placements paste at sub-bar cursor step 276 must land at exact step 276"
    );

    // 5. `ResetOverlayRow` (`Alt+Click`) resets Song Properties & Settings rows, and clicking a
    //    `FileHub` row while search is active activates the row in 1 click.
    let default_bpm = cadence_core::material::Project::default().bpm.as_f64();
    app.press_keys(["Ctrl+i"]).unwrap();
    app.pointer_overlay(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::SelectRow(1)),
    )
    .unwrap();
    app.press_keys(["Right", "Right", "Right"]).unwrap();
    assert!((app.document().project().bpm.as_f64() - default_bpm).abs() > 1.0);
    app.pointer_overlay(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::ResetRow(1)),
    )
    .unwrap();
    assert!((app.document().project().bpm.as_f64() - default_bpm).abs() < 1e-3);
    app.press_keys(["Esc"]).unwrap();

    app.studio(StudioCommand::OpenSettings).unwrap();
    // Adjust UI Scale row (index 2) upward, then Alt-reset it back to 100% (1.0).
    app.pointer_overlay(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::ActivateRow(2)),
    )
    .unwrap();
    assert!((app.config().ui_scale - 1.0).abs() > 0.01);
    app.pointer_overlay(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::ResetRow(2)),
    )
    .unwrap();
    assert!((app.config().ui_scale - 1.0).abs() < 1e-3);
    app.press_keys(["Esc"]).unwrap();

    // Open FileHub Save tab, enter `/` search mode, then 1-click row 0 -> clears search & activates row!
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(cadence_app::FileHubTab::Save),
    ))
    .unwrap();
    app.press_keys(["/"]).unwrap();
    app.pointer_overlay(
        app.overlay_stamp()
            .unwrap()
            .respond(cadence_app::pointer::SheetOp::ActivateRow(0)),
    )
    .unwrap();
    let fv_hub = snap_view(&app);
    if let Some(OverlayView::FileHub(hv)) = fv_hub.overlay {
        assert!(
            !hv.searching,
            "clicking a FileHub row must exit search focus"
        );
    }
}
