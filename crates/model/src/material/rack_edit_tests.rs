//! Rack modulators, links and mixer targets as the project edits and addresses them.

use crate::params::format_compiled_target_normalized;
use cadence_dsp::gain::{CHANNEL_GAIN_UNITY_NORM, MAX_CHANNEL_GAIN};
use cadence_sound::mixer::*;

#[test]
fn rack_modulators_and_links_validate_edit_prune_and_diff_cleanly() {
    use crate::material::{Edit, Project};
    use crate::params::ParamRef;
    use cadence_sound::rack::ModuleParam;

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
            )
            .unwrap(),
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
            )
            .unwrap(),
        })
        .unwrap();
    project
        .apply(Edit::AddRackModLink {
            rack: bus_ref,
            link: RackModLink::new(3, 1, RackModTarget::Send { target: ret_id }, 0.25).unwrap(),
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
            )
            .unwrap(),
        })
        .is_err());

    // take::diff_project_edits round-trips modulators + links + params cleanly.
    let diff = crate::material::diff_project_edits(&before, &project);
    let mut replayed = before.clone();
    replayed.apply_transaction(&diff).unwrap();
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

#[test]
fn out_strip_validates_plus_6db_headroom_and_formats_normalized_targets() {
    for gain in [
        0.0,
        0.5,
        1.0,
        cadence_dsp::math::db_to_lin(6.0),
        MAX_CHANNEL_GAIN,
    ] {
        OutStrip::new(gain, 0.0, RackRef::Master, Vec::new()).unwrap();
    }
    for bad in [-0.01, MAX_CHANNEL_GAIN + 0.01, f32::NAN, f32::INFINITY] {
        assert!(
            OutStrip::new(bad, 0.0, RackRef::Master, Vec::new()).is_err(),
            "gain={bad} must fail OutStrip::new"
        );
    }

    let grooves = cadence_sound::filter_patterns::FilterGrooveCatalog::empty();
    let gain_target = MixerParamTarget::Out {
        rack: RackRef::Master,
        param: OutParam::Gain,
    };
    assert_eq!(
        format_compiled_target_normalized(gain_target.into(), 0.0, &grooves),
        "-inf dB"
    );
    assert_eq!(
        format_compiled_target_normalized(gain_target.into(), CHANNEL_GAIN_UNITY_NORM, &grooves),
        "+0.0 dB"
    );
    assert_eq!(
        format_compiled_target_normalized(gain_target.into(), 1.0, &grooves),
        "+6.0 dB"
    );

    let scale_target = CompiledMixerTarget::OutGainScale {
        rack: RackRef::Master,
    };
    assert_eq!(
        format_compiled_target_normalized(scale_target, 0.75, &grooves),
        "75%"
    );
    let send_target = MixerParamTarget::Send {
        rack: RackRef::Rack(1),
        target: 2,
    };
    assert_eq!(
        format_compiled_target_normalized(send_target.into(), 0.5, &grooves),
        "50%"
    );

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
