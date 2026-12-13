//! Integration tests for external `RackPreset` & `PresetCatalog` discovery,
//! unified Rack preset loading, zone presets, Filter Groove bank browsing/forking/saving,
//! missing-asset resilience, and factory kit audio integrity.
use crate::common;
use cadence_app::StudioCommand;
use cadence_core::domain::{NoteGate, Velocity};

use cadence_app::{
    authoring::DraftField,
    workflow::{SoundChoice, WorkflowContext, WorkflowDraft, WorkflowKind, WorkflowPlan},
    App, FileDialogKind, FileHubTab, KeyCode, KeyEvent, KeyModifiers,
};
use cadence_core::{
    assets::load_project_samples,
    filter_patterns::CompiledFilterPattern,
    material::{Edit, Lane, Node, NodeBody, Placement, Project},
    mixer::{Rack, RackRef, RackRole},
    music::NoteEvent,
    params::{ParamRef, ZoneParam},
    presets::{PresetCatalog, RackPreset},
    rack::{drum_midi, ModuleKind, RackPatch, RackPatchSpec, RackTemplate},
    sampler::{load_sample_file, SampleLibrary},
};
use cadence_engine::audio::{render_measure_report, render_schedule_pcm};
#[cfg(feature = "rbs")]
use cadence_formats::rbs::import_rbs_bytes_with_presets;
use common::repo_root;
use std::path::PathBuf;

fn draft_keys(d: &mut WorkflowDraft, p: &Project, seq: &str) {
    for ch in seq.chars() {
        let code = if ch == '\n' {
            KeyCode::Enter
        } else {
            KeyCode::Char(ch)
        };
        let _ = d.handle_key(p, KeyEvent::new(code, KeyModifiers::NONE));
    }
}

#[cfg(feature = "rbs")]
fn minimal_synthetic_rbs() -> Vec<u8> {
    common::minimal_rbs_bytes("EmptyCat", 128_000)
}

#[test]
fn incoming_catalogs_follow_the_asset_base_and_retain_session_roots() -> anyhow::Result<()> {
    use cadence_app::{MemoryHostIo, SampleRoots, SessionSource};
    use cadence_core::config::UserConfig;
    use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};
    use cadence_core::mixer::LiveFlags;
    use std::sync::Arc;

    let io = Arc::new(MemoryHostIo::new("/session"));
    let bank = |slot| FilterGrooveCatalog::from_grooves(vec![FilterEnvPreset::neutral(slot)]);
    let preset = |name: &str| RackPreset::new(name, None, RackPatch::default_synth());
    for (folder, slot) in [("original", 1), ("moved", 2)] {
        io.insert_preset(format!("{folder}/presets/tone.json"), preset(folder));
        io.insert_filter_grooves_file(format!("{folder}/presets/filter_grooves.json"), bank(slot)?);
    }
    io.insert_document("original/song.json", Project::demo(), LiveFlags::default());
    io.insert_preset("explicit/tone.json", preset("extra"));
    io.insert_preset("explicit/pulse.json", preset("pulse"));
    io.insert_preset("configured/pulse.json", preset("other"));
    io.insert_preset("configured/air.json", preset("air"));
    io.insert_filter_grooves_file("trial.grooves.json", bank(9)?);
    io.insert_file("explicit/percussion.wav", b"RIFF");
    io.insert_file("configured/ignored.wav", b"RIFF");
    io.insert_file("extra/ignored.wav", b"RIFF");
    let config = UserConfig {
        preset_dirs: vec!["configured".into()],
        sample_dirs: vec!["configured".into()],
        ..UserConfig::default()
    };
    let mut app = App::start_session(
        SessionSource::Open("original/song.json".into()),
        io.clone(),
        &config,
        vec!["explicit".into()],
        SampleRoots::Only(vec!["explicit".into()]),
    )?;
    let check = |app: &App, folder: &str, slot| {
        assert_eq!(app.assets().presets().find("tone").unwrap().name, folder);
        assert_eq!(app.assets().presets().find("pulse").unwrap().name, "pulse");
        assert_eq!(app.assets().presets().find("air").unwrap().name, "air");
        assert!(app.assets().filter_grooves().contains(slot));
        assert_eq!(app.assets().sample_count(), 1);
        assert_eq!(
            app.assets().visible_samples().next().unwrap().1.name,
            "percussion"
        );
    };
    check(&app, "original", 1);
    app.press_keys(["Ctrl+,", "End", "Up", "Up"])?;
    let request = app.press_key("F")?.file_dialog.unwrap();
    assert_eq!(request.description(), &FileDialogKind::PickSampleDir);
    app.session(request.complete(Some("extra".into())))?;
    app.press_key("Esc")?;
    check(&app, "original", 1);
    app.session(cadence_app::SessionOp::LoadGrooveBank {
        path: "trial.grooves.json".into(),
    })?;
    check(&app, "original", 9);
    app.session(cadence_app::SessionOp::Save {
        path: "original/song.json".into(),
    })?;
    check(&app, "original", 9);
    let rack = app.document().project().voice_racks().next().unwrap().id;
    app.session(cadence_app::SessionOp::SavePreset {
        rack,
        path: "original/presets/voice.json".into(),
    })?;
    assert!(app.assets().presets().find("voice").is_some());
    check(&app, "original", 9);
    app.session(cadence_app::SessionOp::SupplyPresets(PresetCatalog::empty()))
        .unwrap();
    app.session(cadence_app::SessionOp::SavePreset {
        rack,
        path: "original/presets/variant.json".into(),
    })?;
    assert!(app.assets().presets().entries().is_empty());
    app.session(cadence_app::SessionOp::ReloadPresets)?;
    check(&app, "original", 9);
    app.session(cadence_app::SessionOp::ReloadGrooveBank)?;
    check(&app, "original", 1);
    app.session(cadence_app::SessionOp::LoadGrooveBank {
        path: "trial.grooves.json".into(),
    })?;
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 147.0 })?;
    let moved = PathBuf::from("moved/song.json");
    app.session(cadence_app::SessionOp::Save {
        path: moved.clone(),
    })?;
    check(&app, "moved", 2);
    app.author(cadence_app::HistoryStep::Undo)?;
    assert_eq!(app.document().current_save_path(), Some(moved.as_path()));
    app.session(cadence_app::SessionOp::ReloadPresets)?;
    check(&app, "original", 1);
    app.author(cadence_app::HistoryStep::Redo)?;
    check(&app, "moved", 2);
    app.session(cadence_app::SessionOp::LoadGrooveBank {
        path: "trial.grooves.json".into(),
    })?;
    check(&app, "moved", 9);
    app.session(cadence_app::SessionOp::Open {
        path: "original/song.json".into(),
    })?;
    check(&app, "original", 1);
    Ok(())
}

#[test]
fn empty_preset_dirs_and_missing_samples_never_crash_and_surface_clear_notices() {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("project.json");
    let lib = SampleLibrary::from_roots_only(&[], Some(&save_path));
    let mut app = App::with_host_io(
        Project::empty(),
        cadence_core::mixer::LiveFlags::default(),
        cadence_app::DocumentPath::Opened(save_path),
        lib,
        cadence::host::FormatsHostIo::default_os(),
    )
    .unwrap();
    app.session(cadence_app::SessionOp::SupplyPresets(PresetCatalog::empty()))
        .unwrap();

    // 1. WorkflowDraft with an empty PresetCatalog ALWAYS offers bare defaults first!
    let p = Project::empty();
    let mut ds = WorkflowDraft::new(
        WorkflowKind::Rack,
        &p,
        WorkflowContext::default(),
        app.assets().presets(),
    );
    draft_keys(&mut ds, &p, "InitOne\ns");
    assert_eq!(ds.view(&p).field, DraftField::Preset);
    assert_eq!(ds.view(&p).candidates[0].label, "Init Synth");
    draft_keys(&mut ds, &p, "\n\n");
    let WorkflowPlan::Rack(spec) = ds.plan(&p).unwrap() else {
        panic!("expected rack plan");
    };
    assert_eq!(spec.sound, SoundChoice::Template(RackTemplate::Synth));

    let mut dm = WorkflowDraft::new(
        WorkflowKind::Rack,
        &p,
        WorkflowContext::default(),
        app.assets().presets(),
    );
    draft_keys(&mut dm, &p, "BlankSamp\nm");
    assert_eq!(dm.view(&p).field, DraftField::Sample);
    assert_eq!(dm.view(&p).candidates[0].label, "Blank Sampler");
    draft_keys(&mut dm, &p, "s\n");
    let WorkflowPlan::Rack(spec) = dm.plan(&p).unwrap() else {
        panic!("expected sampler plan");
    };
    assert_eq!(spec.sound, SoundChoice::Template(RackTemplate::Sampler));

    let mut dk = WorkflowDraft::new(
        WorkflowKind::Rack,
        &p,
        WorkflowContext::default(),
        app.assets().presets(),
    );
    draft_keys(&mut dk, &p, "BlankKit\nd");
    assert_eq!(dk.view(&p).field, DraftField::KitSource);
    assert_eq!(dk.view(&p).candidates[0].label, "Blank Kit");
    draft_keys(&mut dk, &p, "b\n");
    let WorkflowPlan::Rack(spec) = dk.plan(&p).unwrap() else {
        panic!("expected kit plan");
    };
    assert_eq!(spec.sound, SoundChoice::Template(RackTemplate::Kit));

    let mut du = WorkflowDraft::new(
        WorkflowKind::Rack,
        &p,
        WorkflowContext::default(),
        app.assets().presets(),
    );
    draft_keys(&mut du, &p, "BlankMod\nu");
    assert_eq!(du.view(&p).field, DraftField::Preset);
    assert_eq!(du.view(&p).candidates[0].label, "Blank Modular");
    draft_keys(&mut du, &p, "\n\n");
    let WorkflowPlan::Rack(spec) = du.plan(&p).unwrap() else {
        panic!("expected modular plan");
    };
    assert_eq!(spec.sound, SoundChoice::Template(RackTemplate::Modular));

    // 2. Typed CreateRack creates bare Synth / Sampler / Kit / Modular even with empty PresetCatalog!
    for (name, tmpl) in [
        ("BareSynth", RackTemplate::Synth),
        ("BareSampler", RackTemplate::Sampler),
        ("BareKit", RackTemplate::Kit),
        ("BareMod", RackTemplate::Modular),
    ] {
        app.author(cadence_app::RackOp::CreateRack {
            name: name.into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Template(tmpl)),
        })
        .unwrap();
    }
    assert_eq!(app.document().project().voice_rack_count(), 4);
    let bare_sampler_id = app
        .document()
        .project()
        .voice_racks()
        .find(|r| r.name == "BareSampler")
        .unwrap()
        .id;

    // 3. Loading a Sampler Rack preset whose WAV file is missing NEVER crashes; records SampleIssue + status notice!
    let missing_preset = dir.path().join("missing-wav.preset.json");
    let mut ghost_rack = RackPatch::default_sampler();
    ghost_rack.rewrite_sampler_paths(|_, _, path| {
        *path = Some("factory-samples/deleted/ghost.wav".into());
    });
    cadence_formats::presets::save_preset(
        &missing_preset,
        &RackPreset::new("GhostPad", Some("Pad".into()), ghost_rack),
    )
    .unwrap();
    app.author(cadence_app::RackOp::LoadPreset {
        rack: bare_sampler_id,
        preset: missing_preset.display().to_string(),
    })
    .expect("missing sample inside preset must load non-fatally");
    assert!(!app.assets().resolved().issues().is_empty());
    assert!(
        app.status().contains("missing sample"),
        "status should surface missing sample notice: {}",
        app.status()
    );

    // 4. Missing filter_grooves.json falls back cleanly to a valid neutral 1-step pulse!
    let missing_grooves = cadence_formats::filter_grooves::load_filter_grooves_from_roots(&[dir
        .path()
        .to_path_buf()]);
    assert!(missing_grooves.is_empty());
    assert_eq!(
        missing_grooves.compiled(17),
        CompiledFilterPattern::neutral()
    );

    // 5. Importing an `.rbs` file with an empty PresetCatalog NEVER crashes and surfaces clear notices!
    #[cfg(feature = "rbs")]
    {
        let rbs_bytes = minimal_synthetic_rbs();
        let (rbs_proj, summary) =
            import_rbs_bytes_with_presets(&rbs_bytes, "EmptyCat", &PresetCatalog::empty())
                .expect("RBS import must survive missing external presets");
        rbs_proj.validate().unwrap();
        rbs_proj.compile().unwrap();
        assert!(
            !summary.notices.is_empty(),
            "missing external presets during RBS import must produce clear notices"
        );
        assert!(
            summary.status_line().contains("missing"),
            "status_line must surface missing preset notice: {}",
            summary.status_line()
        );

        // Same path via App::session(SessionOp::ImportExternal)
        let rbs_path = dir.path().join("empty_cat.rbs");
        std::fs::write(&rbs_path, &rbs_bytes).unwrap();
        app.session(cadence_app::SessionOp::ImportExternal { path: rbs_path })
            .expect("Action::ImportExternal must survive empty PresetCatalog");
        assert!(
            app.status().contains("missing"),
            "app.status() after RBS import with empty presets: {}",
            app.status()
        );
    }
}

#[test]
fn unified_instrument_preset_save_load_and_zone_preset() {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("project.json");
    let lib = common::factory_sample_library(Some(&save_path), false);
    let mut app = App::with_host_io(
        Project::empty(),
        cadence_core::mixer::LiveFlags::default(),
        cadence_app::DocumentPath::Opened(save_path),
        lib,
        cadence::host::FormatsHostIo::default_os(),
    )
    .unwrap();

    // Create three Voice Racks: Synth preset, Sampler rack, and multi-zone Kit preset.
    app.author(cadence_app::RackOp::CreateRack {
        name: "AcidLead".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Preset("acid-303".into())),
    })
    .unwrap();
    let synth_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();
    app.author(cadence_app::RackOp::CreateRack {
        name: "ClavSamp".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Sampler {
            path: Some("factory-samples/tr-808/15-cl.wav".into()),
            label: None,
        }),
    })
    .unwrap();
    let sampler_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();
    app.author(cadence_app::RackOp::CreateRack {
        name: "Kit808".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Preset("tr-808".into())),
    })
    .unwrap();
    let kit_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();

    // 1. Save all three as unified RackPreset JSON files.
    let synth_path = dir.path().join("acid.preset.json");
    let sampler_path = dir.path().join("clav.preset.json");
    let kit_path = dir.path().join("kit.preset.json");

    app.session(cadence_app::SessionOp::SavePreset {
        rack: synth_id,
        path: synth_path.clone(),
    })
    .unwrap();
    app.session(cadence_app::SessionOp::SavePreset {
        rack: sampler_id,
        path: sampler_path.clone(),
    })
    .unwrap();
    app.session(cadence_app::SessionOp::SavePreset {
        rack: kit_id,
        path: kit_path.clone(),
    })
    .unwrap();

    let loaded_synth = cadence_formats::presets::load_preset(&synth_path).unwrap();
    assert_eq!(loaded_synth.patch.zones().len(), 1);
    assert!(!loaded_synth.patch.has_samplers());
    let loaded_sampler = cadence_formats::presets::load_preset(&sampler_path).unwrap();
    assert_eq!(loaded_sampler.patch.zones().len(), 1);
    assert!(loaded_sampler.patch.has_samplers());
    let loaded_kit = cadence_formats::presets::load_preset(&kit_path).unwrap();
    assert_eq!(loaded_kit.patch.zones().len(), 16);
    assert!(loaded_kit.patch.has_samplers());

    // 2. Loading via `Action::LoadPreset` and `FileHub` succeeds uniformly across all Racks!
    app.author(cadence_app::RackOp::LoadPreset {
        rack: synth_id,
        preset: "pulse-lead".into(),
    })
    .unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(synth_id)))
        .unwrap();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Import),
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(synth_path.clone())))
        .unwrap();

    app.author(cadence_app::RackOp::LoadPreset {
        rack: sampler_id,
        preset: "tr-808-ma".into(),
    })
    .unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(sampler_id)))
        .unwrap();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Import),
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(sampler_path.clone())))
        .unwrap();

    app.author(cadence_app::RackOp::LoadPreset {
        rack: kit_id,
        preset: "tr-909".into(),
    })
    .unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(kit_id)))
        .unwrap();
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Import),
    ))
    .unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(kit_path.clone())))
        .unwrap();

    // 3. Structural invariants: unknown preset names, empty-zone patches (at construction and DTO
    //    decoding), missing voice rack IDs, and duplicate `Edit::CreateRack` IDs are strictly rejected.
    assert!(app
        .author(cadence_app::RackOp::LoadPreset {
            rack: synth_id,
            preset: "nonexistent-preset-404".into(),
        })
        .is_err());
    assert!(RackPatch::from_spec(RackPatchSpec {
        zones: Vec::new(),
        ..RackPatch::default_synth().into_spec()
    })
    .is_err());
    let mut empty_patch_dto =
        cadence_formats::dto::rack::RackPatchDto::from(&RackPatch::default_synth());
    empty_patch_dto.zones.clear();
    assert!(RackPatch::try_from(empty_patch_dto).is_err());
    assert!(app
        .author(cadence_app::MaterialEdit::Edit {
            edit: Edit::UpdateRackVoice {
                id: 999_999,
                voice: RackPatch::default_synth(),
            },
        })
        .is_err());
    assert!(app
        .author(cadence_app::MaterialEdit::Edit {
            edit: Edit::CreateRack {
                rack: Rack::voice(synth_id, "IllegalDuplicateId", RackPatch::default_sampler()),
            },
        })
        .is_err());

    // 4. `Action::ZoneLoadPreset` loads single-zone Synth & Sampler presets into a Kit zone,
    //    and strictly rejects multi-zone Kit presets!
    app.view(cadence_app::ViewOp::ZoneSelect {
        rack: Some(kit_id),
        zone: "1".into(),
    })
    .unwrap();
    app.author(cadence_app::RackOp::ZoneLoadPreset {
        rack: Some(kit_id),
        preset: "analog-kick".into(),
    })
    .unwrap();
    {
        let kit = app.document().project().voice_patch(kit_id).unwrap();
        assert!(
            kit.zones()[0]
                .modules()
                .iter()
                .any(|m| matches!(m.kind, ModuleKind::Vco(_))),
            "loading analog-kick into zone 0 must install its VCO synth graph"
        );
        assert!(
            !kit.zones()[0]
                .modules()
                .iter()
                .any(|m| matches!(m.kind, ModuleKind::Sampler(_))),
            "analog-kick zone should have no Sampler module"
        );
    }
    app.author(cadence_app::RackOp::ZoneLoadPreset {
        rack: Some(kit_id),
        preset: sampler_path.display().to_string(),
    })
    .unwrap();
    {
        let kit = app.document().project().voice_patch(kit_id).unwrap();
        let sp = kit.zones()[0]
            .modules()
            .iter()
            .find_map(|m| match &m.kind {
                ModuleKind::Sampler(sp) => Some(sp),
                _ => None,
            })
            .expect("expected Sampler module after loading Sampler preset");
        assert_eq!(
            sp.root_midi,
            kit.zones()[0].root_midi(),
            "single-note drum pad root_midi must align on ZoneLoadPreset"
        );
    }
    assert!(
        app.author(cadence_app::RackOp::ZoneLoadPreset {
            rack: Some(kit_id),
            preset: "tr-909".into(),
        })
        .is_err(),
        "ZoneLoadPreset must reject loading a multi-zone Kit preset into a single zone"
    );
}

#[test]
fn factory_sources_presets_samples_metadata_and_24khz_kit_audition_are_valid() {
    let root = repo_root();

    // 1. All 3 provenance source projects load and pass Project::validate()!
    for kit_dir in ["tr-808", "tr-909", "edm-kit"] {
        let path = root
            .join("factory-sources")
            .join(kit_dir)
            .join("project.json");
        let (proj, _flags) = cadence_formats::project::load_document(&path)
            .unwrap_or_else(|e| panic!("failed to load {}: {e:#}", path.display()));
        proj.validate()
            .unwrap_or_else(|e| panic!("invalid source project {}: {e:#}", path.display()));
        proj.compile()
            .unwrap_or_else(|e| panic!("failed to compile {}: {e:#}", path.display()));
    }

    // 2. External PresetCatalog scans ./presets cleanly with ZERO warnings and finds all expected entries!
    let catalog = cadence_formats::presets::discover_from_roots(&[root.join("presets")]);
    assert!(
        catalog.warnings().is_empty(),
        "factory presets/ must have zero invalid files: {:?}",
        catalog.warnings()
    );
    for id in [
        "acid-303",
        "sub-bass",
        "reese",
        "pulse-lead",
        "pluck",
        "brass-pad",
        "warm-pad",
        "kick",
        "snare",
        "closed-hat",
        "open-hat",
    ] {
        let entry = catalog
            .find(id)
            .unwrap_or_else(|| panic!("missing factory Synth preset '{id}'"));
        assert_eq!(entry.patch.zones().len(), 1, "preset '{id}' must be 1-zone");
        assert!(
            !entry.patch.has_samplers(),
            "synth preset '{id}' should be pure synthesis"
        );
    }
    for id in ["tr-808", "tr-909", "edm-kit"] {
        let entry = catalog
            .find_by_category("Kit", id)
            .unwrap_or_else(|| panic!("missing factory Kit preset '{id}'"));
        assert!(
            entry.patch.zones().len() >= 11 && entry.patch.has_samplers(),
            "kit preset '{id}' must be a multi-zone sample kit"
        );
    }
    for (id, expected_zones) in [
        ("tr-808-synth", 16usize),
        ("tr-909-synth", 11),
        ("edm-kit-synth", 11),
    ] {
        let entry = catalog
            .find_by_category("Kit", id)
            .unwrap_or_else(|| panic!("missing factory live synth Kit preset '{id}'"));
        assert_eq!(
            entry.patch.zones().len(),
            expected_zones,
            "live synth kit '{id}' zone count mismatch"
        );
        assert!(
            !entry.patch.has_samplers(),
            "live synth kit '{id}' must be pure modular synthesis"
        );
        assert_eq!(
            entry.patch.panel_pins().len(),
            16,
            "live synth kit '{id}' should carry 16 curated panel_pins"
        );
        let ch = entry
            .patch
            .zones()
            .iter()
            .find(|z| z.root_midi() == drum_midi::CH)
            .expect("CH zone");
        let oh = entry
            .patch
            .zones()
            .iter()
            .find(|z| z.root_midi() == drum_midi::OH)
            .expect("OH zone");
        assert_eq!(ch.choke_group(), Some(1));
        assert_eq!(oh.choke_group(), Some(1));
    }
    let tr808_voices = [
        "bd", "sd", "lt", "mt", "ht", "rs", "ch", "cp", "cb", "cy", "oh", "lc", "mc", "hc", "cl",
        "ma",
    ];
    let eleven_voices = [
        "bd", "sd", "lt", "mt", "ht", "rs", "ch", "cp", "cr", "rd", "oh",
    ];
    for (prefix, voices) in [
        ("tr-808", tr808_voices.as_slice()),
        ("tr-909", eleven_voices.as_slice()),
        ("edm-kit", eleven_voices.as_slice()),
    ] {
        for voice in voices {
            let id = format!("{prefix}-{voice}");
            let entry = catalog
                .find_by_category("Drum", &id)
                .unwrap_or_else(|| panic!("missing generated modular Drum preset '{id}'"));
            assert_eq!(entry.patch.zones().len(), 1, "'{id}' must be 1-zone");
            assert_eq!(entry.patch.zones()[0].low_midi(), 0);
            assert_eq!(entry.patch.zones()[0].high_midi(), 127);
            assert!(
                !entry.patch.has_samplers(),
                "generated drum preset '{id}' must be pure modular synthesis"
            );
            assert!(
                !entry.patch.panel_pins().is_empty(),
                "generated drum preset '{id}' must preserve curated panel_pins"
            );
        }
    }

    // 3. External clean-room presets/filter_grooves.json loads all 24 original grooves cleanly!
    let grooves =
        cadence_formats::filter_grooves::load_filter_grooves_from_roots(&[root.join("presets")]);
    assert_eq!(grooves.len(), 24);
    assert_eq!(grooves.compiled(54), CompiledFilterPattern::neutral());

    // 4. Every rendered factory sample decodes cleanly with embedded RIFF inst + smpl metadata!
    for kit_id in ["tr-808", "tr-909", "edm-kit"] {
        let entry = catalog.find_by_category("Kit", kit_id).unwrap();
        let kit = &entry.patch;
        for zone in kit.zones() {
            let sp = zone
                .modules()
                .iter()
                .find_map(|m| match &m.kind {
                    ModuleKind::Sampler(sp) => Some(sp),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{kit_id} zone '{}' should have a Sampler", zone.name()));
            let rel = sp.path.as_deref().expect("zone sample path");
            assert!(
                rel.starts_with("factory-samples/"),
                "factory kit locator should start with factory-samples/: {rel}"
            );
            let abs = root.join(rel);
            let sample = load_sample_file(&abs, Some(rel.to_string())).unwrap();
            assert!(sample.frames > 500, "{rel} too short ({})", sample.frames);
            assert!(sample.meta.has_root, "{rel} missing RIFF smpl/inst root");
            assert_eq!(
                sample.meta.root_midi,
                zone.root_midi(),
                "{rel} root mismatch"
            );
            assert_eq!(
                sample.meta.low_midi,
                Some(zone.low_midi()),
                "{rel} low_midi mismatch"
            );
            assert_eq!(
                sample.meta.high_midi,
                Some(zone.high_midi()),
                "{rel} high_midi mismatch"
            );
            let peak = sample
                .left
                .iter()
                .chain(sample.right.as_deref().unwrap_or(&[]).iter())
                .fold(0.0_f32, |m, &s| m.max(s.abs()));
            assert!(
                peak > 0.20 && peak <= 1.0,
                "{rel} peak {peak} out of clean range"
            );
        }
    }

    // Measure the instrument at unity. The layered score in audio_invariants
    // exercises the default Master gain with the other instruments playing.
    let mut lib = common::factory_sample_library(None, false);
    let kit_ids = [
        "tr-808",
        "tr-909",
        "edm-kit",
        "tr-808-synth",
        "tr-909-synth",
        "edm-kit-synth",
    ];
    let mut kit_inputs = Vec::with_capacity(kit_ids.len());
    let mut kit_banks: std::collections::HashMap<
        &str,
        (
            cadence_core::score::ScoreWindow,
            cadence_core::runtime::SampleBank,
        ),
    > = std::collections::HashMap::new();
    for kit_id in kit_ids {
        let rack = catalog
            .find_by_category("Kit", kit_id)
            .unwrap()
            .patch
            .clone();
        let is_sample_kit = rack.has_samplers();
        let mut p = Project::empty();
        p.bpm = cadence_core::domain::Bpm::new(126.0).unwrap();
        p.bars = cadence_core::domain::BarCount::new(1).unwrap();
        p.master.set_out_gain(1.0).unwrap();
        p.root_midi = drum_midi::BD; // 36
        p.scale = (0..12).collect(); // chromatic degrees -> direct pad mapping
        p.racks.push(Rack::voice(1, kit_id, rack));
        let hit = |step: u32, deg: i16, vel: f32| {
            NoteEvent::degree(step, deg)
                .with_velocity(Velocity::new(vel).unwrap())
                .with_gate(NoteGate::new(1.0).unwrap())
        };
        let events = vec![
            // Four-on-the-floor BD (36->1), SD (37->2), CH (42->7), CP (43->8), CB/CR (44->9), OH (46->11)
            hit(0, 1, 0.95),   // BD
            hit(2, 11, 0.85),  // OH
            hit(3, 7, 0.85),   // CH chokes OH!
            hit(4, 2, 0.92),   // SD
            hit(6, 7, 0.80),   // CH
            hit(8, 1, 0.95),   // BD
            hit(10, 9, 0.80),  // CB / CR
            hit(12, 8, 0.92),  // CP
            hit(14, 11, 0.82), // OH
            hit(15, 7, 0.85),  // CH
        ];
        p.nodes.push(Node::named(
            1,
            "Beat",
            NodeBody::Notes {
                length_steps: 16,
                events,
            },
        ));
        let mut lane = Lane::new(1, "Drums", 1);
        lane.placements.push(Placement::new(1, 1, 0, 16));
        p.lanes.push(lane);

        let score = p.compile().unwrap();
        let loaded = load_project_samples(&score, &mut lib);
        assert!(
            loaded.issues.is_empty(),
            "{kit_id} had sample issues: {:?}",
            loaded.issues
        );
        let cp_zone_id = p.racks[0]
            .voice_patch()
            .unwrap()
            .zones()
            .iter()
            .find(|z| z.low_midi() <= drum_midi::CP && drum_midi::CP <= z.high_midi())
            .expect("CP zone")
            .id();
        let mut panned = p;
        panned
            .apply(Edit::SetParam {
                address: ParamRef::Zone {
                    rack: 1,
                    zone: cp_zone_id,
                    param: ZoneParam::Pan,
                },
                value: 0.65,
            })
            .unwrap();
        let panned_score = panned.compile().unwrap();
        kit_banks.insert(kit_id, (score.clone(), loaded.bank.clone()));
        kit_inputs.push((kit_id, is_sample_kit, score, panned_score, loaded.bank));
    }

    std::thread::scope(|s| {
        let handles: Vec<_> = kit_inputs
            .into_iter()
            .map(|(kit_id, is_sample_kit, score, panned_score, bank)| {
                s.spawn(move || {
                    let (report, pcm) =
                        render_schedule_pcm(&[(0, &score)], 0, 16, bank.clone(), 24_000).unwrap();
                    let peak = report.output.peak[0].max(report.output.peak[1]);
                    let rms = report.output.rms[0].max(report.output.rms[1]);
                    assert_eq!(
                        report.output.full_scale_samples, 0,
                        "{kit_id} audition groove clipped!"
                    );
                    assert!(
                        peak > 0.25,
                        "{kit_id} audition groove peak too quiet: {:?}",
                        report.output.peak
                    );
                    assert!(
                        rms > 0.03,
                        "{kit_id} audition groove RMS too quiet: {:?}",
                        report.output.rms
                    );
                    assert!(
                        report.output.dc[0].abs() < 0.005 && report.output.dc[1].abs() < 0.005,
                        "{kit_id} DC offset too high: {:?}",
                        report.output.dc
                    );

                    // Truthful mono/stereo verification:
                    // - If the kit's on-disk samples include true stereo L/R differences, playback must preserve them.
                    // - If a dry hardware kit uses pure dry mono samples with centered zones, playback must stay clean balanced mono.
                    let bank_has_stereo_content = bank.iter().any(|(_, s)| {
                        s.right.as_deref().is_some_and(|r| {
                            s.left
                                .iter()
                                .zip(r.iter())
                                .any(|(&l, &rr)| (l - rr).abs() > 1e-4)
                        })
                    });
                    let max_lr_diff = pcm
                        .iter()
                        .map(|&[l, r]| (l as i32 - r as i32).abs())
                        .max()
                        .unwrap_or(0);
                    if is_sample_kit {
                        if bank_has_stereo_content {
                            assert!(
                                max_lr_diff > 0,
                                "{kit_id} contains stereo sample data that must survive stereo playback"
                            );
                        } else {
                            assert!(
                                max_lr_diff <= 1,
                                "{kit_id} dry centered mono kit should remain balanced mono (max_lr_diff={max_lr_diff})"
                            );
                        }
                    } else {
                        assert!(
                            bank.is_empty(),
                            "live synth kit '{kit_id}' must require zero external WAV samples"
                        );
                    }

                    // Verify stereo kit image via per-zone panning (works identically for dry mono AND stereo kits!).
                    let (panned_report, panned_pcm) =
                        render_schedule_pcm(&[(0, &panned_score)], 0, 16, bank, 24_000).unwrap();
                    assert_eq!(
                        panned_report.output.full_scale_samples, 0,
                        "{kit_id} panned stereo groove clipped!"
                    );
                    assert!(
                        panned_pcm
                            .iter()
                            .any(|&[l, r]| (l as i32 - r as i32).abs() > 500),
                        "{kit_id} panned CP zone must produce genuine stereo L/R width"
                    );
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
    });

    // A print repeats one capture. Live noise and overlapping tails can vary
    // between strikes. Compare the groove's peak and energy at each rate.
    let parity_pairs: &[(&str, &str)] = if cfg!(debug_assertions) {
        &[("tr-808", "tr-808-synth")]
    } else {
        &[
            ("tr-808", "tr-808-synth"),
            ("tr-909", "tr-909-synth"),
            ("edm-kit", "edm-kit-synth"),
        ]
    };
    let kit_banks = &kit_banks;
    std::thread::scope(|s| {
        let handles: Vec<_> = parity_pairs
            .iter()
            .map(|&(baked_id, synth_id)| {
                s.spawn(move || {
                    let render_at = |id: &str, sr: u32| -> (f64, f64) {
                        let (score, bank) = &kit_banks[id];
                        let rep = render_measure_report(score, bank.clone(), 1, sr).unwrap();
                        (
                            rep.output.peak[0].max(rep.output.peak[1]),
                            rep.output.rms[0].max(rep.output.rms[1]),
                        )
                    };
                    let mut s44_rms = 0.0_f64;
                    for sr in [44_100u32, 48_000] {
                        let (b_peak, b_rms) = render_at(baked_id, sr);
                        let (s_peak, s_rms) = render_at(synth_id, sr);
                        if sr == 44_100 {
                            s44_rms = s_rms;
                        }
                        let rms_diff_db = cadence_core::dsp::lin_to_db((s_rms / b_rms) as f32).abs();
                        let peak_diff_db = cadence_core::dsp::lin_to_db((s_peak / b_peak) as f32).abs();
                        assert!(
                            rms_diff_db < 0.6 && peak_diff_db < 1.5,
                            "{synth_id} must match {baked_id} playback level @ {sr} Hz (baked peak={b_peak:.4}/rms={b_rms:.4}, synth peak={s_peak:.4}/rms={s_rms:.4}, dRMS={rms_diff_db:.2} dB, dPeak={peak_diff_db:.2} dB)"
                        );
                    }
                    let (_, s96_rms) = render_at(synth_id, 96_000);
                    let sr_drift_db = cadence_core::dsp::lin_to_db((s96_rms / s44_rms) as f32).abs();
                    assert!(
                        sr_drift_db < 0.6,
                        "{synth_id} groove RMS drifted between 44.1 kHz and 96 kHz: {sr_drift_db:.2} dB"
                    );
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
    });

    // Keep bare RackPatch default verified cleanly.
    RackPatch::default_synth().validate().unwrap();
}

#[test]
fn filter_groove_bank_stepping_browser_fork_and_save_end_to_end() {
    use cadence_app::MemoryHostIo;
    use cadence_core::filter_patterns::FilterEnvPreset;
    use cadence_core::mixer::{EffectDevice, EffectKind, EffectParam, FilterPatch};
    use std::sync::Arc;

    let root = repo_root();
    let factory_cat = cadence_formats::filter_grooves::load_filter_grooves_file(
        &root.join("presets/filter_grooves.json"),
    )
    .unwrap();
    assert_eq!(factory_cat.len(), 24);

    // Exercise the controller with the repository bank as an immutable source.
    let mem_io = Arc::new(MemoryHostIo::new("/virtual"));
    mem_io.set_filter_grooves(factory_cat.clone());

    let mut project = Project::empty();
    let filter_id = project.max_id() + 1;
    project.master.chain.push(EffectDevice {
        id: filter_id,
        name: "Rhythmic Filter".into(),
        bypassed: false,
        kind: EffectKind::Filter(FilterPatch {
            env_pattern: 8,
            env_node_id: None,
            env_amount: 2.5,
            env_decay_ms: 200.0,
            ..FilterPatch::default()
        }),
    });
    let mut app = App::new_with_host_io(
        project,
        PathBuf::from("/virtual/project.json"),
        Arc::clone(&mem_io) as Arc<dyn cadence_app::HostIo>,
    )
    .unwrap();
    assert_eq!(app.assets().filter_grooves().len(), 24);
    assert_eq!(
        app.playback().audio_score().mixer.resolve_filter_groove(8),
        factory_cat.compiled(8)
    );
    assert_eq!(
        app.playback().audio_score().mixer.resolve_filter_groove(54),
        CompiledFilterPattern::neutral()
    );

    // Open Filter Effect deck and test bank-aware stepping (never lands on empty slot 24!).
    app.view(cadence_app::ViewOp::SelectEffect { device: filter_id })
        .unwrap();
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::Effect {
            device: filter_id,
            param: EffectParam::EnvPattern,
        },
        value: 23.0,
    })
    .unwrap();
    let rev_before_browser = app.document().revision();
    let fp_at_23 = match app.document().project().device(filter_id).unwrap().1.kind {
        EffectKind::Filter(fp) => fp,
        _ => unreachable!(),
    };
    assert_eq!(fp_at_23.env_pattern, 23);

    // Stepping discrete Pattern selector upward at 23 stays at 23 (does not step into empty 24!).
    let pat_ctrl_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                cadence_app::ControlTarget::Param(cadence_core::params::ParamRef::Effect {
                    param: EffectParam::EnvPattern,
                    ..
                })
            )
        })
        .expect("EnvPattern control");
    app.view(cadence_app::Cursor::Control(pat_ctrl_idx))
        .unwrap();
    app.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: pat_ctrl_idx,
        delta: 1,
    })
    .unwrap();
    let fp_after_step = match app.document().project().device(filter_id).unwrap().1.kind {
        EffectKind::Filter(fp) => fp,
        _ => unreachable!(),
    };
    assert_eq!(
        fp_after_step.env_pattern, 23,
        "24-groove factory bank must stop at slot 23 and never land on empty slot 24"
    );

    // 2. Open Filter Groove Browser via `Enter` on `env_pattern`: live preview + `/` search + `Esc` zero-undo restore!
    let rev_before = app.document().revision();
    let dirty_before = app.document().dirty();
    app.press_keys(["Enter"]).unwrap();
    assert!(
        app.projection(&Default::default())
            .groove_browser()
            .is_some(),
        "Enter on env_pattern must open Filter Groove Browser"
    );
    // Search for "velvet" -> matches "12 Velvet Arch", previews live!
    app.press_keys([
        cadence_app::KeyStep::text("/velvet"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let gb_view = app
        .projection(&Default::default())
        .groove_browser()
        .unwrap();
    assert_eq!(gb_view.items.len(), 1);
    assert_eq!(gb_view.items[0].id, 12);
    assert_eq!(gb_view.live_preview_name.as_deref(), Some("12 Velvet Arch"));
    // Live audio score already reflects previewed groove 12 without bumping revision!
    let preview_fp = match app.playback().audio_score().master.chain[0].kind {
        EffectKind::Filter(fp) => fp,
        _ => unreachable!(),
    };
    assert_eq!(preview_fp.env_pattern, 12);
    assert_eq!(app.document().revision(), rev_before);

    // Esc #1 clears search filter; Esc #2 cancels browser and restores slot 23 with ZERO undo trace!
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert!(app
        .projection(&Default::default())
        .groove_browser()
        .is_none());
    assert_eq!(app.document().revision(), rev_before);
    assert_eq!(app.document().dirty(), dirty_before);
    let restored_fp = match app.document().project().device(filter_id).unwrap().1.kind {
        EffectKind::Filter(fp) => fp,
        _ => unreachable!(),
    };
    assert_eq!(restored_fp.env_pattern, 23);

    // 3. Reopen via `Q -> Groove Browser`, search for 32nd-note groove "shutter" (slot 16), press Enter -> single undoable commit!
    app.press_keys([
        cadence_app::KeyStep::text("qg/shutter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app
        .projection(&Default::default())
        .groove_browser()
        .is_none());
    assert_eq!(app.document().revision(), rev_before + 1);
    let committed_fp = match app.document().project().device(filter_id).unwrap().1.kind {
        EffectKind::Filter(fp) => fp,
        _ => unreachable!(),
    };
    assert_eq!(committed_fp.env_pattern, 16);
    assert!(committed_fp.env_node_id.is_none());

    // Single Undo restores slot 23; Redo returns to slot 16!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        match app.document().project().device(filter_id).unwrap().1.kind {
            EffectKind::Filter(fp) => fp.env_pattern,
            _ => unreachable!(),
        },
        23
    );
    app.author(cadence_app::HistoryStep::Redo).unwrap();
    assert_eq!(
        match app.document().project().device(filter_id).unwrap().1.kind {
            EffectKind::Filter(fp) => fp.env_pattern,
            _ => unreachable!(),
        },
        16
    );
    let _ = rev_before_browser;

    // 4. Fork bank groove 16 (`16 Trance Shutter`, res=32, len=16) -> editable project Node!
    //    Verify single atomic undo step AND bit-identical compile_filter_node round-trip!
    let rev_before_fork = app.document().revision();
    app.press_keys(["d"]).unwrap();
    assert_eq!(app.document().revision(), rev_before_fork + 1);
    let forked_fp = match app.document().project().device(filter_id).unwrap().1.kind {
        EffectKind::Filter(fp) => fp,
        _ => unreachable!(),
    };
    let bound_pat_id = forked_fp
        .env_node_id
        .expect("Fork must bind Filter.env_node_id");
    let round_tripped = app
        .document()
        .project()
        .compile_filter_node(bound_pat_id)
        .expect("Forked pattern must compile cleanly");
    assert_eq!(
        round_tripped,
        factory_cat.compiled(16),
        "Fork -> compile_filter_node must preserve exact 32nd-note timing & steps"
    );
    // Single Undo cleanly removes forked node(s) and unbinds env_node_id!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().nodes.is_empty());
    assert!(
        match app.document().project().device(filter_id).unwrap().1.kind {
            EffectKind::Filter(fp) => fp.env_node_id.is_none(),
            _ => unreachable!(),
        }
    );
    app.author(cadence_app::HistoryStep::Redo).unwrap();

    // Export only this phrase. Activation and rebinding are separate actions.
    let before = app.document().project().clone();
    let before_audio = app.playback().audio_score().clone();
    let revision = app.document().revision();
    app.press_keys([
        cadence_app::KeyStep::text("`save filter groove"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Ctrl+u"),
        cadence_app::KeyStep::text("Neon Shutter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let path = "/virtual/presets/custom.grooves.json";
    let exported = mem_io.saved_filter_grooves(path).expect("exported bank");
    assert_eq!(exported.len(), 1);
    assert_eq!(exported.preset(0).name, "00 Neon Shutter");
    assert_eq!(exported.preset(0).category, "Custom");
    assert_eq!(exported.compiled(0), factory_cat.compiled(16));
    assert!(mem_io
        .saved_filter_grooves("/virtual/presets/filter_grooves.json")
        .is_none());
    assert_eq!(
        app.assets().filter_grooves().grooves(),
        factory_cat.grooves()
    );
    assert_eq!(app.document().project(), &before);
    assert_eq!(app.playback().audio_score(), &before_audio);
    assert_eq!(app.document().revision(), revision);

    // Undo still targets the original Fork. The bank remains discoverable for explicit import.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().node(bound_pat_id).is_none());
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::LoadGrooveBank,
    ))
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.assets().filter_grooves().source_path(),
        Some(std::path::Path::new(path))
    );
    assert_eq!(
        app.playback().audio_score().mixer.resolve_filter_groove(0),
        factory_cat.compiled(16)
    );

    // 6. Real-disk override precedence test with a 55-slot external user bank!
    let dir = tempfile::tempdir().unwrap();
    let project_presets = dir.path().join("presets");
    let custom_55: Vec<FilterEnvPreset> = (0u8..55)
        .map(|id| FilterEnvPreset {
            id,
            name: format!("{id:02} External Bank"),
            category: "External".into(),
            resolution: 16,
            length: 4,
            smooth_attack: false,
            steps: vec![127, 0, (id * 2).min(127), 0],
        })
        .collect();
    let bank_path = project_presets.join(cadence_core::filter_patterns::DEFAULT_GROOVE_BANK_FILE);
    cadence_formats::filter_grooves::save_filter_grooves_file(
        &bank_path,
        &custom_55,
        cadence_core::store::WriteMode::CreateNew,
    )
    .unwrap();

    let mut disk_proj = Project::empty();
    let disk_flt = disk_proj.max_id() + 1;
    disk_proj.master.chain.push(EffectDevice {
        id: disk_flt,
        name: "External Filter".into(),
        bypassed: false,
        kind: EffectKind::Filter(FilterPatch {
            env_pattern: 53,
            env_node_id: None,
            env_amount: 2.0,
            ..FilterPatch::default()
        }),
    });
    let song_path = dir.path().join("song.json");
    let disk_lib = cadence_core::sampler::SampleLibrary::from_roots_only(&[], Some(&song_path));
    let mut disk_app = common::app_with_os_io(disk_proj, song_path, disk_lib);
    assert_eq!(
        disk_app.assets().filter_grooves().len(),
        55,
        "project-local 55-slot bank must override 24-slot factory bank"
    );
    disk_app
        .view(cadence_app::ViewOp::SelectEffect { device: disk_flt })
        .unwrap();
    let pat_idx = disk_app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                cadence_app::ControlTarget::Param(cadence_core::params::ParamRef::Effect {
                    param: EffectParam::EnvPattern,
                    ..
                })
            )
        })
        .unwrap();
    disk_app
        .view(cadence_app::Cursor::Control(pat_idx))
        .unwrap();
    disk_app
        .pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
            row: pat_idx,
            delta: 1,
        })
        .unwrap();
    disk_app
        .pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
            row: pat_idx,
            delta: 1,
        })
        .unwrap();
    let stepped_55 = match disk_app
        .document()
        .project()
        .device(disk_flt)
        .unwrap()
        .1
        .kind
    {
        EffectKind::Filter(fp) => fp.env_pattern,
        _ => unreachable!(),
    };
    assert_eq!(
        stepped_55, 54,
        "55-slot external bank must step 53 -> 54 and clamp cleanly at 54"
    );
    assert_eq!(
        disk_app
            .playback()
            .audio_score()
            .mixer
            .resolve_filter_groove(54)
            .active_steps(),
        &[127, 0, 108, 0]
    );

    // 7. Action Palette discovers and launches Browse / Fork / Save Filter Groove from any deck!
    disk_app
        .press_keys([
            cadence_app::KeyStep::stroke("Esc"),
            cadence_app::KeyStep::text("`Browse Filter Grooves"),
            cadence_app::KeyStep::stroke("Enter"),
        ])
        .unwrap();
    assert!(
        disk_app
            .projection(&Default::default())
            .groove_browser()
            .is_some(),
        "Action Palette 'Browse Filter Grooves' must open Groove Browser"
    );
    disk_app.press_keys(["Esc"]).unwrap();
    assert!(disk_app
        .projection(&Default::default())
        .groove_browser()
        .is_none());

    disk_app
        .press_keys([
            cadence_app::KeyStep::text("`Fork Filter Groove to Pattern"),
            cadence_app::KeyStep::stroke("Enter"),
        ])
        .unwrap();
    assert_eq!(disk_app.document().project().nodes.len(), 1);
    disk_app
        .press_keys([
            cadence_app::KeyStep::text("`Save Filter Groove to Bank"),
            cadence_app::KeyStep::stroke("Enter"),
        ])
        .unwrap();
    assert!(
        disk_app
            .projection(&Default::default())
            .value_entry()
            .is_some(),
        "Action Palette 'Save Filter Groove to Bank' must open unified ValueInput prompt"
    );
    let graph = disk_app.document().project().clone();
    let audio = disk_app.playback().audio_score().clone();
    let revision = disk_app.document().revision();
    disk_app
        .press_keys([
            cadence_app::KeyStep::stroke("Ctrl+u"),
            cadence_app::KeyStep::text("Answer"),
            cadence_app::KeyStep::stroke("Enter"),
        ])
        .unwrap();
    let (_, prompt) = disk_app
        .projection(&Default::default())
        .confirm_prompt()
        .unwrap();
    assert!(prompt.contains("55 Answer"));
    assert!(prompt.starts_with("presets/filter_grooves.json\nAdd slot 55"));
    let read_bank =
        || cadence_formats::filter_grooves::load_filter_grooves_file(&bank_path).unwrap();
    assert_eq!(read_bank().grooves(), custom_55);
    disk_app.press_keys(["y"]).unwrap();
    let saved = read_bank();
    assert_eq!(saved.len(), 56);
    assert_eq!(&saved.grooves()[..55], custom_55);
    assert_eq!(saved.compiled(55), saved.compiled(54));
    assert_eq!(disk_app.document().project(), &graph);
    assert_eq!(disk_app.playback().audio_score(), &audio);
    assert_eq!(disk_app.document().revision(), revision);
    assert_eq!(disk_app.assets().filter_grooves().grooves(), custom_55);

    #[cfg(unix)]
    {
        disk_app
            .press_keys([
                cadence_app::KeyStep::text("`Save Filter Groove to Bank"),
                cadence_app::KeyStep::stroke("Enter"),
                cadence_app::KeyStep::stroke("Enter"),
            ])
            .unwrap();
        assert!(disk_app.bindings().confirming());
        let other = dir.path().join("other.grooves.json");
        std::fs::rename(&bank_path, &other).unwrap();
        std::os::unix::fs::symlink(&other, &bank_path).unwrap();
        assert!(disk_app.press_keys(["y"]).is_err());
        assert!(bank_path.is_symlink());
        assert_eq!(read_bank().grooves(), saved.grooves());
        assert_eq!(disk_app.document().project(), &graph);
        assert_eq!(disk_app.playback().audio_score(), &audio);
    }
}

#[test]
fn filter_groove_browser_preserves_clean_dirty_flag_and_cancels_on_alt_jam_and_keep() {
    use cadence_app::MemoryHostIo;
    use cadence_core::mixer::{EffectDevice, EffectKind, FilterPatch};
    use std::sync::Arc;

    let root = repo_root();
    let factory_bytes = std::fs::read(root.join("presets/filter_grooves.json")).unwrap();
    let factory_cat =
        cadence_formats::filter_grooves::parse_filter_grooves_json(&factory_bytes).unwrap();
    let mem_io = Arc::new(MemoryHostIo::new("/virtual"));
    mem_io.set_filter_grooves(factory_cat);

    let mut project = Project::empty();
    let filter_id = project.max_id() + 1;
    project.master.chain.push(EffectDevice {
        id: filter_id,
        name: "Rhythmic Filter".into(),
        bypassed: false,
        kind: EffectKind::Filter(FilterPatch {
            env_pattern: 8,
            env_node_id: None,
            env_amount: 2.0,
            ..FilterPatch::default()
        }),
    });
    let mut app = App::new_with_host_io(
        project,
        PathBuf::from("/virtual/project.json"),
        Arc::clone(&mem_io) as Arc<dyn cadence_app::HostIo>,
    )
    .unwrap();
    app.view(cadence_app::ViewOp::SelectEffect { device: filter_id })
        .unwrap();
    assert!(!app.document().dirty(), "fresh project must start clean");

    // 1. Live preview on a clean document must NOT mark App::dirty() (no false `[+]` badge).
    app.press_keys(["q", "g", "Down"]).unwrap();
    assert!(app
        .projection(&Default::default())
        .groove_browser()
        .is_some());
    let preview_slot = match app.playback().audio_score().master.chain[0].kind {
        EffectKind::Filter(fp) => fp.env_pattern,
        _ => unreachable!(),
    };
    assert_eq!(preview_slot, 9, "moving down should live-preview slot 9");
    assert!(
        !app.document().dirty(),
        "non-destructive Groove Browser live preview must preserve clean dirty() == false"
    );

    // 2. Ctrl+Shift+j (enter Jam) during Groove Browser preview must cancel preview cleanly, restore
    //    slot 8, clear groove_browser state, and enter Jam without leaking slot 9.
    app.key(KeyEvent::new(
        KeyCode::Char('J'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    ))
    .unwrap();
    assert!(
        app.projection(&Default::default())
            .groove_browser()
            .is_none(),
        "Ctrl+Shift+j must close Groove Browser"
    );
    assert!(app.bindings().jamming(), "Ctrl+Shift+j must enter Jam mode");
    let after_jam_toggle = match app.document().project().device(filter_id).unwrap().1.kind {
        EffectKind::Filter(fp) => fp.env_pattern,
        _ => unreachable!(),
    };
    assert_eq!(
        after_jam_toggle, 8,
        "Ctrl+Shift+j must restore pre-preview groove slot 8 instead of leaking slot 9"
    );
    assert!(
        !app.document().dirty(),
        "document remains clean after Ctrl+Shift+j cancel"
    );

    // 3. Exit Jam, make a real post-Jam edit, and trigger request_quit(): because groove_browser
    //    was cleanly cleared on Ctrl+Shift+j, request_quit() must NEVER overwrite the new edit with
    //    a stale pre-Jam snapshot!
    app.press_keys(["Esc"]).unwrap();
    assert!(!app.bindings().jamming());
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::Effect {
            device: filter_id,
            param: cadence_core::mixer::EffectParam::EnvPattern,
        },
        value: 15.0,
    })
    .unwrap();
    assert!(app.document().dirty());
    let quit_out = app.studio(cadence_app::StudioCommand::Quit).unwrap();
    assert!(!quit_out.quit, "dirty post-Jam edit must prompt confirm");
    let after_quit_req = match app.document().project().device(filter_id).unwrap().1.kind {
        EffectKind::Filter(fp) => fp.env_pattern,
        _ => unreachable!(),
    };
    assert_eq!(
        after_quit_req, 15,
        "post-Jam edit must survive request_quit() without stale groove_browser rollback"
    );
    app.press_keys(["Esc"]).unwrap();

    // 4. Alt+* chords (`Alt+c`, `Alt+Enter`) are gated out while Groove Browser is open so they
    //    cannot preempt the modal or strand uncommitted previews; `Esc` restores slot 15 cleanly.
    app.press_keys(["q", "g", "Down"]).unwrap();
    assert!(app
        .projection(&Default::default())
        .groove_browser()
        .is_some());
    assert_eq!(
        match app.playback().audio_score().master.chain[0].kind {
            EffectKind::Filter(fp) => fp.env_pattern,
            _ => unreachable!(),
        },
        16
    );
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::ALT))
        .unwrap();
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT))
        .unwrap();
    assert!(
        app.projection(&Default::default())
            .groove_browser()
            .is_some(),
        "Alt chords must not preempt an open Groove Browser modal"
    );
    app.press_keys(["Esc"]).unwrap();
    assert!(
        app.projection(&Default::default())
            .groove_browser()
            .is_none(),
        "Esc must close Groove Browser cleanly"
    );
    let after_cancel = match app.document().project().device(filter_id).unwrap().1.kind {
        EffectKind::Filter(fp) => fp.env_pattern,
        _ => unreachable!(),
    };
    assert_eq!(
        after_cancel, 15,
        "Esc must restore pre-preview slot 15 without leaking slot 16"
    );
}

#[test]
fn rack_preset_loading_structural_guards_and_jam_readiness() {
    use cadence_core::params::InstrumentParam;
    use cadence_core::rack::ModuleParam;

    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("project.json");
    let lib = SampleLibrary::from_roots_only(&[], Some(&save_path));
    let mut app = common::app_with_os_io(Project::demo(), save_path, lib);

    let synth_id = app
        .document()
        .project()
        .voice_racks()
        .find(|r| !r.voice_patch().unwrap().has_samplers())
        .unwrap()
        .id;
    app.author(cadence_app::RackOp::CreateRack {
        name: "TestSamp".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Sampler)),
    })
    .unwrap();
    let samp_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();
    app.author(cadence_app::RackOp::CreateRack {
        name: "TestKit".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Preset("tr-808".into())),
    })
    .unwrap();
    let kit_id = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();

    // 1. Empty-zone patches are rejected at construction and DTO/JSON decoding; `SetRackPatch`
    //    rejects invalid project-level patches (e.g. non-portable absolute sample paths).
    assert!(RackPatch::from_spec(RackPatchSpec {
        zones: Vec::new(),
        ..RackPatch::default_synth().into_spec()
    })
    .is_err());
    let mut empty_patch_dto =
        cadence_formats::dto::rack::RackPatchDto::from(&RackPatch::default_synth());
    empty_patch_dto.zones.clear();
    assert!(RackPatch::try_from(empty_patch_dto).is_err());
    let empty_zones_file = dir.path().join("empty-zones.preset.json");
    std::fs::write(
        &empty_zones_file,
        br#"{"version":1,"name":"EmptyZones","patch":{"zones":[]}}"#,
    )
    .unwrap();
    assert!(app
        .author(cadence_app::RackOp::LoadPreset {
            rack: synth_id,
            preset: empty_zones_file.display().to_string(),
        })
        .is_err());
    let mut abs_path_patch = RackPatch::default_sampler();
    let abs_sample = dir.path().join("non-portable.wav").display().to_string();
    abs_path_patch.rewrite_sampler_paths(|_, _, path| *path = Some(abs_sample.clone()));
    assert!(app
        .author(cadence_app::RackOp::SetRackPatch {
            rack: synth_id,
            patch: abs_path_patch,
        })
        .is_err());
    app.author(cadence_app::RackOp::SetRackPatch {
        rack: samp_id,
        patch: RackPatch::default_sampler(),
    })
    .unwrap();

    // 2. Corrupt preset files are rejected cleanly and valid `Action::LoadPreset` is undoable.
    let preset_file = dir.path().join("lead.preset.json");
    let mut acid_patch = RackPatch::default_synth();
    acid_patch
        .write_param_native(
            InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            },
            420.0,
        )
        .unwrap();
    cadence_formats::presets::save_preset(
        &preset_file,
        &RackPreset::new("TestLead", Some("Synth".into()), acid_patch),
    )
    .unwrap();

    let corrupt_file = dir.path().join("corrupt.preset.json");
    std::fs::write(&corrupt_file, b"{ broken").unwrap();
    assert!(app
        .author(cadence_app::RackOp::LoadPreset {
            rack: kit_id,
            preset: corrupt_file.display().to_string(),
        })
        .is_err());

    let before_load = app
        .document()
        .project()
        .voice_patch(samp_id)
        .unwrap()
        .clone();
    app.author(cadence_app::RackOp::LoadPreset {
        rack: samp_id,
        preset: preset_file.display().to_string(),
    })
    .unwrap();
    let loaded_cut = app
        .document()
        .project()
        .voice_patch(samp_id)
        .unwrap()
        .read_param_native(InstrumentParam::Module {
            zone: 1,
            module: 2,
            param: ModuleParam::Cutoff,
        })
        .unwrap();
    assert!((loaded_cut - 420.0).abs() < 1.0);
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document().project().voice_patch(samp_id).unwrap(),
        &before_load
    );

    // 3. Save a preset through the native chooser.
    app.studio(StudioCommand::OpenRack(RackRef::Rack(synth_id)))
        .unwrap();
    let saved_out = dir.path().join("saved-synth.preset.json");
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Save),
    ))
    .unwrap();
    app.press_keys(["Down", "Down", "Down"]).unwrap();
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    app.session(request.complete(Some(saved_out.clone())))
        .unwrap();
    app.press_key("Esc").unwrap();
    assert!(saved_out.is_file());

    // 4. Rack sample readiness in Jam rejects unassigned & missing sample paths, and plays once loaded.
    app.author(cadence_app::RackOp::CreateRack {
        name: "UnloadedKit".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Kit)),
    })
    .unwrap();
    let unloaded_kit = app
        .editor()
        .workspace()
        .selection()
        .voice_rack(app.document().project())
        .unwrap();
    app.studio(StudioCommand::OpenRack(RackRef::Rack(unloaded_kit)))
        .unwrap();
    app.studio(cadence_app::StudioCommand::ToggleJam).unwrap();
    assert!(
        app.bindings().jamming(),
        "Enabling Jam enters performance mode"
    );
    let unassigned_err = app.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE));
    assert!(
        unassigned_err.is_err(),
        "Jam must reject Rack with unassigned Sampler module instead of playing silence"
    );
    app.studio(cadence_app::StudioCommand::LeaveJam).unwrap();

    app.author(cadence_app::RackOp::ZoneSetSample {
        rack: Some(unloaded_kit),
        path: "./missing_hit.wav".into(),
    })
    .unwrap();
    app.studio(cadence_app::StudioCommand::ToggleJam).unwrap();
    let jam_err = app.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE));
    assert!(
        jam_err.is_err(),
        "Jam must reject Rack with unavailable sample path"
    );
    app.studio(cadence_app::StudioCommand::LeaveJam).unwrap();

    // Load a synthetic WAV into Zone 1 -> Jam now succeeds.
    let hit_wav = dir.path().join("hit.wav");
    common::write_sine_wav(&hit_wav, 1, 44_100, 400, 440.0, 0.43);
    app.author(cadence_app::RackOp::ZoneSetSample {
        rack: Some(unloaded_kit),
        path: "./hit.wav".into(),
    })
    .unwrap();
    app.studio(cadence_app::StudioCommand::ToggleJam).unwrap();
    let jam_ok = app
        .key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE))
        .unwrap();
    assert!(
        matches!(jam_ok.live_notes.as_slice(), [cadence_app::LiveNoteEvent::On(note)] if note.rack_id == unloaded_kit)
    );
}

fn filter_groove_project_fixture() -> (Project, u64) {
    use cadence_core::mixer::{EffectDevice, EffectKind, FilterPatch};
    let mut project = Project::demo();
    let voice_id = project.voice_racks().next().unwrap().id;
    let filter_id = project.max_id() + 1;
    let mut filter = EffectDevice::filter(filter_id);
    if let EffectKind::Filter(ref mut fp) = filter.kind {
        *fp = FilterPatch {
            cutoff_hz: 900.0,
            resonance: 0.55,
            env_pattern: 5,
            env_node_id: None,
            env_amount: 2.5,
            env_decay_ms: 140.0,
            ..FilterPatch::default()
        };
    }
    project.rack_mut(voice_id).unwrap().chain.push(filter);
    project.validate().unwrap();
    (project, filter_id)
}

#[test]
fn custom_groove_bank_identity_persists_across_reopen_and_warns_on_drift_or_absence() {
    use cadence_app::{SampleRoots, SessionOp, SessionSource};
    use cadence_core::config::UserConfig;
    use cadence_core::filter_patterns::FilterEnvPreset;
    use cadence_core::mixer::LiveFlags;
    use cadence_core::store::WriteMode;
    use std::sync::Arc;

    let root = tempfile::tempdir().unwrap();
    let song_path = root.path().join("song.json");
    let custom_bank_path = root.path().join("presets/custom.grooves.json");
    let (project, filter_id) = filter_groove_project_fixture();
    cadence_formats::project::save_document(&song_path, &project, &LiveFlags::default()).unwrap();

    // Seed an initial external groove at slot 0 so we can export it into slot 5 of presets/custom.grooves.json.
    let seed_dir = tempfile::tempdir().unwrap();
    let seed_bank_path = seed_dir.path().join("seed.grooves.json");
    let custom_groove = FilterEnvPreset {
        id: 5,
        name: "05 Acid Bounce".into(),
        category: "Custom".into(),
        resolution: 16,
        length: 8,
        smooth_attack: false,
        steps: vec![127, 0, 96, 0, 118, 0, 64, 0],
    };
    cadence_formats::filter_grooves::save_filter_grooves_file(
        &seed_bank_path,
        std::slice::from_ref(&custom_groove),
        WriteMode::CreateNew,
    )
    .unwrap();

    let io = cadence::host::FormatsHostIo::default_os();
    let config = UserConfig::default();
    let mut app = App::start_session(
        SessionSource::Open(song_path.clone()),
        Arc::clone(&io),
        &config,
        Vec::new(),
        SampleRoots::Only(Vec::new()),
    )
    .unwrap();
    app.session(SessionOp::LoadGrooveBank {
        path: seed_bank_path.clone(),
    })
    .unwrap();

    // Export slot 5 via SaveFilterGroove -> writes project-local presets/custom.grooves.json.
    app.studio(StudioCommand::BrowseFilterGrooves(Some(filter_id)))
        .unwrap();
    app.press_keys(["s", "Ctrl+u"]).unwrap();
    for ch in "05 Acid Bounce".chars() {
        app.key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))
            .unwrap();
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .unwrap();
    app.press_keys(["Esc"]).unwrap();
    assert!(custom_bank_path.is_file());

    // Activate project-local custom.grooves.json and save song.json.
    app.session(SessionOp::LoadGrooveBank {
        path: "presets/custom.grooves.json".into(),
    })
    .unwrap();
    app.session(SessionOp::Save {
        path: song_path.clone(),
    })
    .unwrap();

    let (saved_project, _) = cadence_formats::project::load_document(&song_path).unwrap();
    let saved_ref = saved_project
        .groove_bank
        .as_ref()
        .expect("saved project must anchor explicit groove_bank");
    assert_eq!(saved_ref.path, "presets/custom.grooves.json");

    // Reopen in a fresh App with zero external preset dirs: slot 5 must compile identically, not neutral.
    let reopened = App::start_session(
        SessionSource::Open(song_path.clone()),
        Arc::clone(&io),
        &config,
        Vec::new(),
        SampleRoots::Only(Vec::new()),
    )
    .unwrap();
    assert!(reopened.assets().filter_grooves().warnings().is_empty());
    let expected_compiled = custom_groove.compile();
    assert_ne!(expected_compiled, CompiledFilterPattern::neutral());
    assert_eq!(
        reopened.assets().filter_grooves().compiled(5),
        expected_compiled
    );
    assert_eq!(
        reopened
            .playback()
            .audio_score()
            .mixer
            .resolve_filter_groove(5),
        expected_compiled
    );

    // Mutate custom.grooves.json on disk -> reopen must warn explicitly about content drift.
    let mutated_groove = FilterEnvPreset {
        steps: vec![127, 40, 0, 120, 0, 80, 0, 40],
        ..custom_groove.clone()
    };
    cadence_formats::filter_grooves::save_filter_grooves_file(
        &custom_bank_path,
        &[mutated_groove],
        WriteMode::Replace,
    )
    .unwrap();
    let drifted = App::start_session(
        SessionSource::Open(song_path.clone()),
        Arc::clone(&io),
        &config,
        Vec::new(),
        SampleRoots::Only(Vec::new()),
    )
    .unwrap();
    assert!(
        drifted
            .assets()
            .filter_grooves()
            .warnings()
            .iter()
            .any(|w| w.contains("changed since save")),
        "expected fingerprint drift warning, got {:?}",
        drifted.assets().filter_grooves().warnings()
    );
    assert!(drifted.status().contains("changed since save"));

    // Delete custom.grooves.json -> reopen must warn explicitly rather than silently falling back.
    std::fs::remove_file(&custom_bank_path).unwrap();
    let missing = App::start_session(
        SessionSource::Open(song_path),
        io,
        &config,
        Vec::new(),
        SampleRoots::Only(Vec::new()),
    )
    .unwrap();
    assert!(
        missing
            .assets()
            .filter_grooves()
            .warnings()
            .iter()
            .any(|w| w.contains("was not found")),
        "expected missing groove bank warning, got {:?}",
        missing.assets().filter_grooves().warnings()
    );
    assert!(missing.status().contains("was not found"));
}

#[test]
fn portable_bundle_embeds_active_groove_bank_and_renders_identically_offline() {
    use cadence_app::{SampleRoots, SessionOp, SessionSource};
    use cadence_core::config::UserConfig;
    use cadence_core::filter_patterns::FilterEnvPreset;
    use cadence_core::mixer::LiveFlags;
    use cadence_core::store::WriteMode;
    use std::sync::Arc;

    let src_root = tempfile::tempdir().unwrap();
    let ext_root = tempfile::tempdir().unwrap();
    let dst_root = tempfile::tempdir().unwrap();
    let song_path = src_root.path().join("song.json");
    let ext_bank_path = ext_root.path().join("acid_live.grooves.json");
    let bundle_dir = dst_root.path().join("portable_song");

    let (project, _) = filter_groove_project_fixture();
    cadence_formats::project::save_document(&song_path, &project, &LiveFlags::default()).unwrap();

    let groove = FilterEnvPreset {
        id: 5,
        name: "05 Acid Strobe".into(),
        category: "Acid".into(),
        resolution: 16,
        length: 8,
        smooth_attack: false,
        steps: vec![127, 0, 0, 110, 0, 95, 127, 0],
    };
    cadence_formats::filter_grooves::save_filter_grooves_file(
        &ext_bank_path,
        std::slice::from_ref(&groove),
        WriteMode::CreateNew,
    )
    .unwrap();

    let io = cadence::host::FormatsHostIo::default_os();
    let config = UserConfig::default();
    let mut app = App::start_session(
        SessionSource::Open(song_path),
        Arc::clone(&io),
        &config,
        Vec::new(),
        SampleRoots::Only(Vec::new()),
    )
    .unwrap();
    app.session(SessionOp::LoadGrooveBank {
        path: ext_bank_path.clone(),
    })
    .unwrap();

    let original_score = app.durable_document().score().clone();
    let original_pcm = render_schedule_pcm(&[(0, &original_score)], 0, 32, Vec::new(), 24_000)
        .unwrap()
        .1;
    let neutral_score = project.compile().unwrap();
    let neutral_pcm = render_schedule_pcm(&[(0, &neutral_score)], 0, 32, Vec::new(), 24_000)
        .unwrap()
        .1;
    assert_ne!(
        original_pcm, neutral_pcm,
        "custom groove slot must audibly differ from neutral fallback"
    );

    // Save portable bundle, then remove the external bank directory completely.
    app.session(SessionOp::SaveBundle {
        dir: bundle_dir.clone(),
    })
    .unwrap();
    assert!(bundle_dir.join("presets/filter_grooves.json").is_file());
    drop(ext_root);
    assert!(!ext_bank_path.exists());

    // Open bundle in an isolated fresh App with zero external preset roots.
    let bundled_app = App::start_session(
        SessionSource::Open(bundle_dir.join("project.json")),
        io,
        &config,
        Vec::new(),
        SampleRoots::Only(Vec::new()),
    )
    .unwrap();
    assert!(bundled_app.assets().filter_grooves().warnings().is_empty());
    assert_eq!(
        bundled_app.assets().filter_grooves().compiled(5),
        groove.compile()
    );
    let bundled_pcm = render_schedule_pcm(
        &[(0, bundled_app.durable_document().score())],
        0,
        32,
        Vec::new(),
        24_000,
    )
    .unwrap()
    .1;
    assert_eq!(
        bundled_pcm, original_pcm,
        "isolated portable bundle offline render must match original byte-for-byte"
    );
}

#[test]
fn take_header_embeds_filter_grooves_for_deterministic_replay_and_export() {
    use cadence_app::{LiveOp, SampleRoots, SessionOp, SessionSource, SwitchIntent};
    use cadence_core::config::UserConfig;
    use cadence_core::filter_patterns::FilterEnvPreset;
    use cadence_core::mixer::LiveFlags;
    use cadence_core::runtime::AudioSnapshot;
    use cadence_core::store::WriteMode;
    use std::sync::Arc;

    let root = tempfile::tempdir().unwrap();
    let song_path = root.path().join("song.json");
    let bank_a_path = root.path().join("bank_a.grooves.json");
    let bank_b_path = root.path().join("bank_b.grooves.json");
    let take_path = root.path().join("session.take.jsonl");

    let (project, _) = filter_groove_project_fixture();
    cadence_formats::project::save_document(&song_path, &project, &LiveFlags::default()).unwrap();

    let groove_a = FilterEnvPreset {
        id: 5,
        name: "05 Bank A Sync".into(),
        category: "Custom".into(),
        resolution: 16,
        length: 8,
        smooth_attack: false,
        steps: vec![127, 0, 120, 0, 0, 100, 0, 90],
    };
    let groove_b = FilterEnvPreset {
        id: 5,
        name: "05 Bank B Flat".into(),
        category: "Custom".into(),
        resolution: 16,
        length: 8,
        smooth_attack: true,
        steps: vec![0, 0, 0, 0, 127, 127, 127, 127],
    };
    cadence_formats::filter_grooves::save_filter_grooves_file(
        &bank_a_path,
        std::slice::from_ref(&groove_a),
        WriteMode::CreateNew,
    )
    .unwrap();
    cadence_formats::filter_grooves::save_filter_grooves_file(
        &bank_b_path,
        std::slice::from_ref(&groove_b),
        WriteMode::CreateNew,
    )
    .unwrap();

    let io = cadence::host::FormatsHostIo::default_os();
    let config = UserConfig::default();
    let mut app = App::start_session(
        SessionSource::Open(song_path),
        Arc::clone(&io),
        &config,
        Vec::new(),
        SampleRoots::Only(Vec::new()),
    )
    .unwrap();
    app.session(SessionOp::LoadGrooveBank { path: bank_a_path })
        .unwrap();

    // Arm take, start playback, record a live toggle so the take seals with events, and save it.
    app.live(LiveOp::TakeArmed(SwitchIntent::Set(true)))
        .unwrap();
    app.live(LiveOp::Play { playing: true }).unwrap();
    let snap_start = AudioSnapshot {
        playing: true,
        absolute_step: 0,
        next_step: 0,
        ..AudioSnapshot::default()
    };
    app.observe_snapshot(&snap_start);
    let lane_id = app.document().project().lanes[0].id;
    app.live(LiveOp::set_lane_muted(lane_id, true)).unwrap();
    app.live(LiveOp::set_lane_muted(lane_id, false)).unwrap();
    let snap_end = AudioSnapshot {
        playing: true,
        absolute_step: 32,
        next_step: 32,
        ..AudioSnapshot::default()
    };
    app.observe_snapshot(&snap_end);
    app.live(LiveOp::Play { playing: false }).unwrap();
    app.session(SessionOp::SaveTake {
        path: Some(take_path.clone()),
    })
    .unwrap();

    let loaded_take = cadence_formats::take::load_take(&take_path).unwrap();
    assert_eq!(loaded_take.header.filter_grooves, vec![groove_a.clone()]);

    // Render take while Bank A is active.
    let wav_a = root.path().join("take_a.wav");
    cadence::host::render_take(
        &mut app,
        &loaded_take,
        0,
        &wav_a,
        24_000,
        WriteMode::CreateNew,
    )
    .unwrap();

    // Swap active session bank to a completely different Bank B, then render the same take again.
    app.session(SessionOp::LoadGrooveBank { path: bank_b_path })
        .unwrap();
    assert_eq!(
        app.assets().filter_grooves().compiled(5),
        groove_b.compile()
    );
    let wav_b = root.path().join("take_b.wav");
    cadence::host::render_take(
        &mut app,
        &loaded_take,
        0,
        &wav_b,
        24_000,
        WriteMode::CreateNew,
    )
    .unwrap();

    assert_eq!(
        std::fs::read(&wav_a).unwrap(),
        std::fs::read(&wav_b).unwrap(),
        "saved take must render identically regardless of active session groove bank"
    );

    // Confirm rendering under Bank B without embedded grooves would differ audibly.
    let mut unembedded = loaded_take;
    unembedded.header.filter_grooves.clear();
    let wav_unembedded = root.path().join("take_bank_b.wav");
    cadence::host::render_take(
        &mut app,
        &unembedded,
        0,
        &wav_unembedded,
        24_000,
        WriteMode::CreateNew,
    )
    .unwrap();
    assert_ne!(
        std::fs::read(&wav_a).unwrap(),
        std::fs::read(&wav_unembedded).unwrap(),
        "Bank A and Bank B must produce audibly distinct filter modulation"
    );
}
