use crate::common::{
    build_snapshot, degree_events, frame_diff_ratio, lane_id_named, node_id_named, render_checked,
    section_id_named, with_gpu, write_test_wav, TempTestDir, DEFAULT_H, DEFAULT_W, STATUS,
};
use cadence_app::host_io::{HostIo, MemoryHostIo};
use cadence_app::view::{DeckView, HelpTab, OverlayView, PatternContentView, UiModeKind};
use cadence_app::workflow::SoundChoice;
use cadence_app::StudioCommand;
use cadence_app::{
    App, ChainSite, ControlTarget, DeckKind, ExportSummary, FileHubTab, PlacedSound, SongPropRow,
};
use cadence_core::config::ThemeId;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material::{
    Boundary, ContextMode, EditTiming, NodeBody, PhaseMode, Project, TransformOp, ValuePoint,
    ValueUnit, VoiceSlots,
};
use cadence_core::music::{cycle_scale, ChordTone, NoteEvent, Pitch, StepChange};
use cadence_core::params::{ParamRef, ValueMode};
use cadence_core::presets::RackPreset;
use cadence_core::rack::{ModuleKind, ModuleParam, RackPatch, RackTemplate};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::SampleLibrary;
use cadence_gui::decks::build_display_list;
use cadence_gui::theme::Theme;
use std::path::PathBuf;
use std::sync::Arc;

#[test]
fn gpu_renders_patterns_edit_mode_jam_and_overlays() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();

        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("patterns_overlays.json")).unwrap();
        let seed_id = section_id_named(&app, "Seed");
        let motion_id = section_id_named(&app, "Motion");
        app.author(cadence_app::ScoreEdit::DeleteSection { section: seed_id })
            .unwrap();
        app.author(cadence_app::ScoreEdit::DeleteSection { section: motion_id })
            .unwrap();
        app.author(cadence_app::ScoreEdit::CreateSection {
            name: "Intro".into(),
            start_step: 0,
            length_steps: 4 * 16,
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::CreateSection {
            name: "Drop".into(),
            start_step: 4 * 16,
            length_steps: 4 * 16,
        })
        .unwrap();
        // Build a sparse Notes node exercising sub-step subdivision (`×2`), probability (`?65%`),
        // and retrigger (`r3`) step badges.
        app.author(cadence_app::MaterialEdit::CreateNode {
            name: Some("SparseSparkle".into()),
            body: NodeBody::Notes {
                length_steps: 16,
                events: vec![
                    NoteEvent::midi(0, 60)
                        .with_velocity(Velocity::new(0.92).unwrap())
                        .with_gate(NoteGate::new(0.5).unwrap()),
                    NoteEvent::midi(0, 64)
                        .with_offset(0.5)
                        .unwrap()
                        .with_velocity(Velocity::new(0.76).unwrap())
                        .with_gate(NoteGate::new(0.45).unwrap()),
                    NoteEvent::midi(4, 67)
                        .with_velocity(Velocity::new(0.84).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap())
                        .with_probability(0.65)
                        .unwrap(),
                    NoteEvent::midi(8, 72)
                        .with_velocity(Velocity::new(0.90).unwrap())
                        .with_gate(NoteGate::new(1.0).unwrap())
                        .with_retrigger(3)
                        .unwrap(),
                    NoteEvent::midi(12, 65)
                        .with_velocity(Velocity::new(0.80).unwrap())
                        .with_gate(NoteGate::new(1.0).unwrap()),
                ],
            },
        })
        .unwrap();
        let sparse_id = node_id_named(&app, "SparseSparkle");
        let snap = build_snapshot(app.document().project(), 18);

        // 1. Polyphonic Pattern chords (3-voice step 0 with lengthened Voice 2/3 in Edit vs Normal & Step Insert)
        let mut chord_events = degree_events(&[
            Some(0),
            None,
            Some(2),
            None,
            Some(4),
            None,
            Some(7),
            None,
            Some(0),
            None,
            Some(3),
            None,
            Some(5),
            None,
            Some(7),
            None,
        ]);
        chord_events[0]
            .set_chord(vec![
                ChordTone {
                    pitch: Pitch::degree(3),
                    velocity: Velocity::new(0.8).unwrap(),
                    gate: NoteGate::new(2.75).unwrap(),
                },
                ChordTone {
                    pitch: Pitch::degree(5),
                    velocity: Velocity::new(0.8).unwrap(),
                    gate: NoteGate::new(0.75).unwrap(),
                },
            ])
            .unwrap();
        app.author(cadence_app::MaterialEdit::CreateNode {
            name: Some("ChordVisual".into()),
            body: NodeBody::Notes {
                length_steps: 16,
                events: chord_events,
            },
        })
        .unwrap();
        let chord_id = node_id_named(&app, "ChordVisual");
        app.view(cadence_app::ViewOp::SelectNode { node: chord_id })
            .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        app.view(cadence_app::Cursor::Voice(1)).unwrap();
        app.press_keys(["c"]).unwrap();
        let fv_edit = app.frame_view(&snap, STATUS);
        assert_eq!(fv_edit.chrome.mode_kind, UiModeKind::Compose);
        let px_edit_dark =
            render_checked(gpu, "edit-01-pattern-notes-dark.png", &fv_edit, &dark, 0.20);
        let px_edit_light = render_checked(
            gpu,
            "edit-02-pattern-notes-light.png",
            &fv_edit,
            &light,
            0.20,
        );
        assert_ne!(px_edit_dark, px_edit_light);
        for (percent, scale, theme) in [(85, 0.85, &dark), (150, 1.5, &light)] {
            let mut scaled = fv_edit.clone();
            scaled.chrome.ui_scale = scale;
            render_checked(
                gpu,
                &format!("phrase-bloom-{percent}.png"),
                &scaled,
                theme,
                0.20,
            );
        }

        app.press_keys(["c"]).unwrap();
        let fv_pat = app.frame_view(&snap, STATUS);
        assert_eq!(fv_pat.chrome.mode_kind, UiModeKind::Normal);
        let pat_ok = fv_pat.decks.iter().any(|d| match &d.view {
            DeckView::Pattern(pv) => {
                let readout_ok = pv.voice_readout.as_deref().unwrap_or("").contains("2/3");
                let single_selected = match &pv.content {
                    PatternContentView::Notes { steps, .. } => {
                        steps[0].voices.len() == 3
                            && steps[0].voices.iter().filter(|v| v.selected).count() == 1
                            && steps[0].voices[1].selected
                    }
                    _ => false,
                };
                readout_ok && single_selected
            }
            _ => false,
        });
        assert!(pat_ok, "Pattern view must highlight ONLY Voice 2/3");
        let px_pat_dark = render_checked(gpu, "pat-01-chords-dark.png", &fv_pat, &dark, 0.20);
        render_checked(gpu, "pat-02-chords-light.png", &fv_pat, &light, 0.20);
        assert!(
            frame_diff_ratio(&px_pat_dark, &px_edit_dark) > 0.001,
            "Phrase Bloom compose mode amber border and pill must visibly differ from resting Studio"
        );

        // 2. Values Pattern Deck: literal `VALUES` vs derived `DERIVED` pill
        app.author(cadence_app::MaterialEdit::CreateNode {
            name: Some("SweepCurve".into()),
            body: NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.15,
                    },
                    ValuePoint {
                        step: 8,
                        value: 0.85,
                    },
                    ValuePoint {
                        step: 12,
                        value: 0.45,
                    },
                ],
            },
        })
        .unwrap();
        let sweep_id = node_id_named(&app, "SweepCurve");
        app.view(cadence_app::ViewOp::SelectNode { node: sweep_id })
            .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let fv_val_lit = app.frame_view(&snap, STATUS);
        assert!(fv_val_lit.decks.iter().any(|d| matches!(
            &d.view,
            DeckView::Pattern(pv)
                if pv.editable_literal && matches!(pv.content, PatternContentView::Values { .. })
        )));
        let px_val_lit = render_checked(gpu, "pat-04-values-literal.png", &fv_val_lit, &dark, 0.20);

        app.author(cadence_app::MaterialEdit::CreateNode {
            name: Some("ShiftedSweep".into()),
            body: NodeBody::Apply {
                op: TransformOp::Shift { steps: 4 },
                bypassed: false,
                main: sweep_id,
                side: Vec::new(),
            },
        })
        .unwrap();
        let shifted_id = node_id_named(&app, "ShiftedSweep");
        app.view(cadence_app::ViewOp::SelectNode { node: shifted_id })
            .unwrap();
        let fv_val_drv = app.frame_view(&snap, STATUS);
        assert!(fv_val_drv.decks.iter().any(|d| matches!(
            &d.view,
            DeckView::Pattern(pv)
                if !pv.editable_literal && matches!(pv.content, PatternContentView::Values { .. })
        )));
        let px_val_drv = render_checked(gpu, "pat-05-values-derived.png", &fv_val_drv, &dark, 0.20);
        assert!(frame_diff_ratio(&px_val_lit, &px_val_drv) > 0.002);
        if app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        // 3. JAM mode electric violet HUD (Dark & Light)
        app.studio(cadence_app::StudioCommand::ToggleJam).unwrap();
        let fv_jam = app.frame_view(&snap, STATUS);
        assert_eq!(fv_jam.chrome.mode_kind, UiModeKind::Jam);
        let px_jam_dark = render_checked(gpu, "pat-06-jam-violet-dark.png", &fv_jam, &dark, 0.20);
        let px_jam_light =
            render_checked(gpu, "pat-07-jam-violet-light.png", &fv_jam, &light, 0.20);
        assert_ne!(px_jam_dark, px_jam_light);
        app.studio(cadence_app::StudioCommand::LeaveJam).unwrap();

        // 4. Song Properties modal: browse vs Edit sub-mode Scale update (Dark & Light)
        app.studio(StudioCommand::SongProperties {
            row: SongPropRow::Title,
            edit: false,
        })
        .unwrap();
        assert!(matches!(
            app.frame_view(&snap, STATUS).overlay,
            Some(OverlayView::SongProperties(_))
        ));
        let scale_before = app.document().project().scale.clone();
        let px_sp_norm = render_checked(
            gpu,
            "ov-01-song-props-normal.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.15,
        );
        app.studio(StudioCommand::SongProperties {
            row: SongPropRow::Scale,
            edit: false,
        })
        .unwrap();
        let next_scale = cycle_scale(&scale_before, 1).intervals.to_vec();
        app.author(cadence_app::ScoreEdit::SetKey {
            root_midi: app.document().project().root_midi,
            scale: next_scale,
        })
        .unwrap();
        assert_ne!(
            app.document().project().scale,
            scale_before,
            "Song Properties Scale edit must update project scale"
        );
        let fv_sp_edit = app.frame_view(&snap, STATUS);
        let px_sp_dark = render_checked(
            gpu,
            "ov-02-song-props-edit-dark.png",
            &fv_sp_edit,
            &dark,
            0.15,
        );
        let mut fv_sp_light = fv_sp_edit;
        fv_sp_light.chrome.theme = ThemeId::StudioLight;
        let px_sp_light = render_checked(
            gpu,
            "ov-03-song-props-edit-light.png",
            &fv_sp_light,
            &light,
            0.15,
        );
        assert!(frame_diff_ratio(&px_sp_norm, &px_sp_dark) > 0.005);
        assert!(frame_diff_ratio(&px_sp_dark, &px_sp_light) > 0.50);

        // 5. Pattern Deck: sparse step badges (`×2`, `?65%`, `r3`) & `Variation` step delta highlights
        // First Esc exits Song Properties edit mode; second Esc closes the overlay.
        app.press_keys(["Esc", "Esc"]).unwrap();
        app.view(cadence_app::ViewOp::SelectNode { node: sparse_id })
            .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let fv_sparse = app.frame_view(&snap, STATUS);
        assert!(
            fv_sparse.overlay.is_none(),
            "Pattern sparse-badge capture must not be occluded by an overlay"
        );
        let sparse_badges_ok = fv_sparse.decks.iter().any(|d| match &d.view {
            DeckView::Pattern(pv) => match &pv.content {
                PatternContentView::Notes { steps, .. } => {
                    steps.iter().any(|s| s.event_count > 1)
                        && steps.iter().any(|s| s.probability < 0.99)
                        && steps.iter().any(|s| s.retrigger > 1)
                }
                _ => false,
            },
            _ => false,
        });
        assert!(
            sparse_badges_ok,
            "SparseSparkle must surface sub-step count, probability, and retrigger badges"
        );
        let px_sparse_dark = render_checked(
            gpu,
            "pat-08-sparse-badges-dark.png",
            &fv_sparse,
            &dark,
            0.20,
        );
        render_checked(
            gpu,
            "pat-09-sparse-badges-light.png",
            &fv_sparse,
            &light,
            0.20,
        );

        app.author(cadence_app::MaterialEdit::CreateNode {
            name: Some("ChordVar".into()),
            body: NodeBody::Variation {
                base: chord_id,
                changes: vec![
                    StepChange {
                        step: 2,
                        events: vec![NoteEvent::degree(0, 6)
                            .with_velocity(Velocity::new(0.92).unwrap())
                            .with_gate(NoteGate::new(1.0).unwrap())
                            .with_probability(0.75)
                            .unwrap()],
                    },
                    StepChange {
                        step: 6,
                        events: Vec::new(),
                    },
                ],
            },
        })
        .unwrap();
        let var_id = node_id_named(&app, "ChordVar");
        app.view(cadence_app::ViewOp::SelectNode { node: var_id })
            .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let fv_var = app.frame_view(&snap, STATUS);
        assert!(
            fv_var.overlay.is_none(),
            "Pattern Variation capture must not be occluded by an overlay"
        );
        let var_ok = fv_var.decks.iter().any(|d| match &d.view {
            DeckView::Pattern(pv) => {
                pv.is_variation
                    && matches!(
                        &pv.content,
                        PatternContentView::Notes { steps, .. }
                            if steps.iter().any(|s| s.overridden) && steps.iter().any(|s| s.inherited)
                    )
            }
            _ => false,
        });
        assert!(
            var_ok,
            "ChordVar must expose Variation overridden & inherited steps"
        );
        let px_var_dark = render_checked(gpu, "pat-10-variation-dark.png", &fv_var, &dark, 0.20);
        render_checked(gpu, "pat-11-variation-light.png", &fv_var, &light, 0.20);
        assert!(frame_diff_ratio(&px_sparse_dark, &px_var_dark) > 0.005);
        if app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        // 6. Fuzzy Action Palette: empty, fuzzy filtered (Dark & Light), CMD passthrough
        app.studio(StudioCommand::OpenPalette).unwrap();
        let px_pal_empty = render_checked(
            gpu,
            "ov-07-palette-empty.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.15,
        );
        app.studio(StudioCommand::OpenPalette).unwrap();
        app.press_keys([cadence_app::KeyStep::text("song key")])
            .unwrap();
        let fv_pal_fuzzy = app.frame_view(&snap, STATUS);
        let px_pal_fuzzy = render_checked(
            gpu,
            "ov-08-palette-fuzzy-dark.png",
            &fv_pal_fuzzy,
            &dark,
            0.15,
        );
        render_checked(
            gpu,
            "ov-09-palette-fuzzy-light.png",
            &fv_pal_fuzzy,
            &light,
            0.15,
        );
        app.studio(StudioCommand::OpenPalette).unwrap();
        app.press_keys([cadence_app::KeyStep::text("bpm 136")])
            .unwrap();
        let px_pal_cmd = render_checked(
            gpu,
            "ov-10-palette-cmd.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.15,
        );
        assert!(frame_diff_ratio(&px_pal_empty, &px_pal_fuzzy) > 0.01);
        assert!(frame_diff_ratio(&px_pal_fuzzy, &px_pal_cmd) > 0.01);
        app.press_keys(["Esc"]).unwrap();

        // 7. Rack Panel Rotary Knob Grid + ValueInput popover on Cutoff with live preview (Dark & Light)
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        app.studio(StudioCommand::OpenRack(cadence_core::mixer::RackRef::Rack(
            rack_id,
        )))
        .unwrap();
        let cutoff_idx = app
            .controls()
            .rows()
            .iter()
            .position(|c| {
                matches!(
                    c.target,
                    ControlTarget::Param(ParamRef::Module {
                        param: ModuleParam::Cutoff,
                        ..
                    })
                )
            })
            .expect("Cutoff control");
        app.view(cadence_app::Cursor::Control(cutoff_idx)).unwrap();
        let fv_inst_edit = app.frame_view(&snap, STATUS);
        assert_eq!(fv_inst_edit.chrome.mode_kind, UiModeKind::Normal);
        render_checked(
            gpu,
            "edit-03-instrument-panel-dark.png",
            &fv_inst_edit,
            &dark,
            0.15,
        );
        app.press_keys([
            cadence_app::KeyStep::stroke("e"),
            cadence_app::KeyStep::text("1.75khz"),
        ])
        .unwrap();
        let fv_vi = app.frame_view(&snap, STATUS);
        assert!(matches!(
            fv_vi.overlay,
            Some(OverlayView::ValueInput(ref v)) if v.live_preview.is_some()
        ));
        let px_vi_dark = render_checked(gpu, "ov-11-value-input-dark.png", &fv_vi, &dark, 0.15);
        let px_vi_light = render_checked(gpu, "ov-12-value-input-light.png", &fv_vi, &light, 0.15);
        assert!(frame_diff_ratio(&px_vi_dark, &px_vi_light) > 0.50);
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(
            app.frame_view(&snap, STATUS).chrome.mode_kind,
            UiModeKind::Normal
        );

        // 8. Picker active searching vs committed filter + LiveTiming::Cycle Chrome pill
        let node0_id = app.document().project().nodes[0].id;
        app.press_keys([cadence_app::KeyStep::text("tsq/bar")])
            .unwrap();
        let fv_pick_search = app.frame_view(&snap, STATUS);
        assert!(matches!(
            fv_pick_search.overlay,
            Some(OverlayView::Picker(ref p)) if p.searching && p.filter.as_deref() == Some("bar")
        ));
        let px_pick_search = render_checked(
            gpu,
            "ov-13-picker-searching.png",
            &fv_pick_search,
            &dark,
            0.15,
        );
        app.press_keys(["Enter"]).unwrap();
        let fv_pick_commit = app.frame_view(&snap, STATUS);
        assert!(matches!(
            fv_pick_commit.overlay,
            Some(OverlayView::Picker(ref p)) if !p.searching && p.filter.as_deref() == Some("bar")
        ));
        let px_pick_commit = render_checked(
            gpu,
            "ov-14-picker-committed.png",
            &fv_pick_commit,
            &dark,
            0.15,
        );
        assert!(frame_diff_ratio(&px_pick_search, &px_pick_commit) > 0.0002);
        app.press_keys(["Esc", "Esc"]).unwrap();

        app.author(cadence_app::ScoreEdit::SetTiming {
            launch: Some(Boundary::Cycle { node: node0_id }),
            edits: Some(EditTiming::Launch),
            late_tolerance_steps: None,
        })
        .unwrap();
        assert_eq!(
            app.document().project().timing.launch,
            Boundary::Cycle { node: node0_id }
        );

        // 9. Pattern Derive 16-ops overlay (with Cycle pill active in Chrome)
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        app.press_keys([
            cadence_app::KeyStep::text("dDeriveTest"),
            cadence_app::KeyStep::stroke("Enter"),
            cadence_app::KeyStep::stroke("Down"),
            cadence_app::KeyStep::stroke("Down"),
            cadence_app::KeyStep::stroke("Down"),
            cadence_app::KeyStep::stroke("Down"),
            cadence_app::KeyStep::stroke("Down"),
            cadence_app::KeyStep::stroke("Down"),
        ])
        .unwrap();
        render_checked(
            gpu,
            "ov-15-derive-16-ops.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );
    });
}

#[test]
fn gpu_renders_takes_filehub_settings_help_authoring_and_inspect() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();

        // 1. Take Deck (`TAKE ARM`, `● REC TAKE`, `VISUAL` range marking) & Sample Browser search
        let dir = TempTestDir::new("overlays-takes");
        let samples_dir = dir.path().join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        write_test_wav(&samples_dir.join("alpha-kick.wav"), 2400, 48_000);
        write_test_wav(&samples_dir.join("beta-snare.wav"), 2400, 48_000);
        let save_path = dir.path().join("session.json");
        let lib = SampleLibrary::from_roots(&[samples_dir], Some(&save_path));
        let mut take_app = crate::common::app_with_sample_library(Project::demo(), save_path, lib);

        take_app
            .live(cadence_app::LiveOp::set_take_armed(true))
            .unwrap();
        take_app
            .studio(StudioCommand::GoDeck(DeckKind::Take))
            .unwrap();
        render_checked(
            gpu,
            "ov-16-take-arm-empty.png",
            &take_app.frame_view(
                &AudioSnapshot {
                    sample_rate: 48_000,
                    ..AudioSnapshot::default()
                },
                STATUS,
            ),
            &dark,
            0.15,
        );

        take_app
            .live(cadence_app::LiveOp::Play { playing: true })
            .unwrap();
        take_app
            .live(cadence_app::LiveOp::Advance { steps: 16 })
            .unwrap();
        take_app
            .author(cadence_app::ScoreEdit::SetTempo { bpm: 142.0 })
            .unwrap();
        take_app
            .live(cadence_app::LiveOp::Advance { steps: 64 })
            .unwrap();
        take_app
            .studio(StudioCommand::GoDeck(DeckKind::Take))
            .unwrap();
        for (bar_index, modifiers) in [
            (1, cadence_app::KeyModifiers::NONE),
            (3, cadence_app::KeyModifiers::SHIFT),
        ] {
            take_app
                .pointer_performance(cadence_app::pointer::PerformanceOp::SelectTakeBar {
                    bar_index,
                    modifiers,
                })
                .unwrap();
        }
        render_checked(
            gpu,
            "ov-17-take-rec-visual-mark.png",
            &take_app.frame_view(
                &AudioSnapshot {
                    playing: true,
                    absolute_step: take_app.playback().transport_step(),
                    sample_rate: 48_000,
                    peak: 0.45,
                    peak_left: 0.45,
                    peak_right: 0.42,
                    ..AudioSnapshot::default()
                },
                STATUS,
            ),
            &dark,
            0.15,
        );

        take_app
            .live(cadence_app::LiveOp::set_take_armed(false))
            .unwrap();
        take_app.live(cadence_app::LiveOp::Stop).unwrap();
        take_app
            .author(cadence_app::RackOp::CreateRack {
                name: "DrumBox".into(),
                role: cadence_core::mixer::RackRole::Voice,
                sound: Some(SoundChoice::Template(RackTemplate::Sampler)),
            })
            .unwrap();
        take_app.view(cadence_app::Cursor::Panel(1)).unwrap();
        take_app.view(cadence_app::Cursor::Control(0)).unwrap();
        take_app
            .press_keys([
                cadence_app::KeyStep::stroke("Enter"),
                cadence_app::KeyStep::text("/beta"),
                cadence_app::KeyStep::stroke("Enter"),
            ])
            .unwrap();
        render_checked(
            gpu,
            "ov-18-sample-browser-search.png",
            &take_app.frame_view(&AudioSnapshot::default(), STATUS),
            &dark,
            0.15,
        );

        // 2. FileHub (Quick, Browse Dark & Light, Import Preset Library, Search, Export summary)
        let presets_dir = TempTestDir::new("filehub-presets");
        let mut lead_rack = RackPatch::default_synth();
        lead_rack
            .try_edit_zone_at(0, |z| {
                let filter_ids: Vec<u16> = z
                    .modules()
                    .iter()
                    .filter(|m| matches!(m.kind, ModuleKind::Filter(_)))
                    .map(|m| m.id)
                    .collect();
                for id in filter_ids {
                    z.update_module_kind(id, |k| {
                        if let ModuleKind::Filter(f) = k {
                            f.cutoff_hz = 1850.0;
                        }
                    })?;
                }
                Ok(())
            })
            .unwrap();
        cadence_formats::presets::save_preset(
            &presets_dir.path().join("acid-lead.preset.json"),
            &RackPreset::new("Acid Lead", Some("Lead".into()), lead_rack),
        )
        .unwrap();

        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        io.set_presets(cadence_formats::presets::discover_from_roots(&[
            presets_dir.path().to_path_buf(),
        ]));
        io.set_home_dir("/virtual/home");
        let mut afterglow = Project::empty();
        afterglow.title = cadence_core::domain::SongName::parse("Afterglow").unwrap();
        afterglow.bpm = cadence_core::domain::Bpm::new(128.0).unwrap();
        afterglow.bars = Default::default();
        io.insert_document(
            "/virtual/studio/session.json",
            afterglow,
            cadence_core::mixer::LiveFlags::default(),
        );
        io.insert_file("/virtual/studio/LiveJam.take.jsonl", b"{}\n");
        io.create_dir("/virtual/studio/archive");
        io.insert_file("/virtual/studio/songs/ambient/cathedral.json", b"{}");

        let mut app = App::new_with_host_io(
            Project::demo(),
            "/virtual/studio/session.json".into(),
            Arc::clone(&io) as Arc<dyn HostIo>,
        )
        .unwrap();
        app.session(cadence_app::SessionOp::ReloadPresets).unwrap();
        app.apply_config(cadence_core::config::UserConfig {
            recent_projects: vec!["/virtual/studio/session.json".into()],
            show_output_monitor: app.editor().workspace().monitor_visible(),
            ..app.config().clone()
        })
        .unwrap();
        app.set_config_persist_on_change(false);
        let snap = build_snapshot(app.document().project(), 24);

        app.studio(cadence_app::StudioCommand::FileHub(
            cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
        ))
        .unwrap();
        let fv_quick = app.frame_view(&snap, STATUS);
        render_checked(gpu, "ov-19-filehub-quick.png", &fv_quick, &dark, 0.20);
        let mut fv_quick_85 = fv_quick.clone();
        fv_quick_85.chrome.ui_scale = 0.85;
        render_checked(
            gpu,
            "ov-19-filehub-quick-85-dark.png",
            &fv_quick_85,
            &dark,
            0.20,
        );
        let mut fv_quick_150 = fv_quick.clone();
        fv_quick_150.chrome.ui_scale = 1.50;
        render_checked(
            gpu,
            "ov-19-filehub-quick-150-light.png",
            &fv_quick_150,
            &light,
            0.20,
        );

        app.studio(cadence_app::StudioCommand::FileHub(
            cadence_app::FileHubTarget::Tab(FileHubTab::Browse),
        ))
        .unwrap();
        let fv_browse = app.frame_view(&snap, STATUS);
        render_checked(
            gpu,
            "ov-20-filehub-browse-dark.png",
            &fv_browse,
            &dark,
            0.20,
        );
        render_checked(
            gpu,
            "ov-21-filehub-browse-light.png",
            &fv_browse,
            &light,
            0.20,
        );

        app.press_keys([
            cadence_app::KeyStep::text("/songs"),
            cadence_app::KeyStep::stroke("Enter"),
        ])
        .unwrap();
        render_checked(
            gpu,
            "ov-22-filehub-search.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.15,
        );

        app.studio(cadence_app::StudioCommand::FileHub(
            cadence_app::FileHubTarget::Tab(FileHubTab::Import),
        ))
        .unwrap();
        render_checked(
            gpu,
            "ov-23-filehub-import-presets.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );

        app.studio(cadence_app::StudioCommand::FileHub(
            cadence_app::FileHubTarget::Tab(FileHubTab::Export),
        ))
        .unwrap();
        app.press_keys(["e", "Right", "Esc"]).unwrap();
        app.record_export(ExportSummary {
            target: "afterglow-stems/".into(),
            files_written: 11,
            duration_sec: 120.0,
            peak_left_db: -0.9,
            peak_right_db: -1.1,
            rms_db: -11.4,
            clips: 0,
            sample_rate: 48_000,
        });
        render_checked(
            gpu,
            "ov-24-filehub-export-summary.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );

        // 3. Settings: Key Hints / Monitoring (Dark & Light), Live Timing, Asset Directories editor
        app.apply_config(cadence_core::config::UserConfig {
            sample_dirs: vec!["/Users/studio/Samples/Drums".into()],
            preset_dirs: vec!["/Users/studio/Presets/Analog".into()],
            show_output_monitor: app.editor().workspace().monitor_visible(),
            ..app.config().clone()
        })
        .unwrap();
        app.set_config_persist_on_change(false);
        app.studio(StudioCommand::OpenSettings).unwrap();
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(cadence_app::pointer::SheetOp::SelectRow(2)),
        )
        .unwrap();
        let fv_set = app.frame_view(&snap, STATUS);
        assert!(matches!(fv_set.overlay, Some(OverlayView::Settings(_))));
        render_checked(gpu, "ov-25-settings-dark.png", &fv_set, &dark, 0.20);
        render_checked(gpu, "ov-26-settings-light.png", &fv_set, &light, 0.20);
        for (percent, scale) in [(85, 0.85), (150, 1.5)] {
            app.apply_config(cadence_core::config::UserConfig {
                ui_scale: scale,
                show_output_monitor: app.editor().workspace().monitor_visible(),
                ..app.config().clone()
            })
            .unwrap();
            app.set_config_persist_on_change(false);
            let scaled = app.frame_view(&snap, STATUS);
            for (label, theme) in [("dark", &dark), ("light", &light)] {
                render_checked(
                    gpu,
                    &format!("settings-{label}-{percent}.png"),
                    &scaled,
                    theme,
                    0.20,
                );
            }
        }

        app.apply_config(cadence_core::config::UserConfig {
            ui_scale: fv_set.chrome.ui_scale,
            show_output_monitor: app.editor().workspace().monitor_visible(),
            ..app.config().clone()
        })
        .unwrap();
        app.set_config_persist_on_change(false);
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(cadence_app::pointer::SheetOp::SelectRow(15)),
        )
        .unwrap();
        app.press_keys([cadence_app::KeyStep::text("a/Users/studio/Samples/Pads")])
            .unwrap();
        render_checked(
            gpu,
            "ov-27-settings-asset-dirs.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );
        app.press_keys(["Esc", "Esc"]).unwrap();

        // 4. Compact `1440×460` Authoring draft exercising left field-list scroll + `▲/▼`
        gpu.resize(1440, 460);
        app.press_keys([
            "Ctrl+n", "p", "Enter", "Enter", "Enter", "Enter", "Enter", "Enter", "Enter",
        ])
        .unwrap();
        render_checked(
            gpu,
            "ov-28-authoring-left-scroll-1440x460.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );

        // 5. Wrapped Sample Assets Inspect overlay on a narrow `1024×680` viewport
        gpu.resize(1024, 680);
        take_app.studio(StudioCommand::OpenPalette).unwrap();
        take_app
            .press_keys([cadence_app::KeyStep::text(
                "Inspect Sample Assets & Readiness",
            )])
            .unwrap();
        take_app.press_keys(["Enter"]).unwrap();
        let fv_inspect = take_app.frame_view(&snap, STATUS);
        assert!(matches!(
            fv_inspect.overlay,
            Some(OverlayView::Inspect { .. })
        ));
        render_checked(
            gpu,
            "ov-29-inspect-wrapped-1024x680.png",
            &fv_inspect,
            &dark,
            0.15,
        );

        // 6. Help overlay: zero-ellipsis & zero-missing-glyph across ALL tabs at 1440×860 & 1100×720
        gpu.resize(DEFAULT_W, DEFAULT_H);
        for (tab_idx, tab) in HelpTab::ALL.iter().copied().enumerate() {
            app.studio(StudioCommand::OpenHelp {
                tab: Some(tab),
                scroll: 0,
            })
            .unwrap();
            let fv = app.frame_view(&snap, STATUS);
            assert!(
                matches!(fv.overlay, Some(OverlayView::Help(_))),
                "expected Help overlay on tab {tab_idx}"
            );
            for (w, h) in [(1440.0_f32, 860.0_f32), (1100.0_f32, 720.0_f32)] {
                let dl = build_display_list(&fv, w, h, 1.0, &dark);
                assert_eq!(
                    gpu.first_missing_glyph(&dl, &dark),
                    None,
                    "Help tab {tab_idx} emitted a missing glyph at {w}x{h}"
                );
                for run in &dl.overlay.texts {
                    assert!(
                        !run.text.contains('…'),
                        "Help tab {tab_idx} truncated with ellipsis at {w}x{h}: {:?}",
                        run.text
                    );
                }
            }
        }

        // Scroll `All` tab to confirm variable-height scroll window changes frame
        app.studio(StudioCommand::OpenHelp {
            tab: Some(HelpTab::All),
            scroll: 0,
        })
        .unwrap();
        let px_all_top = render_checked(
            gpu,
            "ov-30-help-all-top.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.25,
        );
        app.studio(StudioCommand::OpenHelp {
            tab: Some(HelpTab::All),
            scroll: 30,
        })
        .unwrap();
        let px_all_scrolled = render_checked(
            gpu,
            "ov-31-help-all-scrolled.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.25,
        );
        assert_ne!(px_all_top, px_all_scrolled);

        // `Navigate` tab (Dark & Light)
        app.studio(StudioCommand::OpenHelp {
            tab: Some(HelpTab::Navigate),
            scroll: 0,
        })
        .unwrap();
        let fv_nav = app.frame_view(&snap, STATUS);
        let px_nav_dark = render_checked(gpu, "ov-32-help-navigate-dark.png", &fv_nav, &dark, 0.25);
        let px_nav_light =
            render_checked(gpu, "ov-33-help-navigate-light.png", &fv_nav, &light, 0.25);
        assert_ne!(px_nav_dark, px_nav_light);

        // `Sound & FX` tab at `1100×720` (Dark & Light via HeadlessGpu::resize)
        app.studio(StudioCommand::OpenHelp {
            tab: Some(HelpTab::SoundFx),
            scroll: 0,
        })
        .unwrap();
        gpu.resize(1100, 720);
        let fv_sfx = app.frame_view(&snap, STATUS);
        let px_sfx_dark = render_checked(
            gpu,
            "ov-34-help-soundfx-1100x720-dark.png",
            &fv_sfx,
            &dark,
            0.25,
        );
        let px_sfx_light = render_checked(
            gpu,
            "ov-35-help-soundfx-1100x720-light.png",
            &fv_sfx,
            &light,
            0.25,
        );
        assert_ne!(px_sfx_dark, px_sfx_light);
    });
}

#[test]
fn gpu_renders_lane_and_placement_detail_chains_warnings_and_transform_form() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();

        let mut app =
            App::new_in_memory(Project::empty(), PathBuf::from("lane_placement_chain.json"))
                .unwrap();
        app.author(cadence_app::ScoreEdit::PlacedLane {
            name: "Ghost".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            length_steps: 4,
            events: degree_events(&[Some(0), None, None, None]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots::default(),
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::PlacedLane {
            name: "Hats".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            length_steps: 8,
            events: degree_events(&[
                Some(0),
                None,
                Some(0),
                Some(0),
                None,
                Some(0),
                Some(0),
                None,
            ]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots {
                transpose: Some(12),
                dynamics: Some(0.85),
                feel: Some(0.18),
            },
        })
        .unwrap();
        app.author(cadence_app::MaterialEdit::CreateNode {
            name: Some("CtrlSweep".into()),
            body: NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.4,
                }],
            },
        })
        .unwrap();
        let sweep_id = node_id_named(&app, "CtrlSweep");
        let ghost_lane = lane_id_named(&app, "Ghost");
        let hats_lane = lane_id_named(&app, "Hats");
        let hats_placement = app.document().project().lane(hats_lane).unwrap().placements[0].id;

        // Named shared TimeScale transform (`×2`), bypassed Velocity stage (`BYP`),
        // and an unresolved Control stage (`⚠ CTRL` + warning banner).
        app.author(cadence_app::MaterialEdit::Wrap {
            site: ChainSite::Placement(hats_placement),
            transform: TransformOp::TimeScale { num: 3, den: 1 },
            side: Vec::new(),
            name: Some("TripletDrive".into()),
        })
        .unwrap();
        let triplet_id = node_id_named(&app, "TripletDrive");
        app.author(cadence_app::ScoreEdit::AddLaunchable {
            lane: ghost_lane,
            entry: cadence_core::material::Launchable::new(triplet_id),
        })
        .unwrap();
        app.author(cadence_app::MaterialEdit::Wrap {
            site: ChainSite::Placement(hats_placement),
            transform: TransformOp::Velocity { scale: 0.72 },
            side: Vec::new(),
            name: Some("VelDip".into()),
        })
        .unwrap();
        let vel_id = node_id_named(&app, "VelDip");
        app.author(cadence_app::MaterialEdit::SetNodeBypass {
            node: vel_id,
            bypassed: true,
        })
        .unwrap();
        app.author(cadence_app::MaterialEdit::Wrap {
            site: ChainSite::Placement(hats_placement),
            transform: TransformOp::Control {
                target: "missing_param".into(),
            },
            side: vec![sweep_id],
            name: Some("BadCtrl".into()),
        })
        .unwrap();
        // Set ContextMode::Own on the placement so ContextMode renders visibly in Placement detail.
        let mut p_edit = app.document().project().lane(hats_lane).unwrap().placements[0].clone();
        p_edit.context = ContextMode::Own;
        app.author(cadence_app::MaterialEdit::Edit {
            edit: cadence_core::material::Edit::PutPlacement {
                lane: hats_lane,
                placement: p_edit,
            },
        })
        .unwrap();

        let snap = build_snapshot(app.document().project(), 4);

        // 1. Material Rack (`Panel`) + Score inline Placement bar + `Compare` overlay + `Trace step`:
        //    multi-stage chain (`TripletDrive` ×2, bypassed `VelDip`, `BadCtrl` ← side curve).
        app.studio(StudioCommand::OpenPlacement(hats_placement))
            .unwrap();
        let pat_tile = app
            .frame_view(&snap, STATUS)
            .decks
            .iter()
            .find(|d| d.kind == DeckKind::Pattern)
            .expect("Material Rack tile")
            .id;
        app.pointer_material(cadence_app::pointer::MaterialOp::ToggleMaterialTrace {
            tile: pat_tile,
        })
        .unwrap();
        app.pointer_score(cadence_app::pointer::ScoreOp::ToggleScoreCompare)
            .unwrap();
        let fv_panel = app.frame_view(&snap, STATUS);
        let pat_view = fv_panel
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Pattern(p) => Some(p),
                _ => None,
            })
            .expect("Material Rack PatternDeckView");
        let mr = pat_view
            .material_rack
            .as_ref()
            .expect("MaterialRackView projected for placement chain");
        assert!(
            mr.stages.iter().any(|s| s.bypassed),
            "bypassed VelDip stage must be marked bypassed in Material Rack strip"
        );
        assert!(
            mr.stages.iter().any(|s| s.pointer_count >= 2),
            "shared TripletDrive stage must surface multi-use count"
        );
        assert!(
            !mr.trace_ribbon.is_empty(),
            "Trace step ribbon must project upstream transform provenance"
        );
        let arr_view = fv_panel
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(a) => Some(a),
                _ => None,
            })
            .expect("Score ArrangeDeckView");
        assert!(
            arr_view.inline_bar.is_some(),
            "Score must render inline contextual bar for active placement"
        );
        let px_panel_dark = render_checked(
            gpu,
            "lenses-01-material-rack-panel-compare-dark.png",
            &fv_panel,
            &dark,
            0.12,
        );
        let mut fv_panel_light = fv_panel.clone();
        fv_panel_light.chrome.theme = ThemeId::StudioLight;
        render_checked(
            gpu,
            "lenses-02-material-rack-panel-compare-light.png",
            &fv_panel_light,
            &light,
            0.12,
        );

        // 1b. Material Rack + Score at `85%` and `150%` `ui_scale` for proportional scale verification.
        let mut fv_panel_85 = fv_panel.clone();
        fv_panel_85.chrome.ui_scale = 0.85;
        render_checked(
            gpu,
            "lenses-03-material-rack-score-scale-85.png",
            &fv_panel_85,
            &dark,
            0.12,
        );
        let mut fv_panel_150 = fv_panel.clone();
        fv_panel_150.chrome.ui_scale = 1.50;
        render_checked(
            gpu,
            "lenses-04-material-rack-score-scale-150.png",
            &fv_panel_150,
            &dark,
            0.12,
        );

        // 2. Material Rack (`Patchbay` DAG rendered via `cable_graph.rs` SPOT).
        app.pointer_material(cadence_app::pointer::MaterialOp::SetMaterialRackTab {
            tile: pat_tile,
            tab: cadence_app::MaterialRackTab::Patchbay,
        })
        .unwrap();
        let fv_patchbay = app.frame_view(&snap, STATUS);
        let px_patchbay = render_checked(
            gpu,
            "lenses-05-material-rack-patchbay-dark.png",
            &fv_patchbay,
            &dark,
            0.12,
        );
        assert!(frame_diff_ratio(&px_panel_dark, &px_patchbay) > 0.01);
        let mut fv_patchbay_light = fv_patchbay.clone();
        fv_patchbay_light.chrome.theme = ThemeId::StudioLight;
        render_checked(
            gpu,
            "lenses-06-material-rack-patchbay-light.png",
            &fv_patchbay_light,
            &light,
            0.12,
        );
        app.pointer_material(cadence_app::pointer::MaterialOp::SetMaterialRackTab {
            tile: pat_tile,
            tab: cadence_app::MaterialRackTab::Panel,
        })
        .unwrap();

        // 3. Lane focus opens Sound Rack + Score inline `Lane` bar.
        app.studio(StudioCommand::InspectLane(hats_lane)).unwrap();
        let fv_lane = app.frame_view(&snap, STATUS);
        let px_lane = render_checked(
            gpu,
            "lenses-07-score-lane-sound-rack-dark.png",
            &fv_lane,
            &dark,
            0.12,
        );
        assert!(frame_diff_ratio(&px_panel_dark, &px_lane) > 0.005);

        // 4. Standalone `Orbit` Lens opened by activating a Section (Dark, Light, and `150%` scale).
        app.author(cadence_app::ScoreEdit::CreateSection {
            name: "Groove".into(),
            start_step: 0,
            length_steps: 64,
        })
        .unwrap();
        app.pointer_performance(cadence_app::pointer::PerformanceOp::OpenBankSectionDetail {
            index: 0,
        })
        .unwrap();
        let fv_sec_orbit = app.frame_view(&snap, STATUS);
        let orbit_sec = fv_sec_orbit
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Orbit(o) => Some(o),
                _ => None,
            })
            .expect("standalone Orbit Lens visible after section activation");
        assert!(!orbit_sec.rings.is_empty());
        let px_sec_orbit_dark = render_checked(
            gpu,
            "lenses-08-orbit-section-dark.png",
            &fv_sec_orbit,
            &dark,
            0.12,
        );
        let mut fv_sec_orbit_light = fv_sec_orbit.clone();
        fv_sec_orbit_light.chrome.theme = ThemeId::StudioLight;
        render_checked(
            gpu,
            "lenses-09-orbit-section-light.png",
            &fv_sec_orbit_light,
            &light,
            0.12,
        );
        let mut fv_sec_orbit_150 = fv_sec_orbit.clone();
        fv_sec_orbit_150.chrome.ui_scale = 1.50;
        let px_sec_orbit_150 = render_checked(
            gpu,
            "lenses-10-orbit-section-scale-150.png",
            &fv_sec_orbit_150,
            &dark,
            0.12,
        );
        assert!(frame_diff_ratio(&px_sec_orbit_dark, &px_sec_orbit_150) > 0.01);
    });
}

#[test]
fn gpu_renders_capsule_radial_tether_sculpt_petals_bind_subring_and_leaders() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();

        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("radial_overlays.json")).unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        let rack_id = app.document().project().racks[0].id;
        let rack = cadence_core::mixer::RackRef::Rack(rack_id);
        let gain_addr = ParamRef::Out {
            rack,
            param: cadence_core::mixer::OutParam::Gain,
        };
        // Bind Macro M1 to Fader so the root Mixer Capsule Radial renders modulated Fader (M1 badge + delta span)
        // alongside bipolar center-outward Pan and contextual Action / SubRing (`▸`) petals.
        app.author(cadence_app::ParamOp::BindMacro {
            index: 0,
            target: gain_addr,
            min: 0.25,
            max: 0.90,
        })
        .unwrap();
        app.author(cadence_app::ParamOp::SetMacro {
            index: 0,
            value: 0.68,
        })
        .unwrap();
        if let Some(ret_id) = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.role() == cadence_core::mixer::RackRole::Return)
            .map(|r| r.id)
        {
            app.author(cadence_app::ParamOp::SetParam {
                address: ParamRef::Send {
                    rack,
                    target: ret_id,
                },
                value: 0.42,
            })
            .unwrap();
        }

        let snap = build_snapshot(app.document().project(), 16);
        let fv_closed = app.frame_view(&snap, STATUS);
        let px_closed = render_checked(gpu, "rad-00-mixer-closed.png", &fv_closed, &dark, 0.15);

        // 1. Viewport-clamped Capsule Radial near top-left edge -> dashed quadratic Bézier tether + Sculpt capsules (Dark & Studio Light).
        app.open_menu(
            cadence_app::RadialTarget::MixerRack { rack },
            cadence_app::RadialOrigin::Pointer { x: 56.0, y: 88.0 },
        )
        .unwrap();
        let fv_root_dark = app.frame_view(&snap, STATUS);
        assert!(matches!(fv_root_dark.overlay, Some(OverlayView::Radial(_))));
        let px_root_dark = render_checked(
            gpu,
            "rad-01-mixer-tethered-dark.png",
            &fv_root_dark,
            &dark,
            0.15,
        );
        let mut fv_root_light = fv_root_dark.clone();
        fv_root_light.chrome.theme = ThemeId::StudioLight;
        let px_root_light = render_checked(
            gpu,
            "rad-02-mixer-tethered-light.png",
            &fv_root_light,
            &light,
            0.15,
        );
        assert!(frame_diff_ratio(&px_closed, &px_root_dark) > 0.02);
        assert!(frame_diff_ratio(&px_root_dark, &px_root_light) > 0.45);

        // 2. Per-parameter `[1]` Bind Sub-Ring (`Assign Macro ▸`, `MIDI Learn`, `Modulation Curve ▸`) (Dark & Studio Light).
        app.press_keys(["1"]).unwrap();
        let fv_bind_dark = app.frame_view(&snap, STATUS);
        let Some(OverlayView::Radial(ref rad_bind)) = fv_bind_dark.overlay else {
            panic!("expected nested Bind RadialHaloView");
        };
        assert!(rad_bind.can_go_back);
        assert_eq!(rad_bind.breadcrumb.len(), 2);
        let px_bind_dark = render_checked(
            gpu,
            "rad-03-param-bind-dark.png",
            &fv_bind_dark,
            &dark,
            0.15,
        );
        let mut fv_bind_light = fv_bind_dark;
        fv_bind_light.chrome.theme = ThemeId::StudioLight;
        let _px_bind_light = render_checked(
            gpu,
            "rad-04-param-bind-light.png",
            &fv_bind_light,
            &light,
            0.15,
        );
        assert!(frame_diff_ratio(&px_root_dark, &px_bind_dark) > 0.01);

        // 3. Global `g` Go-To Leader Capsule Radial (compact ring centered over active deck).
        app.press_keys(["Esc", "g"]).unwrap();
        let fv_go_dark = app.frame_view(&snap, STATUS);
        let Some(OverlayView::Radial(ref rad_go)) = fv_go_dark.overlay else {
            panic!("expected Go-To leader RadialHaloView");
        };
        assert!(rad_go.compact);
        let px_go_dark =
            render_checked(gpu, "rad-05-goto-leader-dark.png", &fv_go_dark, &dark, 0.15);
        assert!(frame_diff_ratio(&px_closed, &px_go_dark) > 0.01);
    });
}

#[test]
fn gpu_renders_arrange_and_pattern_multi_selection_highlights() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let project = Project::demo();
        let snap = build_snapshot(&project, 0);
        let mut app = App::new_in_memory(project, PathBuf::from("gpu_marquee.json")).unwrap();

        let notes_id = app
            .document()
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Notes { .. }))
            .unwrap()
            .id;
        app.view(cadence_app::ViewOp::SelectNode { node: notes_id })
            .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();

        let fv_base = app.frame_view(&snap, STATUS);
        let px_base = render_checked(gpu, "pat-multi-select-00-base.png", &fv_base, &dark, 0.15);

        app.pointer_material(
            cadence_app::pointer::MaterialOp::MarqueeSelectPatternNotes {
                start_step: 0,
                end_step: 7,
                min_midi: 40,
                max_midi: 90,
            },
        )
        .unwrap();
        app.pointer_score(cadence_app::pointer::ScoreOp::MarqueeSelectArrange {
            start_row: 0,
            end_row: 2,
            start_step: 0,
            end_step: 63,
        })
        .unwrap();
        let fv_multi = app.frame_view(&snap, STATUS);
        let px_multi = render_checked(
            gpu,
            "pat-multi-select-01-active.png",
            &fv_multi,
            &dark,
            0.15,
        );
        assert!(
            frame_diff_ratio(&px_base, &px_multi) > 0.002,
            "multi-selected Pattern notes and Arrange placements must render distinct highlight pixels"
        );
    });
}

#[test]
fn gpu_renders_shared_ground_six_ring_conductor_orbit_and_authoring_footer_pills() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let sg_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/shared-ground/project.json");
        let sg_bytes =
            cadence_core::store::read_bounded(&sg_path, cadence_core::store::MAX_PROJECT_BYTES)
                .expect("read Shared Ground");
        let (project, _) =
            cadence_formats::project::parse_document_json(&sg_bytes).expect("parse Shared Ground");
        let bass_lane_id = project
            .lanes
            .iter()
            .find(|l| l.name == "Bass")
            .expect("Shared Ground Bass lane")
            .id;
        let chorus_sec = project
            .sections
            .iter()
            .find(|s| s.name == "Chorus")
            .expect("Shared Ground Chorus section");
        let chorus_sec_id = chorus_sec.id;
        let chorus_bass_pl_id = chorus_sec
            .items
            .iter()
            .find_map(|it| match it {
                cadence_core::material::Item::Play { lane, placement } if *lane == bass_lane_id => {
                    Some(placement.id)
                }
                _ => None,
            })
            .expect("Bass placement in Chorus");
        let chorus_inst1 = project
            .instances
            .iter()
            .find(|inst| inst.section == chorus_sec_id && inst.start_step == 128)
            .expect("Chorus instance #1 at step 128")
            .id;
        let snap = build_snapshot(&project, 144);
        let mut app = App::new_in_memory(project, PathBuf::from("gpu_shared_ground_orbit.json"))
            .expect("init Shared Ground app");

        // 1. 6-ring `Shared Ground` `Detail::Section` (`~Chorus`, pass #1).
        app.pointer_score(cadence_app::pointer::ScoreOp::OpenArrangeSection {
            instance_id: chorus_inst1,
        })
        .unwrap();
        let fv_sec = app.frame_view(&snap, STATUS);
        let px_sec = render_checked(
            gpu,
            "shared-ground-01-chorus-section-orbit-dark.png",
            &fv_sec,
            &dark,
            0.12,
        );

        // 2. 6-ring `Shared Ground` `Detail::Placement` (`Bass` in `~Chorus`):
        //    identical canonical ring order & lane colors, highlighting `Bass` hero ring in place.
        app.pointer_score(cadence_app::pointer::ScoreOp::SelectOrbitPlacement {
            lane_id: bass_lane_id,
            placement_id: chorus_bass_pl_id,
            start_step: 128,
            open: false,
        })
        .unwrap();
        let fv_pl = app.frame_view(&snap, STATUS);
        let px_pl = render_checked(
            gpu,
            "shared-ground-02-chorus-bass-placement-orbit-dark.png",
            &fv_pl,
            &dark,
            0.12,
        );
        assert!(
            frame_diff_ratio(&px_sec, &px_pl) > 0.001,
            "selecting Bass placement must visibly highlight Bass hero ring & callout in place"
        );
        let mut fv_pl_light = fv_pl.clone();
        fv_pl_light.chrome.theme = ThemeId::StudioLight;
        render_checked(
            gpu,
            "shared-ground-04-chorus-bass-placement-orbit-light.png",
            &fv_pl_light,
            &light,
            0.12,
        );

        // 3. Soloing `Bass` (`SetLaneSolo`) lights the `Bass` `[S]` badge in `Arrange` and dims
        //    non-soloed `Conductor Orbit` rings while keeping canonical lane order & colors.
        app.live(cadence_app::LiveOp::set_lane_solo(bass_lane_id, true))
            .unwrap();
        let fv_solo = app.frame_view(&snap, STATUS);
        let px_solo = render_checked(
            gpu,
            "shared-ground-03-chorus-bass-solo-orbit-dark.png",
            &fv_solo,
            &dark,
            0.12,
        );
        assert!(frame_diff_ratio(&px_pl, &px_solo) > 0.001);
        app.live(cadence_app::LiveOp::set_lane_solo(bass_lane_id, false))
            .unwrap();

        // 4. `Workflow` `DraftView` sheet (`NEW PLACED LANE`) with `Cmd/Ctrl+Enter commit`
        //    and clickable `[Commit]` / `[Cancel]` pills in the footer.
        app.press_keys(["Ctrl+n"]).unwrap();
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(cadence_app::pointer::SheetOp::ActivateRow(0)),
        )
        .unwrap();
        let fv_auth = app.frame_view(&snap, STATUS);
        let px_auth = render_checked(
            gpu,
            "authoring-01-workflow-footer-pills-dark.png",
            &fv_auth,
            &dark,
            0.15,
        );
        assert!(frame_diff_ratio(&px_pl, &px_auth) > 0.05);
        let mut fv_auth_light = fv_auth;
        fv_auth_light.chrome.theme = ThemeId::StudioLight;
        render_checked(
            gpu,
            "authoring-02-workflow-footer-pills-light.png",
            &fv_auth_light,
            &light,
            0.15,
        );
    });
}

#[test]
fn gpu_inspect_last_page_fits_narrow_cards_across_text_scales() {
    with_gpu(500, 300, |gpu| {
        let viewport = cadence_gui::display::Rect::new(0., 0., 500., 300.);
        for (id, name) in [
            (ThemeId::CadenceDark, "dark"),
            (ThemeId::StudioLight, "light"),
        ] {
            for percent in [85, 100, 150] {
                let mut app = App::new_in_memory(Project::demo(), "inspect.json".into()).unwrap();
                app.apply_config(cadence_core::config::UserConfig {
                    theme: id,
                    ui_scale: percent as f32 / 100.,
                    ..Default::default()
                })
                .unwrap();
                app.view(cadence_app::ViewOp::SelectNode { node: 4 })
                    .unwrap();
                app.studio(StudioCommand::OpenPalette).unwrap();
                app.press_keys([cadence_app::KeyStep::text("Inspect Node Dependencies")])
                    .unwrap();
                app.press_keys(["Enter"]).unwrap();
                cadence_gui::layout::apply_pane_metrics(&mut app, viewport);
                app.press_keys(["End"]).unwrap();
                let frame = app.frame_view(&AudioSnapshot::default(), STATUS);
                assert!(
                    matches!(frame.overlay, Some(OverlayView::Inspect {scroll, ..}) if scroll > 0)
                );
                render_checked(
                    gpu,
                    &format!("inspect-end-{name}-{percent}.png"),
                    &frame,
                    &Theme::from_id(id),
                    0.2,
                );
            }
        }
    });
}
