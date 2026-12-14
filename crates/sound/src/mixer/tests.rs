use super::*;
use crate::filter_patterns::FilterGrooveCatalog;
use crate::param::ParamError;
use crate::rack::RackPatch;
use cadence_dsp::delay::DelayMode;
use cadence_dsp::saturate::DriveMode;
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::spec::{Direction, Refusal, Stride};

#[test]
fn an_effect_holds_the_parameters_of_its_kind_and_refuses_the_rest() {
    let grooves = FilterGrooveCatalog::empty();
    let mut verb = EffectDevice::reverb(7);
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

#[test]
fn unified_rack_topology_and_ducks_validate_as_a_bounded_graph() {
    let master = Rack::master();
    let bass = Rack::voice(1, "Bass", RackPatch::demo_bass())
        .with_output(RackRef::Rack(2))
        .unwrap();
    let music = Rack::bus(2, "Music");
    let mut racks = vec![bass, music];
    let mut ducks = vec![Duck::new(1, "Pump", 99, RackRef::Rack(1), 0.75, 120.0).unwrap()];
    fn refs(rs: &[Rack]) -> Vec<&Rack> {
        rs.iter().collect()
    }
    validate_rack_graph(&master, &refs(&racks), &ducks).unwrap();

    // Bus -> Voice rejected.
    racks[1].set_output(RackRef::Rack(1)).unwrap();
    assert!(validate_rack_graph(&master, &refs(&racks), &ducks).is_err());
    racks[1].set_output(RackRef::Master).unwrap();

    // Missing duck target rejected.
    ducks[0].set_target(RackRef::Rack(999));
    assert!(validate_rack_graph(&master, &refs(&racks), &ducks).is_err());
    ducks[0].set_target(RackRef::Rack(1));

    // Non-finite duck recovery rejected immediately at mutation.
    assert!(ducks[0]
        .set_param(DuckParam::Recovery, f32::INFINITY)
        .is_err());
}

#[test]
fn effect_device_reports_exact_limiter_lookahead_latency() {
    let lim = EffectDevice::limiter(1);
    assert_eq!(lim.latency_frames(44_100), 66);
    assert_eq!(lim.latency_frames(48_000), 72);
    assert_eq!(lim.latency_frames(96_000), 144);
    assert_eq!(EffectDevice::eq(2).latency_frames(48_000), 0);
    assert_eq!(EffectDevice::compressor(3).latency_frames(48_000), 0);
    assert_eq!(EffectDevice::reverb(4).latency_frames(48_000), 0);
}

#[test]
fn bus_to_bus_routing_allows_dags_and_rejects_cycles() {
    let master = Rack::master();
    let mut racks = vec![
        Rack::voice(1, "Kick", RackPatch::demo_kick()),
        Rack::bus(2, "Drums"),
        Rack::bus(3, "Bus"),
        Rack::bus(4, "Stem"),
        Rack::return_rack(5, "Verb"),
    ];
    // Valid 3-deep chain: Kick -> Drums -> Bus -> Stem -> Master
    racks[0].set_output(RackRef::Rack(2)).unwrap();
    racks[1].set_output(RackRef::Rack(3)).unwrap();
    racks[2].set_output(RackRef::Rack(4)).unwrap();
    racks[3].set_output(RackRef::Master).unwrap();
    let check = |rs: &[Rack]| {
        let refs: Vec<&Rack> = rs.iter().collect();
        validate_rack_graph(&master, &refs, &[])
    };
    check(&racks).unwrap();

    // valid_output_targets excludes cycles cleanly!
    assert_eq!(valid_output_targets(&racks, 4), vec![RackRef::Master]);
    assert_eq!(
        valid_output_targets(&racks, 3),
        vec![RackRef::Master, RackRef::Rack(4)]
    );
    assert_eq!(valid_output_targets(&racks, 5), vec![RackRef::Master]);

    // Self-loop rejected immediately by Rack::set_output.
    assert!(racks[3].set_output(RackRef::Rack(4)).is_err());

    // 3-node cycle Stem -> Drums -> Bus -> Stem rejected with cycle error.
    racks[3].set_output(RackRef::Rack(2)).unwrap();
    let err = check(&racks).unwrap_err().to_string();
    assert!(
        err.to_ascii_lowercase().contains("cycle"),
        "expected cycle error, got: {err}"
    );

    // Bus -> Voice rejected by graph validation.
    racks[3].set_output(RackRef::Rack(1)).unwrap();
    assert!(check(&racks).is_err());

    // Return -> Bus rejected immediately by Rack::set_output.
    racks[3].set_output(RackRef::Master).unwrap();
    assert!(racks[4].set_output(RackRef::Rack(2)).is_err());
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

    let mut delay = EffectDevice::delay(1);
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

    let mut drive = EffectDevice::drive(2);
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
        let dev = tag.default_device(42);
        assert_eq!(dev.kind.tag(), tag);
        assert_eq!(dev.kind.label(), tag.label());
        assert_eq!(dev.kind.short_tag(), tag.short_tag());
        assert_eq!(dev.kind.params(), tag.params());
        assert_eq!(EffectKindTag::parse(tag.slug()), Some(tag));
        assert!(dev.validate().is_ok());
        assert_eq!(EffectDevice::from_kind_name(42, tag.slug()), Some(dev));
    }
    assert_eq!(
        EffectDevice::from_kind_name(1, "comp").map(|d| d.kind.tag()),
        Some(EffectKindTag::Compressor)
    );
    assert_eq!(
        EffectDevice::from_kind_name(1, "sat").map(|d| d.kind.tag()),
        Some(EffectKindTag::Drive)
    );
    assert_eq!(
        EffectDevice::from_kind_name(1, "lim").map(|d| d.kind.tag()),
        Some(EffectKindTag::Limiter)
    );
    assert!(RackRef::Master.is_master());
    assert!(!RackRef::Rack(1).is_master());
    assert_eq!(RackRef::parse("master"), Some(RackRef::Master));
    assert_eq!(RackRef::parse("rack:7"), Some(RackRef::Rack(7)));
    assert_eq!(RackRef::Rack(7).to_string(), "rack:7");

    fn round_cycle<T: ChoiceEnum + std::fmt::Debug>(v: T) {
        assert_eq!(v.cycle(1).cycle(-1), v);
    }
    round_cycle(DelayMode::PingPong);
    round_cycle(DriveMode::Tape);
    round_cycle(RackRole::Voice);
    round_cycle(OutParam::Gain);
    round_cycle(EffectKindTag::Delay);
}

#[test]
fn rack_out_send_mod_link_and_duck_enforce_invariants_at_construction_and_mutation() {
    // RackSend rejects zero target, out-of-range, and non-finite amounts.
    assert!(RackSend::new(0, 0.5).is_err());
    for bad in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
        assert!(RackSend::new(5, bad).is_err());
    }
    let mut send = RackSend::new(5, 0.4).unwrap();
    assert!(send.set_amount(f32::NAN).is_err());
    assert!(send.set_amount(1.2).is_err());
    assert_eq!(send.amount(), 0.4);

    // RackModLink rejects zero IDs and out-of-range or non-finite depths.
    let target = RackModTarget::Out {
        param: OutParam::Gain,
    };
    assert!(RackModLink::new(0, 1, target, 0.5).is_err());
    assert!(RackModLink::new(1, 0, target, 0.5).is_err());
    for bad in [-1.01, 1.01, f32::NAN, f32::NEG_INFINITY] {
        assert!(RackModLink::new(1, 1, target, bad).is_err());
    }
    let mut link = RackModLink::new(1, 1, target, -0.5).unwrap();
    assert!(link.set_amount(2.0).is_err());
    assert_eq!(link.amount(), -0.5);

    // OutStrip rejects bad gain/pan, duplicate targets, and send count above MAX_SENDS.
    for bad_pan in [-1.01, 1.01, f32::NAN, f32::INFINITY] {
        assert!(OutStrip::new(1.0, bad_pan, RackRef::Master, Vec::new()).is_err());
    }
    assert!(OutStrip::new(
        1.0,
        0.0,
        RackRef::Master,
        vec![
            RackSend::new(5, 0.2).unwrap(),
            RackSend::new(5, 0.4).unwrap()
        ]
    )
    .is_err());
    let too_many_sends: Vec<RackSend> = (1..=(MAX_SENDS as u64 + 1))
        .map(|id| RackSend::new(id, 0.25).unwrap())
        .collect();
    assert!(OutStrip::new(1.0, 0.0, RackRef::Master, too_many_sends).is_err());

    // Master and Return reject non-Master outputs and outgoing sends.
    let mut master = Rack::master();
    assert!(master.set_output(RackRef::Rack(1)).is_err());
    assert!(master.add_send(RackSend::new(5, 0.3).unwrap()).is_err());
    assert!(master.set_out_param(OutParam::Gain, -0.1).is_err());
    assert!(master.set_out_param(OutParam::Pan, 1.5).is_err());
    let non_master_out = OutStrip::new(1.0, 0.0, RackRef::Rack(2), Vec::new()).unwrap();
    let sending_out = OutStrip::new(
        1.0,
        0.0,
        RackRef::Master,
        vec![RackSend::new(5, 0.3).unwrap()],
    )
    .unwrap();
    assert!(master.set_out(non_master_out.clone()).is_err());
    assert!(master.set_out(sending_out.clone()).is_err());

    let mut ret = Rack::return_rack(5, "Verb");
    assert!(ret.set_output(RackRef::Rack(2)).is_err());
    assert!(ret.add_send(RackSend::new(6, 0.3).unwrap()).is_err());
    assert!(ret.set_out(non_master_out).is_err());
    assert!(ret.set_out(sending_out).is_err());

    // Voice and Bus reject self-routing and zero output IDs, and prune send mod links on send removal.
    let mut bus = Rack::bus(2, "Music");
    assert!(bus.set_output(RackRef::Rack(2)).is_err());
    assert!(bus.set_output(RackRef::Rack(0)).is_err());
    bus.add_send(RackSend::new(5, 0.5).unwrap()).unwrap();
    assert!(bus.add_send(RackSend::new(5, 0.2).unwrap()).is_err());
    bus.modulators.push(RackModulator::lfo(1, "LFO"));
    bus.mod_links
        .push(RackModLink::new(1, 1, RackModTarget::Send { target: 5 }, 0.4).unwrap());
    let (removed, pruned) = bus.remove_send(5);
    assert!(removed.is_some());
    assert_eq!(pruned, vec![1]);
    assert!(bus.mod_links.is_empty());

    // Duck rejects zero ID, empty/control name, and out-of-range/non-finite depth and recovery.
    assert!(Duck::new(0, "Pump", 1, RackRef::Rack(1), 0.5, 100.0).is_err());
    assert!(Duck::new(1, "   ", 1, RackRef::Rack(1), 0.5, 100.0).is_err());
    assert!(Duck::new(1, "Pump\n", 1, RackRef::Rack(1), 0.5, 100.0).is_err());
    for bad_depth in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
        assert!(Duck::new(1, "Pump", 1, RackRef::Rack(1), bad_depth, 100.0).is_err());
    }
    let recovery = DuckParam::Recovery.spec().span();
    for bad_rec in [
        recovery.low - 1.0,
        recovery.high + 1.0,
        f32::NAN,
        f32::INFINITY,
    ] {
        assert!(Duck::new(1, "Pump", 1, RackRef::Rack(1), 0.5, bad_rec).is_err());
    }
    let mut duck = Duck::new(1, "Pump", 1, RackRef::Rack(1), 0.5, 100.0).unwrap();
    assert!(duck.set_name("").is_err());
    assert!(duck.set_param(DuckParam::Depth, -0.2).is_err());
    assert!(duck.set_param(DuckParam::Recovery, 5.0).is_err());
    assert_eq!(duck.name(), "Pump");
    assert_eq!(duck.depth(), 0.5);
    assert_eq!(duck.recovery_ms(), 100.0);
}
