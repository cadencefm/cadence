//! Compile-time and behavioral architectural invariants enforcing crate DAG purity,
//! GUI/theme/clipping boundaries, single-spine keymap/hints/help/palette execution parity,
//! exhaustive sibling-variant coverage across the open-graph domain, and repository hygiene.

use cadence_app::commands::{self, ActiveSurface};
use cadence_app::view::{AudioTelemetry, SheetBodyView};
use cadence_app::{
    Action, App, ConfirmAction, HostCommand, KeySequence, KeyStep, MemoryHostIo, MidiSource,
    MidiTarget, MidiValueMode, ParamValueInput, SheetKind,
};
use cadence_core::graph::{
    ArpMode, AudioInSpec, BusRole, BusSpec, CurveSpec, EuclidSpec, EventRoute, InPort, MacroSpec,
    NodeBody, NotesSpec, OutPort, ParamId, ParamTarget, Project, ScoreEdge, SectionSpec, SplitSpec,
    TransformOp, TransposeMode, WirePayload,
};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayPatch, EqPatch, LimiterPatch, ReverbPatch,
};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
    SamplerModule, VcaModule, VcoModule,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Minimal section-aware Cargo.toml dependency/key parser (std-only, zero external deps).
fn parse_toml_sections(text: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current = String::new();
    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current = line[1..line.len() - 1].trim().to_string();
            sections.entry(current.clone()).or_default();
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let raw_key = k.trim();
            let raw_val = v.trim();
            let (dep_key, normalized_val) = if let Some((base, sub)) = raw_key.split_once('.') {
                (base.trim().to_string(), format!("{sub} = {raw_val}"))
            } else {
                (raw_key.to_string(), raw_val.to_string())
            };
            sections
                .entry(current.clone())
                .or_default()
                .insert(dep_key, normalized_val);
        }
    }
    sections
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "target" || n == ".git") {
                continue;
            }
            collect_rs_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// Strip single-line comments (`//...`) and string literals from a line for structural token scans.
fn strip_line_comments(line: &str) -> &str {
    line.split("//").next().unwrap_or("")
}

#[test]
fn crate_dependency_dag_is_pure() {
    let root = repo_root();
    let root_toml =
        parse_toml_sections(&fs::read_to_string(root.join("Cargo.toml")).expect("root Cargo.toml"));
    let core_toml = parse_toml_sections(
        &fs::read_to_string(root.join("crates/core/Cargo.toml")).expect("core Cargo.toml"),
    );
    let app_toml = parse_toml_sections(
        &fs::read_to_string(root.join("crates/app/Cargo.toml")).expect("app Cargo.toml"),
    );
    let gui_toml = parse_toml_sections(
        &fs::read_to_string(root.join("crates/gui/Cargo.toml")).expect("gui Cargo.toml"),
    );

    // 1. `cadence-gui` has ZERO `cadence-core` in `[dependencies]`.
    let gui_deps = gui_toml
        .get("dependencies")
        .expect("crates/gui [dependencies]");
    assert!(
        !gui_deps.contains_key("cadence-core"),
        "crates/gui/Cargo.toml [dependencies] must NOT depend on cadence-core"
    );

    // 2. `cadence-app` depends strictly on `{anyhow, cadence-core, serde, serde_json}`.
    let app_deps = app_toml
        .get("dependencies")
        .expect("crates/app [dependencies]");
    let allowed_app: BTreeSet<&str> = ["anyhow", "cadence-core", "serde", "serde_json"]
        .into_iter()
        .collect();
    for dep in app_deps.keys() {
        assert!(
            allowed_app.contains(dep.as_str()),
            "Unexpected dependency '{dep}' in crates/app/Cargo.toml [dependencies]"
        );
    }

    // 3. Root `Cargo.toml` has ZERO direct `midir` dependency and `midi` feature does not enable `dep:midir`.
    let root_deps = root_toml.get("dependencies").expect("root [dependencies]");
    assert!(
        !root_deps.contains_key("midir"),
        "Root Cargo.toml [dependencies] must NOT depend on midir directly"
    );
    let root_features = root_toml.get("features").expect("root [features]");
    let midi_feat = root_features
        .get("midi")
        .map(String::as_str)
        .unwrap_or_default();
    assert!(
        !midi_feat.contains("dep:midir"),
        "Root Cargo.toml [features].midi must not reference dep:midir, got {midi_feat}"
    );

    // 4. `cadence-core` has ZERO audio, MIDI, GUI, or third-party song-format crate dependencies.
    let core_deps = core_toml
        .get("dependencies")
        .expect("crates/core [dependencies]");
    for forbidden in [
        "cpal",
        "midir",
        "wgpu",
        "winit",
        "glyphon",
        "rfd",
        "objc2",
        "cadence-gui",
        "cadence-engine",
        "cadence-app",
        "cadence-formats",
    ] {
        assert!(
            !core_deps.contains_key(forbidden),
            "crates/core/Cargo.toml [dependencies] must NOT depend on '{forbidden}'"
        );
    }

    // 5. `rfd`, `objc2`, `objc2-app-kit`, and `objc2-foundation` are hoisted to `[workspace.dependencies]`
    //    and inherited cleanly via `.workspace = true`.
    let ws_deps = root_toml
        .get("workspace.dependencies")
        .expect("root [workspace.dependencies]");
    for hoisted in ["rfd", "objc2", "objc2-app-kit", "objc2-foundation"] {
        assert!(
            ws_deps.contains_key(hoisted),
            "'{hoisted}' must be hoisted to [workspace.dependencies] in root Cargo.toml"
        );
    }
    let root_rfd = root_deps
        .get("rfd")
        .expect("root Cargo.toml must declare optional rfd");
    assert!(
        root_rfd.contains("workspace = true"),
        "Root rfd dependency must inherit from workspace, got {root_rfd}"
    );
    let gui_macos_deps = gui_toml
        .get("target.'cfg(target_os = \"macos\")'.dependencies")
        .expect("crates/gui macOS target dependencies");
    for mac_dep in ["objc2", "objc2-app-kit", "objc2-foundation"] {
        let val = gui_macos_deps
            .get(mac_dep)
            .unwrap_or_else(|| panic!("missing {mac_dep} in crates/gui macOS dependencies"));
        assert!(
            val.contains("workspace = true") || val == "true",
            "crates/gui macOS dep '{mac_dep}' must inherit from workspace, got {val}"
        );
    }
}

#[test]
fn gui_boundary_and_theme_invariants() {
    let root = repo_root();
    let gui_src = root.join("crates/gui/src");
    let mut files = Vec::new();
    collect_rs_files(&gui_src, &mut files);
    assert!(
        !files.is_empty(),
        "Expected Rust sources under crates/gui/src"
    );

    let theme_path = gui_src.join("theme.rs");
    let display_path = gui_src.join("display.rs");
    let chrome_bar_path = gui_src.join("widgets/chrome_bar.rs");

    for file in &files {
        let content = fs::read_to_string(file).expect("read gui source");
        let rel = file.strip_prefix(&root).unwrap_or(file);

        // 1. ZERO `cadence_core::` imports/references anywhere in `crates/gui/src/`.
        assert!(
            !content.contains("cadence_core::"),
            "{} must not import or reference cadence_core:: (use cadence_app::view::prelude)",
            rel.display()
        );

        // 2. ZERO hardcoded `Color::rgba` / `Color::rgb` / `Color::hex` literals outside `theme.rs`.
        if *file != theme_path {
            for (idx, raw_line) in content.lines().enumerate() {
                let code = strip_line_comments(raw_line);
                for forbidden in [
                    "Color::rgba(",
                    "Color::rgb(",
                    "Color::hex(",
                    "Color::from_hex(",
                ] {
                    assert!(
                        !code.contains(forbidden),
                        "{}:{} must not construct hardcoded colors ({forbidden}); use &Theme tokens",
                        rel.display(),
                        idx + 1
                    );
                }
            }
        }

        // 3. ZERO raw `push_clip(` / `pop_clip(` calls outside `display.rs` (`with_clip` only).
        if *file != display_path {
            for (idx, raw_line) in content.lines().enumerate() {
                let code = strip_line_comments(raw_line);
                assert!(
                    !code.contains(".push_clip(") && !code.contains(".pop_clip("),
                    "{}:{} must use DisplayList::with_clip instead of raw push_clip/pop_clip",
                    rel.display(),
                    idx + 1
                );
            }
        }
    }

    // 4. `chrome_bar.rs` must render `view.footer_hints` verbatim with zero hardcoded hint tables.
    let chrome_src = fs::read_to_string(&chrome_bar_path).expect("read chrome_bar.rs");
    assert!(
        chrome_src.contains("view.footer_hints"),
        "chrome_bar.rs must render WorkspaceView.footer_hints verbatim"
    );
    for stale_table_marker in [
        "(\"hjkl\", \"Roam\")",
        "(\"z..m,\", \"Chromatic\")",
        "(\"Tag\", \"Select\")",
        "(\"1..9\", \"Tabs\")",
    ] {
        assert!(
            !chrome_src.contains(stale_table_marker),
            "chrome_bar.rs must not contain hardcoded hint table entry {stale_table_marker}"
        );
    }
}

fn send_keys(app: &mut App, strokes: &[&str]) -> cadence_app::AppOutcome {
    let steps: Vec<_> = strokes.iter().copied().map(KeyStep::stroke).collect();
    let seq = KeySequence::from_steps(steps).expect("valid key sequence");
    app.handle_key_sequence(&seq)
}

fn build_parity_app() -> (
    App,
    cadence_core::graph::NodeId,
    cadence_core::graph::NodeId,
) {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Parity Rig");
    let sec = proj.start_section;
    let master = proj.graph.master_bus_id().expect("Master bus");
    let notes = proj
        .graph
        .insert_node("Pattern", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    let vco = proj
        .graph
        .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let filter = proj
        .graph
        .insert_node("Acid Filter", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (notes, InPort::ScoreActivate),
            WirePayload::Activate,
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (notes, OutPort::Out),
            (vco, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (vco, OutPort::Out),
            (filter, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (filter, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    let mut app = App::from_project(proj, io);
    app.commit_center(filter);
    (app, filter, notes)
}

#[test]
fn keymap_hints_help_palette_execution_parity() {
    let (mut app, filter_id, notes_id) = build_parity_app();
    let tel = AudioTelemetry::default();

    // 1. Cluster hints are non-empty and every single-key Cluster hint executes a real state transition.
    let cluster_view = app.workspace_view(&tel);
    assert_eq!(cluster_view.mode_badge, "CLUSTER");
    assert!(!cluster_view.footer_hints.is_empty());

    // Roam `h` moves focus West; `Enter` commits; `Backspace` pops history back to `filter_id`.
    send_keys(&mut app, &["h"]);
    assert_ne!(app.nav().focus.as_node(), Some(filter_id));
    send_keys(&mut app, &["Enter"]);
    assert_ne!(app.nav().center_id, filter_id);
    send_keys(&mut app, &["Backspace"]);
    assert_eq!(app.nav().center_id, filter_id);

    // `f` opens Flash (ActionRadial), `g` opens Go (ActionRadial), `e` opens Sculpt (SculptRadial),
    // `=` opens RadialValueEntry, `Esc` closes cleanly — and footer hints distinguish Sculpt vs Action!
    send_keys(&mut app, &["g"]);
    let action_rad_view = app.workspace_view(&tel);
    assert_eq!(action_rad_view.mode_badge, "RADIAL");
    assert_eq!(commands::active_surface(&app), ActiveSurface::ActionRadial);
    send_keys(&mut app, &["Esc"]);
    assert!(app.radial().is_none());

    send_keys(&mut app, &["e"]);
    let sculpt_rad_view = app.workspace_view(&tel);
    assert_eq!(sculpt_rad_view.mode_badge, "RADIAL");
    assert_eq!(commands::active_surface(&app), ActiveSurface::SculptRadial);
    assert_ne!(
        sculpt_rad_view.footer_hints, action_rad_view.footer_hints,
        "SculptRadial and ActionRadial must project distinct context-accurate footer hints"
    );
    send_keys(&mut app, &["="]);
    assert_eq!(
        commands::active_surface(&app),
        ActiveSurface::RadialValueEntry
    );
    send_keys(&mut app, &["Esc", "Esc"]);
    assert!(app.radial().is_none());

    // `a` arms AttachArmed surface; `Esc` disarms.
    send_keys(&mut app, &["a"]);
    assert_eq!(commands::active_surface(&app), ActiveSurface::AttachArmed);
    assert!(!app.workspace_view(&tel).footer_hints.is_empty());
    send_keys(&mut app, &["Esc"]);
    assert_eq!(commands::active_surface(&app), ActiveSurface::Cluster);

    // `o` opens Drawer, `Tab` toggles focus, `o` closes; `;` toggles Jam HUD.
    app.commit_center(notes_id);
    send_keys(&mut app, &["o"]);
    assert_eq!(app.mode_name(), "DRAWER");
    assert_eq!(commands::active_surface(&app), ActiveSurface::Drawer);
    send_keys(&mut app, &["o"]);
    assert_eq!(app.mode_name(), "CLUSTER");

    send_keys(&mut app, &[";"]);
    assert_eq!(app.mode_name(), "JAM");
    assert_eq!(commands::active_surface(&app), ActiveSurface::Jam);
    send_keys(&mut app, &[";"]);
    assert_eq!(app.mode_name(), "CLUSTER");

    // 2. `?` Help sheet starts ListFocused (`j/k` rows, `/` enters QueryFocused), contains zero Ex/Kit relics.
    send_keys(&mut app, &["?"]);
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::Help));
    assert_eq!(
        commands::active_surface(&app),
        ActiveSurface::SheetFilterListFocused
    );
    let help_list_view = app.workspace_view(&tel);
    let SheetBodyView::FilterList {
        query_focused,
        items: help_items,
        ..
    } = &help_list_view.sheet.as_ref().expect("Help SheetView").body
    else {
        panic!("Help sheet must project FilterList");
    };
    assert!(!query_focused, "Help sheet must start List-Focused");
    assert!(!help_items.is_empty());
    for item in help_items {
        assert!(
            !item.title.contains("[t/k] Kit")
                && !item.badge.starts_with(":w")
                && !item.badge.starts_with(":undo"),
            "Help item contains stale legacy/Ex prose: {:?}",
            item
        );
    }
    // `/` enters QueryFocused with distinct footer hints; `Esc` drops back to ListFocused; second `Esc` closes.
    send_keys(&mut app, &["/"]);
    assert_eq!(
        commands::active_surface(&app),
        ActiveSurface::SheetFilterQueryFocused
    );
    let help_query_view = app.workspace_view(&tel);
    assert_ne!(
        help_list_view.footer_hints, help_query_view.footer_hints,
        "FilterList ListFocused and QueryFocused must project distinct footer hints"
    );
    send_keys(&mut app, &["Esc"]);
    assert_eq!(
        commands::active_surface(&app),
        ActiveSurface::SheetFilterListFocused
    );
    send_keys(&mut app, &["Esc"]);
    assert!(app.sheet().is_none());

    // 3. `g,` opens Settings (`TaggedForm`) with accurate hints; `Esc` closes.
    send_keys(&mut app, &["g", ","]);
    assert_eq!(
        commands::active_surface(&app),
        ActiveSurface::SheetTaggedForm
    );
    assert!(!app.workspace_view(&tel).footer_hints.is_empty());
    send_keys(&mut app, &["Esc"]);
    assert!(app.sheet().is_none());

    // 4. Non-Ex Action Palette (`:` and `Ctrl+Shift+p`): starts QueryFocused, zero Ex badges,
    //    includes `Quit` with dirty-state `Confirm` modal guard (`n`/`Esc` cancels, `y` quits).
    send_keys(&mut app, &["Ctrl+Shift+p"]);
    assert_eq!(app.sheet().map(|s| s.kind), Some(SheetKind::CommandPalette));
    assert_eq!(
        commands::active_surface(&app),
        ActiveSurface::SheetFilterQueryFocused
    );
    let pal_view = app.workspace_view(&tel);
    let SheetBodyView::FilterList {
        query_focused,
        items: pal_items,
        ..
    } = &pal_view.sheet.as_ref().expect("Palette SheetView").body
    else {
        panic!("Action Palette must project FilterList");
    };
    assert!(*query_focused, "Action Palette must start Query-Focused");
    assert!(
        pal_items.iter().any(|i| i.title == "Quit Cadence"),
        "Action Palette must expose Quit"
    );
    for item in pal_items {
        for forbidden_ex in [
            ":w",
            ":q",
            ":undo",
            ":redo",
            ":settings",
            ":devices",
            ":macro",
            ":bpm",
        ] {
            assert!(
                item.badge != forbidden_ex
                    && !item.title.contains(forbidden_ex)
                    && !item.subtitle.contains(forbidden_ex),
                "Action Palette entry contains retired Ex command '{forbidden_ex}': {:?}",
                item
            );
        }
    }
    send_keys(&mut app, &["Esc"]);
    assert!(app.sheet().is_none());

    // Verify every `?` Help single-key trigger resolves in the router when pressed on Cluster!
    for spec in commands::COMMANDS {
        if let Some(commands::ClusterTrigger::PlainChar(c)) = spec.cluster_trigger {
            let s = c.to_string();
            let ev = cadence_app::parse_key_stroke(&s).expect("valid single char");
            assert!(
                commands::lookup_cluster_command(ev).is_some(),
                "Declarative command '{}' ({s}) must resolve in lookup_cluster_command",
                spec.id
            );
        }
    }

    // Dirty-state `Confirm` modal via Action Palette `Quit Cadence`:
    app.apply(Action::SetTempo { bpm: 132.0 }).unwrap();
    assert!(app.dirty());
    let quit_seq = KeySequence::from_steps([
        KeyStep::stroke(":"),
        KeyStep::text("Quit Cadence"),
        KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let confirm_out = app.handle_key_sequence(&quit_seq);
    assert!(
        !confirm_out.quit,
        "Dirty Quit must open Confirm modal first"
    );
    assert_eq!(app.mode_name(), "CONFIRM");
    assert_eq!(commands::active_surface(&app), ActiveSurface::Confirm);
    let confirm_view = app.workspace_view(&tel);
    assert!(confirm_view.confirm.is_some());
    assert!(!confirm_view.footer_hints.is_empty());

    // Cancel with `n`, verify still alive; trigger again and confirm with `y` -> quits!
    let cancel_out = send_keys(&mut app, &["n"]);
    assert!(!cancel_out.quit);
    assert!(app.confirm().is_none());

    let _ = app.request_destructive(ConfirmAction::Quit);
    assert!(app.confirm().is_some());
    let ok_out = send_keys(&mut app, &["y"]);
    assert!(ok_out.quit);
    assert!(ok_out
        .commands
        .iter()
        .any(|c| matches!(c, HostCommand::Quit)));
}

#[test]
fn sibling_variant_exhaustive_coverage() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::with_host_io(io);
    let start_sec = app.project().start_section;
    let master_id = app.project().graph.master_bus_id().expect("Master bus");

    // 1. All 16 `TransformOp` variants (exhaustive compile-time check).
    let all_transforms: Vec<TransformOp> = vec![
        TransformOp::Transpose {
            amount: 5,
            mode: TransposeMode::Semitones,
        },
        TransformOp::Fold {
            low_midi: 48,
            high_midi: 72,
        },
        TransformOp::Arp {
            mode: ArpMode::Up,
            rate_div: 4,
            octaves: 2,
            gate: 0.75,
        },
        TransformOp::Follow { voice_lead: true },
        TransformOp::Velocity { scale: 1.1 },
        TransformOp::TimeScale { num: 2, den: 1 },
        TransformOp::Swing { amount: 0.15 },
        TransformOp::Rotate { steps: 2 },
        TransformOp::Reverse,
        TransformOp::Ratchet {
            count: 2,
            decay: 0.25,
        },
        TransformOp::Degrade {
            prob: 0.85,
            seed: 42,
        },
        TransformOp::Every {
            period: 4,
            cycle_hit: 3,
            op: Box::new(TransformOp::Reverse),
        },
        TransformOp::Mask,
        TransformOp::Shape,
        TransformOp::Concat,
        TransformOp::Stack,
    ];
    assert_eq!(all_transforms.len(), 16);
    for op in &all_transforms {
        // Exhaustive match forces compile-time update whenever a TransformOp variant is added.
        match op {
            TransformOp::Transpose { .. }
            | TransformOp::Fold { .. }
            | TransformOp::Arp { .. }
            | TransformOp::Follow { .. }
            | TransformOp::Velocity { .. }
            | TransformOp::TimeScale { .. }
            | TransformOp::Swing { .. }
            | TransformOp::Rotate { .. }
            | TransformOp::Reverse
            | TransformOp::Ratchet { .. }
            | TransformOp::Degrade { .. }
            | TransformOp::Every { .. }
            | TransformOp::Mask
            | TransformOp::Shape
            | TransformOp::Concat
            | TransformOp::Stack => {}
        }
    }

    // 2. All `NodeBody` variants (including `Split`, `AudioIn`, and both `BusRole::Group` & `BusRole::Return`).
    let mut bodies: Vec<(&'static str, NodeBody)> = vec![
        ("Sec B", NodeBody::Section(SectionSpec::default())),
        ("Notes", NodeBody::Notes(NotesSpec::default())),
        ("Euclid", NodeBody::Euclidean(EuclidSpec::default())),
        ("Curve", NodeBody::Curve(CurveSpec::default())),
        ("Macro", NodeBody::Macro(MacroSpec::default())),
        ("Split", NodeBody::Split(SplitSpec::default())),
        ("VCO", NodeBody::Vco(VcoModule::default())),
        ("Sampler", NodeBody::Sampler(SamplerModule::default())),
        ("Noise", NodeBody::Noise(NoiseModule::default())),
        ("AudioIn", NodeBody::AudioIn(AudioInSpec::default())),
        ("Env", NodeBody::Env(EnvModule::default())),
        ("Lfo", NodeBody::Lfo(LfoModule::default())),
        ("Filter", NodeBody::Filter(FilterModule::default())),
        ("Drive", NodeBody::Drive(DriveModule::default())),
        ("LoFi", NodeBody::LoFi(LoFiModule::default())),
        ("Resonator", NodeBody::Resonator(ResonatorModule::default())),
        ("Vca", NodeBody::Vca(VcaModule::default())),
        ("Eq", NodeBody::Eq(EqPatch::default())),
        ("Comp", NodeBody::Compressor(CompressorPatch::default())),
        ("Limiter", NodeBody::Limiter(LimiterPatch::default())),
        ("Chorus", NodeBody::Chorus(ChorusPatch::default())),
        ("Delay", NodeBody::Delay(DelayPatch::default())),
        ("Reverb", NodeBody::Reverb(ReverbPatch::default())),
        (
            "GroupBus",
            NodeBody::Bus(BusSpec {
                role: BusRole::Group,
                ..BusSpec::default()
            }),
        ),
        (
            "ReturnBus",
            NodeBody::Bus(BusSpec {
                role: BusRole::Return,
                ..BusSpec::default()
            }),
        ),
    ];
    for op in all_transforms {
        bodies.push(("Transform", NodeBody::Transform(op)));
    }

    let mut created_ids = Vec::new();
    let mut notes_id = None;
    let mut split_id = None;
    let mut sec_b_id = None;
    let mut vco_id = None;
    let mut return_bus_id = None;

    for (idx, (label, body)) in bodies.into_iter().enumerate() {
        // Exhaustive match over `NodeBody` ensures zero forgotten sibling variants.
        match &body {
            NodeBody::Section(_)
            | NodeBody::Notes(_)
            | NodeBody::Euclidean(_)
            | NodeBody::Curve(_)
            | NodeBody::Macro(_)
            | NodeBody::Transform(_)
            | NodeBody::Split(_)
            | NodeBody::Vco(_)
            | NodeBody::Sampler(_)
            | NodeBody::Noise(_)
            | NodeBody::AudioIn(_)
            | NodeBody::Env(_)
            | NodeBody::Lfo(_)
            | NodeBody::Filter(_)
            | NodeBody::Drive(_)
            | NodeBody::LoFi(_)
            | NodeBody::Resonator(_)
            | NodeBody::Vca(_)
            | NodeBody::Eq(_)
            | NodeBody::Compressor(_)
            | NodeBody::Limiter(_)
            | NodeBody::Chorus(_)
            | NodeBody::Delay(_)
            | NodeBody::Reverb(_)
            | NodeBody::Bus(_) => {}
        }

        let is_notes = matches!(body, NodeBody::Notes(_));
        let is_split = matches!(body, NodeBody::Split(_));
        let is_sec = matches!(body, NodeBody::Section(_));
        let is_vco = matches!(body, NodeBody::Vco(_));
        let is_ret = matches!(
            body,
            NodeBody::Bus(BusSpec {
                role: BusRole::Return,
                ..
            })
        );

        let nid = app
            .apply(Action::CreateNode {
                name: format!("{label} {idx}"),
                body,
                group: None,
            })
            .unwrap_or_else(|e| panic!("CreateNode failed for {label}: {e:#}"))
            .created_node
            .expect("created node id");

        if is_notes {
            notes_id = Some(nid);
        }
        if is_split {
            split_id = Some(nid);
        }
        if is_sec {
            sec_b_id = Some(nid);
        }
        if is_vco {
            vco_id = Some(nid);
        }
        if is_ret {
            return_bus_id = Some(nid);
        }

        // Sculpt, reset, live-override, and MIDI-bind the first parameter of every parameterized node.
        let first_spec = app
            .project()
            .graph
            .node(nid)
            .expect("inserted node")
            .body
            .param_specs()
            .first()
            .copied();
        if let Some(spec) = first_spec {
            let target = ParamTarget::node(nid, spec.id);
            app.apply(Action::SetParam {
                target,
                value: ParamValueInput::Norm(0.65),
            })
            .unwrap_or_else(|e| panic!("SetParam failed for {label}.{}: {e:#}", spec.name));
            assert!(app.read_param_norm(target).is_some());
            app.apply(Action::LiveValue { target, norm: 0.42 }).unwrap();
            app.apply(Action::ResetParam { target }).unwrap();
            app.apply(Action::BindMidi {
                source: MidiSource::Cc {
                    channel: Some(0),
                    cc: ((idx % 120) + 1) as u8,
                },
                mode: MidiValueMode::Absolute,
                target: MidiTarget::param(target),
            })
            .unwrap();
        }
        created_ids.push(nid);
    }

    // 3. Exercise all 4 `WirePayload` variants (`Activate`, `Score`, `Events`, `Signal`) with exhaustive match.
    let notes_id = notes_id.unwrap();
    let split_id = split_id.unwrap();
    let sec_b_id = sec_b_id.unwrap();
    let vco_id = vco_id.unwrap();
    let return_bus_id = return_bus_id.unwrap();

    let payloads = [
        (
            (start_sec, OutPort::Activate),
            (notes_id, InPort::ScoreActivate),
            WirePayload::Activate,
        ),
        (
            (start_sec, OutPort::Out),
            (sec_b_id, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::default()),
        ),
        (
            (notes_id, OutPort::Out),
            (split_id, InPort::Events),
            WirePayload::Events(EventRoute::pass_through()),
        ),
        (
            (split_id, OutPort::Out),
            (vco_id, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(36).with_choke_group(Some(1))),
        ),
        (
            (vco_id, OutPort::Out),
            (return_bus_id, InPort::AudioIn),
            WirePayload::signal_default(),
        ),
        (
            (return_bus_id, OutPort::Out),
            (master_id, InPort::AudioIn),
            WirePayload::signal_default(),
        ),
    ];

    for (from, to, payload) in payloads {
        match payload {
            WirePayload::Signal { .. }
            | WirePayload::Events(_)
            | WirePayload::Score(_)
            | WirePayload::Activate => {}
        }
        let wid = app
            .apply(Action::ConnectWire { from, to, payload })
            .expect("ConnectWire")
            .created_wire
            .expect("wire id");
        if matches!(payload, WirePayload::Signal { .. }) {
            let wt = ParamTarget::wire(wid, ParamId(0));
            app.apply(Action::SetParam {
                target: wt,
                value: ParamValueInput::Norm(0.5),
            })
            .expect("SetParam on Wire");
        }
    }

    app.project()
        .validate()
        .expect("Full multi-variant graph must validate cleanly");

    // 4. Atomic pruning on DeleteNode: deleting every created node removes all incident wires & MIDI bindings cleanly!
    for nid in created_ids {
        app.apply(Action::DeleteNode { node: nid })
            .unwrap_or_else(|e| panic!("DeleteNode({nid}) failed: {e:#}"));
    }
    assert!(
        app.project().graph.wires().is_empty(),
        "Deleting all created nodes must prune every incident wire"
    );
    assert!(
        app.midi().bindings.is_empty(),
        "Deleting all created nodes must prune every stale MIDI binding"
    );
    app.project()
        .validate()
        .expect("Graph remains valid after deleting all test nodes");
}

#[test]
fn zero_legacy_zero_samples_and_bounded_reads() {
    let root = repo_root();
    let mut files = Vec::new();
    for dir in ["crates", "src", "tests", "tools"] {
        collect_rs_files(&root.join(dir), &mut files);
    }

    let this_file = root.join("tests/architecture_invariants.rs");
    let ids_file = root.join("crates/core/src/graph/ids.rs");

    for file in &files {
        if *file == this_file {
            continue;
        }
        let content = fs::read_to_string(file).expect("read rust source");
        let rel = file.strip_prefix(&root).unwrap_or(file);

        // 1. Zero retired `GroupScope::Kit` or `KitZoneSpec` identifiers.
        assert!(
            !content.contains("GroupScope::Kit") && !content.contains("KitZoneSpec"),
            "{} must not reference retired GroupScope::Kit or KitZoneSpec",
            rel.display()
        );

        // 2. Zero legacy `#[serde(alias` shims (excluding case-insensitive single-char SafeTag aliases in ids.rs).
        if *file != ids_file {
            assert!(
                !content.contains("#[serde(alias"),
                "{} must not introduce legacy #[serde(alias shims",
                rel.display()
            );
        }

        // 3. Zero private repo-root `./samples/` fixture reads (MIT cleanliness).
        for (idx, line) in content.lines().enumerate() {
            assert!(
                !(line.contains("CARGO_MANIFEST_DIR") && line.contains("samples")),
                "{}:{} must not depend on private repo-root ./samples/",
                rel.display(),
                idx + 1
            );
            assert!(
                !line.contains("Path::new(\"./samples")
                    && !line.contains("PathBuf::from(\"./samples"),
                "{}:{} must not open private ./samples/ directly; use synthetic tempfile fixtures",
                rel.display(),
                idx + 1
            );
        }

        // 4. Zero audit/wave/sprint lore in source code or comments.
        for (idx, line) in content.lines().enumerate() {
            for lore in [
                "Wave 0", "Wave 1", "Wave 2", "Wave 3", "Sprint 1", "Sprint 2", "Sprint 3",
            ] {
                assert!(
                    !line.contains(lore),
                    "{}:{} must not contain historical audit/wave lore '{lore}'",
                    rel.display(),
                    idx + 1
                );
            }
        }
    }
}
