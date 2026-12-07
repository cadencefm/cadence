//! Behavioral architectural invariants enforcing single-spine keymap/hints/help/palette
//! execution parity, exhaustive sibling-variant coverage across the open-graph domain,
//! and lightweight theme/chrome/samples hygiene that `rustc` cannot check directly.

use cadence_app::commands::{self, ActiveSurface, CommandCategory};
use cadence_app::view::{AudioTelemetry, LensBodyView, SheetBodyView, SoundstageMacroLensView};
use cadence_app::{
    Action, App, ConfirmAction, HostCommand, KeySequence, KeyStep, LensKind, MemoryHostIo,
    MidiSource, MidiTarget, MidiValueMode, ParamValueInput, SheetKind, WorkspaceMode,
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
use cadence_core::store::read_bounded;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_SOURCE_INSPECT_BYTES: u64 = 4 * 1024 * 1024;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_source_bounded(path: &Path) -> String {
    let bytes = read_bounded(path, MAX_SOURCE_INSPECT_BYTES).expect("bounded source read");
    String::from_utf8(bytes).expect("valid UTF-8 Rust source")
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

fn strip_line_comments(line: &str) -> &str {
    line.split("//").next().unwrap_or("")
}

#[test]
fn gui_theme_chrome_and_private_samples_hygiene() {
    let root = repo_root();

    // 1. ZERO hardcoded `Color::rgb/rgba/hex` literals outside `crates/gui/src/theme.rs`.
    let gui_src = root.join("crates/gui/src");
    let mut gui_files = Vec::new();
    collect_rs_files(&gui_src, &mut gui_files);
    assert!(
        !gui_files.is_empty(),
        "Expected Rust sources under crates/gui/src"
    );
    let theme_path = gui_src.join("theme.rs");
    for file in &gui_files {
        let content = read_source_bounded(file);
        let rel = file.strip_prefix(&root).unwrap_or(file);
        for (idx, raw_line) in content.lines().enumerate() {
            let code = strip_line_comments(raw_line);
            assert!(
                !code.contains("cadence_core::"),
                "{}:{} must not import cadence_core:: directly; consume cadence_app::view::prelude",
                rel.display(),
                idx + 1
            );
            if *file == theme_path {
                continue;
            }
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

    // 2. `chrome_bar.rs` renders `view.footer_hints` verbatim with zero hardcoded hint tables.
    let chrome_src = read_source_bounded(&gui_src.join("widgets/chrome_bar.rs"));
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

    // 3. Zero private repo-root `./samples/` fixture reads (MIT cleanliness).
    let mut all_files = Vec::new();
    for dir in ["crates", "src", "tests", "tools"] {
        collect_rs_files(&root.join(dir), &mut all_files);
    }
    let this_file = root.join("tests/architecture_invariants.rs");
    for file in &all_files {
        if *file == this_file {
            continue;
        }
        let content = read_source_bounded(file);
        let rel = file.strip_prefix(&root).unwrap_or(file);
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
    let _mac = proj
        .graph
        .insert_node("Sweep Macro", NodeBody::Macro(MacroSpec::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (notes, InPort::ScoreActivate),
            WirePayload::activate_default(),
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

    // 1. Starfield Map hints are non-empty and every single-key hint executes a real state transition.
    let cluster_view = app.workspace_view(&tel);
    assert_eq!(cluster_view.mode_badge, "MAP");
    assert!(!cluster_view.footer_hints.is_empty());

    // Roam `h` moves focus West; `Enter` commits; `Backspace` pops history back to `filter_id`.
    send_keys(&mut app, &["h"]);
    assert_ne!(app.nav().focus.as_node(), Some(filter_id));
    send_keys(&mut app, &["Enter"]);
    assert_ne!(app.nav().center_id, filter_id);
    send_keys(&mut app, &["Backspace"]);
    assert_eq!(app.nav().center_id, filter_id);

    // `f` opens Flash, `g` opens Go (ActionRadial), `e` opens Sculpt (SculptRadial),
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

    // `o` dives into Full-Stage Lens (`PhraseBloom` on `Notes`), second `o` pops back to `MAP`; `;` toggles Jam HUD.
    app.commit_center(notes_id);
    send_keys(&mut app, &["o"]);
    assert_eq!(app.mode_name(), "LENS");
    assert_eq!(
        commands::active_surface(&app),
        ActiveSurface::Lens(LensKind::PhraseBloom)
    );
    send_keys(&mut app, &["o"]);
    assert_eq!(app.mode_name(), "MAP");

    // `g m` opens the 270° Macro Performance Radial (`SculptRadial`), and `o` dives into `SoundstageMacro::Macro` Lens!
    send_keys(&mut app, &["g", "m"]);
    assert!(
        app.sheet().is_none(),
        "gm must open Macro Performance Radial, not a modal sheet"
    );
    assert_eq!(commands::active_surface(&app), ActiveSurface::SculptRadial);
    send_keys(&mut app, &["o"]);
    assert_eq!(commands::active_surface(&app), ActiveSurface::LensMacro);
    assert!(matches!(
        app.workspace_view(&tel).lens.map(|l| l.body),
        Some(LensBodyView::SoundstageMacro(
            SoundstageMacroLensView::Macro { .. }
        ))
    ));
    send_keys(&mut app, &["o"]);
    assert_eq!(app.mode_name(), "MAP");

    send_keys(&mut app, &[";"]);
    assert_eq!(app.mode_name(), "JAM");
    assert_eq!(commands::active_surface(&app), ActiveSurface::Jam);
    send_keys(&mut app, &[";"]);
    assert_eq!(app.mode_name(), "MAP");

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

    // Verify every `?` Help single-key trigger resolves in the router when pressed on Map!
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

struct FullLensParityRig {
    app: App,
    sec: cadence_core::graph::NodeId,
    notes: cadence_core::graph::NodeId,
    euclid: cadence_core::graph::NodeId,
    xform: cadence_core::graph::NodeId,
    vco: cadence_core::graph::NodeId,
    filter: cadence_core::graph::NodeId,
    comp: cadence_core::graph::NodeId,
    reverb: cadence_core::graph::NodeId,
    curve: cadence_core::graph::NodeId,
    sampler: cadence_core::graph::NodeId,
    macro_n: cadence_core::graph::NodeId,
}

fn build_full_lens_parity_app() -> FullLensParityRig {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut proj = Project::new("Full Parity Rig");
    let sec = proj.start_section;
    let master = proj.graph.master_bus_id().expect("Master bus");
    let notes = proj
        .graph
        .insert_node("Lead Notes", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    let euclid = proj
        .graph
        .insert_node("Pulse Euclid", NodeBody::Euclidean(EuclidSpec::default()))
        .unwrap();
    let xform = proj
        .graph
        .insert_node(
            "Octave Shift",
            NodeBody::Transform(TransformOp::Transpose {
                amount: 12,
                mode: TransposeMode::Semitones,
            }),
        )
        .unwrap();
    let split = proj
        .graph
        .insert_node("Kit Split", NodeBody::Split(SplitSpec::default()))
        .unwrap();
    let vco = proj
        .graph
        .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let filter = proj
        .graph
        .insert_node("Acid Filter", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let comp = proj
        .graph
        .insert_node("Bus Comp", NodeBody::Compressor(CompressorPatch::default()))
        .unwrap();
    let reverb = proj
        .graph
        .insert_node("Hall Reverb", NodeBody::Reverb(ReverbPatch::default()))
        .unwrap();
    let curve = proj
        .graph
        .insert_node("Mod Curve", NodeBody::Curve(CurveSpec::default()))
        .unwrap();
    let sampler = proj
        .graph
        .insert_node("Perc Sampler", NodeBody::Sampler(SamplerModule::default()))
        .unwrap();
    let macro_n = proj
        .graph
        .insert_node("Sweep Macro", NodeBody::Macro(MacroSpec::default()))
        .unwrap();

    proj.graph
        .connect_wire(
            (sec, OutPort::Activate),
            (notes, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (notes, OutPort::Out),
            (xform, InPort::MainIn),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (xform, OutPort::Out),
            (split, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (split, OutPort::Out),
            (vco, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(36)),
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
            (comp, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (comp, OutPort::Out),
            (reverb, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (reverb, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (sampler, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (curve, OutPort::Out),
            (filter, InPort::Param(ParamId(1))),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (macro_n, OutPort::Out),
            (filter, InPort::Param(ParamId(2))),
            WirePayload::signal_default(),
        )
        .unwrap();

    let mut app = App::from_project(proj, io);
    app.commit_center(filter);
    FullLensParityRig {
        app,
        sec,
        notes,
        euclid,
        xform,
        vco,
        filter,
        comp,
        reverb,
        curve,
        sampler,
        macro_n,
    }
}

/// Convert a compact chord badge (`"gm"`, `"g,"`, `"Ctrl+j"`, `"Space"`, `"Enter"`, `"Esc"`)
/// into concrete key strokes that execute against `App`.
fn chord_to_strokes(chord: &str) -> Vec<String> {
    match chord {
        "Space" | "Enter" | "Backspace" | "Tab" | "Esc" | "Up" | "Down" | "Left" | "Right"
        | "Shift+Enter" | "Shift+Tab" => vec![chord.to_string()],
        "Alt+1..3" => vec!["Alt+1".to_string()],
        "{/}" => vec!["}".to_string()],
        "a/b" => vec!["a".to_string()],
        "Bksp" => vec!["Backspace".to_string()],
        "Up/Dn" => vec!["Down".to_string()],
        "Ctrl+j/k" => vec!["Ctrl+j".to_string()],
        "Ctrl+n/p" => vec!["Ctrl+n".to_string()],
        "hjkl" => vec!["h".to_string()],
        "HJKL" => vec!["H".to_string()],
        "h/l" => vec!["l".to_string()],
        "H/L" => vec!["L".to_string()],
        "j/k" => vec!["j".to_string()],
        "k/j" => vec!["k".to_string()],
        "K/J" => vec!["K".to_string()],
        "s/S" => vec!["s".to_string()],
        "T/N/R" => vec!["N".to_string()],
        "1..9" | "1..8" => vec!["1".to_string()],
        "z..m," => vec!["z".to_string()],
        "</>" => vec![">".to_string()],
        "-/=" | "+/-" => vec!["=".to_string()],
        "y/Enter" => vec!["y".to_string()],
        "n/Esc" => vec!["n".to_string()],
        "Tag" => vec!["c".to_string()],
        "Text" => vec!["4".to_string()],
        other if other.starts_with("Ctrl+") || other.starts_with("Alt+") => vec![other.to_string()],
        other => other.chars().map(|c| c.to_string()).collect(),
    }
}

#[test]
fn behavioral_ui_parity_across_all_surfaces_help_and_action_palette() {
    let tel = AudioTelemetry::default();

    // 1. Verify ALL 11 Full-Stage Graphic Lenses project `ActiveSurface::Lens(LensKind)` and non-empty hints.
    let rig = build_full_lens_parity_app();
    let master_id = rig.app.project().graph.master_bus_id().unwrap();
    let lens_targets = [
        (LensKind::ConductorOrbit, rig.sec),
        (LensKind::PhraseBloom, rig.notes),
        (LensKind::WaveformSlice, rig.sampler),
        (LensKind::PolyrhythmMatrix, rig.euclid),
        (LensKind::BodeEq, rig.filter),
        (LensKind::AdsrCurve, rig.curve),
        (LensKind::Oscilloscope, rig.vco),
        (LensKind::TransferGr, rig.comp),
        (LensKind::SpaceTapModal, rig.reverb),
        (LensKind::TransformDiff, rig.xform),
        (LensKind::SoundstageMacro, master_id),
    ];
    assert_eq!(lens_targets.len(), 11);

    let mut lens_app = rig.app;
    for &(expected_lens, nid) in &lens_targets {
        lens_app.pop_all_lenses_to_map();
        lens_app.commit_center(nid);
        send_keys(&mut lens_app, &["o"]);
        assert_eq!(
            commands::active_surface(&lens_app),
            ActiveSurface::Lens(expected_lens),
            "Node {nid} must resolve to ActiveSurface::Lens({expected_lens:?})"
        );
        let vw = lens_app.workspace_view(&tel);
        assert_eq!(vw.lens.as_ref().map(|l| l.kind), Some(expected_lens));
        assert!(
            !vw.footer_hints.is_empty(),
            "Lens {expected_lens:?} must emit non-empty footer_hints"
        );

        for hint in &vw.footer_hints {
            let mut probe = build_full_lens_parity_app();
            let probe_nid = match expected_lens {
                LensKind::ConductorOrbit => probe.sec,
                LensKind::PhraseBloom => probe.notes,
                LensKind::WaveformSlice => probe.sampler,
                LensKind::PolyrhythmMatrix => probe.euclid,
                LensKind::BodeEq => probe.filter,
                LensKind::AdsrCurve => probe.curve,
                LensKind::Oscilloscope => probe.vco,
                LensKind::TransferGr => probe.comp,
                LensKind::SpaceTapModal => probe.reverb,
                LensKind::TransformDiff => probe.xform,
                LensKind::SoundstageMacro => probe.app.project().graph.master_bus_id().unwrap(),
            };
            probe.app.dive_lens_to(probe_nid);
            let strokes = chord_to_strokes(hint.keys);
            let refs: Vec<&str> = strokes.iter().map(String::as_str).collect();
            let _ = send_keys(&mut probe.app, &refs);
        }
    }
    // Verify `NodeBody::Macro` resolves to dedicated `ActiveSurface::LensMacro` with Macro hints (never Mixer hints).
    lens_app.pop_all_lenses_to_map();
    lens_app.commit_center(rig.macro_n);
    send_keys(&mut lens_app, &["o"]);
    assert_eq!(
        commands::active_surface(&lens_app),
        ActiveSurface::LensMacro
    );
    let macro_vw = lens_app.workspace_view(&tel);
    assert!(
        macro_vw.footer_hints.iter().any(|h| h.label == "Dial")
            && !macro_vw.footer_hints.iter().any(|h| h.label == "Fader"),
        "Macro Lens must emit Macro Dial hints, not Mixer Fader hints: {:?}",
        macro_vw.footer_hints
    );

    // 2. Verify Action Palette has >= 65 categorized typed actions across all 7 categories,
    //    ZERO Ex commands (`:w`, `:undo`, etc.), NO `AUDITION` badge, and every shortcut badge executes!
    let mut pal_rig = build_full_lens_parity_app();
    let entries = commands::palette_entries(pal_rig.app.project());
    assert!(
        entries.len() >= 65,
        "Action Palette must expose at least 65 typed actions (found {})",
        entries.len()
    );
    for cat in CommandCategory::ALL {
        assert!(
            entries.iter().any(|e| e.category == cat),
            "Action Palette must cover category {:?}",
            cat
        );
    }

    send_keys(&mut pal_rig.app, &[":"]);
    let pal_view = pal_rig.app.workspace_view(&tel);
    let SheetBodyView::FilterList {
        query_focused,
        show_audition_badge,
        items: pal_items,
        ..
    } = &pal_view.sheet.as_ref().expect("Palette sheet").body
    else {
        panic!("Action Palette must be FilterList");
    };
    assert!(*query_focused, "Action Palette must start Query-Focused");
    assert!(
        !*show_audition_badge,
        "Action Palette must NEVER show AUDITION badge"
    );
    assert!(pal_items.len() >= 65);

    let forbidden_ex = [
        ":w",
        ":q",
        ":wq",
        ":undo",
        ":redo",
        ":settings",
        ":devices",
        ":macro",
        ":bpm",
        ":open",
        ":export",
    ];
    for item in pal_items {
        for bad in forbidden_ex {
            assert!(
                item.badge != bad && !item.title.contains(bad) && !item.subtitle.contains(bad),
                "Action Palette contains retired Ex syntax '{bad}': {:?}",
                item
            );
        }
    }

    // Execute EVERY Action Palette CommandIntent against a fresh live App!
    for entry in &entries {
        let mut probe = build_full_lens_parity_app();
        let _ = commands::execute_command_intent(&mut probe.app, entry.intent.clone());
    }

    // Execute EVERY shortcut chord advertised in COMMANDS (both `?` Help and Palette badges)
    // as real `KeyEvent` sequences against a fresh live App on Map!
    for spec in commands::COMMANDS {
        if spec.chord.is_empty() {
            continue;
        }
        let mut probe = build_full_lens_parity_app();
        if matches!(spec.chord, "zz" | "zu") {
            send_keys(&mut probe.app, &["z", "g"]);
        }
        let strokes = chord_to_strokes(spec.chord);
        let refs: Vec<&str> = strokes.iter().map(String::as_str).collect();
        let _ = send_keys(&mut probe.app, &refs);
        match spec.chord {
            "g" | "t" | "c" | "e" | "w" | "i" | "z" | "f" | "ff" => {
                assert!(
                    probe.app.radial().is_some(),
                    "Chord '{}' ({}) must open its Radial Halo",
                    spec.chord,
                    spec.id
                );
            }
            "a" => assert!(
                probe.app.nav().pending_attach,
                "Chord 'a' must arm Attach mode"
            ),
            "gb" => assert_eq!(
                commands::active_surface(&probe.app),
                ActiveSurface::Lens(LensKind::SoundstageMacro)
            ),
            "gm" => assert_eq!(
                commands::active_surface(&probe.app),
                ActiveSurface::SculptRadial
            ),
            "gs" => assert!(matches!(
                probe.app.sheet().map(|s| s.kind),
                Some(SheetKind::Browser { .. })
            )),
            "go" => assert_eq!(probe.app.sheet().map(|s| s.kind), Some(SheetKind::FileHub)),
            "g," => assert_eq!(probe.app.sheet().map(|s| s.kind), Some(SheetKind::Settings)),
            "gd" => assert_eq!(probe.app.sheet().map(|s| s.kind), Some(SheetKind::Devices)),
            "gt" => assert_eq!(
                probe.app.sheet().map(|s| s.kind),
                Some(SheetKind::TakeJournal)
            ),
            ":" => assert_eq!(
                probe.app.sheet().map(|s| s.kind),
                Some(SheetKind::CommandPalette)
            ),
            "?" => assert_eq!(probe.app.sheet().map(|s| s.kind), Some(SheetKind::Help)),
            ";" => assert!(probe.app.jam().is_open(), "Chord ';' must open Jam HUD"),
            "o" | "Shift+Enter" => assert_eq!(
                probe.app.workspace_mode(),
                WorkspaceMode::Lens,
                "Chord '{}' must dive into Full-Stage Lens",
                spec.chord
            ),
            "Space" => assert!(
                probe.app.transport().playing,
                "Chord 'Space' must toggle Play"
            ),
            "tv" => assert!(probe.app.transport().vamp, "Chord 'tv' must toggle Vamp"),
            "tf" => assert!(
                probe.app.transport().follow,
                "Chord 'tf' must toggle Follow"
            ),
            "tu" => assert!(
                probe.app.transport().audition_node.is_some(),
                "Chord 'tu' must toggle Audition"
            ),
            "tr" => assert!(
                probe.app.transport().record_armed,
                "Chord 'tr' must toggle Record"
            ),
            _ => {}
        }
    }

    // 3. Verify `?` Help sheet exposes `All` + all 7 `CommandCategory` tabs and NO `AUDITION` badge,
    //    and `AUDITION` badge renders strictly on `gs` Browser (never on `go`, `?`, `gt`, or `:`).
    for (chord, expected_audition_badge) in [
        (vec!["g", "s"], true),
        (vec!["g", "o"], false),
        (vec!["?"], false),
        (vec!["g", "t"], false),
        (vec![":"], false),
    ] {
        let mut probe = build_full_lens_parity_app();
        send_keys(&mut probe.app, &chord);
        let vw = probe.app.workspace_view(&tel);
        let SheetBodyView::FilterList {
            show_audition_badge,
            scope_tabs,
            ..
        } = &vw.sheet.as_ref().expect("sheet view").body
        else {
            panic!("Expected FilterList for {:?}", chord);
        };
        assert_eq!(
            *show_audition_badge, expected_audition_badge,
            "show_audition_badge mismatch for {:?}",
            chord
        );
        if chord == vec!["?"] {
            assert_eq!(
                scope_tabs.len(),
                1 + CommandCategory::ALL.len(),
                "? Help must expose All + all 7 CommandCategory tabs"
            );
        }
    }
}

#[test]
fn sibling_variant_exhaustive_coverage() {
    let io = Arc::new(MemoryHostIo::new("/virtual"));
    let mut app = App::with_host_io(io);
    let start_sec = app.project().start_section;
    let master_id = app.project().graph.master_bus_id().expect("Master bus");

    // 1. All 18 `TransformOp` variants (exhaustive compile-time check).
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
        TransformOp::SamplePitch { offset_degrees: 0 },
        TransformOp::Lock {
            target: ParamTarget::node(master_id, ParamId(0)),
        },
        TransformOp::Mask,
        TransformOp::Shape,
        TransformOp::Concat,
        TransformOp::Stack,
        TransformOp::ExtractRhythm { pitch_midi: 60 },
        TransformOp::ExtractContour { anchor_midi: 60 },
    ];
    assert_eq!(all_transforms.len(), 20);
    for op in &all_transforms {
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
            | TransformOp::SamplePitch { .. }
            | TransformOp::Lock { .. }
            | TransformOp::Mask
            | TransformOp::Shape
            | TransformOp::Concat
            | TransformOp::Stack
            | TransformOp::ExtractRhythm { .. }
            | TransformOp::ExtractContour { .. } => {}
        }
    }

    // 2. All `NodeBody` variants (including `Variation`, `Split`, `AudioIn`, and both `BusRole::Group` & `BusRole::Return`).
    let mut bodies: Vec<(&'static str, NodeBody)> = vec![
        ("Sec B", NodeBody::Section(SectionSpec::default())),
        ("Notes", NodeBody::Notes(NotesSpec::default())),
        ("Euclid", NodeBody::Euclidean(EuclidSpec::default())),
        ("Curve", NodeBody::Curve(CurveSpec::default())),
        ("Macro", NodeBody::Macro(MacroSpec::default())),
        (
            "Variation",
            NodeBody::Variation(cadence_core::graph::VariationSpec::default()),
        ),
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
        match &body {
            NodeBody::Section(_)
            | NodeBody::Notes(_)
            | NodeBody::Euclidean(_)
            | NodeBody::Curve(_)
            | NodeBody::Macro(_)
            | NodeBody::Transform(_)
            | NodeBody::Variation(_)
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

    let notes_id = notes_id.unwrap();
    let split_id = split_id.unwrap();
    let sec_b_id = sec_b_id.unwrap();
    let vco_id = vco_id.unwrap();
    let return_bus_id = return_bus_id.unwrap();

    let payloads = [
        (
            (start_sec, OutPort::Activate),
            (notes_id, InPort::ScoreActivate),
            WirePayload::activate_default(),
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
            | WirePayload::Activate(_) => {}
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
