//! Integration tests for a part's chain: the `CHAIN` rows on the Part deck, adding and removing
//! transforms in place by key, by `:wrap` / `:unwrap` and by typed action, and the names new
//! derivations are given.
use cadence_app::authoring::DraftField;
use cadence_app::{Action, App, ChainSite, ControlTarget, Detail, Request};
use cadence_core::material::{Id, PatternKind, Project};

/// An empty project with one part, `Pad`, playing the literal pattern `Pad motif`.
fn pad_app() -> (App, Id, Id) {
    let mut app = App::new_in_memory(Project::empty(), "empty.json".into()).unwrap();
    app.execute_command("part new Pad synth 0 . 2 .").unwrap();
    let part = app.project().parts[0].id;
    let motif = app.project().parts[0].pattern;
    (app, part, motif)
}

fn chain_names(app: &App, part: Id) -> Vec<String> {
    let project = app.project();
    let pattern = project.parts.iter().find(|p| p.id == part).unwrap().pattern;
    project
        .chain(pattern)
        .into_iter()
        .map(|id| project.pattern(id).unwrap().name.clone())
        .collect()
}

fn chain_rows(app: &App) -> Vec<(String, String)> {
    app.control_descriptors()
        .into_iter()
        .filter(|c| matches!(c.target, ControlTarget::Chain { .. }))
        .map(|c| (c.label, c.display))
        .collect()
}

#[test]
fn wrap_adds_a_named_transform_and_rebinds_the_part_in_one_undo_step() {
    let (mut app, part, motif) = pad_app();
    let revision = app.revision();

    app.execute_command("wrap Pad swing 30%").unwrap();
    assert_eq!(app.revision(), revision + 1);
    assert_eq!(chain_names(&app, part), ["Pad motif", "Pad motif swing"]);
    let swing = app.project().parts[0].pattern;
    assert_eq!(
        app.project().pattern(swing).unwrap().kind,
        PatternKind::Swing {
            source: motif,
            amount: 0.3
        }
    );

    app.execute_command("wrap Pad chance 50%").unwrap();
    assert_eq!(
        chain_names(&app, part),
        ["Pad motif", "Pad motif swing", "Pad motif chance"]
    );

    app.press_keys(["u"]).unwrap();
    assert_eq!(chain_names(&app, part), ["Pad motif", "Pad motif swing"]);
    assert_eq!(
        app.project().patterns.len(),
        2,
        "the transform went with the undo"
    );
    app.press_keys(["u"]).unwrap();
    assert_eq!(chain_names(&app, part), ["Pad motif"]);
    assert_eq!(app.project().patterns.len(), 1);
}

#[test]
fn wrap_writes_each_operation_without_its_main_input() {
    let (mut app, part, motif) = pad_app();
    app.execute_command("pattern rhythm Gate x . x .").unwrap();
    app.execute_command("pattern notes Answer 4 . . .").unwrap();
    let id = |app: &App, name: &str| {
        app.project()
            .patterns
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .id
    };
    let (gate, answer) = (id(&app, "Gate"), id(&app, "Answer"));

    app.execute_command("wrap Pad mask Gate").unwrap();
    let mask = app.project().parts[0].pattern;
    assert_eq!(
        app.project().pattern(mask).unwrap().kind,
        PatternKind::Mask {
            notes: motif,
            rhythm: gate
        }
    );

    // `every` writes its interval before the main input, so the input goes after it.
    app.execute_command("wrap Pad every 4 Answer").unwrap();
    let every = app.project().parts[0].pattern;
    assert_eq!(
        app.project().pattern(every).unwrap().kind,
        PatternKind::Every {
            interval: 4,
            base: mask,
            alt: answer
        }
    );
    assert_eq!(chain_names(&app, part).len(), 3);

    let usage = app.execute_command("wrap Pad swing").unwrap_err();
    assert_eq!(usage.to_string(), "Usage: :wrap PART swing AMOUNT");
    let usage = app.execute_command("wrap Pad every").unwrap_err();
    assert_eq!(usage.to_string(), "Usage: :wrap PART every INTERVAL ALT");
    let unknown = app.execute_command("wrap Pad wobble 3").unwrap_err();
    assert!(unknown.to_string().starts_with("Operations: add, mask,"));
    let derive = app.execute_command("derive X swing Pad").unwrap_err();
    assert_eq!(
        derive.to_string(),
        "Usage: :derive NAME swing SOURCE AMOUNT"
    );
}

#[test]
fn unwrap_removes_the_transform_and_deletes_it_only_when_nothing_else_reads_it() {
    let (mut app, part, motif) = pad_app();
    app.execute_command("wrap Pad swing 30%").unwrap();
    let swing = app.project().parts[0].pattern;

    // A second part plays the same transform.
    app.execute_command("part new Echo synth 0 . . .").unwrap();
    app.execute_command("part Echo pattern \"Pad motif swing\"")
        .unwrap();
    let echo = app.project().parts[1].id;

    app.execute_command("unwrap Pad").unwrap();
    assert_eq!(chain_names(&app, part), ["Pad motif"]);
    assert!(
        app.project().pattern(swing).is_some(),
        "Echo still plays the transform"
    );
    assert!(app.status.contains("still used elsewhere"));

    app.execute_command("unwrap Echo").unwrap();
    assert_eq!(chain_names(&app, echo), ["Pad motif"]);
    assert!(
        app.project().pattern(swing).is_none(),
        "nothing reads it any more"
    );

    let source = app.execute_command("unwrap Pad").unwrap_err();
    assert!(
        source
            .to_string()
            .contains("is the source, not a transform"),
        "{source}"
    );
    assert_eq!(app.project().parts[0].pattern, motif);
}

#[test]
fn unwrap_refuses_a_transform_that_changes_the_type_of_its_input() {
    let (mut app, _, _) = pad_app();
    app.execute_command("pattern degrees Line 16 hold 0:0 8:2")
        .unwrap();
    app.execute_command("pattern rhythm Gate x . x .").unwrap();
    app.execute_command("derive Played from Line Gate").unwrap();
    app.execute_command("part Pad pattern Played").unwrap();
    let before = app.project().clone();

    let refused = app.execute_command("unwrap Pad").unwrap_err();
    assert_eq!(
        refused.to_string(),
        "'Played' turns degree values into notes, so Pad cannot read its input directly"
    );
    assert_eq!(app.project(), &before);
}

#[test]
fn the_part_deck_lists_the_chain_and_edits_it_in_place() {
    let (mut app, part, _) = pad_app();
    app.execute_command("wrap Pad swing 30%").unwrap();
    app.press_keys(["g", "a", "Enter", "Enter"]).unwrap();
    assert_eq!(app.detail, Detail::Part(part));
    assert_eq!(
        chain_rows(&app),
        [
            ("Pad motif".to_string(), "Notes".to_string()),
            ("Pad motif swing".to_string(), "Swing 30%".to_string()),
        ]
    );

    // `d` asks only for the transform: its input and its name are given.
    app.press_keys(["d"]).unwrap();
    let form = app.authoring_view().unwrap();
    assert_eq!(form.title, "ADD TRANSFORM · Pad ← Pad motif swing");
    assert_eq!(form.field, DraftField::Operation);
    assert!(
        form.fields
            .iter()
            .all(|f| f.label != DraftField::Name.label() && f.label != DraftField::Notes.label()),
        "no name and no main input to fill in"
    );
    // `c` picks Chance and moves on to its probability; the seed keeps its default.
    app.press_keys([
        cadence_app::KeyStep::text("c25%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.authoring_view().is_none(), "{:?}", app.status);
    assert_eq!(
        chain_names(&app, part),
        ["Pad motif", "Pad motif swing", "Pad motif chance"]
    );
    assert_eq!(app.detail, Detail::Part(part), "still on the Part deck");

    // The cursor is on the new row: nudge it, then remove it.
    let focused = app.control_descriptors()[app.control_cursor].clone();
    assert_eq!(focused.label, "Pad motif chance");
    assert_eq!(focused.display, "Chance 25%");
    app.press_keys(["."]).unwrap();
    assert_eq!(chain_rows(&app)[2].1, "Chance 30%");
    assert!(app
        .hints()
        .iter()
        .any(|(keys, label)| keys == "d/x" && label == "add/remove transform"));
    app.press_keys(["x"]).unwrap();
    assert_eq!(chain_names(&app, part), ["Pad motif", "Pad motif swing"]);
    assert_eq!(
        app.control_descriptors()[app.control_cursor].label,
        "Pad motif swing"
    );

    // On a lower row `d` adds between that row and the one above it.
    app.press_keys(["k"]).unwrap();
    assert_eq!(
        app.control_descriptors()[app.control_cursor].label,
        "Pad motif"
    );
    app.press_keys(["d", "r", "3", "Enter"]).unwrap();
    assert_eq!(
        chain_names(&app, part),
        ["Pad motif", "Pad motif ratchet", "Pad motif swing"]
    );
    assert_eq!(chain_rows(&app)[1].1, "Ratchet ×3");
}

#[test]
fn a_shared_chain_row_says_how_many_things_read_it() {
    let (mut app, _, _) = pad_app();
    app.execute_command("wrap Pad swing 30%").unwrap();
    app.execute_command("part new Echo synth 0 . . .").unwrap();
    app.execute_command("part Echo pattern \"Pad motif swing\"")
        .unwrap();
    app.press_keys(["g", "a", "Enter", "Enter"]).unwrap();
    let rows = chain_rows(&app);
    assert_eq!(rows[1].1, "Swing 30% · 2 readers");
    assert_eq!(rows[0].1, "Notes");
}

#[test]
fn the_typed_wrap_action_takes_a_site_and_replaces_the_main_input() {
    let (mut app, part, motif) = pad_app();
    app.execute_command("wrap Pad swing 30%").unwrap();
    let swing = app.project().parts[0].pattern;

    // Between the swing and the motif, written the way the control socket sends it. The
    // `source` in the kind is replaced by what the site reads.
    let request: Request = serde_json::from_str(&format!(
        r#"{{"id":"w","action":{{"op":"wrap","site":{{"pattern":{swing}}},
            "kind":{{"type":"chance","source":0,"probability":0.5,"seed":7}}}}}}"#
    ))
    .unwrap();
    app.apply(request.action).unwrap();
    assert_eq!(
        chain_names(&app, part),
        ["Pad motif", "Pad motif chance", "Pad motif swing"]
    );
    let chance = app
        .project()
        .pattern(swing)
        .unwrap()
        .kind
        .main_source()
        .unwrap();
    assert_eq!(
        app.project().pattern(chance).unwrap().kind,
        PatternKind::Chance {
            source: motif,
            probability: 0.5,
            seed: 7
        }
    );

    app.apply(Action::Unwrap {
        site: ChainSite::Pattern(swing),
    })
    .unwrap();
    assert_eq!(chain_names(&app, part), ["Pad motif", "Pad motif swing"]);
    assert!(app.project().pattern(chance).is_none());

    let named = Action::Wrap {
        site: ChainSite::Part(part),
        kind: PatternKind::Reverse { source: 0 },
        name: Some("Backwards".into()),
    };
    app.apply(named).unwrap();
    assert_eq!(chain_names(&app, part).last().unwrap(), "Backwards");
}

#[test]
fn a_new_derivation_left_without_a_name_is_named_after_its_input() {
    let (mut app, _, motif) = pad_app();
    app.execute_command("open \"Pad motif\"").unwrap();
    app.press_keys(["d"]).unwrap();
    let form = app.authoring_view().unwrap();
    assert_eq!(form.field, DraftField::Name);
    assert_eq!(form.fields[0].value, "automatic");
    assert!(form
        .hints
        .iter()
        .any(|(_, label)| *label == "name it automatically"));
    // Empty name, Transpose, the selected pattern as its notes, +12.
    app.press_keys(["Enter", "t", "Enter", "1", "2", "Enter"])
        .unwrap();
    assert!(app.authoring_view().is_none(), "{:?}", app.status);
    let created = app.selected_pattern.unwrap();
    let pattern = app.project().pattern(created).unwrap();
    assert_eq!(pattern.name, "Pad motif transpose");
    assert_eq!(
        pattern.kind,
        PatternKind::Transpose {
            source: motif,
            semitones: 12
        }
    );

    // A second one takes the next free name.
    app.execute_command("open \"Pad motif\"").unwrap();
    app.press_keys(["d", "Enter", "t", "Enter", "7", "Enter"])
        .unwrap();
    let second = app.selected_pattern.unwrap();
    assert_eq!(
        app.project().pattern(second).unwrap().name,
        "Pad motif transpose 2"
    );
}
