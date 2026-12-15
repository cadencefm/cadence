//! The largest files of each shape, as large as the cap allows or holding as much of
//! something as a project may, are read whole and accepted or refused as what they hold
//! says. A shape a song may hold is made by `cadence-testkit`, as large as a project
//! holds, written and read again; how the time a file takes to open grows with the file
//! is held where files are opened, in `cadence-store`'s tests, of the same shapes.

use super::*;
use crate::params;
use cadence_sound::instrument::{ModuleKindTag, MAX_MODULES_PER_ZONE, MAX_ZONES};
use cadence_sound::mixer::MAX_INSTRUMENTS;
use cadence_testkit::shapes::{self, Moved, Places, StoodIn};

/// What a change to the built-in sketch's file writes where the entries go.
const FILLED: &str = "filled";

/// The built-in sketch's file with `change` made to it, and entries in place of the
/// value it writes as [`FILLED`], as many as fit before the file is as large as a
/// project's file may be.
fn largest(
    change: impl FnOnce(&mut Value),
    (open, close): (&str, &str),
    entry: impl Fn(usize) -> String,
) -> Vec<u8> {
    let file = sketch_with(change);
    let text = String::from_utf8(file).unwrap();
    let (before, after) = text.split_once(&format!("\"{FILLED}\"")).unwrap();
    let cap = usize::try_from(MAX_BYTES).unwrap();
    let room = cap - before.len() - after.len() - open.len() - close.len();
    let mut entries = String::with_capacity(room);
    for index in 0.. {
        let next = entry(index);
        if entries.len() + next.len() + 1 > room {
            break;
        }
        if index > 0 {
            entries.push(',');
        }
        entries.push_str(&next);
    }
    let file = [before, open, &entries, close, after].concat();
    assert!(file.len() <= cap && file.len() > cap - 1024);
    file.into_bytes()
}

/// What the bytes hold, or where they are at fault and why.
fn decoded(bytes: &[u8]) -> Result<Project, (String, Why)> {
    decode(bytes).map_err(|Fault { at, why }| (crate::place::dotted(&at), why))
}

#[test]
fn a_million_parameters_are_refused_at_the_first() {
    let bytes = largest(
        |file| file["mixer"]["racks"][0]["strip"]["params"] = json!(FILLED),
        ("{", "}"),
        |index| format!("\"p{index}\":0"),
    );
    let absent = Why::Param(ParamError::Absent);
    let at = "mixer.racks[0].strip.params.p0";
    assert_eq!(decoded(&bytes).unwrap_err(), (at.into(), absent));
}

#[test]
fn steps_by_the_hundred_thousand_are_refused_in_their_node() {
    // Last to first, so that each is written before all that were read before it.
    let bytes = largest(
        |file| file["nodes"][0]["body"]["notes"]["steps"] = json!(FILLED),
        ("[", "]"),
        |index| {
            let step = 4_000_000 - index;
            let note = r#"{"tones":[{"key":60,"velocity":1,"gate":1}]}"#;
            format!("{{\"step\":{step},\"notes\":[{note}]}}")
        },
    );
    let (at, why) = decoded(&bytes).unwrap_err();
    assert_eq!(at, "nodes[0].body");
    assert!(matches!(why, Why::Node(_)), "{why:?}");
}

#[test]
fn items_by_the_hundred_thousand_are_more_than_an_arrangement_holds() {
    let bytes = largest(
        |file| file["arrangement"]["sections"][0]["sheet"] = json!(FILLED),
        ("[", "]"),
        |index| {
            let (id, lane, start) = (1_000 + index, 1 + index / 100_000, index % 100_000);
            format!(
                "{{\"id\":{id},\"lane\":{lane},\"start\":{start},\"length\":1,\
                 \"what\":\"silence\"}}"
            )
        },
    );
    let full = Refused::Arrangement(arrangement::Refused::Full(arrangement::Limit::Items));
    let fault = decoded(&bytes).unwrap_err();
    assert_eq!(fault, ("arrangement".into(), Why::Project(full)));
}

#[test]
fn pins_by_the_hundred_thousand_in_one_section_are_read() {
    // Racks whose instruments have as many zones and modules as an instrument may, each
    // module of the kind with the most parameters, so that one section can hold a
    // parameter of every one.
    let sketch = Project::sketch();
    let played = sketch.mixer().racks().iter();
    let racks = MAX_INSTRUMENTS - played.filter(|rack| rack.instrument().is_some()).count();
    let addable = ModuleKindTag::ADDABLE.iter().copied();
    let addable = addable.filter(|kind| *kind != ModuleKindTag::Resonator);
    let widest = addable.max_by_key(|kind| kind.params().len()).unwrap();
    let held = widest.default_kind();
    let values: Vec<(&str, String)> = (held.params().iter())
        .map(|&param| {
            let value = params::Value::keep(param.spec(), held.param(param).unwrap());
            (param.slug(), serde_json::to_string(&value).unwrap())
        })
        .collect();
    let module = |id: usize| match id {
        1 => json!({"id": 1, "name": "Out", "kind": "out", "params": {}}),
        id => json!({"id": id, "name": format!("M{id}"), "kind": widest.slug(), "params": {}}),
    };
    let zone = |id: usize| {
        json!({
            "id": id, "name": format!("Z{id}"),
            "keys": {"low": 0, "high": 127}, "velocities": {"low": 0.0, "high": 1.0},
            "params": {}, "modules": (1..=MAX_MODULES_PER_ZONE).map(module).collect::<Vec<_>>(),
        })
    };
    let rack = |id: usize| {
        json!({
            "id": 100 + id, "strip": {"name": format!("R{id}"), "params": {}},
            "instrument": {"params": {}, "zones": (1..=MAX_ZONES).map(zone).collect::<Vec<_>>()},
            "output": "master",
        })
    };
    let others = MAX_MODULES_PER_ZONE - 1;
    let pins = racks * MAX_ZONES * others * values.len();
    let bytes = largest(
        |file| {
            let held = file["mixer"]["racks"].as_array_mut().unwrap();
            held.extend((0..racks).map(rack));
            file["arrangement"]["sections"][0]["settings"]["pins"] = json!(FILLED);
        },
        ("[", "]"),
        |index| {
            assert!(
                index < pins,
                "a file this large holds more pins than there are"
            );
            let (param, index) = (index % values.len(), index / values.len());
            let (module, index) = (2 + index % others, index / others);
            let (zone, rack) = (1 + index % MAX_ZONES, 100 + index / MAX_ZONES);
            let (param, value) = &values[param];
            format!(
                "{{\"address\":{{\"instrument\":{{\"rack\":{rack},\"param\":{{\"module\":\
                 {{\"zone\":{zone},\"module\":{module},\"param\":\"{param}\"}}}}}}}},\
                 \"value\":{value}}}"
            )
        },
    );
    // Each is read against the project, which holds a parameter for every one.
    assert!(pins > 100_000);
    let read = decoded(&bytes).unwrap();
    let held = read.arrangement().sections()[0].settings.pins.len();
    assert!(held > 100_000 && held <= pins, "{held}");
}

/// That a song the model holds is written within the cap, and read back as it was.
fn read_again(project: &Project) {
    let bytes = encode(project);
    assert!(bytes.len() as u64 <= MAX_BYTES, "{} bytes", bytes.len());
    assert!(
        decoded(&bytes).unwrap() == *project,
        "read otherwise than written"
    );
}

/// The most nodes a song holds.
const MOST_NODES: u64 = nodes::MAX_NODES as u64;

#[test]
fn stand_ins_by_the_hundred_thousand_are_read() {
    // Every section and instance stands in for two hundred and fifty-six nodes, each
    // read by a stack of sixteen.
    let project = shapes::many_stood_in(Places::MOST, 256);
    let held = project.arrangement().settings();
    let held = held.map(|(_, set)| set.stand_ins.len()).sum::<usize>();
    assert_eq!(held, 1280 * 256);
    read_again(&project);
}

#[test]
fn a_stand_in_in_every_section_and_instance_is_read() {
    read_again(&shapes::stand_in_each(Places::MOST));
}

#[test]
fn a_stand_in_for_what_every_node_reads_is_read_in_every_section_and_instance() {
    read_again(&shapes::one_stood_in_everywhere(MOST_NODES, Places::MOST));
}

#[test]
fn items_each_playing_a_node_layers_deep_are_read() {
    let items = arrangement::Limit::Items.most() as u64;
    let project = shapes::layers_deep(MOST_NODES / 32, items, 1);
    assert_eq!(project.arrangement().song().len(), items as usize);
    read_again(&project);
}

#[test]
fn pins_on_items_in_every_section_and_instance_are_read() {
    let items = arrangement::Limit::Items.most() as u64;
    read_again(&shapes::pins_on_items(items, Places::MOST, 64));
}

#[test]
fn deep_chains_stood_in_at_their_roots_everywhere_are_read() {
    read_again(&shapes::deep_chains_stood_in(Places::MOST, 128, 64));
}

#[test]
fn pins_by_the_thousand_on_nodes_by_the_thousand_are_read() {
    read_again(&shapes::pins_on_nodes(MOST_NODES, Places::MOST, 64));
}

#[test]
fn a_chain_of_stand_ins_as_long_as_one_may_be_in_every_section_and_instance_is_read() {
    read_again(&StoodIn::chain(Moved::Nothing).project());
}

#[test]
fn a_chain_of_stand_ins_in_every_section_and_instance_of_a_modulated_song_is_read() {
    read_again(&StoodIn::chain(Moved::Apart).project());
}
