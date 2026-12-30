use super::*;
use cadence_core::dsp::{quantize_pcm_i16, StereoSignalMeter};
use cadence_core::store::Destination;

fn passage(start: u32) -> Project {
    let mut rack = RackPatch::default_sampler();
    rack.panel_pins.clear();
    rack.zones = vec![RackZone::blank_sample(1, "Pulse")];
    sampler_mut(&mut rack).path = Some("./pulse.wav".into());
    let hit = NoteEvent::midi(start, 60).with_velocity(Velocity::new(1.0).unwrap());
    let mut project = rack_project(16, vec![hit], rack);
    project.bpm = cadence_core::domain::Bpm::new(120.0).unwrap();
    project
}

fn impulses(rate: u32, positions: &[usize]) -> SampleBank {
    // Extend past the cut so the sampler's own end fade cannot attenuate the last hit.
    let mut sample = synthetic_sample(rate as usize + 1024, rate, 0.0);
    let audio = Arc::get_mut(&mut sample).unwrap();
    for &i in positions {
        audio.left[i] = 0.4;
    }
    vec![(module_sample_key(1, 1, 1), sample)]
}

fn bypassed(id: u64) -> EffectDevice {
    let mut device = EffectDevice::limiter(id);
    device.bypassed = true;
    device
}

fn check_interval(report: &RenderReport, output: &[[f32; 2]], expected: &[usize]) {
    assert_eq!(output.len(), report.sample_rate as usize);
    assert_eq!(report.frames, output.len() as u64);
    let positions: Vec<_> = output
        .iter()
        .enumerate()
        .filter_map(|(i, frame)| (frame[0] > 0.1).then_some(i))
        .collect();
    assert_eq!(positions, expected);
    let master = report
        .racks
        .iter()
        .find(|r| r.rack == RackRef::Master)
        .unwrap();
    let measured = StereoSignalMeter::from_frames(output);
    assert_eq!(master.output_rms, measured.rms().map(|x| x as f32));
    assert_eq!(master.output_peak_hold, measured.peak().map(|x| x as f32));
}

#[test]
fn requested_interval_survives_parallel_and_serial_lookahead() {
    for (rate, start) in [(48_000, 0), (44_100, 4), (96_000, 4), (192_000, 0)] {
        let end = rate as usize;
        let positions = [0, end - 60, end - 1];
        let bank = impulses(rate, &positions);
        let dry = passage(start);
        let mut master = dry.clone();
        master.master.chain.push(bypassed(11));
        let mut parallel = dry.clone();
        let mut ret = Rack::return_rack(2, "Room");
        ret.chain.push(bypassed(12));
        parallel.racks.push(ret);
        let mut serial = parallel.clone();
        serial.racks[0].chain.push(bypassed(13));
        serial.racks[0].out.sends.push(RackSend {
            target: 2,
            amount: 0.25,
        });
        serial.master.chain.push(EffectDevice::limiter(14));
        let mut reference = None;
        for project in [dry, master, parallel, serial] {
            let score = project.compile().unwrap();
            let (report, frames) =
                render_schedule_f32(&[(0, &score)], start.into(), 8, bank.clone(), rate).unwrap();
            check_interval(&report, &frames, &positions);
            if project.racks[0].out.sends.is_empty() {
                let baseline = reference.get_or_insert_with(|| frames.clone());
                for (i, (actual, expected)) in frames.iter().zip(baseline.iter()).enumerate() {
                    assert_eq!(
                        actual,
                        expected,
                        "at {rate} Hz frame {i} with {} racks",
                        project.racks.len()
                    );
                }
            } else {
                let direct = reference.as_ref().unwrap();
                for i in positions {
                    assert!((frames[i][0] - direct[i][0] * 1.25).abs() < 1e-6);
                }
            }
        }
    }
}

#[test]
fn take_keeps_both_sides_of_a_latency_change() {
    let positions = [0, 23_999, 24_000, 47_940, 47_999];
    let bank = impulses(48_000, &positions);
    let mut project = passage(0);
    let dry = project.compile().unwrap();
    project.master.chain.push(bypassed(11));
    let delayed = project.compile().unwrap();
    let mut ret = Rack::return_rack(2, "Room");
    ret.chain = std::mem::take(&mut project.master.chain);
    project.racks.push(ret);
    let rerouted = project.compile().unwrap();
    for (a, b) in [
        (&dry, &delayed),
        (&delayed, &dry),
        (&rerouted, &delayed),
        (&delayed, &delayed),
    ] {
        let (report, frames) = render_schedule_segments_f32(
            &[(0, a), (4, b)],
            vec![bank.clone(), bank.clone()],
            0,
            8,
            48_000,
        )
        .unwrap();
        check_interval(&report, &frames, &positions);
    }
}

#[test]
fn solo_changes_keep_each_attack_on_its_side_of_the_musical_boundary() {
    use cadence_core::mixer::LiveFlags;

    let positions = [0, 23_999, 24_000, 47_999];
    let bank = impulses(48_000, &positions);
    let mut project = passage(0);
    let dry = project.compile().unwrap();
    let (_, reference) = render_schedule_f32(&[(0, &dry)], 0, 8, bank.clone(), 48_000).unwrap();

    let mut echo = Rack::return_rack(2, "Echo");
    echo.chain.push(bypassed(11));
    project.racks.push(echo);
    project.racks.push(Rack::return_rack(3, "Hall"));
    project.racks[0].out.sends = vec![
        RackSend {
            target: 2,
            amount: 0.5,
        },
        RackSend {
            target: 3,
            amount: 0.25,
        },
    ];
    let solo = |ids: &[u64]| {
        let flags = LiveFlags {
            solo_racks: ids.iter().copied().collect(),
            ..LiveFlags::default()
        };
        project.compile_with_flags(&flags).unwrap()
    };
    let all = solo(&[1]);
    let wet = solo(&[2]);
    let echo = solo(&[1, 2]);
    let hall = solo(&[1, 3]);
    for (before, after, first_gain, second_gain) in [
        (&all, &echo, 1.75, 1.5),
        (&wet, &echo, 0.5, 1.5),
        (&echo, &wet, 1.5, 0.5),
        (&echo, &hall, 1.5, 1.25),
        (&hall, &echo, 1.25, 1.5),
    ] {
        let (report, output) =
            render_schedule_f32(&[(0, before), (4, after)], 0, 8, bank.clone(), 48_000).unwrap();
        check_interval(&report, &output, &positions);
        for i in positions {
            let gain = if i < 24_000 { first_gain } else { second_gain };
            let expected = reference[i][0] * gain;
            assert!(
                (output[i][0] - expected).abs() < 1e-6,
                "gain {first_gain} to {second_gain} at frame {i}: {} vs {expected}",
                output[i][0],
            );
        }
    }
}

#[test]
fn lookahead_drain_cannot_trigger_the_next_beat() {
    let mut project = passage(0);
    project.master.chain.push(EffectDevice::limiter(11));
    let mut bank = impulses(48_000, &[47_999]);
    Arc::get_mut(&mut bank[0].1).unwrap().left[0] = 3.0;
    let score = project.compile().unwrap();
    let (_, reference) = render_schedule_f32(&[(0, &score)], 0, 8, bank.clone(), 48_000).unwrap();
    let NodeBody::Notes { length_steps, .. } = &mut project.nodes[0].body else {
        unreachable!()
    };
    *length_steps = 8;
    let looped = project.compile().unwrap();
    assert!(reference[47_999][0] > 0.1);
    let (_, frames) = render_schedule_f32(&[(0, &looped)], 0, 8, bank, 48_000).unwrap();
    assert!(
        reference == frames,
        "the next kick drove gain reduction before the cut"
    );
}

#[test]
fn routing_edits_preserve_musical_delay_time() {
    let mut project = passage(0);
    project.racks[0].chain.push(EffectDevice::delay(21));
    let dry = project.compile().unwrap();
    project.master.chain.push(bypassed(22));
    let after = project.compile().unwrap();
    project.racks.push(Rack::return_rack(2, "Unused"));
    let extra = project.compile().unwrap();
    project.master.chain.clear();
    project.racks[0].chain.insert(0, bypassed(22));
    let before = project.compile().unwrap();
    project.racks[0].chain.reverse();
    let reordered = project.compile().unwrap();

    let samples = impulses(48_000, &[12_000]);
    let (_, reference) = render_schedule_f32(&[(0, &dry)], 0, 8, samples.clone(), 48_000).unwrap();
    assert!(reference[30_000][0] > 0.1);
    for (a, b) in [
        (&after, &extra),
        (&after, &dry),
        (&dry, &before),
        (&before, &after),
        (&before, &reordered),
        (&reordered, &before),
    ] {
        let (_, frames) =
            render_schedule_f32(&[(0, a), (4, b)], 0, 8, samples.clone(), 48_000).unwrap();
        for (i, (frame, expected)) in frames.iter().zip(&reference).enumerate() {
            assert_eq!(frame, expected, "three-step echo at frame {i}");
        }
    }
}

#[test]
fn downstream_lookahead_does_not_change_upstream_measurements() {
    let mut project = passage(0);
    project.racks[0].chain.push(EffectDevice::compressor(21));
    let samples = impulses(48_000, &(47_000..48_000).step_by(2).collect::<Vec<_>>());
    let measure = |project: &Project| {
        let score = project.compile().unwrap();
        render_schedule_measure(&[(0, &score)], 0, 8, samples.clone(), 48_000).unwrap()
    };
    let dry = measure(&project);
    assert!(dry.effects[0].max_gr_db > 0.0);
    project.master.chain.push(bypassed(22));
    let delayed = measure(&project);
    assert_eq!(dry.effects, delayed.effects);
    assert_eq!(dry.racks, delayed.racks);
}

#[test]
fn listen_bounce_and_stems_share_one_compensated_cut_down_to_the_last_sample() {
    const RATE: u32 = 48_000;
    let mut project = passage(0);
    project.bpm = cadence_core::domain::Bpm::new(240.0).unwrap();
    let bank = impulses(RATE, &[0, 47_940, 47_999]);
    let dry = project.compile().unwrap();
    let (_, expected) = render_schedule_pcm(&[(0, &dry)], 0, 16, bank.clone(), RATE).unwrap();
    project.master.chain.push(bypassed(11));
    let score = project.compile().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let listen = dir.path().join("listen.wav");
    let bounce = dir.path().join("bounce.wav");
    let (report, bars) = render::render_bar_range_report(
        &score,
        &project.bar_map(),
        0..1,
        bank.clone(),
        Some(&Destination::unused(&listen)),
        RATE,
    )
    .unwrap();
    let (_, float) = render_schedule_f32(&[(0, &score)], 0, 16, bank.clone(), RATE).unwrap();
    let source = StereoSignalMeter::from_frames(&float);
    assert_eq!(bars[0].frames(), source.frames());
    assert_eq!(bars[0].peak(), source.peak());
    assert_eq!(bars[0].rms(), source.rms());
    assert!(float[47_999][0] > 0.1);
    assert_eq!(expected[47_999], float[47_999].map(quantize_pcm_i16));
    assert_eq!(expected[47_999], expected[47_940]);

    let bounced = render_bounce_wav(&score, bank.clone(), 0, 16, &bounce, RATE).unwrap();
    assert_eq!(bounced.mix, report.mix);
    let mut reader = hound::WavReader::open(&bounce).unwrap();
    assert_eq!(reader.spec().sample_format, hound::SampleFormat::Float);
    assert!(reader
        .samples::<f32>()
        .map(|v| quantize_pcm_i16(v.unwrap()))
        .eq(expected.iter().flatten().copied()));
    let stems = render_stems_with_samples_report(
        &project,
        &Default::default(),
        bank,
        plain_wav(&Destination::unused(dir.path()), RATE),
        0,
        16,
    )
    .unwrap();
    assert_eq!(stems.stems.len(), 1);
    for file in [&listen, &stems.master.path, &stems.stems[0].path] {
        let mut reader = hound::WavReader::open(file).unwrap();
        assert_eq!(reader.duration(), RATE);
        assert!(
            reader
                .samples::<i16>()
                .map(|v| v.unwrap())
                .eq(expected.iter().flatten().copied()),
            "{}",
            file.display()
        );
    }
}

#[test]
fn mixer_padding_does_not_advance_duck_recovery() {
    let samples = impulses(48_000, &[0, 24_000]);
    for target in [RackRef::Rack(1), RackRef::Master] {
        let mut project = passage(0);
        project.ducks.push(cadence_core::mixer::Duck {
            id: 1,
            name: "Pump".into(),
            source_lane: 1,
            target,
            depth: 0.8,
            recovery_ms: 1000.0,
        });
        let dry = project.compile().unwrap();
        project.master.chain.push(bypassed(11));
        let limited = project.compile().unwrap();
        project.racks.push(Rack::return_rack(2, "Unused"));
        let extra = project.compile().unwrap();
        let (_, reference) =
            render_schedule_f32(&[(0, &dry)], 0, 8, samples.clone(), 48_000).unwrap();
        assert!(reference[24_000][0] > 0.05 && reference[24_000][0] < 0.28);
        for (a, b) in [(&limited, &extra), (&limited, &dry), (&dry, &limited)] {
            let (_, output) =
                render_schedule_f32(&[(0, a), (4, b)], 0, 8, samples.clone(), 48_000).unwrap();
            assert_eq!(reference[24_000], output[24_000], "{target:?}");
        }
    }
}

#[test]
fn written_strip_motion_arrives_with_the_signal_through_parallel_and_serial_lookahead() {
    use cadence_core::mixer::MixerParamTarget;
    for rate in [44_100, 48_000, 96_000, 192_000] {
        let frames = rate as usize;
        let mut bank = impulses(rate, &[]);
        for (i, x) in Arc::get_mut(&mut bank[0].1)
            .unwrap()
            .left
            .iter_mut()
            .enumerate()
        {
            *x = if i % 64 < 32 { 0.25 } else { -0.25 };
        }
        let mut p = passage(0);
        p.racks[0].out.sends.push(RackSend {
            target: 2,
            amount: 0.4,
        });
        p.racks.push(Rack::return_rack(2, "Room"));
        let mut other = Rack::voice(3, "Parallel", RackPatch::default_synth());
        other.out.sends.push(RackSend {
            target: 2,
            amount: 0.1,
        });
        p.racks.push(other);
        let render = |song: &Project| {
            let mut score = song.compile().unwrap();
            for (rack, param, mode) in [
                (RackRef::Rack(1), OutParam::Gain, ValueMode::Hold),
                (RackRef::Rack(1), OutParam::Pan, ValueMode::Ramp),
                (RackRef::Rack(2), OutParam::Pan, ValueMode::Ramp),
                (RackRef::Master, OutParam::Gain, ValueMode::Ramp),
            ] {
                crate::test_fixtures::automate(
                    &mut score,
                    MixerParamTarget::Out { rack, param },
                    mode,
                    0.15,
                    4,
                    0.8,
                );
            }
            crate::test_fixtures::automate(
                &mut score,
                MixerParamTarget::Send {
                    rack: RackRef::Rack(1),
                    target: 2,
                },
                ValueMode::Ramp,
                0.,
                7,
                1.,
            );
            render_schedule_f32(&[(0, &score)], 0, 8, bank.clone(), rate)
                .unwrap()
                .1
        };
        let dry = render(&p);
        assert_eq!(dry.len(), frames);
        assert!(
            dry.last().unwrap()[0].abs() > 0.001,
            "{rate} Hz, first {:?}, last {:?}",
            dry[0],
            dry.last()
        );
        p.racks[0].chain.push(bypassed(41));
        p.racks[1].chain.push(bypassed(42));
        p.racks[2].chain.extend([bypassed(43), bypassed(44)]);
        p.master.chain.push(bypassed(45));
        let wet = render(&p);
        assert_eq!(dry.len(), wet.len());
        assert_eq!(
            dry.iter().zip(wet).position(|(a, b)| *a != b),
            None,
            "{rate} Hz"
        );
    }
}
