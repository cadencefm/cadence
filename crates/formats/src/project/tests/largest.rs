//! The largest files of each shape, as large as the cap allows or holding as much of
//! something as a project may, are read whole and accepted or refused as what they hold
//! says. How the time a file takes to open grows with the file is held where files are
//! opened, in `cadence-store`'s tests.

use super::*;
use crate::params;
use cadence_sound::instrument::{ModuleKindTag, MAX_MODULES_PER_ZONE, MAX_ZONES};
use cadence_sound::mixer::MAX_INSTRUMENTS;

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

/// The identity of the first node, item, section and instance a shape adds.
const ADDED: u64 = 1_000;

/// The sketch's file with as many more nodes as a song holds, each `node` of its place
/// among those added and its identity.
fn every_node(file: &mut Value, node: impl Fn(u64, u64) -> Value) {
    let held = file["nodes"].as_array_mut().unwrap();
    let room = (nodes::MAX_NODES - held.len()) as u64;
    held.extend((0..room).map(|index| node(index, ADDED + index)));
}

/// The sketch's file with as many sections and instances as an arrangement holds, one
/// instance after another a bar each, each setting `settings` of its place among them:
/// every section, then every instance. The song is as long as they are.
fn every_part(file: &mut Value, settings: impl Fn(u64) -> Value) {
    let (sections, instances) = (
        arrangement::Limit::Sections.most() as u64,
        arrangement::Limit::Instances.most() as u64,
    );
    let section = |index: u64| {
        json!({
            "id": 1 + index, "name": format!("S{index}"), "length": 16,
            "settings": settings(index),
        })
    };
    let instance = |index: u64| {
        json!({
            "id": 1 + index, "section": 1 + index % sections, "start": 16 * index,
            "settings": settings(sections + index),
        })
    };
    file["arrangement"]["sections"] = (0..sections).map(section).collect();
    file["arrangement"]["instances"] = (0..instances).map(instance).collect();
    file["song"]["bars"] = json!(instances);
}

/// The sketch's file with the song's own sheet holding as many items as an arrangement
/// holds, each a step long, each playing `node` of its place among them.
fn every_item(file: &mut Value, node: impl Fn(u64) -> u64) {
    let lanes = file["arrangement"]["lanes"].as_array().unwrap().len() as u64;
    let items = arrangement::Limit::Items.most() as u64;
    let item = |index: u64| {
        json!({
            "id": ADDED + index, "lane": 1 + index % lanes, "start": index / lanes, "length": 1,
            "what": {"play": {"context": "follow", "node": node(index), "phase": "song"}},
        })
    };
    file["arrangement"]["sheet"] = (0..items).map(item).collect();
    let steps = items.div_ceil(lanes);
    let bars = file["song"]["bars"]
        .as_u64()
        .unwrap()
        .max(steps.div_ceil(16));
    file["song"]["bars"] = json!(bars);
}

#[test]
fn stand_ins_by_the_hundred_thousand_are_read() {
    // Every section and instance stands half the nodes in for the other half, each
    // paired otherwise than in any other, so that no two read alike.
    const HELD: u64 = 256;
    let bytes = sketch_with(|file| {
        every_node(
            file,
            |index, id| json!({"id": id, "name": format!("R{index}"), "body": {"rhythm": {"steps": [true]}}}),
        );
        let half = (nodes::MAX_NODES as u64 - 32) / 2;
        every_part(file, |index| {
            let pair = |held: u64| {
                let stand_in = ADDED + half + (held + index) % half;
                json!({"node": ADDED + held, "stand_in": stand_in})
            };
            json!({"stand_ins": (0..HELD).map(pair).collect::<Vec<_>>()})
        });
    });
    assert!(bytes.len() as u64 <= MAX_BYTES);
    let read = decoded(&bytes).unwrap();
    let held = read
        .arrangement()
        .settings()
        .map(|(_, set)| set.stand_ins.len());
    assert_eq!(held.sum::<usize>(), 1280 * HELD as usize);
}

#[test]
fn a_stand_in_in_every_section_and_instance_is_read() {
    let bytes = sketch_with(|file| {
        every_node(
            file,
            |index, id| json!({"id": id, "name": format!("R{index}"), "body": {"rhythm": {"steps": [true]}}}),
        );
        every_part(file, |index| {
            let node = ADDED + 2 * index;
            json!({"stand_ins": [{"node": node, "stand_in": node + 1}]})
        });
    });
    let read = decoded(&bytes).unwrap();
    assert_eq!(read.arrangement().instances().len(), 1024);
}

#[test]
fn a_stand_in_for_what_every_node_reads_is_read_in_every_section_and_instance() {
    // One rhythm every other node reverses, and sixteen of other lengths to stand in for
    // it, a different one in turn in each section and instance.
    const OTHERS: u64 = 16;
    let bytes = sketch_with(|file| {
        every_node(file, |index, id| {
            let body = match index {
                0..=OTHERS => json!({"rhythm": {"steps": vec![true; 1 + index as usize]}}),
                _ => json!({"apply": {"main": ADDED, "sides": [], "transform": "reverse"}}),
            };
            json!({"id": id, "name": format!("N{index}"), "body": body})
        });
        every_part(file, |index| {
            let stand_in = ADDED + 1 + index % OTHERS;
            json!({"stand_ins": [{"node": ADDED, "stand_in": stand_in}]})
        });
    });
    let read = decoded(&bytes).unwrap();
    assert_eq!(read.arrangement().instances().len(), 1024);
}

#[test]
fn items_each_playing_a_node_layers_deep_are_read() {
    // Layers of notes, each node stacking eight of the layer below, as deep as a chain may
    // be, and every item playing one of the top layer.
    const WIDE: u64 = 128;
    const SIDES: u64 = 8;
    let deep = (nodes::MAX_DEPTH as u64 - 1).min(4_000 / WIDE);
    let top = ADDED + (deep - 1) * WIDE;
    let bytes = sketch_with(|file| {
        every_node(file, |index, id| {
            let (layer, place) = (index / WIDE, index % WIDE);
            let body = match layer {
                0 => json!({"notes": {"length": 16, "steps": []}}),
                layer if layer < deep => {
                    let below = |offset: u64| ADDED + (layer - 1) * WIDE + (place + offset) % WIDE;
                    let sides: Vec<_> = (1..=SIDES).map(below).collect();
                    json!({"apply": {"main": below(0), "sides": sides, "transform": "stack"}})
                }
                _ => json!({"rhythm": {"steps": [true]}}),
            };
            json!({"id": id, "name": format!("N{index}"), "body": body})
        });
        every_item(file, |index| top + index % WIDE);
    });
    let read = decoded(&bytes).unwrap();
    assert_eq!(
        read.arrangement().song().len(),
        arrangement::Limit::Items.most()
    );
}

#[test]
fn pins_on_items_in_every_section_and_instance_are_read() {
    // Every section and instance holds as many items' transpositions as it may.
    const HELD: u64 = 64;
    let items = arrangement::Limit::Items.most() as u64;
    let bytes = sketch_with(|file| {
        every_part(file, |index| {
            let pin = |held: u64| {
                let item = ADDED + (index * HELD + held) % items;
                json!({"address": {"item": {"item": item, "param": "transpose"}}, "value": 0})
            };
            json!({"pins": (0..HELD).map(pin).collect::<Vec<_>>()})
        });
        // Written on the last sheet there is, so no item is found before all the rest.
        every_item(file, |_| 1);
        let items = std::mem::replace(&mut file["arrangement"]["sheet"], json!([]));
        file["arrangement"]["instances"][1023]["sheet"] = items;
    });
    let read = decoded(&bytes).unwrap();
    let held = read.arrangement().settings().map(|(_, set)| set.pins.len());
    assert_eq!(held.sum::<usize>(), 1280 * HELD as usize);
}

#[test]
fn deep_chains_stood_in_at_their_roots_everywhere_are_read() {
    // Chains of a phrase transposed again and again, as deep as a chain may be below
    // what reads it. Every section and instance stands in for the roots of as many
    // chains as it may, each of the first half of the chains with one of the second.
    const DEEP: u64 = nodes::MAX_DEPTH as u64 - 1;
    const HELD: u64 = 64;
    const CHAINS: u64 = 2 * HELD;
    let bytes = sketch_with(|file| {
        every_node(file, |index, id| {
            let (chain, link) = (index / DEEP, index % DEEP);
            let transposed = json!({"transpose": {"semitones": 1}});
            let body = match link {
                _ if chain >= CHAINS => json!({"rhythm": {"steps": [true]}}),
                0 => json!({"notes": {"length": 16 + chain, "steps": []}}),
                _ => json!({"apply": {"main": id - 1, "sides": [], "transform": transposed}}),
            };
            json!({"id": id, "name": format!("N{index}"), "body": body})
        });
        every_part(file, |index| {
            let root = |chain: u64| ADDED + DEEP * chain;
            let pair = |held: u64| {
                let chain = (index + held) % HELD;
                json!({"node": root(chain), "stand_in": root(HELD + chain)})
            };
            json!({"stand_ins": (0..HELD).map(pair).collect::<Vec<_>>()})
        });
    });
    let read = decoded(&bytes).unwrap();
    let held = read
        .arrangement()
        .settings()
        .map(|(_, set)| set.stand_ins.len());
    assert_eq!(held.sum::<usize>(), 1280 * HELD as usize);
}

#[test]
fn pins_by_the_thousand_on_nodes_by_the_thousand_are_read() {
    // As many nodes as a graph holds, nearly all transposing one phrase, and every
    // section and instance holding as many of their transpositions as it may.
    const HELD: u64 = 64;
    let transposed = nodes::MAX_NODES as u64 - 32;
    let bytes = sketch_with(|file| {
        every_node(file, |index, id| {
            let by = json!({"transpose": {"semitones": 0}});
            let body = match index {
                0 => json!({"notes": {"length": 16, "steps": []}}),
                _ if index < transposed => {
                    json!({"apply": {"main": ADDED, "sides": [], "transform": by}})
                }
                _ => json!({"rhythm": {"steps": [true]}}),
            };
            json!({"id": id, "name": format!("N{index}"), "body": body})
        });
        every_part(file, |index| {
            let pin = |held: u64| {
                let node = ADDED + 1 + (index * HELD + held) % (transposed - 1);
                json!({"address": {"node": {"node": node, "param": "transpose"}}, "value": 0})
            };
            json!({"pins": (0..HELD).map(pin).collect::<Vec<_>>()})
        });
    });
    let read = decoded(&bytes).unwrap();
    let held = read.arrangement().settings().map(|(_, set)| set.pins.len());
    assert_eq!(held.sum::<usize>(), 1280 * HELD as usize);
}
