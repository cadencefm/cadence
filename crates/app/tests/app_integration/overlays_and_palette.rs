//! Integration tests for modal overlays and the Action Palette:
//! 1. Unified Sound Rack Preset Browser (`P`): 6-category filtering (`h/l`), bare templates,
//!    `/` search, live non-destructive preview on `j/k` (zero undo / zero dirty on `Esc` & `Ctrl-c`),
//!    single undo commit on `Enter`, `A` live audition, `Ctrl+Shift+S` save preset flow, and `r`
//!    modal `RenameRack` (shared 1–80 SPOT).
//! 2. Song / Project Properties modal (`gP`): Title, Tempo (BPM), Key Root, all 13 named Scales
//!    from `cadence_core::music::NAMED_SCALES`, Length (Bars), End Rule, Live Timing + undo/redo.
//! 3. Unified `ValueInput` overlay: exact numeric/unit entry across Rack Module, Effect, Rack Zone,
//!    Mixer Fader/Pan/Send, and Macro Dial.
//! 4. Fuzzy Action Palette (`` ` `` & `Ctrl+K` / `Ctrl+Shift+P` -> Palette overlay): fuzzy match execution
//!    (`"song key"`, `"preset"`, `"reverb"`, `"arm take"`, dynamic section/node/lane/instrument
//!    entries), unmatched query status handling, and Jam mode clean return.

use crate::common::{self, demo_app, hermetic_app};
use cadence_app::StudioCommand;

use cadence_app::view::OverlayView;
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    App, ControlTarget, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MixerSlot, RackTab,
};
use cadence_core::macros::{MacroBinding, MacroControl};
use cadence_core::material::{
    Boundary, EditTiming, Modulation, Node, NodeBody, Project, ValuePoint, ValueUnit,
};
use cadence_core::mixer::{EffectKind, OutParam, Rack, RackRef, RackRole};
use cadence_core::music::{EndRule, NAMED_SCALES};
use cadence_core::params::{InstrumentParam, ModuleParam, ParamRef, ValueMode};
use cadence_core::presets::RackPreset;
use cadence_core::rack::{ModuleKind, RackPatch, RackTemplate, RackZone};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::SampleLibrary;
use std::path::Path;

fn write_test_wav(path: &Path, frames: usize) {
    common::write_sine_wav(path, 1, 48_000, frames, 440.0, 0.43);
}

fn send_key(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> cadence_app::Outcome {
    app.key(KeyEvent::new(code, modifiers)).expect("handle_key")
}

fn synth_zone(id: u16, name: &str, midi: u8, cutoff_hz: f32) -> RackZone {
    let mut zone = RackPatch::default_synth()
        .into_first_zone()
        .with_id(id)
        .unwrap();
    zone.set_name(name).unwrap();
    zone.set_midi_bounds(midi, midi, Some(midi));
    zone.update_module_kind(2, |kind| {
        if let ModuleKind::Filter(f) = kind {
            f.cutoff_hz = cutoff_hz;
        }
    })
    .unwrap();
    zone
}

#[test]
fn preset_browser_category_filtering_live_preview_zero_undo_esc_single_undo_enter_save_and_rename()
{
    let dir = tempfile::tempdir().unwrap();
    let presets_dir = dir.path().join("presets");
    let samples_dir = dir.path().join("samples");
    std::fs::create_dir_all(&presets_dir).unwrap();
    std::fs::create_dir_all(&samples_dir).unwrap();

    // Synthetic WAV for Sampler audition & readiness.
    let wav_path = samples_dir.join("tone.wav");
    write_test_wav(&wav_path, 4096);

    // Build synthetic Synth, Sampler, and Kit Rack presets on disk (100% self-contained).
    let mut bright_synth = RackPatch::default_synth();
    bright_synth
        .try_edit_zone_at(0, |z| {
            z.update_module_kind(2, |kind| {
                if let ModuleKind::Filter(f) = kind {
                    f.cutoff_hz = 6400.0;
                    f.resonance = 0.42;
                }
            })
        })
        .unwrap();
    cadence_formats::presets::save_preset(
        &presets_dir.join("bright-saw.preset.json"),
        &RackPreset::new("Bright Saw", Some("Lead".into()), bright_synth.clone()),
    )
    .unwrap();

    let mut sub_synth = RackPatch::default_synth();
    sub_synth
        .try_edit_zone_at(0, |z| {
            z.update_module_kind(2, |kind| {
                if let ModuleKind::Filter(f) = kind {
                    f.cutoff_hz = 320.0;
                }
            })
        })
        .unwrap();
    cadence_formats::presets::save_preset(
        &presets_dir.join("deep-sub.preset.json"),
        &RackPreset::new("Deep Sub", Some("Bass".into()), sub_synth),
    )
    .unwrap();

    let mut sampler_preset = RackPatch::default_sampler();
    sampler_preset
        .try_edit_zone_at(0, |z| {
            z.update_sampler(1, |s| {
                s.path = Some("tone.wav".into());
            })?;
            let _ = z.update_module_kind(2, |kind| {
                if let ModuleKind::Filter(f) = kind {
                    f.cutoff_hz = 4200.0;
                }
            });
            Ok(())
        })
        .unwrap();
    cadence_formats::presets::save_preset(
        &presets_dir.join("clean-tone.preset.json"),
        &RackPreset::new("Clean Tone Sampler", Some("Sampler".into()), sampler_preset),
    )
    .unwrap();

    let kit_preset = RackPatch::default_kit();
    cadence_formats::presets::save_preset(
        &presets_dir.join("synthetic-kit.preset.json"),
        &RackPreset::new("Synthetic Kit", Some("Kit".into()), kit_preset),
    )
    .unwrap();

    let save_path = dir.path().join("project.json");
    let lib = SampleLibrary::from_roots_only(&[samples_dir], Some(&save_path));
    let mut app = App::with_host_io(
        Project::demo(),
        cadence_core::mixer::LiveFlags::default(),
        cadence_app::DocumentPath::Opened(save_path),
        lib,
        crate::common::test_os_host_io(),
    )
    .unwrap();
    app.session(cadence_app::SessionOp::SupplyPresets(
        cadence_formats::presets::discover_from_roots(std::slice::from_ref(&presets_dir)),
    ))
    .unwrap();
    assert!(!app.document().dirty());
    let rev0 = app.document().revision();

    // Focus the first Sound Rack ("Saw").
    let synth_id = app.document().project().voice_racks().next().unwrap().id;
    let orig_patch = app
        .document()
        .project()
        .voice_patch(synth_id)
        .unwrap()
        .clone();
    let orig_name = app
        .document()
        .project()
        .rack(synth_id)
        .unwrap()
        .name
        .clone();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(synth_id)))
        .unwrap();

    // 1. Open Preset Browser via `Q → f → e` on Instrument deck -> unified `RACK` catalog with category tabs!
    app.press_keys(["q", "f", "e"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PRESETS");
    let pb_all = app
        .projection(&Default::default())
        .preset_browser()
        .expect("PresetBrowser view");
    assert_eq!(pb_all.engine_label, "RACK");
    assert_eq!(pb_all.active_category, "All");
    assert_eq!(pb_all.categories.len(), 6);
    assert!(pb_all.items.iter().any(|i| i.name == "Bright Saw"));
    assert!(pb_all.items.iter().any(|i| i.name == "Deep Sub"));
    assert!(pb_all.items.iter().any(|i| i.name == "Clean Tone Sampler"));
    assert!(pb_all.items.iter().any(|i| i.name == "Synthetic Kit"));

    // Cycling category (`Right`) to `Synth` filters cleanly to Synth presets only!
    app.press_keys(["Right"]).unwrap();
    let pb = app
        .projection(&Default::default())
        .preset_browser()
        .unwrap();
    assert_eq!(pb.active_category, "Synth");
    assert!(pb.items.iter().any(|i| i.name == "Bright Saw"));
    assert!(pb.items.iter().any(|i| i.name == "Deep Sub"));
    assert!(
        !pb.items.iter().any(|i| i.name == "Clean Tone Sampler"),
        "Sampler presets must be hidden under Synth category"
    );
    assert!(
        !pb.items.iter().any(|i| i.name == "Synthetic Kit"),
        "Kit presets must be hidden under Synth category"
    );

    // 2. Live non-destructive preview on `Down`/`Up`: updates live audio score WITHOUT undo or dirty!
    let preview_outs = app.press_keys(["Down"]).unwrap();
    assert!(
        preview_outs.iter().any(|o| o.changed),
        "Scrolling presets must refresh audio engine live"
    );
    assert!(
        !app.document().dirty(),
        "Live preview while scrolling must NOT mark document dirty"
    );
    assert_eq!(
        app.document().revision(),
        rev0,
        "Live preview must NOT bump document revision or push undo"
    );
    // Live audio_compiled() must reflect the previewed RackPatch immediately!
    let live_patch = app
        .playback()
        .audio_score()
        .racks
        .iter()
        .find(|r| r.id() == synth_id)
        .unwrap()
        .voice()
        .unwrap();
    assert_ne!(
        live_patch, &orig_patch,
        "Live compiled audio score must reflect the previewed preset immediately"
    );

    // 3. Audition `A` inside Preset Browser emits AuditionCommand::RackNote!
    let aud_outs = app.press_keys(["A"]).unwrap();
    assert!(
        aud_outs
            .iter()
            .any(|o| o.audition.as_ref().is_some_and(|c| c.is_rack_note())),
        "`A` in Preset Browser must audition a note on the previewed rack"
    );

    // 4. Universal `/` search: Enter commits filter -> 1st Esc clears filter -> 2nd Esc cancels!
    app.press_keys([
        cadence_app::KeyStep::text("/deep"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let pb_filt = app
        .projection(&Default::default())
        .preset_browser()
        .unwrap();
    assert!(!pb_filt.searching);
    assert_eq!(pb_filt.query, "deep");
    assert_eq!(pb_filt.items.len(), 1);
    assert_eq!(pb_filt.items[0].name, "Deep Sub");

    // First Esc clears filter and stays in Preset Browser.
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PRESETS");
    assert_eq!(
        app.projection(&Default::default())
            .preset_browser()
            .unwrap()
            .query,
        ""
    );

    // Second Esc restores exact original patch with ZERO undo entries & unchanged dirty()!
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document().project().voice_patch(synth_id).unwrap(),
        &orig_patch
    );
    assert!(
        !app.document().dirty(),
        "Esc cancel must leave document clean"
    );
    assert_eq!(
        app.document().revision(),
        rev0,
        "Esc cancel must leave revision untouched"
    );
    let undo_out = app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(
        !undo_out.changed,
        "Esc cancel must have left ZERO entries on the undo stack"
    );

    // Ctrl-c during preview also restores original patch with ZERO undo entries!
    app.press_keys(["q", "f", "e", "Down"]).unwrap();
    send_key(&mut app, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document().project().voice_patch(synth_id).unwrap(),
        &orig_patch
    );
    assert!(!app.document().dirty());
    assert_eq!(app.document().revision(), rev0);

    // 5. Enter commits ONE single clean undoable transaction!
    app.press_keys([
        cadence_app::KeyStep::text("qfe/bright"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app.document().dirty());
    assert_eq!(app.document().revision(), rev0 + 1);
    assert_eq!(
        app.document().project().voice_patch(synth_id).unwrap(),
        &bright_synth
    );
    // ONE single `Ctrl+z` restores exact original patch!
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        app.document().project().voice_patch(synth_id).unwrap(),
        &orig_patch
    );
    assert!(!app.document().dirty());

    // 6. Category filtering on Sampler & Kit tabs works cleanly across any Sound Rack!
    app.author(cadence_app::RackOp::CreateRack {
        name: "TestSamp".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Sampler)),
    })
    .unwrap();
    app.press_keys(["q", "f", "e", "Right", "Right"]).unwrap(); // All -> Synth -> Sampler
    let pb_samp = app
        .projection(&Default::default())
        .preset_browser()
        .unwrap();
    assert_eq!(pb_samp.engine_label, "RACK");
    assert_eq!(pb_samp.active_category, "Sampler");
    assert!(pb_samp.items.iter().any(|i| i.name == "Clean Tone Sampler"));
    assert!(!pb_samp.items.iter().any(|i| i.name == "Bright Saw"));
    app.press_keys(["Esc"]).unwrap();

    app.author(cadence_app::RackOp::CreateRack {
        name: "TestKit".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Kit)),
    })
    .unwrap();
    app.press_keys(["q", "f", "e", "Right", "Right", "Right", "Right"])
        .unwrap(); // All -> Synth -> Sampler -> Drums -> Kit
    let pb_kit = app
        .projection(&Default::default())
        .preset_browser()
        .unwrap();
    assert_eq!(pb_kit.engine_label, "RACK");
    assert_eq!(pb_kit.active_category, "Kit");
    assert!(pb_kit.items.iter().any(|i| i.name == "Synthetic Kit"));
    assert!(!pb_kit.items.iter().any(|i| i.name == "Bright Saw"));
    app.press_keys(["Esc"]).unwrap();

    // 7. `Ctrl+Shift+s` opens FileHub Save tab; row 3 is Save Active Rack Preset!
    app.studio(StudioCommand::OpenRack(RackRef::Rack(synth_id)))
        .unwrap();
    app.press_keys(["Ctrl+Shift+S", "Down", "Down", "Down"])
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    let snap = AudioSnapshot::default();
    let fv = app.frame_view(&snap, "silent");
    match &fv.overlay {
        Some(OverlayView::FileHub(hub)) => {
            assert_eq!(hub.active_tab, cadence_app::FileHubTab::Save);
            assert_eq!(hub.cursor, 3, "Row 3 must be Save Active Rack Preset");
        }
        other => panic!("expected FileHub Save overlay, got {other:?}"),
    }
    app.press_keys(["Enter"]).unwrap();
    // Saved preset file exists on disk under `<asset_base>/presets/`!
    assert!(
        dir.path()
            .join("presets")
            .read_dir()
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".preset.json")),
        "Pressing Enter on FileHub Save preset row must write <asset_base>/presets/<slug>.preset.json"
    );
    app.press_keys(["Esc"]).unwrap();

    // 8. Contextual `r` on Rack deck renames focused Quick Pin on `QUICK` rows,
    //    and opens lightweight single-line InlineRename (`VALUE ENTRY`) on module / routing rows!
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
    app.press_keys(["Esc"]).unwrap();
    let non_pin_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| c.group != "QUICK")
        .expect("non-QUICK control row");
    app.view(cadence_app::Cursor::Control(non_pin_idx)).unwrap();
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
    let vi = match crate::common::snap_view(&app).overlay {
        Some(OverlayView::ValueInput(v)) => v,
        other => panic!("expected lightweight InlineRename ValueInput, got {other:?}"),
    };
    assert!(
        vi.title == "RENAME · Rack" && vi.select_all,
        "expected Rename Rack inline popover title, got {:?}",
        vi.title
    );
    // Empty name is rejected by shared 1–80 validation.
    send_key(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.bindings().mode_name(),
        "VALUE ENTRY",
        "Empty rack name must be rejected"
    );
    app.press_keys([
        cadence_app::KeyStep::text("Velvet Lead"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document().project().rack(synth_id).unwrap().name,
        "Velvet Lead"
    );
    // Undo restores previous rack name cleanly!
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        app.document().project().rack(synth_id).unwrap().name,
        orig_name
    );
}

#[test]
fn preset_browser_multizone_rack_preview_preserves_zone_modulations_section_values_and_macros() {
    let dir = tempfile::tempdir().unwrap();
    let presets_dir = dir.path().join("presets");
    std::fs::create_dir_all(&presets_dir).unwrap();

    // Build a clean Project containing a 2-zone Modular Rack instrument ("PercKit") with:
    //   1. A zone-2 Modulation targeting `ParamRef::Module { zone: 2, module: 2, param: Cutoff }`,
    //   2. A Section pinned parameter value targeting that same zone-2 `ParamRef`, and
    //   3. A Project Macro (`M1`) with a zone-2 `MacroBinding`.
    let mut project = Project::demo();
    let kit_id = project.max_id() + 1;
    let orig_kit = RackPatch::from_zones(
        "PercKit",
        vec![
            synth_zone(1, "Kick", 36, 7_000.0),
            synth_zone(2, "Snare", 37, 3_200.0),
        ],
    )
    .unwrap();
    project.racks.push(Rack::voice(kit_id, "PercKit", orig_kit));

    let val_node_id = project.max_id() + 1;
    project.nodes.push(Node::named(
        val_node_id,
        "ZoneRamp",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.25,
                },
                ValuePoint {
                    step: 8,
                    value: 0.85,
                },
            ],
        },
    ));

    let zone2_param = InstrumentParam::Module {
        zone: 2,
        module: 2,
        param: ModuleParam::Cutoff,
    };
    let zone2_addr = ParamRef::from_voice(kit_id, zone2_param);

    let mod_id = project.max_id() + 1;
    project.modulations.push(Modulation {
        id: mod_id,
        name: "SnareCut".into(),
        target: zone2_addr,
        node: val_node_id,
    });

    let section_id = project.sections[0].id;
    project.sections[0].values.push((zone2_addr, 4_100.0));

    project.macros.push(MacroControl {
        index: 0,
        name: "SnareMacro".into(),
        value: 0.5,
        bindings: vec![MacroBinding::new(zone2_addr, 0.15, 0.9)],
    });
    project.validate().unwrap();

    // Save two Kit Rack presets: a 1-zone preset (triggers zone-2 pruning during preview)
    // and an alternate 2-zone preset (still compatible with zone-2 Filter Cutoff).
    let one_zone_kit =
        RackPatch::from_zones("One Zone", vec![synth_zone(1, "SoloKick", 36, 900.0)]).unwrap();
    cadence_formats::presets::save_preset(
        &presets_dir.join("one-zone-minimal.preset.json"),
        &RackPreset::new("One Zone Minimal", Some("Kit".into()), one_zone_kit),
    )
    .unwrap();

    let two_zone_alt = RackPatch::from_zones(
        "Two Zone Alt",
        vec![
            synth_zone(1, "AltKick", 36, 7_000.0),
            synth_zone(2, "AltSnare", 37, 6_800.0),
        ],
    )
    .unwrap();
    cadence_formats::presets::save_preset(
        &presets_dir.join("two-zone-alt.preset.json"),
        &RackPreset::new("Two Zone Alt", Some("Kit".into()), two_zone_alt),
    )
    .unwrap();

    let save_path = dir.path().join("kit-project.json");
    let mut app = hermetic_app(project, save_path);
    app.session(cadence_app::SessionOp::SupplyPresets(
        cadence_formats::presets::discover_from_roots(&[presets_dir]),
    ))
    .unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(kit_id)))
        .unwrap();
    assert!(!app.document().dirty());
    let rev0 = app.document().revision();
    let orig_project = app.document().project().clone();

    let has_zone2_bindings = |p: &Project| {
        let has_mod = p.modulations.iter().any(|m| m.id == mod_id);
        let has_section_val = p
            .section(section_id)
            .is_some_and(|s| s.values.iter().any(|(addr, _)| *addr == zone2_addr));
        let has_macro = p
            .macro_control(0)
            .is_some_and(|mc| mc.bindings.iter().any(|b| b.target == zone2_addr));
        (has_mod, has_section_val, has_macro)
    };
    assert_eq!(has_zone2_bindings(&orig_project), (true, true, true));

    // 1. Open Preset Browser (`Q → f → e`) and preview 1-zone `Blank Kit`:
    //    temporarily drops to 1 zone in live preview without dirtying or bumping revision.
    app.press_keys([
        cadence_app::KeyStep::text("qfe/blank kit"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "PRESETS");
    assert!(!app.document().dirty());
    assert_eq!(app.document().revision(), rev0);
    assert_eq!(
        has_zone2_bindings(app.document().project()),
        (false, false, false),
        "1-zone preview must prune incompatible zone-2 bindings in the previewed score"
    );

    // 2. Scroll past 1-zone preset onto compatible 2-zone `Two Zone Alt`:
    //    preview MUST branch from untouched `original_project`, preserving ALL 3 zone-2 bindings!
    app.press_keys([
        cadence_app::KeyStep::stroke("Esc"),
        cadence_app::KeyStep::text("/two zone"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        has_zone2_bindings(app.document().project()),
        (true, true, true),
        "Scrolling past Blank Kit onto a 2-zone kit must NOT cascade zone pruning"
    );
    assert!(!app.document().dirty());
    assert_eq!(app.document().revision(), rev0);

    // 3. Scroll back to `One Zone Minimal`, then cancel (`Esc` x2):
    //    restores exact `orig_project` bit-for-bit with ZERO undo entries and clean state!
    app.press_keys([
        cadence_app::KeyStep::stroke("Esc"),
        cadence_app::KeyStep::text("/one zone"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        has_zone2_bindings(app.document().project()),
        (false, false, false)
    );
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document().project(),
        &orig_project,
        "Esc cancel must restore exact original Project including all zone modulations, section values, and macros"
    );
    assert!(!app.document().dirty());
    assert_eq!(app.document().revision(), rev0);
    assert!(
        !app.author(cadence_app::HistoryStep::Undo).unwrap().changed,
        "Esc cancel must leave ZERO undo entries"
    );

    // 3b. Alt+* chords are gated out while Preset Browser modal is open (never preempting
    //     or corrupting live preview), while explicit live-flag actions still survive cancel!
    app.press_keys([
        cadence_app::KeyStep::text("qfe/one zone"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        has_zone2_bindings(app.document().project()),
        (false, false, false)
    );
    send_key(&mut app, KeyCode::Char('m'), KeyModifiers::ALT);
    send_key(&mut app, KeyCode::Enter, KeyModifiers::ALT);
    assert!(
        app.projection(&Default::default())
            .preset_browser()
            .is_some(),
        "Alt+* chords must never preempt an open Preset Browser modal"
    );
    assert!(
        app.document().flags().muted_lanes.is_empty()
            && app.document().flags().muted_racks.is_empty(),
        "Alt+m must be ignored while Preset Browser modal is open"
    );
    let lane0 = app.document().project().lanes[0].id;
    app.live(cadence_app::LiveOp::set_lane_muted(lane0, true))
        .unwrap();
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(app.document().project(), &orig_project);
    assert!(
        app.document().flags().lane_muted(lane0),
        "Live mute toggled during preview must survive Preset Browser cancel"
    );
    // Unmute back cleanly -> document returns to clean (!dirty).
    app.live(cadence_app::LiveOp::set_lane_muted(lane0, false))
        .unwrap();
    assert!(!app.document().dirty());

    // 4. `Ctrl+j` from Preset Browser while previewing 1-zone preset restores `orig_project` cleanly
    //    before entering Jam mode (no leaked preview!).
    app.press_keys([
        cadence_app::KeyStep::text("qfe/blank kit"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        has_zone2_bindings(app.document().project()),
        (false, false, false)
    );
    send_key(&mut app, KeyCode::Char('j'), KeyModifiers::CONTROL);
    assert!(app.bindings().jamming());
    assert_eq!(
        app.document().project(),
        &orig_project,
        "Entering Jam via Ctrl+j from Preset Browser must cancel preview and restore original Project"
    );
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // 5. Commit `Blank Kit` via `Enter`, then press `Ctrl+z` ONCE:
    //    ONE single Undo restores the full 2-zone kit AND all 3 zone-2 bindings bit-for-bit!
    app.press_keys([
        cadence_app::KeyStep::text("qfe/blank kit"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app.document().dirty());
    assert_eq!(app.document().revision(), rev0 + 1);
    assert_eq!(
        has_zone2_bindings(app.document().project()),
        (false, false, false)
    );

    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        app.document().project(),
        &orig_project,
        "Single Undo after committing Blank Kit must restore all zone modulations, section values, and macros"
    );
    assert!(!app.document().dirty());
}

#[test]
fn song_properties_modal_all_fields_thirteen_scales_and_undo_redo() {
    let mut app = demo_app();
    let orig_title = app.document().project().title.to_string();
    let orig_bpm = app.document().project().bpm.as_f64();
    let orig_root = app.document().project().root_midi;
    let orig_scale = app.document().project().scale.clone();
    let orig_bars = app.document().project().bars.get();
    let orig_end = app.document().project().end;

    // Open Song Properties via `Ctrl+i` (or `G → f → r`).
    app.press_keys(["Ctrl+i"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SONG PROPS");
    assert!(app
        .projection(&Default::default())
        .song_properties()
        .is_some());

    // 1. Row 0: Title inline edit (`Enter` -> `Ctrl-u` -> type -> `Enter`).
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SONG PROPS");
    send_key(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
    app.press_keys([
        cadence_app::KeyStep::text("Neon Horizon"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.document().project().title.as_str(), "Neon Horizon");

    // 2. Row 1: Tempo (BPM) `Down` -> modeless `Right` (+1), `Shift+Right` (+10), exact `<Enter>142.5<Enter>`.
    app.press_keys(["Down"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SONG PROPS");
    app.press_keys(["Right"]).unwrap();
    assert!((app.document().project().bpm.as_f64() - (orig_bpm + 1.0)).abs() < 1e-6);
    app.press_keys(["Shift+Right"]).unwrap();
    assert!((app.document().project().bpm.as_f64() - (orig_bpm + 11.0)).abs() < 1e-6);
    // Repeat nudge coalesces into a single undo entry!
    let rev_before_repeat = app.document().revision();
    app.key(KeyEvent::new_with_kind(
        KeyCode::Right,
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ))
    .unwrap();
    app.key(KeyEvent::new_with_kind(
        KeyCode::Right,
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ))
    .unwrap();
    assert!((app.document().project().bpm.as_f64() - (orig_bpm + 13.0)).abs() < 1e-6);
    assert!(app.document().revision() > rev_before_repeat);
    // Exact BPM via unified ValueInput returns cleanly to Song Properties!
    app.press_keys([
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("142.5"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "SONG PROPS");
    assert!((app.document().project().bpm.as_f64() - 142.5).abs() < 1e-6);

    // 2b. Row 2: Time Signature (`Down` -> `Right` cycles preset, exact `<Enter>7/8<Enter>` auto-grows bars so nothing clips, `Ctrl+z` restores both cleanly!).
    app.press_keys(["Down", "Right"]).unwrap();
    assert_ne!(
        app.document().project().time_signature,
        cadence_core::music::TimeSignature::COMMON
    );
    app.press_keys([
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("7/8"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.document().project().time_signature,
        cadence_core::music::TimeSignature::new(7, 8).unwrap()
    );
    assert!(
        app.document().project().bars.get() > orig_bars,
        "switching 4/4 -> 7/8 auto-expands bars so existing placements never clip"
    );
    app.press_keys(["Ctrl+z", "Ctrl+z"]).unwrap();
    assert_eq!(
        app.document().project().time_signature,
        cadence_core::music::TimeSignature::COMMON
    );
    assert_eq!(app.document().project().bars.get(), orig_bars);

    // 3. Row 3: Key Root (`Down` -> `Right` +1 st, exact `<Enter>F#3<Enter>`).
    app.press_keys(["Down", "Right"]).unwrap();
    assert_eq!(app.document().project().root_midi, orig_root + 1);
    app.press_keys(["Enter", "F", "#", "3", "Enter"]).unwrap();
    assert_eq!(app.document().project().root_midi, 54); // F#3 = MIDI 54

    // 4. Row 4: Scale cycles cleanly through ALL 13 named scales in `NAMED_SCALES`!
    app.press_keys(["Down"]).unwrap();
    assert_eq!(NAMED_SCALES.len(), 13);
    let mut visited = std::collections::HashSet::new();
    for _ in 0..13 {
        visited.insert(app.document().project().scale.clone());
        app.press_keys(["Right"]).unwrap();
    }
    assert_eq!(
        visited.len(),
        13,
        "Cycling Scale row 13 times must visit all 13 authoritative NAMED_SCALES"
    );
    // Check that extended modal/symmetric scales are present in the cycle.
    for required in ["Lydian", "Melodic Minor", "Blues", "Whole Tone"] {
        let spec = NAMED_SCALES.iter().find(|s| s.label == required).unwrap();
        assert!(
            visited.contains(spec.intervals),
            "Missing scale {required} in Song Properties cycle"
        );
    }

    // 5. Past Harmony and Feel to Length (Bars): `Right` (+1 bar), `Shift+Right` (+8 bars).
    app.press_keys(["Down", "Down", "Down", "Right"]).unwrap();
    assert_eq!(app.document().project().bars.get(), orig_bars + 1);
    app.press_keys(["Shift+Right"]).unwrap();
    assert_eq!(app.document().project().bars.get(), orig_bars + 9);

    // 6. End Rule cycles Loop -> Stop -> Continue -> Loop!
    app.press_keys(["Down", "Right"]).unwrap();
    assert_eq!(app.document().project().end, orig_end.next());
    app.press_keys(["Right"]).unwrap();
    assert_eq!(app.document().project().end, orig_end.next().next());
    app.press_keys(["Right"]).unwrap();
    assert_eq!(app.document().project().end, orig_end);
    app.press_keys(["Right"]).unwrap();
    assert_eq!(app.document().project().end, EndRule::Stop);

    // 7. Live Timing (Launch Quantize, Edit Timing, Late Tolerance)!
    let orig_tol = app.document().project().timing.late_tolerance_steps;
    app.press_keys(["Down", "Right"]).unwrap();
    assert_eq!(
        app.document().project().timing.launch,
        Boundary::Bars { count: 2 }
    );
    app.press_keys(["Down", "Right"]).unwrap();
    assert_eq!(app.document().project().timing.edits, EditTiming::Launch);
    app.press_keys(["Down", "Right"]).unwrap();
    assert_eq!(
        app.document().project().timing.late_tolerance_steps,
        orig_tol + 1
    );

    // Undo/Redo work cleanly right inside Song Properties via CUA chords!
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        app.document().project().timing.late_tolerance_steps,
        orig_tol
    );
    app.press_keys(["Ctrl+Shift+Z"]).unwrap();
    assert_eq!(
        app.document().project().timing.late_tolerance_steps,
        orig_tol + 1
    );

    // Single Esc closes modeless Song Properties directly back to STUDIO.
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_ne!(app.document().project().title.as_str(), orig_title);
    assert_eq!(app.document().project().scale, orig_scale);
}

#[test]
fn unified_value_input_across_rack_effect_zone_mixer_and_macros() {
    let mut app = demo_app();

    // 1. Rack Filter `Cutoff` via digit entry & exact units ("1.75khz") + live parse validation!
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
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
    app.press_keys(["Enter", "1"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
    assert_eq!(
        app.projection(&Default::default())
            .palette()
            .map(|p| p.query)
            .as_deref(),
        None,
        "Must NOT open Action Palette"
    );
    app.press_keys([cadence_app::KeyStep::text(".75khz")])
        .unwrap();
    let vi = app.projection(&Default::default()).value_entry().unwrap();
    assert!(vi.error.is_none());
    assert!(vi.live_preview.is_some());
    // Test live error on nonsense text, then clear & commit exact 1750 Hz.
    app.press_keys(["z", "z", "z"]).unwrap();
    assert!(app
        .projection(&Default::default())
        .value_entry()
        .unwrap()
        .error
        .is_some());
    send_key(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
    app.press_keys([
        cadence_app::KeyStep::text("1750hz"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    let Some(ModuleKind::Filter(flt)) = app
        .document()
        .project()
        .voice_patch(rack_id)
        .unwrap()
        .first_zone()
        .module(4)
        .map(|m| &m.kind)
    else {
        panic!("expected Filter module 4 on demo Saw");
    };
    assert!((flt.cutoff_hz - 1750.0).abs() < 1.0);

    // 2. Effect parameter via unified ValueInput.
    let r0 = RackRef::Rack(app.document().project().racks[0].id);
    app.author(cadence_app::RackOp::AddEffect {
        rack: r0,
        kind: cadence_core::mixer::EffectKindTag::Reverb,
    })
    .unwrap();
    let fx_id = app.document().project().racks[0].chain.last().unwrap().id;
    app.view(cadence_app::ViewOp::SelectEffect { device: fx_id })
        .unwrap();
    let before_size = match app.document().project().device(fx_id).unwrap().1.kind {
        cadence_core::mixer::EffectKind::Reverb(r) => r.size,
        other => panic!("expected Reverb effect, got {other:?}"),
    };
    assert!(
        (before_size - 0.50).abs() > 0.01,
        "Reverb default size should differ from 50% target, got {before_size}"
    );
    app.press_keys(["Enter", "5", "0", "%", "Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    let after_size = match app.document().project().device(fx_id).unwrap().1.kind {
        cadence_core::mixer::EffectKind::Reverb(r) => r.size,
        other => panic!("expected Reverb effect, got {other:?}"),
    };
    assert!(
        (after_size - 0.50).abs() < 1e-3,
        "Reverb size must update to 50% via ValueInput, got {after_size}"
    );

    // 3. Rack structural Zone field (`LowMidi` -> "C2") via unified ValueInput on Zones tab!
    app.author(cadence_app::RackOp::CreateRack {
        name: "Kit".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Kit)),
    })
    .unwrap();
    let kit_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();
    app.press_keys(["v", "r"]).unwrap(); // Lens Pie -> Zones
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
    let low_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Zone {
                    field: cadence_app::ZoneControl::LowMidi,
                    ..
                }
            )
        })
        .expect("LowMidi control");
    app.view(cadence_app::Cursor::Control(low_idx)).unwrap();
    app.press_keys(["Enter", "C", "2", "Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document()
            .project()
            .voice_patch(kit_id)
            .unwrap()
            .first_zone()
            .low_midi(),
        36
    );

    // 4. Mixer Fader & Pan via unified ValueInput (`e`)!
    app.press_keys(["4"]).unwrap();
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(r0))
        .unwrap();
    app.view(cadence_app::Cursor::Mixer(MixerSlot::Fader))
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::stroke("e"),
        cadence_app::KeyStep::text("-6db"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    let gain_db = cadence_core::dsp::lin_to_db(
        app.document()
            .project()
            .rack(app.document().project().racks[0].id)
            .unwrap()
            .out()
            .gain(),
    );
    assert!((gain_db - (-6.0)).abs() < 0.15, "gain_db={gain_db}");

    app.view(cadence_app::Cursor::Mixer(MixerSlot::Pan))
        .unwrap();
    app.press_keys(["e", "R", "5", "0", "Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    let pan = app
        .document()
        .project()
        .rack(app.document().project().racks[0].id)
        .unwrap()
        .out()
        .pan();
    assert!((pan - 0.5).abs() < 1e-3, "pan={pan}");

    // 5. Macro Dial exact entry via unified ValueInput (`e`)!
    app.press_keys(["g", "e", "1"]).unwrap();
    app.press_keys(["e", "7", "5", "%", "Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    let m0 = app
        .document()
        .project()
        .macro_control(0)
        .expect("M1 created");
    assert!((m0.value - 0.75).abs() < 1e-3);
}

#[test]
fn fuzzy_action_palette_search_dynamic_items_and_jam_resume() {
    let dir = tempfile::tempdir().unwrap();
    let presets_dir = dir.path().join("presets");
    std::fs::create_dir_all(&presets_dir).unwrap();
    cadence_formats::presets::save_preset(
        &presets_dir.join("palette-saw.preset.json"),
        &RackPreset::new(
            "Palette Saw",
            Some("Lead".into()),
            RackPatch::default_synth(),
        ),
    )
    .unwrap();

    let save_path = dir.path().join("demo.json");
    let mut app = hermetic_app(Project::demo(), save_path);
    app.session(cadence_app::SessionOp::SupplyPresets(
        cadence_formats::presets::discover_from_roots(&[presets_dir]),
    ))
    .unwrap();

    // 1. Open via `Ctrl+Shift+p`, fuzzy search `"song key"` -> opens Song Properties on Key Root!
    send_key(
        &mut app,
        KeyCode::Char('P'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    );
    assert_eq!(app.bindings().mode_name(), "PALETTE");
    let empty_pal = app
        .projection(&Default::default())
        .palette()
        .expect("Palette view");
    assert!(!empty_pal.items.is_empty());

    app.press_keys([cadence_app::KeyStep::text("song key")])
        .unwrap();
    let sk_pal = app.projection(&Default::default()).palette().unwrap();
    assert!(
        sk_pal.items[0].label.contains("Key"),
        "top match should be Set Song Key & Scale, got {:?}",
        sk_pal.items[0].label
    );
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SONG PROPS");
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // 2. Open via `:`, type `"preset"` -> fuzzy matches Browse Instrument Presets!
    app.press_keys([cadence_app::KeyStep::text("`preset")])
        .unwrap();
    let pr_pal = app.projection(&Default::default()).palette().unwrap();
    assert!(pr_pal.items[0].label.contains("Preset"));
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PRESETS");
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // 3. Fuzzy search `"reverb"` -> executes Add Effect: Reverb!
    let active_rack = app.editor().workspace().selection().rack();
    let fx_before = app
        .document()
        .project()
        .rack_ref(active_rack)
        .unwrap()
        .chain
        .len();
    app.press_keys([
        cadence_app::KeyStep::text("`reverb"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let fx_after = app
        .document()
        .project()
        .rack_ref(active_rack)
        .unwrap()
        .chain
        .len();
    assert_eq!(fx_after, fx_before + 1);
    let added = app
        .document()
        .project()
        .rack_ref(active_rack)
        .unwrap()
        .chain
        .last()
        .unwrap();
    assert!(matches!(added.kind, EffectKind::Reverb(_)));

    // 4. Fuzzy search `"arm take"` -> arms take recording!
    assert!(!app.playback().takes().is_armed());
    app.press_keys([
        cadence_app::KeyStep::text("`arm take"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.playback().takes().is_armed());

    // 5. Dynamic project section jump from Action Palette!
    let motion_id = app
        .document()
        .project()
        .sections
        .iter()
        .find(|s| s.name == "Motion")
        .unwrap()
        .id;
    app.author(cadence_app::ScoreEdit::ResizeSection {
        section: motion_id,
        length_steps: 4 * 16,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Bridge".into(),
        start_step: 8 * 16,
        length_steps: 4 * 16,
    })
    .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("`jump bridge"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.editor().workspace().arrange().step,
        8 * 16,
        "Jump Section: Bridge must move arrange cursor to bar 9"
    );

    // 6. Unmatched query closes Palette cleanly with an informative status.
    let bpm_before = app.document().project().bpm.as_f64();
    app.press_keys([cadence_app::KeyStep::text("`zzzxxyy_no_such_action")])
        .unwrap();
    let unmatched = app.projection(&Default::default()).palette().unwrap();
    assert!(unmatched.items.is_empty());
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(app.document().project().bpm.as_f64(), bpm_before);
    assert!(app.status().contains("No matching action"));

    // 7. Palette from Jam mode (`:` / `Ctrl+Shift+p`) returns cleanly to Jam on `Esc`!
    app.press_keys(["Ctrl+j"]).unwrap();
    assert!(app.bindings().jamming());
    send_key(
        &mut app,
        KeyCode::Char('P'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    );
    assert_eq!(app.bindings().mode_name(), "PALETTE");
    app.press_keys(["Esc"]).unwrap();
    assert!(
        app.bindings().jamming(),
        "Esc from Palette opened in Jam must return to Jam"
    );
    // `<`/`>` shift Jam octave cleanly.
    let oct0 = app.editor().note_octave();
    app.press_keys([">"]).unwrap();
    assert_eq!(app.editor().note_octave(), oct0 + 1);
    app.press_keys(["Esc"]).unwrap();
    assert!(!app.bindings().jamming());
}

#[test]
fn palette_static_and_dynamic_entries_cover_all_actions() {
    let mut app = demo_app();

    // Ensure project has at least one modulation and one effect for dynamic Palette entries.
    let first_rack = RackRef::Rack(app.document().project().racks[0].id);
    app.author(cadence_app::RackOp::AddEffect {
        rack: first_rack,
        kind: cadence_core::mixer::EffectKindTag::Drive,
    })
    .unwrap();
    let fx_id = app.document().project().racks[0]
        .chain
        .last()
        .expect("added drive effect")
        .id;
    app.author(cadence_app::RackOp::RenameEffect {
        device: fx_id,
        name: "WarmthDrive".into(),
    })
    .unwrap();
    let val_node_id = app.document().project().max_id() + 1;
    let mut p = app.document().project().clone();
    p.nodes.push(Node::named(
        val_node_id,
        "SweepVal",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![ValuePoint {
                step: 0,
                value: 0.5,
            }],
        },
    ));
    let mod_id = val_node_id + 1;
    p.modulations.push(Modulation {
        id: mod_id,
        name: "LeadGainMod".into(),
        target: ParamRef::Out {
            rack: first_rack,
            param: OutParam::Gain,
        },
        node: val_node_id,
    });
    let mut app = App::new_in_memory(p, "palette_parity.json".into()).unwrap();

    // Verify all required static & dynamic Palette labels exist and use keyboard shortcut labels.
    app.press_keys([cadence_app::KeyStep::text("`")]).unwrap();
    let all_items = app.projection(&Default::default()).palette().unwrap().items;
    let labels: Vec<&str> = all_items.iter().map(|i| i.label.as_str()).collect();
    for expected in [
        "New Blank Project",
        "Clear Clipped Meters",
        "Reload Project Samples",
        "Reload External Presets",
        "Inspect Node Dependencies",
        "Import… (Song / Preset / MIDI / Take)",
        "Enter Jam Mode",
        "Stage Live Changes",
        "Keep Focused Live Override",
        "Keep All Live Overrides",
        "Release Focused Lane Override",
        "Release All Lane Overrides",
        "New Placed Lane",
        "Default New-Project Scale",
        "Delete Sound Rack",
        "Rename Node",
        "Rename Lane",
        "Rename Sound Rack",
        "Rename Effect",
        "Open Material:",
        "Open Rack:",
        "Open Effect: WarmthDrive",
        "Open Lane:",
        "Inspect Lane:",
        "Open Modulation: LeadGainMod",
    ] {
        assert!(
            labels.iter().any(|l| l.contains(expected)),
            "Palette missing expected entry containing `{expected}`"
        );
    }
    for item in &all_items {
        assert!(
            !(item.shortcut.starts_with(':') && item.shortcut.len() > 1),
            "Palette entry `{}` must not advertise colon-prefixed shortcut `{}`",
            item.label,
            item.shortcut
        );
    }
    app.press_keys(["Esc"]).unwrap();

    // 3. Execute dynamic entries (`Open Effect`, `Open Rack`, `Open Modulation`, `Inspect Lane`, `Open Lane`).
    app.press_keys([
        cadence_app::KeyStep::text("`Open Effect: WarmthDrive"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(matches!(
        app.editor().workspace().detail(),
        cadence_app::Detail::Effect(_)
    ));

    app.press_keys([
        cadence_app::KeyStep::text("`Open Rack: Master"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.editor().workspace().detail(),
        cadence_app::Detail::Rack(RackRef::Master)
    );

    app.press_keys([
        cadence_app::KeyStep::text("`Open Modulation: LeadGainMod"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    app.press_keys(["Esc"]).unwrap();

    let first_lane_name = app.document().project().lanes[0].name.clone();
    let first_lane_rack = app.document().project().lanes[0].rack;
    app.press_keys([
        cadence_app::KeyStep::text(format!("`Inspect Lane: {first_lane_name}")),
        "Enter".into(),
    ])
    .unwrap();
    assert_eq!(
        app.editor().workspace().detail(),
        cadence_app::Detail::Rack(RackRef::Rack(first_lane_rack))
    );
    assert_eq!(
        app.editor().workspace().selection().lane(),
        Some(app.document().project().lanes[0].id)
    );

    app.press_keys([
        cadence_app::KeyStep::text(format!("`Open Lane: {first_lane_name}")),
        "Enter".into(),
    ])
    .unwrap();
    assert_eq!(
        app.editor().workspace().selection().lane(),
        Some(app.document().project().lanes[0].id)
    );
}

#[test]
fn palette_idempotent_state_commands_never_invert_after_independent_state_change() {
    let mut app = demo_app();
    let open_and_match = |app: &mut App, query: &str| {
        app.studio(StudioCommand::OpenPalette).unwrap();
        app.press_keys([cadence_app::KeyStep::text(query)]).unwrap();
        let palette = app.projection(&Default::default()).palette().unwrap();
        assert_eq!(
            palette.items.first().map(|item| item.label.as_str()),
            Some(query),
            "expected top palette item `{query}`"
        );
    };

    // 1. "Pause Playback" stays paused if transport pauses independently while palette is open.
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    open_and_match(&mut app, "Pause Playback");
    app.live(cadence_app::LiveOp::Play { playing: false })
        .unwrap();
    assert!(!app.playback().playing());
    assert!(app.projection(&Default::default()).palette().is_some());
    app.press_key("Enter").unwrap();
    assert!(!app.playback().playing());
    assert!(app.projection(&Default::default()).palette().is_none());

    // 2. "Stop Preview" stays stopped if voice preview stops independently while palette is open.
    let rack = app.document().project().voice_racks().next().unwrap().id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
        .unwrap();
    app.press_key("A").unwrap();
    assert!(app.playback().previewing());
    assert!(!app.playback().playing());
    open_and_match(&mut app, "Stop Preview");
    app.live(cadence_app::LiveOp::StopAudition).unwrap();
    assert!(!app.playback().previewing());
    assert!(!app.playback().playing());
    assert!(app.projection(&Default::default()).palette().is_some());
    app.press_key("Enter").unwrap();
    assert!(!app.playback().previewing());
    assert!(!app.playback().playing());

    // 3. "Disarm Take Recording" stays disarmed if take arming clears while palette is open.
    app.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    assert!(app.playback().takes().is_armed());
    open_and_match(&mut app, "Disarm Take Recording");
    app.live(cadence_app::LiveOp::set_take_armed(false))
        .unwrap();
    assert!(!app.playback().takes().is_armed());
    assert!(app.projection(&Default::default()).palette().is_some());
    app.press_key("Enter").unwrap();
    assert!(!app.playback().takes().is_armed());

    // 4. "Leave Jam Mode" stays in Studio if Jam exits independently while palette is open.
    app.studio(StudioCommand::EnterJam).unwrap();
    assert!(app.bindings().jamming());
    open_and_match(&mut app, "Leave Jam Mode");
    app.view(cadence_app::ViewOp::SetArrangeView {
        view: cadence_app::ArrangeView::Overview,
    })
    .unwrap();
    assert!(!app.bindings().jamming());
    assert!(app.projection(&Default::default()).palette().is_some());
    app.press_key("Enter").unwrap();
    assert!(!app.bindings().jamming());
    assert!(app.projection(&Default::default()).palette().is_none());
}
