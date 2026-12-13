use super::*;
use crate::params::ChoiceEnum;
use crate::rack::RackPatch;

#[test]
fn generic_device_parameters_roundtrip_units_and_reject_wrong_device_controls() {
    let grooves = crate::filter_patterns::FilterGrooveCatalog::empty();
    let mut verb = EffectDevice::reverb(7);
    let descriptors = verb.parameter_descriptors(&grooves);
    assert_eq!(descriptors.len(), 6);
    for descriptor in descriptors {
        let param = descriptor.param;
        for value in [0.0, 0.5, 1.0] {
            verb.write_normalized(param, value).unwrap();
            assert!((verb.read_normalized(param).unwrap() - value).abs() < 1e-5);
        }
    }
    let before = verb.clone();
    assert!(verb.write_normalized(EffectParam::Feedback, 0.2).is_err());
    assert!(verb.write_normalized(EffectParam::Mix, f32::NAN).is_err());
    assert_eq!(verb, before);
    let decay = EffectParam::Decay.parse_value("850ms", &grooves).unwrap();
    assert!((EffectParam::Decay.denormalize(decay) - 0.85).abs() < 1e-5);
    let damping = EffectParam::Damping
        .parse_value("4.2kHz", &grooves)
        .unwrap();
    assert!((EffectParam::Damping.denormalize(damping) - 4200.0).abs() < 0.01);
}

#[test]
fn unified_rack_topology_and_ducks_validate_as_a_bounded_graph() {
    let master = Rack::master();
    let mut bass = Rack::voice(1, "Bass", RackPatch::demo_bass());
    bass.out.output = RackRef::Rack(2);
    let music = Rack::bus(2, "Music");
    let mut racks = vec![bass, music];
    let mut ducks = vec![Duck {
        id: 1,
        name: "Pump".into(),
        source_lane: 99,
        target: RackRef::Rack(1),
        depth: 0.75,
        recovery_ms: 120.0,
    }];
    fn refs(rs: &[Rack]) -> Vec<&Rack> {
        rs.iter().collect()
    }
    validate_rack_graph(&master, &refs(&racks), &ducks).unwrap();

    // Bus -> Voice rejected.
    racks[1].out.output = RackRef::Rack(1);
    assert!(validate_rack_graph(&master, &refs(&racks), &ducks).is_err());
    racks[1].out.output = RackRef::Master;

    // Missing duck target rejected.
    ducks[0].target = RackRef::Rack(999);
    assert!(validate_rack_graph(&master, &refs(&racks), &ducks).is_err());
    ducks[0].target = RackRef::Rack(1);

    // Non-finite duck recovery rejected.
    ducks[0].recovery_ms = f32::INFINITY;
    assert!(validate_rack_graph(&master, &refs(&racks), &ducks).is_err());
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
    racks[0].out.output = RackRef::Rack(2);
    racks[1].out.output = RackRef::Rack(3);
    racks[2].out.output = RackRef::Rack(4);
    racks[3].out.output = RackRef::Master;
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

    // Self-loop rejected.
    racks[3].out.output = RackRef::Rack(4);
    assert!(check(&racks).is_err());

    // 3-node cycle Stem -> Drums -> Bus -> Stem rejected with cycle error.
    racks[3].out.output = RackRef::Rack(2);
    let err = check(&racks).unwrap_err().to_string();
    assert!(
        err.to_ascii_lowercase().contains("cycle"),
        "expected cycle error, got: {err}"
    );

    // Bus -> Voice rejected.
    racks[3].out.output = RackRef::Rack(1);
    assert!(check(&racks).is_err());

    // Return -> Bus rejected.
    racks[3].out.output = RackRef::Master;
    racks[4].out.output = RackRef::Rack(2);
    assert!(check(&racks).is_err());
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

    assert!(EffectParam::DelayMode.is_discrete());
    assert!(EffectParam::DriveMode.is_discrete());
    assert!(EffectParam::FilterMode.is_discrete());
    assert!(EffectParam::EnvPattern.is_discrete());
    assert!(!EffectParam::Drive.is_discrete());
    assert!(!EffectParam::Time.is_discrete());

    for p in EffectParam::ALL {
        assert_eq!(
            EffectParam::parse(p.name()),
            Some(p),
            "EffectParam::ALL name roundtrip failed for {p:?}"
        );
    }

    let mut delay = EffectDevice::delay(1);
    let mut drive = EffectDevice::drive(2);
    let flt = EffectDevice::filter(3);
    assert_eq!(delay.parse_param("mode"), Some(EffectParam::DelayMode));
    assert_eq!(
        delay.parse_param("delay_mode"),
        Some(EffectParam::DelayMode)
    );
    assert_eq!(drive.parse_param("mode"), Some(EffectParam::DriveMode));
    assert_eq!(
        drive.parse_param("drive_mode"),
        Some(EffectParam::DriveMode)
    );
    assert_eq!(flt.parse_param("mode"), Some(EffectParam::FilterMode));
    assert_eq!(EffectDevice::eq(4).parse_param("mode"), None);

    let grooves = crate::filter_patterns::FilterGrooveCatalog::empty();
    assert_eq!(delay.read_normalized(EffectParam::DelayMode), Some(0.0));
    delay
        .nudge(EffectParam::DelayMode, 1, false, &grooves)
        .unwrap();
    assert_eq!(delay.read_normalized(EffectParam::DelayMode), Some(1.0));
    assert_eq!(
        EffectParam::DelayMode.format_normalized(1.0, &grooves),
        "Stereo"
    );
    let parsed = EffectParam::DelayMode
        .parse_value("ping-pong", &grooves)
        .unwrap();
    delay
        .write_normalized(EffectParam::DelayMode, parsed)
        .unwrap();
    assert_eq!(delay.read_normalized(EffectParam::DelayMode), Some(0.0));
    assert_eq!(
        EffectParam::DelayMode.format_normalized(0.0, &grooves),
        "Ping-Pong"
    );

    assert_eq!(drive.read_normalized(EffectParam::DriveMode), Some(0.0));
    drive
        .nudge(EffectParam::DriveMode, 1, false, &grooves)
        .unwrap();
    assert_eq!(drive.read_normalized(EffectParam::DriveMode), Some(0.5));
    assert_eq!(
        EffectParam::DriveMode.format_normalized(0.5, &grooves),
        "Hard Clip"
    );
    drive
        .nudge(EffectParam::DriveMode, 1, false, &grooves)
        .unwrap();
    assert_eq!(drive.read_normalized(EffectParam::DriveMode), Some(1.0));
    assert_eq!(
        EffectParam::DriveMode.format_normalized(1.0, &grooves),
        "Fold"
    );
    let parsed = EffectParam::DriveMode
        .parse_value("hard_clip", &grooves)
        .unwrap();
    drive
        .write_normalized(EffectParam::DriveMode, parsed)
        .unwrap();
    assert_eq!(
        drive.native_value(EffectParam::DriveMode),
        Some(DriveMode::HardClip.to_index() as f32)
    );

    assert!(delay.write_normalized(EffectParam::DriveMode, 0.5).is_err());
    assert!(drive.write_normalized(EffectParam::DelayMode, 1.0).is_err());
}

#[test]
fn out_strip_validates_plus_6db_headroom_and_formats_normalized_targets() {
    for gain in [0.0, 0.5, 1.0, crate::dsp::db_to_lin(6.0), MAX_CHANNEL_GAIN] {
        OutStrip {
            gain,
            ..OutStrip::default()
        }
        .validate()
        .unwrap();
    }
    for bad in [-0.01, MAX_CHANNEL_GAIN + 0.01, f32::NAN, f32::INFINITY] {
        assert!(
            OutStrip {
                gain: bad,
                ..OutStrip::default()
            }
            .validate()
            .is_err(),
            "gain={bad} must fail OutStrip::validate"
        );
    }

    let grooves = crate::filter_patterns::FilterGrooveCatalog::empty();
    let gain_target = MixerParamTarget::Out {
        rack: RackRef::Master,
        param: OutParam::Gain,
    };
    assert_eq!(gain_target.format_normalized(0.0, &grooves), "-inf dB");
    assert_eq!(
        gain_target.format_normalized(CHANNEL_GAIN_UNITY_NORM, &grooves),
        "+0.0 dB"
    );
    assert_eq!(gain_target.format_normalized(1.0, &grooves), "+6.0 dB");

    let scale_target = CompiledMixerTarget::OutGainScale {
        rack: RackRef::Master,
    };
    assert_eq!(scale_target.format_normalized(0.75, &grooves), "75%");
    let send_target = MixerParamTarget::Send {
        rack: RackRef::Rack(1),
        target: 2,
    };
    assert_eq!(send_target.format_normalized(0.5, &grooves), "50%");

    assert_eq!(normalize_duck_recovery_ms(DUCK_RECOVERY_MIN_MS), 0.0);
    assert_eq!(normalize_duck_recovery_ms(DUCK_RECOVERY_MAX_MS), 1.0);
    assert_eq!(normalize_duck_recovery_ms(f32::NAN), 0.0);
    assert!((normalize_duck_recovery_ms(1005.0) - 0.5).abs() < 1e-6);
    assert_eq!(
        EffectParam::FilterMode
            .parse_value_native("303", &grooves)
            .unwrap(),
        3.0
    );
    assert_eq!(
        EffectParam::FilterMode
            .parse_value_native("lp6", &grooves)
            .unwrap(),
        4.0
    );
    assert_eq!(
        EffectParam::FilterMode.format_normalized(1.0, &grooves),
        "LP 6dB"
    );
    assert_eq!(
        EffectParam::FilterMode
            .parse_value_native("hp", &grooves)
            .unwrap(),
        2.0
    );

    let mut drv = EffectDevice::drive(99);
    assert_eq!(drv.parse_param("asym"), Some(EffectParam::Asymmetry));
    assert_eq!(drv.parse_param("bias"), Some(EffectParam::Asymmetry));
    assert_eq!(drv.native_value(EffectParam::Asymmetry), Some(0.0));
    assert_eq!(EffectParam::Asymmetry.format_native(0.0, &grooves), "0%");
    assert_eq!(EffectParam::Asymmetry.format_native(0.35, &grooves), "+35%");
    assert_eq!(EffectParam::Asymmetry.format_native(-0.4, &grooves), "-40%");
    let parsed = EffectParam::Asymmetry
        .parse_value_native("-35%", &grooves)
        .unwrap();
    assert!((parsed + 0.35).abs() < 1e-6);
    drv.write_native(EffectParam::Asymmetry, parsed).unwrap();
    drv.nudge(EffectParam::Asymmetry, 1, true, &grooves)
        .unwrap();
    assert!((drv.native_value(EffectParam::Asymmetry).unwrap() + 0.30).abs() < 1e-5);

    assert_eq!(EffectDevice::delay(1).kind.label(), "Delay");
    assert_eq!(EffectDevice::reverb(2).kind.label(), "Reverb");
    assert_eq!(EffectDevice::eq(3).kind.label(), "EQ");
    assert_eq!(EffectDevice::chorus(4).kind.label(), "Chorus");
    assert_eq!(EffectDevice::drive(5).kind.label(), "Drive");
    assert_eq!(EffectDevice::filter(6).kind.label(), "Filter");
    assert_eq!(EffectDevice::compressor(7).kind.label(), "Compressor");
    assert_eq!(EffectDevice::limiter(8).kind.label(), "Limiter");

    assert_eq!(OutParam::Gain.normalize(0.0), 0.0);
    assert_eq!(OutParam::Gain.normalize(1.0), CHANNEL_GAIN_UNITY_NORM);
    assert_eq!(OutParam::Gain.normalize(MAX_CHANNEL_GAIN), 1.0);
    assert_eq!(OutParam::Gain.denormalize(CHANNEL_GAIN_UNITY_NORM), 1.0);
    assert_eq!(OutParam::Gain.denormalize(1.0), MAX_CHANNEL_GAIN);
    assert_eq!(OutParam::Gain.denormalize(f32::NAN), 0.0);

    assert_eq!(OutParam::Pan.normalize(-1.0), 0.0);
    assert_eq!(OutParam::Pan.normalize(0.0), 0.5);
    assert_eq!(OutParam::Pan.normalize(1.0), 1.0);
    assert_eq!(OutParam::Pan.normalize(f32::NAN), 0.5);
    assert_eq!(OutParam::Pan.denormalize(0.0), -1.0);
    assert_eq!(OutParam::Pan.denormalize(0.5), 0.0);
    assert_eq!(OutParam::Pan.denormalize(1.0), 1.0);
    assert_eq!(OutParam::Pan.denormalize(f32::NAN), 0.0);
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
fn rack_modulators_and_links_validate_edit_prune_and_diff_cleanly() {
    use crate::material::{Edit, Project};
    use crate::params::ParamRef;
    use crate::rack::ModuleParam;

    let mut project = Project::demo();
    let before = project.clone();
    let bus_id = project
        .racks
        .iter()
        .find(|r| r.role() == RackRole::Bus)
        .expect("demo bus rack")
        .id;
    let bus_ref = RackRef::Rack(bus_id);
    let ret_id = project
        .racks
        .iter()
        .find(|r| r.role() == RackRole::Return)
        .expect("demo return rack")
        .id;
    let lane_id = project.lanes[0].id;
    let fx_id = project.max_id() + 1;

    // Add Filter FX, Send, LFO + Env modulators, and 3 links onto the Bus Rack.
    project
        .apply(Edit::AddEffect {
            rack: bus_ref,
            device: EffectDevice::from_kind_name(fx_id, "filter").unwrap(),
            index: None,
        })
        .unwrap();
    project
        .apply(Edit::SetParam {
            address: ParamRef::Send {
                rack: bus_ref,
                target: ret_id,
            },
            value: 0.35,
        })
        .unwrap();
    project
        .apply(Edit::AddRackModulator {
            rack: bus_ref,
            modulator: RackModulator::lfo(1, "AutoPan LFO"),
        })
        .unwrap();
    let mut env_mod = RackModulator::env(2, "Pump Env");
    env_mod.trigger_lane = Some(lane_id);
    project
        .apply(Edit::AddRackModulator {
            rack: bus_ref,
            modulator: env_mod,
        })
        .unwrap();
    project
        .apply(Edit::AddRackModLink {
            rack: bus_ref,
            link: RackModLink::new(
                1,
                1,
                RackModTarget::Out {
                    param: OutParam::Pan,
                },
                0.65,
            ),
        })
        .unwrap();
    project
        .apply(Edit::AddRackModLink {
            rack: bus_ref,
            link: RackModLink::new(
                2,
                2,
                RackModTarget::Effect {
                    device: fx_id,
                    param: EffectParam::Cutoff,
                },
                -0.5,
            ),
        })
        .unwrap();
    project
        .apply(Edit::AddRackModLink {
            rack: bus_ref,
            link: RackModLink::new(3, 1, RackModTarget::Send { target: ret_id }, 0.25),
        })
        .unwrap();

    // ParamRef read/write/normalize/denormalize on RackMod and RackModLink.
    let rate_addr = ParamRef::RackMod {
        rack: bus_ref,
        modulator: 1,
        param: ModuleParam::LfoRate,
    };
    let link_addr = ParamRef::RackModLink {
        rack: bus_ref,
        link: 1,
    };
    assert!(project.param_address_exists(rate_addr));
    assert!(project.param_address_exists(link_addr));
    project
        .apply(Edit::SetParam {
            address: rate_addr,
            value: 3.5,
        })
        .unwrap();
    assert!((project.read_param_native(rate_addr).unwrap() - 3.5).abs() < 1e-4);
    project
        .apply(Edit::SetParam {
            address: link_addr,
            value: -0.4,
        })
        .unwrap();
    assert!((project.read_param_native(link_addr).unwrap() + 0.4).abs() < 1e-5);
    let norm = project.normalize_param_native(link_addr, -0.4).unwrap();
    assert!((norm - 0.3).abs() < 1e-5);
    assert!((project.denormalize_param(link_addr, norm).unwrap() + 0.4).abs() < 1e-5);

    // Duplicate (from_mod, target) is rejected cleanly by validation.
    assert!(project
        .apply(Edit::AddRackModLink {
            rack: bus_ref,
            link: RackModLink::new(
                4,
                1,
                RackModTarget::Out {
                    param: OutParam::Pan
                },
                0.2
            ),
        })
        .is_err());

    // take::diff_project_edits round-trips modulators + links + params cleanly.
    let diff = crate::take::diff_project_edits(&before, &project);
    let mut replayed = before.clone();
    replayed.apply_transaction_validated(&diff).unwrap();
    assert_eq!(
        replayed.rack(bus_id).unwrap().modulators,
        project.rack(bus_id).unwrap().modulators
    );
    assert_eq!(
        replayed.rack(bus_id).unwrap().mod_links,
        project.rack(bus_id).unwrap().mod_links
    );

    // Removing the Filter FX prunes its RackModLink cleanly; removing the lane clears trigger_lane.
    project.apply(Edit::RemoveEffect { device: fx_id }).unwrap();
    assert!(project.rack(bus_id).unwrap().mod_link(2).is_none());
    assert!(project.rack(bus_id).unwrap().mod_link(1).is_some());
    project.apply(Edit::RemoveLane { id: lane_id }).unwrap();
    assert_eq!(
        project
            .rack(bus_id)
            .unwrap()
            .modulator(2)
            .unwrap()
            .trigger_lane,
        None
    );

    // Removing the LFO modulator prunes both remaining LFO links.
    project
        .apply(Edit::RemoveRackModulator {
            rack: bus_ref,
            modulator: 1,
        })
        .unwrap();
    assert!(project.rack(bus_id).unwrap().mod_links.is_empty());
}
