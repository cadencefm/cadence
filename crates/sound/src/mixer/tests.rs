use super::*;
use crate::control::InstrumentParam;
use crate::filter_grooves::{GrooveBank, GrooveSlot};
use crate::instrument::{self, Instrument, LfoModule, ModuleParam, RackParam};
use crate::param::{ParamError, Unfit};
use cadence_dsp::delay::{DelayMode, DelayPatch};
use cadence_dsp::saturate::DriveMode;
use cadence_id::{id, DuckId, EffectId, LaneId, LinkId, ModulatorId, RackId};
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::spec::{Direction, Refusal, Spec, Stride};

fn named(text: &str) -> MixerName {
    MixerName::new(text).unwrap()
}

/// A device of a kind with the settings the kind starts from.
fn device(id: EffectId, kind: EffectKindTag) -> EffectDevice {
    EffectDevice::of(id, named(kind.label()), kind)
}

/// A mixer is what making one of its own parts gives, and so is every rack and every
/// strip in it: nothing an operation leaves behind is something a constructor refuses.
#[track_caller]
fn whole(mixer: &Mixer) {
    let strip = |strip: &Strip| {
        let made = Strip::new(
            named(strip.name()),
            strip.chain().to_vec(),
            strip.modulators().to_vec(),
            strip.links().to_vec(),
            strip.gain(),
            strip.pan(),
        );
        assert_eq!(made.as_ref(), Ok(strip));
    };
    strip(mixer.master());
    for rack in mixer.racks() {
        strip(rack.strip());
        let made = Rack::new(
            rack.id(),
            rack.strip().clone(),
            rack.instrument().cloned(),
            rack.output(),
            rack.sends().to_vec(),
        );
        assert_eq!(made.as_ref(), Ok(rack));
    }
    let (master, racks) = (mixer.master().clone(), mixer.racks().to_vec());
    let made = Mixer::new(master, racks, mixer.ducks().to_vec());
    assert_eq!(made.as_ref(), Ok(mixer));
}

#[test]
fn each_kind_of_effect_shows_its_parameters_in_its_faceplate_order() {
    let faceplate = |kind: EffectKindTag| -> Vec<&str> {
        kind.params().iter().map(|param| param.slug()).collect()
    };
    assert_eq!(
        faceplate(EffectKindTag::Delay),
        ["delay_mode", "time", "feedback", "high_cut", "mix"]
    );
    assert_eq!(
        faceplate(EffectKindTag::Reverb),
        ["size", "decay", "damping", "predelay", "mix", "width"]
    );
    assert_eq!(
        faceplate(EffectKindTag::Eq),
        ["hpf", "low", "mid", "mid_hz", "mid_q", "high"]
    );
    assert_eq!(
        faceplate(EffectKindTag::Chorus),
        ["rate", "depth", "width", "high_cut", "mix"]
    );
    assert_eq!(
        faceplate(EffectKindTag::Drive),
        [
            "drive_mode",
            "drive",
            "asymmetry",
            "dc_block",
            "tone",
            "output",
            "mix"
        ]
    );
    assert_eq!(
        faceplate(EffectKindTag::Filter),
        [
            "filter_mode",
            "cutoff",
            "resonance",
            "drive",
            "mix",
            "env_pattern",
            "env_amount",
            "env_decay",
        ]
    );
    assert_eq!(
        faceplate(EffectKindTag::Compressor),
        ["threshold", "ratio", "attack", "release", "makeup", "mix"]
    );
    assert_eq!(
        faceplate(EffectKindTag::Limiter),
        ["ceiling", "input_drive", "release", "mix"]
    );
    assert_eq!(EffectKindTag::ALL.len(), 8);
}

#[test]
fn a_new_effect_starts_where_its_kind_rests_each_dial() {
    let grooves = GrooveBank::default();
    let rest = |kind: EffectKindTag, param: EffectParam| {
        let new = kind.default_kind();
        let dial = kind.spec(param, &grooves).unwrap();
        assert_eq!(new.param(param), Some(dial.default()), "{kind:?} {param:?}");
        dial.default()
    };
    // A delay repeats every three steps, a reverb is a quarter wet, and a drive is
    // driven a little over a third of the way.
    assert_eq!(rest(EffectKindTag::Delay, EffectParam::Time), 3.0);
    assert_eq!(rest(EffectKindTag::Reverb, EffectParam::Mix), 0.25);
    assert_eq!(rest(EffectKindTag::Drive, EffectParam::Drive), 0.35);
    // A filter follows the first slot of the bank, numbered 0.
    assert_eq!(rest(EffectKindTag::Filter, EffectParam::EnvPattern), 0.0);
    // A place that is not a number puts each where a new one has it.
    let mut delay = EffectKindTag::Delay.default_kind();
    delay.set_param(EffectParam::Time, 8.0).unwrap();
    delay.set_position(EffectParam::Time, f32::NAN);
    assert_eq!(delay.param(EffectParam::Time), Some(3.0));
}

/// A new effect of `kind` with each of `values` set through the kind's table, which
/// gives a value for every parameter the kind has, in its faceplate order.
fn set_each(kind: EffectKindTag, values: &[(EffectParam, f32)]) -> EffectKind {
    let listed: Vec<EffectParam> = values.iter().map(|&(param, _)| param).collect();
    assert_eq!(listed, kind.params(), "{kind:?}");
    let mut effect = kind.default_kind();
    for &(param, value) in values {
        assert_eq!(effect.set_param(param, value), Ok(()), "{kind:?} {param:?}");
    }
    effect
}

#[test]
fn each_parameter_of_an_effect_is_stored_in_its_own_field() {
    use cadence_dsp::biquad::EqPatch;
    use cadence_dsp::chorus::ChorusPatch;
    use cadence_dsp::dynamics::{CompressorPatch, LimiterPatch};
    use cadence_dsp::filter::{FilterMode, FilterPatch};
    use cadence_dsp::reverb::ReverbPatch;
    use cadence_dsp::saturate::DrivePatch;
    use EffectParam as P;

    let delay = [
        (P::DelayMode, 1.0),
        (P::Time, 6.0),
        (P::Feedback, 0.4),
        (P::HighCut, 8_000.0),
        (P::Mix, 0.35),
    ];
    let delay_written = DelayPatch {
        mode: DelayMode::Stereo,
        steps: 6.0,
        feedback: 0.4,
        high_cut_hz: 8_000.0,
        mix: 0.35,
    };
    assert_eq!(
        set_each(EffectKindTag::Delay, &delay),
        EffectKind::Delay(delay_written)
    );

    let reverb = [
        (P::Size, 0.6),
        (P::Decay, 3.5),
        (P::Damping, 4_000.0),
        (P::Predelay, 20.0),
        (P::Mix, 0.3),
        (P::Width, 0.7),
    ];
    let reverb_written = ReverbPatch {
        size: 0.6,
        decay_seconds: 3.5,
        damping_hz: 4_000.0,
        predelay_ms: 20.0,
        mix: 0.3,
        width: 0.7,
    };
    assert_eq!(
        set_each(EffectKindTag::Reverb, &reverb),
        EffectKind::Reverb(reverb_written)
    );

    let eq = [
        (P::Hpf, 80.0),
        (P::Low, 3.0),
        (P::Mid, -2.0),
        (P::MidFreq, 1_500.0),
        (P::MidQ, 1.2),
        (P::High, 4.5),
    ];
    let eq_written = EqPatch {
        hpf_hz: 80.0,
        low_db: 3.0,
        mid_db: -2.0,
        mid_hz: 1_500.0,
        mid_q: 1.2,
        high_db: 4.5,
    };
    assert_eq!(set_each(EffectKindTag::Eq, &eq), EffectKind::Eq(eq_written));

    let chorus = [
        (P::Rate, 0.8),
        (P::Depth, 0.3),
        (P::Width, 0.65),
        (P::HighCut, 9_000.0),
        (P::Mix, 0.55),
    ];
    let chorus_written = ChorusPatch {
        rate_hz: 0.8,
        depth: 0.3,
        width: 0.65,
        high_cut_hz: 9_000.0,
        mix: 0.55,
    };
    assert_eq!(
        set_each(EffectKindTag::Chorus, &chorus),
        EffectKind::Chorus(chorus_written)
    );

    let drive = [
        (P::DriveMode, 1.0),
        (P::Drive, 0.7),
        (P::Asymmetry, 0.2),
        (P::BlockDc, 1.0),
        (P::Tone, 4_000.0),
        (P::Output, -2.0),
        (P::Mix, 0.85),
    ];
    let drive_written = DrivePatch {
        mode: DriveMode::HardClip,
        drive: 0.7,
        asymmetry: 0.2,
        block_dc: true,
        tone_hz: 4_000.0,
        output_db: -2.0,
        mix: 0.85,
    };
    assert_eq!(
        set_each(EffectKindTag::Drive, &drive),
        EffectKind::Drive(drive_written)
    );

    let filter = [
        (P::FilterMode, 1.0),
        (P::Cutoff, 900.0),
        (P::Resonance, 0.3),
        (P::Drive, 0.15),
        (P::Mix, 0.65),
        (P::EnvPattern, 5.0),
        (P::EnvAmount, 2.0),
        (P::EnvDecay, 300.0),
    ];
    let filter_written = FilterEffect {
        patch: FilterPatch {
            mode: FilterMode::BandPass,
            cutoff_hz: 900.0,
            resonance: 0.3,
            drive: 0.15,
            mix: 0.65,
            env_amount: 2.0,
            env_decay_ms: 300.0,
        },
        env_pattern: GrooveSlot::new(5).unwrap(),
        env_node_id: None,
    };
    assert_eq!(
        set_each(EffectKindTag::Filter, &filter),
        EffectKind::Filter(filter_written)
    );

    let compressor = [
        (P::Threshold, -18.0),
        (P::Ratio, 6.0),
        (P::Attack, 5.0),
        (P::Release, 200.0),
        (P::Makeup, 3.0),
        (P::Mix, 0.7),
    ];
    let compressor_written = CompressorPatch {
        threshold_db: -18.0,
        ratio: 6.0,
        attack_ms: 5.0,
        release_ms: 200.0,
        makeup_db: 3.0,
        mix: 0.7,
    };
    assert_eq!(
        set_each(EffectKindTag::Compressor, &compressor),
        EffectKind::Compressor(compressor_written)
    );

    let limiter = [
        (P::Ceiling, -1.0),
        (P::InputDrive, 6.0),
        (P::Release, 150.0),
        (P::Mix, 0.95),
    ];
    let limiter_written = LimiterPatch {
        ceiling_db: -1.0,
        input_drive_db: 6.0,
        release_ms: 150.0,
        mix: 0.95,
    };
    assert_eq!(
        set_each(EffectKindTag::Limiter, &limiter),
        EffectKind::Limiter(limiter_written)
    );
}

#[test]
fn an_effect_holds_the_parameters_of_its_kind_and_refuses_the_rest() {
    let grooves = GrooveBank::empty();
    let mut verb = device(ECHO, EffectKindTag::Reverb);
    assert_eq!(verb.kind().params().len(), 6);
    for &param in verb.kind().params() {
        let spec = EffectKindTag::Reverb.spec(param, &grooves).unwrap();
        for position in [0.0, 0.5, 1.0] {
            verb.set_position(param, position);
            let held = verb.param(param).unwrap();
            assert!((spec.normalize(held) - position).abs() < 1e-5);
        }
    }
    let before = verb.clone();
    assert_eq!(
        verb.set_param(EffectParam::Feedback, 0.2),
        Err(ParamError::Absent)
    );
    assert_eq!(
        verb.set_param(EffectParam::Mix, f32::NAN),
        Err(ParamError::Refused(Refusal::NotFinite))
    );
    verb.set_position(EffectParam::Feedback, 0.2);
    assert_eq!(verb, before);
    assert!(EffectKindTag::Reverb
        .spec(EffectParam::Feedback, &grooves)
        .is_none());

    let decay = EffectParam::Decay.spec().read("850ms").unwrap();
    assert!((decay - 0.85).abs() < 1e-5);
    let damping = EffectParam::Damping.spec().read("4.2kHz").unwrap();
    assert!((damping - 4200.0).abs() < 0.01);
}

#[test]
fn an_effect_stays_the_kind_it_was_made_and_takes_only_settings_that_fit() {
    let mut echo = device(ECHO, EffectKindTag::Delay);
    let EffectKind::Delay(mut settings) = *echo.kind() else {
        panic!("a delay holds a delay's settings");
    };
    let reverb = *device(SPACE, EffectKindTag::Reverb).kind();
    let other = Refused::OtherKind {
        device: ECHO,
        is: EffectKindTag::Delay,
        offered: EffectKindTag::Reverb,
    };
    assert_eq!(echo.replace_settings(reverb), Err(other));

    let was = settings;
    settings.mix = 2.0;
    let loud = Unfit {
        param: EffectParam::Mix,
        refusal: Refusal::OutOfRange(EffectParam::Mix.spec().span()),
    };
    let refused = echo.replace_settings(EffectKind::Delay(settings));
    assert_eq!(refused, Err(Refused::Settings(ECHO, loud)));
    let made = EffectDevice::new(SPACE, named("Loud"), false, EffectKind::Delay(settings));
    assert_eq!(made, Err(loud));
    assert_eq!(echo, device(ECHO, EffectKindTag::Delay));

    settings.mix = 0.75;
    let replaced = echo.replace_settings(EffectKind::Delay(settings));
    assert_eq!(replaced, Ok(EffectKind::Delay(was)));
    assert_eq!(echo.param(EffectParam::Mix), Some(0.75));
    echo.rename(named("Echo"));
    echo.set_bypassed(true);
    assert_eq!(
        (echo.id(), echo.name().as_str(), echo.bypassed()),
        (ECHO, "Echo", true)
    );

    let fast = LfoModule {
        rate_hz: f32::NAN,
        ..LfoModule::default()
    };
    let made = Modulator::new(WOBBLE, named("Fast"), ModKind::Lfo(fast), false, None);
    let unfit = Unfit {
        param: ModuleParam::LfoRate,
        refusal: Refusal::NotFinite,
    };
    assert_eq!(made, Err(unfit));
    // A division a hair from one on its list is held as that one.
    let near = LfoModule {
        division_steps: 16.0_f32.next_up(),
        ..LfoModule::default()
    };
    let made = Modulator::new(WOBBLE, named("Near"), ModKind::Lfo(near), false, None);
    let division = made.map(|made| made.kind().param(ModuleParam::LfoDivision));
    assert_eq!(division, Ok(Some(16.0)));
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
    Rack::playing(id, named(name), Instrument::demo_bass())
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

/// Delays numbered from `from`, as many as `count`.
fn delays(from: u64, count: usize) -> Vec<EffectDevice> {
    let ids = (from..from + count as u64).map(|number| EffectId::new(number).unwrap());
    ids.map(|id| device(id, EffectKindTag::Delay)).collect()
}

/// A strip with these effects on it and nothing else.
fn with_chain(name: &str, chain: Vec<EffectDevice>) -> Strip {
    Strip::new(named(name), chain, Vec::new(), Vec::new(), 1.0, 0.0).unwrap()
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
    whole(&mixer);
    mixer
}

#[test]
fn a_mixer_is_whole_or_is_not_made() {
    let made = |racks: Vec<Rack>| Mixer::new(Strip::master(), racks, Vec::new());
    let refused = |racks: Vec<Rack>| made(racks).unwrap_err();
    let (a, b, c) = (KICK, SNARE, BASS);
    assert!(Mixer::default().racks().is_empty());
    assert_eq!(Mixer::default().master().name(), "Master");
    whole(&Mixer::default());
    whole(&made(vec![empty(a, "A"), feeding(b, a, &[]), feeding(c, b, &[a])]).unwrap());

    // Two racks with one identity, and a rack feeding one that is not there.
    let twice = vec![empty(a, "A"), empty(a, "B")];
    assert_eq!(refused(twice), Refused::RackTwice(a));
    let nothing = |rack| Refused::FeedsNothing {
        rack,
        target: NOWHERE,
    };
    assert_eq!(refused(vec![feeding(a, NOWHERE, &[])]), nothing(a));
    let by_send = vec![empty(a, "A"), feeding(b, a, &[NOWHERE])];
    assert_eq!(refused(by_send), nothing(b));
    // Round by outputs, and round by an output and a send.
    let round = |rack, target| Refused::ComesBackRound { rack, target };
    let by_outputs = vec![feeding(a, b, &[]), feeding(b, a, &[])];
    assert_eq!(refused(by_outputs), round(a, b));
    let by_both = vec![empty(a, "A"), feeding(b, a, &[c]), feeding(c, b, &[])];
    assert_eq!(refused(by_both), round(b, c));

    let many = |count: usize, made: fn(RackId, &str) -> Rack| {
        (1..=count as u64).map(move |number| made(rack(number), "R"))
    };
    made(many(MAX_RACKS, empty).collect()).unwrap();
    let racks = many(MAX_RACKS + 1, empty).collect();
    assert_eq!(refused(racks), Refused::Full(Limit::Racks));
    made(many(MAX_INSTRUMENTS, playing).collect()).unwrap();
    let instruments = many(MAX_INSTRUMENTS + 1, playing).collect();
    assert_eq!(refused(instruments), Refused::Full(Limit::Instruments));

    // One effect identity on two strips.
    let lead = with_chain("Lead", delays(7, 1));
    let lead = Rack::new(a, lead, None, StripRef::Master, Vec::new()).unwrap();
    let master = with_chain("Master", delays(7, 1));
    let made_twice = Mixer::new(master, vec![lead], Vec::new());
    assert_eq!(made_twice.unwrap_err(), Refused::EffectTwice(ECHO));

    // As many effects as the strips may hold between them, and one more on the master.
    let strips = MAX_EFFECT_DEVICES / MAX_CHAIN_EFFECTS;
    let loaded = || {
        let racks = (0..strips as u64).map(|at| {
            let chain = delays(1 + at * MAX_CHAIN_EFFECTS as u64, MAX_CHAIN_EFFECTS);
            let strip = with_chain("Loaded", chain);
            Rack::new(rack(at + 1), strip, None, StripRef::Master, Vec::new()).unwrap()
        });
        racks.collect::<Vec<Rack>>()
    };
    whole(&Mixer::new(Strip::master(), loaded(), Vec::new()).unwrap());
    let one_more = with_chain("Master", delays(MAX_EFFECT_DEVICES as u64 + 1, 1));
    let over = Mixer::new(one_more, loaded(), Vec::new());
    assert_eq!(over.unwrap_err(), Refused::Full(Limit::Effects));

    // A duck pressing on a strip that is not there, two ducks with one identity, and
    // one duck too many.
    let duck = |id, target| Duck::new(id, named("Pump"), HATS, target, 0.5, 100.0).unwrap();
    let ducked = |ducks: Vec<Duck>| Mixer::new(Strip::master(), vec![empty(a, "A")], ducks);
    let both = vec![duck(PUMP, StripRef::Master), duck(PRESS, StripRef::Rack(a))];
    whole(&ducked(both).unwrap());
    let on_nothing = Refused::DuckOnNothing {
        duck: PUMP,
        rack: NOWHERE,
    };
    let pressed = ducked(vec![duck(PUMP, StripRef::Rack(NOWHERE))]);
    assert_eq!(pressed.unwrap_err(), on_nothing);
    let twice = vec![duck(PUMP, StripRef::Master), duck(PUMP, StripRef::Rack(a))];
    assert_eq!(ducked(twice).unwrap_err(), Refused::DuckTwice(PUMP));
    let ducks = |count: usize| {
        let ids = (1..=count as u64).map(|number| DuckId::new(number).unwrap());
        ids.map(|id| duck(id, StripRef::Master))
            .collect::<Vec<Duck>>()
    };
    ducked(ducks(MAX_DUCKS)).unwrap();
    let over = ducked(ducks(MAX_DUCKS + 1));
    assert_eq!(over.unwrap_err(), Refused::Full(Limit::Ducks));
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
    let round = Refused::ComesBackRound {
        rack: lead,
        target: lead,
    };
    assert_eq!(made(StripRef::Rack(lead), &[]).unwrap_err(), round);
    assert_eq!(made(StripRef::Master, &[lead]).unwrap_err(), round);
    let twice = Refused::SendTwice {
        rack: lead,
        target: other,
    };
    assert_eq!(made(StripRef::Master, &[other, other]).unwrap_err(), twice);
    let too_many: Vec<RackId> = (2..=MAX_SENDS as u64 + 2).map(rack).collect();
    let full = Refused::Full(Limit::Sends);
    assert_eq!(made(StripRef::Master, &too_many).unwrap_err(), full);

    let playing = playing(lead, "Lead");
    assert_eq!(
        (playing.id(), playing.name().as_str(), playing.output()),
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
    let refused = |chain, modulators, links| made(chain, modulators, links).unwrap_err();
    let delay = || vec![device(ECHO, EffectKindTag::Delay)];
    let both = vec![link(FIRST_LINK, pan), link(SECOND_LINK, feedback)];

    made(delay(), wobble(), both).unwrap();
    // A link from a modulator that is not there, to an effect that is not there, to a
    // parameter the effect does not have, and twice to one parameter.
    let from_nothing = Refused::LinkFromNothing {
        link: FIRST_LINK,
        modulator: WOBBLE,
    };
    let unmoved = vec![link(FIRST_LINK, pan)];
    assert_eq!(refused(delay(), Vec::new(), unmoved), from_nothing);
    let nothing = |target| Refused::LinkMovesNothing {
        link: FIRST_LINK,
        target,
    };
    let to_feedback = vec![link(FIRST_LINK, feedback)];
    assert_eq!(
        refused(Vec::new(), wobble(), to_feedback),
        nothing(feedback)
    );
    let to_threshold = vec![link(FIRST_LINK, threshold)];
    assert_eq!(refused(delay(), wobble(), to_threshold), nothing(threshold));
    let twice = vec![link(FIRST_LINK, pan), link(SECOND_LINK, pan)];
    let moved_twice = Refused::MovedTwice {
        link: SECOND_LINK,
        with: FIRST_LINK,
    };
    assert_eq!(refused(delay(), wobble(), twice), moved_twice);
    let one_identity = vec![link(FIRST_LINK, pan), link(FIRST_LINK, feedback)];
    let link_twice = Refused::LinkTwice(FIRST_LINK);
    assert_eq!(refused(delay(), wobble(), one_identity), link_twice);
    // Two effects with one identity, and two modulators.
    let echoes = vec![
        device(ECHO, EffectKindTag::Delay),
        device(ECHO, EffectKindTag::Reverb),
    ];
    let effect_twice = Refused::EffectTwice(ECHO);
    assert_eq!(refused(echoes, Vec::new(), Vec::new()), effect_twice);
    let wobbles = vec![lfo(WOBBLE, "One"), lfo(WOBBLE, "Two")];
    let modulator_twice = Refused::ModulatorTwice(WOBBLE);
    assert_eq!(refused(Vec::new(), wobbles, Vec::new()), modulator_twice);

    // As many effects, modulators and links as a strip holds, and one more of each.
    made(delays(1, MAX_CHAIN_EFFECTS), Vec::new(), Vec::new()).unwrap();
    let chain = delays(1, MAX_CHAIN_EFFECTS + 1);
    let full = Refused::Full(Limit::ChainEffects);
    assert_eq!(refused(chain, Vec::new(), Vec::new()), full);
    let lfos = |count: usize| {
        let ids = (1..=count as u16).map(|number| ModulatorId::new(number).unwrap());
        ids.map(|id| lfo(id, "M")).collect::<Vec<Modulator>>()
    };
    made(Vec::new(), lfos(MAX_MODULATORS), Vec::new()).unwrap();
    let full = Refused::Full(Limit::Modulators);
    assert_eq!(
        refused(Vec::new(), lfos(MAX_MODULATORS + 1), Vec::new()),
        full
    );
    // Every modulator moving the gain and the pan is as many links as there are.
    let links = || {
        let made = (0..MAX_MOD_LINKS as u16).map(|at| {
            let from = ModulatorId::new(1 + at / 2).unwrap();
            let param = [StripParam::Gain, StripParam::Pan][(at % 2) as usize];
            let target = ModTarget::Strip { param };
            ModLink::new(LinkId::new(at + 1).unwrap(), from, target, 0.1).unwrap()
        });
        made.collect::<Vec<ModLink>>()
    };
    assert_eq!(MAX_MOD_LINKS, MAX_MODULATORS * StripParam::ALL.len());
    made(delay(), lfos(MAX_MODULATORS), links()).unwrap();
    let last = LinkId::new(MAX_MOD_LINKS as u16 + 1).unwrap();
    let over = links().into_iter().chain([link(last, feedback)]).collect();
    let full = Refused::Full(Limit::Links);
    assert_eq!(refused(delay(), lfos(MAX_MODULATORS), over), full);

    let bare = |gain, pan| Strip::new(named("Lead"), Vec::new(), Vec::new(), Vec::new(), gain, pan);
    let unfit = |param, refusal| Refused::Strip(Unfit { param, refusal });
    let outside = |param: StripParam| Refusal::OutOfRange(param.spec().span());
    let (gain, pan) = (StripParam::Gain, StripParam::Pan);
    for (bad, refusal) in [
        (-1.01, outside(pan)),
        (1.01, outside(pan)),
        (f32::NAN, Refusal::NotFinite),
        (f32::INFINITY, Refusal::NotFinite),
    ] {
        assert_eq!(bare(1.0, bad).unwrap_err(), unfit(pan, refusal), "{bad}");
    }
    assert_eq!(bare(-0.1, 0.0).unwrap_err(), unfit(gain, outside(gain)));

    // A link may move a send only where its rack holds that send. The master holds none.
    let to_verb = ModTarget::Send { target: VERB };
    let to_send = vec![link(FIRST_LINK, to_verb)];
    let sending = Strip::new(named("Lead"), Vec::new(), wobble(), to_send, 1.0, 0.0).unwrap();
    let held = vec![RackSend::new(VERB, 0.5).unwrap()];
    Rack::new(KICK, sending.clone(), None, StripRef::Master, held).unwrap();
    let unheld = Rack::new(KICK, sending.clone(), None, StripRef::Master, Vec::new());
    assert_eq!(unheld.unwrap_err(), nothing(to_verb));
    let on_master = Mixer::new(sending, Vec::new(), Vec::new());
    assert_eq!(on_master.unwrap_err(), nothing(to_verb));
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
    // Round by outputs, round by a send, to itself, to nothing, and from nothing.
    let round = |rack, target| Err(Refused::ComesBackRound { rack, target });
    let to = StripRef::Rack;
    assert_eq!(mixer.set_output(DRUMS, to(KICK)), round(DRUMS, KICK));
    assert_eq!(mixer.set_output(VERB, to(SNARE)), round(VERB, SNARE));
    assert_eq!(mixer.set_output(KICK, to(KICK)), round(KICK, KICK));
    let nothing = Refused::FeedsNothing {
        rack: KICK,
        target: NOWHERE,
    };
    assert_eq!(mixer.set_output(KICK, to(NOWHERE)), Err(nothing));
    let absent = Err(Refused::NoRack(NOWHERE));
    assert_eq!(mixer.set_output(NOWHERE, StripRef::Master), absent);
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
            let mut by_output = mixer.clone();
            let routed = by_output.set_output(from, StripRef::Rack(to)).is_ok();
            let mut by_send = mixer.clone();
            let sent = by_send.set_param(send(from, to), 0.1).is_ok();
            assert_eq!(routed, offered.contains(&to), "{from} to {to}");
            assert_eq!(sent, offered.contains(&to), "{from} to {to}");
            whole(&by_output);
            whole(&by_send);
        }
        assert_eq!(mixer.clone().set_output(from, StripRef::Master), Ok(()));
    }
    assert!(mixer.may_feed_any(NOWHERE).is_empty());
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
    whole(&mixer);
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
        let label = format!("{param:?}");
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
        // What is held is what the specification gives back: nought for minus nought.
        if spec.check(-0.0).is_ok() {
            mixer.set_param(param, -0.0).expect(&label);
            let held = mixer.param(param);
            assert!(held.is_some_and(f32::is_sign_positive), "{label}");
        }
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
        let label = format!("{param:?}");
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

    let ended = mixer.remove_send(LEAD_RACK, ROOM).unwrap();
    assert_eq!((ended.target(), ended.amount()), (ROOM, 1.0));
    assert_eq!(
        (mixer.param(send(LEAD_RACK, ROOM)), raised(&mixer)),
        (Some(0.0), 0)
    );
    let no_send = Refused::NoSend {
        rack: LEAD_RACK,
        target: ROOM,
    };
    assert_eq!(mixer.remove_send(LEAD_RACK, ROOM), Err(no_send));
    let no_rack = Err(Refused::NoRack(NOWHERE));
    assert_eq!(mixer.remove_send(NOWHERE, ROOM), no_rack);
    whole(&mixer);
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
    whole(&mixer);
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
    let moved = ModLink::new(FIRST_LINK, WOBBLE, to_verb, 0.5).unwrap();
    mixer.add_link(snare, moved).unwrap();
    whole(&mixer);

    // The drums go where their bus went, and the duck on the bus goes with it.
    let removed = mixer.remove_rack(DRUMS).unwrap();
    assert_eq!(removed.name(), "Drums");
    assert_eq!(mixer.rack(KICK).unwrap().output(), StripRef::Rack(STEM));
    assert_eq!(mixer.members(StripRef::Rack(STEM)), vec![KICK, SNARE]);
    assert_eq!(mixer.ducks().len(), 1);
    assert!(mixer.duck(PRESS).is_some());
    assert_eq!(mixer.remove_rack(DRUMS), Err(Refused::NoRack(DRUMS)));
    whole(&mixer);

    // Sends to the reverb end with it, and so does the link that moved one.
    mixer.remove_rack(VERB).unwrap();
    assert!(mixer.send_columns().is_empty());
    assert!(mixer.rack(SNARE).unwrap().sends().is_empty());
    assert!(mixer.strip(snare).unwrap().links().is_empty());
    assert_eq!(mixer.strip(snare).unwrap().modulators().len(), 1);
    whole(&mixer);

    // Everything can go, in any order, and what is left is whole.
    for id in [STEM, KICK, BASS, SNARE] {
        mixer.remove_rack(id).unwrap();
        whole(&mixer);
    }
    assert_eq!(mixer, Mixer::default());
}

#[test]
fn a_change_that_would_leave_the_mixer_broken_is_not_made() {
    let mut mixer = patched_mixer();
    let before = mixer.clone();
    let (master, nowhere) = (StripRef::Master, StripRef::Rack(NOWHERE));
    let reverb = |id| device(id, EffectKindTag::Reverb);
    // An effect identity that is taken, a slot past the end, a strip that is not there.
    let taken = Err(Refused::EffectTwice(ECHO));
    assert_eq!(mixer.add_effect(master, reverb(ECHO), None), taken);
    let past = Err(Refused::NoSlot(5));
    assert_eq!(mixer.add_effect(LEAD, reverb(SPACE), Some(5)), past);
    let absent = Err(Refused::NoRack(NOWHERE));
    assert_eq!(mixer.add_effect(nowhere, reverb(SPACE), None), absent);
    assert_eq!(mixer.move_effect(ECHO, nowhere, None), absent);
    assert_eq!(
        mixer.move_effect(ECHO, master, Some(1)),
        Err(Refused::NoSlot(1))
    );
    assert_eq!(
        mixer.move_effect(ECHO, LEAD, Some(1)),
        Err(Refused::NoSlot(1))
    );
    let no_effect = Refused::NoEffect(NO_EFFECT);
    assert_eq!(mixer.move_effect(NO_EFFECT, master, None), Err(no_effect));
    assert_eq!(mixer.remove_effect(NO_EFFECT), Err(no_effect));
    // A modulator identity that is taken, and links that run from or to nothing.
    let again = mixer.add_modulator(LEAD, lfo(WOBBLE, "Again"));
    assert_eq!(again, Err(Refused::ModulatorTwice(WOBBLE)));
    let no_modulator = Refused::NoModulator(NO_MODULATOR);
    assert_eq!(
        mixer.remove_modulator(LEAD, NO_MODULATOR),
        Err(no_modulator)
    );
    assert_eq!(mixer.add_modulator(nowhere, lfo(WOBBLE, "Lost")), absent);
    let link = |id, from, target| ModLink::new(id, from, target, 0.1).unwrap();
    let gain = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let from_nothing = |link, modulator| Err(Refused::LinkFromNothing { link, modulator });
    let unmodulated = mixer.add_link(LEAD, link(SECOND_LINK, NO_MODULATOR, gain));
    assert_eq!(unmodulated, from_nothing(SECOND_LINK, NO_MODULATOR));
    let on_master = mixer.add_link(master, link(FIRST_LINK, WOBBLE, gain));
    assert_eq!(on_master, from_nothing(FIRST_LINK, WOBBLE));
    // A send that was never raised is not there to move, on a rack or on the master.
    let to_room = ModTarget::Send { target: ROOM };
    let unraised = Refused::LinkMovesNothing {
        link: SECOND_LINK,
        target: to_room,
    };
    let to_send = link(SECOND_LINK, WOBBLE, to_room);
    assert_eq!(mixer.add_link(LEAD, to_send), Err(unraised));
    assert_eq!(mixer.add_link(master, to_send), Err(unraised));
    assert_eq!(mixer.add_link(nowhere, to_send), absent);
    let no_link = Err(Refused::NoLink(SECOND_LINK));
    assert_eq!(mixer.remove_link(LEAD, SECOND_LINK), no_link);
    // A rack that is here already, one that feeds nothing, one whose effect is taken.
    let here = mixer.add_rack(empty(ROOM, "Again"));
    assert_eq!(here, Err(Refused::RackTwice(ROOM)));
    let lost = Refused::FeedsNothing {
        rack: STEM,
        target: NOWHERE,
    };
    assert_eq!(mixer.add_rack(feeding(STEM, NOWHERE, &[])), Err(lost));
    let echoing = with_chain("Echoing", delays(7, 1));
    let echoing = Rack::new(STEM, echoing, None, master, Vec::new()).unwrap();
    assert_eq!(mixer.add_rack(echoing), taken);
    // A duck on nothing, and a strip that is not there to name.
    let duck = Duck::new(PUMP, named("Pump"), HATS, nowhere, 0.5, 100.0).unwrap();
    // A pan of minus nought is held as nought.
    let strip = Strip::new(named("Lead"), Vec::new(), Vec::new(), Vec::new(), 1.0, -0.0);
    assert!(strip.is_ok_and(|strip| strip.pan().is_sign_positive()));
    // A depth of minus nought is held as nought, made so or set so.
    let mut held = Duck::new(PUMP, named("Pump"), HATS, nowhere, -0.0, 100.0).unwrap();
    assert!(held.param(DuckParam::Depth).is_sign_positive());
    held.set_param(DuckParam::Depth, 0.5).unwrap();
    held.set_param(DuckParam::Depth, -0.0).unwrap();
    assert!(held.param(DuckParam::Depth).is_sign_positive());
    let on_nothing = Refused::DuckOnNothing {
        duck: PUMP,
        rack: NOWHERE,
    };
    assert_eq!(mixer.put_duck(duck), Err(on_nothing));
    assert_eq!(mixer.remove_duck(PUMP), Err(Refused::NoDuck(PUMP)));
    assert_eq!(mixer.rename(nowhere, named("Lost")), absent);
    assert_eq!(
        mixer.set_instrument(NOWHERE, None),
        Err(Refused::NoRack(NOWHERE))
    );
    assert!(mixer.instrument_mut(ROOM).is_none());
    // An effect or a modulator that is not there is not changed.
    let bypassed = Edit::Effect {
        effect: NO_EFFECT,
        edit: EffectEdit::Bypass(true),
    };
    assert_eq!(mixer.apply(bypassed), Err(no_effect));
    let still = |strip, modulator| Edit::Modulator {
        strip,
        modulator,
        edit: ModulatorEdit::Bypass(true),
    };
    let unmoved = mixer.apply(still(LEAD, NO_MODULATOR));
    assert_eq!(unmoved, Err(no_modulator));
    assert_eq!(mixer.apply(still(nowhere, WOBBLE)), absent);
    assert_eq!(mixer, before);

    // A chain that is full takes no effect, new or moved, and loses none for trying.
    let mut full = patched_mixer();
    for effect in delays(20, MAX_CHAIN_EFFECTS) {
        full.add_effect(master, effect, None).unwrap();
    }
    let before = full.clone();
    let no_room = Err(Refused::Full(Limit::ChainEffects));
    assert_eq!(full.add_effect(master, reverb(SPACE), None), no_room);
    assert_eq!(full.move_effect(ECHO, master, Some(0)), no_room);
    assert_eq!(full, before);
    whole(&full);

    // The seventeenth instrument is one too many.
    let racks = (1..=MAX_INSTRUMENTS as u64).map(|number| playing(rack(number), "R"));
    let extra = rack(MAX_INSTRUMENTS as u64 + 1);
    let racks = racks.chain([empty(extra, "Extra")]).collect();
    let mut full = Mixer::new(Strip::master(), racks, Vec::new()).unwrap();
    let patch = Some(Instrument::demo_bass());
    let no_room = Err(Refused::Full(Limit::Instruments));
    assert_eq!(full.set_instrument(extra, patch.clone()), no_room);
    assert_eq!(full.add_rack(playing(NOWHERE, "More")), no_room.map(|_| ()));
    // A rack that has one may be given another.
    assert!(full
        .set_instrument(rack(2), patch.clone())
        .unwrap()
        .is_some());
    assert!(full.set_instrument(rack(1), None).unwrap().is_some());
    assert_eq!(full.set_instrument(extra, patch).unwrap(), None);
    whole(&full);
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
    assert_eq!(mixer.next_effect_id(), EffectId::new(9));
    assert_eq!(mixer.next_rack_id(), RackId::new(3));
    assert_eq!(mixer.next_duck_id(), Some(PUMP));

    // A link moves the delay's feedback. Within its own chain the delay moves and the
    // link still moves it; `slot` counts the other effects.
    let feedback = ModTarget::Effect {
        device: ECHO,
        param: EffectParam::Feedback,
    };
    let link = ModLink::new(SECOND_LINK, WOBBLE, feedback, 0.5).unwrap();
    mixer.add_link(LEAD, link).unwrap();
    mixer.move_effect(ECHO, LEAD, Some(0)).unwrap();
    assert_eq!(chain(&mixer, LEAD), vec![ECHO, SPACE]);
    mixer.move_effect(ECHO, LEAD, None).unwrap();
    assert_eq!(chain(&mixer, LEAD), vec![SPACE, ECHO]);
    assert_eq!(
        mixer.move_effect(ECHO, LEAD, Some(2)),
        Err(Refused::NoSlot(2))
    );
    assert_eq!(mixer.strip(LEAD).unwrap().link(SECOND_LINK), Some(&link));
    whole(&mixer);

    // Moved to the master, the link stays with the strip the delay left, and ends.
    mixer.move_effect(ECHO, master, None).unwrap();
    assert_eq!(
        (chain(&mixer, LEAD), chain(&mixer, master)),
        (vec![SPACE], vec![ECHO])
    );
    assert!(mixer.strip(LEAD).unwrap().link(SECOND_LINK).is_none());
    assert!(mixer.strip(LEAD).unwrap().link(FIRST_LINK).is_some());
    whole(&mixer);

    // An effect is renamed, bypassed and set through the mixer.
    let on_echo = |edit| Edit::Effect { effect: ECHO, edit };
    mixer
        .apply(on_echo(EffectEdit::Rename(named("Echo"))))
        .unwrap();
    mixer.apply(on_echo(EffectEdit::Bypass(true))).unwrap();
    let feedback = MixerParam::Effect {
        device: ECHO,
        param: EffectParam::Feedback,
    };
    mixer.set_param(feedback, 0.5).unwrap();
    let echo = mixer.effect(ECHO).unwrap().1;
    assert_eq!((echo.name().as_str(), echo.bypassed()), ("Echo", true));
    assert_eq!(echo.param(EffectParam::Feedback), Some(0.5));
    assert_eq!(mixer.remove_effect(ECHO).unwrap().name(), "Echo");
    assert_eq!(mixer.remove_effect(ECHO), Err(Refused::NoEffect(ECHO)));
    assert!(mixer.effect(ECHO).is_none());
    whole(&mixer);

    // So is a modulator. Taking it away ends the links that ran from it.
    let on_wobble = |edit| Edit::Modulator {
        strip: LEAD,
        modulator: WOBBLE,
        edit,
    };
    mixer
        .apply(on_wobble(ModulatorEdit::Rename(named("Sway"))))
        .unwrap();
    mixer.apply(on_wobble(ModulatorEdit::Bypass(true))).unwrap();
    mixer
        .apply(on_wobble(ModulatorEdit::Trigger(Some(HATS))))
        .unwrap();
    let sway = mixer.strip(LEAD).unwrap().modulator(WOBBLE).unwrap();
    assert_eq!(
        (sway.name().as_str(), sway.bypassed(), sway.trigger_lane()),
        ("Sway", true, Some(HATS))
    );
    let lead = mixer.strip(LEAD).unwrap();
    assert_eq!(lead.next_modulator_id(), ModulatorId::new(2));
    assert_eq!(lead.next_link_id(), Some(SECOND_LINK));
    assert_eq!(mixer.remove_modulator(LEAD, WOBBLE).unwrap().name(), "Sway");
    assert!(mixer.strip(LEAD).unwrap().links().is_empty());
    let no_link = Err(Refused::NoLink(FIRST_LINK));
    assert_eq!(mixer.remove_link(LEAD, FIRST_LINK), no_link);

    mixer.rename(master, named("Main")).unwrap();
    mixer.rename(LEAD, named("Solo")).unwrap();
    assert_eq!(
        (
            mixer.master().name().as_str(),
            mixer.rack(LEAD_RACK).unwrap().name().as_str()
        ),
        ("Main", "Solo")
    );
    whole(&mixer);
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
    assert_eq!(mixer.next_duck_id(), DuckId::new(3));
    let started = Edit::Modulator {
        strip: LEAD,
        modulator: WOBBLE,
        edit: ModulatorEdit::Trigger(Some(HATS)),
    };
    mixer.apply(started).unwrap();
    // Every lane the mixer names is told of, once for each naming.
    assert_eq!(mixer.lanes().collect::<Vec<_>>(), [HATS, toms, HATS]);

    mixer.forget_lane(HATS);
    assert_eq!(mixer.lanes().collect::<Vec<_>>(), [toms]);
    assert_eq!(mixer.ducks().len(), 1);
    assert_eq!(mixer.duck(PRESS).unwrap().source_lane(), toms);
    let wobble = mixer.strip(LEAD).unwrap().modulator(WOBBLE).unwrap();
    assert_eq!(wobble.trigger_lane(), None);
    assert_eq!(mixer.remove_duck(PRESS), Ok(duck(PRESS, toms)));
    assert_eq!(mixer.remove_duck(PRESS), Err(Refused::NoDuck(PRESS)));
    whole(&mixer);
}

#[test]
fn an_effect_driven_by_a_node_follows_the_node_put_in_its_place() {
    let mut mixer = patched_mixer();
    let (rhythm, curve, stage) = (id!(NodeId(1)), id!(NodeId(2)), id!(NodeId(3)));
    let (sweep, wah) = (id!(EffectId(20)), id!(EffectId(21)));
    assert_eq!(mixer.followed().count(), 0);
    for (id, strip, node) in [(sweep, LEAD, rhythm), (wah, StripRef::Master, curve)] {
        let filter = device(id, EffectKindTag::Filter);
        let EffectKind::Filter(mut settings) = *filter.kind() else {
            unreachable!("a filter was asked for");
        };
        assert_eq!(filter.follows(), None);
        settings.env_node_id = Some(node);
        mixer.add_effect(strip, filter, None).unwrap();
        let follow = Edit::Effect {
            effect: id,
            edit: EffectEdit::Settings(EffectKind::Filter(settings)),
        };
        assert_eq!(mixer.apply(follow), Ok(()));
    }
    // An effect of another kind follows nothing.
    assert!(mixer.strips().count() > 1 && mixer.effect(ECHO).unwrap().1.follows().is_none());
    assert_eq!(
        mixer.followed().collect::<Vec<_>>(),
        [(sweep, rhythm), (wah, curve)]
    );
    mixer.follow_instead(rhythm, stage);
    mixer.follow_instead(id!(NodeId(9)), curve);
    assert_eq!(
        mixer.followed().collect::<Vec<_>>(),
        [(sweep, stage), (wah, curve)]
    );
    whole(&mixer);
}

/// What is heard of the song with these racks muted and these soloed.
#[test]
fn a_mixer_lists_each_sampler_that_names_a_file_with_the_file() {
    use crate::instrument::{
        Cable, Graph, InPort, Module, ModuleKind, OutModule, SamplerModule, Zone,
    };
    use crate::sample::ModuleSampleKey;
    use cadence_id::{CableId, ModuleId, ZoneId};
    use cadence_notation::name;

    let sampler = |path: Option<&str>| {
        ModuleKind::Sampler(SamplerModule {
            path: path.map(str::to_owned),
            ..SamplerModule::default()
        })
    };
    let module = |number: u16| ModuleId::new(number).unwrap();
    let zone = |first: Option<&str>, second: Option<&str>| {
        let modules = vec![
            Module::new(module(1), name!("One"), sampler(first)),
            Module::new(module(2), name!("Two"), sampler(second)),
            Module::new(
                module(3),
                name!("Out"),
                ModuleKind::Out(OutModule::default()),
            ),
        ];
        let cable = |id: u16, from| {
            let id = CableId::new(id).unwrap();
            Cable::new(id, module(from), module(3), InPort::In, 0.5)
        };
        let graph = Graph::new(modules, vec![cable(1, 1), cable(2, 2)]).unwrap();
        Zone::new(name!("Zone"), graph)
    };
    let mut kit = Instrument::of(zone(Some("kick.wav"), None));
    let second = zone(Some("snare.wav"), Some("kick.wav"));
    kit.add_zone(ZoneId::new(2).unwrap(), second).unwrap();
    let racks = vec![
        Rack::playing(rack(1), named("Kit"), kit),
        empty(rack(2), "Bus"),
        playing(rack(3), "Lead"),
    ];
    let mixer = Mixer::new(Strip::named(named("Master")), racks, Vec::new()).unwrap();

    let sampler_key = |zone: u16, module: u16| ModuleSampleKey {
        rack: rack(1),
        zone: ZoneId::new(zone).unwrap(),
        module: ModuleId::new(module).unwrap(),
    };
    let sampled: Vec<_> = mixer.sampled().collect();
    assert_eq!(
        sampled,
        [
            (sampler_key(1, 1), "kick.wav"),
            (sampler_key(2, 1), "snare.wav"),
            (sampler_key(2, 2), "kick.wav"),
        ]
    );
}

fn heard(muted: &[RackId], soloed: &[RackId]) -> Heard {
    let mut flags = LiveFlags::default();
    for &rack in muted {
        flags.set_strip_muted(StripRef::Rack(rack), true);
    }
    for &rack in soloed {
        flags.set_rack_solo(rack, true);
    }
    song().heard(&flags)
}

/// The instruments that sound, and each place sound passes from a rack into what it
/// feeds, out of everything the song routes.
fn sounding(heard: &Heard) -> (Vec<RackId>, Vec<(RackId, StripRef)>) {
    let mixer = song();
    let instruments = mixer
        .racks()
        .iter()
        .filter(|rack| rack.instrument().is_some());
    let plays = instruments.map(Rack::id).filter(|&id| heard.plays(id));
    let mut carried = Vec::new();
    for rack in mixer.racks() {
        let sends = rack
            .sends()
            .iter()
            .map(|send| StripRef::Rack(send.target()));
        for to in std::iter::once(rack.output()).chain(sends) {
            if heard.carries(rack.id(), to) {
                carried.push((rack.id(), to));
            }
        }
    }
    (plays.collect(), carried)
}

const OUT: StripRef = StripRef::Master;

fn into(rack: RackId) -> StripRef {
    StripRef::Rack(rack)
}

#[test]
fn with_nothing_muted_or_soloed_everything_is_heard() {
    let heard = heard(&[], &[]);
    let everything = vec![
        (KICK, into(DRUMS)),
        (SNARE, into(DRUMS)),
        (SNARE, into(VERB)),
        (BASS, OUT),
        (BASS, into(VERB)),
        (DRUMS, OUT),
        (VERB, OUT),
    ];
    assert_eq!(sounding(&heard), (vec![KICK, SNARE, BASS], everything));
    assert!(heard.master());
}

#[test]
fn a_muted_rack_passes_nothing_on_and_what_feeds_it_still_sounds_elsewhere() {
    let all_but_the_bus = vec![
        (KICK, into(DRUMS)),
        (SNARE, into(DRUMS)),
        (SNARE, into(VERB)),
        (BASS, OUT),
        (BASS, into(VERB)),
        (VERB, OUT),
    ];
    assert_eq!(
        sounding(&heard(&[DRUMS], &[])),
        (vec![KICK, SNARE, BASS], all_but_the_bus)
    );
    let without_the_snare = vec![
        (KICK, into(DRUMS)),
        (BASS, OUT),
        (BASS, into(VERB)),
        (DRUMS, OUT),
        (VERB, OUT),
    ];
    assert_eq!(
        sounding(&heard(&[SNARE], &[])),
        (vec![KICK, BASS], without_the_snare)
    );
}

#[test]
fn a_soloed_rack_is_heard_through_everything_it_feeds_and_nothing_else_gets_in() {
    let snare_alone = vec![
        (SNARE, into(DRUMS)),
        (SNARE, into(VERB)),
        (DRUMS, OUT),
        (VERB, OUT),
    ];
    assert_eq!(sounding(&heard(&[], &[SNARE])), (vec![SNARE], snare_alone));
}

#[test]
fn a_soloed_rack_is_fed_by_everything_that_leads_to_it_and_by_no_other_way_out() {
    let only_the_shares = vec![(SNARE, into(VERB)), (BASS, into(VERB)), (VERB, OUT)];
    assert_eq!(
        sounding(&heard(&[], &[VERB])),
        (vec![SNARE, BASS], only_the_shares)
    );
}

#[test]
fn soloing_a_rack_solos_the_racks_that_output_into_it() {
    let drums_and_their_sends = vec![
        (KICK, into(DRUMS)),
        (SNARE, into(DRUMS)),
        (SNARE, into(VERB)),
        (DRUMS, OUT),
        (VERB, OUT),
    ];
    assert_eq!(
        sounding(&heard(&[], &[DRUMS])),
        (vec![KICK, SNARE], drums_and_their_sends)
    );
}

#[test]
fn two_solos_add() {
    let both = vec![
        (SNARE, into(DRUMS)),
        (SNARE, into(VERB)),
        (BASS, into(VERB)),
        (DRUMS, OUT),
        (VERB, OUT),
    ];
    assert_eq!(
        sounding(&heard(&[], &[SNARE, VERB])),
        (vec![SNARE, BASS], both)
    );
}

#[test]
fn a_rack_soloed_by_hand_is_heard_though_muted_and_one_soloed_with_its_bus_stays_muted() {
    for rack in [VERB, DRUMS, KICK] {
        assert_eq!(
            sounding(&heard(&[rack], &[rack])),
            sounding(&heard(&[], &[rack])),
            "{rack:?}"
        );
    }
    let kick_alone = vec![(KICK, into(DRUMS)), (DRUMS, OUT)];
    assert_eq!(
        sounding(&heard(&[SNARE], &[DRUMS])),
        (vec![KICK], kick_alone)
    );
}

#[test]
fn a_solo_is_reached_only_through_racks_that_pass_sound_on() {
    let (lead, middle, end) = (rack(1), rack(2), rack(3));
    let racks = vec![
        playing(lead, "Lead"),
        empty(middle, "Middle"),
        empty(end, "End"),
    ];
    let mut chain = Mixer::new(Strip::master(), racks, Vec::new()).unwrap();
    chain.set_param(send(lead, middle), 0.5).unwrap();
    chain.set_param(send(middle, end), 0.5).unwrap();
    let under = |muted: bool, soloed: RackId| {
        let mut flags = LiveFlags::default();
        flags.set_strip_muted(StripRef::Rack(middle), muted);
        flags.set_rack_solo(soloed, true);
        chain.heard(&flags)
    };
    let fed = under(false, end);
    assert!(fed.plays(lead) && fed.carries(lead, into(middle)));
    let cut_off = under(true, end);
    assert!(!cut_off.plays(lead) && !cut_off.carries(lead, into(middle)));
    let ringing = under(false, lead);
    assert!(ringing.carries(end, OUT));
    let tail_gone = under(true, lead);
    assert!(tail_gone.plays(lead) && !tail_gone.carries(end, OUT));
}

#[test]
fn a_flag_for_a_rack_that_is_gone_mutes_nothing_and_solos_nothing() {
    assert_eq!(heard(&[NOWHERE], &[NOWHERE]), heard(&[], &[]));
}

#[test]
fn a_muted_master_lets_nothing_out_whatever_plays() {
    let mut flags = LiveFlags::default();
    flags.set_strip_muted(StripRef::Master, true);
    let heard = song().heard(&flags);
    assert!(!heard.master());
    assert_eq!(sounding(&heard).0, vec![KICK, SNARE, BASS]);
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
fn an_effect_holds_a_value_a_hair_from_a_whole_or_listed_one_as_that_one() {
    let mut tried = 0;
    for &tag in EffectKindTag::ALL {
        for &param in tag.params() {
            let value = tag.default_kind().param(param).unwrap();
            let beside = [value.next_up(), value.next_down()];
            let held_as_value = |given: &f32| param.spec().check(*given) == Ok(value);
            let Some(given) = beside.into_iter().find(held_as_value) else {
                continue;
            };
            tried += 1;
            let mut kind = tag.default_kind();
            assert_eq!(kind.set_param(param, given), Ok(()), "{tag:?}.{param:?}");
            assert_eq!(kind.param(param), Some(value), "{tag:?}.{param:?}");
        }
    }
    assert!(tried > 0);
}

#[test]
fn a_delay_holds_the_length_on_its_list_it_is_given_a_hair_from() {
    let time = EffectParam::Time;
    let triplet = 4.0_f32 / 3.0;
    let held = |given: f32| {
        let mut delay = EffectKind::Delay(DelayPatch::default());
        delay.set_param(time, given).map(|()| delay.param(time))
    };
    for given in [1.3333, triplet.next_up(), triplet.next_down()] {
        assert_eq!(held(given), Ok(Some(triplet)), "{given}");
    }
    assert_eq!(time.spec().write(triplet), "1/8t");
    assert_eq!(held(31.999_95), Ok(Some(32.0)));
    // Settings made at once are held the same way.
    let settings = DelayPatch {
        steps: 1.3333,
        ..DelayPatch::default()
    };
    let made = EffectDevice::new(SPACE, named("Echo"), false, EffectKind::Delay(settings));
    assert_eq!(made.map(|device| device.param(time)), Ok(Some(triplet)));
}

#[test]
fn a_delay_time_is_one_of_a_list_of_note_values_written_as_they_are_played() {
    use cadence_dsp::bounds::TIME_STEPS;
    use cadence_notation::spec::{laws, Scale, Span};
    let time = EffectParam::Time.spec();
    let Scale::Listed(lengths) = time.scale() else {
        panic!("a delay's time is a list of lengths: {time:?}");
    };
    let written: Vec<String> = lengths.iter().map(|&steps| time.write(steps)).collect();
    assert_eq!(
        written,
        [
            "1/32", "1/16t", "1/32.", "1/16", "1/8t", "1/16.", "1/8", "1/4t", "1/8.", "1/4",
            "5/16", "1/2t", "1/4.", "7/16", "1/2", "9/16", "5/8", "1/1t", "11/16", "1/2.", "13/16",
            "7/8", "15/16", "1/1", "17/16", "9/8", "19/16", "5/4", "21/16", "2/1t", "11/8",
            "23/16", "1/1.", "25/16", "13/8", "27/16", "7/4", "29/16", "15/8", "31/16", "2/1",
        ]
    );
    for (&steps, text) in lengths.iter().zip(&written) {
        assert_eq!(time.read(text), Ok(steps), "{text}");
        assert_eq!(time.write_short(steps), *text);
    }
    let (low, high) = TIME_STEPS.into_inner();
    assert_eq!(time.span(), Span::new(low, high));
    assert_eq!(laws::check(time), Ok(()));

    // Typed as a triplet, a dotted note, a fraction or steps, a length on the list is
    // held as it is listed, and one off it is refused.
    for (text, steps) in [
        ("1/8T", 4.0 / 3.0),
        ("1/12", 4.0 / 3.0),
        ("1/8d", 3.0),
        ("1/8D", 3.0),
        ("3/16", 3.0),
        ("3", 3.0),
        ("12 steps", 12.0),
    ] {
        assert_eq!(time.read(text), Ok(steps), "{text}");
    }
    assert_eq!(time.read("1.1"), Err(Refusal::NotListed));
    assert_eq!(time.read("5/64"), Err(Refusal::NotListed));
    assert_eq!(time.read("1/32t"), Err(Refusal::OutOfRange(time.span())));
    assert_eq!(time.read("+1/4"), Err(Refusal::Unreadable));
    assert_eq!(time.read("1/+4"), Err(Refusal::Unreadable));

    // A nudge of either stride moves one length along the list, and stops at its ends.
    for stride in [Stride::Fine, Stride::Coarse] {
        assert_eq!(time.nudge(4.0 / 3.0, Direction::Up, stride), 1.5);
        assert_eq!(time.nudge(4.0 / 3.0, Direction::Down, stride), 1.0);
        assert_eq!(time.nudge(10.0, Direction::Up, stride), 32.0 / 3.0);
        assert_eq!(time.nudge(low, Direction::Down, stride), low);
        assert_eq!(time.nudge(high, Direction::Up, stride), high);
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
    assert!(EffectParam::Time.spec().is_discrete());
    assert!(!EffectParam::Drive.spec().is_discrete());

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
    let held = |device: &EffectDevice, param| device.param(param).unwrap();
    assert_eq!(
        mode.write(held(&delay, EffectParam::DelayMode)),
        "Ping-Pong"
    );
    let next = mode.nudge(
        held(&delay, EffectParam::DelayMode),
        Direction::Up,
        Stride::Fine,
    );
    delay.set_param(EffectParam::DelayMode, next).unwrap();
    assert_eq!(mode.write(held(&delay, EffectParam::DelayMode)), "Stereo");
    assert_eq!(mode.normalize(held(&delay, EffectParam::DelayMode)), 1.0);
    let typed = mode.read("ping-pong").unwrap();
    delay.set_param(EffectParam::DelayMode, typed).unwrap();
    assert_eq!(mode.normalize(held(&delay, EffectParam::DelayMode)), 0.0);

    let mut drive = device(SPACE, EffectKindTag::Drive);
    let mode = EffectParam::DriveMode.spec();
    for (position, label) in [(0.5, "Hard Clip"), (1.0, "Fold")] {
        let next = mode.nudge(
            held(&drive, EffectParam::DriveMode),
            Direction::Up,
            Stride::Fine,
        );
        drive.set_param(EffectParam::DriveMode, next).unwrap();
        assert_eq!(
            mode.normalize(held(&drive, EffectParam::DriveMode)),
            position
        );
        assert_eq!(mode.write(held(&drive, EffectParam::DriveMode)), label);
    }
    let typed = mode.read("hard_clip").unwrap();
    drive.set_param(EffectParam::DriveMode, typed).unwrap();
    assert_eq!(
        held(&drive, EffectParam::DriveMode),
        DriveMode::HardClip.to_index() as f32
    );

    assert_eq!(
        delay.set_param(EffectParam::DriveMode, 1.0),
        Err(ParamError::Absent)
    );
    assert_eq!(
        drive.set_param(EffectParam::DelayMode, 1.0),
        Err(ParamError::Absent)
    );
}

#[test]
fn mixer_choice_enums_and_effect_kind_tag_dispatch_roundtrip() {
    for &tag in EffectKindTag::ALL {
        let dev = device(ECHO, tag);
        assert_eq!(dev.kind().tag(), tag);
        assert_eq!(dev.kind().params(), tag.params());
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
    let outside = |spec: cadence_notation::spec::Spec| Refusal::OutOfRange(spec.span());
    let share = outside(RackSend::LEVEL);
    for (bad, refusal) in [
        (-0.01, share),
        (1.01, share),
        (f32::NAN, Refusal::NotFinite),
        (f32::INFINITY, Refusal::NotFinite),
    ] {
        assert_eq!(RackSend::new(VERB, bad), Err(refusal), "{bad}");
    }
    let mut send = RackSend::new(VERB, 0.4).unwrap();
    assert_eq!(send.set_amount(f32::NAN), Err(Refusal::NotFinite));
    assert_eq!(send.set_amount(1.2), Err(share));
    assert_eq!(send.amount(), 0.4);

    let target = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let depth = outside(ModLink::DEPTH);
    for (bad, refusal) in [
        (-1.01, depth),
        (1.01, depth),
        (f32::NAN, Refusal::NotFinite),
        (f32::NEG_INFINITY, Refusal::NotFinite),
    ] {
        let made = ModLink::new(FIRST_LINK, WOBBLE, target, bad);
        assert_eq!(made, Err(refusal), "{bad}");
    }
    let mut link = ModLink::new(FIRST_LINK, WOBBLE, target, -0.5).unwrap();
    assert_eq!(link.set_amount(2.0), Err(depth));
    assert_eq!(link.amount(), -0.5);

    let duck = |depth, recovery| Duck::new(PUMP, named("Pump"), HATS, LEAD, depth, recovery);
    let unfit = |param: DuckParam, refusal| Err(Unfit { param, refusal });
    let pressed = outside(*DuckParam::Depth.spec());
    for (bad, refusal) in [
        (-0.01, pressed),
        (1.01, pressed),
        (f32::NAN, Refusal::NotFinite),
        (f32::INFINITY, Refusal::NotFinite),
    ] {
        assert_eq!(duck(bad, 100.0), unfit(DuckParam::Depth, refusal), "{bad}");
    }
    let recovery = DuckParam::Recovery.spec().span();
    let slow = outside(*DuckParam::Recovery.spec());
    for (bad, refusal) in [
        (recovery.low - 1.0, slow),
        (recovery.high + 1.0, slow),
        (f32::NAN, Refusal::NotFinite),
        (f32::INFINITY, Refusal::NotFinite),
    ] {
        assert_eq!(duck(0.5, bad), unfit(DuckParam::Recovery, refusal), "{bad}");
    }
    let mut duck = duck(0.5, 100.0).unwrap();
    assert_eq!(duck.set_param(DuckParam::Depth, -0.2), Err(pressed));
    assert_eq!(duck.set_param(DuckParam::Recovery, 5.0), Err(slow));
    assert_eq!(duck.name(), "Pump");
    assert_eq!(duck.depth(), 0.5);
    assert_eq!(duck.recovery_ms(), 100.0);
}

#[test]
fn an_edit_is_made_or_refused_as_the_operation_it_names_is() {
    let mut mixer = patched_mixer();
    let master = StripRef::Master;
    // Whatever an edit does, made or refused, the mixer is whole after it.
    let apply = |mixer: &mut Mixer, edit: Edit| {
        let before = mixer.clone();
        let made = mixer.apply(edit);
        whole(mixer);
        assert!(made.is_ok() || *mixer == before);
        made
    };

    // Racks, and what they play notes with.
    let sub = id!(RackId(3));
    assert_eq!(apply(&mut mixer, Edit::AddRack(empty(sub, "Sub"))), Ok(()));
    let twice = Edit::AddRack(empty(sub, "Sub"));
    assert_eq!(apply(&mut mixer, twice), Err(Refused::RackTwice(sub)));
    let tune = InstrumentParam::Rack {
        param: RackParam::Tune,
    };
    let tuned = |value| Edit::Instrument {
        rack: sub,
        edit: instrument::Edit::Set { param: tune, value },
    };
    assert_eq!(
        apply(&mut mixer, tuned(7.0)),
        Err(Refused::PlaysNothing(sub))
    );
    let bass = Edit::SetInstrument {
        rack: sub,
        instrument: Some(Instrument::demo_bass()),
    };
    assert_eq!(apply(&mut mixer, bass), Ok(()));
    assert_eq!(apply(&mut mixer, tuned(7.0)), Ok(()));
    assert_eq!(mixer.instrument(sub).unwrap().param(tune), Some(7.0));
    let refused = apply(&mut mixer, tuned(f32::NAN));
    let not_finite = ParamError::Refused(Refusal::NotFinite);
    let why = instrument::Refused::Param {
        param: tune,
        why: not_finite,
    };
    assert_eq!(refused, Err(Refused::Instrument { rack: sub, why }));
    let nowhere = Edit::Instrument {
        rack: NOWHERE,
        edit: instrument::Edit::KitName(None),
    };
    assert_eq!(apply(&mut mixer, nowhere), Err(Refused::NoRack(NOWHERE)));
    let silent = Edit::SetInstrument {
        rack: sub,
        instrument: None,
    };
    assert_eq!(apply(&mut mixer, silent), Ok(()));
    assert!(mixer.instrument(sub).is_none());

    // Routing, and parameters by their addresses. Raising a send makes it.
    let to_room = Edit::Output {
        rack: sub,
        to: StripRef::Rack(ROOM),
    };
    assert_eq!(apply(&mut mixer, to_room), Ok(()));
    let raise = |value| Edit::Set {
        param: send(LEAD_RACK, ROOM),
        value,
    };
    assert_eq!(apply(&mut mixer, raise(0.4)), Ok(()));
    assert_eq!(mixer.param(send(LEAD_RACK, ROOM)), Some(0.4));
    let loud = Refused::Param {
        param: send(LEAD_RACK, ROOM),
        why: ParamError::Refused(Refusal::OutOfRange(Spec::SHARE.span())),
    };
    assert_eq!(apply(&mut mixer, raise(2.0)), Err(loud));
    let end = Edit::RemoveSend {
        rack: LEAD_RACK,
        target: ROOM,
    };
    assert_eq!(apply(&mut mixer, end.clone()), Ok(()));
    let no_send = Refused::NoSend {
        rack: LEAD_RACK,
        target: ROOM,
    };
    assert_eq!(apply(&mut mixer, end), Err(no_send));
    assert_eq!(apply(&mut mixer, Edit::RemoveRack(sub)), Ok(()));
    assert_eq!(
        apply(&mut mixer, Edit::RemoveRack(sub)),
        Err(Refused::NoRack(sub))
    );

    // Effects.
    let space = Edit::AddEffect {
        strip: LEAD,
        effect: device(SPACE, EffectKindTag::Reverb),
        slot: Some(0),
    };
    assert_eq!(apply(&mut mixer, space.clone()), Ok(()));
    assert_eq!(apply(&mut mixer, space), Err(Refused::EffectTwice(SPACE)));
    let to_master = Edit::MoveEffect {
        effect: SPACE,
        to: master,
        slot: None,
    };
    assert_eq!(apply(&mut mixer, to_master), Ok(()));
    assert_eq!(mixer.effect(SPACE).map(|(strip, _)| strip), Some(master));
    let on_space = |edit| Edit::Effect {
        effect: SPACE,
        edit,
    };
    let hall = on_space(EffectEdit::Rename(named("Hall")));
    assert_eq!(apply(&mut mixer, hall), Ok(()));
    assert_eq!(
        apply(&mut mixer, on_space(EffectEdit::Bypass(true))),
        Ok(())
    );
    let delay = *device(ECHO, EffectKindTag::Delay).kind();
    let other = Refused::OtherKind {
        device: SPACE,
        is: EffectKindTag::Reverb,
        offered: EffectKindTag::Delay,
    };
    let settings = on_space(EffectEdit::Settings(delay));
    assert_eq!(apply(&mut mixer, settings), Err(other));
    let reverb = *device(SPACE, EffectKindTag::Reverb).kind();
    let settings = on_space(EffectEdit::Settings(reverb));
    assert_eq!(apply(&mut mixer, settings), Ok(()));
    let held = mixer.effect(SPACE).unwrap().1;
    assert_eq!((held.name().as_str(), held.bypassed()), ("Hall", true));
    let absent = Edit::Effect {
        effect: NO_EFFECT,
        edit: EffectEdit::Bypass(true),
    };
    assert_eq!(apply(&mut mixer, absent), Err(Refused::NoEffect(NO_EFFECT)));
    assert_eq!(apply(&mut mixer, Edit::RemoveEffect(SPACE)), Ok(()));
    assert_eq!(
        apply(&mut mixer, Edit::RemoveEffect(SPACE)),
        Err(Refused::NoEffect(SPACE))
    );

    // Modulators and their links.
    let on_wobble = |strip, edit| Edit::Modulator {
        strip,
        modulator: WOBBLE,
        edit,
    };
    let sway = on_wobble(LEAD, ModulatorEdit::Rename(named("Sway")));
    assert_eq!(apply(&mut mixer, sway), Ok(()));
    let still = on_wobble(LEAD, ModulatorEdit::Bypass(true));
    assert_eq!(apply(&mut mixer, still), Ok(()));
    let hats = on_wobble(LEAD, ModulatorEdit::Trigger(Some(HATS)));
    assert_eq!(apply(&mut mixer, hats), Ok(()));
    let held = mixer.strip(LEAD).unwrap().modulator(WOBBLE).unwrap();
    assert_eq!(
        (held.name().as_str(), held.bypassed(), held.trigger_lane()),
        ("Sway", true, Some(HATS))
    );
    let elsewhere = on_wobble(master, ModulatorEdit::Bypass(false));
    assert_eq!(
        apply(&mut mixer, elsewhere),
        Err(Refused::NoModulator(WOBBLE))
    );
    let nowhere = on_wobble(StripRef::Rack(NOWHERE), ModulatorEdit::Bypass(false));
    assert_eq!(apply(&mut mixer, nowhere), Err(Refused::NoRack(NOWHERE)));
    let slow = Edit::AddModulator {
        strip: master,
        modulator: lfo(WOBBLE, "Slow"),
    };
    assert_eq!(apply(&mut mixer, slow), Ok(()));
    let gain = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let swell = Edit::AddLink {
        strip: master,
        link: ModLink::new(FIRST_LINK, WOBBLE, gain, 0.5).unwrap(),
    };
    assert_eq!(apply(&mut mixer, swell.clone()), Ok(()));
    assert_eq!(
        apply(&mut mixer, swell),
        Err(Refused::LinkTwice(FIRST_LINK))
    );
    let unlink = |strip| Edit::RemoveLink {
        strip,
        link: FIRST_LINK,
    };
    assert_eq!(apply(&mut mixer, unlink(LEAD)), Ok(()));
    assert_eq!(
        apply(&mut mixer, unlink(LEAD)),
        Err(Refused::NoLink(FIRST_LINK))
    );
    let unwobble = Edit::RemoveModulator {
        strip: master,
        modulator: WOBBLE,
    };
    assert_eq!(apply(&mut mixer, unwobble), Ok(()));
    assert!(mixer.master().links().is_empty());

    // Names and ducks.
    let main = Edit::Rename {
        strip: master,
        name: named("Main"),
    };
    assert_eq!(apply(&mut mixer, main), Ok(()));
    assert_eq!(mixer.master().name(), "Main");
    let duck = |lane| Duck::new(PUMP, named("Pump"), lane, LEAD, 0.5, 100.0).unwrap();
    assert_eq!(apply(&mut mixer, Edit::PutDuck(duck(HATS))), Ok(()));
    let snares = id!(LaneId(41));
    assert_eq!(apply(&mut mixer, Edit::PutDuck(duck(snares))), Ok(()));
    assert_eq!(mixer.duck(PUMP).unwrap().source_lane(), snares);
    assert_eq!(apply(&mut mixer, Edit::RemoveDuck(PUMP)), Ok(()));
    assert_eq!(
        apply(&mut mixer, Edit::RemoveDuck(PUMP)),
        Err(Refused::NoDuck(PUMP))
    );
}

#[test]
fn a_place_that_is_not_a_number_puts_any_parameter_of_a_mixer_where_it_rests() {
    let grooves = GrooveBank::empty();
    let mut mixer = patched_mixer();
    let filter = device(SPACE, EffectKindTag::Filter);
    mixer.add_effect(StripRef::Master, filter, None).unwrap();
    let envelope = Modulator::of(WOBBLE, named("Swell"), ModKindTag::Env);
    mixer.add_modulator(StripRef::Master, envelope).unwrap();
    mixer.set_param(send(LEAD_RACK, ROOM), 0.5).unwrap();
    let mut addresses = Vec::new();
    for (strip, held) in mixer.strips() {
        let own = StripParam::ALL.iter();
        addresses.extend(own.map(|&param| MixerParam::Strip { strip, param }));
        for effect in held.chain() {
            let device = effect.id();
            let params = effect.kind().params().iter();
            addresses.extend(params.map(|&param| MixerParam::Effect { device, param }));
        }
        for modulator in held.modulators() {
            let params = modulator.kind().params().iter();
            addresses.extend(params.map(|&param| MixerParam::Modulator {
                strip,
                modulator: modulator.id(),
                param,
            }));
        }
        let links = held.links().iter();
        addresses.extend(links.map(|link| MixerParam::ModLink {
            strip,
            link: link.id(),
        }));
    }
    addresses.push(send(LEAD_RACK, ROOM));
    for at in addresses {
        let dial = mixer.spec(at, &grooves).unwrap();
        let far = if dial.normalize(dial.default()) < 0.5 {
            1.0
        } else {
            0.0
        };
        mixer.set_position(at, far);
        mixer.set_position(at, f32::NAN);
        assert_eq!(mixer.param(at), Some(dial.default()), "{at:?}");
    }
}

#[test]
fn every_parameter_of_a_strip_rests_where_a_new_strip_has_it() {
    for &param in StripParam::ALL {
        let new = Strip::named(named("New")).param(param);
        assert_eq!(param.spec().default(), new, "{param:?}");
        let master = Mixer::default().master().param(param);
        assert_eq!(param.spec().default(), master, "master {param:?}");
    }
}
