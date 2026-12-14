use super::*;
use crate::filter_grooves::GrooveBank;
use crate::instrument::{Instrument, ModuleParam};
use crate::param::ParamError;
use cadence_dsp::delay::DelayMode;
use cadence_dsp::saturate::DriveMode;
use cadence_id::{id, DuckId, EffectId, LaneId, LinkId, ModulatorId, RackId};
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::spec::{Direction, Refusal, Stride};

fn named(text: &str) -> MixerName {
    MixerName::new(text).unwrap()
}

/// A device of a kind with the settings the kind starts from.
fn device(id: EffectId, kind: EffectKindTag) -> EffectDevice {
    EffectDevice::of(id, named(kind.label()), kind)
}

#[test]
fn an_effect_holds_the_parameters_of_its_kind_and_refuses_the_rest() {
    let grooves = GrooveBank::empty();
    let mut verb = device(ECHO, EffectKindTag::Reverb);
    assert_eq!(verb.kind.params().len(), 6);
    for &param in verb.kind.params() {
        let spec = EffectKindTag::Reverb.spec(param, &grooves).unwrap();
        for position in [0.0, 0.5, 1.0] {
            verb.kind.set_position(param, position);
            let held = verb.kind.param(param).unwrap();
            assert!((spec.normalize(held) - position).abs() < 1e-5);
        }
    }
    let before = verb.clone();
    assert_eq!(
        verb.kind.set_param(EffectParam::Feedback, 0.2),
        Err(ParamError::Absent)
    );
    assert_eq!(
        verb.kind.set_param(EffectParam::Mix, f32::NAN),
        Err(ParamError::Refused(Refusal::NotFinite))
    );
    verb.kind.set_position(EffectParam::Feedback, 0.2);
    assert_eq!(verb, before);
    assert!(EffectKindTag::Reverb
        .spec(EffectParam::Feedback, &grooves)
        .is_none());

    let decay = EffectParam::Decay.spec().read("850ms").unwrap();
    assert!((decay - 0.85).abs() < 1e-5);
    let damping = EffectParam::Damping.spec().read("4.2kHz").unwrap();
    assert!((damping - 4200.0).abs() < 0.01);
}

const KICK: RackId = id!(RackId(1));
const SNARE: RackId = id!(RackId(2));
const BASS: RackId = id!(RackId(3));
const DRUMS: RackId = id!(RackId(4));
const VERB: RackId = id!(RackId(5));
const STEM: RackId = id!(RackId(6));
/// A rack no mixer here holds.
const NOWHERE: RackId = id!(RackId(99));

/// Racks by number, for a test that needs many.
fn rack(number: u64) -> RackId {
    RackId::new(number).unwrap()
}

fn playing(id: RackId, name: &str) -> Rack {
    Rack::playing(id, named(name), Instrument::demo_bass()).unwrap()
}

fn empty(id: RackId, name: &str) -> Rack {
    Rack::empty(id, named(name))
}

fn feeding(id: RackId, output: RackId, sends: &[RackId]) -> Rack {
    let sends = sends.iter().map(|&to| RackSend::new(to, 0.5).unwrap());
    let strip = Strip::named(named("Fed"));
    Rack::new(id, strip, None, StripRef::Rack(output), sends.collect()).unwrap()
}

fn send(rack: RackId, target: RackId) -> MixerParam {
    MixerParam::Send { rack, target }
}

/// Two drums in a drum bus, a bass, and a reverb the snare and the bass send to.
fn song() -> Mixer {
    let racks = vec![
        playing(KICK, "Kick"),
        playing(SNARE, "Snare"),
        playing(BASS, "Bass"),
        empty(DRUMS, "Drums"),
        empty(VERB, "Verb"),
    ];
    let mut mixer = Mixer::new(Strip::master(), racks, Vec::new()).unwrap();
    mixer.set_output(KICK, StripRef::Rack(DRUMS)).unwrap();
    mixer.set_output(SNARE, StripRef::Rack(DRUMS)).unwrap();
    mixer.set_param(send(SNARE, VERB), 0.3).unwrap();
    mixer.set_param(send(BASS, VERB), 0.1).unwrap();
    mixer
}

#[test]
fn a_mixer_is_whole_or_is_not_made() {
    let made = |racks: Vec<Rack>| Mixer::new(Strip::master(), racks, Vec::new());
    let (a, b, c) = (KICK, SNARE, BASS);
    assert!(Mixer::default().racks().is_empty());
    assert_eq!(Mixer::default().master().name(), "Master");
    made(vec![empty(a, "A"), feeding(b, a, &[]), feeding(c, b, &[a])]).unwrap();

    // Two racks with one identity, and a rack feeding one that is not there.
    assert!(made(vec![empty(a, "A"), empty(a, "B")]).is_err());
    assert!(made(vec![feeding(a, NOWHERE, &[])]).is_err());
    assert!(made(vec![empty(a, "A"), feeding(b, a, &[NOWHERE])]).is_err());
    // Round by outputs, and round by an output and a send.
    assert!(made(vec![feeding(a, b, &[]), feeding(b, a, &[])]).is_err());
    assert!(made(vec![empty(a, "A"), feeding(b, a, &[c]), feeding(c, b, &[])]).is_err());

    let many = |count: usize, made: fn(RackId, &str) -> Rack| {
        (1..=count as u64).map(move |number| made(rack(number), "R"))
    };
    made(many(MAX_RACKS, empty).collect()).unwrap();
    assert!(made(many(MAX_RACKS + 1, empty).collect()).is_err());
    made(many(MAX_INSTRUMENTS, playing).collect()).unwrap();
    assert!(made(many(MAX_INSTRUMENTS + 1, playing).collect()).is_err());

    // One effect identity on two strips.
    let with_delay = |name: &str| {
        let chain = vec![device(ECHO, EffectKindTag::Delay)];
        Strip::new(named(name), chain, Vec::new(), Vec::new(), 1.0, 0.0).unwrap()
    };
    let lead = Rack::new(a, with_delay("Lead"), None, StripRef::Master, Vec::new()).unwrap();
    assert!(Mixer::new(with_delay("Master"), vec![lead], Vec::new()).is_err());

    // A duck pressing on a strip that is not there.
    let duck = |target| Duck::new(PUMP, named("Pump"), HATS, target, 0.5, 100.0).unwrap();
    let ducked = |target| Mixer::new(Strip::master(), vec![empty(a, "A")], vec![duck(target)]);
    ducked(StripRef::Master).unwrap();
    ducked(StripRef::Rack(a)).unwrap();
    assert!(ducked(StripRef::Rack(NOWHERE)).is_err());
}

#[test]
fn a_rack_is_whole_in_itself_or_is_not_made() {
    let (lead, other, third) = (KICK, SNARE, BASS);
    let made = |output: StripRef, sends: &[RackId]| {
        let sends = sends.iter().map(|&to| RackSend::new(to, 0.5).unwrap());
        Rack::new(
            lead,
            Strip::named(named("Lead")),
            None,
            output,
            sends.collect(),
        )
    };
    made(StripRef::Master, &[other, third]).unwrap();
    // Into itself by its output or by a send, and two sends to one rack.
    assert!(made(StripRef::Rack(lead), &[]).is_err());
    assert!(made(StripRef::Master, &[lead]).is_err());
    assert!(made(StripRef::Master, &[other, other]).is_err());
    let too_many: Vec<RackId> = (2..=MAX_SENDS as u64 + 2).map(rack).collect();
    assert!(made(StripRef::Master, &too_many).is_err());

    let playing = playing(lead, "Lead");
    assert_eq!(
        (playing.id(), playing.name(), playing.output()),
        (lead, "Lead", StripRef::Master)
    );
    assert!(playing.instrument().is_some() && empty(other, "Bus").instrument().is_none());
}

/// The identities the things on a strip go by in these tests.
const ECHO: EffectId = id!(EffectId(7));
const SPACE: EffectId = id!(EffectId(8));
const NO_EFFECT: EffectId = id!(EffectId(99));
const WOBBLE: ModulatorId = id!(ModulatorId(1));
const NO_MODULATOR: ModulatorId = id!(ModulatorId(9));
const FIRST_LINK: LinkId = id!(LinkId(1));
const SECOND_LINK: LinkId = id!(LinkId(2));
const PUMP: DuckId = id!(DuckId(1));
const PRESS: DuckId = id!(DuckId(2));
const HATS: LaneId = id!(LaneId(40));

fn lfo(id: ModulatorId, name: &str) -> Modulator {
    Modulator::of(id, named(name), ModKindTag::Lfo)
}

#[test]
fn a_strip_is_whole_in_itself_or_is_not_made() {
    let wobble = || vec![lfo(WOBBLE, "Wobble")];
    let pan = ModTarget::Strip {
        param: StripParam::Pan,
    };
    let feedback = ModTarget::Effect {
        device: ECHO,
        param: EffectParam::Feedback,
    };
    let threshold = ModTarget::Effect {
        device: ECHO,
        param: EffectParam::Threshold,
    };
    let link = |id, target| ModLink::new(id, WOBBLE, target, 0.25).unwrap();
    let made =
        |chain, modulators, links| Strip::new(named("Lead"), chain, modulators, links, 1.0, 0.0);
    let delay = || vec![device(ECHO, EffectKindTag::Delay)];
    let both = vec![link(FIRST_LINK, pan), link(SECOND_LINK, feedback)];

    made(delay(), wobble(), both).unwrap();
    // A link from a modulator that is not there, to an effect that is not there, to a
    // parameter the effect does not have, and twice to one parameter.
    assert!(made(delay(), Vec::new(), vec![link(FIRST_LINK, pan)]).is_err());
    assert!(made(Vec::new(), wobble(), vec![link(FIRST_LINK, feedback)]).is_err());
    assert!(made(delay(), wobble(), vec![link(FIRST_LINK, threshold)]).is_err());
    let twice = vec![link(FIRST_LINK, pan), link(SECOND_LINK, pan)];
    assert!(made(delay(), wobble(), twice).is_err());
    let one_identity = vec![link(FIRST_LINK, pan), link(FIRST_LINK, feedback)];
    assert!(made(delay(), wobble(), one_identity).is_err());

    let chain = |count: usize| {
        let devices = (1..=count as u64).map(|number| EffectId::new(number).unwrap());
        devices.map(|id| device(id, EffectKindTag::Delay)).collect()
    };
    made(chain(MAX_CHAIN_EFFECTS), Vec::new(), Vec::new()).unwrap();
    assert!(made(chain(MAX_CHAIN_EFFECTS + 1), Vec::new(), Vec::new()).is_err());

    let bare = |gain, pan| Strip::new(named("Lead"), Vec::new(), Vec::new(), Vec::new(), gain, pan);
    for bad in [-1.01, 1.01, f32::NAN, f32::INFINITY] {
        assert!(bare(1.0, bad).is_err());
    }
    assert!(bare(-0.1, 0.0).is_err());

    // A link may move a send only where its rack holds that send. The master holds none.
    let to_send = vec![link(FIRST_LINK, ModTarget::Send { target: VERB })];
    let sending = Strip::new(named("Lead"), Vec::new(), wobble(), to_send, 1.0, 0.0).unwrap();
    let held = vec![RackSend::new(VERB, 0.5).unwrap()];
    Rack::new(KICK, sending.clone(), None, StripRef::Master, held).unwrap();
    assert!(Rack::new(KICK, sending.clone(), None, StripRef::Master, Vec::new()).is_err());
    assert!(Mixer::new(sending, Vec::new(), Vec::new()).is_err());
}

#[test]
fn what_a_rack_is_called_follows_from_what_feeds_it() {
    let mut mixer = song();
    let fed = |mixer: &Mixer, id| mixer.fed_by(id).unwrap();
    let by = |instrument, outputs, sends| FedBy {
        instrument,
        outputs,
        sends,
    };
    assert_eq!(fed(&mixer, KICK), by(true, 0, 0));
    assert_eq!(fed(&mixer, DRUMS), by(false, 2, 0));
    assert_eq!(fed(&mixer, VERB), by(false, 0, 2));
    assert_eq!(mixer.fed_by(NOWHERE), None);
    assert_eq!(mixer.members(StripRef::Rack(DRUMS)), vec![KICK, SNARE]);
    assert_eq!(mixer.members(StripRef::Master), vec![BASS, DRUMS, VERB]);
    assert_eq!(mixer.send_columns(), vec![VERB]);

    // The drum bus takes a send and the bass plays through it, and it is still the
    // rack it was: nothing was converted.
    mixer.set_param(send(BASS, DRUMS), 0.2).unwrap();
    assert_eq!(fed(&mixer, DRUMS), by(false, 2, 1));
    assert_eq!(mixer.send_columns(), vec![DRUMS, VERB]);
    // A rack with an instrument takes what is sent to it as well.
    mixer.set_param(send(KICK, BASS), 0.2).unwrap();
    assert_eq!(fed(&mixer, BASS), by(true, 0, 1));
}

#[test]
fn nothing_may_feed_what_feeds_it_by_output_or_by_send() {
    let mut mixer = song();
    // Round by outputs, round by a send, round by one of each, and to itself.
    assert!(mixer.set_output(DRUMS, StripRef::Rack(KICK)).is_err());
    assert!(mixer.set_output(VERB, StripRef::Rack(SNARE)).is_err());
    assert!(mixer.set_output(KICK, StripRef::Rack(KICK)).is_err());
    assert!(mixer.set_output(KICK, StripRef::Rack(NOWHERE)).is_err());
    assert!(mixer.set_output(NOWHERE, StripRef::Master).is_err());
    for (from, to) in [
        (VERB, SNARE),
        (DRUMS, KICK),
        (KICK, KICK),
        (KICK, NOWHERE),
        (NOWHERE, KICK),
    ] {
        assert_eq!(mixer.param(send(from, to)), None);
        assert_eq!(
            mixer.set_param(send(from, to), 0.2),
            Err(ParamError::Absent)
        );
    }
    assert_eq!(mixer, song());

    // What is offered is what is accepted, for every pair of racks.
    let ids: Vec<RackId> = mixer.racks().iter().map(Rack::id).collect();
    for &from in &ids {
        let offered = mixer.may_feed_any(from);
        for &to in &ids {
            let routed = mixer.clone().set_output(from, StripRef::Rack(to)).is_ok();
            let sent = mixer.clone().set_param(send(from, to), 0.1).is_ok();
            assert_eq!(routed, offered.contains(&to), "{from} to {to}");
            assert_eq!(sent, offered.contains(&to), "{from} to {to}");
        }
        assert!(mixer.clone().set_output(from, StripRef::Master).is_ok());
    }
}

#[test]
fn every_rack_sounds_after_what_feeds_it() {
    let mut mixer = song();
    // The drums' reverb through the drum bus and whatever sits on it.
    mixer.set_output(VERB, StripRef::Rack(DRUMS)).unwrap();
    assert!(mixer.reaches(SNARE, DRUMS) && mixer.reaches(VERB, DRUMS));
    assert!(!mixer.reaches(DRUMS, VERB));
    let order = mixer.order();
    assert_eq!(order.len(), mixer.racks().len());
    let place = |id| order.iter().position(|&at| at == id).unwrap();
    for rack in mixer.racks() {
        for fed in mixer.may_feed_any(rack.id()) {
            let (output, sends) = (rack.output(), rack.send(fed));
            if output == StripRef::Rack(fed) || sends.is_some() {
                assert!(place(rack.id()) < place(fed), "{} before {fed}", rack.id());
            }
        }
    }
    assert!(place(SNARE) < place(VERB) && place(VERB) < place(DRUMS));
}

const LEAD_RACK: RackId = id!(RackId(1));
const ROOM: RackId = id!(RackId(2));
const LEAD: StripRef = StripRef::Rack(LEAD_RACK);

/// A lead with a delay, a modulator and a link, and a reverb beside it.
fn patched_mixer() -> Mixer {
    let racks = vec![playing(LEAD_RACK, "Lead"), empty(ROOM, "Verb")];
    let mut mixer = Mixer::new(Strip::master(), racks, Vec::new()).unwrap();
    let echo = device(ECHO, EffectKindTag::Delay);
    mixer.add_effect(LEAD, echo, None).unwrap();
    mixer.add_modulator(LEAD, lfo(WOBBLE, "Wobble")).unwrap();
    let pan = ModTarget::Strip {
        param: StripParam::Pan,
    };
    let link = ModLink::new(FIRST_LINK, WOBBLE, pan, 0.25).unwrap();
    mixer.add_link(LEAD, link).unwrap();
    mixer
}

#[test]
fn a_mixer_answers_for_every_parameter_on_it_and_for_no_other() {
    let grooves = GrooveBank::empty();
    let mut mixer = patched_mixer();
    let here = [
        MixerParam::Strip {
            strip: StripRef::Master,
            param: StripParam::Gain,
        },
        MixerParam::Strip {
            strip: LEAD,
            param: StripParam::Pan,
        },
        send(LEAD_RACK, ROOM),
        // One kind of rack: the reverb may send to the lead as the lead may to it,
        // until one of them does.
        send(ROOM, LEAD_RACK),
        MixerParam::Effect {
            device: ECHO,
            param: EffectParam::Feedback,
        },
        MixerParam::Modulator {
            strip: LEAD,
            modulator: WOBBLE,
            param: ModuleParam::LfoRate,
        },
        MixerParam::ModLink {
            strip: LEAD,
            link: FIRST_LINK,
        },
    ];
    for param in here {
        let label = param.label();
        let mut mixer = mixer.clone();
        let spec = mixer.spec(param, &grooves).expect(&label);
        assert!(spec.check(mixer.param(param).unwrap()).is_ok(), "{label}");
        let top = spec.span().high;
        // What the mixer says it would take is what it takes.
        for value in [top, spec.span().low, top + 1.0, f32::NAN] {
            let asked = mixer.check(param, value);
            assert_eq!(
                asked,
                mixer.clone().set_param(param, value),
                "{label} {value}"
            );
            assert_eq!(asked.is_ok(), spec.check(value).is_ok(), "{label} {value}");
        }
        mixer.set_param(param, top).expect(&label);
        assert_eq!(mixer.param(param), Some(top), "{label}");
        mixer.set_position(param, 0.0);
        assert_eq!(mixer.param(param), Some(spec.span().low), "{label}");
        assert_eq!(
            mixer.set_param(param, f32::NAN),
            Err(ParamError::Refused(Refusal::NotFinite)),
            "{label}"
        );
        assert_eq!(mixer.param(param), Some(spec.span().low), "{label}");
    }

    let nowhere = [
        MixerParam::Strip {
            strip: StripRef::Rack(NOWHERE),
            param: StripParam::Gain,
        },
        send(LEAD_RACK, LEAD_RACK),
        send(LEAD_RACK, NOWHERE),
        send(NOWHERE, LEAD_RACK),
        MixerParam::Effect {
            device: NO_EFFECT,
            param: EffectParam::Feedback,
        },
        // A delay has no threshold, and an LFO has no cutoff.
        MixerParam::Effect {
            device: ECHO,
            param: EffectParam::Threshold,
        },
        MixerParam::Modulator {
            strip: LEAD,
            modulator: WOBBLE,
            param: ModuleParam::Cutoff,
        },
        MixerParam::Modulator {
            strip: LEAD,
            modulator: NO_MODULATOR,
            param: ModuleParam::LfoRate,
        },
        MixerParam::ModLink {
            strip: StripRef::Master,
            link: FIRST_LINK,
        },
    ];
    let before = mixer.clone();
    for param in nowhere {
        let label = param.label();
        assert!(mixer.spec(param, &grooves).is_none(), "{label}");
        assert_eq!(mixer.param(param), None, "{label}");
        assert!(!mixer.contains(param) && !mixer.drivable(param), "{label}");
        assert_eq!(mixer.check(param, 0.0), Err(ParamError::Absent), "{label}");
        assert_eq!(
            mixer.set_param(param, 0.0),
            Err(ParamError::Absent),
            "{label}"
        );
        mixer.set_position(param, 1.0);
    }
    assert_eq!(mixer, before);
}

#[test]
fn a_send_is_silent_until_a_value_raises_it() {
    let mut mixer = patched_mixer();
    let raised = |mixer: &Mixer| mixer.rack(LEAD_RACK).unwrap().sends().len();
    assert_eq!(
        (mixer.param(send(LEAD_RACK, ROOM)), raised(&mixer)),
        (Some(0.0), 0)
    );
    assert!(mixer.contains(send(LEAD_RACK, ROOM)) && !mixer.drivable(send(LEAD_RACK, ROOM)));

    // Nothing is made while the song plays, and nothing by a refused value.
    mixer.set_position(send(LEAD_RACK, ROOM), 1.0);
    assert!(matches!(
        mixer.set_param(send(LEAD_RACK, ROOM), 2.0),
        Err(ParamError::Refused(Refusal::OutOfRange(_)))
    ));
    assert_eq!(
        (mixer.param(send(LEAD_RACK, ROOM)), raised(&mixer)),
        (Some(0.0), 0)
    );

    mixer.set_param(send(LEAD_RACK, ROOM), 0.4).unwrap();
    assert_eq!(
        (mixer.param(send(LEAD_RACK, ROOM)), raised(&mixer)),
        (Some(0.4), 1)
    );
    assert!(mixer.drivable(send(LEAD_RACK, ROOM)));
    mixer.set_position(send(LEAD_RACK, ROOM), 1.0);
    assert_eq!(
        (mixer.param(send(LEAD_RACK, ROOM)), raised(&mixer)),
        (Some(1.0), 1)
    );
    // The lead now feeds the reverb, so the reverb may not send back.
    assert_eq!(mixer.param(send(ROOM, LEAD_RACK)), None);

    mixer.remove_send(LEAD_RACK, ROOM).unwrap();
    assert_eq!(
        (mixer.param(send(LEAD_RACK, ROOM)), raised(&mixer)),
        (Some(0.0), 0)
    );
    assert!(mixer.remove_send(LEAD_RACK, ROOM).is_err());
}

#[test]
fn a_rack_has_room_for_so_many_sends_and_no_more() {
    let first = rack(1);
    let racks = (1..=MAX_SENDS as u64 + 2).map(|number| empty(rack(number), "R"));
    let mut mixer = Mixer::new(Strip::master(), racks.collect(), Vec::new()).unwrap();
    for target in 2..=MAX_SENDS as u64 + 1 {
        mixer.set_param(send(first, rack(target)), 0.5).unwrap();
    }
    let last = send(first, rack(MAX_SENDS as u64 + 2));
    assert_eq!(mixer.param(last), None);
    assert_eq!(mixer.set_param(last, 0.5), Err(ParamError::Absent));
    // A send it already holds is still its to set.
    mixer.set_param(send(first, rack(2)), 0.25).unwrap();
    mixer.remove_send(first, rack(2)).unwrap();
    mixer.set_param(last, 0.5).unwrap();
}

#[test]
fn automation_is_checked_against_what_the_mixer_holds() {
    let mut mixer = patched_mixer();
    let lane = |target: CompiledMixerTarget| MixerAutomation {
        target,
        mode: ValueMode::Hold,
        points: vec![MixerBreakpoint {
            step: 0,
            value: 0.5,
        }],
    };
    let pan = MixerParam::Strip {
        strip: LEAD,
        param: StripParam::Pan,
    };
    let threshold = MixerParam::Effect {
        device: ECHO,
        param: EffectParam::Threshold,
    };
    let shape = |strip| CompiledMixerTarget::GainScale { strip };
    mixer.check_automations(&[lane(pan.into())], 16).unwrap();
    mixer.check_automations(&[lane(shape(LEAD))], 16).unwrap();
    assert!(mixer
        .check_automations(&[lane(shape(StripRef::Rack(NOWHERE)))], 16)
        .is_err());
    assert!(mixer
        .check_automations(&[lane(threshold.into())], 16)
        .is_err());
    assert!(mixer
        .check_automations(&[lane(pan.into()), lane(pan.into())], 16)
        .is_err());

    // A send has to have been raised before automation may move it.
    assert!(mixer
        .check_automations(&[lane(send(LEAD_RACK, ROOM).into())], 16)
        .is_err());
    mixer.set_param(send(LEAD_RACK, ROOM), 0.2).unwrap();
    mixer
        .check_automations(&[lane(send(LEAD_RACK, ROOM).into())], 16)
        .unwrap();
}

#[test]
fn removing_a_rack_mends_what_fed_it() {
    let mut mixer = song();
    let stem = empty(STEM, "Stem");
    mixer.add_rack(stem).unwrap();
    mixer.set_output(DRUMS, StripRef::Rack(STEM)).unwrap();
    let duck = |id, target| Duck::new(id, named("Pump"), HATS, target, 0.5, 100.0).unwrap();
    mixer.put_duck(duck(PUMP, StripRef::Rack(DRUMS))).unwrap();
    mixer.put_duck(duck(PRESS, StripRef::Rack(BASS))).unwrap();
    // The snare's send to the reverb is moved by a modulator on the snare.
    let snare = StripRef::Rack(SNARE);
    let swell = Modulator::of(WOBBLE, named("Swell"), ModKindTag::Env);
    mixer.add_modulator(snare, swell).unwrap();
    let to_verb = ModTarget::Send { target: VERB };
    mixer
        .add_link(
            snare,
            ModLink::new(FIRST_LINK, WOBBLE, to_verb, 0.5).unwrap(),
        )
        .unwrap();

    // The drums go where their bus went, and the duck on the bus goes with it.
    let removed = mixer.remove_rack(DRUMS).unwrap();
    assert_eq!(removed.name(), "Drums");
    assert_eq!(mixer.rack(KICK).unwrap().output(), StripRef::Rack(STEM));
    assert_eq!(mixer.members(StripRef::Rack(STEM)), vec![KICK, SNARE]);
    assert_eq!(mixer.ducks().len(), 1);
    assert!(mixer.duck(PRESS).is_some() && mixer.remove_rack(DRUMS).is_err());

    // Sends to the reverb end with it, and so does the link that moved one.
    mixer.remove_rack(VERB).unwrap();
    assert!(mixer.send_columns().is_empty());
    assert!(mixer.rack(SNARE).unwrap().sends().is_empty());
    assert!(mixer.strip(snare).unwrap().links().is_empty());
    assert_eq!(mixer.strip(snare).unwrap().modulators().len(), 1);
}

#[test]
fn a_change_that_would_leave_the_mixer_broken_is_not_made() {
    let mut mixer = patched_mixer();
    let before = mixer.clone();
    // An effect identity that is taken, a chain that is full, a slot past the end.
    assert!(mixer
        .add_effect(StripRef::Master, device(ECHO, EffectKindTag::Reverb), None)
        .is_err());
    assert!(mixer
        .add_effect(LEAD, device(SPACE, EffectKindTag::Reverb), Some(5))
        .is_err());
    assert!(mixer
        .add_effect(
            StripRef::Rack(NOWHERE),
            device(SPACE, EffectKindTag::Reverb),
            None
        )
        .is_err());
    // A modulator identity that is taken, and links that run from or to nothing.
    assert!(mixer.add_modulator(LEAD, lfo(WOBBLE, "Again")).is_err());
    let link = |id, from, target| ModLink::new(id, from, target, 0.1).unwrap();
    let gain = ModTarget::Strip {
        param: StripParam::Gain,
    };
    assert!(mixer
        .add_link(LEAD, link(SECOND_LINK, NO_MODULATOR, gain))
        .is_err());
    assert!(mixer
        .add_link(
            LEAD,
            link(SECOND_LINK, WOBBLE, ModTarget::Send { target: ROOM })
        )
        .is_err());
    assert!(mixer
        .add_link(StripRef::Master, link(FIRST_LINK, WOBBLE, gain))
        .is_err());
    // A rack that is here already, a duck on nothing, an effect that cannot change kind.
    assert!(mixer.add_rack(empty(ROOM, "Again")).is_err());
    let duck = Duck::new(
        PUMP,
        named("Pump"),
        HATS,
        StripRef::Rack(NOWHERE),
        0.5,
        100.0,
    )
    .unwrap();
    assert!(mixer.put_duck(duck).is_err());
    let reverb = *device(SPACE, EffectKindTag::Reverb).kind();
    assert!(mixer.replace_effect_settings(ECHO, reverb).is_err());
    assert_eq!(mixer, before);

    // The seventeenth instrument is one too many.
    let racks = (1..=MAX_INSTRUMENTS as u64).map(|number| playing(rack(number), "R"));
    let extra = rack(MAX_INSTRUMENTS as u64 + 1);
    let racks = racks.chain([empty(extra, "Extra")]).collect();
    let mut full = Mixer::new(Strip::master(), racks, Vec::new()).unwrap();
    let patch = Some(Instrument::demo_bass());
    assert!(full.set_instrument(extra, patch.clone()).is_err());
    assert!(full.set_instrument(rack(1), None).unwrap().is_some());
    assert_eq!(full.set_instrument(extra, patch).unwrap(), None);
}

#[test]
fn what_is_on_a_strip_is_put_there_and_taken_away_through_the_mixer() {
    let mut mixer = patched_mixer();
    let master = StripRef::Master;
    mixer
        .add_effect(LEAD, device(SPACE, EffectKindTag::Reverb), Some(0))
        .unwrap();
    let chain = |mixer: &Mixer, strip| -> Vec<EffectId> {
        let chain = mixer.strip(strip).unwrap().chain();
        chain.iter().map(EffectDevice::id).collect()
    };
    assert_eq!(chain(&mixer, LEAD), vec![SPACE, ECHO]);
    assert_eq!(mixer.effect(ECHO).map(|(strip, _)| strip), Some(LEAD));

    // A link moves the delay's feedback. Moving the delay to the master ends it.
    let feedback = ModTarget::Effect {
        device: ECHO,
        param: EffectParam::Feedback,
    };
    let link = ModLink::new(SECOND_LINK, WOBBLE, feedback, 0.5).unwrap();
    mixer.add_link(LEAD, link).unwrap();
    mixer.move_effect(ECHO, master, None).unwrap();
    assert_eq!(
        (chain(&mixer, LEAD), chain(&mixer, master)),
        (vec![SPACE], vec![ECHO])
    );
    assert!(mixer.strip(LEAD).unwrap().link(SECOND_LINK).is_none());
    assert!(mixer.strip(LEAD).unwrap().link(FIRST_LINK).is_some());

    mixer.rename_effect(ECHO, named("Echo")).unwrap();
    mixer.set_effect_bypassed(ECHO, true).unwrap();
    let echo = mixer.effect(ECHO).unwrap().1;
    assert_eq!((echo.name(), echo.bypassed()), ("Echo", true));
    assert_eq!(mixer.remove_effect(ECHO).unwrap().name(), "Echo");
    assert!(mixer.remove_effect(ECHO).is_err() && mixer.effect(ECHO).is_none());

    // Taking a modulator away ends the links that ran from it.
    mixer.rename_modulator(LEAD, WOBBLE, named("Sway")).unwrap();
    mixer.set_modulator_bypassed(LEAD, WOBBLE, true).unwrap();
    mixer
        .set_modulator_trigger(LEAD, WOBBLE, Some(HATS))
        .unwrap();
    let sway = mixer.strip(LEAD).unwrap().modulator(WOBBLE).unwrap();
    assert_eq!(
        (sway.name(), sway.bypassed(), sway.trigger_lane()),
        ("Sway", true, Some(HATS))
    );
    let lead = mixer.strip(LEAD).unwrap();
    assert_eq!(lead.next_modulator_id(), ModulatorId::new(2));
    assert_eq!(lead.next_link_id(), Some(SECOND_LINK));
    mixer.remove_modulator(LEAD, WOBBLE).unwrap();
    assert!(mixer.strip(LEAD).unwrap().links().is_empty());
    assert!(mixer.remove_link(LEAD, FIRST_LINK).is_err());

    mixer.rename(master, named("Main")).unwrap();
    mixer.rename(LEAD, named("Solo")).unwrap();
    assert_eq!(
        (mixer.master().name(), mixer.rack(LEAD_RACK).unwrap().name()),
        ("Main", "Solo")
    );
}

#[test]
fn a_lane_that_is_gone_drives_nothing() {
    let mut mixer = patched_mixer();
    let duck = |id, lane| Duck::new(id, named("Pump"), lane, LEAD, 0.5, 100.0).unwrap();
    let (snares, toms) = (id!(LaneId(41)), id!(LaneId(42)));
    mixer.put_duck(duck(PUMP, HATS)).unwrap();
    mixer.put_duck(duck(PRESS, snares)).unwrap();
    mixer.put_duck(duck(PRESS, toms)).unwrap();
    assert_eq!(mixer.ducks().len(), 2);
    mixer
        .set_modulator_trigger(LEAD, WOBBLE, Some(HATS))
        .unwrap();

    mixer.forget_lane(HATS);
    assert_eq!(mixer.ducks().len(), 1);
    assert_eq!(mixer.duck(PRESS).unwrap().source_lane(), toms);
    let wobble = mixer.strip(LEAD).unwrap().modulator(WOBBLE).unwrap();
    assert_eq!(wobble.trigger_lane(), None);
    assert!(mixer.remove_duck(PRESS).is_ok() && mixer.remove_duck(PRESS).is_err());
}

#[test]
fn the_master_is_muted_as_a_rack_is_and_only_a_rack_is_soloed() {
    let mut flags = LiveFlags::default();
    flags.set_strip_muted(StripRef::Master, true);
    flags.set_strip_muted(LEAD, true);
    flags.set_rack_solo(ROOM, true);
    assert!(flags.strip_muted(StripRef::Master) && flags.strip_muted(LEAD));
    assert!(flags.rack_solo(ROOM) && !flags.rack_solo(LEAD_RACK));
    flags.set_strip_muted(StripRef::Master, false);
    flags.set_strip_muted(LEAD, false);
    flags.set_rack_solo(ROOM, false);
    assert!(flags.is_empty());
}

#[test]
fn effect_device_reports_exact_limiter_lookahead_latency() {
    let lim = device(ECHO, EffectKindTag::Limiter);
    assert_eq!(lim.latency_frames(44_100), 66);
    assert_eq!(lim.latency_frames(48_000), 72);
    assert_eq!(lim.latency_frames(96_000), 144);
    for immediate in [
        EffectKindTag::Eq,
        EffectKindTag::Compressor,
        EffectKindTag::Reverb,
    ] {
        assert_eq!(device(ECHO, immediate).latency_frames(48_000), 0);
    }
}

#[test]
fn delay_and_drive_modes_roundtrip_params_parsing_and_nudging() {
    for (i, &m) in DelayMode::ALL.iter().enumerate() {
        assert_eq!(m.to_index(), i);
        assert_eq!(DelayMode::from_index(i), m);
        assert_eq!(DelayMode::parse(m.label()), Some(m));
        assert_eq!(DelayMode::parse(&i.to_string()), Some(m));
    }
    assert_eq!(DelayMode::from_index(99), DelayMode::Stereo);
    assert_eq!(DelayMode::parse("ping_pong"), Some(DelayMode::PingPong));
    assert_eq!(DelayMode::parse("stereo"), Some(DelayMode::Stereo));
    assert_eq!(DelayMode::parse("invalid"), None);

    for (i, &m) in DriveMode::ALL.iter().enumerate() {
        assert_eq!(m.to_index(), i);
        assert_eq!(DriveMode::from_index(i), m);
        assert_eq!(DriveMode::parse(m.label()), Some(m));
        assert_eq!(DriveMode::parse(&i.to_string()), Some(m));
    }
    assert_eq!(DriveMode::from_index(99), DriveMode::Fold);
    assert_eq!(DriveMode::parse("tape"), Some(DriveMode::Tape));
    assert_eq!(DriveMode::parse("hard_clip"), Some(DriveMode::HardClip));
    assert_eq!(DriveMode::parse("fold"), Some(DriveMode::Fold));
    assert_eq!(DriveMode::parse("invalid"), None);

    assert!(EffectParam::DelayMode.spec().is_discrete());
    assert!(EffectParam::DriveMode.spec().is_discrete());
    assert!(EffectParam::FilterMode.spec().is_discrete());
    assert!(EffectParam::EnvPattern.spec().is_discrete());
    assert!(!EffectParam::Drive.spec().is_discrete());
    assert!(!EffectParam::Time.spec().is_discrete());

    for p in EffectParam::ALL {
        assert_eq!(
            EffectParam::parse(p.slug()),
            Some(p),
            "EffectParam::ALL name roundtrip failed for {p:?}"
        );
    }

    let named = |name, kind| EffectParam::parse_for_kind(name, kind);
    assert_eq!(
        named("mode", EffectKindTag::Delay),
        Some(EffectParam::DelayMode)
    );
    assert_eq!(
        named("delay_mode", EffectKindTag::Delay),
        Some(EffectParam::DelayMode)
    );
    assert_eq!(
        named("mode", EffectKindTag::Drive),
        Some(EffectParam::DriveMode)
    );
    assert_eq!(
        named("drive_mode", EffectKindTag::Drive),
        Some(EffectParam::DriveMode)
    );
    assert_eq!(
        named("mode", EffectKindTag::Filter),
        Some(EffectParam::FilterMode)
    );
    assert_eq!(named("mode", EffectKindTag::Eq), None);
    assert_eq!(named("feedback", EffectKindTag::Eq), None);

    let mut delay = device(ECHO, EffectKindTag::Delay);
    let mode = EffectParam::DelayMode.spec();
    let held = |device: &EffectDevice, param| device.kind.param(param).unwrap();
    assert_eq!(
        mode.write(held(&delay, EffectParam::DelayMode)),
        "Ping-Pong"
    );
    let next = mode.nudge(
        held(&delay, EffectParam::DelayMode),
        Direction::Up,
        Stride::Fine,
    );
    delay.kind.set_param(EffectParam::DelayMode, next).unwrap();
    assert_eq!(mode.write(held(&delay, EffectParam::DelayMode)), "Stereo");
    assert_eq!(mode.normalize(held(&delay, EffectParam::DelayMode)), 1.0);
    let typed = mode.read("ping-pong").unwrap();
    delay.kind.set_param(EffectParam::DelayMode, typed).unwrap();
    assert_eq!(mode.normalize(held(&delay, EffectParam::DelayMode)), 0.0);

    let mut drive = device(SPACE, EffectKindTag::Drive);
    let mode = EffectParam::DriveMode.spec();
    for (position, label) in [(0.5, "Hard Clip"), (1.0, "Fold")] {
        let next = mode.nudge(
            held(&drive, EffectParam::DriveMode),
            Direction::Up,
            Stride::Fine,
        );
        drive.kind.set_param(EffectParam::DriveMode, next).unwrap();
        assert_eq!(
            mode.normalize(held(&drive, EffectParam::DriveMode)),
            position
        );
        assert_eq!(mode.write(held(&drive, EffectParam::DriveMode)), label);
    }
    let typed = mode.read("hard_clip").unwrap();
    drive.kind.set_param(EffectParam::DriveMode, typed).unwrap();
    assert_eq!(
        held(&drive, EffectParam::DriveMode),
        DriveMode::HardClip.to_index() as f32
    );

    assert_eq!(
        delay.kind.set_param(EffectParam::DriveMode, 1.0),
        Err(ParamError::Absent)
    );
    assert_eq!(
        drive.kind.set_param(EffectParam::DelayMode, 1.0),
        Err(ParamError::Absent)
    );
}

#[test]
fn mixer_choice_enums_and_effect_kind_tag_dispatch_roundtrip() {
    for &tag in EffectKindTag::ALL {
        let dev = device(ECHO, tag);
        assert_eq!(dev.kind.tag(), tag);
        assert_eq!(dev.kind.label(), tag.label());
        assert_eq!(dev.kind.short_tag(), tag.short_tag());
        assert_eq!(dev.kind.params(), tag.params());
        assert_eq!(EffectKindTag::parse(tag.slug()), Some(tag));
    }
    for (short, kind) in [
        ("comp", EffectKindTag::Compressor),
        ("sat", EffectKindTag::Drive),
        ("lim", EffectKindTag::Limiter),
    ] {
        assert_eq!(EffectKindTag::parse(short), Some(kind));
    }
    assert!(StripRef::Master.is_master() && !LEAD.is_master());
    assert_eq!(StripRef::parse("master"), Some(StripRef::Master));
    assert_eq!(StripRef::parse("rack:7"), Some(StripRef::Rack(rack(7))));
    assert_eq!(StripRef::parse("rack:0"), None);
    assert_eq!(StripRef::Rack(rack(7)).to_string(), "rack:7");
    assert_eq!(
        (LEAD.rack(), StripRef::Master.rack()),
        (Some(LEAD_RACK), None)
    );

    fn round_cycle<T: ChoiceEnum + std::fmt::Debug>(v: T) {
        assert_eq!(v.cycle(1).cycle(-1), v);
    }
    round_cycle(DelayMode::PingPong);
    round_cycle(DriveMode::Tape);
    round_cycle(StripParam::Gain);
    round_cycle(ModKindTag::Lfo);
    round_cycle(EffectKindTag::Delay);
}

#[test]
fn a_send_a_link_and_a_duck_hold_only_values_their_specifications_accept() {
    for bad in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
        assert!(RackSend::new(VERB, bad).is_err());
    }
    let mut send = RackSend::new(VERB, 0.4).unwrap();
    assert!(send.set_amount(f32::NAN).is_err());
    assert!(send.set_amount(1.2).is_err());
    assert_eq!(send.amount(), 0.4);

    let target = ModTarget::Strip {
        param: StripParam::Gain,
    };
    for bad in [-1.01, 1.01, f32::NAN, f32::NEG_INFINITY] {
        assert!(ModLink::new(FIRST_LINK, WOBBLE, target, bad).is_err());
    }
    let mut link = ModLink::new(FIRST_LINK, WOBBLE, target, -0.5).unwrap();
    assert!(link.set_amount(2.0).is_err());
    assert_eq!(link.amount(), -0.5);

    let duck = |depth, recovery| Duck::new(PUMP, named("Pump"), HATS, LEAD, depth, recovery);
    for bad_depth in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
        assert!(duck(bad_depth, 100.0).is_err());
    }
    let recovery = DuckParam::Recovery.spec().span();
    for bad_recovery in [
        recovery.low - 1.0,
        recovery.high + 1.0,
        f32::NAN,
        f32::INFINITY,
    ] {
        assert!(duck(0.5, bad_recovery).is_err());
    }
    let mut duck = duck(0.5, 100.0).unwrap();
    assert!(duck.set_param(DuckParam::Depth, -0.2).is_err());
    assert!(duck.set_param(DuckParam::Recovery, 5.0).is_err());
    assert_eq!(duck.name(), "Pump");
    assert_eq!(duck.depth(), 0.5);
    assert_eq!(duck.recovery_ms(), 100.0);
}
