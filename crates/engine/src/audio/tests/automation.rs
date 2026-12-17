use super::*;
use cadence_core::live::Performance;
use cadence_core::material::{Section, SectionInstance};
use cadence_core::mixer::{LiveFlags, RackModKind, RackModulator};
use cadence_core::take::TakeJournal;

const RATE: u32 = 48_000;
const BOUNDARY: usize = 24_000;

fn play(
    score: &cadence_core::score::ScoreWindow,
    frames: usize,
    size: usize,
) -> (Vec<[f32; 2]>, Arc<Shared>) {
    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score.clone(), Vec::new(), RATE, Arc::clone(&shared));
    let mut audio = vec![[0.; 2]; frames];
    crate::mix_engine::tests::assert_no_heap_operations(|| {
        for chunk in audio.chunks_mut(size) {
            engine.render_block(chunk);
        }
    });
    (audio, shared)
}

#[test]
fn a_recorded_pan_ride_never_changes_the_preceding_audio() {
    let hit = NoteEvent::midi(0, 60).with_gate(NoteGate::new(10.).unwrap());
    let mut p = rack_project(16, vec![hit], RackPatch::default_synth());
    p.bpm = cadence_core::domain::Bpm::new(120.).unwrap();
    let pan = ParamRef::Out {
        rack: RackRef::Rack(1),
        param: OutParam::Pan,
    };
    p.nodes.push(Node::named(
        2,
        "Sweep",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 8,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.2,
                },
                ValuePoint {
                    step: 6,
                    value: 0.8,
                },
            ],
        },
    ));
    p.modulations.push(Modulation {
        id: 1,
        target: pan,
        node: 2,
        name: "Pan".into(),
    });
    let flags = LiveFlags::default();
    let mut journal = TakeJournal::open_with_sink(
        None,
        None,
        &p,
        &flags,
        &[],
        0,
        Some(cadence_core::timeline::Segment::new(0, 0, None, p.end)),
    )
    .unwrap();
    let mut live = Performance::new(&p);
    live.next_step = 4;
    journal.record(&[live.set_live_value(pan, Some(1.0), "Right".into())]);
    let take = journal.seal(8).unwrap().unwrap();
    let replay = take.compile(0).unwrap();
    let mut untouched = take.clone();
    untouched.events.clear();
    let original = untouched.compile(0).unwrap().remove(0).1;
    let (baseline, _) = play(&original, BOUNDARY + 2000, 64);
    assert!(baseline[BOUNDARY - 500..BOUNDARY]
        .iter()
        .any(|f| f[0].abs() > 0.01));
    for size in [1, 31, 64, 257] {
        let (audio, _) = play(&replay[0].1, baseline.len(), size);
        let (without, _) = play(&original, baseline.len(), size);
        let first = audio.iter().zip(&without).position(|(a, b)| a != b);
        assert_eq!(first, Some(BOUNDARY), "block size {size}");
        assert!(audio[BOUNDARY + 1000..]
            .iter()
            .zip(&without[BOUNDARY + 1000..])
            .any(|(a, b)| (a[0] - b[0]).abs() > 0.001));
    }
}

#[test]
fn the_first_hit_samples_attack_and_send_at_its_own_step() {
    let mut p = rack_project(16, vec![NoteEvent::midi(4, 60)], RackPatch::default_synth());
    p.bpm = cadence_core::domain::Bpm::new(120.).unwrap();
    let mut env = RackModulator::env(1, "Accent");
    env.kind = RackModKind::Env(EnvModule {
        attack_ms: 5000.,
        sustain: 1.,
        ..Default::default()
    });
    p.racks[0].modulators.push(env.clone());
    p.racks[0].out.sends.push(RackSend {
        target: 2,
        amount: 0.0,
    });
    let mut ret = Rack::return_rack(2, "Room");
    ret.modulators.push(env);
    p.racks.push(ret);
    let mut section = Section::new(1, "Accent", 4);
    for rack in [1, 2] {
        section.values.push((
            ParamRef::RackMod {
                rack: RackRef::Rack(rack),
                modulator: 1,
                param: ModuleParam::Attack,
            },
            0.1,
        ));
    }
    section.values.push((
        ParamRef::Send {
            rack: RackRef::Rack(1),
            target: 2,
        },
        1.0,
    ));
    p.sections.push(section);
    p.instances.push(SectionInstance::new(1, 1, 4));
    let score = p.compile().unwrap();
    for size in [1, 31, 64, 257] {
        let (_, shared) = play(&score, BOUNDARY + 512, size);
        for id in [1, 2] {
            let level = shared
                .mixer_meters
                .iter()
                .filter_map(crate::audio::shared::SharedRackMeter::read)
                .find(|m| m.rack == RackRef::Rack(id))
                .unwrap()
                .modulator_output(1)
                .unwrap();
            assert!(
                level > 0.9,
                "rack {id} first envelope at {size} frames: {level}"
            );
        }
    }
}
#[test]
fn a_live_key_at_a_due_step_hears_the_new_attack() {
    let mut p = rack_project(
        16,
        vec![NoteEvent::midi(12, 60)],
        RackPatch::default_synth(),
    );
    p.bpm = cadence_core::domain::Bpm::new(120.).unwrap();
    let mut env = RackModulator::env(1, "Accent");
    env.kind = RackModKind::Env(EnvModule {
        attack_ms: 5000.,
        sustain: 1.,
        ..Default::default()
    });
    p.racks[0].modulators.push(env);
    let mut section = Section::new(1, "Accent", 4);
    section.values.push((
        ParamRef::RackMod {
            rack: RackRef::Rack(1),
            modulator: 1,
            param: ModuleParam::Attack,
        },
        0.1,
    ));
    p.sections.push(section);
    p.instances.push(SectionInstance::new(1, 1, 4));
    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(p.compile().unwrap(), Vec::new(), RATE, Arc::clone(&shared));
    let mut buffer = vec![[0.; 2]; BOUNDARY];
    engine.render_block(&mut buffer);
    assert!(shared.push_note(KeyAction::Hit, 1, 60, 1., None));
    engine.poll_controls();
    engine.render_block(&mut buffer[..512]);
    let level = shared
        .mixer_meters
        .iter()
        .filter_map(crate::audio::shared::SharedRackMeter::read)
        .find(|m| m.rack == RackRef::Rack(1))
        .unwrap()
        .modulator_output(1)
        .unwrap();
    assert!(level > 0.9, "live attack level {level}");
}

#[test]
fn a_double_time_gate_opens_between_steps_in_every_callback_partition() {
    let hit = NoteEvent::midi(0, 60).with_gate(NoteGate::new(4.).unwrap());
    let mut p = rack_project(16, vec![hit], RackPatch::default_synth());
    p.bpm = cadence_core::domain::Bpm::new(120.).unwrap();
    p.nodes.push(Node::named(
        2,
        "Gate",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 2,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint { step: 0, value: 0. },
                ValuePoint { step: 1, value: 1. },
            ],
        },
    ));
    p.nodes.push(Node::named(
        3,
        "Double",
        NodeBody::Apply {
            main: 2,
            side: vec![],
            op: TransformOp::TimeScale { num: 2, den: 1 },
            bypassed: false,
        },
    ));
    p.modulations.push(Modulation {
        id: 1,
        target: ParamRef::Out {
            rack: RackRef::Rack(1),
            param: OutParam::Gain,
        },
        node: 3,
        name: "Chop".into(),
    });
    let score = p.compile().unwrap();
    let step = (score.step_seconds() * f64::from(RATE)).round() as usize;
    let (reference, _) = play(&score, step, 64);
    assert!(reference[..step / 2].iter().flatten().all(|&v| v == 0.));
    assert!(reference[step / 2..]
        .iter()
        .flatten()
        .any(|v| v.abs() > 0.001));
    for chunk in [1, 31, 257] {
        let (audio, _) = play(&score, step, chunk);
        assert!(audio == reference, "block size {chunk}");
    }
}
