use super::addresses::{bound, pin, wired, FADER, ITEM, ITEM_DYNAMICS, KNOB, SHARE};
use super::*;
use cadence_id::{CableId, ModuleId, ZoneId};
use cadence_sound::control::InstrumentParam;
use cadence_sound::instrument::{GraphEdit, ModuleParam, RackParam, Zone, ZoneEdit, ZoneParam};
use cadence_sound::mixer::{EffectParam, MixerParam};

const SNARE: ZoneId = id!(ZoneId(2));
const FILTER: ModuleId = id!(ModuleId(2));
const ENV_MOD: CableId = id!(CableId(5));
const EQ: EffectId = id!(EffectId(1));
const SQUEEZE: EffectId = id!(EffectId(2));

const fn of_synth(param: InstrumentParam) -> Address {
    Address::Instrument { rack: SYNTH, param }
}

/// The synth's own gain, which every instrument has.
const OWN_GAIN: Address = of_synth(InstrumentParam::Rack {
    param: RackParam::Gain,
});
/// The cutoff of the filter in the synth's first zone.
const CUTOFF: Address = of_synth(InstrumentParam::Module {
    zone: ZoneId::FIRST,
    module: FILTER,
    param: ModuleParam::Cutoff,
});
/// How far the filter's envelope opens it: the amount of the cable between them.
const ENV_AMOUNT: Address = of_synth(InstrumentParam::Cable {
    zone: ZoneId::FIRST,
    cable: ENV_MOD,
});
/// The gain of the zone the layered song adds to the synth.
const SNARE_GAIN: Address = of_synth(InstrumentParam::Zone {
    zone: SNARE,
    param: ZoneParam::Gain,
});
const EQ_LOW: Address = Address::Mixer(MixerParam::Effect {
    device: EQ,
    param: EffectParam::Low,
});

fn on_synth(edit: instrument::Edit) -> Edit {
    mixer::Edit::Instrument { rack: SYNTH, edit }.into()
}

fn in_first_zone(edit: GraphEdit) -> Edit {
    on_synth(instrument::Edit::Zone {
        zone: ZoneId::FIRST,
        edit: ZoneEdit::Graph(edit),
    })
}

/// A modulation of its own number that moves a parameter by the share curve.
fn moving(number: u64, address: Address) -> Edit {
    let moving = Modulation {
        id: ModulationId::new(number).unwrap(),
        name: name!("Rise"),
        target: address.into(),
        node: SHARE,
    };
    modulation::Edit::Add(moving).into()
}

/// Everything that moves or holds something, with what, in the project's order.
fn driven(project: &Project) -> Vec<(Driver, Target)> {
    project.parts().driven().collect()
}

/// `driven` without whatever moved or held one of `gone`.
fn but_for(driven: &[(Driver, Target)], gone: &[Address]) -> Vec<(Driver, Target)> {
    let kept = |target: Target| !gone.iter().any(|gone| target == Target::Param(*gone));
    let kept = driven.iter().filter(|(_, target)| kept(*target));
    kept.copied().collect()
}

/// The wired song with a second zone on the synth. A modulation moves, the macro turns
/// and a section or an instance holds each of the filter's cutoff, the amount of the
/// cable into the filter and the second zone's gain. The macro also turns the synth's
/// own gain and its rack's fader.
fn layered() -> Project {
    let snare = instrument::Edit::AddZone {
        id: SNARE,
        zone: Zone::sample_player(name!("Snare")),
        at: None,
    };
    let edits = [
        on_synth(snare),
        moving(1, CUTOFF),
        moving(2, ENV_AMOUNT),
        moving(3, SNARE_GAIN),
        bound(OWN_GAIN),
        bound(FADER),
        bound(ENV_AMOUNT),
        bound(SNARE_GAIN),
        bound(CUTOFF),
        in_verse(pin(CUTOFF, 1200.0)),
        in_verse(pin(ENV_AMOUNT, 1.5)),
        in_first(pin(SNARE_GAIN, -3.0)),
    ];
    wired().edited(edits).unwrap()
}

/// The wired song with an equalizer after a compressor on the synth's strip. A
/// modulation moves the equalizer's low band, the macro turns it and the verse holds it.
fn equalized() -> Project {
    let on_strip = |effect: EffectId, kind: EffectKindTag| mixer::Edit::AddEffect {
        strip: StripRef::Rack(SYNTH),
        effect: EffectDevice::of(effect, name!("Tone"), kind),
        slot: None,
    };
    let edits = [
        on_strip(SQUEEZE, EffectKindTag::Compressor).into(),
        on_strip(EQ, EffectKindTag::Eq).into(),
        moving(1, EQ_LOW),
        bound(EQ_LOW),
        in_verse(pin(EQ_LOW, 3.5)),
    ];
    wired().edited(edits).unwrap()
}

#[test]
fn a_zone_a_module_and_a_cable_of_an_instrument_are_each_moved_turned_and_held() {
    let layered = layered();
    let parts = layered.parts();
    let drivers = |address: Address| parts.drivers(address.into()).collect::<Vec<_>>();
    let rise = |number| Driver::Modulation(ModulationId::new(number).unwrap());
    let knob = Driver::Macro(KNOB);
    assert_eq!(drivers(OWN_GAIN), [knob]);
    assert_eq!(drivers(FADER), [knob]);
    assert_eq!(drivers(CUTOFF), [rise(1), knob, Driver::Pins(IN_VERSE)]);
    assert_eq!(drivers(ENV_AMOUNT), [rise(2), knob, Driver::Pins(IN_VERSE)]);
    assert_eq!(drivers(SNARE_GAIN), [rise(3), knob, Driver::Pins(IN_FIRST)]);
    assert_eq!(driven(&layered).len(), 11);
}

#[test]
fn a_zone_moved_keeps_everything_that_moved_or_held_its_parameters() {
    let layered = layered();
    let zones = |project: &Project| {
        let synth = project.mixer().instrument(SYNTH).unwrap();
        let zones = synth.zones().iter();
        zones.map(|(zone, _)| *zone).collect::<Vec<_>>()
    };
    assert_eq!(zones(&layered), [ZoneId::FIRST, SNARE]);

    let first = instrument::Edit::MoveZone { zone: SNARE, to: 0 };
    let moved = layered.edited([on_synth(first)]).unwrap();
    assert_eq!(zones(&moved), [SNARE, ZoneId::FIRST]);
    assert_eq!(driven(&moved), driven(&layered));
}

#[test]
fn a_zone_taken_away_is_no_longer_moved_or_held() {
    let layered = layered();
    let without = layered.edited([on_synth(instrument::Edit::RemoveZone(SNARE))]);
    let without = without.unwrap();
    assert!(without
        .mixer()
        .instrument(SYNTH)
        .unwrap()
        .zone(SNARE)
        .is_none());
    assert_eq!(driven(&without), but_for(&driven(&layered), &[SNARE_GAIN]));
    assert_eq!(driven(&without).len(), 8);
    let first = without.arrangement().instance(FIRST).unwrap();
    assert!(first.settings.pins.is_empty());
}

#[test]
fn a_cable_taken_away_is_no_longer_moved_or_held() {
    let layered = layered();
    let without = layered.edited([in_first_zone(GraphEdit::Disconnect(ENV_MOD))]);
    let without = without.unwrap();
    assert!(!without.parts().contains(ENV_AMOUNT.into()));
    assert_eq!(driven(&without), but_for(&driven(&layered), &[ENV_AMOUNT]));
    assert_eq!(driven(&without).len(), 8);
    let verse = without.arrangement().section(VERSE).unwrap();
    assert_eq!(
        verse.settings.pins.iter().collect::<Vec<_>>(),
        [(CUTOFF, 1200.0)]
    );
}

#[test]
fn a_module_taken_away_is_no_longer_moved_or_held_and_neither_are_its_cables() {
    let layered = layered();
    let without = layered.edited([in_first_zone(GraphEdit::RemoveModule(FILTER))]);
    let without = without.unwrap();
    assert!(!without.parts().contains(CUTOFF.into()));
    assert!(!without.parts().contains(ENV_AMOUNT.into()));
    assert_eq!(
        driven(&without),
        but_for(&driven(&layered), &[CUTOFF, ENV_AMOUNT])
    );
    assert_eq!(driven(&without).len(), 5);
    let verse = without.arrangement().section(VERSE).unwrap();
    assert!(verse.settings.pins.is_empty());
}

#[test]
fn replacing_an_instrument_lets_go_of_what_the_new_one_lacks_and_keeps_the_rest() {
    let empty = mixer::Edit::SetInstrument {
        rack: SYNTH,
        instrument: Some(Instrument::blank_modular()),
    };
    let emptied = layered().edited([empty.into()]).unwrap();
    assert_eq!(
        emptied.mixer().instrument(SYNTH),
        Some(&Instrument::blank_modular())
    );
    let knob = Driver::Macro(KNOB);
    assert_eq!(
        driven(&emptied),
        [(knob, OWN_GAIN.into()), (knob, FADER.into())]
    );
}

#[test]
fn an_effect_moved_keeps_everything_that_moved_or_held_its_parameters() {
    let equalized = equalized();
    let before = driven(&equalized);
    let rise = Driver::Modulation(ModulationId::new(1).unwrap());
    let low: Target = EQ_LOW.into();
    assert_eq!(
        before,
        [
            (rise, low),
            (Driver::Macro(KNOB), low),
            (Driver::Pins(IN_VERSE), low)
        ]
    );
    let chain = |project: &Project, strip: StripRef| {
        let chain = project.mixer().strip(strip).unwrap().chain().iter();
        chain.map(EffectDevice::id).collect::<Vec<_>>()
    };
    let moved = |project: &Project, to: StripRef, slot: Option<usize>| {
        let effect = EQ;
        let edit = mixer::Edit::MoveEffect { effect, to, slot };
        project.edited([edit.into()]).unwrap()
    };
    let synth = StripRef::Rack(SYNTH);
    assert_eq!(chain(&equalized, synth), [SQUEEZE, EQ]);

    // To the front of its own chain.
    let in_front = moved(&equalized, synth, Some(0));
    assert_eq!(chain(&in_front, synth), [EQ, SQUEEZE]);
    assert_eq!(driven(&in_front), before);

    // To another rack, and from there to the master.
    let on_bus = moved(&in_front, StripRef::Rack(BUS), None);
    assert_eq!(chain(&on_bus, synth), [SQUEEZE]);
    assert_eq!(chain(&on_bus, StripRef::Rack(BUS)), [EQ]);
    assert_eq!(driven(&on_bus), before);

    let on_master = moved(&on_bus, StripRef::Master, Some(0));
    assert_eq!(chain(&on_master, StripRef::Master), [EQ]);
    assert_eq!(driven(&on_master), before);
}

#[test]
fn an_effect_taken_away_is_no_longer_moved_or_held() {
    let equalized = equalized();
    assert_eq!(driven(&equalized).len(), 3);
    let without = equalized.edited([mixer::Edit::RemoveEffect(EQ).into()]);
    let without = without.unwrap();
    assert!(without.mixer().effect(EQ).is_none());
    assert_eq!(driven(&without), []);
    assert_eq!(without.macros().get(KNOB).unwrap().bindings(), []);
}

#[test]
fn an_identity_an_effect_leaves_is_free_for_another_that_nothing_yet_moves() {
    let equalized = equalized();
    let low: Target = EQ_LOW.into();
    assert_eq!(equalized.parts().drivers(low).count(), 3);
    let hall = || mixer::Edit::AddEffect {
        strip: StripRef::Master,
        effect: EffectDevice::of(EQ, name!("Hall"), EffectKindTag::Reverb),
        slot: None,
    };
    let gone = || mixer::Edit::RemoveEffect(EQ);

    // The equalizer goes and a reverb takes its identity, as one change.
    let swapped = equalized.edited([gone().into(), hall().into()]).unwrap();
    let (strip, reverb) = swapped.mixer().effect(EQ).unwrap();
    assert_eq!(strip, StripRef::Master);
    assert_eq!(reverb.kind().tag(), EffectKindTag::Reverb);
    assert_eq!(driven(&swapped), []);

    // While the equalizer is there, its identity is taken.
    assert_eq!(
        equalized.edited([hall().into(), gone().into()]).err(),
        Some(Refused::Mixer(mixer::Refused::EffectTwice(EQ)))
    );
}

#[test]
fn an_item_taken_away_is_no_longer_moved_or_held() {
    let edits = [
        Edit::set(ITEM_DYNAMICS, 0.5),
        moving(1, ITEM_DYNAMICS),
        bound(ITEM_DYNAMICS),
        in_verse(pin(ITEM_DYNAMICS, 1.5)),
    ];
    let played = wired().edited(edits).unwrap();
    assert_eq!(played.parts().written(ITEM_DYNAMICS), Some(0.5));
    assert_eq!(driven(&played).len(), 3);

    let without = played.edited([arrangement::Edit::RemoveItem(ITEM).into()]);
    let without = without.unwrap();
    assert!(without.arrangement().item(ITEM).is_none());
    assert_eq!(driven(&without), []);
    assert_eq!(without.macros().get(KNOB).unwrap().bindings(), []);
}
