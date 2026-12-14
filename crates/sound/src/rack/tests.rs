use super::*;
use crate::control::{Control, InstrumentParam, MarkerRef, Undrivable};
use crate::param::ParamError;
use cadence_dsp::env::TriggerMode;
use cadence_dsp::filter::FilterMode;
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;
use cadence_dsp::resonator::ResonatorMode;
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_id::{id, ModuleId, RackId, ZoneId};
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::name;
use cadence_notation::spec::{Direction, Refusal, Stride};

#[test]
fn shared_enums_roundtrip_slug_label_and_parse_aliases() {
    // FilterMode: both "low_pass_6" and "low_pass6" parse cleanly.
    for (i, &mode) in FilterMode::ALL.iter().enumerate() {
        assert_eq!(mode.to_index(), i);
        assert_eq!(FilterMode::from_index(i), mode);
        assert_eq!(FilterMode::parse(mode.slug()), Some(mode));
        assert_eq!(FilterMode::parse(mode.label()), Some(mode));
        assert_eq!(FilterMode::parse(&i.to_string()), Some(mode));
    }
    assert_eq!(FilterMode::parse("low_pass6"), Some(FilterMode::LowPass6));
    assert_eq!(FilterMode::parse("low_pass_6"), Some(FilterMode::LowPass6));
    assert_eq!(FilterMode::parse("lp12"), Some(FilterMode::LowPass));

    for (i, &w) in Waveform::ALL.iter().enumerate() {
        assert_eq!(Waveform::from_index(i), w);
        assert_eq!(Waveform::parse(w.slug()), Some(w));
    }

    for (i, &rm) in ResonatorMode::ALL.iter().enumerate() {
        assert_eq!(rm.to_index(), i);
        assert_eq!(ResonatorMode::from_index(i), rm);
        assert_eq!(ResonatorMode::parse(rm.slug()), Some(rm));
        assert_eq!(ResonatorMode::parse(rm.label()), Some(rm));
    }
    for (i, &s) in LfoShape::ALL.iter().enumerate() {
        assert_eq!(LfoShape::from_index(i), s);
        assert_eq!(LfoShape::parse(s.slug()), Some(s));
    }
    for (i, &m) in VoiceMode::ALL.iter().enumerate() {
        assert_eq!(VoiceMode::from_index(i), m);
        assert_eq!(VoiceMode::parse(m.slug()), Some(m));
    }
    for (i, &p) in PitchTracking::ALL.iter().enumerate() {
        assert_eq!(PitchTracking::from_index(i), p);
        assert_eq!(PitchTracking::parse(p.slug()), Some(p));
    }
    for (i, &t) in TriggerMode::ALL.iter().enumerate() {
        assert_eq!(TriggerMode::from_index(i), t);
        assert_eq!(TriggerMode::parse(t.slug()), Some(t));
    }
    for (i, &n) in NoiseColor::ALL.iter().enumerate() {
        assert_eq!(NoiseColor::from_index(i), n);
        assert_eq!(NoiseColor::parse(n.slug()), Some(n));
    }
    for (i, &l) in SampleLoopMode::ALL.iter().enumerate() {
        assert_eq!(SampleLoopMode::from_index(i), l);
        assert_eq!(SampleLoopMode::parse(l.slug()), Some(l));
    }
    for &tag in ModuleKindTag::ALL {
        assert_eq!(ModuleKindTag::parse(tag.slug()), Some(tag));
    }
}

#[test]
fn all_templates_and_demo_racks_validate_and_compile() {
    let racks = [
        ("default_synth", RackPatch::default_synth()),
        ("default_sampler", RackPatch::default_sampler()),
        ("default_kit", RackPatch::default_kit()),
        ("blank_modular", RackPatch::blank_modular()),
        ("acid_303", RackPatch::acid_303()),
        ("demo_lead", RackPatch::demo_lead()),
        ("demo_bass", RackPatch::demo_bass()),
        ("demo_kick", RackPatch::demo_kick()),
    ];
    for (name, rack) in racks {
        rack.validate()
            .unwrap_or_else(|e| panic!("{name} failed validate: {e:#}"));
        for zone in rack.zones() {
            let graph = compile_zone_graph(zone)
                .unwrap_or_else(|e| panic!("{name} zone '{}' failed compile: {e:#}", zone.name()));
            assert!(!graph.has_feedback(), "{name} should be acyclic");
            for c in graph.cables.iter() {
                assert!(
                    c.from_slot < c.to_slot,
                    "{name}: forward cable must satisfy from_slot < to_slot"
                );
            }
            assert_eq!(graph.column_layout.len(), graph.ops.len());
            for (slot, op) in graph.ops.iter().enumerate() {
                assert_eq!(graph.slot_for_module(op.module_id), Some(slot));
                assert_eq!(graph.column_layout[slot], op.kind.column());
            }
        }
    }

    // Check lifetime_envs specifically on default_synth (1 amp env) and demo_kick (2 parallel amp envs).
    let synth = RackPatch::default_synth();
    assert_eq!(
        synth
            .panel_pins()
            .iter()
            .map(PanelPin::display_label)
            .collect::<Vec<_>>(),
        vec![
            "Cutoff", "Res", "Env Mod", "Drive", "Attack", "Decay", "Sustain", "Release", "Pan",
            "Wave",
        ],
        "default_synth Quick Panel must put Cutoff first and continuous controls ahead of discrete Wave"
    );
    let g_synth = compile_zone_graph(synth.first_zone()).unwrap();
    assert_eq!(g_synth.lifetime_envs.len(), 1);
    assert_eq!(
        g_synth.ops[usize::from(g_synth.lifetime_envs[0])].module_id,
        m!(4),
        "only Amp Env (#4) gates default_synth lifetime, not Filter Env (#5)"
    );

    let kick = RackPatch::demo_kick();
    let g_kick = compile_zone_graph(kick.first_zone()).unwrap();
    assert_eq!(
        g_kick.lifetime_envs.len(),
        2,
        "demo_kick has 2 parallel amp envelopes (Body Amp #5 + Click Env #8), not Pitch Env (#2)"
    );
}

#[test]
fn dag_compiler_handles_feedback_cycles_and_self_loops_deterministically() {
    let mut rack = RackPatch::default_synth();
    rack.try_edit_zone_at(0, |zone| {
        // Add Drive module (#7) and create a cycle: Filter (#2) -> Drive (#7) -> Filter (#2),
        // plus a self-FM loop: VCO 1 (#1) -> VCO 1 (#1) FmIn!
        zone.add_module(RackModule::new(
            m!(7),
            name!("Drive"),
            ModuleKind::Drive(DriveModule::default()),
        ))?;
        zone.add_cable(PatchCable::new(c!(10), m!(2), m!(7), InPort::In, 0.8))?;
        zone.add_cable(PatchCable::new(c!(11), m!(7), m!(2), InPort::In, -0.35))?;
        zone.add_cable(PatchCable::new(c!(12), m!(1), m!(1), InPort::FmIn, 0.25))
    })
    .unwrap();
    rack.validate().unwrap();

    let graph = compile_zone_graph(rack.first_zone()).unwrap();
    assert!(graph.has_feedback());
    assert_eq!(graph.ops.len(), rack.first_zone().modules().len());

    // Self-loop cable #12 MUST be marked feedback == true (from_slot == to_slot).
    let self_idx = graph.cable_index_for_id(c!(12)).unwrap();
    assert!(graph.cables[self_idx].feedback);
    assert_eq!(
        graph.cables[self_idx].from_slot,
        graph.cables[self_idx].to_slot
    );

    // Exactly one of the Filter<->Drive pair (#10 or #11) must be marked feedback == true!
    let c10 = graph.cables[graph.cable_index_for_id(c!(10)).unwrap()];
    let c11 = graph.cables[graph.cable_index_for_id(c!(11)).unwrap()];
    assert_ne!(
        c10.feedback, c11.feedback,
        "exactly one edge in a 2-cycle must be a z^-1 feedback edge"
    );
    // Every compiled cable must uphold the invariant: feedback == (from_slot >= to_slot).
    for c in graph.cables.iter() {
        assert_eq!(c.feedback, c.from_slot >= c.to_slot);
    }
}

#[test]
fn validation_rejects_port_mismatches_missing_or_duplicate_out_and_bad_pins() {
    // 1. Missing Out module rejected at construction and removal.
    assert!(RackZone::from_spec(RackZoneSpec::default()).is_err());
    let mut no_out = RackPatch::blank_modular();
    assert!(no_out
        .try_edit_zone_at(0, |z| z.remove_module(m!(1)))
        .is_err());

    // 2. Duplicate Out module rejected at mutator boundary.
    let mut two_outs = RackPatch::blank_modular();
    assert!(two_outs
        .try_edit_zone_at(0, |z| z.add_module(RackModule::new(
            m!(2),
            name!("Out 2"),
            ModuleKind::Out(OutModule::default()),
        )))
        .is_err());

    // 3. Cable originating from Out module rejected.
    let mut from_out = RackPatch::default_synth();
    assert!(from_out
        .try_edit_zone_at(0, |z| z.add_cable(PatchCable::new(
            c!(99),
            m!(6),
            m!(2),
            InPort::In,
            0.5
        )))
        .is_err());

    // 4. Incompatible port connections rejected across module kinds.
    let mut bad_port = RackPatch::default_synth();
    // VCO rejects InPort::In
    assert!(bad_port
        .try_edit_zone_at(0, |z| z.add_cable(PatchCable::new(
            c!(99),
            m!(4),
            m!(1),
            InPort::In,
            0.5
        )))
        .is_err());

    // LoFi rejects InPort::Cv
    let mut bad_lofi = RackPatch::default_synth();
    bad_lofi
        .try_edit_zone_at(0, |z| {
            z.add_module(RackModule::new(
                m!(7),
                name!("LoFi"),
                ModuleKind::LoFi(LoFiModule::default()),
            ))
        })
        .unwrap();
    assert!(bad_lofi
        .try_edit_zone_at(0, |z| z.add_cable(PatchCable::new(
            c!(99),
            m!(4),
            m!(7),
            InPort::Cv,
            0.5
        )))
        .is_err());

    // Resonator accepts In / PitchCv / Cv, rejects FmIn, and caps at MAX_RESONATORS_PER_ZONE.
    let mut res_ok = RackPatch::default_synth();
    res_ok
        .try_edit_zone_at(0, |z| {
            z.add_module(RackModule::new(
                m!(7),
                name!("Plate"),
                ModuleKind::Resonator(ResonatorModule::default()),
            ))?;
            z.add_cable(PatchCable::new(c!(90), m!(1), m!(7), InPort::In, 1.0))?;
            z.add_cable(PatchCable::new(c!(91), m!(4), m!(7), InPort::Cv, 0.35))?;
            z.add_cable(PatchCable::new(c!(92), m!(4), m!(7), InPort::PitchCv, 12.0))
        })
        .unwrap();
    assert!(res_ok.validate().is_ok());

    let mut bad_res_port = res_ok.clone();
    assert!(bad_res_port
        .try_edit_zone_at(0, |z| z.add_cable(PatchCable::new(
            c!(93),
            m!(1),
            m!(7),
            InPort::FmIn,
            0.5
        )))
        .is_err());

    let mut too_many_res = RackPatch::default_synth();
    for _ in 0..MAX_RESONATORS_PER_ZONE {
        too_many_res
            .try_edit_zone_at(0, |z| {
                z.add_module(RackModule::new(
                    z.next_module_id().unwrap(),
                    name!("Res"),
                    ModuleKind::Resonator(ResonatorModule::default()),
                ))
            })
            .unwrap();
    }
    assert!(too_many_res
        .try_edit_zone_at(0, |z| z.add_module(RackModule::new(
            z.next_module_id().unwrap(),
            name!("Overflow Res"),
            ModuleKind::Resonator(ResonatorModule::default()),
        )))
        .is_err());

    // 5. Out-of-range cable amount & NaN rejected.
    let mut bad_amt = RackPatch::default_synth();
    let c0 = bad_amt.first_zone().cables()[0].id;
    assert!(bad_amt
        .try_edit_zone_at(0, |z| z.set_cable_amount(c0, 5.0))
        .is_err()); // Audio In max is 2.0
    assert!(bad_amt
        .try_edit_zone_at(0, |z| z.set_cable_amount(c0, f32::NAN))
        .is_err());

    // 6. Invalid PanelPin (wrong param for module kind or missing module) rejected.
    let mut bad_pin = RackPatch::default_synth();
    assert!(bad_pin
        .pin_control(
            PanelPin::module(z!(1), m!(1), ModuleParam::Cutoff, Some(name!("Wrong"))),
            None
        )
        .is_err());

    // 7. Boundary rejections on RackZone, VoiceSettings, and RackPatch constructors/mutators.
    assert!(VoiceSettings::default().with_glide_ms(-1.0).is_err());
    assert!(VoiceSettings::default().with_glide_ms(f32::NAN).is_err());
    assert!(VoiceSettings::default().with_glide_ms(2_500.0).is_err());

    let valid_zone_spec = RackZone::blank_sample(z!(1), name!("Pad")).into_spec();
    assert!(RackZone::from_spec(RackZoneSpec {
        low_midi: 70,
        high_midi: 60,
        ..valid_zone_spec.clone()
    })
    .is_err());
    assert!(RackZone::from_spec(RackZoneSpec {
        high_midi: 128,
        ..valid_zone_spec.clone()
    })
    .is_err());
    assert!(RackZone::from_spec(RackZoneSpec {
        low_vel: 0.8,
        high_vel: 0.2,
        ..valid_zone_spec.clone()
    })
    .is_err());
    assert!(RackZone::from_spec(RackZoneSpec {
        low_vel: f32::NAN,
        ..valid_zone_spec.clone()
    })
    .is_err());
    assert!(RackZone::from_spec(RackZoneSpec {
        choke_group: Some(0),
        ..valid_zone_spec.clone()
    })
    .is_err());
    assert!(RackZone::from_spec(RackZoneSpec {
        choke_group: Some(MAX_CHOKE_GROUPS + 1),
        ..valid_zone_spec.clone()
    })
    .is_err());
    assert!(RackZone::from_spec(RackZoneSpec {
        gain_db: f32::INFINITY,
        ..valid_zone_spec.clone()
    })
    .is_err());

    assert!(RackPatch::from_spec(RackPatchSpec::default()).is_err()); // empty zones
    let overfull: Vec<RackZone> = (1..=(MAX_ZONES + 1) as u16)
        .map(|number| RackZone::blank_sample(ZoneId::new(number).unwrap(), name!("Z")))
        .collect();
    assert!(RackPatch::from_zones(Some(name!("Overfull")), overfull).is_err());
    assert!(RackPatch::from_zones(
        Some(name!("Dup")),
        vec![
            RackZone::blank_sample(z!(1), name!("A")),
            RackZone::blank_sample(z!(1), name!("B")),
        ]
    )
    .is_err());
    let mut single = RackPatch::default_synth();
    assert!(single.remove_zone(z!(1)).is_err());
    let own = |param| InstrumentParam::Rack { param };
    assert_eq!(
        single.set_param(own(RackParam::Cutoff), f32::NAN),
        Err(ParamError::Refused(Refusal::NotFinite))
    );
    assert!(single.set_param(own(RackParam::Gain), 100.0).is_err());
    assert!(single.set_param(own(RackParam::Pan), 2.0).is_err());
    assert_eq!(single, RackPatch::default_synth());
}

#[test]
fn a_nudged_module_parameter_is_still_one_its_module_accepts() {
    for &tag in ModuleKindTag::ALL {
        for &param in tag.params() {
            // A fresh module each time: turning a sampler's looping on also
            // releases its one-shot, so one parameter can move another.
            let mut kind = tag.default_kind();
            let spec = tag.spec(param).unwrap();
            let held = kind.param(param).unwrap();
            assert_eq!(spec.default(), held);
            assert!((0.0..=1.0).contains(&spec.normalize(held)));
            assert!(!spec.write(held).is_empty());
            for direction in [Direction::Up, Direction::Down] {
                let next = spec.nudge(held, direction, Stride::Fine);
                kind.set_param(param, next)
                    .unwrap_or_else(|e| panic!("{tag:?}.{param:?} nudged to {next}: {e}"));
                kind.validate()
                    .unwrap_or_else(|e| panic!("{tag:?}.{param:?} at {next}: {e:#}"));
            }
        }
    }
}

#[test]
fn a_rack_answers_for_every_address_on_it_and_for_no_other() {
    let mut acid = RackPatch::acid_303();
    let depth = InstrumentParam::Cable {
        zone: z!(1),
        cable: c!(5),
    };
    assert!((acid.param(depth).unwrap() - 3.2).abs() < 1e-5);
    acid.set_param(depth, -1.5).unwrap();
    assert_eq!(acid.spec(depth).unwrap().write(-1.5), "-1.50 oct");
    acid.set_position(depth, 1.0);
    assert_eq!(
        acid.param(depth),
        Some(acid.spec(depth).unwrap().span().high)
    );

    let zone = acid.zones()[0].clone();
    for module in zone.modules() {
        for &param in ModuleParam::ALL.iter() {
            let at = InstrumentParam::Module {
                zone: zone.id(),
                module: module.id,
                param,
            };
            let on_faceplate = module.kind.params().contains(&param);
            assert_eq!(acid.spec(at).is_some(), on_faceplate);
            assert_eq!(acid.param(at).is_some(), on_faceplate);
            assert_eq!(acid.contains(at.into()), on_faceplate);
            if !on_faceplate {
                assert_eq!(acid.set_param(at, 0.0), Err(ParamError::Absent));
            }
        }
    }
    let before = acid.clone();
    for missing in [
        InstrumentParam::Cable {
            zone: z!(1),
            cable: c!(99),
        },
        InstrumentParam::Cable {
            zone: z!(9),
            cable: c!(5),
        },
        InstrumentParam::Zone {
            zone: z!(9),
            param: ZoneParam::Gain,
        },
    ] {
        assert!(acid.spec(missing).is_none());
        assert_eq!(acid.param(missing), None);
        assert_eq!(acid.set_param(missing, 0.0), Err(ParamError::Absent));
        acid.set_position(missing, 0.5);
        assert_eq!(acid.drivable(missing.into()), Err(Undrivable::Absent));
    }
    assert_eq!(acid, before);
}

#[test]
fn only_what_a_sounding_voice_can_take_up_may_be_driven() {
    let rack = RackPatch::default_synth();
    for &param in ZoneParam::ALL.iter() {
        let control = Control::Param(InstrumentParam::Zone { zone: z!(1), param });
        let expected = if param.policy().is_automatable() {
            Ok(())
        } else {
            Err(Undrivable::Structural)
        };
        assert_eq!(rack.drivable(control), expected, "{param:?}");
    }
    assert_eq!(
        rack.drivable(
            InstrumentParam::Rack {
                param: RackParam::Cutoff
            }
            .into()
        ),
        Ok(())
    );
}

#[test]
fn a_rack_moves_a_samplers_marker_without_changing_how_it_loops() {
    let mut rack = RackPatch::from_zones(
        Some(name!("Kit")),
        vec![RackZone::blank_sample(z!(1), name!("A"))],
    )
    .unwrap();
    let module = rack.sampler_modules().next().unwrap().2;
    let at = MarkerRef {
        zone: z!(1),
        module,
        marker: SampleMarker::LoopEnd,
    };
    assert!(rack.contains(at.into()));
    assert_eq!(rack.marker(at, 0), None);
    assert_eq!(rack.move_marker(at, 5_000, 0), None);
    assert_eq!(rack.marker(at, 10_000).unwrap().frame(), 10_000);

    assert_eq!(rack.move_marker(at, 5_000, 10_000), Some(5_000));
    let sampler = rack.zone(z!(1)).unwrap().sampler(module).unwrap();
    assert_eq!(sampler.params.loop_mode, SampleLoopMode::Off);
    assert_eq!(sampler.params.loop_end, 5_000);
    assert_eq!(rack.marker(at, 10_000).unwrap().frame(), 5_000);

    let elsewhere = MarkerRef {
        module: m!(99),
        ..at
    };
    assert!(!rack.contains(elsewhere.into()));
    assert_eq!(rack.marker(elsewhere, 10_000), None);
    assert_eq!(rack.move_marker(elsewhere, 1, 10_000), None);
}

#[test]
fn module_sample_key_is_collision_free_and_multisample_auto_splits_roots() {
    let key = |rack: u64, zone, module| ModuleSampleKey {
        rack: RackId::new(rack).unwrap(),
        zone,
        module,
    };
    let (first, second) = (ModuleId::FIRST, id!(ModuleId(2)));
    let k1 = key(1, ZoneId::FIRST, first);
    for other in [
        key(1, ZoneId::FIRST, second),
        key(1, id!(ZoneId(2)), first),
        key(2, ZoneId::FIRST, first),
        key((1 << 31) + 1, ZoneId::FIRST, first),
    ] {
        assert_ne!(k1, other);
    }

    let entries = vec![
        (
            "Strings C3".into(),
            "strings_c3.wav".into(),
            crate::sample::SampleMetadata::default(),
            48_000,
        ),
        (
            "Strings C4".into(),
            "strings_c4.wav".into(),
            crate::sample::SampleMetadata::default(),
            48_000,
        ),
        (
            "Strings C5".into(),
            "strings_c5.wav".into(),
            crate::sample::SampleMetadata::default(),
            48_000,
        ),
    ];
    let rack = RackPatch::from_multisample_entries(&entries).unwrap();
    assert_eq!(rack.zones().len(), 3);
    assert_eq!(rack.zones()[0].low_midi(), 0);
    assert_eq!(rack.zones()[0].root_midi(), 48);
    assert_eq!(rack.zones()[1].root_midi(), 60);
    assert_eq!(rack.zones()[2].root_midi(), 72);
    assert_eq!(rack.zones()[2].high_midi(), 127);
    assert_eq!(rack.zones()[0].high_midi() + 1, rack.zones()[1].low_midi());
    assert_eq!(rack.zones()[1].high_midi() + 1, rack.zones()[2].low_midi());
    assert_eq!(rack.sampler_modules().count(), 3);
}

#[test]
fn compiled_post_gate_tail_slots_track_frontier_env_gated_vcas() {
    let make_zone = |modules: Vec<RackModule>, cables: Vec<PatchCable>| -> RackZone {
        RackZone::from_spec(RackZoneSpec {
            name: name!("GateTest"),
            modules,
            cables,
            ..RackZoneSpec::default()
        })
        .unwrap()
    };

    // 1. Out.Cv strictly driven by lifetime Env: env_gated_vcas is empty and only Out is post-gate,
    //    even if an upstream VCA exists in series.
    let z_out_cv = make_zone(
        vec![
            RackModule::new(m!(1), name!("Vco"), ModuleKind::Vco(VcoModule::default())),
            RackModule::new(m!(2), name!("UpVca"), ModuleKind::Vca(VcaModule::default())),
            RackModule::new(m!(3), name!("Env"), ModuleKind::Env(EnvModule::default())),
            RackModule::new(m!(4), name!("Out"), ModuleKind::Out(OutModule::default())),
        ],
        vec![
            PatchCable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
            PatchCable::new(c!(2), m!(3), m!(2), InPort::Cv, 1.0),
            PatchCable::new(c!(3), m!(2), m!(4), InPort::In, 1.0),
            PatchCable::new(c!(4), m!(3), m!(4), InPort::Cv, 1.0),
        ],
    );
    let g_out = compile_zone_graph(&z_out_cv).unwrap();
    assert!(g_out.env_gated_vcas.is_empty());
    assert_eq!(g_out.post_gate_tail_slots.as_ref(), &[g_out.out_slot]);

    // 2. Chained VCAs (Vca1 -> Vca2 -> Out): only frontier Vca2 is recorded in env_gated_vcas.
    let z_chain = make_zone(
        vec![
            RackModule::new(m!(1), name!("Vco"), ModuleKind::Vco(VcoModule::default())),
            RackModule::new(m!(2), name!("Vca1"), ModuleKind::Vca(VcaModule::default())),
            RackModule::new(m!(3), name!("Vca2"), ModuleKind::Vca(VcaModule::default())),
            RackModule::new(m!(4), name!("Env"), ModuleKind::Env(EnvModule::default())),
            RackModule::new(m!(5), name!("Out"), ModuleKind::Out(OutModule::default())),
        ],
        vec![
            PatchCable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
            PatchCable::new(c!(2), m!(4), m!(2), InPort::Cv, 1.0),
            PatchCable::new(c!(3), m!(2), m!(3), InPort::In, 1.0),
            PatchCable::new(c!(4), m!(4), m!(3), InPort::Cv, 1.0),
            PatchCable::new(c!(5), m!(3), m!(5), InPort::In, 1.0),
        ],
    );
    let g_chain = compile_zone_graph(&z_chain).unwrap();
    let vca2_slot = g_chain.slot_for_module(m!(3)).unwrap() as u8;
    assert_eq!(g_chain.env_gated_vcas.as_ref(), &[vca2_slot]);
    assert_eq!(g_chain.post_gate_tail_slots.as_ref(), &[g_chain.out_slot]);

    // 3. Diamond with ungated parallel branch retains shared upstream Resonator in post_gate_tail_slots.
    let z_diamond = make_zone(
        vec![
            RackModule::new(m!(1), name!("Vco"), ModuleKind::Vco(VcoModule::default())),
            RackModule::new(
                m!(2),
                name!("Res"),
                ModuleKind::Resonator(ResonatorModule::default()),
            ),
            RackModule::new(m!(3), name!("Vca"), ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                m!(4),
                name!("Flt"),
                ModuleKind::Filter(FilterModule::default()),
            ),
            RackModule::new(m!(5), name!("Env"), ModuleKind::Env(EnvModule::default())),
            RackModule::new(m!(6), name!("Out"), ModuleKind::Out(OutModule::default())),
        ],
        vec![
            PatchCable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
            PatchCable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
            PatchCable::new(c!(3), m!(5), m!(3), InPort::Cv, 1.0),
            PatchCable::new(c!(4), m!(3), m!(6), InPort::In, 1.0),
            PatchCable::new(c!(5), m!(2), m!(4), InPort::In, 1.0),
            PatchCable::new(c!(6), m!(4), m!(6), InPort::In, 1.0),
        ],
    );
    let g_dia = compile_zone_graph(&z_diamond).unwrap();
    let res_slot = g_dia.slot_for_module(m!(2)).unwrap() as u8;
    let flt_slot = g_dia.slot_for_module(m!(4)).unwrap() as u8;
    assert!(g_dia.post_gate_tail_slots.contains(&res_slot));
    assert!(g_dia.post_gate_tail_slots.contains(&flt_slot));

    // 4. VCA driven by both Env and LFO on Cv is NOT strictly env-gated.
    let z_mixed = make_zone(
        vec![
            RackModule::new(m!(1), name!("Vco"), ModuleKind::Vco(VcoModule::default())),
            RackModule::new(
                m!(2),
                name!("Res"),
                ModuleKind::Resonator(ResonatorModule::default()),
            ),
            RackModule::new(m!(3), name!("Vca"), ModuleKind::Vca(VcaModule::default())),
            RackModule::new(m!(4), name!("Env"), ModuleKind::Env(EnvModule::default())),
            RackModule::new(m!(5), name!("Lfo"), ModuleKind::Lfo(LfoModule::default())),
            RackModule::new(m!(6), name!("Out"), ModuleKind::Out(OutModule::default())),
        ],
        vec![
            PatchCable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
            PatchCable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
            PatchCable::new(c!(3), m!(4), m!(3), InPort::Cv, 1.0),
            PatchCable::new(c!(4), m!(5), m!(3), InPort::Cv, 0.5),
            PatchCable::new(c!(5), m!(3), m!(6), InPort::In, 1.0),
        ],
    );
    let g_mixed = compile_zone_graph(&z_mixed).unwrap();
    let res_slot_m = g_mixed.slot_for_module(m!(2)).unwrap() as u8;
    assert!(g_mixed.env_gated_vcas.is_empty());
    assert!(!g_mixed.out_env_gated);
    assert!(g_mixed.post_gate_tail_slots.contains(&res_slot_m));
    assert!(g_out.out_env_gated);
    assert!(!g_chain.out_env_gated);
    assert!(!g_dia.out_env_gated);

    // 5. Post-VCA LoFi module is tracked in post_gate_tail_slots so ZOH tail settles cleanly.
    let z_lofi = make_zone(
        vec![
            RackModule::new(m!(1), name!("Vco"), ModuleKind::Vco(VcoModule::default())),
            RackModule::new(m!(2), name!("Vca"), ModuleKind::Vca(VcaModule::default())),
            RackModule::new(m!(3), name!("Env"), ModuleKind::Env(EnvModule::default())),
            RackModule::new(
                m!(4),
                name!("LoFi"),
                ModuleKind::LoFi(LoFiModule::default()),
            ),
            RackModule::new(m!(5), name!("Out"), ModuleKind::Out(OutModule::default())),
        ],
        vec![
            PatchCable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
            PatchCable::new(c!(2), m!(3), m!(2), InPort::Cv, 1.0),
            PatchCable::new(c!(3), m!(2), m!(4), InPort::In, 1.0),
            PatchCable::new(c!(4), m!(4), m!(5), InPort::In, 1.0),
        ],
    );
    let g_lofi = compile_zone_graph(&z_lofi).unwrap();
    let lofi_slot = g_lofi.slot_for_module(m!(4)).unwrap() as u8;
    assert!(g_lofi.post_gate_tail_slots.contains(&lofi_slot));
}

#[test]
fn a_zone_holds_each_of_its_parameters_within_what_its_specification_accepts() {
    let mut zone = RackZone::blank_sample(z!(1), name!("A"));
    for &param in ZoneParam::ALL.iter() {
        let spec = param.spec();
        let held = zone.param(param);
        spec.check(held).unwrap();
        for position in [0.0, 1.0] {
            zone.set_position(param, position);
            assert_eq!(spec.normalize(zone.param(param)), position, "{param:?}");
        }
        zone.set_param(param, held).unwrap();
        assert_eq!(zone.param(param), held);
    }
    assert_eq!(zone, RackZone::blank_sample(z!(1), name!("A")));
    assert!(zone.set_param(ZoneParam::Gain, 100.0).is_err());
    assert_eq!(
        zone.set_param(ZoneParam::Glide, f32::NAN),
        Err(Refusal::NotFinite)
    );
    assert_eq!(zone, RackZone::blank_sample(z!(1), name!("A")));

    assert!(ZoneParam::VoiceMode.spec().is_discrete());
    assert!(ZoneParam::Legato.spec().is_discrete());
    assert!(!ZoneParam::Gain.spec().is_discrete());
    assert!(!ZoneParam::Pan.spec().is_discrete());
}

#[test]
fn rack_module_bypass_and_zone_mute_solo_invariants() {
    let mut patch = RackPatch::default_synth();
    // Out module cannot be bypassed.
    let out_id = patch.first_zone().out_module().unwrap().id;
    assert!(patch
        .try_edit_zone_at(0, |z| z.set_module_bypass(out_id, true))
        .is_err());

    // Bypassing the Amp Env or VCA updates compiled lifetime_envs / env_gated_vcas cleanly.
    let base_graph = compile_zone_graph(patch.first_zone()).unwrap();
    assert!(!base_graph.lifetime_envs.is_empty());
    let vca_id = patch
        .first_zone()
        .modules()
        .iter()
        .find(|m| m.kind.tag() == ModuleKindTag::Vca)
        .unwrap()
        .id;
    patch
        .try_edit_zone_at(0, |z| z.set_module_bypass(vca_id, true))
        .unwrap();
    patch.validate().unwrap();
    let bypassed_vca_graph = compile_zone_graph(patch.first_zone()).unwrap();
    assert!(bypassed_vca_graph.env_gated_vcas.is_empty());
    assert!(bypassed_vca_graph.lifetime_envs.is_empty());

    // Zone mute / solo audibility rules: solo overrides mute across sibling zones.
    let mut kit = RackPatch::default_synth_kit();
    assert!(kit.zones().len() >= 3);
    assert!(kit.zone_audible(&kit.zones()[0]));
    kit.edit_zone_at(0, |z| z.muted = true).unwrap();
    assert!(!kit.zone_audible(&kit.zones()[0]));
    assert!(kit.zone_audible(&kit.zones()[1]));
    kit.edit_zone_at(0, |z| z.solo = true).unwrap();
    assert!(kit.zone_audible(&kit.zones()[0]));
    assert!(!kit.zone_audible(&kit.zones()[1]));
}
