use super::*;
use crate::arrangement::context::VoiceParam;
use crate::arrangement::param::ContextParam;
use crate::macros::{Binding, Macro};
use crate::material::transform::NodeParam;
use crate::modulation::Modulation;
use cadence_id::{ModuleId, ZoneId};
use cadence_notation::spec::Refusal;
use cadence_sound::control::{InstrumentParam, MarkerRef};
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::instrument::{RackParam, SampleMarker, ZoneParam};
use cadence_sound::mixer::{MixerParam, StripParam};

const SAMPLER: RackId = id!(RackId(3));
const SHARE: NodeId = id!(NodeId(5));
const TRANSPOSED: NodeId = id!(NodeId(6));
const STRETCHED: NodeId = id!(NodeId(7));
const ITEM: ItemId = id!(ItemId(1));
const KNOB: MacroSlot = MacroSlot::ALL[0];
const RISE: ModulationId = id!(ModulationId(1));

const CUTOFF: Address = Address::Instrument {
    rack: SYNTH,
    param: InstrumentParam::Rack {
        param: RackParam::Cutoff,
    },
};
const FADER: Address = Address::Mixer(MixerParam::Strip {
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
const ITEM_DYNAMICS: Address = Address::Arrangement(ContextParam::Item {
    item: ITEM,
    param: VoiceParam::Dynamics,
});
const VERSE_TEMPO: Address = Address::Arrangement(ContextParam::Section {
    section: VERSE,
    param: ConductorParam::Tempo,
});
const FIRST_FEEL: Address = Address::Arrangement(ContextParam::Instance {
    instance: FIRST,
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

fn apply(transform: Transform, main: NodeId) -> Body {
    Body::Apply {
        transform,
        bypassed: false,
        main,
        sides: Vec::new(),
    }
}

/// The song with a sampler, a share curve, a transposed and a stretched node, and a
/// macro in the first slot.
fn wired() -> Project {
    let mut draft = song().draft();
    let sampler = Rack::playing(SAMPLER, name!("Sampler"), Instrument::default_sampler());
    draft.mixer.add_rack(sampler.unwrap()).unwrap();
    let share = Body::Values {
        unit: ValueUnit::Normalized,
        period: 16,
        mode: ValueMode::Ramp,
        points: vec![ValuePoint {
            step: 0,
            value: 0.5,
        }],
    };
    draft.nodes.put(node(SHARE, share));
    let transpose = Transform::Transpose { semitones: 0 };
    draft.nodes.put(node(TRANSPOSED, apply(transpose, NOTES)));
    let scale = Transform::TimeScale { num: 1, den: 1 };
    draft.nodes.put(node(STRETCHED, apply(scale, NOTES)));
    draft
        .macros
        .set(KNOB, Some(Macro::new(name!("Sweep"))))
        .unwrap();
    draft.finish().unwrap()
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

/// What a change to the wired song is refused for.
fn refused(change: impl FnOnce(&mut Draft)) -> Option<Refused> {
    let mut draft = wired().draft();
    change(&mut draft);
    draft.finish().err()
}

fn rising(target: impl Into<Target>, node: NodeId) -> Modulation {
    Modulation {
        id: RISE,
        name: name!("Rise"),
        target: target.into(),
        node,
    }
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
            assert_eq!(
                draft.set_param(address, value),
                asked,
                "{address:?} {value}"
            );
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
        Address::Arrangement(ContextParam::Section {
            section: id!(SectionId(9)),
            param: ConductorParam::Tempo,
        }),
        Address::Arrangement(ContextParam::Instance {
            instance: id!(InstanceId(9)),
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
        assert_eq!(
            draft.set_param(address, 0.0),
            Err(ParamError::Absent),
            "{address:?}"
        );
        assert_eq!(
            draft.unset_param(address),
            Err(Unsettable::Absent),
            "{address:?}"
        );
        assert_eq!(draft.finish().as_ref(), Ok(&project), "{address:?}");
    }
}

#[test]
fn a_silence_plays_with_nothing() {
    let quiet = id!(ItemId(2));
    let mut draft = wired().draft();
    let silence = Item::new(quiet, BASS, 0, 16, What::Silence).unwrap();
    draft
        .arrangement
        .put_item(SheetRef::Section(VERSE), silence)
        .unwrap();
    let dynamics = Address::Arrangement(ContextParam::Item {
        item: quiet,
        param: VoiceParam::Dynamics,
    });
    assert!(!draft.parts().contains(dynamics.into()));
    assert_eq!(draft.set_param(dynamics, 1.0), Err(ParamError::Absent));
}

#[test]
fn a_parameter_is_left_unset_only_where_something_lies_under_it() {
    let project = wired();
    for address in EVERY {
        let mut draft = project.draft();
        let top = draft
            .parts()
            .spec(address, &GrooveBank::empty())
            .unwrap()
            .span()
            .high;
        draft.set_param(address, top).unwrap();
        assert_eq!(draft.parts().written(address), Some(top), "{address:?}");
        let unset = draft.unset_param(address);
        if address.may_be_unset() {
            assert_eq!(unset, Ok(()), "{address:?}");
            assert_eq!(draft.parts().written(address), None, "{address:?}");
        } else {
            assert_eq!(unset, Err(Unsettable::AlwaysSet), "{address:?}");
            assert_eq!(draft.parts().written(address), Some(top), "{address:?}");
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

    let moved =
        |target: Target| refused(|draft| draft.modulations.put(rising(target, SHARE)).unwrap());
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
    assert_eq!(
        moved(on_synth),
        Some(Refused::Undrivable {
            by,
            target: on_synth,
            why: Undrivable::Absent
        })
    );
    // Raising the send puts it there to move.
    assert_eq!(
        refused(|draft| {
            draft.set_param(SEND, 0.0).unwrap();
            draft.modulations.put(rising(SEND, SHARE)).unwrap();
        }),
        None
    );
}

#[test]
fn a_modulation_follows_a_share() {
    let following = |node| refused(|draft| draft.modulations.put(rising(CUTOFF, node)).unwrap());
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
    let bound = |target: Target| {
        refused(|draft| {
            let sweep = Binding::new(target, 0.0, 1.0).unwrap();
            draft.macros.bind(KNOB, sweep).unwrap();
        })
    };
    assert_eq!(bound(FADER.into()), None);
    assert_eq!(bound(START), None);
    assert_eq!(bound(ITEM_DYNAMICS.into()), None);
    let by = Driver::Macro(KNOB);
    assert_eq!(
        bound(SEND.into()),
        Some(Refused::Undrivable {
            by,
            target: SEND.into(),
            why: Undrivable::Absent
        })
    );
}

#[test]
fn a_section_holds_a_parameter_at_a_value_it_takes() {
    let at = SheetRef::Section(VERSE);
    let held = |address: Address, value: f32| {
        refused(|draft| {
            let verse = draft.arrangement.section_mut(VERSE).unwrap();
            verse.pins.set(address, Some(value));
        })
    };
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
    let first = SheetRef::Instance(FIRST);
    let on_first = refused(|draft| {
        let first = draft.arrangement.instance_mut(FIRST).unwrap();
        first.pins.set(FADER, Some(f32::NAN));
    });
    assert!(matches!(
        on_first,
        Some(Refused::Pinned { at, address: FADER, why: ParamError::Refused(Refusal::NotFinite) }) if at == first
    ));
}

#[test]
fn what_is_taken_away_is_no_longer_moved_or_held() {
    let mut draft = wired().draft();
    draft.modulations.put(rising(LANE_FEEL, SHARE)).unwrap();
    for target in [ITEM_DYNAMICS, SEMITONES, FADER] {
        let sweep = Binding::new(target.into(), 0.0, 1.0).unwrap();
        draft.macros.bind(KNOB, sweep).unwrap();
    }
    let verse = draft.arrangement.section_mut(VERSE).unwrap();
    verse.pins.set(LANE_FEEL, Some(0.1));
    verse.pins.set(FADER, Some(1.0));
    let first = draft.arrangement.instance_mut(FIRST).unwrap();
    first.pins.set(SEMITONES, Some(12.0));
    let wired = draft.finish().unwrap();

    let drivers = |target: Address| wired.parts().drivers(target.into()).collect::<Vec<_>>();
    assert_eq!(
        drivers(LANE_FEEL),
        [
            Driver::Modulation(RISE),
            Driver::Pins(SheetRef::Section(VERSE))
        ]
    );
    assert_eq!(
        drivers(SEMITONES),
        [Driver::Macro(KNOB), Driver::Pins(SheetRef::Instance(FIRST))]
    );
    assert_eq!(drivers(TEMPO), []);

    // With the lane go its item, what moved the lane's feel and what held it.
    let mut draft = wired.draft();
    draft.remove_lane(BASS).unwrap();
    let without_lane = draft.finish().unwrap();
    assert!(without_lane.modulations().is_empty());
    let knob = without_lane.macros().get(KNOB).unwrap();
    let turned: Vec<_> = knob
        .bindings()
        .iter()
        .map(|binding| binding.target())
        .collect();
    assert_eq!(turned, [SEMITONES.into(), FADER.into()]);
    let verse = without_lane.arrangement().section(VERSE).unwrap();
    assert_eq!(verse.pins.iter().collect::<Vec<_>>(), [(FADER, 1.0)]);

    // With the node go what turned and what held its setting.
    let mut draft = wired.draft();
    draft.remove_node(TRANSPOSED).unwrap();
    let without_node = draft.finish().unwrap();
    assert_eq!(without_node.macros().get(KNOB).unwrap().bindings().len(), 2);
    assert!(without_node
        .arrangement()
        .instance(FIRST)
        .unwrap()
        .pins
        .is_empty());
    assert_eq!(without_node.modulations().len(), 1);

    // What is taken from one part alone is still named by what moved it, until that
    // is told to forget. A send taken away is gone as a rack is.
    let mut draft = wired.draft();
    draft.set_param(SEND, 0.5).unwrap();
    draft
        .macros
        .bind(KNOB, Binding::new(START, 0.0, 1.0).unwrap())
        .unwrap();
    draft
        .macros
        .bind(KNOB, Binding::new(SEND.into(), 0.0, 1.0).unwrap())
        .unwrap();
    draft.modulations.put(rising(SEND, SHARE)).unwrap();
    let both = draft.clone().finish().unwrap();
    assert_eq!(both.macros().get(KNOB).unwrap().bindings().len(), 5);

    draft.mixer.remove_rack(SAMPLER).unwrap();
    draft.mixer.remove_send(SYNTH, BUS).unwrap();
    assert!(matches!(
        draft.clone().finish(),
        Err(Refused::Undrivable {
            why: Undrivable::Absent,
            ..
        })
    ));
    draft.forget_what_is_gone();
    let without = draft.finish().unwrap();
    assert_eq!(without.macros().get(KNOB).unwrap().bindings().len(), 3);
    assert!(without.modulations().get(RISE).is_none());
}
