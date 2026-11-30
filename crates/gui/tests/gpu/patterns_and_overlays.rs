use crate::common::{
    build_snapshot, degree_steps, frame_diff_ratio, part_id_named, pattern_id_named,
    render_checked, section_id_named, with_gpu, write_test_wav, TempTestDir, DEFAULT_H, DEFAULT_W,
    STATUS,
};
use cadence_app::host_io::{HostIo, MemoryHostIo};
use cadence_app::view::{DeckView, HelpTab, OverlayView, PatternContentView, UiModeKind};
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    Action, App, ChainSite, ControlTarget, DeckKind, ExportSummary, FileHubTab, PlacedSound,
    SongPropRow,
};
use cadence_core::config::ThemeId;
use cadence_core::material::{Boundary, EditTiming, PatternKind, Project, ValuePoint, ValueUnit};
use cadence_core::music::{cycle_scale, ChordTone, Pitch};
use cadence_core::params::{ParamAddress, ValueMode};
use cadence_core::presets::{InstrumentPreset, PresetCatalog};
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
        app.apply(Action::DeleteSection { section: seed_id })
            .unwrap();
        app.apply(Action::DeleteSection { section: motion_id })
            .unwrap();
        app.apply(Action::CreateSection {
            name: "Intro".into(),
            start_step: 0,
            length_steps: 4 * 16,
        })
        .unwrap();
        app.apply(Action::CreateSection {
            name: "Drop".into(),
            start_step: 4 * 16,
            length_steps: 4 * 16,
        })
        .unwrap();
        app.apply(Action::CreatePattern {
            name: "AcidRiff".into(),
            kind: PatternKind::Mini {
                code: "c4 [e4 g4] ~ [b4 c5] g4 ~ e4 d4".into(),
                steps: 16,
            },
        })
        .unwrap();
        let acid_id = pattern_id_named(&app, "AcidRiff");
        let snap = build_snapshot(app.project(), 18);

        // 1. Polyphonic Pattern chords (3-voice step 0 with lengthened Voice 2/3 in Edit vs Normal & Step Insert)
        let mut chord_steps = degree_steps(&[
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
        chord_steps[0].chord = vec![
            ChordTone {
                pitch: Pitch::degree(3),
                velocity: 0.8,
                gate: 2.75,
            },
            ChordTone {
                pitch: Pitch::degree(5),
                velocity: 0.8,
                gate: 0.75,
            },
        ];
        app.apply(Action::CreatePattern {
            name: "ChordVisual".into(),
            kind: PatternKind::Notes { steps: chord_steps },
        })
        .unwrap();
        let chord_id = pattern_id_named(&app, "ChordVisual");
        app.apply(Action::SelectPattern { pattern: chord_id })
            .unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        app.note_voice = 1;
        app.set_edit_mode(true).unwrap();
        let fv_edit = app.frame_view(&snap, STATUS);
        assert_eq!(fv_edit.chrome.mode_kind, UiModeKind::Edit);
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

        app.set_edit_mode(false).unwrap();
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
            "Mode::Edit amber border and pill must visibly differ from Mode::Normal"
        );

        app.set_step_insert_mode().unwrap();
        let px_ins = render_checked(
            gpu,
            "pat-03-step-insert-dark.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );
        assert!(frame_diff_ratio(&px_pat_dark, &px_ins) > 0.001);
        app.press_keys(["Esc"]).unwrap();

        // 2. Values Pattern Deck: literal `VALUES` vs derived `DERIVED` pill
        app.apply(Action::CreatePattern {
            name: "SweepCurve".into(),
            kind: PatternKind::Values {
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
        let sweep_id = pattern_id_named(&app, "SweepCurve");
        app.apply(Action::SelectPattern { pattern: sweep_id })
            .unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        app.set_zoomed(true);
        let fv_val_lit = app.frame_view(&snap, STATUS);
        assert!(fv_val_lit.decks.iter().any(|d| matches!(
            &d.view,
            DeckView::Pattern(pv)
                if pv.editable_literal && matches!(pv.content, PatternContentView::Values { .. })
        )));
        let px_val_lit = render_checked(gpu, "pat-04-values-literal.png", &fv_val_lit, &dark, 0.20);

        app.apply(Action::CreatePattern {
            name: "ShiftedSweep".into(),
            kind: PatternKind::Shift {
                source: sweep_id,
                steps: 4,
            },
        })
        .unwrap();
        let shifted_id = pattern_id_named(&app, "ShiftedSweep");
        app.apply(Action::SelectPattern {
            pattern: shifted_id,
        })
        .unwrap();
        let fv_val_drv = app.frame_view(&snap, STATUS);
        assert!(fv_val_drv.decks.iter().any(|d| matches!(
            &d.view,
            DeckView::Pattern(pv)
                if !pv.editable_literal && matches!(pv.content, PatternContentView::Values { .. })
        )));
        let px_val_drv = render_checked(gpu, "pat-05-values-derived.png", &fv_val_drv, &dark, 0.20);
        assert!(frame_diff_ratio(&px_val_lit, &px_val_drv) > 0.002);
        app.set_zoomed(false);

        // 3. JAM mode electric violet HUD (Dark & Light)
        app.set_jam_mode(true);
        let fv_jam = app.frame_view(&snap, STATUS);
        assert_eq!(fv_jam.chrome.mode_kind, UiModeKind::Jam);
        let px_jam_dark = render_checked(gpu, "pat-06-jam-violet-dark.png", &fv_jam, &dark, 0.20);
        let px_jam_light =
            render_checked(gpu, "pat-07-jam-violet-light.png", &fv_jam, &light, 0.20);
        assert_ne!(px_jam_dark, px_jam_light);
        app.set_jam_mode(false);

        // 4. Song Properties modal: browse vs Edit sub-mode Scale update (Dark & Light)
        app.open_song_properties_view(SongPropRow::Title, false);
        assert!(matches!(
            app.frame_view(&snap, STATUS).overlay,
            Some(OverlayView::SongProperties(_))
        ));
        let scale_before = app.project().scale.clone();
        let px_sp_norm = render_checked(
            gpu,
            "ov-01-song-props-normal.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.15,
        );
        app.open_song_properties_view(SongPropRow::Scale, false);
        app.set_edit_mode(true).unwrap();
        let next_scale = cycle_scale(&scale_before, 1).intervals.to_vec();
        app.apply(Action::SetKey {
            root_midi: app.project().root_midi,
            scale: next_scale,
        })
        .unwrap();
        assert_ne!(
            app.project().scale,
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

        // 5. Mini-Notation Editor (`Mode::MiniEditor`): Valid (Dark & Light) vs Syntax Error
        app.apply(Action::SelectPattern { pattern: acid_id })
            .unwrap();
        app.open_deck(DeckKind::Pattern).unwrap();
        app.open_mini_editor_view().unwrap();
        let fv_mini_ok = app.frame_view(&snap, STATUS);
        assert!(matches!(
            fv_mini_ok.overlay,
            Some(OverlayView::MiniEditor(ref m)) if m.valid
        ));
        let px_mini_dark = render_checked(
            gpu,
            "ov-04-mini-editor-valid-dark.png",
            &fv_mini_ok,
            &dark,
            0.15,
        );
        let mut fv_mini_light = fv_mini_ok;
        fv_mini_light.chrome.theme = ThemeId::StudioLight;
        render_checked(
            gpu,
            "ov-05-mini-editor-valid-light.png",
            &fv_mini_light,
            &light,
            0.15,
        );
        app.press_keys([cadence_app::KeyStep::text(" [c5")])
            .unwrap();
        let fv_mini_err = app.frame_view(&snap, STATUS);
        assert!(matches!(
            fv_mini_err.overlay,
            Some(OverlayView::MiniEditor(ref m)) if !m.valid
        ));
        let px_mini_err = render_checked(
            gpu,
            "ov-06-mini-editor-error-dark.png",
            &fv_mini_err,
            &dark,
            0.15,
        );
        assert!(frame_diff_ratio(&px_mini_dark, &px_mini_err) > 0.01);

        // 6. Fuzzy Action Palette: empty, fuzzy filtered (Dark & Light), CMD passthrough
        app.open_palette_view("");
        let px_pal_empty = render_checked(
            gpu,
            "ov-07-palette-empty.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.15,
        );
        app.open_palette_view("song key");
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
        app.open_palette_view("bpm 136");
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

        // 7. Instrument Panel in `Mode::Edit` + ValueInput popover on Cutoff with live preview (Dark & Light)
        let inst_id = app.project().instruments[0].id;
        app.open_instrument(inst_id).unwrap();
        let cutoff_idx = app
            .control_descriptors()
            .iter()
            .position(|c| {
                matches!(
                    c.target,
                    ControlTarget::Param(ParamAddress::Module {
                        param: ModuleParam::Cutoff,
                        ..
                    })
                )
            })
            .expect("Cutoff control");
        app.select_control(cutoff_idx);
        app.set_edit_mode(true).unwrap();
        let fv_inst_edit = app.frame_view(&snap, STATUS);
        assert_eq!(fv_inst_edit.chrome.mode_kind, UiModeKind::Edit);
        render_checked(
            gpu,
            "edit-03-instrument-panel-dark.png",
            &fv_inst_edit,
            &dark,
            0.15,
        );
        app.press_keys([
            cadence_app::KeyStep::stroke("Enter"),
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
            UiModeKind::Edit
        );
        app.set_edit_mode(false).unwrap();

        // 8. Picker active searching vs committed filter + LiveTiming::Cycle Chrome pill
        let pat_id = app.project().patterns[0].id;
        app.press_keys([cadence_app::KeyStep::text("tQ/bar")])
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

        app.apply(Action::SetTiming {
            launch: Some(Boundary::Cycle { pattern: pat_id }),
            edits: Some(EditTiming::Launch),
            late_tolerance_steps: None,
        })
        .unwrap();
        assert_eq!(
            app.project().timing.launch,
            Boundary::Cycle { pattern: pat_id }
        );

        // 9. Pattern Derive 16-ops overlay (with Cycle pill active in Chrome)
        app.open_deck(DeckKind::Pattern).unwrap();
        app.press_keys([
            cadence_app::KeyStep::text("dDeriveTest"),
            cadence_app::KeyStep::stroke("Enter"),
            cadence_app::KeyStep::text("jjjjjj"),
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
        let mut take_app = App::new_with_library(Project::demo(), save_path, lib).unwrap();

        take_app
            .apply(Action::SetTakeArmed { armed: true })
            .unwrap();
        take_app.open_deck(DeckKind::Take).unwrap();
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

        take_app.apply(Action::Play { playing: true }).unwrap();
        take_app.apply(Action::Advance { steps: 16 }).unwrap();
        take_app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
        take_app.apply(Action::Advance { steps: 64 }).unwrap();
        take_app.open_deck(DeckKind::Take).unwrap();
        take_app.takes.visual_anchor = Some(1);
        take_app.takes.cursor_bar = 3;
        take_app.takes.mark_start = Some(1);
        take_app.takes.mark_end = Some(3);
        render_checked(
            gpu,
            "ov-17-take-rec-visual-mark.png",
            &take_app.frame_view(
                &AudioSnapshot {
                    playing: true,
                    absolute_step: take_app.transport_step(),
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
            .apply(Action::SetTakeArmed { armed: false })
            .unwrap();
        take_app.apply(Action::Stop).unwrap();
        take_app
            .apply(Action::CreateInstrument {
                name: "DrumBox".into(),
                sound: SoundChoice::Template(RackTemplate::Sampler),
                channel: None,
            })
            .unwrap();
        take_app.set_rack_panel_slot(1);
        take_app.select_control(0);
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
        let mut synth_patch = RackPatch::default_synth();
        for m in &mut synth_patch.zones[0].modules {
            if let ModuleKind::Filter(f) = &mut m.kind {
                f.cutoff_hz = 1850.0;
            }
        }
        InstrumentPreset::new("Acid Lead", Some("Lead".into()), synth_patch)
            .save(&presets_dir.path().join("acid-lead.preset.json"))
            .unwrap();

        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        io.set_presets(PresetCatalog::from_roots(&[presets_dir
            .path()
            .to_path_buf()]));
        io.set_home_dir("/virtual/home");
        io.insert_file(
            "/virtual/studio/session.json",
            b"{\"title\":\"Afterglow\",\"bpm\":128.0,\"bars\":16,\"instruments\":[],\"patterns\":[]}",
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
        app.reload_presets();
        app.config.recent_projects = vec!["/virtual/studio/session.json".into()];
        let snap = build_snapshot(app.project(), 24);

        app.open_file_hub(FileHubTab::Quick);
        render_checked(
            gpu,
            "ov-19-filehub-quick.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );

        app.open_file_hub(FileHubTab::Browse);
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

        app.open_file_hub(FileHubTab::Import);
        render_checked(
            gpu,
            "ov-23-filehub-import-presets.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );

        app.open_file_hub(FileHubTab::Export);
        app.press_keys(["e", "l", "Esc"]).unwrap();
        app.record_export_summary(ExportSummary {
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
        app.config.sample_dirs = vec!["/Users/studio/Samples/Drums".into()];
        app.config.preset_dirs = vec!["/Users/studio/Presets/Analog".into()];
        app.open_settings_view();
        app.settings_ui.cursor = 2;
        let fv_set = app.frame_view(&snap, STATUS);
        assert!(matches!(fv_set.overlay, Some(OverlayView::Settings(_))));
        render_checked(gpu, "ov-25-settings-dark.png", &fv_set, &dark, 0.20);
        render_checked(gpu, "ov-26-settings-light.png", &fv_set, &light, 0.20);

        app.settings_ui.cursor = 15;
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
            "n", "p", "Enter", "Enter", "Enter", "Enter", "Enter", "Enter", "Enter",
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
        take_app.open_palette_view("Inspect Sample Assets & Readiness");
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
            app.open_help_view(Some(tab), 0);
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
        app.open_help_view(Some(HelpTab::All), 0);
        let px_all_top = render_checked(
            gpu,
            "ov-30-help-all-top.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.25,
        );
        app.open_help_view(Some(HelpTab::All), 30);
        let px_all_scrolled = render_checked(
            gpu,
            "ov-31-help-all-scrolled.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.25,
        );
        assert_ne!(px_all_top, px_all_scrolled);

        // `Navigate` tab (Dark & Light)
        app.open_help_view(Some(HelpTab::Navigate), 0);
        let fv_nav = app.frame_view(&snap, STATUS);
        let px_nav_dark = render_checked(gpu, "ov-32-help-navigate-dark.png", &fv_nav, &dark, 0.25);
        let px_nav_light =
            render_checked(gpu, "ov-33-help-navigate-light.png", &fv_nav, &light, 0.25);
        assert_ne!(px_nav_dark, px_nav_light);

        // `Sound & FX` tab at `1100×720` (Dark & Light via HeadlessGpu::resize)
        app.open_help_view(Some(HelpTab::SoundFx), 0);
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
fn gpu_renders_part_chain_rows_and_the_add_transform_form() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();

        let mut app =
            App::new_in_memory(Project::empty(), PathBuf::from("part_chain.json")).unwrap();
        app.apply(Action::PlacedPart {
            name: "Ghost".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            notes: degree_steps(&[Some(0), None, None, None]),
            start_step: 0,
            length_steps: None,
            transpose: None,
            velocity_scale: None,
        })
        .unwrap();
        app.apply(Action::PlacedPart {
            name: "Hats".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            notes: degree_steps(&[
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
            length_steps: None,
            transpose: None,
            velocity_scale: None,
        })
        .unwrap();
        let ghost_id = part_id_named(&app, "Ghost");
        let hats_id = part_id_named(&app, "Hats");
        app.apply(Action::Wrap {
            site: ChainSite::Part(hats_id),
            kind: PatternKind::TimeScale {
                source: 0,
                num: 3,
                den: 1,
            },
            name: None,
        })
        .unwrap();
        let time_scale_id = pattern_id_named(&app, "Hats motif time scale");
        app.apply(Action::UpdatePart {
            part: ghost_id,
            pattern: Some(time_scale_id),
            instrument: None,
            transpose: None,
            velocity_scale: None,
        })
        .unwrap();
        app.apply(Action::Wrap {
            site: ChainSite::Part(hats_id),
            kind: PatternKind::Chance {
                source: 0,
                probability: 0.30,
                seed: 1,
            },
            name: None,
        })
        .unwrap();
        let snap = build_snapshot(app.project(), 4);

        // 1. Part deck: the chain under the part, source first, with the cursor on a transform.
        app.open_part(hats_id).unwrap();
        let chain_idx = app
            .control_descriptors()
            .iter()
            .rposition(|c| matches!(c.target, ControlTarget::Chain { .. }))
            .expect("chain transform row");
        app.select_control(chain_idx);
        let fv_chain = app.frame_view(&snap, STATUS);
        let rows: Vec<_> = app
            .control_descriptors()
            .into_iter()
            .filter(|c| matches!(c.target, ControlTarget::Chain { .. }))
            .map(|c| c.display)
            .collect();
        assert_eq!(
            rows,
            ["Notes", "Time scale ×3 · 2 readers", "Chance 30%"],
            "the chain lists the source first and counts readers of a shared transform"
        );
        let px_chain = render_checked(gpu, "part-01-chain-dark.png", &fv_chain, &dark, 0.10);
        render_checked(gpu, "part-02-chain-light.png", &fv_chain, &light, 0.10);

        // 2. `d` opens the transform form with no name and no main input to fill in.
        app.press_keys(["d"]).unwrap();
        let fv_form = app.frame_view(&snap, STATUS);
        assert!(matches!(
            fv_form.overlay,
            Some(OverlayView::Authoring(ref draft)) if draft.title.starts_with("ADD TRANSFORM · Hats")
        ));
        let px_form = render_checked(gpu, "part-03-add-transform-form.png", &fv_form, &dark, 0.15);
        assert!(frame_diff_ratio(&px_chain, &px_form) > 0.01);
    });
}
