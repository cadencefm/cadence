//! Integration tests for Earned-Split floating Sheets, `Song Properties`,
//! `UserConfig` typography/scale hot-apply, Title-priority Action Palette ranking,
//! zero-ellipsis Help & pluralization, 5-tab keyboard-native `FileHub`, synthetic
//! Factory Sub-Graph Presets + `LIVE PREVIEW`, and `Save & Continue [s]` dirty confirm.

use cadence_app::host_io::factory_subgraph_presets;
use cadence_app::modal::SAVE_AND_CONTINUE_LABEL;
use cadence_app::router::sheet_exec::{
    confirm_save_and_continue, open_file_hub_sheet, open_song_properties_sheet,
};
use cadence_app::sheet::{
    catalogs::{
        FILE_HUB_TABS, FILE_HUB_TAB_BROWSE, FILE_HUB_TAB_IMPORT, FILE_HUB_TAB_RECENT,
        FILE_HUB_TAB_SAVE_EXPORT, FILE_HUB_TAB_SESSION,
    },
    pluralize, score_filter_item, FilterItem, FilterItemPayload, FormFieldId, SheetLayout,
};
use cadence_app::view::{AudioTelemetry, SheetBodyView, SheetPreviewView};
use cadence_app::{
    Action, App, AssetRootKind, ConfirmAction, ConfirmDialog, CoreHostIo, HostCommand, HostIo,
    KeyCode, KeyEvent, KeyModifiers, KeySequence, KeyStep, MemoryHostIo, SheetBody, SheetKind,
};
use cadence_core::config::{
    FontFamily, ThemeId, TopBarMeterMode, UserConfig, UI_SCALE_MAX, UI_SCALE_MIN,
};
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::eval::{compile_audition_plan, compile_graph_project_with_live};
use cadence_core::graph::{
    serialize_project_json, MacroSpec, NodeBody, ParamTarget, Project, SectionSpec,
};
use cadence_core::music::{EndRule, TimeSignature};
use cadence_core::sampler::{SampleData, SampleMetadata, PEAK_BINS};
use cadence_core::take::{Take, TakeChange, TakeEvent, TakeHeader};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn press_steps(app: &mut App, strokes: &[&str]) {
    let seq = KeySequence::from_steps(strokes.iter().copied()).expect("valid key sequence");
    app.handle_key_sequence(&seq);
}

fn make_synthetic_sample(name: &str, path: &str) -> Arc<SampleData> {
    let mono: Vec<f32> = (0..256).map(|i| ((i as f32) * 0.12).sin() * 0.45).collect();
    let frames = mono.len();
    let peaks = compute_waveform_peaks_window(&mono, None, 0, frames, PEAK_BINS).into_boxed_slice();
    Arc::new(SampleData {
        path_label: name.to_string(),
        resolved_path: PathBuf::from(path),
        name: name.to_string(),
        sample_rate: 48_000,
        channels: 1,
        frames,
        left: mono.into_boxed_slice(),
        right: None,
        peaks,
        meta: SampleMetadata::default(),
    })
}

#[test]
fn earned_split_layout_tab_bar_visibility_and_unified_tab_cycling() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::with_host_io(io);
    let tel = AudioTelemetry::default();

    // 1. Settings: Tab 0 (Theme & UI) = SinglePane, Tab 1 (Audio) = SplitPane,
    //    Tab 2 (MIDI) = SplitPane, Tab 3 (Defaults) = SinglePane; Tab / Shift+Tab / 1..4 cycle cleanly.
    press_steps(&mut app, &["g", ","]);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SinglePane);
    assert!(app.sheet().unwrap().show_tab_bar());
    assert_eq!(app.workspace_view(&tel).sheet.unwrap().tabs.len(), 4);

    press_steps(&mut app, &["Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 1);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SplitPane);
    assert!(matches!(
        app.workspace_view(&tel).sheet.unwrap().preview,
        SheetPreviewView::AudioDiag(_)
    ));

    press_steps(&mut app, &["Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 2);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SplitPane);
    assert!(matches!(
        app.workspace_view(&tel).sheet.unwrap().preview,
        SheetPreviewView::MidiMonitor(_)
    ));

    press_steps(&mut app, &["Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 3);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SinglePane);

    // Shift+Tab cycles backward and raw Shift+Tab KeyEvent works identically.
    press_steps(&mut app, &["Shift+Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 2);
    app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::SHIFT));
    assert_eq!(app.sheet().unwrap().active_tab, 1);
    press_steps(&mut app, &["4"]);
    assert_eq!(app.sheet().unwrap().active_tab, 3);
    press_steps(&mut app, &["1"]);
    assert_eq!(app.sheet().unwrap().active_tab, 0);
    press_steps(&mut app, &["Esc"]);

    // 2. Devices: SplitPane on both tabs, Tab / Shift+Tab cycles 0 <-> 1.
    press_steps(&mut app, &["g", "d"]);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SplitPane);
    assert!(app.sheet().unwrap().show_tab_bar());
    press_steps(&mut app, &["Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 1);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SplitPane);
    press_steps(&mut app, &["Shift+Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 0);
    press_steps(&mut app, &["Esc"]);

    // 3. Browser: SplitPane on both tabs, Tab / Shift+Tab cycles Samples <-> Sub-Graph Presets.
    press_steps(&mut app, &["g", "s"]);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SplitPane);
    assert!(app.sheet().unwrap().show_tab_bar());
    assert_eq!(app.sheet().unwrap().active_tab, 0);
    press_steps(&mut app, &["Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 1);
    press_steps(&mut app, &["Shift+Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 0);
    press_steps(&mut app, &["Esc"]);

    // 4. FileHub: SplitPane across all 5 tabs, Tab / Shift+Tab / 1..5 cycle cleanly,
    //    and `show_audition_badge` is strictly false (unlike Browser).
    press_steps(&mut app, &["g", "o"]);
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::FileHub));
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SplitPane);
    assert!(app.sheet().unwrap().show_tab_bar());
    assert_eq!(app.sheet().unwrap().tabs.len(), 5);
    assert!(matches!(
        app.workspace_view(&tel).sheet.unwrap().body,
        SheetBodyView::FilterList {
            show_audition_badge: false,
            ..
        }
    ));
    for expected in 1..5 {
        press_steps(&mut app, &["Tab"]);
        assert_eq!(app.sheet().unwrap().active_tab, expected);
        assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SplitPane);
    }
    press_steps(&mut app, &["Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 0);
    press_steps(&mut app, &["Shift+Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 4);
    press_steps(&mut app, &["2"]);
    assert_eq!(app.sheet().unwrap().active_tab, 1);
    press_steps(&mut app, &["Esc"]);

    // 5. Help: SinglePane, Tab / Shift+Tab / 1..8 cycle all 8 category tabs cleanly.
    press_steps(&mut app, &["?"]);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SinglePane);
    assert_eq!(app.sheet().unwrap().active_tab, 0);
    press_steps(&mut app, &["Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 1);
    press_steps(&mut app, &["Shift+Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 0);
    press_steps(&mut app, &["Shift+Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 7);
    press_steps(&mut app, &["3"]);
    assert_eq!(app.sheet().unwrap().active_tab, 2);
    press_steps(&mut app, &["Esc"]);

    // 6. Single-tab sheets hide tab bar cleanly (`tabs.is_empty()` and `show_tab_bar() == false`).
    open_song_properties_sheet(&mut app);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SinglePane);
    assert!(!app.sheet().unwrap().show_tab_bar());
    assert!(app.workspace_view(&tel).sheet.unwrap().tabs.is_empty());
    press_steps(&mut app, &["Esc"]);

    press_steps(&mut app, &[":"]);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SinglePane);
    assert!(!app.sheet().unwrap().show_tab_bar());
    assert!(app.workspace_view(&tel).sheet.unwrap().tabs.is_empty());
    press_steps(&mut app, &["Esc"]);

    press_steps(&mut app, &["g", "t"]);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SplitPane);
    assert!(!app.sheet().unwrap().show_tab_bar());
    assert!(app.workspace_view(&tel).sheet.unwrap().tabs.is_empty());
    press_steps(&mut app, &["Esc"]);
}

#[test]
fn settings_theme_ui_typography_scale_and_defaults_note_format_and_multi_row_dirs() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::with_host_io(io.clone());

    press_steps(&mut app, &["g", ","]);
    let SheetBody::TaggedForm { rows, .. } = &app.sheet().unwrap().body else {
        panic!("expected TaggedForm for Settings Theme & UI");
    };
    let field_ids: Vec<FormFieldId> = rows.iter().map(|r| r.field).collect();
    assert_eq!(
        field_ids,
        vec![
            FormFieldId::Theme,
            FormFieldId::UiScale,
            FormFieldId::FontFamily,
            FormFieldId::ShowTopBarCpu,
            FormFieldId::TopBarMeter,
            FormFieldId::ShowKeyHints,
        ]
    );

    // Hot-apply Theme -> MidnightNeon, UI Scale -> 110%, Font -> IntelOneMono,
    // Top Bar CPU -> Off, Top Bar Meter -> Always, Key Hints -> Off.
    press_steps(&mut app, &["t", "l"]);
    assert_eq!(app.config().theme, ThemeId::MidnightNeon);

    press_steps(&mut app, &["s", "l", "l"]);
    assert!((app.config().ui_scale - 1.10).abs() < 1e-4);

    // Step UI Scale to lower and upper bounds to verify clamping within [UI_SCALE_MIN, UI_SCALE_MAX].
    for _ in 0..20 {
        press_steps(&mut app, &["h"]);
    }
    assert!((app.config().ui_scale - UI_SCALE_MIN).abs() < 1e-4);
    for _ in 0..25 {
        press_steps(&mut app, &["l"]);
    }
    assert!((app.config().ui_scale - UI_SCALE_MAX).abs() < 1e-4);
    // Enter resets continuous scale bar to default (100%).
    press_steps(&mut app, &["Enter"]);
    assert!((app.config().ui_scale - 1.0).abs() < 1e-4);

    press_steps(&mut app, &["f", "l"]);
    assert_eq!(app.config().font_family, FontFamily::JetBrainsMono);

    press_steps(&mut app, &["c", "Enter"]);
    assert!(!app.config().show_top_bar_cpu);

    press_steps(&mut app, &["m", "l"]);
    assert_eq!(app.config().top_bar_meter, TopBarMeterMode::Always);

    press_steps(&mut app, &["i", "Enter"]);
    assert!(!app.config().show_key_hints);

    let saved = io.saved_config().expect("settings persisted via HostIo");
    assert_eq!(saved.theme, ThemeId::MidnightNeon);
    assert_eq!(saved.font_family, FontFamily::JetBrainsMono);
    assert!((saved.ui_scale - 1.0).abs() < 1e-4);
    assert!(!saved.show_top_bar_cpu);
    assert_eq!(saved.top_bar_meter, TopBarMeterMode::Always);
    assert!(!saved.show_key_hints);

    // Switch to Settings [4] Defaults: verify MIDI root formats as `D4 (62)`.
    press_steps(&mut app, &["4"]);
    let root_label = match &app.sheet().unwrap().body {
        SheetBody::TaggedForm { rows, .. } => rows
            .iter()
            .find(|r| r.field == FormFieldId::DefaultRootMidi)
            .expect("DefaultRootMidi row")
            .value_label(),
        _ => panic!("expected TaggedForm"),
    };
    assert_eq!(root_label, "D4 (62)");

    // Nudging root up 1 semitone formats using `cadence_core::music::note_name` (`E♭4 (63)`).
    press_steps(&mut app, &["r", "l"]);
    let nudged_root_label = match &app.sheet().unwrap().body {
        SheetBody::TaggedForm { rows, .. } => rows
            .iter()
            .find(|r| r.field == FormFieldId::DefaultRootMidi)
            .expect("DefaultRootMidi row")
            .value_label(),
        _ => panic!("expected TaggedForm"),
    };
    assert_eq!(
        nudged_root_label,
        format!("{} (63)", cadence_core::music::note_name(63))
    );

    // Add multiple Sample Dirs and Preset Dirs, verify individual multi-row entries appear,
    // edit one row inline, and delete another row with `x`.
    press_steps(&mut app, &["d", "Enter"]);
    app.handle_key_sequence(
        &KeySequence::from_steps([
            KeyStep::text("~/Drums, /studio/synths"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap(),
    );
    press_steps(&mut app, &["p", "Enter"]);
    app.handle_key_sequence(
        &KeySequence::from_steps([
            KeyStep::text("~/PresetsA, ~/PresetsB"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap(),
    );
    let SheetBody::TaggedForm { rows, .. } = &app.sheet().unwrap().body else {
        panic!("expected TaggedForm");
    };
    let sample_item_rows: Vec<_> = rows
        .iter()
        .filter(|r| matches!(r.field, FormFieldId::SampleDirItem(_)))
        .collect();
    let preset_item_rows: Vec<_> = rows
        .iter()
        .filter(|r| matches!(r.field, FormFieldId::PresetDirItem(_)))
        .collect();
    assert_eq!(sample_item_rows.len(), 2);
    assert_eq!(sample_item_rows[0].value_label(), "~/Drums");
    assert_eq!(sample_item_rows[1].value_label(), "/studio/synths");
    assert_eq!(preset_item_rows.len(), 2);
    assert_eq!(preset_item_rows[0].value_label(), "~/PresetsA");
    assert_eq!(preset_item_rows[1].value_label(), "~/PresetsB");

    // Walk to Sample Dir 1 (`d` -> `j`), edit inline (`Enter`, `Ctrl+u`, new path, `Enter`).
    press_steps(&mut app, &["d", "j", "Enter", "Ctrl+u"]);
    app.handle_key_sequence(
        &KeySequence::from_steps([KeyStep::text("/studio/drums"), KeyStep::stroke("Enter")])
            .unwrap(),
    );
    assert_eq!(
        app.config().sample_dirs,
        vec!["/studio/drums".to_string(), "/studio/synths".to_string()]
    );

    // Move down to Sample Dir 2 and press `x` to delete it cleanly.
    press_steps(&mut app, &["j", "x"]);
    assert_eq!(app.config().sample_dirs, vec!["/studio/drums".to_string()]);
    assert_eq!(
        io.saved_config().unwrap().sample_dirs,
        vec!["/studio/drums".to_string()]
    );
    press_steps(&mut app, &["Esc"]);
}

#[test]
fn song_properties_single_pane_form_hot_applies_all_project_metadata() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Original Song");
    let sec_a = proj.start_section;
    let sec_b = proj
        .graph
        .insert_node("Chorus", NodeBody::Section(SectionSpec::default()))
        .unwrap();
    let mut app = App::from_project(proj, io);

    // Can open Song Properties directly from Action Palette (`:`).
    app.handle_key_sequence(
        &KeySequence::from_steps([
            KeyStep::stroke(":"),
            KeyStep::text("Song Properties"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap(),
    );
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::SongProperties));
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SinglePane);
    assert!(!app.sheet().unwrap().show_tab_bar());

    // Verify all 8 Song Properties rows and MIDI root formatting (`C4 (60)`).
    let SheetBody::TaggedForm { rows, .. } = &app.sheet().unwrap().body else {
        panic!("expected TaggedForm for SongProperties");
    };
    let fields: Vec<FormFieldId> = rows.iter().map(|r| r.field).collect();
    assert_eq!(
        fields,
        vec![
            FormFieldId::SongTitle,
            FormFieldId::SongTempo,
            FormFieldId::SongTimeSignature,
            FormFieldId::SongKeyRoot,
            FormFieldId::SongScale,
            FormFieldId::SongSwing,
            FormFieldId::SongEndRule,
            FormFieldId::SongStartSection,
        ]
    );
    assert_eq!(rows[3].value_label(), "C4 (60)");

    // 1. Title (`t` -> `Enter` -> `Ctrl+u` -> `"Night Drive"` -> `Enter`)
    press_steps(&mut app, &["t", "Enter", "Ctrl+u"]);
    app.handle_key_sequence(
        &KeySequence::from_steps([KeyStep::text("Night Drive"), KeyStep::stroke("Enter")]).unwrap(),
    );
    assert_eq!(app.project().meta.title, "Night Drive");

    // 2. Tempo (`b` -> `l` x 4 -> 124 BPM)
    press_steps(&mut app, &["b", "l", "l", "l", "l"]);
    assert!((app.project().meta.bpm - 124.0).abs() < 1e-6);

    // 3. Time Signature (`m` -> `l` -> 5/4 from 4/4)
    press_steps(&mut app, &["m", "l"]);
    assert_eq!(
        app.project().meta.time_signature,
        TimeSignature::new(5, 4).unwrap()
    );

    // 4. Key Root (`r` -> `l`, `l` -> D4 = MIDI 62)
    press_steps(&mut app, &["r", "l", "l"]);
    assert_eq!(app.project().meta.scale.root_midi, 62);
    if let SheetBody::TaggedForm { rows, .. } = &app.sheet().unwrap().body {
        assert_eq!(rows[3].value_label(), "D4 (62)");
    }

    // 5. Scale (`s` -> `l` -> Dorian from Minor)
    press_steps(&mut app, &["s", "l"]);
    assert_eq!(app.project().meta.scale.id(), "dorian");
    assert_eq!(app.project().meta.scale.root_midi, 62);

    // 6. Swing (`w` -> `l` x 12 -> 12% = 0.12)
    for _ in 0..12 {
        press_steps(&mut app, &["w", "l"]);
    }
    assert!((app.project().meta.swing - 0.12).abs() < 1e-4);

    // 7. End Rule (`e` -> `l` -> Stop, `l` -> Continue)
    press_steps(&mut app, &["e", "l"]);
    assert_eq!(app.project().meta.end_rule, EndRule::Stop);
    press_steps(&mut app, &["l"]);
    assert_eq!(app.project().meta.end_rule, EndRule::Continue);

    // 8. Start Section (`n` -> `l` -> Chorus)
    assert_eq!(app.project().start_section, sec_a);
    press_steps(&mut app, &["n", "l"]);
    assert_eq!(app.project().start_section, sec_b);

    // Verify Undo cleanly rolls back the last Song Properties action (`Start Section`).
    assert!(app.dirty());
    press_steps(&mut app, &["Esc"]);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().start_section, sec_a);
}

#[test]
fn title_priority_fuzzy_ranking_ranks_filter_first_and_help_is_untruncated() {
    // 1. Direct unit verification of Title-priority score tiers.
    let mk = |title: &str, subtitle: &str, badge: &str| FilterItem {
        title: title.into(),
        subtitle: subtitle.into(),
        badge: badge.into(),
        root: None,
        category: None,
        payload: FilterItemPayload::OpenSongProperties,
    };
    let s_exact = score_filter_item("filter", &mk("Filter", "desc", "")).unwrap();
    let s_prefix = score_filter_item("filter", &mk("Filter Cutoff", "desc", "")).unwrap();
    let s_word = score_filter_item("filter", &mk("New Filter Node", "desc", "")).unwrap();
    let s_substr = score_filter_item("filter", &mk("Prefilter Stage", "desc", "")).unwrap();
    let s_subseq = score_filter_item("filter", &mk("Fast In-Line Tweak Rig", "desc", "")).unwrap();
    let s_badge = score_filter_item("filter", &mk("Unrelated Action", "desc", "filter")).unwrap();
    let s_sub_word =
        score_filter_item("filter", &mk("Open Browser", "Type to filter entries", "")).unwrap();
    let s_sub_substr =
        score_filter_item("filter", &mk("Open Browser", "prefiltered list", "")).unwrap();

    assert!(s_exact > s_prefix);
    assert!(s_prefix > s_word);
    assert!(s_word > s_substr);
    assert!(s_substr > s_subseq);
    assert!(s_subseq > s_badge);
    assert!(s_badge > s_sub_word);
    assert!(s_sub_word > s_sub_substr);

    // 2. End-to-end Action Palette (`:`): typing `"filter"` ranks `"New Filter Node"` #1
    //    and pressing `Enter` creates a `NodeBody::Filter` node!
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::with_host_io(io);
    app.handle_key_sequence(
        &KeySequence::from_steps([KeyStep::stroke(":"), KeyStep::text("filter")]).unwrap(),
    );
    let top_item = app
        .sheet()
        .unwrap()
        .selected_filter_item()
        .expect("top match for 'filter'");
    assert_eq!(
        top_item.title, "New Filter Node",
        "Title-priority fuzzy ranking must rank Filter creation #1 for query 'filter'"
    );
    let create_out = app.handle_key_sequence(&KeySequence::from_steps(["Enter"]).unwrap());
    let created_id = create_out
        .created_node
        .expect("Enter on top 'filter' result created Filter node");
    assert!(matches!(
        app.project().graph.node(created_id).map(|n| &n.body),
        Some(NodeBody::Filter(_))
    ));

    // 3. `?` Help entries carry complete untruncated summaries (zero pre-ellipsizing).
    press_steps(&mut app, &["?"]);
    let help_specs = cadence_app::commands::help_entries();
    let SheetBody::FilterList { all_items, .. } = &app.sheet().unwrap().body else {
        panic!("expected FilterList for Help");
    };
    assert_eq!(all_items.len(), help_specs.len());
    for (item, spec) in all_items.iter().zip(help_specs.iter()) {
        assert_eq!(item.title, spec.title);
        assert_eq!(
            item.subtitle, spec.summary,
            "Help entry summary must stay completely untruncated"
        );
        assert!(
            !item.subtitle.ends_with("...") && !item.subtitle.ends_with('…'),
            "Help entry must not be pre-ellipsized: {}",
            item.subtitle
        );
    }
    press_steps(&mut app, &["Esc"]);

    // 4. Pluralization SPOT helper invariants.
    assert_eq!(pluralize(0, "macro", "macros"), "0 macros");
    assert_eq!(pluralize(1, "macro", "macros"), "1 macro");
    assert_eq!(pluralize(2, "macro", "macros"), "2 macros");
    assert_eq!(
        pluralize(1, "active generator", "active generators"),
        "1 active generator"
    );
    assert_eq!(
        pluralize(3, "active generator", "active generators"),
        "3 active generators"
    );
    assert_eq!(pluralize(1, "bar", "bars"), "1 bar");
    assert_eq!(pluralize(4, "bar", "bars"), "4 bars");
    assert_eq!(pluralize(1, "voice", "voices"), "1 voice");
    assert_eq!(pluralize(8, "voice", "voices"), "8 voices");
    assert_eq!(pluralize(1, "node", "nodes"), "1 node");
    assert_eq!(pluralize(5, "node", "nodes"), "5 nodes");
}

#[test]
fn five_tab_keyboard_native_file_hub_browse_save_import_and_session() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));

    // Build synthetic workspace tree strictly in `MemoryHostIo` (zero disk / zero `./samples/`).
    let song_a = Project::new("Ambient Drift");
    let song_b = Project::new("Bundle Jam");
    let song_ext = {
        let mut p = Project::new("Acid Import");
        p.meta.bpm = 136.0;
        p
    };
    io.insert_file(
        "/virtual/root_song.cadence",
        serialize_project_json(&song_a).unwrap(),
    );
    io.insert_file("/virtual/config.json", b"{}");
    io.insert_file("/virtual/filter_grooves.json", b"[]");
    io.insert_file(
        "/virtual/projects/ambient/drift.cadence",
        serialize_project_json(&song_a).unwrap(),
    );
    io.insert_file(
        "/virtual/projects/live_set.cadpkg/project.json",
        serialize_project_json(&song_b).unwrap(),
    );
    io.insert_sample(
        "/virtual/projects/live_set.cadpkg/samples/kick.wav",
        make_synthetic_sample(
            "kick.wav",
            "/virtual/projects/live_set.cadpkg/samples/kick.wav",
        ),
    );
    io.insert_external_fixture("/virtual/projects/acid.rbs", song_ext);

    let mut take_proj = Project::new("Session Take");
    let mac = take_proj
        .graph
        .insert_node("Macro 1", NodeBody::Macro(MacroSpec::default()))
        .unwrap();
    let sample_take = Take {
        header: TakeHeader::new(&take_proj, 0),
        events: vec![TakeEvent {
            at: 4,
            label: "set_param".into(),
            change: TakeChange::Param {
                target: ParamTarget::node(mac, MacroSpec::PARAM_VALUE),
                norm: 0.75,
            },
        }],
        end_step: 16,
    };
    io.insert_take("/virtual/takes/take-0001.take.jsonl", &sample_take);

    let mut cfg = UserConfig::default();
    cfg.record_recent_project_canonical(PathBuf::from("/virtual/root_song.cadence"));
    let mut app = App::from_project_with_config(Project::new("Active Session"), cfg, io);
    let tel = AudioTelemetry::default();

    // Open 5-Tab FileHub on Tab [1] Recent / Workspace.
    open_file_hub_sheet(&mut app, FILE_HUB_TAB_RECENT);
    assert_eq!(app.sheet().unwrap().tabs, FILE_HUB_TABS);
    assert_eq!(app.sheet().unwrap().layout(), SheetLayout::SplitPane);
    let recent_titles: Vec<String> = app
        .sheet()
        .unwrap()
        .filtered_items()
        .into_iter()
        .map(|i| i.title.clone())
        .collect();
    assert!(
        recent_titles.contains(&"root_song.cadence".to_string()),
        "Tab 1 must include recent/workspace projects, got {recent_titles:?}"
    );
    assert!(
        !recent_titles.contains(&"config.json".to_string())
            && !recent_titles.contains(&"filter_grooves.json".to_string()),
        "Tab 1 must exclude non-project config/groove JSON files"
    );
    assert_eq!(
        recent_titles
            .iter()
            .filter(|t| t.as_str() == "root_song.cadence")
            .count(),
        1,
        "Workspace discovery must deduplicate entries already listed in recents"
    );

    // Tab [2] Browse Folder: strictly driven by HostIo::read_dir.
    press_steps(&mut app, &["2"]);
    assert_eq!(app.sheet().unwrap().active_tab, FILE_HUB_TAB_BROWSE);
    assert_eq!(app.sheet().unwrap().browse_dir, Path::new("/virtual"));

    // Filter to `projects/` and press Enter to descend into `/virtual/projects`.
    app.handle_key_sequence(
        &KeySequence::from_steps([
            KeyStep::stroke("/"),
            KeyStep::text("projects"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap(),
    );
    assert_eq!(
        app.sheet().unwrap().browse_dir,
        Path::new("/virtual/projects")
    );
    let proj_items: Vec<(String, String)> = app
        .sheet()
        .unwrap()
        .filtered_items()
        .into_iter()
        .map(|i| (i.title.clone(), i.badge.clone()))
        .collect();
    assert!(proj_items.contains(&("..".into(), "UP".into())));
    assert!(proj_items.contains(&("ambient/".into(), "DIR".into())));
    assert!(proj_items.contains(&("live_set.cadpkg".into(), "BUNDLE".into())));
    assert!(proj_items.contains(&("acid.rbs".into(), "IMPORT".into())));

    // Check right-pane directory metadata preview uses pluralization cleanly.
    if let SheetPreviewView::HelpDoc(doc) = &app.workspace_view(&tel).sheet.unwrap().preview {
        assert!(
            doc.summary.contains("folder") && doc.summary.contains("project"),
            "Expected directory metadata preview summary, got: {}",
            doc.summary
        );
    } else {
        panic!("expected HelpDoc metadata preview for FileHub directory");
    }

    // Descend into `ambient/` via filter + Enter, then ascend with `Backspace`.
    app.handle_key_sequence(
        &KeySequence::from_steps([
            KeyStep::stroke("/"),
            KeyStep::text("ambient"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap(),
    );
    assert_eq!(
        app.sheet().unwrap().browse_dir,
        Path::new("/virtual/projects/ambient")
    );
    press_steps(&mut app, &["Backspace"]);
    assert_eq!(
        app.sheet().unwrap().browse_dir,
        Path::new("/virtual/projects")
    );

    // `[F]` triggers opt-in native OS Finder dialog (`HostCommand::PromptOpenProject`).
    let finder_out = app.handle_key_sequence(&KeySequence::from_steps(["F"]).unwrap());
    assert!(finder_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::PromptOpenProject)));

    // Re-open Tab [2] at `/virtual/projects` and load `live_set.cadpkg` bundle via Enter!
    open_file_hub_sheet(&mut app, FILE_HUB_TAB_BROWSE);
    app.handle_key_sequence(
        &KeySequence::from_steps([
            KeyStep::stroke("/"),
            KeyStep::text("projects"),
            KeyStep::stroke("Enter"),
            KeyStep::stroke("/"),
            KeyStep::text("live_set"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap(),
    );
    assert_eq!(app.project().meta.title, "Bundle Jam");

    // Tab [3] Save / Export: Save, Save As, Portable Bundle, Export Mix WAV, Export Stems WAV.
    open_file_hub_sheet(&mut app, FILE_HUB_TAB_SAVE_EXPORT);
    assert_eq!(app.sheet().unwrap().active_tab, FILE_HUB_TAB_SAVE_EXPORT);
    let save_titles: Vec<String> = app
        .sheet()
        .unwrap()
        .filtered_items()
        .into_iter()
        .map(|i| i.title.clone())
        .collect();
    assert!(save_titles.iter().any(|t| t == "Save Project"));
    assert!(save_titles.iter().any(|t| t == "Save Project As"));
    assert!(save_titles.iter().any(|t| t.contains("Portable Bundle")));
    assert!(save_titles.iter().any(|t| t == "Export Mix WAV"));
    assert!(save_titles.iter().any(|t| t == "Export Stems WAV"));
    let stems_out = app.handle_key_sequence(
        &KeySequence::from_steps([
            KeyStep::stroke("/"),
            KeyStep::text("Stems"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap(),
    );
    assert!(stems_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::PromptExportWav { stems: true })));

    // Tab [4] Import: opens directly in `/virtual/projects` (parent of the loaded `.cadpkg` bundle),
    // lists `acid.rbs`, `[F]` emits PromptImportExternal, and Enter imports cleanly!
    open_file_hub_sheet(&mut app, FILE_HUB_TAB_IMPORT);
    assert_eq!(
        app.sheet().unwrap().browse_dir,
        Path::new("/virtual/projects")
    );
    let import_titles: Vec<String> = app
        .sheet()
        .unwrap()
        .filtered_items()
        .into_iter()
        .map(|i| i.title.clone())
        .collect();
    assert!(import_titles.contains(&"acid.rbs".to_string()));
    let import_finder_out = app.handle_key_sequence(&KeySequence::from_steps(["F"]).unwrap());
    assert!(import_finder_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::PromptImportExternal)));

    open_file_hub_sheet(&mut app, FILE_HUB_TAB_IMPORT);
    app.handle_key_sequence(
        &KeySequence::from_steps([
            KeyStep::stroke("/"),
            KeyStep::text("acid"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap(),
    );
    assert_eq!(app.project().meta.title, "Acid Import");
    assert!((app.project().meta.bpm - 136.0).abs() < 1e-6);

    // Tab [5] Session / Takes: verifies pluralized subtitle ("1 bar", "1 event"),
    // `TakeJournalCard` preview on selected take, and `Open Take Journal` transition.
    open_file_hub_sheet(&mut app, FILE_HUB_TAB_SESSION);
    let session_items = app.sheet().unwrap().filtered_items();
    let take_item = session_items
        .iter()
        .find(|i| matches!(i.payload, FilterItemPayload::TakeEntry(_)))
        .expect("discovered take in FileHub Tab 5");
    assert!(
        take_item.subtitle.contains("1 bar") && take_item.subtitle.contains("1 event"),
        "Take subtitle must use accurate singular pluralization, got: {}",
        take_item.subtitle
    );
    // Navigate down onto the take item (index 2 after Open Take Journal & Song Properties).
    press_steps(&mut app, &["j", "j"]);
    assert!(matches!(
        app.workspace_view(&tel).sheet.unwrap().preview,
        SheetPreviewView::TakeJournal(_)
    ));

    // Jump back up to `Open Take Journal` and activate -> switches directly into TakeJournal sheet!
    press_steps(&mut app, &["k", "k", "Enter"]);
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::TakeJournal));
    press_steps(&mut app, &["Esc"]);
}

#[test]
fn factory_subgraph_presets_are_synthetic_valid_previewable_and_surface_live_preview() {
    let presets = factory_subgraph_presets();
    let names: Vec<&str> = presets.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Synth Voice",
            "Sampler Voice",
            "Percussion Kit",
            "Acid Line",
            "Pad Texture",
        ]
    );

    // Verify zero `./samples/` references, full validation, serde round-trip, and compilation
    // for every single built-in Factory Sub-Graph Preset.
    for entry in &presets {
        assert_eq!(entry.root, AssetRootKind::Factory);
        entry.preset.validate().unwrap();
        let json = serde_json::to_string(&entry.preset).unwrap();
        assert!(
            !json.contains("./samples/"),
            "Factory preset '{}' must not reference ./samples/",
            entry.name
        );
        let round: cadence_core::graph::SubgraphPreset = serde_json::from_str(&json).unwrap();
        assert_eq!(round, entry.preset);

        let mut app = App::with_host_io(Arc::new(MemoryHostIo::new("/virtual")));
        let master = app.project().graph.master_bus_id().unwrap();
        let out = app
            .apply(Action::InsertPreset {
                preset: entry.preset.clone(),
                attach_to: Some((master, cadence_core::graph::InPort::AudioIn)),
            })
            .unwrap();
        let created_node = out.created_node.expect("preset created node");
        compile_audition_plan(app.project(), created_node).unwrap_or_else(|err| {
            panic!("compile_audition_plan failed for {}: {err:#}", entry.name)
        });
        compile_graph_project_with_live(app.project(), None).unwrap_or_else(|err| {
            panic!("compile_graph_project failed for {}: {err:#}", entry.name)
        });
    }

    // Both `CoreHostIo` (on an empty tempdir) and `MemoryHostIo` automatically merge all 5 factory presets.
    let empty_dir = tempfile::tempdir().unwrap();
    let core_discovered = CoreHostIo.discover_subgraph_presets(
        &[empty_dir.path().to_path_buf()],
        None,
        &UserConfig::default(),
    );
    for expected in names {
        assert!(
            core_discovered
                .iter()
                .any(|e| e.name == expected && e.root == AssetRootKind::Factory),
            "CoreHostIo must merge factory preset '{expected}'"
        );
    }

    // Browser (`gs`) LIVE PREVIEW lifecycle & card banner surfacing:
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    io.insert_sample(
        "/virtual/samples/kick.wav",
        make_synthetic_sample("kick.wav", "/virtual/samples/kick.wav"),
    );
    let mut app = App::with_host_io(io);
    let tel = AudioTelemetry::default();

    // Non-browser sheets NEVER report live preview active.
    press_steps(&mut app, &["g", ","]);
    assert!(!app
        .sheet()
        .unwrap()
        .is_live_preview_active(app.preview_session()));
    press_steps(&mut app, &["Esc"]);

    // Browser Tab [1] Samples: before audition `is_live_preview_active` is false;
    // pressing `Down` starts sample preview -> `is_live_preview_active` is true and
    // `SamplePreviewCard.name` surfaces `LIVE PREVIEW`!
    press_steps(&mut app, &["g", "s"]);
    assert!(!app
        .sheet()
        .unwrap()
        .is_live_preview_active(app.preview_session()));
    press_steps(&mut app, &["Down"]);
    assert!(app
        .sheet()
        .unwrap()
        .is_live_preview_active(app.preview_session()));
    let SheetPreviewView::Waveform(sample_card) = app.workspace_view(&tel).sheet.unwrap().preview
    else {
        panic!("expected SamplePreviewCard");
    };
    assert!(
        sample_card.name.contains("LIVE PREVIEW"),
        "Active Browser sample preview must surface LIVE PREVIEW, got: {}",
        sample_card.name
    );

    // `Ctrl+a` stops preview cleanly -> `is_live_preview_active` becomes false!
    press_steps(&mut app, &["Ctrl+a"]);
    assert!(!app
        .sheet()
        .unwrap()
        .is_live_preview_active(app.preview_session()));

    // Switch via `Tab` to Tab [2] Sub-Graph Presets, re-enable auto-audition (`Ctrl+a`),
    // and verify factory presets live-preview with `LIVE PREVIEW` on `SubgraphPreviewCard`!
    press_steps(&mut app, &["Tab"]);
    assert_eq!(app.sheet().unwrap().active_tab, 1);
    assert!(!app
        .sheet()
        .unwrap()
        .is_live_preview_active(app.preview_session()));
    assert_eq!(app.sheet().unwrap().filtered_items().len(), 5);

    press_steps(&mut app, &["Ctrl+a"]);
    assert!(app
        .sheet()
        .unwrap()
        .is_live_preview_active(app.preview_session()));
    let SheetPreviewView::SubgraphCard(sub_card) = app.workspace_view(&tel).sheet.unwrap().preview
    else {
        panic!("expected SubgraphPreviewCard");
    };
    assert!(
        sub_card.category.contains("LIVE PREVIEW"),
        "Active Browser preset preview must surface LIVE PREVIEW, got: {}",
        sub_card.category
    );

    // `Esc` rolls back with zero trace!
    press_steps(&mut app, &["Esc"]);
    assert!(app.sheet().is_none());
    assert!(app.preview_session().is_none());
    assert!(!app.dirty());
}

#[test]
fn confirm_save_and_continue_persists_saved_project_and_prompts_untitled() {
    // 1. All dirty-guarded `ConfirmDialog` instances expose `Save & Continue [s]`.
    for action in [
        ConfirmAction::Quit,
        ConfirmAction::NewProject { title: None },
        ConfirmAction::LoadProject {
            path: PathBuf::from("/virtual/other.cadence"),
        },
        ConfirmAction::ImportExternal {
            path: PathBuf::from("/virtual/classic.rbs"),
        },
        ConfirmAction::LoadTake {
            path: PathBuf::from("/virtual/takes/t1.take.jsonl"),
        },
    ] {
        let dialog = ConfirmDialog::for_dirty_action(action);
        assert_eq!(
            dialog.save_and_continue_label.as_deref(),
            Some(SAVE_AND_CONTINUE_LABEL)
        );
    }

    // 2. Saved dirty project: `confirm_save_and_continue` atomically saves edits first,
    //    then proceeds with `NewProject`, `LoadProject`, and `Quit`!
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let other_proj = Project::new("Target Project");
    io.insert_file(
        "/virtual/target.cadence",
        serialize_project_json(&other_proj).unwrap(),
    );

    let mut app = App::from_project(Project::new("Work In Progress"), io.clone());
    let save_path = PathBuf::from("/virtual/wip.cadence");
    app.apply(Action::Save {
        path: Some(save_path.clone()),
    })
    .unwrap();
    app.apply(Action::SetTempo { bpm: 147.0 }).unwrap();
    assert!(app.dirty());

    // Guarded NewProject -> Save & Continue saves 147 BPM to `/virtual/wip.cadence` and opens "Fresh"!
    app.request_destructive(ConfirmAction::NewProject {
        title: Some("Fresh".into()),
    });
    assert!(app.confirm().is_some());
    let action = app.confirm().unwrap().action.clone();
    let new_out = confirm_save_and_continue(&mut app, action);
    assert!(!new_out.quit);
    assert!(app.confirm().is_none());
    assert_eq!(app.project().meta.title, "Fresh");
    assert!(!app.dirty());

    let (persisted, _) = io.load_project_or_bundle(&save_path).unwrap();
    assert_eq!(persisted.meta.title, "Work In Progress");
    assert!((persisted.meta.bpm - 147.0).abs() < 1e-6);

    // Guarded LoadProject -> Save & Continue saves edits first, then loads `/virtual/target.cadence`.
    app.apply(Action::Save {
        path: Some(PathBuf::from("/virtual/fresh.cadence")),
    })
    .unwrap();
    app.apply(Action::SetTitle {
        title: "Fresh Edited".into(),
    })
    .unwrap();
    app.request_destructive(ConfirmAction::LoadProject {
        path: PathBuf::from("/virtual/target.cadence"),
    });
    let load_act = app.confirm().unwrap().action.clone();
    confirm_save_and_continue(&mut app, load_act);
    assert_eq!(app.project().meta.title, "Target Project");
    let (saved_fresh, _) = io
        .load_project_or_bundle(Path::new("/virtual/fresh.cadence"))
        .unwrap();
    assert_eq!(saved_fresh.meta.title, "Fresh Edited");

    // Guarded Quit on saved dirty project -> saves first, then sets quit=true + HostCommand::Quit!
    app.apply(Action::SetTempo { bpm: 133.0 }).unwrap();
    app.request_destructive(ConfirmAction::Quit);
    let quit_act = app.confirm().unwrap().action.clone();
    let quit_out = confirm_save_and_continue(&mut app, quit_act);
    assert!(quit_out.quit);
    assert!(quit_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::Quit)));
    let (saved_target, _) = io
        .load_project_or_bundle(Path::new("/virtual/target.cadence"))
        .unwrap();
    assert!((saved_target.meta.bpm - 133.0).abs() < 1e-6);

    // 3. Untitled dirty project (`project_path().is_none()`):
    //    `confirm_save_and_continue` opens `SaveProjectAs` prompt without discarding unsaved work!
    let mut untitled = App::from_project(Project::new("Untitled Jam"), io);
    untitled.apply(Action::SetTempo { bpm: 152.0 }).unwrap();
    assert!(untitled.project_path().is_none());
    assert!(untitled.dirty());

    untitled.request_destructive(ConfirmAction::Quit);
    let untitled_act = untitled.confirm().unwrap().action.clone();
    let prompt_out = confirm_save_and_continue(&mut untitled, untitled_act);
    assert!(
        !prompt_out.quit,
        "Untitled Save & Continue must NOT quit before saving"
    );
    assert!(prompt_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::PromptSaveProjectAs)));
    assert!(untitled.dirty());
    assert!((untitled.project().meta.bpm - 152.0).abs() < 1e-6);
}

#[test]
fn go_chords_song_properties_file_hub_confirm_s_and_view_projection() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let song = Project::new("Starfield Session");
    let song_path = PathBuf::from("/virtual/starfield.cadence");
    io.write_atomic(
        &song_path,
        1024 * 1024,
        &serialize_project_json(&song).unwrap(),
    )
    .unwrap();

    let mut app = App::from_project(song, io.clone());
    app.set_project_path(Some(song_path.clone()));

    // `g -> P` opens SinglePane Song Properties directly and projects layout cleanly.
    press_steps(&mut app, &["g", "P"]);
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::SongProperties));
    let view = app.workspace_view(&AudioTelemetry::default());
    assert_eq!(view.font_family, FontFamily::IntelOneMono);
    assert!((view.ui_scale - cadence_core::config::UI_SCALE_DEFAULT).abs() < 1e-6);
    let sv = view.sheet.as_ref().expect("Song Properties SheetView");
    assert_eq!(sv.layout, SheetLayout::SinglePane);
    assert!(!sv.live_preview);
    assert!(sv.tabs.is_empty());
    press_steps(&mut app, &["Esc"]);

    // `g -> o` opens 5-tab SplitPane FileHub populated via HostIo::read_dir.
    press_steps(&mut app, &["g", "o"]);
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::FileHub));
    let fh_view = app.workspace_view(&AudioTelemetry::default());
    let fhv = fh_view.sheet.as_ref().expect("FileHub SheetView");
    assert_eq!(fhv.layout, SheetLayout::SplitPane);
    assert_eq!(fhv.tabs.len(), 5);
    press_steps(&mut app, &["Esc"]);

    // Dirty Confirm projects `save_and_continue_label` and pressing `s` saves + quits cleanly.
    app.apply(Action::SetTempo { bpm: 141.0 }).unwrap();
    app.request_destructive(ConfirmAction::Quit);
    let cv = app
        .workspace_view(&AudioTelemetry::default())
        .confirm
        .expect("ConfirmView");
    assert!(cv.save_and_continue_label.is_some());
    let out = app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
    assert!(out.quit);
    let (saved, _) = io.load_project_or_bundle(&song_path).unwrap();
    assert!((saved.meta.bpm - 141.0).abs() < 1e-6);
}
