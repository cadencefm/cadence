use super::*;
use crate::arrangement::context::ConductorParam;
use crate::arrangement::context::VoiceParam;
use crate::arrangement::param::ContextParam;
use crate::macros::{Binding, Macro};
use crate::material::transform::NodeParam;
use crate::measures;
use cadence_id::{ModuleId, ZoneId};
use cadence_notation::spec::{laws, Refusal};
use cadence_sound::control::{InstrumentParam, MarkerRef};
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::instrument::{RackParam, SampleMarker, ZoneParam};
use cadence_sound::mixer::{MixerParam, StripParam};

const SAMPLER: RackId = id!(RackId(3));
pub(super) const SHARE: NodeId = id!(NodeId(5));
const TRANSPOSED: NodeId = id!(NodeId(6));
const STRETCHED: NodeId = id!(NodeId(7));
pub(super) const ITEM: ItemId = id!(ItemId(1));
pub(super) const KNOB: MacroSlot = MacroSlot::ALL[0];
const RISE: ModulationId = id!(ModulationId(1));

const CUTOFF: Address = Address::Instrument {
    rack: SYNTH,
    param: InstrumentParam::Rack {
        param: RackParam::Cutoff,
    },
};
pub(super) const FADER: Address = Address::Mixer(MixerParam::Strip {
    strip: StripRef::Rack(SYNTH),
    param: StripParam::Gain,
});
const SEND: Address = Address::Mixer(MixerParam::Send {
    rack: SYNTH,
    target: BUS,
});
const SEMITONES: Address = Address::Node {
    node: TRANSPOSED,
    param: NodeParam::Transpose,
};
const STRETCH: Address = Address::Node {
    node: STRETCHED,
    param: NodeParam::TimeDen,
};
const LANE_FEEL: Address = Address::Arrangement(ContextParam::Lane {
    lane: BASS,
    param: VoiceParam::Feel,
});
pub(super) const ITEM_DYNAMICS: Address = Address::Arrangement(ContextParam::Item {
    item: ITEM,
    param: VoiceParam::Dynamics,
});
const VERSE_TEMPO: Address = Address::Arrangement(ContextParam::Conductor {
    at: IN_VERSE,
    param: ConductorParam::Tempo,
});
const FIRST_FEEL: Address = Address::Arrangement(ContextParam::Conductor {
    at: IN_FIRST,
    param: ConductorParam::Feel,
});
const TEMPO: Address = Address::Song(ConductorParam::Tempo);
const FEEL: Address = Address::Song(ConductorParam::Feel);
const TURNED: Address = Address::Macro(KNOB);

const SAMPLE_START: MarkerRef = MarkerRef {
    zone: ZoneId::FIRST,
    module: ModuleId::FIRST,
    marker: SampleMarker::Start,
};
const START: Target = Target::Marker {
    rack: SAMPLER,
    at: SAMPLE_START,
};

/// The song with a sampler, a share curve, a transposed and a stretched node, and a
/// macro in the first slot.
pub(super) fn wired() -> Project {
    let sampler = Rack::playing(SAMPLER, name!("Sampler"), Instrument::default_sampler());
    let share = curve(ValueUnit::Normalized, ValueMode::Ramp, 16, 0.5);
    let transpose = Transform::Transpose { semitones: 0 };
    let scale = Transform::TimeScale { num: 1, den: 1 };
    let edits = [
        mixer::Edit::AddRack(sampler).into(),
        add(named(SHARE, name!("Share"), share)),
        add(named(TRANSPOSED, name!("Lifted"), apply(transpose, NOTES))),
        add(named(STRETCHED, name!("Stretched"), apply(scale, NOTES))),
        macros::Edit::Add {
            slot: KNOB,
            held: Macro::new(name!("Sweep")),
        }
        .into(),
    ];
    song().edited(edits).unwrap()
}

const EVERY: [Address; 11] = [
    CUTOFF,
    FADER,
    SEND,
    SEMITONES,
    STRETCH,
    LANE_FEEL,
    ITEM_DYNAMICS,
    VERSE_TEMPO,
    FIRST_FEEL,
    TEMPO,
    TURNED,
];

/// What changes to the wired song are refused for, by a change or when the draft
/// finishes.
fn refused(edits: impl IntoIterator<Item = Edit>) -> Option<Refused> {
    wired().edited(edits).err()
}

fn rising(target: impl Into<Target>, node: NodeId) -> Edit {
    let rising = Modulation {
        id: RISE,
        name: name!("Rise"),
        target: target.into(),
        node,
    };
    modulation::Edit::Add(rising).into()
}

pub(super) fn bound(target: impl Into<Target>) -> Edit {
    let binding = Binding::new(target.into(), 0.0, 1.0).unwrap();
    let slot = KNOB;
    macros::Edit::Bind { slot, binding }.into()
}

pub(super) fn pin(address: Address, value: f32) -> Setting {
    let value = Some(value);
    Setting::Pin { address, value }
}

#[test]
fn a_parameter_is_set_by_one_change_wherever_it_lives() {
    assert_eq!(Edit::set(TEMPO, 96.0), Edit::Song(song::Edit::Tempo(96.0)));
    assert_eq!(
        Edit::set(FEEL, 0.1),
        Edit::Song(song::Edit::Feel(Some(0.1)))
    );
    assert_eq!(Edit::unset(FEEL), Some(Edit::Song(song::Edit::Feel(None))));
    let turn = macros::Edit::Turn {
        slot: KNOB,
        value: 0.5,
    };
    assert_eq!(Edit::set(TURNED, 0.5), Edit::Macros(turn));
    let Address::Mixer(fader) = FADER else {
        unreachable!("the fader is the mixer's");
    };
    let raise = mixer::Edit::Set {
        param: fader,
        value: 1.0,
    };
    assert_eq!(Edit::set(FADER, 1.0), Edit::Mixer(raise));
    let Address::Instrument { rack, param } = CUTOFF else {
        unreachable!("the cutoff is an instrument's");
    };
    let open = instrument::Edit::Set {
        param,
        value: 880.0,
    };
    let open = mixer::Edit::Instrument { rack, edit: open };
    assert_eq!(Edit::set(CUTOFF, 880.0), Edit::Mixer(open));
    let lift = node::Edit::Set {
        param: NodeParam::Transpose,
        value: 7.0,
    };
    let lift = nodes::Edit::Node {
        node: TRANSPOSED,
        edit: lift,
    };
    assert_eq!(Edit::set(SEMITONES, 7.0), Edit::Nodes(lift));
    let Address::Arrangement(lane_feel) = LANE_FEEL else {
        unreachable!("a lane's feel is the arrangement's");
    };
    let swing = |value| arrangement::Edit::Set {
        param: lane_feel,
        value,
    };
    assert_eq!(
        Edit::set(LANE_FEEL, 0.2),
        Edit::Arrangement(swing(Some(0.2)))
    );
    assert_eq!(Edit::unset(LANE_FEEL), Some(Edit::Arrangement(swing(None))));
}

#[test]
fn a_project_answers_for_every_parameter_in_it() {
    let grooves = GrooveBank::empty();
    let project = wired();
    let parts = project.parts();
    for address in EVERY {
        let spec = parts
            .spec(address, &grooves)
            .unwrap_or_else(|| panic!("{address:?}"));
        assert!(parts.contains(address.into()), "{address:?}");
        let (low, high) = (spec.span().low, spec.span().high);
        for value in [low, high, high + 1.0, f32::NAN] {
            let asked = parts.check(address, value);
            assert_eq!(
                asked.is_ok(),
                spec.check(value).is_ok(),
                "{address:?} {value}"
            );
            // What the project says a parameter would take is what its owner takes.
            let mut draft = project.draft();
            let set = draft.apply(Edit::set(address, value));
            assert_eq!(set.is_ok(), asked.is_ok(), "{address:?} {value}");
            let now = draft.parts().written(address);
            let expected = if asked.is_ok() {
                Some(value)
            } else {
                parts.written(address)
            };
            assert_eq!(now, expected, "{address:?} {value}");
        }
    }
    assert_eq!(parts.written(TEMPO), Some(128.0));
    assert_eq!(
        parts.written(CUTOFF),
        parts
            .mixer
            .instrument(SYNTH)
            .unwrap()
            .param(InstrumentParam::Rack {
                param: RackParam::Cutoff
            })
    );
    // Nothing is written where a parameter follows what lies under it.
    for unset in [LANE_FEEL, ITEM_DYNAMICS, VERSE_TEMPO, FIRST_FEEL, FEEL] {
        assert_eq!(parts.written(unset), None, "{unset:?}");
    }
}

#[test]
fn a_project_answers_for_no_parameter_that_is_not_in_it() {
    let grooves = GrooveBank::empty();
    let nowhere = [
        Address::Instrument {
            rack: BUS,
            param: InstrumentParam::Rack {
                param: RackParam::Cutoff,
            },
        },
        Address::Mixer(MixerParam::Strip {
            strip: StripRef::Rack(id!(RackId(9))),
            param: StripParam::Gain,
        }),
        // A source has no settings, and a transposition has no stretch.
        Address::Node {
            node: NOTES,
            param: NodeParam::Transpose,
        },
        Address::Node {
            node: TRANSPOSED,
            param: NodeParam::TimeDen,
        },
        Address::Arrangement(ContextParam::Lane {
            lane: id!(LaneId(9)),
            param: VoiceParam::Feel,
        }),
        Address::Arrangement(ContextParam::Item {
            item: id!(ItemId(9)),
            param: VoiceParam::Feel,
        }),
        Address::Arrangement(ContextParam::Conductor {
            at: SettingsRef::Section(id!(SectionId(9))),
            param: ConductorParam::Tempo,
        }),
        Address::Arrangement(ContextParam::Conductor {
            at: SettingsRef::Instance(id!(InstanceId(9))),
            param: ConductorParam::Tempo,
        }),
        Address::Macro(MacroSlot::ALL[7]),
    ];
    let project = wired();
    let parts = project.parts();
    for address in nowhere {
        assert!(parts.spec(address, &grooves).is_none(), "{address:?}");
        assert_eq!(parts.written(address), None, "{address:?}");
        assert!(!parts.contains(address.into()), "{address:?}");
        assert_eq!(
            parts.check(address, 0.0),
            Err(ParamError::Absent),
            "{address:?}"
        );
        assert_eq!(
            parts.drivable(address.into()),
            Err(Undrivable::Absent),
            "{address:?}"
        );
        let mut draft = project.draft();
        assert!(draft.apply(Edit::set(address, 0.0)).is_err(), "{address:?}");
        if let Some(unset) = Edit::unset(address) {
            assert!(draft.apply(unset).is_err(), "{address:?}");
        }
        assert_eq!(draft.finish().as_ref(), Ok(&project), "{address:?}");
    }
}

#[test]
fn a_silence_plays_with_nothing() {
    let quiet = id!(ItemId(2));
    let mut draft = wired().draft();
    let silence = Item::new(quiet, BASS, 0, 16, What::Silence).unwrap();
    assert_eq!(
        draft.apply(write(SheetRef::Section(VERSE), silence)),
        Ok(())
    );
    let dynamics = Address::Arrangement(ContextParam::Item {
        item: quiet,
        param: VoiceParam::Dynamics,
    });
    assert!(!draft.parts().contains(dynamics.into()));
    assert!(draft.apply(Edit::set(dynamics, 1.0)).is_err());
}

#[test]
fn a_parameter_is_left_unset_only_where_something_lies_under_it() {
    let project = wired();
    let follows = [LANE_FEEL, ITEM_DYNAMICS, VERSE_TEMPO, FIRST_FEEL, FEEL];
    for address in EVERY.into_iter().chain([FEEL]) {
        let mut draft = project.draft();
        let top = draft
            .parts()
            .spec(address, &GrooveBank::empty())
            .unwrap()
            .span()
            .high;
        assert_eq!(draft.apply(Edit::set(address, top)), Ok(()), "{address:?}");
        assert_eq!(draft.parts().written(address), Some(top), "{address:?}");
        let unset = Edit::unset(address);
        assert_eq!(unset.is_some(), follows.contains(&address), "{address:?}");
        if let Some(unset) = unset {
            assert_eq!(draft.apply(unset), Ok(()), "{address:?}");
            assert_eq!(draft.parts().written(address), None, "{address:?}");
        }
    }
}

#[test]
fn only_what_is_there_and_builds_nothing_is_moved() {
    let project = wired();
    let parts = project.parts();
    let voices = Address::Instrument {
        rack: SYNTH,
        param: InstrumentParam::Zone {
            zone: ZoneId::FIRST,
            param: ZoneParam::VoiceMode,
        },
    };
    assert!(parts.contains(voices.into()) && parts.contains(STRETCH.into()));
    assert_eq!(parts.drivable(voices.into()), Err(Undrivable::Structural));
    assert_eq!(parts.drivable(STRETCH.into()), Err(Undrivable::Structural));
    // A send never raised is there to raise, and is not there to move.
    assert!(parts.contains(SEND.into()));
    assert_eq!(parts.drivable(SEND.into()), Err(Undrivable::Absent));
    // A marker is moved where there is a sampler to have one.
    assert_eq!(parts.drivable(START), Ok(()));
    let on_synth = Target::Marker {
        rack: SYNTH,
        at: SAMPLE_START,
    };
    assert!(!parts.contains(on_synth));
    assert_eq!(parts.drivable(on_synth), Err(Undrivable::Absent));
    for address in EVERY {
        let movable = address != SEND && address != STRETCH;
        assert_eq!(
            parts.drivable(address.into()).is_ok(),
            movable,
            "{address:?}"
        );
    }

    let moved = |target: Target| refused([rising(target, SHARE)]);
    assert_eq!(moved(CUTOFF.into()), None);
    assert_eq!(moved(TURNED.into()), None);
    assert_eq!(moved(START), None);
    let by = Driver::Modulation(RISE);
    assert_eq!(
        moved(STRETCH.into()),
        Some(Refused::Undrivable {
            by,
            target: STRETCH.into(),
            why: Undrivable::Structural
        })
    );
    let absent = Refused::Undrivable {
        by,
        target: on_synth,
        why: Undrivable::Absent,
    };
    assert_eq!(moved(on_synth), Some(absent.clone()));
    // What is put on something that was never there is not let go by a later change:
    // it keeps the draft from finishing.
    let then = [rising(on_synth, SHARE), Edit::set(TEMPO, 90.0)];
    assert_eq!(refused(then), Some(absent));
    // Raising the send puts it there to move.
    assert_eq!(refused([Edit::set(SEND, 0.0), rising(SEND, SHARE)]), None);
}

#[test]
fn a_modulation_follows_a_share() {
    let following = |node| refused([rising(CUTOFF, node)]);
    assert_eq!(following(SHARE), None);
    assert_eq!(
        following(DEGREES),
        Some(Refused::NotAShare {
            modulation: RISE,
            node: DEGREES
        })
    );
    assert_eq!(
        following(NOTES),
        Some(Refused::NotAShare {
            modulation: RISE,
            node: NOTES
        })
    );
    let gone = id!(NodeId(99));
    assert_eq!(following(gone), Some(Refused::NoNode(gone)));
}

#[test]
fn a_macro_turns_what_is_there_to_turn() {
    let turning = |target: Target| refused([bound(target)]);
    assert_eq!(turning(FADER.into()), None);
    assert_eq!(turning(START), None);
    assert_eq!(turning(ITEM_DYNAMICS.into()), None);
    let by = Driver::Macro(KNOB);
    assert_eq!(
        turning(SEND.into()),
        Some(Refused::Undrivable {
            by,
            target: SEND.into(),
            why: Undrivable::Absent
        })
    );
}

#[test]
fn a_section_holds_a_parameter_at_a_value_it_takes() {
    let at = IN_VERSE;
    let held = |address: Address, value: f32| refused([in_verse(pin(address, value))]);
    assert_eq!(held(CUTOFF, 440.0), None);
    assert_eq!(held(TURNED, 0.25), None);
    assert_eq!(held(SEMITONES, 7.0), None);
    assert!(matches!(
        held(SEMITONES, 0.5),
        Some(Refused::Pinned { at: pinned, address: SEMITONES, why: ParamError::Refused(Refusal::NotWhole) }) if pinned == at
    ));
    assert!(matches!(
        held(TURNED, 2.0),
        Some(Refused::Pinned {
            address: TURNED,
            why: ParamError::Refused(Refusal::OutOfRange(_)),
            ..
        })
    ));
    assert_eq!(
        held(STRETCH, 2.0),
        Some(Refused::Undrivable {
            by: Driver::Pins(at),
            target: STRETCH.into(),
            why: Undrivable::Structural
        })
    );
    let first = IN_FIRST;
    let on_first = refused([in_first(pin(FADER, f32::NAN))]);
    assert!(matches!(
        on_first,
        Some(Refused::Pinned { at, address: FADER, why: ParamError::Refused(Refusal::NotFinite) }) if at == first
    ));
}

#[test]
fn what_is_taken_away_is_no_longer_moved_or_held() {
    let driven = [
        rising(LANE_FEEL, SHARE),
        bound(ITEM_DYNAMICS),
        bound(SEMITONES),
        bound(FADER),
        in_verse(pin(LANE_FEEL, 0.1)),
        in_verse(pin(FADER, 1.0)),
        in_first(pin(SEMITONES, 12.0)),
    ];
    let wired = wired().edited(driven).unwrap();

    let drivers = |target: Address| wired.parts().drivers(target.into()).collect::<Vec<_>>();
    assert_eq!(
        drivers(LANE_FEEL),
        [Driver::Modulation(RISE), Driver::Pins(IN_VERSE)]
    );
    assert_eq!(
        drivers(SEMITONES),
        [Driver::Macro(KNOB), Driver::Pins(IN_FIRST)]
    );
    assert_eq!(drivers(TEMPO), []);
    assert_eq!(wired.parts().driven().count(), 7);

    // With the lane go its item, what moved the lane's feel and what held it.
    let without_lane = wired.edited([arrangement::Edit::RemoveLane(BASS).into()]);
    let without_lane = without_lane.unwrap();
    assert!(without_lane.modulations().is_empty());
    let turned = |project: &Project| {
        let knob = project.macros().get(KNOB).unwrap();
        let bindings = knob.bindings().iter();
        bindings.map(|binding| binding.target()).collect::<Vec<_>>()
    };
    assert_eq!(turned(&without_lane), [SEMITONES.into(), FADER.into()]);
    let verse = without_lane.arrangement().section(VERSE).unwrap();
    assert_eq!(
        verse.settings.pins.iter().collect::<Vec<_>>(),
        [(FADER, 1.0)]
    );

    // With the node go what turned and what held its setting.
    let without_node = wired.edited([nodes::Edit::Remove(TRANSPOSED).into()]);
    let without_node = without_node.unwrap();
    assert_eq!(turned(&without_node), [ITEM_DYNAMICS.into(), FADER.into()]);
    let first = without_node.arrangement().instance(FIRST).unwrap();
    assert!(first.settings.pins.is_empty());
    assert_eq!(without_node.modulations().len(), 1);

    // A node given another definition keeps what moved a setting it still has, and
    // lets go of what moved one it has no more.
    let redefined = |transform| {
        let body = apply(transform, NOTES);
        let project = wired.edited([redefine(TRANSPOSED, body)]).unwrap();
        turned(&project)
    };
    let all = [ITEM_DYNAMICS.into(), SEMITONES.into(), FADER.into()];
    assert_eq!(redefined(Transform::Transpose { semitones: 5 }), all);
    assert_eq!(
        redefined(Transform::Reverse),
        [ITEM_DYNAMICS.into(), FADER.into()]
    );

    // With a rack go the markers of its sampler, and a send taken away is gone as a
    // rack is.
    let more = [
        Edit::set(SEND, 0.5),
        bound(START),
        bound(SEND),
        modulation::Edit::Target {
            modulation: RISE,
            target: SEND.into(),
        }
        .into(),
    ];
    let both = wired.edited(more).unwrap();
    assert_eq!(turned(&both).len(), 5);
    let taken = [
        mixer::Edit::RemoveRack(SAMPLER).into(),
        mixer::Edit::RemoveSend {
            rack: SYNTH,
            target: BUS,
        }
        .into(),
    ];
    let without = both.edited(taken).unwrap();
    assert_eq!(turned(&without), all);
    assert!(without.modulations().get(RISE).is_none());

    // A macro taken away is turned by nothing.
    let knob_moved = [modulation::Edit::Target {
        modulation: RISE,
        target: TURNED.into(),
    }
    .into()];
    let moved = wired.edited(knob_moved).unwrap();
    let emptied = moved.edited([macros::Edit::Remove(KNOB).into()]).unwrap();
    assert!(emptied.modulations().is_empty() && emptied.macros().is_empty());
}

#[test]
fn everything_that_reads_a_node_is_in_one_list() {
    let filter = id!(EffectId(1));
    let reading = [
        rising(FADER, SHARE),
        song::Edit::Harmony(Some(DEGREES)).into(),
        on_bass(lane::Edit::Launch(Launch::of(TRANSPOSED))),
        in_first(stand_in(NOTES, OTHER_NOTES)),
    ];
    let song = wired().edited(reading).unwrap();
    let song = song.edited(following(filter, SHARE)).unwrap();
    let parts = song.parts();
    let readers = |node: NodeId| {
        let reading = parts.readers().filter(move |(_, read)| *read == node);
        reading.map(|(reader, _)| reader).collect::<Vec<_>>()
    };

    // Two nodes are made from the notes and an item plays them. Being stood in for is
    // not a reading; standing in is.
    let item = Reader::Arrangement(arrangement::Reader::Item(ITEM));
    assert_eq!(
        readers(NOTES),
        [Reader::Node(TRANSPOSED), Reader::Node(STRETCHED), item]
    );
    let at = IN_FIRST;
    let stands = arrangement::Reader::StandIn { at, of: NOTES };
    assert_eq!(readers(OTHER_NOTES), [Reader::Arrangement(stands)]);
    assert_eq!(
        readers(SHARE),
        [Reader::Modulation(RISE), Reader::Effect(filter)]
    );
    assert_eq!(readers(DEGREES), [Reader::Song(song::Reader::Harmony)]);
    let launched = Reader::Arrangement(arrangement::Reader::Launch(BASS));
    assert_eq!(readers(TRANSPOSED), [launched]);
    assert_eq!(readers(RHYTHM), []);

    // What is read from outside the graph is the same list without the nodes.
    let outside = parts
        .readers()
        .filter(|(reader, _)| !matches!(reader, Reader::Node(_)));
    let outside: Vec<_> = outside.map(|(_, node)| node).collect();
    assert_eq!(parts.reads().collect::<Vec<_>>(), outside);
}

#[test]
fn every_parameter_of_a_node_a_voice_and_a_conductor_keeps_the_rules_of_a_specification() {
    assert_eq!(laws::check_table::<NodeParam>(), Ok(()));
    assert_eq!(laws::check_table::<VoiceParam>(), Ok(()));
    assert_eq!(laws::check_table::<ConductorParam>(), Ok(()));
    for spec in [
        Macro::VALUE,
        measures::TRANSPOSE,
        measures::DYNAMICS,
        measures::SWING,
    ] {
        assert_eq!(laws::check(&spec), Ok(()), "{spec:?}");
    }
}
