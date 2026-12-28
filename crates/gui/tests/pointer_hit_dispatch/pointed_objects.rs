//! A direct key acts on the object under the pointer, or on the selection when the pointer
//! is over a place that is not an object.
use super::*;
use cadence_app::pointer::ScoreOp;
use cadence_core::mixer::{RackModKindTag, RackModTarget};

fn point(app: &mut App, pointer: &mut PointerController, target: HitTarget) {
    app.clear_hover_suppression();
    let (frame, dl) = render_frame(app);
    let [x, y] = visible_hit_point(&dl, target);
    pointer.handle_event_at(
        Instant::now(),
        PointerEvent::Move {
            x,
            y,
            mods: PointerMods::default(),
        },
        app,
        &frame,
        dl.hits(),
    );
}

fn click(app: &mut App, pointer: &mut PointerController, target: HitTarget) {
    let (frame, dl) = render_frame(app);
    let [x, y] = visible_hit_point(&dl, target);
    pointer.apply_synthetic_gesture(
        SyntheticPointerGesture::Click {
            x,
            y,
            button: PointerButtonKind::Left,
            mods: PointerMods::default(),
        },
        app,
        &frame,
        dl.hits(),
    );
}

const DRIVE: u64 = 9_001;
const DELAY: u64 = 9_002;

/// The demo with one insert on the Music bus and one on the Echo return.
fn two_buses() -> (App, RackRef, RackRef) {
    let mut project = Project::demo();
    let mut give = |name: &str, id, kind| {
        let rack = project.racks.iter_mut().find(|r| r.name == name).unwrap();
        rack.chain = vec![EffectDevice::from_kind_name(id, kind).unwrap()];
        RackRef::Rack(rack.id)
    };
    let (music, echo) = (give("Music", DRIVE, "drive"), give("Echo", DELAY, "delay"));
    let app = App::new_in_memory(project, "buses.json".into()).unwrap();
    (app, music, echo)
}

fn has_insert(app: &App, id: u64) -> bool {
    let mut inserts = app.project().racks.iter().flat_map(|rack| &rack.chain);
    inserts.any(|insert| insert.id == id)
}

#[test]
fn a_bar_on_the_ruler_leaves_the_chosen_section_to_the_keys() {
    let mut app = demo_app("ruler");
    app.press_keys(["1"]).unwrap();
    let visit = app.project().instances[0].clone();
    let section = app.project().section(visit.section).unwrap().name.clone();
    app.apply_pointer_op(ScoreOp::SelectArrangeSection {
        instance_id: visit.id,
    })
    .unwrap();
    let mut pointer = PointerController::new();
    let revision = app.revision();
    point(
        &mut app,
        &mut pointer,
        HitTarget::Arrange(ArrangeHit::Ruler),
    );
    app.press_keys(["x"]).unwrap();
    assert_eq!(app.revision(), revision, "{}", app.status());
    app.press_keys(["X"]).unwrap();
    let (_, asked) = app.confirm_prompt().unwrap();
    assert!(asked.contains(&section), "{asked}");
    app.press_keys(["Esc"]).unwrap();
    point(
        &mut app,
        &mut pointer,
        HitTarget::Arrange(ArrangeHit::Ruler),
    );
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.value_input_view().unwrap().title, "RENAME · Section");
}

#[test]
fn r_renames_the_section_under_the_pointer() {
    let mut app = demo_app("section_name");
    app.press_keys(["1"]).unwrap();
    let visit = app.project().instances[1].clone();
    let band = HitTarget::Arrange(ArrangeHit::SectionBand {
        instance_id: visit.id,
    });
    point(&mut app, &mut PointerController::new(), band);
    app.press_keys(["r"]).unwrap();
    app.press_keys(["Z", "e", "d", "Enter"]).unwrap();
    assert_eq!(app.project().section(visit.section).unwrap().name, "Zed");
}

#[test]
fn a_strip_name_answers_for_the_strip_and_not_for_a_row_chosen_elsewhere() {
    let (mut app, music, echo) = two_buses();
    let mut pointer = PointerController::new();
    app.press_keys(["4"]).unwrap();
    let row = HitTarget::Mixer(MixerHit::DetailRow {
        rack: music,
        slot: MixerSlot::Insert(0),
    });
    click(&mut app, &mut pointer, row);
    let name = HitTarget::Mixer(MixerHit::Strip(echo));
    point(&mut app, &mut pointer, name);
    app.press_keys(["x"]).unwrap();
    assert!(has_insert(&app, DRIVE) && has_insert(&app, DELAY));
    point(&mut app, &mut pointer, name);
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.value_input_view().unwrap().title, "RENAME · Rack");
    app.press_keys(["Esc"]).unwrap();
    point(&mut app, &mut pointer, row);
    app.press_keys(["x"]).unwrap();
    assert!(!has_insert(&app, DRIVE) && has_insert(&app, DELAY));
}

#[test]
fn a_modulator_answers_for_itself_and_not_the_module_behind_it() {
    let mut app = demo_app("modulator");
    let id = app.project().voice_racks().next().unwrap().id;
    let rack = RackRef::Rack(id);
    app.apply(Action::RackAddModulator {
        rack,
        kind: RackModKindTag::Lfo,
        name: None,
    })
    .unwrap();
    let lfo = app.project().rack(id).unwrap().modulators[0].id;
    app.open_rack(rack).unwrap();
    let mut pointer = PointerController::new();
    click(
        &mut app,
        &mut pointer,
        HitTarget::Rack(RackHit::ModulePill(1)),
    );
    let modules = |app: &App| {
        let rack = app.project().rack(id).unwrap();
        rack.voice_patch().unwrap().zones[0].modules.clone()
    };
    let before = modules(&app);
    let pill = HitTarget::Rack(RackHit::ModulatorPill(lfo));
    point(&mut app, &mut pointer, pill);
    app.press_keys(["w"]).unwrap();
    assert!(app.project().rack(id).unwrap().modulators[0].bypassed);
    point(&mut app, &mut pointer, pill);
    app.press_keys(["x"]).unwrap();
    assert!(app.project().rack(id).unwrap().modulators.is_empty());
    assert_eq!(modules(&app), before);
}

#[test]
fn a_routing_row_beside_the_zones_never_removes_a_zone() {
    let mut app = demo_app("zones");
    let rack = app.project().voice_racks().next().unwrap().id;
    app.apply(Action::SetRackPatch {
        rack,
        patch: RackPatch::from_template(cadence_core::rack::RackTemplate::SynthKit),
    })
    .unwrap();
    app.open_rack(RackRef::Rack(rack)).unwrap();
    app.set_rack_tab(RackTab::Zones);
    let rows = app.control_descriptors();
    let output = rows.iter().position(|row| row.group == "ROUTING").unwrap();
    let revision = app.revision();
    point(
        &mut app,
        &mut PointerController::new(),
        HitTarget::Rack(RackHit::ControlRow(output)),
    );
    app.press_keys(["x"]).unwrap();
    assert_eq!(app.revision(), revision, "{}", app.status());
}

#[test]
fn removing_an_insert_asks_when_a_modulator_link_would_go_too() {
    for keys in [&["x"][..], &["q", "x"]] {
        let (mut app, music, _) = two_buses();
        app.apply(Action::RackAddModulator {
            rack: music,
            kind: RackModKindTag::Lfo,
            name: None,
        })
        .unwrap();
        app.apply(Action::RackAddModLink {
            rack: music,
            from_mod: 1,
            target: RackModTarget::Effect {
                device: DRIVE,
                param: EffectParam::Mix,
            },
            amount: 0.5,
        })
        .unwrap();
        app.open_rack(music).unwrap();
        let insert = HitTarget::Rack(RackHit::ChainEffect(DRIVE));
        point(&mut app, &mut PointerController::new(), insert);
        app.press_keys(keys.iter().copied()).unwrap();
        let (_, asked) = app.confirm_prompt().expect("a prompt");
        assert!(asked.contains("1 modulator link"), "{asked}");
        assert!(has_insert(&app, DRIVE));
    }
}

#[test]
fn an_orbit_mutes_and_auditions_its_lane_where_the_lane_has_nothing_to_play() {
    let mut app = demo_app("orbit");
    let lanes: Vec<_> = app.project().lanes.iter().map(|lane| lane.id).collect();
    let end = app.project().arrangement_steps() as u32;
    app.open_deck(DeckKind::Orbit).unwrap();
    let lane = lanes
        .into_iter()
        .find(|&lane| {
            (0..end).step_by(16).any(|step| {
                app.set_arrange_cursor(Some(lane), step);
                app.selected_placement().is_none()
            })
        })
        .expect("a lane that rests somewhere");
    app.set_hovered_context(None);
    app.press_keys(["w"]).unwrap();
    assert!(app.flags().lane_muted(lane), "{}", app.status());
    app.press_keys(["w", "a"]).unwrap();
    assert!(app.is_any_auditioning(), "{}", app.status());
}

#[test]
fn only_mute_and_solo_leave_you_in_the_score_when_you_point_at_a_strip() {
    for (key, goes) in [
        ("w", false),
        ("s", false),
        ("r", true),
        ("x", true),
        ("X", true),
    ] {
        let mut app = demo_app("strip_keys");
        app.press_keys(["z", "d", "3", "1"]).unwrap();
        let start = app.selected_rack();
        let (_, dl) = render_frame(&app);
        let mut strips = dl.hits().entries().iter().filter_map(|e| match e.target {
            HitTarget::Mixer(MixerHit::Strip(rack @ RackRef::Rack(_))) => Some(rack),
            _ => None,
        });
        let other = strips.find(|rack| *rack != start).expect("another strip");
        let strip = HitTarget::Mixer(MixerHit::Strip(other));
        point(&mut app, &mut PointerController::new(), strip);
        app.press_keys([key]).unwrap();
        let (deck, rack) = if goes {
            (DeckKind::Mixer, other)
        } else {
            (DeckKind::Arrange, start)
        };
        assert_eq!(app.focused_deck_kind(), Some(deck), "{key}");
        assert_eq!(app.selected_rack(), rack, "{key}");
    }
}

#[test]
fn over_empty_mixer_space_a_key_acts_on_the_selected_row() {
    let (mut app, music, _) = two_buses();
    let mut pointer = PointerController::new();
    app.press_keys(["4"]).unwrap();
    let row = HitTarget::Mixer(MixerHit::DetailRow {
        rack: music,
        slot: MixerSlot::Insert(0),
    });
    click(&mut app, &mut pointer, row);
    let tile = app.layout().focus();
    let header = HitTarget::Chrome(ChromeHit::TileHeader(tile));
    point(&mut app, &mut pointer, header);
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.value_input_view().unwrap().title, "RENAME · Effect");
    app.press_keys(["Esc"]).unwrap();
    point(&mut app, &mut pointer, header);
    app.press_keys(["x"]).unwrap();
    assert!(!has_insert(&app, DRIVE) || !has_insert(&app, DELAY));
}
