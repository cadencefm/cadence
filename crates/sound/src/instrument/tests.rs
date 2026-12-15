use super::graph;
use super::*;
use crate::control::{Control, InstrumentParam, MarkerRef, Undrivable};
use crate::param::ParamError;
use cadence_dsp::env::TriggerMode;
use cadence_dsp::filter::FilterMode;
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;
use cadence_dsp::resonator::ResonatorMode;
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_id::ZoneId;
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::name;
use cadence_notation::spec::{Direction, Refusal, Span, Stride};

/// A module of a kind, as a new one is.
fn module(id: cadence_id::ModuleId, name: PartName, kind: ModuleKindTag) -> Module {
    Module::new(id, name, kind.default_kind())
}

/// Every instrument that is built in, by what makes it.
fn built_in() -> [(&'static str, Instrument); 9] {
    [
        ("default_synth", Instrument::default_synth()),
        ("default_sampler", Instrument::default_sampler()),
        ("default_kit", Instrument::default_kit()),
        ("default_synth_kit", Instrument::default_synth_kit()),
        ("blank_modular", Instrument::blank_modular()),
        ("acid_303", Instrument::acid_303()),
        ("demo_lead", Instrument::demo_lead()),
        ("demo_bass", Instrument::demo_bass()),
        ("demo_kick", Instrument::demo_kick()),
    ]
}

#[test]
fn a_choice_reads_back_from_its_slug_its_label_and_its_number() {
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
    for &template in RackTemplate::ALL {
        assert_eq!(RackTemplate::parse(template.slug()), Some(template));
    }
}

#[test]
fn every_built_in_instrument_is_made_of_its_parts_and_runs_forward() {
    for (name, rack) in built_in() {
        // The parts make the instrument again, so nothing in it got past a check.
        let mut again = Instrument::new(rack.kit_name().cloned(), rack.zones().to_vec()).unwrap();
        assert_eq!(again.set_pins(rack.panel_pins().to_vec()), Ok(Vec::new()));
        assert_eq!(again, rack, "{name}");

        for (_, zone) in rack.zones() {
            let graph = zone.graph();
            assert_eq!(
                Graph::new(graph.modules().to_vec(), graph.cables().to_vec()).as_ref(),
                Ok(graph),
                "{name}"
            );
            let compiled = graph.compiled();
            assert!(!compiled.has_feedback(), "{name} has no loop");
            for c in compiled.cables() {
                assert!(c.from_slot < c.to_slot, "{name}: a cable runs forward");
            }
            assert_eq!(compiled.cables().len(), graph.cables().len());
            for (slot, op) in compiled.ops().iter().enumerate() {
                assert_eq!(compiled.slot_for_module(op.module_id), Some(slot));
            }
            assert_eq!(
                compiled.ops()[compiled.out_slot()].module_id,
                graph.out().id
            );
        }
    }
    for &template in RackTemplate::ALL {
        let made = Instrument::from_template(template);
        assert!(built_in().iter().any(|(_, built)| *built == made));
    }
    assert_eq!(Instrument::default(), Instrument::default_synth());
}

#[test]
fn the_envelopes_that_open_the_way_out_decide_when_a_voice_is_over() {
    let synth = Instrument::default_synth();
    assert_eq!(
        synth
            .panel_pins()
            .iter()
            .map(PanelPin::display_label)
            .collect::<Vec<_>>(),
        [
            "Cutoff", "Res", "Env Mod", "Drive", "Attack", "Decay", "Sustain", "Release", "Pan",
            "Wave",
        ],
    );
    // The amp envelope, and not the filter's.
    let compiled = synth.first().1.graph().compiled();
    assert_eq!(compiled.lifetime_envs().len(), 1);
    assert_eq!(
        compiled.ops()[usize::from(compiled.lifetime_envs()[0])].module_id,
        m!(4)
    );
    // The kick's body and its click, and not its pitch envelope.
    let kick = Instrument::demo_kick();
    assert_eq!(kick.first().1.graph().compiled().lifetime_envs().len(), 2);
}

#[test]
fn a_module_a_graph_takes_holds_each_value_as_its_parameter_holds_it() {
    let mut tried = 0;
    for tag in [
        ModuleKindTag::Vco,
        ModuleKindTag::Lfo,
        ModuleKindTag::Filter,
    ] {
        for &param in tag.params() {
            let value = tag.default_kind().param(param).unwrap();
            let given = value.next_up();
            if param.spec().check(given) != Ok(value) {
                continue;
            }
            tried += 1;
            let mut kind = tag.default_kind();
            kind.settings_mut().store(param, given);
            let mut rack = Instrument::default_synth();
            let added = rack.change_zone(z!(1), |zone| {
                zone.graph_mut()
                    .add_module(Module::new(m!(7), name!("Added"), kind))
            });
            assert_eq!(added, Some(Ok(())), "{tag:?}.{param:?}");
            let held = rack.first().1.graph().module_param(m!(7), param);
            assert_eq!(held, Some(value), "{tag:?}.{param:?}");
        }
    }
    assert!(tried > 0);
}

#[test]
fn minus_nought_is_held_as_nought_wherever_an_instrument_holds_it() {
    let mut common = Common::default();
    assert_eq!(common.set_param(RackParam::Pan, -0.0), Ok(()));
    assert!(common.param(RackParam::Pan).is_sign_positive());
    let voice = VoiceSettings::default().with_glide_ms(-0.0);
    assert!(voice.is_ok_and(|voice| voice.glide_ms().is_sign_positive()));
    let centred = |param: ZoneParam| match param {
        ZoneParam::Pan => -0.0,
        _ => param.spec().default(),
    };
    let playing = Playing::with(centred);
    assert!(playing.is_ok_and(|playing| playing.param(ZoneParam::Pan).is_sign_positive()));
    let mut rack = Instrument::default_synth();
    let fm = Cable::new(c!(12), m!(1), m!(1), InPort::FmIn, -0.0);
    let patched = rack.change_zone(z!(1), |zone| zone.graph_mut().add_cable(fm));
    assert_eq!(patched, Some(Ok(())));
    let held = rack
        .first()
        .1
        .graph()
        .cable(c!(12))
        .map(|cable| cable.amount);
    assert!(held.is_some_and(f32::is_sign_positive));
}

#[test]
fn a_cable_that_closes_a_loop_carries_the_sample_before() {
    let mut rack = Instrument::default_synth();
    // The filter through a drive and back, and the oscillator into its own FM.
    let patched = rack.change_zone(z!(1), |zone| {
        let graph = zone.graph_mut();
        graph.add_module(module(m!(7), name!("Drive"), ModuleKindTag::Drive))?;
        graph.add_cable(Cable::new(c!(10), m!(2), m!(7), InPort::In, 0.8))?;
        graph.add_cable(Cable::new(c!(11), m!(7), m!(2), InPort::In, -0.35))?;
        graph.add_cable(Cable::new(c!(12), m!(1), m!(1), InPort::FmIn, 0.25))
    });
    assert_eq!(patched, Some(Ok(())));

    // The order is the one a graph made of the same modules and cables has.
    let graph = rack.first().1.graph();
    let compiled = graph.compiled();
    let again = Graph::new(graph.modules().to_vec(), graph.cables().to_vec()).unwrap();
    assert_eq!(compiled, again.compiled());
    assert!(compiled.has_feedback());
    assert_eq!(compiled.ops().len(), graph.modules().len());

    let own = compiled.cables()[compiled.cable_index_for_id(c!(12)).unwrap()];
    assert!(own.feedback);
    assert_eq!(own.from_slot, own.to_slot);

    // One cable of the pair runs forward and the other closes the loop.
    let there = compiled.cables()[compiled.cable_index_for_id(c!(10)).unwrap()];
    let back = compiled.cables()[compiled.cable_index_for_id(c!(11)).unwrap()];
    assert_ne!(there.feedback, back.feedback);
    for c in compiled.cables() {
        assert_eq!(c.feedback, c.from_slot >= c.to_slot);
    }
}

#[test]
fn a_graph_keeps_the_order_it_runs_in_through_every_change() {
    // The order a graph made anew of the same modules and cables has.
    let afresh = |graph: &Graph| {
        let made = Graph::new(graph.modules().to_vec(), graph.cables().to_vec()).unwrap();
        made.compiled().clone()
    };
    let mut rack = Instrument::default_synth();
    let changed = |rack: &mut Instrument, change: &dyn Fn(&mut Graph)| {
        rack.change_zone(z!(1), |zone| change(zone.graph_mut()));
        let graph = rack.first().1.graph();
        assert_eq!(graph.compiled(), &afresh(graph));
        graph.compiled().clone()
    };

    let as_made = changed(&mut rack, &|_| {});
    let with_drive = changed(&mut rack, &|graph| {
        let drive = module(m!(7), name!("Drive"), ModuleKindTag::Drive);
        assert_eq!(graph.add_module(drive), Ok(()));
    });
    assert_eq!(with_drive.ops().len(), as_made.ops().len() + 1);
    let cabled = changed(&mut rack, &|graph| {
        let into = Cable::new(c!(10), m!(2), m!(7), InPort::In, 0.8);
        assert_eq!(graph.add_cable(into), Ok(()));
    });
    assert_eq!(cabled.cables().len(), with_drive.cables().len() + 1);
    let passed_by = changed(&mut rack, &|graph| {
        assert_eq!(graph.set_bypass(m!(3), true), Ok(()));
    });
    assert!(passed_by.lifetime_envs().is_empty());
    let uncabled = changed(&mut rack, &|graph| {
        assert!(graph.remove_cable(c!(10)).is_ok());
    });
    assert_eq!(uncabled.cables().len(), with_drive.cables().len());
    let without = changed(&mut rack, &|graph| {
        assert!(graph.remove_module(m!(7)).is_ok());
    });
    assert_eq!(without.ops().len(), as_made.ops().len());

    // An amount set through the instrument, by value and along its dial.
    let cable = rack.first().1.graph().cables()[0].id;
    let amount = InstrumentParam::Cable { zone: z!(1), cable };
    let top = rack.spec(amount).unwrap().denormalize(1.0);
    rack.set_position(amount, 1.0);
    let graph = rack.first().1.graph();
    assert_eq!(graph.cable(cable).unwrap().amount, top);
    assert_eq!(graph.compiled(), &afresh(graph));
}

#[test]
fn each_kind_of_module_takes_cables_at_the_inputs_it_has() {
    let mut rack = Instrument::default_synth();
    let whole = rack.clone();
    let mut patch =
        |cable: Cable| rack.change_zone(z!(1), |zone| zone.graph_mut().add_cable(cable));

    // Nothing comes out of the output, and an oscillator has no audio input.
    assert_eq!(
        patch(Cable::new(c!(99), m!(6), m!(2), InPort::In, 0.5)),
        Some(Err(graph::Refused::NoOutput {
            cable: c!(99),
            module: m!(6),
        }))
    );
    assert_eq!(
        patch(Cable::new(c!(99), m!(4), m!(1), InPort::In, 0.5)),
        Some(Err(graph::Refused::NoInput {
            cable: c!(99),
            module: m!(1),
            port: InPort::In,
        }))
    );
    assert_eq!(rack, whole);

    let added = rack.change_zone(z!(1), |zone| {
        let graph = zone.graph_mut();
        graph.add_module(module(m!(7), name!("LoFi"), ModuleKindTag::LoFi))?;
        graph.add_module(module(m!(8), name!("Plate"), ModuleKindTag::Resonator))?;
        // A resonator is struck, tuned and damped by a signal.
        graph.add_cable(Cable::new(c!(90), m!(1), m!(8), InPort::In, 1.0))?;
        graph.add_cable(Cable::new(c!(91), m!(4), m!(8), InPort::Cv, 0.35))?;
        graph.add_cable(Cable::new(c!(92), m!(4), m!(8), InPort::PitchCv, 12.0))
    });
    assert_eq!(added, Some(Ok(())));
    let refuses = |rack: &mut Instrument, to, port| {
        let cable = Cable::new(c!(99), m!(4), to, port, 0.5);
        let refused = rack.change_zone(z!(1), |zone| zone.graph_mut().add_cable(cable));
        assert_eq!(
            refused,
            Some(Err(graph::Refused::NoInput {
                cable: c!(99),
                module: to,
                port,
            }))
        );
    };
    refuses(&mut rack, m!(7), InPort::Cv);
    refuses(&mut rack, m!(8), InPort::FmIn);

    let nowhere = rack.change_zone(z!(9), |zone| zone.graph_mut().remove_cable(c!(90)));
    assert_eq!(nowhere, None);
}

#[test]
fn an_instrument_has_a_zone_and_no_two_with_one_identity() {
    let pad = |name| Zone::sample_player(name);
    assert_eq!(Instrument::new(None, Vec::new()), Err(Refused::NoZones));
    assert_eq!(
        Instrument::new(
            None,
            vec![(z!(1), pad(name!("A"))), (z!(1), pad(name!("B")))]
        ),
        Err(Refused::ZoneTwice(z!(1)))
    );
    let ids = || std::iter::successors(Some(ZoneId::FIRST), |id| id.next());
    let zones = |count| {
        ids()
            .take(count)
            .map(|id| (id, pad(name!("Pad"))))
            .collect()
    };
    assert_eq!(
        Instrument::new(None, zones(MAX_ZONES + 1)),
        Err(Refused::Full(Limit::Zones))
    );

    let mut kit = Instrument::new(Some(name!("Kit")), zones(MAX_ZONES)).unwrap();
    assert_eq!(kit.zones().len(), MAX_ZONES);
    let next = kit.next_zone_id().unwrap();
    assert!(kit.zone(next).is_none());
    assert_eq!(
        kit.add_zone(next, pad(name!("One More"))),
        Err(Refused::Full(Limit::Zones))
    );
    assert_eq!(kit.remove_zone(next), Err(Refused::NoZone(next)));
    assert_eq!(
        kit.remove_zone(z!(2)).map(|zone| zone.name().clone()),
        Ok(name!("Pad"))
    );
    assert_eq!(kit.zone_index(z!(3)), Some(1));
    assert_eq!(
        kit.add_zone(z!(3), pad(name!("Again"))),
        Err(Refused::ZoneTwice(z!(3)))
    );
    assert_eq!(
        kit.insert_zone(MAX_ZONES, z!(2), pad(name!("Past"))),
        Err(Refused::NoPosition(MAX_ZONES))
    );
    assert_eq!(kit.insert_zone(0, z!(2), pad(name!("Front"))), Ok(()));
    assert_eq!(kit.first().0, z!(2));

    assert_eq!(kit.move_zone(z!(2), MAX_ZONES - 1), Ok(()));
    assert_eq!(kit.zone_index(z!(2)), Some(MAX_ZONES - 1));
    assert_eq!(kit.first().0, z!(1));
    assert_eq!(
        kit.move_zone(z!(2), MAX_ZONES),
        Err(Refused::NoPosition(MAX_ZONES))
    );
    assert_eq!(kit.move_zone(next, 0), Err(Refused::NoZone(next)));

    let mut one = Instrument::default_synth();
    assert_eq!(one.remove_zone(z!(1)), Err(Refused::NoZones));
    assert_eq!(one, Instrument::default_synth());
}

#[test]
fn an_instrument_is_a_kit_when_its_zones_are_pads() {
    let pad = |name, key| Zone::sample_pad(name, key, "kit/hit.wav").unwrap();
    let pads = || {
        vec![
            (z!(1), pad(name!("Kick"), 36)),
            (z!(2), pad(name!("Snare"), 38)),
        ]
    };
    // Several zones each on one key are a kit, named or not.
    let unnamed = Instrument::new(None, pads()).unwrap();
    assert!(unnamed.is_kit());
    assert_eq!(unnamed.lowest_key(), 36);
    assert!(Instrument::new(Some(name!("TR-909")), pads())
        .unwrap()
        .is_kit());
    // One zone is a kit by its name alone.
    assert!(Instrument::default_kit().is_kit());
    assert!(Instrument::default_synth_kit().is_kit());
    assert!(!Instrument::default_synth().is_kit());
    assert!(!Instrument::default_sampler().is_kit());

    // Zones spread over ranges of keys are played by pitch, whatever they are called.
    let split = |name, low, high| {
        let mut zone = Zone::sample_player(name);
        zone.set_keys(KeyRange::new(low, high).unwrap());
        zone
    };
    let piano = Instrument::new(
        Some(name!("Grand Piano")),
        vec![
            (z!(1), split(name!("Low"), 0, 59)),
            (z!(2), split(name!("High"), 60, 127)),
        ],
    )
    .unwrap();
    assert!(!piano.is_kit());
    assert_eq!(piano.samplers().count(), 2);
}

/// A zone as a test writes it out: its name, the lowest and the highest key it answers
/// to, its root, and the group it chokes in.
type WrittenOut = (String, (u8, u8), f32, Option<ChokeGroup>);

#[test]
fn each_built_in_zone_answers_to_its_keys_from_its_root_choking_as_written() {
    let hats = ChokeGroup::new(1);
    let zones = |rack: Instrument| -> Vec<WrittenOut> {
        let zones = rack.zones().iter().map(|(_, zone)| {
            let keys = (zone.keys().low(), zone.keys().high());
            let root = zone.param(ZoneParam::RootMidi);
            (zone.name().to_string(), keys, root, zone.choke_group())
        });
        zones.collect()
    };
    let zone = |name: &str, keys, root, choke| (name.to_string(), keys, root, choke);
    // The drums of the synth kit, each on its key and rooted there, the hats choking
    // one another.
    assert_eq!(
        zones(Instrument::default_synth_kit()),
        [
            zone("BD", (36, 36), 36.0, None),
            zone("SD", (37, 37), 37.0, None),
            zone("CH", (42, 42), 42.0, hats),
            zone("OH", (46, 46), 46.0, hats),
        ]
    );
    // The demo's kick, on every key and rooted at the A below its C.
    assert_eq!(
        zones(Instrument::demo_kick()),
        [zone("Kick", (0, 127), 33.0, None)]
    );
    // Every other built-in: one zone on every key, rooted at middle C, choking nothing.
    let at_middle_c = |name| [zone(name, (0, 127), 60.0, None)];
    assert_eq!(zones(Instrument::default_synth()), at_middle_c("Synth"));
    assert_eq!(zones(Instrument::default_sampler()), at_middle_c("Sampler"));
    assert_eq!(zones(Instrument::default_kit()), at_middle_c("Zone 1"));
    assert_eq!(zones(Instrument::blank_modular()), at_middle_c("Main"));
    assert_eq!(zones(Instrument::acid_303()), at_middle_c("Acid 303"));
    assert_eq!(zones(Instrument::demo_lead()), at_middle_c("Lead"));
    assert_eq!(zones(Instrument::demo_bass()), at_middle_c("Bass"));
}

#[test]
fn an_instrument_contains_what_each_kind_of_control_names_where_it_is() {
    // One zone: a sampler, a filter, an amplifier, its envelope and the output.
    let rack = Instrument::default_sampler();
    let (sampler, filter, absent) = (m!(1), m!(2), m!(99));
    let has = |control: Control| rack.contains(control);
    // The rack's own.
    assert!(has(Control::rack(RackParam::Gain)));
    // A zone's, in the zone it has and not in one it lacks.
    assert!(has(Control::zone(z!(1), ZoneParam::Gain)));
    assert!(!has(Control::zone(z!(2), ZoneParam::Gain)));
    // A module's, where its kind has it.
    assert!(has(Control::module(z!(1), sampler, ModuleParam::RootMidi)));
    assert!(has(Control::module(z!(1), filter, ModuleParam::Cutoff)));
    assert!(!has(Control::module(z!(1), sampler, ModuleParam::Cutoff)));
    assert!(!has(Control::module(z!(1), absent, ModuleParam::Cutoff)));
    assert!(!has(Control::module(z!(2), filter, ModuleParam::Cutoff)));
    // A cable's.
    assert!(has(Control::cable(z!(1), c!(1))));
    assert!(!has(Control::cable(z!(1), c!(99))));
    assert!(!has(Control::cable(z!(2), c!(1))));
    // A marker, of a sampler only.
    assert!(has(Control::marker(z!(1), sampler, SampleMarker::Start)));
    assert!(!has(Control::marker(z!(1), filter, SampleMarker::Start)));
    assert!(!has(Control::marker(z!(1), absent, SampleMarker::Start)));
    assert!(!has(Control::marker(z!(2), sampler, SampleMarker::Start)));
}

#[test]
fn a_panel_pins_what_the_instrument_has_and_each_control_once() {
    let mut rack = Instrument::default_synth();
    let pinned = rack.panel_pins().len();
    let cutoff = PanelPin::module(z!(1), m!(2), ModuleParam::Cutoff, Some(name!("Tone")));

    // An oscillator has no cutoff, and there is no ninth zone.
    let wrong = PanelPin::module(z!(1), m!(1), ModuleParam::Cutoff, Some(name!("Wrong")));
    assert_eq!(
        rack.pin(wrong.clone(), None),
        Err(Refused::PinsNothing(wrong.target))
    );
    let absent = PanelPin::zone(z!(9), ZoneParam::Gain, None);
    assert_eq!(
        rack.pin(absent.clone(), None),
        Err(Refused::PinsNothing(absent.target))
    );

    // A control that is pinned already moves, and takes the new label.
    assert_eq!(rack.panel_pins()[0].target, cutoff.target);
    assert_eq!(
        rack.pin(cutoff.clone(), Some(pinned)),
        Err(Refused::NoPosition(pinned))
    );
    assert_eq!(rack.pin(cutoff.clone(), None), Ok(()));
    assert_eq!(rack.panel_pins().len(), pinned);
    assert_eq!(rack.panel_pins()[pinned - 1], cutoff);
    assert_eq!(rack.panel_pins()[0].display_label(), "Res");

    // A pin without a label goes by what it drives.
    let gain = PanelPin::rack(RackParam::Gain, None);
    assert_eq!(rack.pin(gain.clone(), Some(0)), Ok(()));
    assert_eq!(
        rack.panel_pins()[0].display_label(),
        gain.target.short_label()
    );
    assert_eq!(rack.unpin(gain.target), Ok(gain.clone()));
    assert_eq!(
        rack.unpin(gain.target),
        Err(Refused::NotPinned(gain.target))
    );

    assert_eq!(
        rack.set_pins(vec![cutoff.clone(), gain.clone(), cutoff.clone()]),
        Err(Refused::PinTwice(cutoff.target))
    );
    assert_eq!(
        rack.set_pins(vec![wrong.clone()]),
        Err(Refused::PinsNothing(wrong.target))
    );
    let every_zone_param = ZoneParam::ALL.iter();
    let mut many: Vec<PanelPin> = every_zone_param
        .map(|&param| PanelPin::zone(z!(1), param, None))
        .chain(RackParam::ALL.map(|param| PanelPin::rack(param, None)))
        .chain(rack.panel_pins().iter().cloned())
        .collect();
    assert!(many.len() > MAX_PANEL_PINS);
    assert_eq!(rack.set_pins(many.clone()), Err(Refused::Full(Limit::Pins)));
    many.truncate(MAX_PANEL_PINS);
    assert_eq!(
        rack.set_pins(many.clone()).map(|before| before.len()),
        Ok(pinned)
    );
    let unpinned = PanelPin::marker(z!(1), m!(1), SampleMarker::Start, None);
    assert!(!rack.contains(unpinned.target));
    assert_eq!(
        rack.pin(PanelPin::cable(z!(1), c!(1), None), None),
        Err(Refused::Full(Limit::Pins))
    );
    assert_eq!(rack.panel_pins(), many);
}

#[test]
fn a_pin_goes_with_what_it_was_on() {
    let mut rack = Instrument::default_synth();
    let on_filter = |pin: &PanelPin| {
        matches!(
            pin.target,
            Control::Param(InstrumentParam::Module { module, .. }) if module == m!(2)
        )
    };
    let env_mod = PanelPin::cable(z!(1), c!(5), Some(name!("Env Mod")));
    assert_eq!(
        rack.panel_pins()
            .iter()
            .filter(|pin| on_filter(pin))
            .count(),
        3
    );
    assert!(rack.panel_pins().contains(&env_mod));
    let kept = rack.panel_pins().len() - 4;

    // The filter leaves with its cables, and its pins and the cable's go too.
    let removed = rack.change_zone(z!(1), |zone| zone.graph_mut().remove_module(m!(2)));
    assert_eq!(
        removed.map(|module| module.map(|module| module.id)),
        Some(Ok(m!(2)))
    );
    assert_eq!(rack.panel_pins().len(), kept);
    assert!(!rack.panel_pins().iter().any(on_filter));
    assert!(!rack.panel_pins().contains(&env_mod));
    assert!(rack
        .panel_pins()
        .iter()
        .all(|pin| rack.contains(pin.target)));

    // A zone leaves with every pin on it.
    let mut kit = Instrument::default_synth_kit();
    let on_snare = |pin: &PanelPin| {
        matches!(
            pin.target,
            Control::Param(InstrumentParam::Module { zone, .. }) if zone == z!(2)
        )
    };
    assert_eq!(
        kit.panel_pins().iter().filter(|pin| on_snare(pin)).count(),
        2
    );
    let pinned = kit.panel_pins().len();
    assert_eq!(
        kit.remove_zone(z!(2)).map(|zone| zone.name().clone()),
        Ok(name!("SD"))
    );
    assert_eq!(kit.panel_pins().len(), pinned - 2);
    assert!(!kit.panel_pins().iter().any(on_snare));
}

#[test]
fn an_instruments_own_parameters_and_its_cables_take_what_their_specifications_accept() {
    let mut rack = Instrument::default_synth();
    let own = |param| InstrumentParam::Rack { param };
    assert_eq!(
        rack.set_param(own(RackParam::Cutoff), f32::NAN),
        Err(ParamError::Refused(Refusal::NotFinite))
    );
    for (param, value) in [(RackParam::Gain, 100.0), (RackParam::Pan, 2.0)] {
        assert!(matches!(
            rack.set_param(own(param), value),
            Err(ParamError::Refused(Refusal::OutOfRange(_)))
        ));
    }
    // An audio input takes at most twice the signal.
    let first = InstrumentParam::Cable {
        zone: z!(1),
        cable: c!(1),
    };
    assert!(matches!(
        rack.set_param(first, 5.0),
        Err(ParamError::Refused(Refusal::OutOfRange(_)))
    ));
    assert_eq!(
        rack.set_param(first, f32::NAN),
        Err(ParamError::Refused(Refusal::NotFinite))
    );
    assert_eq!(rack, Instrument::default_synth());
    assert_eq!(rack.set_param(first, 2.0), Ok(()));
    assert_eq!(rack.param(first), Some(2.0));
    for param in RackParam::ALL {
        assert_eq!(rack.param(own(param)), Some(param.spec().default()));
    }
}

#[test]
fn an_instruments_filter_and_a_voice_filter_take_a_resonance_as_far_as_a_filter_holds_one() {
    let mut rack = Instrument::default_synth();
    let resonance = InstrumentParam::Rack {
        param: RackParam::Resonance,
    };
    assert_eq!(rack.set_param(resonance, 0.95), Ok(()));
    assert!(matches!(
        rack.set_param(resonance, 0.951),
        Err(ParamError::Refused(Refusal::OutOfRange(_)))
    ));
    let mut filter = ModuleKind::Filter(FilterModule::default());
    assert_eq!(filter.set_param(ModuleParam::Resonance, 0.95), Ok(()));
    assert!(matches!(
        filter.set_param(ModuleParam::Resonance, 0.951),
        Err(ParamError::Refused(Refusal::OutOfRange(_)))
    ));
    // A dial's top is the most a filter holds, wherever the filter is.
    rack.set_position(resonance, 1.0);
    filter.set_position(ModuleParam::Resonance, 1.0);
    assert_eq!(rack.param(resonance), Some(0.95));
    assert_eq!(filter.param(ModuleParam::Resonance), Some(0.95));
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
            assert!((0.0..=1.0).contains(&spec.normalize(held)));
            assert!(!spec.write(held).is_empty());
            for direction in [Direction::Up, Direction::Down] {
                let next = spec.nudge(held, direction, Stride::Fine);
                assert_eq!(kind.set_param(param, next), Ok(()), "{tag:?}.{param:?}");
                let held = kind.clone().check();
                assert_eq!(held, Ok(kind.clone()), "{tag:?}.{param:?} at {next}");
            }
        }
    }
}

#[test]
fn a_rack_answers_for_every_address_on_it_and_for_no_other() {
    let mut acid = Instrument::acid_303();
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

    let (id, zone) = acid.zones()[0].clone();
    for module in zone.graph().modules() {
        for &param in ModuleParam::ALL.iter() {
            let at = InstrumentParam::Module {
                zone: id,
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
    let rack = Instrument::default_synth();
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
    let mut rack = Instrument::default_kit();
    let module = rack.samplers().next().unwrap().2;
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
    let sampler = rack.zone(z!(1)).unwrap().graph().sampler(module).unwrap();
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
fn what_sounds_after_the_gate_closes_is_what_lies_past_the_gated_amplifiers() {
    use ModuleKindTag::{Env, Filter, Lfo, LoFi, Out, Resonator, Vca, Vco};
    let compiled = |modules: &[(cadence_id::ModuleId, ModuleKindTag)], cables: Vec<Cable>| {
        let modules = modules
            .iter()
            .map(|&(id, kind)| module(id, name!("Part"), kind))
            .collect();
        Graph::new(modules, cables).unwrap().compiled().clone()
    };

    // An envelope on the output itself: nothing upstream reaches the output once sealed,
    // though an amplifier sits in series.
    let out_gated = compiled(
        &[(m!(1), Vco), (m!(2), Vca), (m!(3), Env), (m!(4), Out)],
        vec![
            Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
            Cable::new(c!(2), m!(3), m!(2), InPort::Cv, 1.0),
            Cable::new(c!(3), m!(2), m!(4), InPort::In, 1.0),
            Cable::new(c!(4), m!(3), m!(4), InPort::Cv, 1.0),
        ],
    );
    let out_sealed = out_gated.sealed_gates(out_gated.lifetime_env_set(), SlotSet::EMPTY);
    assert!(out_sealed.contains(out_gated.out_slot()));
    assert!(out_gated.audible_without(out_sealed).is_empty());

    // Two amplifiers in a row: both are envelope gates, so if the outer is held open
    // the inner still blocks what feeds it.
    let chain = compiled(
        &[
            (m!(1), Vco),
            (m!(2), Vca),
            (m!(3), Vca),
            (m!(4), Env),
            (m!(5), Out),
        ],
        vec![
            Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
            Cable::new(c!(2), m!(4), m!(2), InPort::Cv, 1.0),
            Cable::new(c!(3), m!(2), m!(3), InPort::In, 1.0),
            Cable::new(c!(4), m!(4), m!(3), InPort::Cv, 1.0),
            Cable::new(c!(5), m!(3), m!(5), InPort::In, 1.0),
        ],
    );
    let first = chain.slot_for_module(m!(2)).unwrap();
    let last = chain.slot_for_module(m!(3)).unwrap();
    let chain_sealed = chain.sealed_gates(chain.lifetime_env_set(), SlotSet::EMPTY);
    assert!(chain_sealed.contains(first) && chain_sealed.contains(last));
    assert_eq!(
        chain.audible_without(chain_sealed),
        SlotSet::singleton(chain.out_slot())
    );

    // A second way to the output that no amplifier gates keeps what feeds it audible.
    let diamond = compiled(
        &[
            (m!(1), Vco),
            (m!(2), Resonator),
            (m!(3), Vca),
            (m!(4), Filter),
            (m!(5), Env),
            (m!(6), Out),
        ],
        vec![
            Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
            Cable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
            Cable::new(c!(3), m!(5), m!(3), InPort::Cv, 1.0),
            Cable::new(c!(4), m!(3), m!(6), InPort::In, 1.0),
            Cable::new(c!(5), m!(2), m!(4), InPort::In, 1.0),
            Cable::new(c!(6), m!(4), m!(6), InPort::In, 1.0),
        ],
    );
    let diamond_sealed = diamond.sealed_gates(diamond.lifetime_env_set(), SlotSet::EMPTY);
    assert!(!diamond_sealed.contains(diamond.out_slot()));
    let diamond_audible = diamond.audible_without(diamond_sealed);
    for through in [m!(1), m!(2), m!(4)] {
        let slot = diamond.slot_for_module(through).unwrap();
        assert!(diamond_audible.contains(slot));
    }

    // An amplifier an LFO also opens is not closed by the envelope alone.
    let mixed = compiled(
        &[
            (m!(1), Vco),
            (m!(2), Resonator),
            (m!(3), Vca),
            (m!(4), Env),
            (m!(5), Lfo),
            (m!(6), Out),
        ],
        vec![
            Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
            Cable::new(c!(2), m!(2), m!(3), InPort::In, 1.0),
            Cable::new(c!(3), m!(4), m!(3), InPort::Cv, 1.0),
            Cable::new(c!(4), m!(5), m!(3), InPort::Cv, 0.5),
            Cable::new(c!(5), m!(3), m!(6), InPort::In, 1.0),
        ],
    );
    let resonator = mixed.slot_for_module(m!(2)).unwrap();
    let mixed_sealed = mixed.sealed_gates(mixed.lifetime_env_set(), SlotSet::EMPTY);
    assert!(mixed_sealed.is_empty());
    assert!(mixed.audible_without(mixed_sealed).contains(resonator));

    // What comes after the gated amplifier still reaches the output to settle.
    let crushed = compiled(
        &[
            (m!(1), Vco),
            (m!(2), Vca),
            (m!(3), Env),
            (m!(4), LoFi),
            (m!(5), Out),
        ],
        vec![
            Cable::new(c!(1), m!(1), m!(2), InPort::In, 1.0),
            Cable::new(c!(2), m!(3), m!(2), InPort::Cv, 1.0),
            Cable::new(c!(3), m!(2), m!(4), InPort::In, 1.0),
            Cable::new(c!(4), m!(4), m!(5), InPort::In, 1.0),
        ],
    );
    let lofi = crushed.slot_for_module(m!(4)).unwrap();
    let crushed_sealed = crushed.sealed_gates(crushed.lifetime_env_set(), SlotSet::EMPTY);
    assert!(crushed.audible_without(crushed_sealed).contains(lofi));
}

#[test]
fn a_zone_holds_each_of_its_parameters_within_what_its_specification_accepts() {
    let fresh = || Zone::sample_player(name!("A"));
    let mut zone = fresh();
    for &param in ZoneParam::ALL.iter() {
        let spec = param.spec();
        let held = zone.param(param);
        assert_eq!(spec.check(held), Ok(held));
        for position in [0.0, 1.0] {
            zone.set_position(param, position);
            assert_eq!(spec.normalize(zone.param(param)), position, "{param:?}");
        }
        assert_eq!(zone.set_param(param, held), Ok(()));
        assert_eq!(zone.param(param), held);
    }
    assert_eq!(zone, fresh());
    assert!(matches!(
        zone.set_param(ZoneParam::Gain, 100.0),
        Err(Refusal::OutOfRange(_))
    ));
    for param in [ZoneParam::Gain, ZoneParam::Glide] {
        assert_eq!(zone.set_param(param, f32::NAN), Err(Refusal::NotFinite));
        assert_eq!(
            zone.set_param(param, f32::INFINITY),
            Err(Refusal::NotFinite)
        );
    }
    assert_eq!(zone, fresh());

    assert!(ZoneParam::VoiceMode.spec().is_discrete());
    assert!(ZoneParam::Legato.spec().is_discrete());
    assert!(!ZoneParam::Gain.spec().is_discrete());
    assert!(!ZoneParam::Pan.spec().is_discrete());
}

#[test]
fn how_a_zone_plays_a_note_moves_alone_as_it_does_in_the_zone() {
    for param in ZoneParam::ALL {
        for position in [0.0, 0.3, 1.0] {
            let mut zone = Zone::sample_player(name!("A"));
            let mut alone = zone.playing();
            alone.set_position(param, position);
            zone.set_position(param, position);
            assert_eq!(alone, zone.playing(), "{param:?} at {position}");
            assert_eq!(alone.param(param), zone.param(param));
        }
    }
}

#[test]
fn a_sounding_voice_follows_a_zones_level_and_place_but_for_what_is_held() {
    let rest = Playing::default();
    // Every parameter at the end of its dial it does not rest nearest.
    let mut written = rest;
    for param in ZoneParam::ALL {
        let end = if param.spec().normalize(rest.param(param)) < 0.5 {
            1.0
        } else {
            0.0
        };
        written.set_position(param, end);
        assert_ne!(written.param(param), rest.param(param), "{param:?}");
    }
    // The level and the place reach a voice that is sounding, and nothing else does.
    let mut sounding = rest;
    sounding.follow(written, |_| false);
    for param in ZoneParam::ALL {
        let at_once = param.policy() == UpdatePolicy::Continuous;
        let expected = if at_once { written } else { rest };
        assert_eq!(sounding.param(param), expected.param(param), "{param:?}");
    }
    assert_eq!(
        (sounding.gain_db(), sounding.pan()),
        (written.gain_db(), written.pan())
    );
    // What a note holds stays where the note put it.
    let mut sounding = rest;
    sounding.follow(written, |param| param == ZoneParam::Pan);
    assert_eq!(
        (sounding.gain_db(), sounding.pan()),
        (written.gain_db(), rest.pan())
    );
}

#[test]
fn a_zones_root_moves_each_sampler_as_far_as_itself_and_a_samplers_root_moves_alone() {
    let sampler = |root_midi: u8| {
        let params = SamplerParams {
            root_midi,
            ..SamplerParams::default()
        };
        ModuleKind::Sampler(SamplerModule {
            params,
            ..SamplerModule::default()
        })
    };
    let graph = Graph::new(
        vec![
            Module::new(m!(1), name!("Low"), sampler(60)),
            Module::new(m!(2), name!("High"), sampler(72)),
            Module::new(m!(3), name!("Out"), ModuleKind::Out(OutModule::default())),
        ],
        vec![
            Cable::new(c!(1), m!(1), m!(3), InPort::In, 0.5),
            Cable::new(c!(2), m!(2), m!(3), InPort::In, 0.5),
        ],
    );
    let mut layered = Instrument::of(Zone::new(name!("Layered"), graph.unwrap()));
    let of_sampler = |module| InstrumentParam::Module {
        zone: z!(1),
        module,
        param: ModuleParam::RootMidi,
    };
    let roots = |layered: &Instrument| {
        let zone = layered.first().1.playing().root_midi();
        let sampler = |module| layered.param(of_sampler(module));
        (zone, sampler(m!(1)), sampler(m!(2)))
    };
    assert_eq!(roots(&layered), (60, Some(60.0), Some(72.0)));

    assert_eq!(layered.set_param(of_sampler(m!(2)), 76.0), Ok(()));
    assert_eq!(roots(&layered), (60, Some(60.0), Some(76.0)));

    let of_zone = InstrumentParam::Zone {
        zone: z!(1),
        param: ZoneParam::RootMidi,
    };
    assert_eq!(layered.set_param(of_zone, 64.0), Ok(()));
    assert_eq!(roots(&layered), (64, Some(64.0), Some(80.0)));
}

#[test]
fn a_place_that_is_not_a_number_puts_any_parameter_of_an_instrument_where_it_rests() {
    let mut synth = Instrument::default_synth();
    let (zone, held) = synth.first();
    let rack = RackParam::ALL
        .iter()
        .map(|&param| InstrumentParam::Rack { param });
    let own = ZoneParam::ALL.iter();
    let own = own.map(|&param| InstrumentParam::Zone { zone, param });
    let modules = held.graph().modules().iter().flat_map(|module| {
        let params = module.kind.params().iter();
        params.map(|&param| InstrumentParam::Module {
            zone,
            module: module.id,
            param,
        })
    });
    let cables = held.graph().cables().iter();
    let cables = cables.map(|cable| InstrumentParam::Cable {
        zone,
        cable: cable.id,
    });
    let addresses: Vec<_> = rack.chain(own).chain(modules).chain(cables).collect();
    for at in addresses {
        let dial = synth.spec(at).unwrap();
        let far = if dial.normalize(dial.default()) < 0.5 {
            1.0
        } else {
            0.0
        };
        synth.set_position(at, far);
        synth.set_position(at, f32::NAN);
        assert_eq!(synth.param(at), Some(dial.default()), "{at:?}");
    }
}

#[test]
fn a_zones_root_goes_only_where_its_samplers_roots_can_follow() {
    let mut zone = Zone::sample_player(name!("Pad"));
    let mut sampler = SamplerModule::default();
    sampler.params.root_midi = 100;
    let high = ModuleKind::Sampler(sampler);
    assert!(zone.graph_mut().set_settings(Graph::SAMPLER, high).is_ok());
    let roots = |zone: &Zone| {
        let sampler = zone.graph().sampler(Graph::SAMPLER).unwrap();
        (zone.playing().root_midi(), sampler.params.root_midi)
    };
    let reach = Span::new(0.0, 87.0);
    assert_eq!((roots(&zone), zone.root_reach()), ((60, 100), reach));

    // A root past where the sampler can follow is refused.
    let past = Refusal::OutOfRange(reach);
    assert_eq!(zone.check(ZoneParam::RootMidi, 100.0), Err(past));
    assert_eq!(zone.set_param(ZoneParam::RootMidi, 100.0), Err(past));
    assert_eq!(roots(&zone), (60, 100));
    // Moved there along its dial or by key, it stops where the sampler stops, and
    // comes back to where it was.
    zone.set_position(ZoneParam::RootMidi, 1.0);
    assert_eq!(roots(&zone), (87, 127));
    zone.set_position(ZoneParam::RootMidi, 60.0 / 127.0);
    assert_eq!(roots(&zone), (60, 100));
    zone.move_root(0);
    assert_eq!(roots(&zone), (0, 40));
    zone.move_root(60);
    assert_eq!(roots(&zone), (60, 100));

    // The same through an instrument, as a macro sweeping the root would.
    let mut instrument = Instrument::of(zone);
    let at = InstrumentParam::Zone {
        zone: z!(1),
        param: ZoneParam::RootMidi,
    };
    let refused = Err(ParamError::Refused(Refusal::OutOfRange(reach)));
    assert_eq!(instrument.check(at, 100.0), refused);
    assert_eq!(instrument.set_param(at, 100.0), refused);
    // A root a hair from a key is held as the key, and minus nought as nought.
    assert_eq!(instrument.set_param(at, 60.0_f32.next_up()), Ok(()));
    assert_eq!(instrument.param(at), Some(60.0));
    let pans = [
        InstrumentParam::Zone {
            zone: z!(1),
            param: ZoneParam::Pan,
        },
        InstrumentParam::Rack {
            param: RackParam::Pan,
        },
    ];
    for at in pans {
        assert_eq!(instrument.set_param(at, -0.0), Ok(()));
        let held = instrument.param(at);
        assert!(held.is_some_and(f32::is_sign_positive), "{at:?}");
    }
    instrument.set_position(at, 1.0);
    assert_eq!(instrument.param(at), Some(87.0));
    instrument.set_position(at, 60.0 / 127.0);
    assert_eq!(roots(instrument.first().1), (60, 100));
}

#[test]
fn a_zones_root_takes_its_samplers_with_it() {
    let mut zone = Zone::sample_pad(name!("Kick"), 36, "kit/kick.wav").unwrap();
    let sampler_root = |zone: &Zone| {
        zone.graph()
            .sampler(Graph::SAMPLER)
            .unwrap()
            .params
            .root_midi
    };
    assert_eq!((zone.playing().root_midi(), sampler_root(&zone)), (36, 36));
    assert!(zone.keys().is_one_key());
    assert!(zone.matches(36, 1.0) && !zone.matches(37, 1.0));

    zone.move_root(48);
    assert_eq!((zone.playing().root_midi(), sampler_root(&zone)), (48, 48));
    assert_eq!(zone.set_param(ZoneParam::RootMidi, 41.0), Ok(()));
    assert_eq!((zone.playing().root_midi(), sampler_root(&zone)), (41, 41));
    assert_eq!(zone.keys(), KeyRange::only(36).unwrap());

    // A key past the top one is the top one, and blanks are no path.
    let top = Zone::sample_pad(name!("Top"), 200, "kit/top.wav").unwrap();
    assert_eq!(
        (top.keys(), top.playing().root_midi()),
        (KeyRange::only(TOP_KEY).unwrap(), TOP_KEY)
    );
    assert_eq!(
        Zone::sample_pad(name!("Blank"), 36, "  "),
        Err(graph::Refused::Malformed(Graph::SAMPLER, Malformed::Path))
    );
}

#[test]
fn a_bypassed_module_gates_nothing_and_a_solo_silences_the_rest() {
    let mut rack = Instrument::default_synth();
    let out = rack.first().1.graph().out().id;
    assert_eq!(
        rack.change_zone(z!(1), |zone| zone.graph_mut().set_bypass(out, true)),
        Some(Err(graph::Refused::NotBypassable(out)))
    );

    let before = rack.first().1.graph().compiled().clone();
    assert_eq!(before.lifetime_envs().len(), 1);
    assert_eq!(before.env_gates().len(), 1);
    // With its amplifier passed by, the envelope no longer decides when a voice is over.
    assert_eq!(
        rack.change_zone(z!(1), |zone| zone.graph_mut().set_bypass(m!(3), true)),
        Some(Ok(()))
    );
    let after = rack.first().1.graph().compiled();
    assert!(after.env_gates().is_empty());
    assert!(after.lifetime_envs().is_empty());

    let mut kit = Instrument::default_synth_kit();
    let audible = |kit: &Instrument| {
        let heard = kit.zones().iter().map(|(_, zone)| kit.zone_audible(zone));
        heard.collect::<Vec<_>>()
    };
    assert_eq!(audible(&kit), [true; 4]);
    kit.change_zone(z!(1), |zone| zone.set_muted(true));
    assert_eq!(audible(&kit), [false, true, true, true]);
    assert!(!kit.any_zone_solo());
    // A solo is heard though it is muted, and nothing else is.
    kit.change_zone(z!(1), |zone| zone.set_solo(true));
    assert!(kit.any_zone_solo());
    assert_eq!(audible(&kit), [true, false, false, false]);
}

#[test]
fn an_edit_is_made_or_refused_as_the_operation_it_names_is() {
    let mut synth = Instrument::default_synth();
    // Whatever an edit does, a refused one leaves the instrument as it was.
    let apply = |instrument: &mut Instrument, edit: Edit| {
        let before = instrument.clone();
        let made = instrument.apply(edit);
        assert!(made.is_ok() || *instrument == before);
        made
    };
    let in_zone = |zone, edit| Edit::Zone { zone, edit };
    let in_graph = |edit| in_zone(z!(1), ZoneEdit::Graph(edit));

    // Zones.
    let pad = Edit::AddZone {
        id: z!(2),
        zone: Zone::sample_player(name!("Pad")),
        at: None,
    };
    assert_eq!(apply(&mut synth, pad.clone()), Ok(()));
    assert_eq!(apply(&mut synth, pad), Err(Refused::ZoneTwice(z!(2))));
    let front = Edit::AddZone {
        id: z!(3),
        zone: Zone::sample_player(name!("Front")),
        at: Some(0),
    };
    assert_eq!(apply(&mut synth, front), Ok(()));
    assert_eq!(synth.first().0, z!(3));
    let last = Edit::MoveZone { zone: z!(3), to: 2 };
    assert_eq!(apply(&mut synth, last), Ok(()));
    assert_eq!(synth.zone_index(z!(3)), Some(2));
    assert_eq!(apply(&mut synth, Edit::RemoveZone(z!(3))), Ok(()));
    assert_eq!(
        apply(&mut synth, Edit::RemoveZone(z!(3))),
        Err(Refused::NoZone(z!(3)))
    );
    assert_eq!(
        apply(&mut synth, Edit::KitName(Some(name!("Split")))),
        Ok(())
    );
    assert_eq!(synth.kit_name(), Some(&name!("Split")));

    // One zone: what it answers to and whether it sounds.
    let low = KeyRange::new(0, 59).unwrap();
    let soft = VelocityRange::new(0.0, 0.5).unwrap();
    let group = ChokeGroup::new(1);
    for edit in [
        ZoneEdit::Rename(name!("Low")),
        ZoneEdit::Keys(low),
        ZoneEdit::Velocities(soft),
        ZoneEdit::Choke(group),
        ZoneEdit::Mute(true),
        ZoneEdit::Solo(true),
    ] {
        assert_eq!(apply(&mut synth, in_zone(z!(2), edit)), Ok(()));
    }
    let held = synth.zone(z!(2)).unwrap();
    assert_eq!(
        (held.name(), held.keys(), held.velocities()),
        (&name!("Low"), low, soft)
    );
    assert_eq!(
        (held.choke_group(), held.muted(), held.solo()),
        (group, true, true)
    );
    let nowhere = in_zone(z!(9), ZoneEdit::Mute(true));
    assert_eq!(apply(&mut synth, nowhere), Err(Refused::NoZone(z!(9))));

    // Its graph. A refusal says which zone's graph refused.
    let next = synth.zone(z!(1)).unwrap().graph().next_module_id().unwrap();
    let drive = module(next, name!("Drive"), ModuleKindTag::Drive);
    assert_eq!(
        apply(&mut synth, in_graph(GraphEdit::AddModule(drive.clone()))),
        Ok(())
    );
    let twice = Refused::Graph {
        zone: z!(1),
        why: graph::Refused::ModuleTwice(next),
    };
    assert_eq!(
        apply(&mut synth, in_graph(GraphEdit::AddModule(drive))),
        Err(twice)
    );
    let grit = in_graph(GraphEdit::RenameModule {
        module: next,
        name: name!("Grit"),
    });
    assert_eq!(apply(&mut synth, grit), Ok(()));
    let off = in_graph(GraphEdit::Bypass {
        module: next,
        bypassed: true,
    });
    assert_eq!(apply(&mut synth, off), Ok(()));
    let cable = synth.zone(z!(1)).unwrap().graph().next_cable_id().unwrap();
    let patch = Cable::new(cable, m!(1), next, InPort::In, 1.0);
    assert_eq!(
        apply(&mut synth, in_graph(GraphEdit::Connect(patch))),
        Ok(())
    );
    let hot = in_graph(GraphEdit::Settings {
        module: next,
        settings: ModuleKind::Drive(DriveModule {
            drive: 0.75,
            ..DriveModule::default()
        }),
    });
    assert_eq!(apply(&mut synth, hot), Ok(()));
    let held = synth.zone(z!(1)).unwrap().graph();
    let grit = held.module(next).unwrap();
    assert_eq!((grit.name.as_str(), grit.bypassed), ("Grit", true));
    assert_eq!(held.module_param(next, ModuleParam::Drive), Some(0.75));
    assert_eq!(held.cable(cable), Some(&patch));

    // A pin on a cable goes with the cable, and a pin with the control it is asked off.
    let pin = PanelPin::cable(z!(1), cable, None);
    let pinned = Edit::Pin {
        pin: pin.clone(),
        at: Some(0),
    };
    assert_eq!(apply(&mut synth, pinned), Ok(()));
    assert_eq!(synth.panel_pins()[0], pin);
    assert_eq!(
        apply(&mut synth, in_graph(GraphEdit::Disconnect(cable))),
        Ok(())
    );
    assert!(!synth.panel_pins().contains(&pin));
    assert_eq!(
        apply(&mut synth, Edit::Unpin(pin.target)),
        Err(Refused::NotPinned(pin.target))
    );
    let first = synth.panel_pins()[0].target;
    assert_eq!(apply(&mut synth, Edit::Unpin(first)), Ok(()));
    assert!(synth.panel_pins().iter().all(|pin| pin.target != first));
    assert_eq!(
        apply(&mut synth, in_graph(GraphEdit::RemoveModule(next))),
        Ok(())
    );
    let gone = Refused::Graph {
        zone: z!(1),
        why: graph::Refused::NoModule(next),
    };
    assert_eq!(
        apply(&mut synth, in_graph(GraphEdit::RemoveModule(next))),
        Err(gone)
    );

    // Parameters, by their addresses.
    let pan = InstrumentParam::Zone {
        zone: z!(2),
        param: ZoneParam::Pan,
    };
    let set = |value| Edit::Set { param: pan, value };
    assert_eq!(apply(&mut synth, set(-0.5)), Ok(()));
    assert_eq!(synth.param(pan), Some(-0.5));
    let wide = Refused::Param {
        param: pan,
        why: ParamError::Refused(Refusal::OutOfRange(ZoneParam::Pan.spec().span())),
    };
    assert_eq!(apply(&mut synth, set(3.0)), Err(wide));
    let nowhere = InstrumentParam::Zone {
        zone: z!(9),
        param: ZoneParam::Pan,
    };
    let absent = Refused::Param {
        param: nowhere,
        why: ParamError::Absent,
    };
    let set = Edit::Set {
        param: nowhere,
        value: 0.0,
    };
    assert_eq!(apply(&mut synth, set), Err(absent));
}

#[test]
fn every_parameter_of_a_zone_and_of_a_rack_rests_where_a_new_one_has_it() {
    for param in ZoneParam::ALL {
        let new = Playing::default().param(param);
        assert_eq!(param.spec().default(), new, "{param:?}");
    }
    for param in RackParam::ALL {
        let new = Common::default().param(param);
        assert_eq!(param.spec().default(), new, "{param:?}");
    }
}

#[test]
fn a_zone_made_of_its_parts_moves_nothing_to_fit() {
    let rooted = |root: f32| {
        Playing::with(|param| match param {
            ZoneParam::RootMidi => root,
            _ => Playing::default().param(param),
        })
    };
    let sampler_root = |zone: &Zone| {
        zone.graph()
            .sampler(Graph::SAMPLER)
            .unwrap()
            .params
            .root_midi
    };

    let made = Zone::played(name!("Pad"), Graph::sample_player(), rooted(36.0).unwrap());
    assert_eq!((made.playing().root_midi(), sampler_root(&made)), (36, 60));

    // Setting the Root parameter is another thing: it takes the samplers with it.
    let mut moved = Zone::sample_player(name!("Pad"));
    moved.set_param(ZoneParam::RootMidi, 36.0).unwrap();
    assert_eq!(
        (moved.playing().root_midi(), sampler_root(&moved)),
        (36, 36)
    );

    let refused = rooted(128.0).unwrap_err();
    assert_eq!(refused.param, ZoneParam::RootMidi);
    assert!(matches!(refused.refusal, Refusal::OutOfRange(_)));
}
