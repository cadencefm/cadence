use super::*;
use crate::controls::{Stage, Why};
use crate::material::transform::ControlName;
use cadence_id::ZoneId;
use cadence_sound::control::{Control, ControlResolveError, InstrumentParam, MAX_NOTE_CONTROLS};
use cadence_sound::instrument::ModuleParam;

const SHARE: NodeId = id!(NodeId(5));
const LOCKING: NodeId = id!(NodeId(6));
const INNER: NodeId = id!(NodeId(7));

/// The cutoff of the default synth's filter, which `cutoff` and `filter.cutoff` both
/// name.
const CUTOFF: Control = Control::Param(InstrumentParam::Module {
    zone: ZoneId::FIRST,
    module: id!(ModuleId(2)),
    param: ModuleParam::Cutoff,
});

/// A stage that locks the control a name stands for to the share curve.
fn locking(name: &str, main: NodeId) -> Body {
    Body::Apply {
        transform: Transform::Control {
            target: ControlName::new(name).unwrap(),
        },
        bypassed: false,
        main,
        sides: vec![SHARE],
    }
}

fn stage(node: NodeId) -> Stage {
    Stage {
        lane: BASS,
        rack: SYNTH,
        node,
    }
}

/// The song with a share curve for a stage to lock a control to.
fn curved() -> Project {
    let share = curve(ValueUnit::Normalized, ValueMode::Hold, 16, 0.5);
    song()
        .edited([add(named(SHARE, name!("Share"), share))])
        .unwrap()
}

#[test]
fn a_control_stage_locks_a_control_of_the_rack_its_lane_plays() {
    let named_stage = add(named(LOCKING, name!("Sweep"), locking("cutoff", NOTES)));
    let unplayed = curved().edited([named_stage]).unwrap();
    assert_eq!(unplayed.parts().note_controls().locks(), []);

    let locks = [(stage(LOCKING), CUTOFF)];
    let placed = unplayed.edited([write(SheetRef::Song, plays(2, 96, LOCKING))]);
    let controls = placed.unwrap().parts().note_controls();
    assert_eq!(controls.locks(), locks);
    assert_eq!(controls.faults(), []);
    assert!(controls.locked(SYNTH, CUTOFF));
    assert!(!controls.locked(BUS, CUTOFF));

    let launched = unplayed.edited([on_bass(lane::Edit::Launch(Launch::of(LOCKING)))]);
    let launched = launched.unwrap();
    assert_eq!(launched.parts().note_controls().locks(), locks);

    let off = nodes::Edit::Node {
        node: LOCKING,
        edit: node::Edit::Bypass(true),
    };
    let off = launched.edited([off.into()]).unwrap();
    assert_eq!(off.parts().note_controls().locks(), []);
}

#[test]
fn a_control_stage_is_at_fault_for_its_name_or_for_a_control_locked_twice() {
    let played = |edits: Vec<Edit>| {
        let play = on_bass(lane::Edit::Launch(Launch::of(LOCKING)));
        let song = curved().edited(edits.into_iter().chain([play])).unwrap();
        song.parts().note_controls()
    };

    let unknown = played(vec![add(unnamed(LOCKING, locking("nothing", NOTES)))]);
    let why = Why::Unresolved(ControlResolveError::NotFound);
    assert_eq!(unknown.faults(), [(stage(LOCKING), why)]);
    assert_eq!(unknown.locks(), []);

    // Two names for one control, one stage after the other: the one nearer the notes
    // is the one at fault.
    let twice = played(vec![
        add(unnamed(INNER, locking("filter.cutoff", NOTES))),
        add(unnamed(LOCKING, locking("cutoff", INNER))),
    ]);
    assert_eq!(twice.faults(), [(stage(INNER), Why::Twice(CUTOFF))]);
    assert_eq!(twice.locks(), [(stage(LOCKING), CUTOFF)]);

    // Side by side they are different notes, and each locks it.
    let other = id!(NodeId(8));
    let stack = Body::Apply {
        transform: Transform::Stack,
        bypassed: false,
        main: INNER,
        sides: vec![other],
    };
    let beside = played(vec![
        add(unnamed(INNER, locking("filter.cutoff", NOTES))),
        add(unnamed(other, locking("cutoff", OTHER_NOTES))),
        add(unnamed(LOCKING, stack)),
    ]);
    assert_eq!(beside.faults(), []);
    assert_eq!(
        beside.locks(),
        [(stage(INNER), CUTOFF), (stage(other), CUTOFF)]
    );
}

#[test]
fn a_note_carries_only_so_many_controls() {
    let names = [
        "cutoff",
        "pan",
        "gain",
        "resonance",
        "decay",
        "attack",
        "sustain",
        "release",
        "drive",
        "detune",
        "glide",
        "tune",
        "fine",
        "keytrack",
        "pw",
        "c1",
        "c2",
    ];
    assert_eq!(names.len(), MAX_NOTE_CONTROLS + 1);
    // Each stage reads the one before it; the last made is the one played.
    let ids: Vec<_> = (10..).map_while(NodeId::new).take(names.len()).collect();
    let mains = std::iter::once(NOTES).chain(ids.iter().copied());
    let stages = names.iter().zip(&ids).zip(mains);
    let stages = stages.map(|((name, &id), main)| add(unnamed(id, locking(name, main))));
    let (first, last) = (ids[0], ids[names.len() - 1]);
    let play = on_bass(lane::Edit::Launch(Launch::of(last)));
    let song = curved().edited(stages.chain([play])).unwrap();
    let controls = song.parts().note_controls();
    // The stage farthest from the lane is the one too many, and holds nothing.
    assert_eq!(controls.locks().len(), MAX_NOTE_CONTROLS);
    assert_eq!(controls.faults(), [(stage(first), Why::TooMany)]);
}

#[test]
fn a_stand_in_brings_its_stages_where_it_stands_in() {
    let named_stage = add(named(
        LOCKING,
        name!("Sweep"),
        locking("nothing", OTHER_NOTES),
    ));
    let unread = curved().edited([named_stage]).unwrap();
    assert_eq!(unread.parts().note_controls().faults(), []);

    // The song's item plays the notes; in the first instance the stage is read for
    // them.
    let stood_in = unread.edited([in_first(stand_in(NOTES, LOCKING))]).unwrap();
    let why = Why::Unresolved(ControlResolveError::NotFound);
    assert_eq!(
        stood_in.parts().note_controls().faults(),
        [(stage(LOCKING), why)]
    );
}
