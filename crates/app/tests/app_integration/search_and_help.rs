//! End-to-end tests for universal `/` search semantics across overlays,
//! Help overlay formatting/scroll/search behavior, and live hints accuracy.
use crate::common::{self, demo_app, hermetic_app_with_roots, snap_view};
use cadence_app::StudioCommand;

use cadence_app::view::{HelpEntry, OverlayView};
use cadence_app::workflow::SoundChoice;
use cadence_app::{App, KeyCode, KeyEvent, KeyModifiers};
use cadence_core::material::Project;
use cadence_core::mixer::{RackRef, RackRole};
use cadence_core::rack::RackTemplate;
use std::path::Path;

fn write_test_wav(path: &Path, frames: usize, sample_rate: u32) {
    common::write_decay_wav(path, 1, sample_rate, frames, 220.0, 0.6);
}

fn wait_browser_close(app: &mut App) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while app.bindings().mode_name() == "SAMPLES" && std::time::Instant::now() < deadline {
        app.poll_browser_updates().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn universal_slash_search_semantics_across_browser_filehub_picker_and_help() {
    let dir = tempfile::tempdir().unwrap();
    let samples_dir = dir.path().join("samples");
    std::fs::create_dir_all(&samples_dir).unwrap();
    write_test_wav(&samples_dir.join("alpha-kick.wav"), 2400, 48_000);
    write_test_wav(&samples_dir.join("beta-snare.wav"), 2400, 48_000);

    // Seed two project JSON files in `dir` for FileHub filtering.
    let mut p_alpha = Project::demo();
    p_alpha.title = cadence_core::domain::SongName::parse("Alpha Project").unwrap();
    let mut app_a = hermetic_app_with_roots(p_alpha, dir.path().join("alpha-song.json"), &[]);
    app_a
        .session(cadence_app::SessionOp::Save {
            path: (dir.path().join("alpha-song.json")).to_owned(),
        })
        .unwrap();
    let mut p_beta = Project::demo();
    p_beta.title = cadence_core::domain::SongName::parse("Beta Project").unwrap();
    let mut app_b = hermetic_app_with_roots(p_beta, dir.path().join("beta-song.json"), &[]);
    app_b
        .session(cadence_app::SessionOp::Save {
            path: (dir.path().join("beta-song.json")).to_owned(),
        })
        .unwrap();

    let mut app = hermetic_app_with_roots(
        Project::demo(),
        dir.path().join("demo.json"),
        &[samples_dir],
    );

    // --- (a) Sample Browser ---
    app.author(cadence_app::RackOp::CreateRack {
        name: "DrumBox".into(),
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
    app.press_keys(["Ctrl+b"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SAMPLES");

    // `/` enters search; typing filters; `Enter` exits search keeping filter active.
    app.press_keys([
        cadence_app::KeyStep::text("/beta"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "SAMPLES");
    let fv = snap_view(&app);
    match &fv.overlay {
        Some(OverlayView::Browser(bv)) => {
            assert!(
                !bv.searching,
                "Enter in Browser search must exit search mode"
            );
            assert_eq!(bv.query, "beta", "Enter must preserve the filter query");
            assert_eq!(bv.entries.len(), 1);
            assert!(bv.entries[0].label.contains("beta-snare"));
        }
        other => panic!("expected Browser overlay, got {other:?}"),
    }
    // `Down`/`Up` navigate the filtered list without altering query.
    app.press_keys(["Down", "Up"]).unwrap();
    let fv2 = snap_view(&app);
    match &fv2.overlay {
        Some(OverlayView::Browser(bv)) => assert_eq!(bv.query, "beta"),
        other => panic!("expected Browser overlay, got {other:?}"),
    }
    // First `Esc` while not searching clears non-empty query without closing Browser.
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "SAMPLES");
    let fv3 = snap_view(&app);
    match &fv3.overlay {
        Some(OverlayView::Browser(bv)) => assert!(bv.query.is_empty()),
        other => panic!("expected Browser overlay, got {other:?}"),
    }
    // `/` + type + `Esc` while searching clears query & exits search cleanly (still open).
    app.press_keys([
        cadence_app::KeyStep::text("/alpha"),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "SAMPLES");
    let fv4 = snap_view(&app);
    match &fv4.overlay {
        Some(OverlayView::Browser(bv)) => {
            assert!(!bv.searching);
            assert!(bv.query.is_empty());
        }
        other => panic!("expected Browser overlay, got {other:?}"),
    }
    // Second `Esc` with empty query closes Browser.
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // Reopen, search `/beta<Enter>` (commits filter) then `<Enter>` (accepts & assigns).
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+b"),
        cadence_app::KeyStep::text("/beta"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    wait_browser_close(&mut app);
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    let (_, _, _, smp) = app
        .document()
        .project()
        .voice_patch(samp_id)
        .unwrap()
        .sampler_modules()
        .next()
        .expect("expected Sampler module");
    assert!(
        smp.path.as_deref().unwrap_or("").contains("beta-snare.wav"),
        "second Enter after filter commit must assign filtered sample: {:?}",
        smp.path
    );

    // --- (b) File Hub ---
    app.press_keys(["Ctrl+f"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    app.press_keys([
        cadence_app::KeyStep::text("/beta-song"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    match &snap_view(&app).overlay {
        Some(OverlayView::FileHub(hv)) => {
            assert!(
                !hv.searching,
                "Enter in FileHub search must exit search mode"
            );
            assert_eq!(hv.query, "beta-song");
            assert!(hv.rows.iter().any(|r| r.label.contains("beta-song")));
        }
        other => panic!("expected FileHub overlay, got {other:?}"),
    }
    app.press_keys(["Down", "Up"]).unwrap();
    match &snap_view(&app).overlay {
        Some(OverlayView::FileHub(hv)) => assert_eq!(hv.query, "beta-song"),
        other => panic!("expected FileHub overlay, got {other:?}"),
    }
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    match &snap_view(&app).overlay {
        Some(OverlayView::FileHub(hv)) => assert!(hv.query.is_empty()),
        other => panic!("expected FileHub overlay, got {other:?}"),
    }
    app.press_keys([
        cadence_app::KeyStep::text("/alpha"),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    match &snap_view(&app).overlay {
        Some(OverlayView::FileHub(hv)) => {
            assert!(!hv.searching);
            assert!(hv.query.is_empty());
        }
        other => panic!("expected FileHub overlay, got {other:?}"),
    }
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // --- (c) Picker (`T → s → q` Launch Cycle Boundary) ---
    app.press_keys(["t", "s", "q"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    assert!(
        !app.projection(&Default::default())
            .picker()
            .unwrap()
            .searching
    );
    let first_node_name = app.document().project().nodes[0].display_name();
    let needle: String = first_node_name.chars().take(3).collect();
    app.press_keys([cadence_app::KeyStep::text(format!("/{needle}"))])
        .unwrap();
    assert!(
        app.projection(&Default::default())
            .picker()
            .unwrap()
            .searching
    );
    assert_eq!(
        app.projection(&Default::default())
            .picker()
            .unwrap()
            .filter
            .unwrap_or_default(),
        needle.as_str()
    );

    // `Enter` while searching commits filter to list nav (stays in PICK).
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    assert!(
        !app.projection(&Default::default())
            .picker()
            .unwrap()
            .searching
    );
    assert_eq!(
        app.projection(&Default::default())
            .picker()
            .unwrap()
            .filter
            .unwrap_or_default(),
        needle.as_str()
    );
    // `Esc` while not searching clears non-empty query first (stays in PICK).
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    assert_eq!(
        app.projection(&Default::default())
            .picker()
            .unwrap()
            .filter
            .unwrap_or_default(),
        ""
    );
    // `/` + type + `Esc` while searching clears query & exits search (stays in PICK).
    app.press_keys([
        cadence_app::KeyStep::text("/zzz"),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    assert!(
        !app.projection(&Default::default())
            .picker()
            .unwrap()
            .searching
    );
    assert_eq!(
        app.projection(&Default::default())
            .picker()
            .unwrap()
            .filter
            .unwrap_or_default(),
        ""
    );
    // Second `Esc` closes Picker cleanly.
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // Reopen Picker, `/needle<Enter>` (commits filter) then `<Enter>` (chooses item).
    app.press_keys([
        "t".into(),
        "s".into(),
        "q".into(),
        cadence_app::KeyStep::text(format!("/{needle}")),
        "Enter".into(),
        "Enter".into(),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // --- (d) Help (`?`) ---
    app.press_keys(["?"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "HELP");
    app.press_keys([
        cadence_app::KeyStep::text("/take"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "HELP");
    match &snap_view(&app).overlay {
        Some(OverlayView::Help(hv)) => {
            assert!(!hv.searching, "Enter in Help search must exit search mode");
            assert_eq!(hv.query, "take");
            assert!(hv.entries.iter().any(|e| e.category == "TAKE DECK"));
        }
        other => panic!("expected Help overlay, got {other:?}"),
    }
    app.press_keys(["Down", "Up"]).unwrap();
    match &snap_view(&app).overlay {
        Some(OverlayView::Help(hv)) => assert_eq!(hv.query, "take"),
        other => panic!("expected Help overlay, got {other:?}"),
    }
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "HELP");
    match &snap_view(&app).overlay {
        Some(OverlayView::Help(hv)) => assert!(hv.query.is_empty()),
        other => panic!("expected Help overlay, got {other:?}"),
    }
    app.press_keys([
        cadence_app::KeyStep::text("/midi"),
        cadence_app::KeyStep::stroke("Esc"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "HELP");
    match &snap_view(&app).overlay {
        Some(OverlayView::Help(hv)) => {
            assert!(!hv.searching);
            assert!(hv.query.is_empty());
        }
        other => panic!("expected Help overlay, got {other:?}"),
    }
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
}

fn help_entries() -> Vec<HelpEntry> {
    let mut app = demo_app();
    app.press_keys(["?"]).unwrap();
    let Some(OverlayView::Help(help)) = snap_view(&app).overlay else {
        panic!("Expected Help");
    };
    help.entries
}

#[test]
fn help_entries_use_consistent_separators_and_cover_core_ux() {
    let entries = help_entries();
    for entry in &entries {
        for part in entry.keys.split(" · ") {
            assert!(
                !part.contains(" / "),
                "entries[{}] keys contain spaced slash ` / ` inside token {:?}: {:?}",
                entry.category,
                part,
                entry.keys
            );
        }
        assert!(
            !entry.keys.contains("  "),
            "entries[{}] keys contain double space: {:?}",
            entry.category,
            entry.keys
        );
        assert!(
            !entry.summary.contains("  "),
            "entries[{}] summary contains double space: {:?}",
            entry.category,
            entry.summary
        );
    }

    let find = |cat: &str| {
        entries
            .iter()
            .find(|e| e.category == cat)
            .unwrap_or_else(|| panic!("missing entries category {cat}"))
    };
    let search = find("SEARCH");
    assert!(
        search.keys.contains('/') && search.keys.contains("Enter") && search.keys.contains("Esc")
    );
    let take = find("TAKE DECK");
    assert!(
        take.keys.contains("T → R → T")
            && take.keys.contains("Alt+c")
            && take.keys.contains("Shift+X")
    );
    let transport = find("TRANSPORT PIE");
    assert!(transport.keys.contains("Space") && transport.keys.contains("T pie"));
    let browse = if cfg!(target_os = "macos") {
        "Cmd+b"
    } else {
        "Ctrl+b"
    };
    let samples = find("SAMPLE / SLICE");
    assert!(samples.keys.contains(browse) && samples.keys.contains("Q Sample Pie"));
    let panel = find("RACK PANEL");
    assert!(panel.keys.contains("Rotary knob grid") && panel.keys.contains("DRY SCOPE"));
    let pb = find("PATCHBAY & ZONES");
    assert!(
        pb.keys.contains("Drag port to patch") && pb.keys.contains(&format!("{browse} sample"))
    );
    let knobs = find("ROTARY KNOB GRID");
    assert!(knobs.keys.contains("(dx - dy)") && knobs.keys.contains("Right-Click/Q Bind Pie"));
}

#[test]
fn help_overlay_scroll_clamps_in_browse_and_filtered_search_modes() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app_with_roots(Project::demo(), dir.path().join("demo.json"), &[]);

    app.press_keys(["?"]).unwrap();
    for _ in 0..200 {
        app.press_keys(["Down"]).unwrap();
    }
    let (scroll_browse, count_browse) = match snap_view(&app).overlay {
        Some(OverlayView::Help(h)) => (h.scroll, h.entries.len()),
        _ => panic!("expected Help"),
    };
    assert_eq!(
        scroll_browse,
        count_browse.saturating_sub(1),
        "Help browse scroll must clamp to entries.len() - 1"
    );

    // Filter down to a small subset via `/` and scroll past the bottom.
    app.press_keys([cadence_app::KeyStep::text("/macro")])
        .unwrap();
    for _ in 0..50 {
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))
            .unwrap();
    }
    let (scroll_search, count_search) = match snap_view(&app).overlay {
        Some(OverlayView::Help(h)) => (h.scroll, h.entries.len()),
        _ => panic!("expected Help"),
    };
    assert!(count_search > 0);
    assert_eq!(
        scroll_search,
        count_search.saturating_sub(1),
        "Help search scroll must clamp to filtered entries.len() - 1"
    );
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
}

#[test]
fn help_overlay_hints_cover_all_decks() {
    let entries = help_entries();
    let all_help: String = entries
        .iter()
        .map(|e| format!("{} | {} | {}\n", e.category, e.keys, e.summary))
        .collect();

    for required in [
        "CURSOR PIES",
        "MOUSE & GESTURES",
        "LEFT-HAND CLUSTER",
        "CUA SHORTCUTS",
        "PHRASE BLOOM",
        "CONDUCTOR ORBIT",
        "ROTARY KNOB GRID",
        "DRY SCOPE",
        if cfg!(target_os = "macos") {
            "Cmd+f"
        } else {
            "Ctrl+f"
        },
        if cfg!(target_os = "macos") {
            "Cmd+z"
        } else {
            "Ctrl+z"
        },
        "Shift+Wheel",
        "(dx - dy)",
        "Limiter",
        "DEVICE & PROFILE",
        "M1–M8",
        "NOTE+CC REC",
        "8 zero-alloc",
    ] {
        assert!(
            all_help.contains(required),
            "entries missing documentation for `{required}`"
        );
    }
    assert!(
        !all_help.contains("Alt+hjkl")
            && !all_help.contains("Alt+Backspace")
            && !all_help.contains("e EDIT"),
        "entries must document only active Studio & Alt live-performance chords"
    );

    // Help overlay entries advertise only valid keyboard shortcuts.
    for entry in &entries {
        for field in [entry.keys.as_str(), entry.summary] {
            for token in field.split_whitespace() {
                assert!(
                    !(token.starts_with(':')
                        && token.len() > 1
                        && token.as_bytes()[1].is_ascii_alphabetic()),
                    "entries[{}] must not advertise colon-prefixed token `{token}`: {field:?}",
                    entry.category
                );
            }
        }
    }

    let mut app = demo_app();
    app.press_keys(["g", "e", "1"]).unwrap();
    let mac_hints = app.commands().hints();
    assert!(
        mac_hints.iter().any(|(_, v)| v.contains("macro dial")),
        "hints() must have a dedicated macros_focused() branch, got {mac_hints:?}"
    );

    app.press_keys(["g", "e"]).unwrap();
    let go_hints = app.commands().hints();
    assert!(
        go_hints.iter().any(|(k, _)| k.contains("tag")),
        "radial cursor pie hints must advertise tag/flick selection, got {go_hints:?}"
    );
    app.press_keys(["Esc", "Esc"]).unwrap();

    app.press_keys(["t"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "TRANSPORT");
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn help_and_inspect_scrolling_preserve_control_cursor_and_ctrl_u_clears_help_query() {
    let mut app = demo_app();

    let synth_id = app
        .document()
        .project()
        .voice_racks()
        .find(|r| r.voice_patch().is_some_and(|p| !p.has_samplers()))
        .unwrap()
        .id;
    app.studio(StudioCommand::OpenRack(RackRef::Rack(synth_id)))
        .unwrap();
    app.view(cadence_app::Cursor::Control(5)).unwrap();
    app.press_keys(["?", "Down", "Down", "Down", "Esc"])
        .unwrap();
    assert_eq!(
        app.editor().workspace().control_cursor(),
        5,
        "Scrolling Help overlay must not clobber control_cursor"
    );
    app.studio(StudioCommand::OpenPalette).unwrap();
    app.press_keys([cadence_app::KeyStep::text("Inspect Pattern Dependencies")])
        .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "INSPECT");
    app.press_keys(["Down", "Down", "Down", "Down", "Esc"])
        .unwrap();
    assert_eq!(
        app.editor().workspace().control_cursor(),
        5,
        "Scrolling Inspect overlay must not clobber control_cursor"
    );

    // `Ctrl-u` in Help search clears `help_ui.query` without closing Help.
    app.press_keys([cadence_app::KeyStep::text("?/graph")])
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "HELP");
    assert_eq!(app.editor().overlays().help().query(), "graph");
    app.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(
        app.bindings().mode_name(),
        "HELP",
        "Ctrl-u in Help search must not close Help"
    );
    assert_eq!(
        app.editor().overlays().help().query(),
        "",
        "Ctrl-u in Help search must clear query"
    );
    app.press_keys(["Esc", "Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
}
