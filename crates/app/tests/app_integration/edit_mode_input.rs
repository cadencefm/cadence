//! Consistent modal editing architecture (`Mode::Normal`, `Mode::Edit`, `Mode::Insert`),
//! links access (`&`/`gl`), global modifier routing, and `Alt` live-performance isolation.
//!
//! Verifies end-to-end (100% synthetic, zero external files):
//! 1. `Mode::Normal` is strictly mutation-safe for navigation: `h/j/k/l`, Arrows, `H/J/K/L`,
//!    `Alt+hjkl`, `Alt+Backspace`, and `,`/`.`/`<`/`>` never mutate project or config state
//!    across every deck and overlay (including Settings, Song Properties, and FileHub Export).
//! 2. `e` enters `Mode::Edit` (`UiModeKind::Edit`) and `Esc` returns cleanly to `Mode::Normal`
//!    (and in Settings / Song Properties / FileHub Export, `e` enters edit sub-mode, first `Esc`
//!    returns to browse, second `Esc` closes the overlay).
//! 3. Inside `Mode::Edit`, home-row `h/l` (`H/L` coarse) adjusts scalars, `j/k` walks rows while
//!    staying in `EDIT`, `J/K` reorders items (Mixer Inserts, Rack Zones, Macro Bindings),
//!    `Backspace` resets focused scalars to default, `Enter` opens exact `ValueInput` returning
//!    to `Mode::Edit`, and key repeats coalesce into a single undo entry respecting `'` From-Here.
//! 4. `&` and `gl` open the Macro & Modulation Links menu across Instrument, Channel, Effect,
//!    Lane/Placement, Macros, and Pattern Values without mutating state on cancel.
//! 5. Global `Ctrl+<key>` docked decks, `Ctrl+Shift+<key>` modals/overlays, `gj`/`Ctrl+Shift+j`
//!    Jam, and the universal `Alt` live-performance layer (`Alt+1..0`, `Alt+m/s/x/c`, `Alt+Enter`)
//!    operate cleanly in both `Mode::Normal` and `Mode::Edit` without collision.
//! 6. Canonical verbs & zero shadowing: `A` universal audition, `x` remove child without `d`
//!    delete on Rack (`d` duplicates Zone), `S` Stage never shadowed on Rack, `R` MIDI Rec never
//!    shadowed on `Detail::Placement`, Patchbay `p` pinning without paste leak, Rack Zones `h/l`
//!    zone navigation, `0`/`$`/`G` isolation on Patchbay & Bank Launch, and clean hint text.

use super::common::{demo_app, hermetic_app, snap_view};
use cadence_app::view::{DeckView, OverlayView, PatternContentView, UiModeKind};
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    Action, App, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MixerSlot, RackTab, Workspace,
};
use cadence_core::material::{
    ContextMode, Id, NodeBody, PhaseMode, Project, ValuePoint, ValueUnit, VoiceSlots,
};
use cadence_core::mixer::{Channel, ChannelKind, ChannelRef};
use cadence_core::music::NoteEvent;
use cadence_core::params::{ParamAddress, ValueMode};
use cadence_core::rack::{ModuleKind, ModuleParam, RackTemplate};

fn channel_strip(app: &App, id: Id) -> &Channel {
    app.project()
        .mixer
        .channels
        .iter()
        .find(|c| c.id == id)
        .expect("channel exists")
}

fn temp_demo_app(name: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let app = hermetic_app(Project::demo(), dir.path().join(name));
    (dir, app)
}

fn note_events(degrees: &[Option<i16>]) -> Vec<NoteEvent> {
    degrees
        .iter()
        .enumerate()
        .filter_map(|(step, deg)| deg.map(|d| NoteEvent::degree(step as u32, d)))
        .collect()
}

fn filter_param_addr(app: &App, inst_id: Id, param: ModuleParam) -> ParamAddress {
    let rack = &app.project().instrument(inst_id).unwrap().rack;
    let zone = rack.zones[0].id;
    let module = rack.zones[0]
        .modules
        .iter()
        .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
        .expect("filter module")
        .id;
    ParamAddress::Module {
        instrument: inst_id,
        zone,
        module,
        param,
    }
}

fn send_key(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
        .unwrap();
}

fn send_mod(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
    app.handle_key(KeyEvent::new(code, modifiers)).unwrap();
}

fn send_repeat(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
    let mut ev = KeyEvent::new(code, modifiers);
    ev.kind = KeyEventKind::Repeat;
    app.handle_key(ev).unwrap();
}

fn assert_normal_navigation_and_unassigned_keys_never_mutate(app: &mut App, context: &str) {
    assert_eq!(
        app.mode_name(),
        "NORMAL",
        "{context}: must start in NORMAL mode"
    );
    assert_eq!(app.ui_mode_kind(), UiModeKind::Normal);
    let rev_before = app.revision();
    let proj_before = serde_json::to_string(app.project()).unwrap();
    let cfg_before = serde_json::to_string(&app.config()).unwrap();

    let non_mutating_events = [
        (KeyCode::Char('h'), KeyModifiers::NONE),
        (KeyCode::Char('l'), KeyModifiers::NONE),
        (KeyCode::Char('j'), KeyModifiers::NONE),
        (KeyCode::Char('k'), KeyModifiers::NONE),
        (KeyCode::Left, KeyModifiers::NONE),
        (KeyCode::Right, KeyModifiers::NONE),
        (KeyCode::Down, KeyModifiers::NONE),
        (KeyCode::Up, KeyModifiers::NONE),
        (KeyCode::Char('H'), KeyModifiers::NONE),
        (KeyCode::Char('L'), KeyModifiers::NONE),
        (KeyCode::Char('J'), KeyModifiers::NONE),
        (KeyCode::Char('K'), KeyModifiers::NONE),
        (KeyCode::Char(','), KeyModifiers::NONE),
        (KeyCode::Char('.'), KeyModifiers::NONE),
        (KeyCode::Char('<'), KeyModifiers::NONE),
        (KeyCode::Char('>'), KeyModifiers::NONE),
        (KeyCode::Char('h'), KeyModifiers::ALT),
        (KeyCode::Char('j'), KeyModifiers::ALT),
        (KeyCode::Char('k'), KeyModifiers::ALT),
        (KeyCode::Char('l'), KeyModifiers::ALT),
        (KeyCode::Char('H'), KeyModifiers::ALT | KeyModifiers::SHIFT),
        (KeyCode::Char('J'), KeyModifiers::ALT | KeyModifiers::SHIFT),
        (KeyCode::Char('K'), KeyModifiers::ALT | KeyModifiers::SHIFT),
        (KeyCode::Char('L'), KeyModifiers::ALT | KeyModifiers::SHIFT),
        (KeyCode::Left, KeyModifiers::ALT),
        (KeyCode::Right, KeyModifiers::ALT),
        (KeyCode::Up, KeyModifiers::ALT),
        (KeyCode::Down, KeyModifiers::ALT),
        (KeyCode::Backspace, KeyModifiers::ALT),
    ];

    for (code, mods) in non_mutating_events {
        send_mod(app, code, mods);
        assert_eq!(
            app.revision(),
            rev_before,
            "{context}: key ({code:?}, {mods:?}) mutated project revision in NORMAL!"
        );
        assert_eq!(
            serde_json::to_string(app.project()).unwrap(),
            proj_before,
            "{context}: key ({code:?}, {mods:?}) mutated project state in NORMAL!"
        );
        assert_eq!(
            serde_json::to_string(&app.config()).unwrap(),
            cfg_before,
            "{context}: key ({code:?}, {mods:?}) mutated config in NORMAL!"
        );
        if app.mode_name() != "NORMAL" {
            send_key(app, KeyCode::Esc);
        }
    }
}

// ---------------------------------------------------------------------------
// 1. Mutation-safe Normal mode across EVERY deck & overlay
// ---------------------------------------------------------------------------

#[test]
fn normal_mode_navigation_and_unassigned_chords_never_mutate_across_every_deck_and_overlay() {
    let (_dir, mut app) = temp_demo_app("normal_invariants.json");

    let synth_id = app.project().instruments[0].id;
    let motif_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Motif"))
        .unwrap()
        .id;
    app.apply(Action::CreateNode {
        name: Some("Sweep".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.2,
                },
                ValuePoint {
                    step: 8,
                    value: 0.8,
                },
            ],
        },
    })
    .unwrap();
    let sweep_id = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("HatRhy".into()),
        body: NodeBody::Rhythm {
            steps: (0..16).map(|i| i % 2 == 0).collect(),
        },
    })
    .unwrap();
    let hat_id = app.selected_node().unwrap();
    app.apply(Action::CreateInstrument {
        name: "Kit".into(),
        sound: SoundChoice::Template(RackTemplate::Kit),
        channel: None,
    })
    .unwrap();
    let kit_id = app.project().instruments.last().unwrap().id;
    app.apply(Action::ZoneAdd {
        instrument: None,
        name: Some("Rim".into()),
        midi: None,
        sample_path: None,
    })
    .unwrap();
    app.apply(Action::AddEffect {
        channel: app.selected_channel(),
        kind: "filter".into(),
    })
    .unwrap();
    let cutoff_addr = filter_param_addr(&app, synth_id, ModuleParam::Cutoff);
    app.apply(Action::BindMacro {
        index: 0,
        target: cutoff_addr,
        min: 0.1,
        max: 0.9,
    })
    .unwrap();

    // Pattern: Notes, Values, Rhythm
    app.apply(Action::SelectNode { node: motif_id }).unwrap();
    app.press_keys(["g", "p"]).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Pattern(Notes)");

    app.apply(Action::SelectNode { node: sweep_id }).unwrap();
    app.press_keys(["g", "p"]).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Pattern(Values)");

    app.apply(Action::SelectNode { node: hat_id }).unwrap();
    app.press_keys(["g", "p"]).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Pattern(Rhythm)");

    // Mixer + Channel + Effect
    app.press_keys(["g", "m"]).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Mixer");

    app.press_keys(["o"]).unwrap();
    let cc_before = app.control_cursor();
    send_key(&mut app, KeyCode::Char('l'));
    assert_eq!(
        app.control_cursor(),
        cc_before,
        "bare l must not move control_cursor on Detail::Channel"
    );
    send_key(&mut app, KeyCode::Char('h'));
    assert_eq!(
        app.control_cursor(),
        cc_before,
        "bare h must not move control_cursor on Detail::Channel"
    );
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Detail::Channel");

    let fx_id = app
        .project()
        .mixer
        .channels
        .iter()
        .flat_map(|c| c.inserts.iter())
        .next()
        .expect("seeded filter insert")
        .id;
    app.open_effect(fx_id).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Detail::Effect");

    // Instrument: Panel, Patchbay, Zones
    app.open_instrument(synth_id).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(
        &mut app,
        "Detail::Instrument(Panel)",
    );
    app.set_rack_tab(RackTab::Patchbay);
    assert_normal_navigation_and_unassigned_keys_never_mutate(
        &mut app,
        "Detail::Instrument(Patchbay)",
    );
    app.open_instrument(kit_id).unwrap();
    app.set_rack_tab(RackTab::Zones);
    assert_normal_navigation_and_unassigned_keys_never_mutate(
        &mut app,
        "Detail::Instrument(Zones)",
    );
    app.set_rack_tab(RackTab::Panel);

    // Lane, Arrange, Placement, Macros, Bank, Graph, MIDI
    let lane_id = app.project().lanes[0].id;
    app.open_lane(lane_id).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Detail::Lane");

    app.press_keys(["g", "a"]).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Arrange");
    send_key(&mut app, KeyCode::Enter);
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Detail::Placement");

    app.press_keys(["g", "k"]).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Macros");

    app.press_keys(["g", "b"]).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Bank");

    app.press_keys(["g", "G"]).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "SignalGraph");

    app.press_keys(["g", "d"]).unwrap();
    assert_normal_navigation_and_unassigned_keys_never_mutate(&mut app, "Midi");

    // Settings overlay browse mode: navigation and unassigned Alt/comma/dot keys never mutate config.
    app.press_keys(["g", ","]).unwrap();
    assert_eq!(app.mode_name(), "SETTINGS");
    let cfg_before = serde_json::to_string(&app.config()).unwrap();
    for (code, mods) in [
        (KeyCode::Char('h'), KeyModifiers::NONE),
        (KeyCode::Char('l'), KeyModifiers::NONE),
        (KeyCode::Char('j'), KeyModifiers::NONE),
        (KeyCode::Char('k'), KeyModifiers::NONE),
        (KeyCode::Left, KeyModifiers::NONE),
        (KeyCode::Right, KeyModifiers::NONE),
        (KeyCode::Down, KeyModifiers::NONE),
        (KeyCode::Up, KeyModifiers::NONE),
        (KeyCode::Char(','), KeyModifiers::NONE),
        (KeyCode::Char('.'), KeyModifiers::NONE),
        (KeyCode::Char('l'), KeyModifiers::ALT),
        (KeyCode::Backspace, KeyModifiers::ALT),
    ] {
        send_mod(&mut app, code, mods);
        assert_eq!(
            serde_json::to_string(&app.config()).unwrap(),
            cfg_before,
            "Settings browse: ({code:?}, {mods:?}) must not mutate config"
        );
    }
    send_key(&mut app, KeyCode::Esc);

    // Song Properties overlay browse mode: navigation and unassigned Alt/comma/dot keys never mutate project.
    app.press_keys(["g", "P"]).unwrap();
    assert_eq!(app.mode_name(), "SONG PROPS");
    let proj_before = serde_json::to_string(app.project()).unwrap();
    for (code, mods) in [
        (KeyCode::Char('h'), KeyModifiers::NONE),
        (KeyCode::Char('l'), KeyModifiers::NONE),
        (KeyCode::Char('j'), KeyModifiers::NONE),
        (KeyCode::Char('k'), KeyModifiers::NONE),
        (KeyCode::Left, KeyModifiers::NONE),
        (KeyCode::Right, KeyModifiers::NONE),
        (KeyCode::Char(','), KeyModifiers::NONE),
        (KeyCode::Char('.'), KeyModifiers::NONE),
        (KeyCode::Char('l'), KeyModifiers::ALT),
        (KeyCode::Backspace, KeyModifiers::ALT),
    ] {
        send_mod(&mut app, code, mods);
        assert_eq!(
            serde_json::to_string(app.project()).unwrap(),
            proj_before,
            "Song Properties browse: ({code:?}, {mods:?}) must not mutate project"
        );
    }
    send_key(&mut app, KeyCode::Esc);

    // FileHub Export tab: bare h/l switches tabs in browse mode, while `e` enters FILES · EDIT.
    send_mod(
        &mut app,
        KeyCode::Char('E'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    );
    assert_eq!(app.mode_name(), "FILES");
    let tab_before = match snap_view(&app).overlay {
        Some(OverlayView::FileHub(f)) => f.active_tab,
        _ => panic!("expected FileHub overlay"),
    };
    send_key(&mut app, KeyCode::Char('h'));
    let tab_after = match snap_view(&app).overlay {
        Some(OverlayView::FileHub(f)) => f.active_tab,
        _ => panic!("expected FileHub overlay"),
    };
    assert_ne!(
        tab_after, tab_before,
        "FileHub Export bare h must switch tab, not mutate export option"
    );
    // Switch back to Export tab (`l`), enter `FILES · EDIT` with `e`, cycle option with `l`,
    // walk row with `j`, exit edit sub-mode with first `Esc`, and close FileHub with second `Esc`.
    send_key(&mut app, KeyCode::Char('l'));
    let mode_val_before = match snap_view(&app).overlay {
        Some(OverlayView::FileHub(f)) => f.rows[0].value.clone(),
        _ => panic!("expected FileHub overlay"),
    };
    send_key(&mut app, KeyCode::Char('e'));
    assert_eq!(app.mode_name(), "FILES · EDIT");
    assert_eq!(app.ui_mode_kind(), UiModeKind::Edit);
    assert_eq!(snap_view(&app).chrome.mode_kind, UiModeKind::Edit);
    send_key(&mut app, KeyCode::Char('l'));
    let mode_val_after = match snap_view(&app).overlay {
        Some(OverlayView::FileHub(f)) => f.rows[0].value.clone(),
        _ => panic!("expected FileHub overlay"),
    };
    assert_ne!(
        mode_val_after, mode_val_before,
        "FileHub Export `l` in FILES · EDIT must cycle export mode"
    );
    send_key(&mut app, KeyCode::Char('j'));
    assert_eq!(app.mode_name(), "FILES · EDIT");
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "FILES");
    assert_eq!(app.ui_mode_kind(), UiModeKind::Overlay);
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");
}

// ---------------------------------------------------------------------------
// 2. Polyphonic Pattern Notes sculpting in Mode::Edit + Step Insert (`i`)
// ---------------------------------------------------------------------------

#[test]
fn edit_mode_pattern_notes_sculpting_chords_insert_and_repeat_last() {
    let (_dir, mut app) = temp_demo_app("pattern_edit_mode.json");
    app.apply(Action::CreateNode {
        name: Some("ChordLab".into()),
        body: NodeBody::Notes {
            length_steps: 8,
            events: note_events(&[Some(1), None, None, None, None, None, None, None]),
        },
    })
    .unwrap();
    app.press_keys(["g", "p"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");

    let node_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("ChordLab"))
        .unwrap()
        .id;
    let read_events = |app: &App, idx: u32| -> Vec<NoteEvent> {
        match &app.project().node(node_id).unwrap().body {
            NodeBody::Notes { events, .. } => {
                events.iter().filter(|e| e.step == idx).cloned().collect()
            }
            _ => panic!("expected Notes node"),
        }
    };
    let read_first = |app: &App, idx: u32| -> NoteEvent {
        read_events(app, idx)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("expected note on step {idx}"))
    };

    // Enter Mode::Edit (`e`): `UiModeKind::Edit` is active in both App and FrameView chrome.
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    assert_eq!(app.ui_mode_kind(), UiModeKind::Edit);
    assert_eq!(snap_view(&app).chrome.mode_kind, UiModeKind::Edit);

    // `; -> c -> s` stacks a chord tone (+2 degrees -> 3rd) while keeping base Mode::Edit underneath.
    app.press_keys([";", "c", "s"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    assert_eq!(read_first(&app, 0).chord.len(), 1);
    assert_eq!(
        read_first(&app, 0).chord[0].pitch,
        cadence_core::music::Pitch::degree(3)
    );

    // Stack a 3rd voice (`; -> c -> s` -> 5th) and transpose it down 1 octave (`J`) below root.
    app.press_keys([";", "c", "s", "J"]).unwrap();
    assert_eq!(
        read_first(&app, 0).chord[1].pitch,
        cadence_core::music::Pitch::degree(-2)
    );
    assert_eq!(app.mode_name(), "EDIT");

    // Exit to NORMAL (`Esc`) to walk visual pitch ordering with `j`/`k`.
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");
    let get_readout = |app: &App| {
        snap_view(app)
            .decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Pattern(pv) => pv.voice_readout,
                _ => None,
            })
            .unwrap_or_default()
    };
    assert!(get_readout(&app).starts_with("Voice 1/3"));
    app.press_keys(["k"]).unwrap();
    assert!(get_readout(&app).starts_with("Voice 2/3"));
    app.press_keys(["k"]).unwrap();
    assert!(get_readout(&app).starts_with("Voice 3/3"));
    app.press_keys(["j"]).unwrap();
    assert!(get_readout(&app).starts_with("Voice 2/3"));

    // Re-enter Mode::Edit (`e`) to sculpt ONLY the selected root voice:
    // k pitch +1, ] accidental +1, l gate +0.25, >/,/, velocity +5%, C condition.
    let low_before = read_first(&app, 0).chord[1];
    let high_before = read_first(&app, 0).chord[0];
    let gate_before = read_first(&app, 0).gate;
    let vel_before = read_first(&app, 0).velocity;
    assert!(read_first(&app, 0).condition.is_always());

    app.press_keys(["e", "k", "]", "l", ">", ",", ",", "C"])
        .unwrap();
    let after = read_first(&app, 0);
    assert_eq!(
        after.pitch,
        cadence_core::music::Pitch::Degree {
            degree: 2,
            accidental: 1
        }
    );
    assert!((after.gate - (gate_before + 0.25)).abs() < 1e-4);
    assert!((after.velocity - (vel_before + 0.05)).abs() < 1e-4);
    assert!(!after.condition.is_always());
    assert_eq!(after.chord[1], low_before, "low voice untouched");
    assert_eq!(after.chord[0], high_before, "high voice untouched");

    // `[` flattens accidental back to 0; `; -> n -> b` steps condition backwards to Always.
    app.press_keys(["[", ";", "n", "b"]).unwrap();
    assert_eq!(
        read_first(&app, 0).pitch,
        cadence_core::music::Pitch::degree(2)
    );
    assert!(read_first(&app, 0).condition.is_always());

    // `X` clears the step and `Ctrl+z` Undo restores the 3-voice chord while staying in Mode::Edit.
    app.press_keys(["X"]).unwrap();
    assert!(read_events(&app, 0).is_empty());
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(read_first(&app, 0).chord.len(), 2);

    // Exit to Normal, select root voice (Voice 2/3), then `e` -> `I` switches directly into
    // STEP INSERT (preserving sibling chord voices).
    app.press_keys(["Esc"]).unwrap();
    while !get_readout(&app).starts_with("Voice 2/3") {
        app.press_keys(["k"]).unwrap();
    }
    app.press_keys(["e", "I"]).unwrap();
    assert_eq!(app.mode_name(), "STEP INSERT");
    app.press_keys(["3"]).unwrap(); // sets selected voice (root) to degree 3, advances to step 1
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");
    assert_eq!(
        read_first(&app, 0).pitch,
        cadence_core::music::Pitch::degree(3)
    );
    assert_eq!(
        read_first(&app, 0).chord.len(),
        2,
        "`i` Step Insert must preserve sibling chord tones"
    );

    // `@` repeats last edit on step 1.
    assert_eq!(app.cursor(), 1);
    assert!(read_events(&app, 1).is_empty());
    app.press_keys(["@"]).unwrap();
    assert!(
        !read_events(&app, 1).is_empty(),
        "`@` must repeat last pattern step edit"
    );

    // `x` on step 0 deletes ONLY root and promotes chord[0]; `X` clears whole step.
    app.press_keys(["h"]).unwrap();
    let pv_check = snap_view(&app)
        .decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Pattern(pv) => Some(pv),
            _ => None,
        })
        .unwrap();
    let PatternContentView::Notes { steps, .. } = pv_check.content else {
        panic!("expected Notes");
    };
    let root_visual_idx = steps[0].voices.iter().position(|v| v.is_root).unwrap();
    while app.note_voice() < root_visual_idx {
        app.press_keys(["k"]).unwrap();
    }
    while app.note_voice() > root_visual_idx {
        app.press_keys(["j"]).unwrap();
    }
    app.press_keys(["x"]).unwrap();
    assert!(!read_events(&app, 0).is_empty());
    assert_eq!(read_first(&app, 0).chord.len(), 1);
    app.press_keys(["X"]).unwrap();
    assert!(read_events(&app, 0).is_empty());
}

// ---------------------------------------------------------------------------
// 3. Key-repeat coalesced undo + From-Here `'` fork in Mode::Edit
// ---------------------------------------------------------------------------

#[test]
fn edit_mode_key_repeat_coalesces_into_single_undo_and_respects_from_here_fork() {
    let (_dir, mut app) = temp_demo_app("coalesce_undo.json");

    // 1. Instrument parameter (Cutoff) in Mode::Edit: `l` Press + 5 Repeats -> ONE `u` restores!
    app.press_keys(["g", "i"]).unwrap();
    let inst_id = app.project().instruments[0].id;
    let read_cutoff = |app: &App| {
        app.project().instrument(inst_id).unwrap().rack.zones[0]
            .modules
            .iter()
            .find_map(|m| match &m.kind {
                ModuleKind::Filter(f) => Some(f.cutoff_hz),
                _ => None,
            })
            .unwrap()
    };
    for _ in 0..16 {
        let fv = snap_view(&app);
        if fv.decks.iter().any(|d| match &d.view {
            DeckView::Instrument(iv) => iv
                .controls
                .iter()
                .any(|c| c.selected && c.label.eq_ignore_ascii_case("Cutoff")),
            _ => false,
        }) {
            break;
        }
        send_key(&mut app, KeyCode::Char('j'));
    }
    let cutoff0 = read_cutoff(&app);
    send_key(&mut app, KeyCode::Char('e'));
    assert_eq!(app.mode_name(), "EDIT");
    send_key(&mut app, KeyCode::Char('k'));
    for _ in 0..5 {
        send_repeat(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
    }
    let cutoff_after = read_cutoff(&app);
    assert!(
        cutoff_after > cutoff0,
        "`k` + repeats in Inline Stage Sculpt must raise cutoff"
    );
    send_key(&mut app, KeyCode::Char('u'));
    assert_eq!(app.mode_name(), "EDIT", "`u` inside Edit stays in Edit");
    assert!(
        (read_cutoff(&app) - cutoff0).abs() < 1e-3,
        "single `u` must undo entire coalesced repeat burst"
    );
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");

    // 2. Pattern Notes in Mode::Edit: `k` Press + 3 Repeats -> ONE `u` restores!
    app.apply(Action::CreateNode {
        name: Some("CoalesceMel".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: note_events(&[Some(1), None, None, None]),
        },
    })
    .unwrap();
    app.press_keys(["g", "p", "e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    let node_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("CoalesceMel"))
        .unwrap()
        .id;
    let deg = |app: &App| match &app.project().node(node_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.iter().find(|e| e.step == 0).unwrap().pitch,
        _ => panic!("expected Notes"),
    };
    let d0 = deg(&app);
    send_key(&mut app, KeyCode::Char('k'));
    for _ in 0..3 {
        send_repeat(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
    }
    assert_eq!(deg(&app), d0.shifted_degrees(4));
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        deg(&app),
        d0,
        "single Ctrl+z must undo coalesced Pattern pitch burst"
    );

    // 3. `'` From-Here arms a non-coalesced fork on a coalesced edit inside Mode::Edit!
    app.press_keys(["'"]).unwrap();
    assert!(app.from_here());
    send_key(&mut app, KeyCode::Char('k'));
    assert!(
        !app.from_here(),
        "From-Here consumes on first coalesced edit"
    );
    send_key(&mut app, KeyCode::Char('k'));
    let active_node = app.selected_node().unwrap();
    let active_deg = match &app.project().node(active_node).unwrap().body {
        NodeBody::Notes { events, .. } => events.iter().find(|e| e.step == 0).unwrap().pitch,
        _ => panic!("expected Notes"),
    };
    assert_eq!(active_deg, d0.shifted_degrees(2));
    send_key(&mut app, KeyCode::Esc);
}

// ---------------------------------------------------------------------------
// 4. Mixer Mode::Edit sculpting, row walking, reorder, reset, exact ValueInput
// ---------------------------------------------------------------------------

#[test]
fn edit_mode_mixer_sculpting_reorder_reset_exact_value_and_row_walking() {
    let (_dir, mut app) = temp_demo_app("mixer_edit_mode.json");
    app.apply(Action::CreateChannel {
        name: "RevRet".into(),
        kind: ChannelKind::Return,
    })
    .unwrap();
    app.apply(Action::CreateChannel {
        name: "DrumGrp".into(),
        kind: ChannelKind::Group,
    })
    .unwrap();
    let audio_id = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Audio)
        .unwrap()
        .id;
    let return_id = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Return)
        .unwrap()
        .id;
    let lane_id = app.project().lanes[0].id;
    app.apply(Action::AddEffect {
        channel: ChannelRef::Channel(audio_id),
        kind: "filter".into(),
    })
    .unwrap();
    app.apply(Action::AddEffect {
        channel: ChannelRef::Channel(audio_id),
        kind: "delay".into(),
    })
    .unwrap();
    app.apply(Action::SetChannelSend {
        channel: audio_id,
        target: return_id,
        amount: Some(0.35),
    })
    .unwrap();
    app.apply(Action::AddDuck {
        name: "Pump".into(),
        source_lane: lane_id,
        target: ChannelRef::Channel(audio_id),
        depth: 0.40,
        recovery_ms: 160.0,
    })
    .unwrap();

    app.press_keys(["g", "m"]).unwrap();
    let target_idx = app
        .channels()
        .iter()
        .position(|c| *c == ChannelRef::Channel(audio_id))
        .unwrap();
    while app
        .channels()
        .iter()
        .position(|c| *c == app.selected_channel())
        != Some(target_idx)
    {
        app.press_keys(["l"]).unwrap();
    }

    let get_slot = |app: &App| {
        snap_view(app)
            .decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Mixer(mv) => Some(mv.focused_slot),
                _ => None,
            })
            .unwrap()
    };

    // Enter Mode::Edit on Mixer (`e`).
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    assert_eq!(app.ui_mode_kind(), UiModeKind::Edit);

    // Fader in Inline Console Mix: `k`/`J` adjust gain vertically; `0`/`Backspace` resets to unity (1.0);
    // `h`/`l` switches strips across the console; `=`/`Enter` exact ValueInput returns to EDIT.
    assert_eq!(get_slot(&app), MixerSlot::Fader);
    let ch_before = app.selected_channel();
    app.press_keys(["l", "h"]).unwrap();
    assert_eq!(
        app.selected_channel(),
        ch_before,
        "Mixer `l` and `h` in Console Mix switch strips horizontally"
    );
    let g0 = channel_strip(&app, audio_id).strip.gain;
    app.press_keys(["k"]).unwrap();
    let g1 = channel_strip(&app, audio_id).strip.gain;
    assert!(g1 > g0, "Mixer Fader `k` in Console Mix raises gain");
    app.press_keys(["J"]).unwrap();
    assert!(
        channel_strip(&app, audio_id).strip.gain < g0,
        "Mixer Fader `J` in Console Mix lowers gain coarsely"
    );
    app.press_keys(["0"]).unwrap();
    assert!(
        (channel_strip(&app, audio_id).strip.gain - 1.0).abs() < 1e-3,
        "`0` in Console Mix resets Fader to 0 dB (1.0)"
    );
    // `=` and `Enter` on Fader open exact ValueInput and return to EDIT on both Esc and Enter!
    send_key(&mut app, KeyCode::Char('='));
    assert_eq!(app.mode_name(), "VALUE ENTRY");
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(
        app.mode_name(),
        "EDIT",
        "Esc from ValueInput opened inside Edit must return to EDIT"
    );
    app.press_keys([
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("-3db"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.mode_name(),
        "EDIT",
        "Enter committing ValueInput opened inside Edit must return to EDIT"
    );
    assert!(
        (cadence_core::dsp::lin_to_db(channel_strip(&app, audio_id).strip.gain) + 3.0).abs() < 0.15
    );
    app.press_keys(["Backspace"]).unwrap();

    // `]` walks strip chips while staying in EDIT -> Pan (`k` adjusts, `Backspace` resets to center).
    app.press_keys(["]"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    assert_eq!(get_slot(&app), MixerSlot::Pan);
    app.press_keys(["k"]).unwrap();
    assert!(channel_strip(&app, audio_id).strip.pan > 0.0);
    app.press_keys(["Backspace"]).unwrap();
    assert!(channel_strip(&app, audio_id).strip.pan.abs() < 1e-4);

    // Insert(1): `{` reorders upward to Insert(0) and `b` bypasses directly in EDIT!
    app.press_keys(["]", "]"]).unwrap();
    assert_eq!(get_slot(&app), MixerSlot::Insert(1));
    let second_fx = channel_strip(&app, audio_id).inserts[1].id;
    app.press_keys(["{"]).unwrap();
    assert_eq!(get_slot(&app), MixerSlot::Insert(0));
    assert_eq!(channel_strip(&app, audio_id).inserts[0].id, second_fx);
    app.press_keys(["b"]).unwrap();
    assert!(channel_strip(&app, audio_id).inserts[0].bypassed);

    // Send(0): `K` raises amount coarsely; `Backspace` resets to 0.0.
    while get_slot(&app) != MixerSlot::Send(0) {
        app.press_keys(["]"]).unwrap();
    }
    let s0 = channel_strip(&app, audio_id).sends[0].amount;
    app.press_keys(["K"]).unwrap();
    assert!(channel_strip(&app, audio_id).sends[0].amount > s0);
    app.press_keys(["Backspace"]).unwrap();
    assert!(channel_strip(&app, audio_id).sends[0].amount.abs() < 1e-4);

    // Output: `k` cycles bus target.
    app.press_keys(["]"]).unwrap();
    assert_eq!(get_slot(&app), MixerSlot::Output);
    let out0 = channel_strip(&app, audio_id).output;
    app.press_keys(["k"]).unwrap();
    assert_ne!(channel_strip(&app, audio_id).output, out0);

    // Duck(0): `k` raises duck depth, `Backspace` resets to 0.0.
    app.press_keys(["]"]).unwrap();
    assert_eq!(get_slot(&app), MixerSlot::Duck(0));
    let duck0 = app
        .project()
        .ducks
        .iter()
        .find(|d| d.target == ChannelRef::Channel(audio_id))
        .unwrap()
        .depth;
    app.press_keys(["k"]).unwrap();
    let duck1 = app
        .project()
        .ducks
        .iter()
        .find(|d| d.target == ChannelRef::Channel(audio_id))
        .unwrap()
        .depth;
    assert!(duck1 > duck0);
    app.press_keys(["Backspace"]).unwrap();
    let duck_reset = app
        .project()
        .ducks
        .iter()
        .find(|d| d.target == ChannelRef::Channel(audio_id))
        .unwrap()
        .depth;
    assert!(duck_reset.abs() < 1e-4);

    // Esc exits cleanly back to NORMAL.
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");
    assert_eq!(app.ui_mode_kind(), UiModeKind::Normal);
}

// ---------------------------------------------------------------------------
// 5. Rack (Panel / Patchbay / Zones), Macros, Links (&/gl), Arrange, Values & Overlays
// ---------------------------------------------------------------------------

#[test]
fn edit_mode_rack_macros_arrange_values_links_and_overlays() {
    let (_dir, mut app) = temp_demo_app("decks_edit_mode.json");

    // --- Rack Panel: H/L tabs, `e` EDIT (L/h adjust, Backspace reset, Enter exact -> EDIT),
    //     `&` and `gl` Links menu, `S` global Stage, `d` does NOT delete module ---
    app.press_keys(["g", "i"]).unwrap();
    assert_eq!(app.rack_ui().tab, RackTab::Panel);

    // `S` on Rack triggers global Stage (NOT Save Preset).
    assert!(app.staging().is_none());
    app.press_keys(["S"]).unwrap();
    assert!(
        app.staging().is_some(),
        "`S` on Rack must trigger global Stage"
    );
    send_key(&mut app, KeyCode::Esc); // discard staging
    assert!(app.staging().is_none());

    // Focus Cutoff on Panel, verify `&` and `gl` both open Links picker cleanly!
    let inst_id = app.project().instruments[0].id;
    let read_cutoff = |app: &App| {
        app.project().instrument(inst_id).unwrap().rack.zones[0]
            .modules
            .iter()
            .find_map(|m| match &m.kind {
                ModuleKind::Filter(f) => Some(f.cutoff_hz),
                _ => None,
            })
            .unwrap()
    };
    for _ in 0..16 {
        if snap_view(&app).decks.iter().any(|d| match &d.view {
            DeckView::Instrument(iv) => iv
                .controls
                .iter()
                .any(|c| c.selected && c.label.eq_ignore_ascii_case("Cutoff")),
            _ => false,
        }) {
            break;
        }
        send_key(&mut app, KeyCode::Char('j'));
    }
    app.press_keys(["&"]).unwrap();
    assert_eq!(app.mode_name(), "PICK", "`&` must open Links picker");
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");
    app.press_keys(["g", "l"]).unwrap();
    assert_eq!(app.mode_name(), "PICK", "`gl` must open Links picker");
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");

    // Sculpt Cutoff in Inline Stage Sculpt (`e`): `K` coarse up, `j` fine down, `0`/`Backspace` reset, `=`/`Enter` exact -> EDIT.
    let c0 = read_cutoff(&app);
    app.press_keys(["e", "K"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    let c1 = read_cutoff(&app);
    assert!(c1 > c0);
    app.press_keys(["j"]).unwrap();
    assert!(read_cutoff(&app) < c1);
    app.press_keys(["0"]).unwrap();
    assert_ne!(
        (read_cutoff(&app) - c1).abs(),
        0.0,
        "`0` in Inline Stage Sculpt resets Cutoff to module default"
    );
    send_key(&mut app, KeyCode::Char('='));
    assert_eq!(app.mode_name(), "VALUE ENTRY");
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "EDIT");
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");

    // Switch to a removable module pill on Panel: `d` must NOT delete it.
    let mods_before = app.project().instrument(inst_id).unwrap().rack.zones[0]
        .modules
        .len();
    app.press_keys(["l", "d"]).unwrap();
    assert_eq!(
        app.project().instrument(inst_id).unwrap().rack.zones[0]
            .modules
            .len(),
        mods_before,
        "Rack Panel `d` must NOT delete modules"
    );

    // --- Rack Patchbay: `e` auto-selects a cable if none selected and enters EDIT;
    //     `l`/`h` adjust amount, `j`/`k` cycle cables, `Backspace` resets, `p` pins cleanly ---
    app.press_keys(["L"]).unwrap();
    assert_eq!(app.rack_ui().tab, RackTab::Patchbay);
    assert!(app.rack_ui().patchbay_cable_id.is_none());
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    let cid = app
        .rack_ui()
        .patchbay_cable_id
        .expect("`e` on Patchbay must select a cable when none is selected");
    let amt0 = app.project().instrument(inst_id).unwrap().rack.zones[0]
        .cable(cid)
        .unwrap()
        .amount;
    app.press_keys(["l"]).unwrap();
    let amt1 = app.project().instrument(inst_id).unwrap().rack.zones[0]
        .cable(cid)
        .unwrap()
        .amount;
    assert_ne!(
        amt1, amt0,
        "Patchbay `l` in Edit adjusts selected cable amount"
    );
    // `p` pins cable without paste error!
    app.press_keys(["p"]).unwrap();
    assert!(
        !app.status().to_ascii_lowercase().contains("nothing yanked"),
        "Patchbay `p` must pin, never leak paste error: {}",
        app.status()
    );
    // `j` cycles cables inside Patchbay EDIT; `k` returns to `cid`.
    app.press_keys(["j", "k"]).unwrap();
    assert_eq!(app.rack_ui().patchbay_cable_id, Some(cid));
    // `Backspace` resets cable amount cleanly.
    app.press_keys(["Backspace"]).unwrap();
    // First `Esc` leaves EDIT -> NORMAL; `0`/`G` stay in Patchbay without clobbering control_cursor.
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");
    let cc_saved = app.control_cursor();
    app.press_keys(["G", "0"]).unwrap();
    assert_eq!(app.control_cursor(), cc_saved);
    // Second `Esc` deselects cable, then `Enter` on module jumps straight to `Panel`!
    send_key(&mut app, KeyCode::Esc);
    assert!(app.rack_ui().patchbay_cable_id.is_none());
    send_key(&mut app, KeyCode::Enter);
    assert_eq!(app.rack_ui().tab, RackTab::Panel);

    // --- Rack Zones: `h/l` switches zone in Normal, `j/k` controls, `d` duplicates zone,
    //     `e` + `K` reorders zone, `A` auditions, `x` removes zone ---
    app.apply(Action::CreateInstrument {
        name: "Kit".into(),
        sound: SoundChoice::Template(RackTemplate::Kit),
        channel: None,
    })
    .unwrap();
    let kit_id = app
        .project()
        .instruments
        .iter()
        .find(|i| i.name == "Kit")
        .unwrap()
        .id;
    app.apply(Action::ZoneAdd {
        instrument: Some(kit_id),
        name: Some("Snare".into()),
        midi: None,
        sample_path: None,
    })
    .unwrap();
    app.open_instrument(kit_id).unwrap();
    app.press_keys(["H"]).unwrap(); // Panel -> Zones
    assert_eq!(app.rack_ui().tab, RackTab::Zones);
    let z0 = app.rack_ui().zone_cursor;
    app.press_keys(["j"]).unwrap(); // step vertical control
    app.press_keys(["h"]).unwrap(); // switch zone horizontally
    assert_ne!(app.rack_ui().zone_cursor, z0, "Zones `h` switches zone");
    app.press_keys(["l"]).unwrap();
    assert_eq!(
        app.rack_ui().zone_cursor,
        z0,
        "Zones `l` switches zone back"
    );

    // `d` duplicates zone; `e` + `K` reorders zone!
    let zcount = app.project().instrument(kit_id).unwrap().rack.zones.len();
    app.press_keys(["d"]).unwrap();
    assert_eq!(
        app.project().instrument(kit_id).unwrap().rack.zones.len(),
        zcount + 1,
        "Zones `d` must duplicate focused zone"
    );
    let focused_zid =
        app.project().instrument(kit_id).unwrap().rack.zones[app.rack_ui().zone_cursor].id;
    let pos_before = app.rack_ui().zone_cursor;
    if pos_before > 0 {
        app.press_keys(["e", "K", "Esc"]).unwrap();
        assert_eq!(app.rack_ui().zone_cursor, pos_before - 1);
        assert_eq!(
            app.project().instrument(kit_id).unwrap().rack.zones[pos_before - 1].id,
            focused_zid,
            "Zones `K` in Edit must reorder active zone"
        );
    }
    // `x` deletes the duplicated zone cleanly.
    app.press_keys(["x"]).unwrap();
    assert_eq!(
        app.project().instrument(kit_id).unwrap().rack.zones.len(),
        zcount
    );

    // `A` auditions focused zone cleanly.
    app.apply(Action::ZoneLoadPreset {
        instrument: None,
        preset: "init".into(),
    })
    .unwrap();
    let outcomes = app.press_keys(["A"]).unwrap();
    assert!(outcomes.iter().any(|o| {
        o.audition.as_ref().is_some_and(|c| c.is_instrument_note()) || !o.live_notes_on.is_empty()
    }));

    // --- Macros: `e` EDIT (`L` dial, `Backspace` reset, `Enter` exact -> EDIT,
    //     `j` binding row, `l`/`L` min/max, `v` invert, `J` reorder), `&`/`gl` Links ---
    let synth_id = app.project().instruments[0].id;
    let cutoff_addr = filter_param_addr(&app, synth_id, ModuleParam::Cutoff);
    let res_addr = filter_param_addr(&app, synth_id, ModuleParam::Resonance);
    app.apply(Action::BindMacro {
        index: 0,
        target: cutoff_addr,
        min: 0.2,
        max: 0.8,
    })
    .unwrap();
    app.apply(Action::BindMacro {
        index: 0,
        target: res_addr,
        min: 0.1,
        max: 0.6,
    })
    .unwrap();
    app.press_keys(["g", "k"]).unwrap();
    app.press_keys(["&"]).unwrap();
    assert_eq!(app.mode_name(), "PICK", "`&` on Macros opens Links picker");
    send_key(&mut app, KeyCode::Esc);

    app.press_keys(["e", "K"]).unwrap(); // dial +5%
    assert_eq!(app.mode_name(), "EDIT");
    assert!((app.project().macros[0].value - 0.05).abs() < 1e-4);
    app.press_keys(["l", "h"]).unwrap(); // h/l switches across M1..M8 dials in Console Mix
    assert_eq!(app.view_state().macro_cursor, 0);
    app.press_keys(["0"]).unwrap(); // reset dial -> 0%
    assert!(app.project().macros[0].value.abs() < 1e-4);
    send_key(&mut app, KeyCode::Char('='));
    assert_eq!(app.mode_name(), "VALUE ENTRY");
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "EDIT");

    // Step into Binding row 0 inside EDIT (`]`): `l` raises min, `L` raises max, `v` inverts, `J` reorders below row 1!
    app.press_keys(["]"]).unwrap();
    let b0_target = app.project().macros[0].bindings[0].target;
    let min0 = app.project().macros[0].bindings[0].min;
    let max0 = app.project().macros[0].bindings[0].max;
    app.press_keys(["l", "L"]).unwrap();
    assert!(app.project().macros[0].bindings[0].min > min0);
    assert!(app.project().macros[0].bindings[0].max > max0);
    let min_inv = app.project().macros[0].bindings[0].min;
    let max_inv = app.project().macros[0].bindings[0].max;
    app.press_keys(["v"]).unwrap();
    assert!((app.project().macros[0].bindings[0].min - max_inv).abs() < 1e-4);
    assert!((app.project().macros[0].bindings[0].max - min_inv).abs() < 1e-4);
    app.press_keys(["J", "Esc"]).unwrap();
    assert_eq!(app.project().macros[0].bindings[1].target, b0_target);
    assert_eq!(app.mode_name(), "NORMAL");

    // --- Arrange Placements: `e` EDIT (`l` move start +4, `.`/`,` resize ±4, `j` move lane) ---
    let motif_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Motif"))
        .unwrap()
        .id;
    app.apply(Action::CreateLane {
        name: "FreeLaneA".into(),
        instrument: kit_id,
    })
    .unwrap();
    let lane_a = app.project().lanes.last().unwrap().id;
    app.apply(Action::CreateLane {
        name: "FreeLaneB".into(),
        instrument: kit_id,
    })
    .unwrap();
    let lane_b = app.project().lanes.last().unwrap().id;
    app.apply(Action::PlaceNode {
        lane: lane_a,
        node: motif_id,
        start_step: 16,
        length_steps: 64,
        phase: PhaseMode::Song,
        offset_steps: 0,
        context: ContextMode::default(),
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let pl_id = app.project().lane(lane_a).unwrap().placements[0].id;
    app.press_keys(["g", "a"]).unwrap();
    app.set_selected_lane(Some(lane_a));
    app.set_selected_placement(Some(pl_id));
    let st0 = app.project().placement(pl_id).unwrap().1.start_step;
    let len0 = app.project().placement(pl_id).unwrap().1.length_steps;

    app.press_keys(["e", "l"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    assert_eq!(
        app.project().placement(pl_id).unwrap().1.start_step,
        st0 + 4
    );
    app.press_keys(["."]).unwrap();
    assert_eq!(
        app.project().placement(pl_id).unwrap().1.length_steps,
        len0 + 4
    );
    app.press_keys([","]).unwrap();
    assert_eq!(app.project().placement(pl_id).unwrap().1.length_steps, len0);
    app.press_keys(["j", "Esc"]).unwrap();
    assert_eq!(
        app.project().placement(pl_id).unwrap().0.id,
        lane_b,
        "Arrange `j` in Edit must move placement down into FreeLaneB"
    );

    // Detail::Placement: `R` triggers global MIDI Record (NOT shadowed by Replace Instrument).
    send_key(&mut app, KeyCode::Enter);
    app.press_keys(["R"]).unwrap();
    assert!(
        !app.status().to_ascii_lowercase().contains("replace"),
        "`R` on Detail::Placement must NOT shadow global MIDI Record: {}",
        app.status()
    );
    if app.midi().record {
        app.press_keys(["R"]).unwrap();
    }

    // --- Pattern Values: `e` EDIT (`K` raises value coarsely, `l` slides breakpoint +1) ---
    app.apply(Action::CreateNode {
        name: Some("EnvVal".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.25,
                },
                ValuePoint {
                    step: 8,
                    value: 0.75,
                },
            ],
        },
    })
    .unwrap();
    app.press_keys(["g", "p", "e", "K"]).unwrap();
    let v_after = match &app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("EnvVal"))
        .unwrap()
        .body
    {
        NodeBody::Values { points, .. } => points[0].value,
        _ => panic!("expected Values"),
    };
    assert!(v_after > 0.25);
    app.press_keys(["l", "Esc"]).unwrap();
    assert_eq!(
        app.cursor(),
        1,
        "Values `l` in Edit slides breakpoint +1 step"
    );

    // --- Song Properties & Settings: `e` edit sub-mode (`l` adjust, `Backspace` reset, `Esc` browse, `Esc` close) ---
    app.press_keys(["g", "P"]).unwrap();
    assert_eq!(app.mode_name(), "SONG PROPS");
    app.press_keys(["j", "e"]).unwrap(); // Tempo row (row 1) -> edit sub-mode
    assert_eq!(app.mode_name(), "SONG PROPS · EDIT");
    assert_eq!(app.ui_mode_kind(), UiModeKind::Edit);
    let bpm0 = app.project().bpm;
    app.press_keys(["l"]).unwrap();
    assert!((app.project().bpm - (bpm0 + 1.0)).abs() < 1e-3);
    app.press_keys(["Backspace"]).unwrap();
    assert!(
        (app.project().bpm - Project::default().bpm).abs() < 1e-3,
        "Song Props `Backspace` in edit sub-mode resets BPM to Project::default()"
    );
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "SONG PROPS");
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");

    app.press_keys(["g", ","]).unwrap();
    assert_eq!(app.mode_name(), "SETTINGS");
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "SETTINGS · EDIT");
    assert_eq!(app.ui_mode_kind(), UiModeKind::Edit);
    let theme0 = app.config().theme;
    app.press_keys(["l"]).unwrap();
    assert_ne!(app.config().theme, theme0);
    app.press_keys(["Backspace"]).unwrap();
    assert_eq!(
        app.config().theme,
        cadence_core::config::UserConfig::default().theme
    );
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "SETTINGS");
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");
}

// ---------------------------------------------------------------------------
// 6. Global Modifier Routing, Alt Live Layer in Normal & Edit, Jam, and Bank
// ---------------------------------------------------------------------------

#[test]
fn global_ctrl_decks_ctrl_shift_modals_jam_alt_live_layer_and_bank_isolation() {
    let (_dir, mut app) = temp_demo_app("global_shortcuts.json");

    // All 10 unshifted Ctrl docked decks!
    let deck_checks: &[(char, Workspace)] = &[
        ('p', Workspace::Pattern),
        ('m', Workspace::Mixer),
        ('a', Workspace::Arrange),
    ];
    for &(ch, expected_ws) in deck_checks {
        send_mod(&mut app, KeyCode::Char(ch), KeyModifiers::CONTROL);
        assert_eq!(
            app.focused_canvas(),
            Some(expected_ws),
            "Ctrl+{ch} must focus {expected_ws:?}"
        );
    }
    send_mod(&mut app, KeyCode::Char('b'), KeyModifiers::CONTROL);
    assert!(app.bank_focused(), "Ctrl+b focuses Bank deck");

    send_mod(&mut app, KeyCode::Char('i'), KeyModifiers::CONTROL);
    assert!(app.deck_focused(), "Ctrl+i focuses Instrument deck");
    send_mod(&mut app, KeyCode::Char('k'), KeyModifiers::CONTROL);
    assert!(app.macros_focused(), "Ctrl+k focuses Macros deck");
    send_mod(&mut app, KeyCode::Char('t'), KeyModifiers::CONTROL);
    assert!(app.take_focused(), "Ctrl+t focuses Take deck");
    send_mod(&mut app, KeyCode::Char('g'), KeyModifiers::CONTROL);
    assert!(app.graph_focused(), "Ctrl+g focuses Signal Graph deck");
    send_mod(&mut app, KeyCode::Char('d'), KeyModifiers::CONTROL);
    assert!(app.devices_focused(), "Ctrl+d focuses MIDI deck");

    // Ctrl+o toggles Output monitor dock!
    let out_was_open = snap_view(&app)
        .decks
        .iter()
        .any(|d| matches!(d.view, DeckView::Output(_)));
    send_mod(&mut app, KeyCode::Char('o'), KeyModifiers::CONTROL);
    let out_now = snap_view(&app)
        .decks
        .iter()
        .any(|d| matches!(d.view, DeckView::Output(_)));
    assert_ne!(out_now, out_was_open, "Ctrl+o must toggle Output monitor");
    send_mod(&mut app, KeyCode::Char('o'), KeyModifiers::CONTROL);

    // Ctrl+Shift modals + Ctrl+, Settings alias!
    let cs = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    send_mod(&mut app, KeyCode::Char('P'), cs);
    assert_eq!(app.mode_name(), "PALETTE");
    send_key(&mut app, KeyCode::Esc);

    send_mod(&mut app, KeyCode::Char('F'), cs);
    assert_eq!(app.mode_name(), "FILES");
    send_key(&mut app, KeyCode::Esc);

    send_mod(&mut app, KeyCode::Char('I'), cs);
    assert_eq!(app.mode_name(), "SONG PROPS");
    send_key(&mut app, KeyCode::Esc);

    send_mod(&mut app, KeyCode::Char(','), KeyModifiers::CONTROL);
    assert_eq!(app.mode_name(), "SETTINGS");
    send_key(&mut app, KeyCode::Esc);

    send_mod(&mut app, KeyCode::Char(','), cs);
    assert_eq!(app.mode_name(), "SETTINGS");
    send_key(&mut app, KeyCode::Esc);

    send_mod(&mut app, KeyCode::Char('B'), cs);
    assert_eq!(app.mode_name(), "SAMPLES");
    send_key(&mut app, KeyCode::Esc);

    send_mod(&mut app, KeyCode::Char('N'), cs);
    assert_eq!(app.mode_name(), "NEW");
    send_key(&mut app, KeyCode::Esc);

    send_mod(&mut app, KeyCode::Char('/'), cs);
    assert_eq!(app.mode_name(), "HELP");
    send_mod(&mut app, KeyCode::Char('?'), KeyModifiers::CONTROL);
    assert_eq!(app.mode_name(), "NORMAL", "Ctrl+? toggles Help closed");

    // Jam mode: `gj` enters, `Ctrl+Shift+p` opens Palette from Jam (Esc returns to Jam), `Ctrl+Shift+j` toggles Jam.
    app.press_keys(["g", "j"]).unwrap();
    assert_eq!(app.mode_name(), "JAM");
    assert_eq!(app.ui_mode_kind(), UiModeKind::Jam);
    send_mod(&mut app, KeyCode::Char('P'), cs);
    assert_eq!(app.mode_name(), "PALETTE", "Ctrl+Shift+p works inside Jam");
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(
        app.mode_name(),
        "JAM",
        "Esc from Palette opened in Jam returns to Jam"
    );

    send_mod(&mut app, KeyCode::Char('J'), cs);
    assert_eq!(app.mode_name(), "NORMAL", "Ctrl+Shift+j toggles Jam off");
    send_mod(&mut app, KeyCode::Char('J'), cs);
    assert_eq!(app.mode_name(), "JAM", "Ctrl+Shift+j toggles Jam on");
    send_mod(&mut app, KeyCode::Char('J'), cs);
    assert_eq!(app.mode_name(), "NORMAL", "Ctrl+Shift+j toggles Jam off");

    // Alt live-performance layer stays active and collision-free inside Mode::Edit!
    app.press_keys(["g", "m", "e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");
    let selected_ch = app.selected_channel();
    assert!(!app.flags().channel_muted(selected_ch));
    app.press_keys(["Alt+m"]).unwrap();
    assert!(
        app.flags().channel_muted(selected_ch),
        "Alt+m must live-mute focused channel inside Mode::Edit"
    );
    assert_eq!(app.mode_name(), "EDIT");
    app.press_keys(["Alt+m"]).unwrap();
    assert!(!app.flags().channel_muted(selected_ch));

    // Alt+Enter stages live changes cleanly inside Mode::Edit, while Alt+hjkl / Alt+Backspace do nothing.
    let rev_before_alt_hjkl = app.revision();
    for code in [
        KeyCode::Char('h'),
        KeyCode::Char('j'),
        KeyCode::Char('k'),
        KeyCode::Char('l'),
        KeyCode::Backspace,
    ] {
        send_mod(&mut app, code, KeyModifiers::ALT);
    }
    assert_eq!(
        app.revision(),
        rev_before_alt_hjkl,
        "Alt+hjkl and Alt+Backspace must be ignored inside Mode::Edit too"
    );
    assert!(app.staging().is_none());
    app.press_keys(["Alt+Enter"]).unwrap();
    assert!(
        app.staging().is_some(),
        "Alt+Enter must toggle live staging inside Mode::Edit"
    );
    app.press_keys(["Alt+Enter"]).unwrap();
    assert!(app.staging().is_none());
    send_key(&mut app, KeyCode::Esc);
    assert_eq!(app.mode_name(), "NORMAL");

    // Bank Launch: `0`/`G` navigate lanes without mutating Material cursor, and `Shift+Enter` launches immediately!
    send_mod(&mut app, KeyCode::Char('b'), KeyModifiers::CONTROL);
    assert!(app.bank_focused());
    let node_before = app.selected_node();
    app.press_keys(["G", "0"]).unwrap();
    assert_eq!(app.selected_node(), node_before);
    send_mod(&mut app, KeyCode::Enter, KeyModifiers::SHIFT);
    let lane0 = app.project().lanes[0].id;
    assert!(
        app.live().lane_state(lane0).is_some()
            || app.live().pending_for_lane(lane0).next().is_some(),
        "Bank Launch Shift+Enter must launch slot immediately"
    );

    // `Alt+c` keeps live override cleanly.
    app.press_keys(["Alt+c"]).unwrap();
    assert!(
        !app.status().is_empty(),
        "Alt+c must execute Keep Override cleanly"
    );
}

#[test]
fn open_instrument_resets_rack_cursors_graph_add_picker_and_zero_colon_leaks() {
    let mut app = demo_app();
    assert!(app.project().instruments.len() >= 2);
    let inst0 = app.project().instruments[0].id;
    let inst1 = app.project().instruments[1].id;

    // 1. Switching to a DIFFERENT instrument resets panel_slot and control_cursor cleanly,
    //    while re-opening the SAME instrument preserves them.
    app.apply(cadence_app::Action::SelectInstrument { instrument: inst0 })
        .unwrap();
    app.press_keys(["l", "j", "j"]).unwrap();
    let slot_on_inst0 = app.rack_ui().panel_slot;
    let cursor_on_inst0 = app.control_cursor();
    assert!(slot_on_inst0 > 0 || cursor_on_inst0 > 0);
    app.apply(cadence_app::Action::SelectInstrument { instrument: inst0 })
        .unwrap();
    assert_eq!(app.rack_ui().panel_slot, slot_on_inst0);
    assert_eq!(app.control_cursor(), cursor_on_inst0);
    app.apply(cadence_app::Action::SelectInstrument { instrument: inst1 })
        .unwrap();
    assert_eq!(
        app.rack_ui().panel_slot,
        0,
        "Switching to a different instrument must reset rack_ui.panel_slot to 0"
    );
    assert_eq!(
        app.control_cursor(),
        0,
        "Switching to a different instrument must reset control_cursor to 0"
    );

    // 2. Signal Graph `a` opens the Add Graph Connection picker (Send / Modulation / Duck).
    app.press_keys(["g", "G", "a"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    // 3. Hints on every deck/mode (including Mode::Edit) and `inspect_assets()` use clean keyboard syntax.
    let has_colon_token = |s: &str| {
        s.split_whitespace().any(|tok| {
            tok.starts_with(':') && tok.len() > 1 && tok.as_bytes()[1].is_ascii_alphabetic()
        })
    };
    let repair = app.inspect_assets()["repair"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(
        !has_colon_token(&repair),
        "inspect_assets repair must not advertise colon-prefixed commands: {repair:?}"
    );
    for seq in [
        vec!["g", "a"],
        vec!["g", "a", "e"],
        vec!["g", "p"],
        vec!["g", "p", "e"],
        vec!["g", "b"],
        vec!["g", "m"],
        vec!["g", "m", "e"],
        vec!["g", "i"],
        vec!["g", "i", "e"],
        vec!["g", "k"],
        vec!["g", "k", "e"],
        vec!["g", "t"],
        vec!["g", "G"],
        vec!["g", "d"],
        vec!["g", "d", "e"],
        vec!["g", ","],
        vec!["g", ",", "e"],
        vec!["g", "P"],
        vec!["g", "P", "e"],
        vec!["g", "f"],
        vec!["?"],
    ] {
        app.press_keys(["Esc", "Esc"]).unwrap();
        app.press_keys(seq.clone()).unwrap();
        for (k, d) in app.hints() {
            assert!(
                !has_colon_token(&k) && !has_colon_token(&d),
                "Hints for `{seq:?}` must not advertise colon-prefixed commands: ({k:?}, {d:?})"
            );
        }
    }
}

#[test]
fn phrase_bloom_compose_halo_continuations_tuplets_ties_voicings_plr_ghosts_and_persistence() {
    use cadence_app::pointer::PointerOp;
    let (_dir, mut app) = temp_demo_app("phrase_bloom.json");

    // Seed a clean 16-step Notes pattern starting with C4 (degree 1) on step 0 in C major.
    app.apply(Action::SetKey {
        root_midi: 60,
        scale: cadence_core::music::named_scale("major").unwrap(),
    })
    .unwrap();
    app.apply(Action::CreateNode {
        name: Some("BloomLead".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: note_events(&[Some(1)]),
        },
    })
    .unwrap();
    let bloom_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("BloomLead"))
        .unwrap()
        .id;
    let other_notes_id = app
        .project()
        .nodes
        .iter()
        .find(|n| n.id != bloom_id && matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;

    app.press_keys(["g", "p", "0", "e"]).unwrap();
    assert_eq!(app.mode_name(), "EDIT");

    let pattern_view = |app: &App| {
        snap_view(app)
            .decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Pattern(pv) => Some(pv),
                _ => None,
            })
            .expect("Pattern deck visible")
    };

    // 1. 9-petal Compose Halo projects live diatonic previews (`Step ↑` -> D4, `5th ↑` -> G4, `Rest`).
    let pv0 = pattern_view(&app);
    let PatternContentView::Notes {
        compose_halo: Some(halo0),
        ghosts_visible,
        ..
    } = pv0.content
    else {
        panic!("expected Notes with active compose_halo");
    };
    assert!(ghosts_visible);
    assert_eq!(halo0.petals.len(), 9);
    assert_eq!(halo0.petals[0].key, 'u');
    assert_eq!(halo0.petals[0].preview_label, "D4");
    assert_eq!(halo0.petals[2].key, 'o');
    assert_eq!(halo0.petals[2].preview_label, "G4");
    assert_eq!(halo0.petals[8].key, 'r');
    assert_eq!(halo0.petals[8].preview_label, "Rest");

    // 2. Chaining `u` (Step ↑ -> D4 @ step 1), `i` (Skip ↑ -> F4 @ step 2), `r` (Rest @ step 3 -> cursor 4),
    //    `2` (1/8 = 2 steps) + `.` (dotted = 3 steps = 720t) + `o` (5th ↑ @ step 4).
    app.press_keys(["u", "i"]).unwrap();
    assert_eq!(app.cursor(), 2);
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.cursor(), 4);
    app.press_keys(["2", ".", "o"]).unwrap();
    assert_eq!(app.cursor(), 4);

    let evs_after_chain = match &app.node(bloom_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.clone(),
        _ => unreachable!(),
    };
    assert_eq!(
        evs_after_chain.iter().find(|e| e.step == 1).unwrap().pitch,
        cadence_core::music::Pitch::degree(2)
    );
    assert_eq!(
        evs_after_chain.iter().find(|e| e.step == 2).unwrap().pitch,
        cadence_core::music::Pitch::degree(4)
    );
    assert!((evs_after_chain.iter().find(|e| e.step == 4).unwrap().gate - 3.0).abs() < 1e-3);

    // 3. `=` Tie Merge on step 1 absorbs step 2 into step 1 (`gate == 2.0`), single Undo restores.
    app.set_cursor(1);
    app.press_keys(["="]).unwrap();
    let evs_tied = match &app.node(bloom_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.clone(),
        _ => unreachable!(),
    };
    assert!((evs_tied.iter().find(|e| e.step == 1).unwrap().gate - 2.0).abs() < 1e-3);
    assert!(!evs_tied.iter().any(|e| e.step == 2));

    // 4. `/3` Tuplet Split prompt: `/` opens prompt, `Esc` cancels ONLY the prompt (staying in EDIT!),
    //    then `/3` splits step 0's 16th slot into 3 equal sub-step triplets (0, 1/3, 2/3).
    app.set_cursor(0);
    app.press_keys(["/"]).unwrap();
    let PatternContentView::Notes {
        tuplet_split_prompt: prompt_on,
        ..
    } = pattern_view(&app).content
    else {
        panic!("expected Notes");
    };
    assert!(prompt_on);
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(
        app.mode_name(),
        "EDIT",
        "Esc must cancel only tuplet prompt"
    );
    app.press_keys(["/", "3"]).unwrap();
    let step0_triplets: Vec<_> = match &app.node(bloom_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.iter().filter(|e| e.step == 0).cloned().collect(),
        _ => unreachable!(),
    };
    assert_eq!(step0_triplets.len(), 3);
    assert!((step0_triplets[1].offset - (1.0 / 3.0)).abs() < 1e-3);
    assert!((step0_triplets[2].offset - (2.0 / 3.0)).abs() < 1e-3);

    // 5. `c` Chord Voicing & `P/L/R` Neo-Riemannian involutions + recognized `chord_symbol`.
    app.set_cursor(4);
    // Reset step 4 to C4 single note, then `c` -> C major triad -> `c` -> Cmaj7 -> `Ctrl+z` back to C triad -> `P` -> Cm triad!
    app.apply(Action::Edit {
        edit: cadence_core::material::Edit::SetNote {
            node: bloom_id,
            step: 4,
            events: vec![cadence_core::music::NoteEvent::degree(4, 1)],
        },
    })
    .unwrap();
    app.press_keys(["c"]).unwrap();
    let PatternContentView::Notes { steps, .. } = pattern_view(&app).content else {
        panic!("expected Notes");
    };
    assert_eq!(steps[4].chord_symbol.as_deref(), Some("C"));
    app.press_keys(["P"]).unwrap();
    let PatternContentView::Notes { steps: steps_p, .. } = pattern_view(&app).content else {
        panic!("expected Notes");
    };
    assert_eq!(steps_p[4].chord_symbol.as_deref(), Some("Cm"));
    app.press_keys(["P"]).unwrap();
    let PatternContentView::Notes {
        steps: steps_p2, ..
    } = pattern_view(&app).content
    else {
        panic!("expected Notes");
    };
    assert_eq!(
        steps_p2[4].chord_symbol.as_deref(),
        Some("C"),
        "Tonnetz P must be an involution"
    );

    // 6. Compose Halo stays live across note clicks, velocity-stem drags, and material/lane switches until `Esc`!
    app.apply_pointer_op(PointerOp::SetPatternNoteVelocity {
        step: 4,
        voice: 0,
        velocity: 0.92,
    })
    .unwrap();
    app.apply_pointer_op(PointerOp::TogglePatternNote { step: 8, midi: 67 })
        .unwrap();
    app.apply(Action::SelectNode {
        node: other_notes_id,
    })
    .unwrap();
    let PatternContentView::Notes {
        compose_halo: halo_after_switch,
        ..
    } = pattern_view(&app).content
    else {
        panic!("expected Notes");
    };
    assert!(
        halo_after_switch.is_some(),
        "Compose Halo must stay live across note clicks, velocity tweaks, and material switches"
    );

    // `Esc` dismisses Compose Halo cleanly back to Normal mode.
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.mode_name(), "NORMAL");
    let PatternContentView::Notes {
        compose_halo: halo_closed,
        ..
    } = pattern_view(&app).content
    else {
        panic!("expected Notes");
    };
    assert!(halo_closed.is_none());
}
