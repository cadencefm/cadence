use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::store::Destination;
use cadence_core::{
    assets::load_project_samples,
    dsp::{lin_to_db_f64, stereo_peak_db, StereoSignalMeter},
    mixer::LiveFlags,
    sampler::SampleLibrary,
    store::{read_bounded, MAX_PROJECT_BYTES},
    take::MAX_TAKE_BYTES,
};
use cadence_engine::audio::{
    render_schedule_measure, render_schedule_pcm, render_schedule_segments_measure, RenderReport,
};
use cadence_formats::project::{load_document, load_project, save_document};
use cadence_formats::take::load_take;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[derive(Clone, Copy)]
enum TailExpectation {
    /// Seamless loop whose final beat plays at full energy into bar 1.
    Looping,
    /// Song ends with an outro fade/ring that drops at least 6 dB below main peak.
    Decays,
    /// Song ends with an explicit tail decaying below -30 dBFS.
    Silent,
}

struct HygieneExpectation<'a> {
    name: &'a str,
    tail: TailExpectation,
}

fn measure_example_window(
    rel: &str,
    start_step: u64,
    steps: Option<u64>,
    sample_rate: u32,
) -> RenderReport {
    let path = repo_root().join(rel);
    let (project, flags) = load_document(&path).unwrap_or_else(|e| panic!("load {rel}: {e:#}"));
    let grooves = cadence_formats::filter_grooves::load_filter_grooves_from_roots(&[
        repo_root().join("presets")
    ])
    .compiled_bank();
    let compiled = project
        .compile_with_grooves(&flags, &[], grooves)
        .unwrap_or_else(|e| panic!("compile {rel}: {e:#}"));
    let mut library = SampleLibrary::from_roots_only(&[], Some(&path));
    let samples = load_project_samples(&compiled, &mut library);
    samples
        .ensure_ready()
        .unwrap_or_else(|e| panic!("samples {rel}: {e:#}"));
    let total_steps = project.arrangement_steps() as u64;
    let render_steps = steps.unwrap_or_else(|| total_steps.saturating_sub(start_step));
    render_schedule_measure(
        &[(0, &compiled)],
        start_step,
        render_steps,
        samples.bank,
        sample_rate,
    )
    .unwrap_or_else(|e| panic!("render {rel}: {e:#}"))
}

fn measure_take_window(
    example: &str,
    journal: &str,
    start_step: Option<u64>,
    tail_bars: u32,
    sample_rate: u32,
) -> RenderReport {
    let base = repo_root().join("examples").join(example);
    let project_path = base.join("project.json");
    let take_path = base.join("takes").join(journal);
    let take = load_take(&take_path).expect("load performance take");
    let grooves = cadence_formats::filter_grooves::load_filter_grooves_from_roots(&[
        repo_root().join("presets")
    ])
    .compiled_bank();
    let scores = take
        .compile_with_grooves(tail_bars, grooves)
        .expect("compile performance take");
    let mut library = SampleLibrary::from_roots_only(&[], Some(&project_path));
    let (schedule, banks): (Vec<_>, Vec<_>) = scores
        .iter()
        .map(|(at, score)| {
            let samples = load_project_samples(score, &mut library);
            samples
                .ensure_ready()
                .expect("performance take samples ready");
            ((*at, score), samples.bank)
        })
        .unzip();

    let (first_step, duration) = take.render_step_span(tail_bars).unwrap();
    let full_end = first_step + duration;
    let from = start_step.unwrap_or(first_step);
    let steps = full_end
        .checked_sub(from)
        .expect("performance take window start must precede end");

    render_schedule_segments_measure(&schedule, banks, from, steps, sample_rate)
        .expect("render performance take")
}

fn assert_signal_hygiene(expect: &HygieneExpectation, rep: &RenderReport) {
    let name = expect.name;
    assert!(rep.frames > 0, "{name}: rendered zero frames");

    for ch in 0..2 {
        assert!(
            rep.output.peak[ch].is_finite()
                && rep.output.rms[ch].is_finite()
                && rep.output.dc[ch].is_finite()
                && rep.tail.peak[ch].is_finite()
                && rep.tail.rms[ch].is_finite(),
            "{name}: non-finite signal statistics on ch {ch}: output={:?} tail={:?}",
            rep.output,
            rep.tail
        );
        assert!(
            rep.output.dc[ch].abs() < 0.005,
            "{name}: ch {ch} DC offset {:.6} exceeds 0.005",
            rep.output.dc[ch]
        );
        let rms_db = lin_to_db_f64(rep.output.rms[ch]);
        let peak_db = lin_to_db_f64(rep.output.peak[ch]);
        assert!(
            (-32.0..=-4.0).contains(&rms_db),
            "{name}: ch {ch} RMS {rms_db:.2} dBFS outside [-32.0, -4.0] dBFS"
        );
        assert!(
            (-18.0..=-0.05).contains(&peak_db),
            "{name}: ch {ch} peak {peak_db:.2} dBFS outside [-18.0, -0.05] dBFS"
        );
    }

    assert_eq!(
        rep.output.full_scale_samples, 0,
        "{name}: full-scale clipping detected ({} samples)",
        rep.output.full_scale_samples
    );
    for rack in &rep.racks {
        assert!(
            !rack.clipped && !rack.non_finite,
            "{name}: rack {:?} clipped or emitted non-finite samples (hot={}, in={:?}, out={:?})",
            rack.name,
            rack.hot,
            rack.input_peak_hold,
            rack.output_peak_hold
        );
    }

    let main_peak_db = stereo_peak_db(rep.output.peak);
    let tail_peak_db = stereo_peak_db(rep.tail.peak);
    if matches!(
        expect.tail,
        TailExpectation::Decays | TailExpectation::Silent
    ) {
        assert!(
            tail_peak_db <= main_peak_db - 6.0,
            "{name}: tail peak {tail_peak_db:.2} dBFS did not decay cleanly below main peak {main_peak_db:.2} dBFS"
        );
    }
    if matches!(expect.tail, TailExpectation::Silent) {
        assert!(
            tail_peak_db < -30.0,
            "{name}: explicit tail peak {tail_peak_db:.2} dBFS must decay below -30 dBFS"
        );
    }
}

// The release gate renders the entire score. Debug builds start long scores
// closer to the climax to exercise the transition into their final bars.
struct Example {
    slug: &'static str,
    tail: TailExpectation,
    debug_start: u64,
    performance: Option<(&'static str, u32)>,
}

impl Example {
    const fn score(slug: &'static str, tail: TailExpectation, debug_start: u64) -> Self {
        Self {
            slug,
            tail,
            debug_start,
            performance: None,
        }
    }

    const fn with_take(mut self, journal: &'static str, tail_bars: u32) -> Self {
        self.performance = Some((journal, tail_bars));
        self
    }
}

const EXAMPLES: &[Example] = &[
    Example::score("afterglow", TailExpectation::Decays, 832),
    Example::score("material-sketch", TailExpectation::Looping, 0),
    Example::score("shared-ground", TailExpectation::Looping, 320),
    Example::score("midnight-pulse", TailExpectation::Looping, 320),
    Example::score("glass-cathedral", TailExpectation::Decays, 320),
    Example::score("iron-circuit", TailExpectation::Silent, 576),
    Example::score("fivefold-live", TailExpectation::Silent, 704).with_take("set.take.jsonl", 2),
    Example::score("meridian", TailExpectation::Looping, 0).with_take("lead.take.jsonl", 0),
    Example::score("material-lab", TailExpectation::Silent, 0),
    Example::score("drum-machines", TailExpectation::Looping, 384),
];

fn file_names(dir: &Path, extension: &str) -> Vec<String> {
    let files = std::fs::read_dir(dir).into_iter().flatten();
    files
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == extension))
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect()
}

#[test]
fn no_example_project_or_take_contains_absolute_sample_paths() {
    fn check_paths(path: &Path, cap: u64) {
        let text = String::from_utf8(read_bounded(path, cap).unwrap()).unwrap();
        assert!(
            !text.contains("/Users/") && !text.contains("/home/") && !text.contains("C:\\"),
            "{} contains an absolute path",
            path.display()
        );
    }

    // A new song is checked too, here and for its sound.
    let mut songs: Vec<String> = std::fs::read_dir(repo_root().join("examples"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.path().join("project.json").is_file())
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect();
    let mut checked: Vec<&str> = EXAMPLES.iter().map(|example| example.slug).collect();
    songs.sort();
    checked.sort_unstable();
    assert_eq!(checked, songs);

    for example in EXAMPLES {
        let dir = repo_root().join("examples").join(example.slug);
        let project = dir.join("project.json");
        check_paths(&project, MAX_PROJECT_BYTES);
        load_project(&project).unwrap_or_else(|e| panic!("validate {}: {e:#}", project.display()));
        let takes = dir.join("takes");
        let checked: Vec<_> = example.performance.iter().map(|(take, _)| *take).collect();
        assert_eq!(checked, file_names(&takes, "jsonl"), "{}", example.slug);
        if takes.is_dir() {
            for entry in std::fs::read_dir(takes).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    check_paths(&path, MAX_TAKE_BYTES);
                    load_take(&path).unwrap_or_else(|e| panic!("load {}: {e:#}", path.display()));
                }
            }
        }
    }
}

fn write_synthetic_wav(path: &Path, sample_rate: u32, frames: usize, freq_hz: f64) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames {
        let s = (std::f64::consts::TAU * freq_hz * i as f64 / f64::from(sample_rate)).sin();
        w.write_sample((s * 16_000.0) as i16).unwrap();
    }
    w.finalize().unwrap();
}

fn synthetic_parity_project(sample_rel_path: Option<&str>) -> cadence_core::material::Project {
    use cadence_core::material::{
        Lane, Modulation, Node, NodeBody, Placement, Project, ValuePoint, ValueUnit,
    };
    use cadence_core::mixer::{
        ChorusPatch, DelayMode, DelayPatch, EffectDevice, EffectKind, EffectParam, LimiterPatch,
        OutParam, Rack, RackRef, RackSend, ReverbPatch,
    };
    use cadence_core::music::NoteEvent;
    use cadence_core::params::{ParamRef, ValueMode};
    use cadence_core::rack::RackPatch;

    let mut p = Project::empty();
    p.title = cadence_core::domain::SongName::parse("SyntheticParity").unwrap();
    p.bpm = cadence_core::domain::Bpm::new(124.0).unwrap();
    p.bars = cadence_core::domain::BarCount::new(2).unwrap();
    p.root_midi = 60;
    p.master.out.gain = 0.85;

    let mut r_synth = Rack::voice(1, "Synth", RackPatch::default_synth());
    r_synth.out.sends.push(RackSend {
        target: 3,
        amount: 0.3,
    });
    r_synth.chain.push(EffectDevice {
        id: 10,
        name: "Chorus".into(),
        bypassed: false,
        kind: EffectKind::Chorus(ChorusPatch {
            rate_hz: 1.2,
            depth: 0.55,
            width: 0.9,
            mix: 0.5,
            tone_hz: 18_000.0,
        }),
    });

    let mut ret_fx = Rack::return_rack(3, "Space");
    ret_fx.out.gain = 0.5;
    ret_fx.chain.push(EffectDevice {
        id: 11,
        name: "Delay".into(),
        bypassed: false,
        kind: EffectKind::Delay(DelayPatch {
            mode: DelayMode::PingPong,
            steps: 1.5,
            feedback: 0.45,
            mix: 0.5,
            tone_hz: 18_000.0,
        }),
    });
    ret_fx.chain.push(EffectDevice {
        id: 12,
        name: "Reverb".into(),
        bypassed: false,
        kind: EffectKind::Reverb(ReverbPatch {
            size: 0.45,
            decay_seconds: 0.6,
            mix: 0.6,
            ..ReverbPatch::default()
        }),
    });

    p.racks.push(r_synth);
    if let Some(rel) = sample_rel_path {
        let mut smp_rack = RackPatch::default_sampler();
        for (_, _, smp) in smp_rack.sampler_modules_mut() {
            smp.path = Some(rel.into());
        }
        let mut r_smp = Rack::voice(2, "Sampler", smp_rack);
        r_smp.out.sends.push(RackSend {
            target: 3,
            amount: 0.25,
        });
        p.racks.push(r_smp);
    }
    p.racks.push(ret_fx);

    p.master.chain.push(EffectDevice {
        id: 13,
        name: "Limiter".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db: -1.0,
            input_drive_db: 2.0,
            release_ms: 60.0,
            mix: 1.0,
        }),
    });

    let synth_events: Vec<NoteEvent> = [
        (0_u32, 1_i16, 0.9_f32),
        (4, 3, 0.8),
        (8, 5, 0.95),
        (12, 4, 0.75),
    ]
    .into_iter()
    .map(|(step, deg, vel)| {
        NoteEvent::degree(step, deg)
            .with_velocity(Velocity::new(vel).unwrap())
            .with_gate(NoteGate::new(1.5).unwrap())
    })
    .collect();
    let smp_events: Vec<NoteEvent> = [2_u32, 6, 10, 14]
        .into_iter()
        .map(|step| {
            NoteEvent::degree(step, 1)
                .with_velocity(Velocity::new(0.85).unwrap())
                .with_gate(NoteGate::new(1.0).unwrap())
        })
        .collect();
    p.nodes = vec![
        Node::named(
            1,
            "Lead",
            NodeBody::Notes {
                length_steps: 16,
                events: synth_events,
            },
        ),
        Node::named(
            2,
            "Hits",
            NodeBody::Notes {
                length_steps: 16,
                events: smp_events,
            },
        ),
        Node::named(
            3,
            "Mod",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 32,
                mode: ValueMode::Ramp,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.2,
                    },
                    ValuePoint {
                        step: 16,
                        value: 0.8,
                    },
                ],
            },
        ),
    ];

    let mut lane1 = Lane::new(1, "Synth", 1);
    lane1.placements.push(Placement::new(1, 1, 0, 32));
    p.lanes.push(lane1);

    if sample_rel_path.is_some() {
        let mut lane2 = Lane::new(2, "Sampler", 2);
        lane2.placements.push(Placement::new(2, 2, 0, 32));
        p.lanes.push(lane2);
    }

    p.modulations.push(Modulation {
        id: 1,
        name: "ChorusRate".into(),
        target: ParamRef::Effect {
            device: 10,
            param: EffectParam::Rate,
        },
        node: 3,
    });
    p.modulations.push(Modulation {
        id: 2,
        name: "SynthGain".into(),
        target: ParamRef::Out {
            rack: RackRef::Rack(1),
            param: OutParam::Gain,
        },
        node: 3,
    });
    p
}

#[test]
fn absolute_sample_paths_are_rejected_and_save_stays_portable() {
    let mut project = synthetic_parity_project(None);
    let mut bad_rack = cadence_core::rack::RackPatch::default_sampler();
    for (_, _, smp) in bad_rack.sampler_modules_mut() {
        smp.path = Some("/tmp/not-portable.wav".into());
    }
    project.racks.push(cadence_core::mixer::Rack::voice(
        999,
        "BadSampler",
        bad_rack,
    ));
    assert!(
        project.validate().is_err(),
        "absolute sample paths must fail validation"
    );

    // Relative sibling save stays portable (../...)
    let dir = tempfile::tempdir().unwrap();
    let sample_dir = dir.path().join("kit");
    let proj_dir = dir.path().join("song");
    std::fs::create_dir_all(&sample_dir).unwrap();
    std::fs::create_dir_all(&proj_dir).unwrap();
    write_synthetic_wav(&sample_dir.join("hit.wav"), 8_000, 64, 440.0);

    let p = synthetic_parity_project(Some("../kit/hit.wav"));
    let proj_path = proj_dir.join("project.json");
    let lib = SampleLibrary::from_roots_only(&[], Some(&proj_path));
    let app = cadence_app::App::with_host_io(
        p,
        LiveFlags::default(),
        proj_path.clone(),
        lib,
        cadence::host::FormatsHostIo::os(dir.path().join("config.json")),
    )
    .unwrap();
    app.save_project(&cadence_app::Approved::unused(&proj_path))
        .unwrap();
    let saved = String::from_utf8(read_bounded(&proj_path, MAX_PROJECT_BYTES).unwrap()).unwrap();
    assert!(saved.contains("../kit/hit.wav"), "saved path: {saved}");
    assert!(!Path::new("../kit/hit.wav").is_absolute());
    let reloaded = load_project(&proj_path).unwrap();
    assert_eq!(reloaded.voice_patch(2), app.project().voice_patch(2));
}

fn seeded_parity_project(seed: u32) -> cadence_core::material::Project {
    use cadence_core::material::{Node, NodeBody, TransformOp};

    let mut project = synthetic_parity_project(Some("./hit.wav"));
    let id = project.max_id() + 1;
    let placement = &mut project.lanes[0].placements[0];
    project.nodes.push(Node::named(
        id,
        "Lead variation",
        NodeBody::Apply {
            op: TransformOp::Chance {
                probability: 0.5,
                seed,
            },
            bypassed: false,
            main: placement.node,
            side: Vec::new(),
        },
    ));
    placement.node = id;
    project
}

#[test]
fn same_host_render_is_sample_deterministic() {
    // Exact PCM is a same-build contract. Each run decodes the project, compiles
    // Chance, loads a fresh bank and starts a fresh engine at the same step.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.json");
    const SAMPLE_RATE: u32 = 24_000;
    write_synthetic_wav(&dir.path().join("hit.wav"), SAMPLE_RATE, 4_800, 330.0);
    let render = || {
        let (project, flags) = load_document(&path).unwrap();
        let compiled = project.compile_with_flags(&flags).unwrap();
        let mut library = SampleLibrary::from_roots_only(&[], Some(&path));
        let samples = load_project_samples(&compiled, &mut library);
        samples.ensure_ready().unwrap();
        let steps = project.arrangement_steps() as u64;
        let played: Vec<_> = (0..steps)
            .filter(|step| {
                compiled
                    .step_events(*step)
                    .iter()
                    .any(|event| event.lane_id == Some(project.lanes[0].id))
            })
            .collect();
        let (report, pcm) =
            render_schedule_pcm(&[(0, &compiled)], 0, steps, samples.bank, SAMPLE_RATE).unwrap();
        (played, report, pcm)
    };

    let mut project = seeded_parity_project(17);
    save_document(&Destination::unused(&path), &project, &LiveFlags::default()).unwrap();
    let (played, report, pcm) = render();
    assert!(
        (1..8).contains(&played.len()),
        "Chance must both pass and suppress notes: {played:?}"
    );
    let (again, repeated_report, repeated_pcm) = render();
    assert_eq!(played, again);
    assert!(pcm == repeated_pcm, "fresh renders must be bit-identical");
    assert_eq!(report, repeated_report);
    assert!(report.output.peak.iter().all(|peak| *peak > 0.05));

    // Preserve the timing and seed while changing the sounding lead's dynamics.
    let cadence_core::material::NodeBody::Notes { events, .. } = &mut project.nodes[0].body else {
        panic!("the lead must be a notes source");
    };
    for event in events {
        event.velocity = Velocity::clamped(event.velocity.as_f32() * 0.5);
    }
    save_document(
        &Destination::replacing(&path),
        &project,
        &LiveFlags::default(),
    )
    .unwrap();
    let (quieter, _, quieter_pcm) = render();
    assert_eq!(played, quieter);
    assert!(pcm != quieter_pcm, "the lead's velocity must affect PCM");

    save_document(
        &Destination::replacing(&path),
        &seeded_parity_project(42),
        &LiveFlags::default(),
    )
    .unwrap();
    let (variation, _, variation_pcm) = render();
    assert_ne!(
        played, variation,
        "the seed must affect the musical decisions"
    );
    assert!(
        pcm != variation_pcm,
        "the different decisions must be audible"
    );
}

#[test]
fn offline_compile_and_live_ring_window_have_exact_parity() {
    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("hit.wav");
    write_synthetic_wav(&wav_path, 24_000, 4_800, 330.0);
    let proj_path = dir.path().join("project.json");
    let project = seeded_parity_project(17);
    let compiled = project.compile().unwrap();
    let mut offline_lib = SampleLibrary::from_roots_only(&[], Some(&proj_path));
    let offline_samples = load_project_samples(&compiled, &mut offline_lib);
    offline_samples.ensure_ready().unwrap();

    let live_lib = SampleLibrary::from_roots_only(&[], Some(&proj_path));
    let app = cadence_app::App::with_host_io(
        project,
        LiveFlags::default(),
        proj_path,
        live_lib,
        cadence::host::FormatsHostIo::os(dir.path().join("config.json")),
    )
    .unwrap();

    let steps = 2 * 16;
    let (rep_offline, pcm_offline) =
        render_schedule_pcm(&[(0, &compiled)], 0, steps, offline_samples.bank, 24_000).unwrap();
    let (rep_live, pcm_live) = render_schedule_pcm(
        &[(0, app.audio_project())],
        0,
        steps,
        app.sample_bank(),
        24_000,
    )
    .unwrap();

    assert_eq!(
        pcm_offline, pcm_live,
        "offline project.compile() and App::audio_project() live ring window must render identically"
    );
    assert_eq!(rep_offline, rep_live);
    assert!(rep_offline.output.peak[0] > 0.05 && rep_offline.output.rms[0] > 0.01);
}

#[test]
fn all_examples_and_takes_pass_signal_hygiene() {
    let sr = if cfg!(debug_assertions) {
        24_000
    } else {
        48_000
    };
    std::thread::scope(|scope| {
        for example in EXAMPLES {
            let Example {
                slug,
                tail,
                debug_start,
                performance,
            } = *example;
            let start = if cfg!(debug_assertions) {
                debug_start
            } else {
                0
            };
            scope.spawn(move || {
                let path = format!("examples/{slug}/project.json");
                let report = measure_example_window(&path, start, None, sr);
                assert_signal_hygiene(&HygieneExpectation { name: slug, tail }, &report);
            });
            if let Some((journal, tail_bars)) = performance {
                scope.spawn(move || {
                    let report = measure_take_window(
                        slug,
                        journal,
                        (start > 0).then_some(start),
                        tail_bars,
                        sr,
                    );
                    let name = format!("{slug}/{journal}");
                    assert_signal_hygiene(&HygieneExpectation { name: &name, tail }, &report);
                });
            }
        }
    });
}

#[test]
fn equal_power_pan_law_preserves_stereo_power_across_synth_and_sampler() {
    use cadence_core::material::{Lane, Node, NodeBody, Placement, Project};
    use cadence_core::mixer::Rack;
    use cadence_core::music::NoteEvent;
    use cadence_core::rack::{
        module_sample_key, EnvModule, InPort, ModuleKind, OutModule, PatchCable, RackModule,
        RackPatch, RackZone, SamplerModule, VcaModule, VcoModule, VoiceSettings, Waveform,
    };
    use cadence_core::sampler::{SampleData, SampleMetadata};
    use std::sync::Arc;

    let sr = 24_000u32;
    let measure_power = |rack: RackPatch, bank: cadence_core::runtime::SampleBank| -> f64 {
        let mut p = Project::empty();
        p.bpm = cadence_core::domain::Bpm::DEFAULT;
        p.bars = cadence_core::domain::BarCount::new(1).unwrap();
        p.master.out.gain = 1.0;
        p.racks.push(Rack::voice(1, "Src", rack));
        p.nodes.push(Node::named(
            1,
            "Hold",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 1)
                    .with_velocity(Velocity::new(0.9).unwrap())
                    .with_gate(NoteGate::new(4.0).unwrap())],
            },
        ));
        let mut lane = Lane::new(1, "Pan", 1);
        lane.placements.push(Placement::new(1, 1, 0, 16));
        p.lanes.push(lane);
        let score = p.compile().unwrap();
        let (_, pcm) = render_schedule_pcm(&[(0, &score)], 0, 4, bank, sr).unwrap();
        let slice = &pcm[1000..pcm.len() - 1000];
        let mut power = 0.0_f64;
        for f in slice {
            let l = f64::from(f[0]) / 32768.0;
            let r = f64::from(f[1]) / 32768.0;
            power += l * l + r * r;
        }
        power / slice.len() as f64
    };

    let make_synth_rack = |pan: f32| RackPatch {
        kit_name: String::new(),
        zones: vec![RackZone {
            id: 1,
            name: "Synth".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
            low_vel: 0.0,
            high_vel: 1.0,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            muted: false,
            solo: false,
            voice: VoiceSettings::default(),
            modules: vec![
                RackModule::new(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        level: 0.7,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    3,
                    "Env",
                    ModuleKind::Env(EnvModule {
                        attack_ms: 1.0,
                        decay_ms: 1.0,
                        sustain: 1.0,
                        ..EnvModule::default()
                    }),
                ),
                RackModule::new(
                    4,
                    "Out",
                    ModuleKind::Out(OutModule {
                        gain_db: 0.0,
                        pan,
                        spread: 0.0,
                        dc_block: false,
                    }),
                ),
            ],
            cables: vec![
                PatchCable::new(1, 1, 2, InPort::In, 1.0),
                PatchCable::new(2, 2, 4, InPort::In, 1.0),
                PatchCable::new(3, 3, 2, InPort::Cv, 1.0),
            ],
        }],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
        panel_pins: Vec::new(),
    };

    // 1. Synth mono equal-power pan across [-1, 1]
    let synth_center = measure_power(make_synth_rack(0.0), Vec::new());
    for pan in [-1.0_f32, -0.5, 0.5, 1.0] {
        let pw = measure_power(make_synth_rack(pan), Vec::new());
        let diff_db = lin_to_db_f64((pw / synth_center).sqrt());
        assert!(
            diff_db.abs() < 0.15,
            "Synth pan={pan} power drifted {diff_db:+.3} dB from center"
        );
    }

    // 2. Sampler mono equal-power pan across [-1, 1]
    let frames = 24_000;
    let sine: Box<[f32]> = (0..frames)
        .map(|i| 0.5 * (std::f64::consts::TAU * 220.0 * i as f64 / f64::from(sr)).sin() as f32)
        .collect::<Vec<_>>()
        .into_boxed_slice();
    let sample = Arc::new(SampleData {
        path_label: "./pan_ref.wav".into(),
        resolved_path: PathBuf::from("pan_ref.wav"),
        name: "pan_ref".into(),
        sample_rate: sr,
        channels: 1,
        frames,
        left: sine,
        right: None,
        peaks: vec![(-0.5, 0.5); 64].into_boxed_slice(),
        meta: SampleMetadata::default(),
    });
    let make_sampler_rack = |pan: f32| RackPatch {
        kit_name: String::new(),
        zones: vec![RackZone {
            id: 1,
            name: "Sampler".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
            low_vel: 0.0,
            high_vel: 1.0,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            muted: false,
            solo: false,
            voice: VoiceSettings::default(),
            modules: vec![
                RackModule::new(
                    1,
                    "Sampler",
                    ModuleKind::Sampler(SamplerModule {
                        path: Some("./pan_ref.wav".into()),
                        root_midi: 60,
                        one_shot: false,
                        ..SamplerModule::default()
                    }),
                ),
                RackModule::new(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    3,
                    "Env",
                    ModuleKind::Env(EnvModule {
                        attack_ms: 1.0,
                        decay_ms: 1.0,
                        sustain: 1.0,
                        ..EnvModule::default()
                    }),
                ),
                RackModule::new(
                    4,
                    "Out",
                    ModuleKind::Out(OutModule {
                        gain_db: 0.0,
                        pan,
                        spread: 0.0,
                        dc_block: false,
                    }),
                ),
            ],
            cables: vec![
                PatchCable::new(1, 1, 2, InPort::In, 1.0),
                PatchCable::new(2, 2, 4, InPort::In, 1.0),
                PatchCable::new(3, 3, 2, InPort::Cv, 1.0),
            ],
        }],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
        panel_pins: Vec::new(),
    };
    let sample_key = module_sample_key(1, 1, 1);
    let smp_center = measure_power(
        make_sampler_rack(0.0),
        vec![(sample_key, Arc::clone(&sample))],
    );
    for pan in [-1.0_f32, -0.5, 0.5, 1.0] {
        let pw = measure_power(
            make_sampler_rack(pan),
            vec![(sample_key, Arc::clone(&sample))],
        );
        let diff_db = lin_to_db_f64((pw / smp_center).sqrt());
        assert!(
            diff_db.abs() < 0.15,
            "Sampler pan={pan} power drifted {diff_db:+.3} dB from center"
        );
    }
}

#[test]
fn unity_master_and_limiter_ceiling_enforce_exact_dbfs_bounds() {
    use cadence_core::material::{Lane, Node, NodeBody, Placement, Project};
    use cadence_core::mixer::{EffectDevice, EffectKind, LimiterPatch, Rack};
    use cadence_core::music::NoteEvent;
    use cadence_core::rack::{
        EnvModule, InPort, ModuleKind, OutModule, PatchCable, RackModule, RackPatch, RackZone,
        VcaModule, VcoModule, VoiceSettings, Waveform,
    };

    let sr = 24_000u32;
    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(1).unwrap();
    p.root_midi = 60;
    p.master.out.gain = 1.0;
    let events: Vec<NoteEvent> = (0..16)
        .map(|s| {
            NoteEvent::degree(s, 1)
                .with_velocity(Velocity::MAX)
                .with_gate(NoteGate::new(4.0).unwrap())
        })
        .collect();
    p.nodes.push(Node::named(
        1,
        "Wall",
        NodeBody::Notes {
            length_steps: 16,
            events,
        },
    ));
    let wall_rack = RackPatch {
        kit_name: String::new(),
        zones: vec![RackZone {
            id: 1,
            name: "Wall".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
            low_vel: 0.0,
            high_vel: 1.0,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            muted: false,
            solo: false,
            voice: VoiceSettings::default(),
            modules: vec![
                RackModule::new(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        level: 1.0,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    3,
                    "Env",
                    ModuleKind::Env(EnvModule {
                        attack_ms: 1.0,
                        sustain: 1.0,
                        ..EnvModule::default()
                    }),
                ),
                RackModule::new(4, "Out", ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(1, 1, 2, InPort::In, 1.0),
                PatchCable::new(2, 2, 4, InPort::In, 1.0),
                PatchCable::new(3, 3, 2, InPort::Cv, 1.0),
            ],
        }],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
        panel_pins: Vec::new(),
    };
    p.racks.push(Rack::voice(1, "WallSynth", wall_rack));
    let mut lane = Lane::new(1, "Wall", 1);
    lane.placements.push(Placement::new(1, 1, 0, 16));
    p.lanes.push(lane);

    // Master Limiter at -3.0 dBFS with +12 dB drive must hit ceiling tightly with 0 clips.
    let ceiling_db = -3.0_f32;
    let ceiling_lin = f64::from(cadence_core::dsp::db_to_lin(ceiling_db));
    p.master.chain.push(EffectDevice {
        id: 50,
        name: "Master Limiter".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db,
            input_drive_db: 12.0,
            release_ms: 50.0,
            mix: 1.0,
        }),
    });
    let score = p.compile().unwrap();
    let (rep, _) = render_schedule_pcm(&[(0, &score)], 0, 16, Vec::new(), sr).unwrap();
    assert_eq!(rep.output.full_scale_samples, 0);
    let peak = rep.output.peak[0].max(rep.output.peak[1]);
    assert!(
        peak <= ceiling_lin + 0.002 && peak >= ceiling_lin - 0.02,
        "Master Limiter at -3 dBFS must land accurately at ceiling without hidden tanh loss: peak={peak:.4}, ceiling={ceiling_lin:.4}"
    );
}

#[test]
fn rack_zone_velocity_split_gain_and_choke_invariants() {
    use cadence_core::material::{Lane, Node, NodeBody, Placement, Project};
    use cadence_core::mixer::Rack;
    use cadence_core::music::NoteEvent;
    use cadence_core::rack::{
        EnvModule, InPort, ModuleKind, OutModule, PatchCable, RackModule, RackPatch, RackZone,
        VcaModule, VcoModule, VoiceSettings, Waveform,
    };

    let sr = 24_000u32;
    let tone_zone = |id: u16,
                     name: &str,
                     low_vel: f32,
                     high_vel: f32,
                     gain_db: f32,
                     choke_group: Option<u8>,
                     pan: f32| RackZone {
        id,
        name: name.into(),
        low_midi: 60,
        high_midi: 60,
        root_midi: 60,
        low_vel,
        high_vel,
        gain_db,
        pan: 0.0,
        choke_group,
        muted: false,
        solo: false,
        voice: VoiceSettings::default(),
        modules: vec![
            RackModule::new(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    level: 0.6,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(2, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                3,
                "Env",
                ModuleKind::Env(EnvModule {
                    attack_ms: 0.5,
                    decay_ms: 10.0,
                    sustain: 0.8,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                4,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan,
                    spread: 0.0,
                    dc_block: false,
                }),
            ),
        ],
        cables: vec![
            PatchCable::new(1, 1, 2, InPort::In, 1.0),
            PatchCable::new(2, 2, 4, InPort::In, 1.0),
            PatchCable::new(3, 3, 2, InPort::Cv, 1.0),
        ],
    };

    // Velocity split [0.0, 0.5) left-only vs [0.5, 1.0] right-only: velocity == 0.5 must ONLY trigger right!
    let z_low = tone_zone(1, "LowL", 0.0, 0.5, 0.0, None, -1.0);
    let z_high = tone_zone(2, "HighR", 0.5, 1.0, 6.0, Some(1), 1.0);

    let kit = RackPatch {
        kit_name: "SplitKit".into(),
        zones: vec![z_low, z_high],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
        panel_pins: Vec::new(),
    };
    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(1).unwrap();
    p.root_midi = 60;
    p.master.out.gain = 1.0;
    p.racks.push(Rack::voice(1, "SplitKit", kit));
    p.nodes.push(Node::named(
        1,
        "Split",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 1)
                .with_velocity(Velocity::new(0.5).unwrap())
                .with_gate(NoteGate::new(2.0).unwrap())],
        },
    ));
    let mut lane = Lane::new(1, "Kit", 1);
    lane.placements.push(Placement::new(1, 1, 0, 16));
    p.lanes.push(lane);

    let score = p.compile().unwrap();
    let (rep, _) = render_schedule_pcm(&[(0, &score)], 0, 4, Vec::new(), sr).unwrap();
    assert!(
        rep.output.peak[0] < 1e-4 && rep.output.peak[1] > 0.2,
        "velocity boundary 0.5 must trigger ONLY HighR (no LowL double-trigger): peak={:?}",
        rep.output.peak
    );

    // Choke invariant: a second zone in choke_group Some(1) on MIDI 62 (degree 2 in C major)
    // triggered at step 1 must immediately choke the sustaining HighR voice on right channel.
    let mut z_choker = tone_zone(3, "ChokerL", 0.0, 1.0, 0.0, Some(1), -1.0);
    z_choker.low_midi = 62;
    z_choker.high_midi = 62;
    z_choker.root_midi = 62;
    if let ModuleKind::Env(env) = &mut z_choker.modules[2].kind {
        env.decay_ms = 5.0;
        env.sustain = 0.0;
        env.release_ms = 5.0;
    }
    p.racks[0].voice_patch_mut().unwrap().zones.push(z_choker);
    p.nodes[0].body = NodeBody::Notes {
        length_steps: 4,
        events: vec![
            NoteEvent::degree(0, 1)
                .with_velocity(Velocity::new(0.8).unwrap())
                .with_gate(NoteGate::new(3.5).unwrap()),
            NoteEvent::degree(1, 2)
                .with_velocity(Velocity::new(0.8).unwrap())
                .with_gate(NoteGate::new(0.25).unwrap()),
        ],
    };
    let choke_score = p.compile().unwrap();
    let (_, pcm) = render_schedule_pcm(&[(0, &choke_score)], 0, 4, Vec::new(), sr).unwrap();
    // By step 3 (last quarter of the 4-step render), HighR (right channel) must be choked silent.
    let tail_start = (pcm.len() * 3) / 4;
    let right_tail_peak = pcm[tail_start..]
        .iter()
        .map(|s| (s[1] as f32 / i16::MAX as f32).abs())
        .fold(0.0f32, f32::max);
    assert!(
        right_tail_peak < 0.02,
        "ChokerL in choke_group 1 must silence sustaining HighR by step 3, got right_tail_peak={right_tail_peak:.4}"
    );
}

#[test]
fn mixed_meter_sections_and_sub_step_offsets_render_with_exact_timing() {
    use cadence_core::material::{
        ConductorSlots, Item, Lane, Node, NodeBody, Placement, Project, Section, SectionInstance,
    };
    use cadence_core::mixer::Rack;
    use cadence_core::music::{NoteEvent, TimeSignature};
    use cadence_core::rack::{RackPatch, RackTemplate};

    let sr = 48_000u32;
    let meter_4_4 = TimeSignature::new(4, 4).unwrap();
    let meter_7_8 = TimeSignature::new(7, 8).unwrap();
    let meter_6_8 = TimeSignature::new(6, 8).unwrap();

    let mut project = Project::empty();
    project.title = cadence_core::domain::SongName::parse("Mixed Meter Timing").unwrap();
    project.bpm = cadence_core::domain::Bpm::DEFAULT;
    project.time_signature = meter_4_4;
    project.bars = cadence_core::domain::BarCount::new(6).unwrap(); // 2 bars 4/4 (32) + 2 bars 7/8 (28) + 2 bars 6/8 (24) = 84 steps
    project.root_midi = 60;
    project.master.out.gain = 0.8;
    project.racks.push(Rack::voice(
        1,
        "Lead",
        RackPatch::from_template(RackTemplate::Synth),
    ));

    // Node 1: 16-step 4/4 figure with fractional triplet sub-step hits on step 0 and flam on step 4.
    project.nodes.push(Node::named(
        1,
        "Pulse4",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                NoteEvent::midi(0, 60)
                    .with_velocity(Velocity::new(0.85).unwrap())
                    .with_gate(NoteGate::new(0.3).unwrap()),
                NoteEvent::midi(0, 64)
                    .with_offset(1.0 / 3.0)
                    .with_velocity(Velocity::new(0.75).unwrap())
                    .with_gate(NoteGate::new(0.3).unwrap()),
                NoteEvent::midi(0, 67)
                    .with_offset(2.0 / 3.0)
                    .with_velocity(Velocity::new(0.80).unwrap())
                    .with_gate(NoteGate::new(0.3).unwrap()),
                NoteEvent::midi(4, 62)
                    .with_velocity(Velocity::new(0.82).unwrap())
                    .with_gate(NoteGate::new(0.4).unwrap()),
                NoteEvent::midi(4, 69)
                    .with_offset(0.5)
                    .with_velocity(Velocity::new(0.78).unwrap())
                    .with_gate(NoteGate::new(0.4).unwrap()),
                NoteEvent::midi(8, 65)
                    .with_velocity(Velocity::new(0.85).unwrap())
                    .with_gate(NoteGate::new(0.75).unwrap()),
                NoteEvent::midi(12, 67)
                    .with_velocity(Velocity::new(0.82).unwrap())
                    .with_gate(NoteGate::new(0.75).unwrap()),
            ],
        },
    ));
    // Node 2: 14-step 7/8 pattern (2+2+2+2+2+2+2 steps).
    project.nodes.push(Node::named(
        2,
        "Bridge7",
        NodeBody::Notes {
            length_steps: 14,
            events: vec![
                NoteEvent::midi(0, 62)
                    .with_velocity(Velocity::new(0.86).unwrap())
                    .with_gate(NoteGate::new(0.5).unwrap()),
                NoteEvent::midi(4, 65)
                    .with_velocity(Velocity::new(0.82).unwrap())
                    .with_gate(NoteGate::new(0.5).unwrap()),
                NoteEvent::midi(8, 69)
                    .with_velocity(Velocity::new(0.84).unwrap())
                    .with_gate(NoteGate::new(0.5).unwrap()),
                NoteEvent::midi(12, 72)
                    .with_velocity(Velocity::new(0.88).unwrap())
                    .with_gate(NoteGate::new(0.5).unwrap()),
            ],
        },
    ));
    // Node 3: 12-step 6/8 compound pattern (two dotted-quarter beats of 6 steps).
    project.nodes.push(Node::named(
        3,
        "Waltz6",
        NodeBody::Notes {
            length_steps: 12,
            events: vec![
                NoteEvent::midi(0, 60)
                    .with_velocity(Velocity::new(0.88).unwrap())
                    .with_gate(NoteGate::new(0.8).unwrap()),
                NoteEvent::midi(6, 67)
                    .with_velocity(Velocity::new(0.84).unwrap())
                    .with_gate(NoteGate::new(0.8).unwrap()),
            ],
        },
    ));

    project.lanes.push(Lane::new(1, "Lead", 1));

    // Three consecutive sections with distinct meters.
    let mut sec_a = Section::new(100, "Intro", 32);
    sec_a.items.push(Item::Play {
        lane: 1,
        placement: Placement::new(101, 1, 0, 32),
    });
    let mut sec_b = Section::new(200, "Bridge", 28);
    sec_b.conductor = ConductorSlots {
        time_signature: Some(meter_7_8),
        ..ConductorSlots::default()
    };
    sec_b.items.push(Item::Play {
        lane: 1,
        placement: Placement::new(201, 2, 0, 28),
    });
    let mut sec_c = Section::new(300, "Waltz", 24);
    sec_c.conductor = ConductorSlots {
        time_signature: Some(meter_6_8),
        ..ConductorSlots::default()
    };
    sec_c.items.push(Item::Play {
        lane: 1,
        placement: Placement::new(301, 3, 0, 24),
    });
    project.sections = vec![sec_a, sec_b, sec_c];
    project.instances = vec![
        SectionInstance::new(1000, 100, 0),
        SectionInstance::new(2000, 200, 32),
        SectionInstance::new(3000, 300, 60),
    ];

    project.validate().expect("mixed-meter project valid");
    let map = project.bar_map();
    assert_eq!(project.arrangement_steps(), 84);
    assert_eq!(map.bars_covering(84), 6);
    assert_eq!(map.bar_start(0), 0);
    assert_eq!(map.bar_start(2), 32);
    assert_eq!(map.bar_start(4), 60);
    assert_eq!(map.bar_start(6), 84);
    assert_eq!(map.bar_at_step(32).meter, meter_7_8);
    assert_eq!(map.bar_at_step(60).meter, meter_6_8);

    let score = project.compile().expect("compile mixed-meter project");
    let (rep, pcm_a) = render_schedule_pcm(&[(0, &score)], 0, 84, Vec::new(), sr).unwrap();
    // At 120 BPM, 1 sixteenth step = 0.125s = 6000 frames; 84 steps = 504,000 frames.
    assert_eq!(
        rep.frames,
        84 * 6_000,
        "exact frame count for 84-step mixed meter"
    );
    assert_eq!(pcm_a.len(), 84 * 6_000);
    for ch in 0..2 {
        assert!(rep.output.peak[ch].is_finite() && rep.output.rms[ch].is_finite());
        assert!(
            rep.output.peak[ch] > 0.05 && rep.output.peak[ch] <= 1.0,
            "mixed-meter peak out of clean range on ch {ch}: {:.4}",
            rep.output.peak[ch]
        );
    }

    // Confirm all three meter sections produce non-silent energy.
    let section_peak = |pcm: &[[i16; 2]], start_step: usize, end_step: usize| -> f32 {
        pcm[start_step * 6_000..end_step * 6_000]
            .iter()
            .flat_map(|f| f.iter())
            .map(|&s| (s as f32 / i16::MAX as f32).abs())
            .fold(0.0f32, f32::max)
    };
    assert!(
        section_peak(&pcm_a, 0, 32) > 0.05,
        "4/4 Intro must be audible"
    );
    assert!(
        section_peak(&pcm_a, 32, 60) > 0.05,
        "7/8 Bridge must be audible"
    );
    assert!(
        section_peak(&pcm_a, 60, 84) > 0.05,
        "6/8 Waltz must be audible"
    );

    // Shift the sub-step flam on step 4 from offset 0.5 to 0.25 and verify PCM changes audibly.
    let mut shifted = project.clone();
    if let NodeBody::Notes { events, .. } = &mut shifted.nodes[0].body {
        let flam = events
            .iter_mut()
            .find(|e| e.step == 4 && (e.offset - 0.5).abs() < 1e-4)
            .expect("step 4 sub-step flam");
        flam.offset = 0.25;
    }
    let shifted_score = shifted.compile().expect("compile shifted sub-step");
    let (_, pcm_b) = render_schedule_pcm(&[(0, &shifted_score)], 0, 16, Vec::new(), sr).unwrap();
    let max_diff = pcm_a[4 * 6_000..6 * 6_000]
        .iter()
        .zip(&pcm_b[4 * 6_000..6 * 6_000])
        .map(|(a, b)| ((a[0] as i32 - b[0] as i32).abs()).max((a[1] as i32 - b[1] as i32).abs()))
        .max()
        .unwrap_or(0);
    assert!(
        max_diff > 1000,
        "nudging sub-step offset 0.5 -> 0.25 must audibly shift transient (max_diff={max_diff})"
    );
}

fn radix2_fft_magnitudes(samples: &[f64]) -> Vec<f64> {
    let n = samples.len();
    assert!(n.is_power_of_two());
    let mut re = samples.to_vec();
    let mut im = vec![0.0_f64; n];

    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= n {
        let half = len / 2;
        let ang = -2.0 * std::f64::consts::PI / (len as f64);
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        for i in (0..n).step_by(len) {
            let mut w_re = 1.0_f64;
            let mut w_im = 0.0_f64;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                let next_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
                w_im = next_im;
            }
        }
        len <<= 1;
    }

    (0..=n / 2)
        .map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt() + 1e-12)
        .collect()
}

#[test]
fn factory_synth_drum_kits_satisfy_module_budgets_crash_acoustics_choke_and_multistyle_grooves() {
    use cadence_core::material::{Lane, Node, NodeBody, Placement, Project};
    use cadence_core::mixer::Rack;
    use cadence_core::music::NoteEvent;
    use cadence_core::rack::drum_midi;

    let root = repo_root();
    let catalog = cadence_formats::presets::discover_from_roots(&[root.join("presets")]);

    // 1. Verify lean module budgets, zone counts, and 16 panel pins across all three synth kits.
    let mut kits = Vec::new();
    for (slug, expected_zones, max_modules) in [
        ("tr-909-synth", 11usize, 120usize),
        ("tr-808-synth", 16usize, 140usize),
        ("edm-kit-synth", 11usize, 120usize),
    ] {
        let entry = catalog
            .entries()
            .iter()
            .find(|e| e.id == slug)
            .unwrap_or_else(|| panic!("missing synth kit preset {slug}"));
        entry.patch.validate().expect("validate synth kit patch");
        assert_eq!(entry.patch.zones.len(), expected_zones, "{slug} zone count");
        assert_eq!(entry.patch.panel_pins.len(), 16, "{slug} panel_pins");
        let total_modules: usize = entry.patch.zones.iter().map(|z| z.modules.len()).sum();
        assert!(
            total_modules <= max_modules,
            "{slug} exceeded module cap: {total_modules} > {max_modules}"
        );
        kits.push((slug, entry.patch.clone()));
    }

    // Verify all 3 authoritative `factory-sources/*/project.json` projects keep every dry voice
    // strictly centered mono (`pan == 0.0`, `spread == 0.0`, `unison_width == 0.0`) with non-empty `panel_pins`.
    for kit_dir in ["tr-909", "tr-808", "edm-kit"] {
        let src_path = root
            .join("factory-sources")
            .join(kit_dir)
            .join("project.json");
        let (src_proj, _) = cadence_formats::project::load_document(&src_path)
            .expect("load factory-sources project");
        for rack in src_proj.voice_racks() {
            let patch = rack.voice_patch().expect("voice rack patch");
            assert_eq!(
                patch.pan, 0.0,
                "{kit_dir} {} rack pan must be 0.0",
                rack.name
            );
            assert!(
                !patch.panel_pins.is_empty(),
                "{kit_dir} {} must define at least 1 panel_pin",
                rack.name
            );
            for z in &patch.zones {
                assert_eq!(
                    z.pan, 0.0,
                    "{kit_dir} {} zone {} pan must be 0.0",
                    rack.name, z.name
                );
                for m in &z.modules {
                    match &m.kind {
                        cadence_core::rack::ModuleKind::Out(out_m) => {
                            assert_eq!(
                                out_m.pan, 0.0,
                                "{kit_dir} {} Out.pan must be 0.0",
                                rack.name
                            );
                            assert_eq!(
                                out_m.spread, 0.0,
                                "{kit_dir} {} Out.spread must be 0.0",
                                rack.name
                            );
                        }
                        cadence_core::rack::ModuleKind::Vco(vco_m) => {
                            assert_eq!(
                                vco_m.unison_width, 0.0,
                                "{kit_dir} {} VCO '{}' unison_width must be 0.0",
                                rack.name, m.name
                            );
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    let render_kit_events = |rack: cadence_core::rack::RackPatch,
                             events: Vec<NoteEvent>,
                             steps: u32,
                             sr: u32|
     -> (RenderReport, Vec<[i16; 2]>) {
        let mut proj = Project::empty();
        proj.bpm = cadence_core::domain::Bpm::DEFAULT;
        proj.bars = cadence_core::domain::BarCount::new(4).unwrap();
        let mut kit_rack = Rack::voice(2, "Kit", rack);
        kit_rack.out.gain = 0.85;
        proj.racks.push(kit_rack);
        proj.master.out.gain = 0.90;
        proj.nodes.push(Node::named(
            3,
            "Test",
            NodeBody::Notes {
                length_steps: steps,
                events,
            },
        ));
        let mut lane = Lane::new(4, "Kit", 2);
        lane.placements.push(Placement::new(5, 3, 0, steps));
        proj.lanes.push(lane);
        let score = proj.compile().expect("compile kit test project");
        render_schedule_pcm(&[(0, &score)], 0, u64::from(steps), Vec::new(), sr)
            .expect("render kit pcm")
    };

    fn level_db(frames: &[[i16; 2]]) -> f64 {
        let mut meter = StereoSignalMeter::default();
        for frame in frames {
            meter.observe_stored(frame.map(cadence_core::dsp::pcm_i16_level));
        }
        meter.rms_db()
    }

    // 2. TR-909 Synth CR Crash (MIDI 44) acoustic & spectral quality:
    //    - Monotonic multi-window RMS decay without a 495ms hold plateau
    //    - 1-12 kHz spectral flatness >= 0.25 across body (150ms) and tail (550ms)
    //    - Spectral centroid >= 8.0 kHz
    let sr_crash = 48_000u32;
    let rack_909 = kits[0].1.clone();
    let (rep_cr, crash) = render_kit_events(
        rack_909,
        vec![NoteEvent::midi(0, drum_midi::CB_OR_CR)
            .with_velocity(Velocity::new(0.92).unwrap())
            .with_gate(NoteGate::new(1.0).unwrap())],
        16,
        sr_crash,
    );
    assert_eq!(rep_cr.output.full_scale_samples, 0);
    let window_db = |t0_ms: usize, t1_ms: usize| -> f64 {
        let i0 = t0_ms * (sr_crash as usize) / 1000;
        let i1 = t1_ms * (sr_crash as usize) / 1000;
        level_db(&crash[i0..i1])
    };
    let rms_0_120 = window_db(0, 120);
    let rms_200_320 = window_db(200, 320);
    let rms_450_570 = window_db(450, 570);
    assert!(
        rms_0_120 - rms_200_320 > lin_to_db_f64(1.5) && rms_200_320 - rms_450_570 > lin_to_db_f64(1.8),
        "909 CR must decay monotonically without a hold plateau: RMS (0..120ms)={rms_0_120:.2}, (200..320ms)={rms_200_320:.2}, (450..570ms)={rms_450_570:.2} dBFS"
    );

    let n_fft = 4096usize;
    for (label, start_ms) in [("body 150ms", 150usize), ("tail 550ms", 550usize)] {
        let i0 = start_ms * (sr_crash as usize) / 1000;
        let windowed: Vec<f64> = (0..n_fft)
            .map(|i| {
                let s = f64::from(crash[i0 + i][0]) / f64::from(i16::MAX);
                let w = 0.5
                    * (1.0
                        - (2.0 * std::f64::consts::PI * (i as f64) / ((n_fft - 1) as f64)).cos());
                s * w
            })
            .collect();
        let mag = radix2_fft_magnitudes(&windowed);
        let mut weighted_freq = 0.0_f64;
        let mut total_mag = 0.0_f64;
        let mut band_powers = Vec::new();
        for (k, &m) in mag.iter().enumerate() {
            let freq = (k as f64) * (sr_crash as f64) / (n_fft as f64);
            weighted_freq += freq * m;
            total_mag += m;
            if (1_000.0..=12_000.0).contains(&freq) {
                band_powers.push(m * m);
            }
        }
        let centroid = weighted_freq / total_mag.max(1e-12);
        let mean_log = band_powers.iter().map(|p| p.ln()).sum::<f64>() / (band_powers.len() as f64);
        let arith_mean = band_powers.iter().sum::<f64>() / (band_powers.len() as f64);
        let flatness = mean_log.exp() / arith_mean.max(1e-24);
        assert!(
            flatness >= 0.25,
            "909 CR [{label}] 1-12 kHz spectral flatness {flatness:.3} < 0.25 (comb whistle risk)"
        );
        assert!(
            centroid >= 8_000.0,
            "909 CR [{label}] spectral centroid {centroid:.1} Hz < 8000 Hz"
        );
    }

    // 3. Clean CH (MIDI 42) -> OH (MIDI 46) choke group 1 attenuation across all 3 synth kits.
    let sr_choke = 24_000u32;
    let step_frames =
        (cadence_core::domain::Bpm::DEFAULT.step_seconds() * f64::from(sr_choke)).round() as usize;
    for (slug, patch) in &kits {
        let (_, open) = render_kit_events(
            patch.clone(),
            vec![NoteEvent::midi(0, drum_midi::OH)
                .with_velocity(Velocity::new(0.90).unwrap())
                .with_gate(NoteGate::new(1.0).unwrap())],
            8,
            sr_choke,
        );
        let (_, choked) = render_kit_events(
            patch.clone(),
            vec![
                NoteEvent::midi(0, drum_midi::OH)
                    .with_velocity(Velocity::new(0.90).unwrap())
                    .with_gate(NoteGate::new(1.0).unwrap()),
                NoteEvent::midi(1, drum_midi::CH)
                    .with_velocity(Velocity::new(0.85).unwrap())
                    .with_gate(NoteGate::new(0.5).unwrap()),
            ],
            8,
            sr_choke,
        );
        // Compare the same window after the closed hat decays, with and
        // without the choke. The open control needs at least 1% of attack
        // RMS and more than four PCM counts to distinguish it from silence.
        let tail = (step_frames * 31) / 20..(step_frames * 27) / 10;
        let attack_db = level_db(&open[..step_frames]);
        let open_db = level_db(&open[tail.clone()]);
        let choked_db = level_db(&choked[tail]);
        assert!(
            open_db > lin_to_db_f64(4.0 / f64::from(i16::MAX))
                && open_db >= attack_db + lin_to_db_f64(0.01),
            "{slug}: OH needs a measurable tail (attack {attack_db:.2}, tail {open_db:.2} dBFS)"
        );
        assert!(
            choked_db < open_db + lin_to_db_f64(0.08),
            "{slug}: CH must choke OH tail cleanly (open {open_db:.2}, choked {choked_db:.2} dBFS)"
        );
    }

    // 4. Multi-style groove renders across all 4 sections of `examples/drum-machines/project.json`
    //    (`909 Warehouse`, `808 Electro`, `Club Break`, `Machine Jam`).
    let sr_groove = 24_000u32;
    for (sec_name, start_step) in [
        ("909 Warehouse", 0_u64),
        ("808 Electro", 128_u64),
        ("Club Break", 256_u64),
        ("Machine Jam", 384_u64),
    ] {
        let rep = measure_example_window(
            "examples/drum-machines/project.json",
            start_step,
            Some(64),
            sr_groove,
        );
        assert_eq!(
            rep.output.full_scale_samples, 0,
            "{sec_name}: clipped samples detected"
        );
        for ch in 0..2 {
            assert!(rep.output.peak[ch].is_finite() && rep.output.rms[ch].is_finite());
            assert!(
                rep.output.dc[ch].abs() < 0.005,
                "{sec_name}: ch {ch} DC {:.6} >= 0.005",
                rep.output.dc[ch]
            );
            assert!(
                rep.output.peak[ch] > 0.20 && rep.output.rms[ch] > 0.02,
                "{sec_name}: expected healthy groove dynamics on ch {ch}, got peak={:.4} rms={:.4}",
                rep.output.peak[ch],
                rep.output.rms[ch]
            );
        }
    }
}

#[path = "../tools/audition/score.rs"]
mod audition_score;

#[test]
fn stock_chords_leave_headroom_on_the_downbeat() -> anyhow::Result<()> {
    use audition_score::{Library, Voicing};

    // This is a listening target for the two-bar ensemble, not a ceiling on float buses.
    const MIX_PEAK_DBFS: f64 = -2.0;
    let mut library = Library::open(&repo_root())?;
    for kit in ["tr-909", "tr-909-synth"] {
        for voicing in Voicing::ALL {
            let name = format!("{kit}-{}", voicing.name());
            let project = library.project(&name, &voicing.parts(kit))?;
            let (score, bank) = library.prepare(&project, None)?;
            for rate in [44_100, 48_000, 96_000] {
                let case = format!("{name} at {rate} Hz");
                let report = render_schedule_measure(
                    &[(0, &score)],
                    0,
                    project.arrangement_steps() as u64,
                    bank.clone(),
                    rate,
                )?;
                assert_signal_hygiene(
                    &HygieneExpectation {
                        name: &case,
                        tail: TailExpectation::Looping,
                    },
                    &report,
                );
                assert_eq!(report.racks.len(), project.racks.len() + 1, "{case}");
                for rack in &report.racks {
                    let peak =
                        cadence_core::dsp::stereo_peak_db(rack.output_peak_hold.map(f64::from));
                    assert!(
                        peak.is_finite() && peak > -48.0,
                        "{case}: missing {} at {peak:.2} dBFS",
                        rack.name
                    );
                    if rack.rack.is_master() {
                        assert!(
                            peak <= MIX_PEAK_DBFS,
                            "{case}: Master reached {peak:.2} dBFS"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
