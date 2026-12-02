//! Built-in default musical graph showcase, multi-stem WAV exporter, and
//! `.take.jsonl` dynamic schedule WAV renderer.

use super::bridge::ExportWavSummary;
use super::{build_sample_bank_for_plan, build_sample_bank_for_score};
use anyhow::{bail, ensure, Context, Result};
use cadence_app::App;
use cadence_core::assets::{load_graph_samples_with, SampleIssue};
use cadence_core::config::UserConfig;
use cadence_core::eval::{compile_execution_plan_with_context, CompileContext};
use cadence_core::graph::{
    BusSpec, CombineMode, CurveClock, CurveDomain, CurvePoint, CurveSpec, EuclidSpec, EventRoute,
    GroupScope, InPort, MacroSpec, NodeBody, NodeId, NoteSpan, NotesSpec, OutPort, ParamId,
    PitchSpec, Project, ScoreEdge, ScoreTransition, SectionSpec, SegmentShape, SplitSpec,
    WireCurve, WirePayload,
};
use cadence_core::mixer::CompressorPatch;
use cadence_core::music::EndRule;
use cadence_core::rack::{
    drum_midi, EnvModule, FilterMode, FilterModule, NoiseModule, TriggerMode, VcaModule, VcoModule,
    Waveform,
};
use cadence_core::runtime::{sort_sample_bank, SampleBank};
use cadence_core::score::ScoreWindow;
use cadence_core::take::Take;
use cadence_engine::audio::{render_schedule_report, RenderReport};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Build a self-contained default musical graph showcase initialized with `config` preferences.
pub fn default_demo_project(config: &UserConfig) -> Project {
    let mut p = config.new_graph_project("Afterglow");
    p.meta.end_rule = EndRule::Loop;
    let intro = p.start_section;
    if let Some(n) = p.graph.node_mut(intro) {
        n.name = "Intro".into();
        if let NodeBody::Section(sec) = &mut n.body {
            sec.bars = 2;
        }
    }
    let Some(master) = p.graph.master_bus_id() else {
        return p;
    };

    let Ok(drop_sec) = p.graph.insert_node(
        "Drop",
        NodeBody::Section(SectionSpec {
            bars: 4,
            ..SectionSpec::default()
        }),
    ) else {
        return p;
    };
    let _ = p.graph.connect_wire(
        (intro, OutPort::Out),
        (drop_sec, InPort::ScoreIn),
        WirePayload::Score(ScoreEdge {
            transition: ScoreTransition::Next,
            pickup_steps: 0,
        }),
    );

    let (Ok(vco), Ok(flt), Ok(env), Ok(vca)) = (
        p.graph.insert_node(
            "Lead Osc",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                ..VcoModule::default()
            }),
        ),
        p.graph.insert_node(
            "Acid Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 1_400.0,
                resonance: 0.42,
                ..FilterModule::default()
            }),
        ),
        p.graph
            .insert_node("Amp Env", NodeBody::Env(EnvModule::default())),
        p.graph
            .insert_node("Lead VCA", NodeBody::Vca(VcaModule::default())),
    ) else {
        return p;
    };
    let _ = p.graph.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    );
    let _ = p.graph.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    );
    let _ = p.graph.connect_wire(
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    );
    let _ = p.graph.connect_wire(
        (env, OutPort::Out),
        (flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.4,
            range: None,
            curve: WireCurve::Linear,
        },
    );
    let lead_members = BTreeSet::from([vco, flt, env, vca]);
    let _ = p.graph.create_group(
        "Anthem Lead",
        GroupScope::Poly {
            voices: 4,
            legato: false,
            glide_ms: 0.0,
        },
        lead_members,
    );

    let (Ok(bd_vco), Ok(bd_env), Ok(bd_vca), Ok(ch_ns), Ok(ch_env), Ok(ch_vca)) = (
        p.graph.insert_node(
            "Kick Body",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                tune_semitones: -12.0,
                ..VcoModule::default()
            }),
        ),
        p.graph.insert_node(
            "Kick Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 190.0,
                sustain: 0.0,
                release_ms: 90.0,
                trigger_mode: TriggerMode::OneShot,
                ..EnvModule::default()
            }),
        ),
        p.graph
            .insert_node("Kick VCA", NodeBody::Vca(VcaModule::default())),
        p.graph
            .insert_node("Hat Noise", NodeBody::Noise(NoiseModule::default())),
        p.graph.insert_node(
            "Hat Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 55.0,
                sustain: 0.0,
                release_ms: 35.0,
                trigger_mode: TriggerMode::OneShot,
                ..EnvModule::default()
            }),
        ),
        p.graph
            .insert_node("Hat VCA", NodeBody::Vca(VcaModule::default())),
    ) else {
        return p;
    };
    let (Ok(kit_split), Ok(kit_bus)) = (
        p.graph
            .insert_node("Kit Split", NodeBody::Split(SplitSpec::default())),
        p.graph
            .insert_node("Kit Bus", NodeBody::Bus(BusSpec::group())),
    ) else {
        return p;
    };
    let _ = p.graph.connect_wire(
        (kit_split, OutPort::Out),
        (bd_vco, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(drum_midi::BD)),
    );
    let _ = p.graph.connect_wire(
        (kit_split, OutPort::Out),
        (ch_env, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(drum_midi::CH)),
    );
    let _ = p.graph.connect_wire(
        (bd_vco, OutPort::Out),
        (bd_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    );
    let _ = p.graph.connect_wire(
        (bd_env, OutPort::Out),
        (bd_vca, InPort::Cv),
        WirePayload::signal_default(),
    );
    let _ = p.graph.connect_wire(
        (bd_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    );
    let _ = p.graph.connect_wire(
        (ch_ns, OutPort::Out),
        (ch_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    );
    let _ = p.graph.connect_wire(
        (ch_env, OutPort::Out),
        (ch_vca, InPort::Cv),
        WirePayload::signal_default(),
    );
    let _ = p.graph.connect_wire(
        (ch_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    );
    let kit_members = BTreeSet::from([
        kit_split, kit_bus, bd_vco, bd_env, bd_vca, ch_ns, ch_env, ch_vca,
    ]);
    if let Ok(kit_gid) = p
        .graph
        .create_group("Analog Kit", GroupScope::Visual, kit_members)
    {
        if let Some(g) = p.graph.group_mut(kit_gid) {
            g.folded = true;
        }
    }

    if let Ok(comp) = p.graph.insert_node(
        "Glue Comp",
        NodeBody::Compressor(CompressorPatch::default()),
    ) {
        for src in [vca, kit_bus] {
            let _ = p.graph.connect_wire(
                (src, OutPort::Out),
                (comp, InPort::AudioIn),
                WirePayload::signal_default(),
            );
        }
        let _ = p.graph.connect_wire(
            (comp, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        );
    }

    let motif_events = [1_i8, 3, 5, 8]
        .into_iter()
        .enumerate()
        .map(|(i, deg)| NoteSpan {
            gate: 2.5,
            velocity: 0.82,
            ..NoteSpan::new(
                (i * 4) as u16,
                PitchSpec::Degree {
                    degree: deg,
                    accidental: 0,
                    octave: 0,
                    chord: cadence_core::graph::ChordVoicing::Single,
                },
            )
        })
        .collect();
    if let Ok(notes) = p.graph.insert_node(
        "Lead Motif",
        NodeBody::Notes(NotesSpec {
            length_steps: 16,
            step_div: 4,
            events: motif_events,
        }),
    ) {
        for sec in [intro, drop_sec] {
            let _ = p.graph.connect_wire(
                (sec, OutPort::Activate),
                (notes, InPort::ScoreActivate),
                WirePayload::Activate,
            );
        }
        let _ = p.graph.connect_wire(
            (notes, OutPort::Out),
            (vco, InPort::PitchCv),
            WirePayload::signal_default(),
        );
        let _ = p.graph.connect_wire(
            (notes, OutPort::Out),
            (env, InPort::TrigIn),
            WirePayload::signal_default(),
        );
    }

    if let Ok(kick_euc) = p.graph.insert_node(
        "Four Floor",
        NodeBody::Euclidean(EuclidSpec {
            pulses: 4,
            steps: 16,
            rotate: 0,
            pitch: PitchSpec::Midi(drum_midi::BD),
            velocity: 0.9,
            accent: 0.0,
            gate: 1.0,
        }),
    ) {
        let _ = p.graph.connect_wire(
            (drop_sec, OutPort::Activate),
            (kick_euc, InPort::ScoreActivate),
            WirePayload::Activate,
        );
        let _ = p.graph.connect_wire(
            (kick_euc, OutPort::Out),
            (kit_split, InPort::Events),
            WirePayload::events_default(),
        );
    }

    if let (Ok(mac), Ok(curve)) = (
        p.graph.insert_node(
            "Filter Lift",
            NodeBody::Macro(MacroSpec {
                value: 0.35,
                bipolar: false,
            }),
        ),
        p.graph.insert_node(
            "Rise Curve",
            NodeBody::Curve(CurveSpec {
                length_steps: 32,
                clock: CurveClock::Section,
                domain: CurveDomain::Unipolar,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: 0.2,
                        shape: SegmentShape::Smooth,
                    },
                    CurvePoint {
                        step_pos: 24.0,
                        value: 0.85,
                        shape: SegmentShape::Smooth,
                    },
                ],
            }),
        ),
    ) {
        let _ = p.graph.connect_wire(
            (drop_sec, OutPort::Activate),
            (curve, InPort::ScoreActivate),
            WirePayload::Activate,
        );
        for (src, amt) in [(mac, 0.35), (curve, 0.25)] {
            let _ = p.graph.connect_wire(
                (src, OutPort::Out),
                (flt, InPort::Param(ParamId(1))),
                WirePayload::Signal {
                    mode: CombineMode::Add,
                    amount: amt,
                    range: None,
                    curve: WireCurve::Linear,
                },
            );
        }
    }

    p
}

/// Output paths and master telemetry from a multi-stem graph export.
#[derive(Clone, Debug)]
pub struct GraphStemExportSummary {
    pub master_path: PathBuf,
    pub stem_paths: Vec<PathBuf>,
    pub master_report: RenderReport,
}

fn sanitize_stem_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if (ch.is_whitespace() || ch == '-' || ch == '_')
            && !out.ends_with('-')
            && !out.is_empty()
        {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "Stem".into()
    } else {
        trimmed.to_string()
    }
}

/// Export `00-Master.wav` plus one isolated stereo WAV per active voice group in `app`.
pub fn render_graph_stems(
    app: &App,
    out_dir: &Path,
    start_step: u64,
    steps: u64,
    sample_rate: u32,
) -> Result<GraphStemExportSummary> {
    render_graph_stems_with_context(
        app,
        out_dir,
        start_step,
        steps,
        sample_rate,
        &CompileContext::default(),
    )
}

/// Export `00-Master.wav` plus one isolated stereo WAV per active voice group in `app`
/// using an explicit [`CompileContext`].
pub fn render_graph_stems_with_context(
    app: &App,
    out_dir: &Path,
    start_step: u64,
    steps: u64,
    sample_rate: u32,
    ctx: &CompileContext<'_>,
) -> Result<GraphStemExportSummary> {
    std::fs::create_dir_all(out_dir)
        .with_context(|| format!("Creating stems directory {}", out_dir.display()))?;
    let plan = compile_execution_plan_with_context(
        app.project(),
        Some(app.live_values()),
        sample_rate,
        ctx,
    )?;
    let samples = build_sample_bank_for_plan(app, &plan);
    samples.ensure_ready()?;

    let master_path = out_dir.join("00-Master.wav");
    let master_report = render_schedule_report(
        &[(0, &plan.score)],
        start_step,
        steps.max(1),
        samples.bank.clone(),
        &master_path,
        sample_rate,
    )?;

    let mut stem_paths = Vec::new();
    for (idx, vg) in plan.voice_groups.iter().enumerate() {
        let Some(&member_nid) = vg.node_to_module.keys().next() else {
            continue;
        };
        let mut solo_proj = app.project().clone();
        let all_ids: Vec<NodeId> = solo_proj.graph.nodes().keys().copied().collect();
        for id in all_ids {
            if let Some(n) = solo_proj.graph.node_mut(id) {
                n.solo = false;
            }
        }
        if let Some(gid) = vg.group_id {
            if let Some(grp) = solo_proj.graph.group(gid).cloned() {
                for m in grp.members {
                    if let Some(n) = solo_proj.graph.node_mut(m) {
                        n.solo = true;
                        n.muted = false;
                    }
                }
            }
        } else if let Some(n) = solo_proj.graph.node_mut(member_nid) {
            n.solo = true;
            n.muted = false;
        }
        let stem_plan = compile_execution_plan_with_context(
            &solo_proj,
            Some(app.live_values()),
            sample_rate,
            ctx,
        )?;
        let stem_bank = build_sample_bank_for_score(app, &stem_plan.score, Some(&stem_plan)).bank;
        let inst_name = plan
            .score
            .instruments
            .get(usize::from(vg.inst_idx))
            .map_or("Voice", |i| i.name.as_str());
        let stem_path = out_dir.join(format!(
            "{:02}-{}.wav",
            idx + 1,
            sanitize_stem_filename(inst_name)
        ));
        render_schedule_report(
            &[(0, &stem_plan.score)],
            start_step,
            steps.max(1),
            stem_bank,
            &stem_path,
            sample_rate,
        )?;
        stem_paths.push(stem_path);
    }

    Ok(GraphStemExportSummary {
        master_path,
        stem_paths,
        master_report,
    })
}

/// Execute `Action::Export` / `HostCommand::ExportWav` for either a single stereo WAV or stems directory.
pub fn execute_export_wav(
    app: &App,
    path: &Path,
    bars: Option<(u32, u32)>,
    stems: bool,
    sample_rate: u32,
) -> Result<ExportWavSummary> {
    execute_export_wav_with_context(
        app,
        path,
        bars,
        stems,
        sample_rate,
        &CompileContext::default(),
    )
}

/// Execute `Action::Export` / `HostCommand::ExportWav` using an explicit [`CompileContext`].
pub fn execute_export_wav_with_context(
    app: &App,
    path: &Path,
    bars: Option<(u32, u32)>,
    stems: bool,
    sample_rate: u32,
    ctx: &CompileContext<'_>,
) -> Result<ExportWavSummary> {
    let plan = compile_execution_plan_with_context(
        app.project(),
        Some(app.live_values()),
        sample_rate,
        ctx,
    )?;
    let (start_step, steps) = if let Some((start_bar, end_bar)) = bars {
        ensure!(
            start_bar >= 1 && end_bar > start_bar,
            "Invalid export bar range {start_bar}..{end_bar}: expected 1 <= start_bar < end_bar"
        );
        let s = plan.timeline.bar_map.bar_start((start_bar - 1) as usize);
        let e = plan.timeline.bar_map.bar_start((end_bar - 1) as usize);
        (s, e.saturating_sub(s).max(1))
    } else {
        (0, plan.timeline.total_steps.max(1))
    };

    let (report, files_written) = if stems {
        let out = render_graph_stems_with_context(app, path, start_step, steps, sample_rate, ctx)?;
        (out.master_report, 1 + out.stem_paths.len())
    } else {
        let samples = build_sample_bank_for_plan(app, &plan);
        samples.ensure_ready()?;
        let rep = render_schedule_report(
            &[(0, &plan.score)],
            start_step,
            steps,
            samples.bank,
            path,
            sample_rate,
        )?;
        (rep, 1)
    };

    let duration_sec = report.frames as f64 / f64::from(report.sample_rate.max(1));
    let rms = ((report.output.rms[0] * report.output.rms[0]
        + report.output.rms[1] * report.output.rms[1])
        * 0.5)
        .sqrt();
    Ok(ExportWavSummary {
        target: path.display().to_string(),
        files_written,
        duration_sec,
        peak_left_db: cadence_core::dsp::lin_to_db_f64(report.output.peak[0]),
        peak_right_db: cadence_core::dsp::lin_to_db_f64(report.output.peak[1]),
        rms_db: cadence_core::dsp::lin_to_db_f64(rms),
        clips: report.output.full_scale_samples,
        sample_rate: report.sample_rate,
    })
}

/// Replay and render every timestamped [`TakeState`] of a recorded `.take.jsonl` [`Take`]
/// through `render_schedule_report`, preserving sampler buffers from earlier segments even
/// if those `Sampler` nodes were later replaced or deleted mid-take.
pub fn render_take_wav(
    take: &Take,
    tail_bars: u32,
    app_context: &App,
    dest_wav: &Path,
    sample_rate: u32,
) -> Result<RenderReport> {
    render_take_wav_with_context(
        take,
        tail_bars,
        app_context,
        dest_wav,
        sample_rate,
        &CompileContext::default(),
    )
}

/// Replay and render a recorded `.take.jsonl` [`Take`] using an explicit [`CompileContext`].
pub fn render_take_wav_with_context(
    take: &Take,
    tail_bars: u32,
    app_context: &App,
    dest_wav: &Path,
    sample_rate: u32,
    ctx: &CompileContext<'_>,
) -> Result<RenderReport> {
    let states = take.replay_states()?;
    if states.is_empty() {
        bail!("Take contains no replay states");
    }
    let mut lib = app_context.host_io().discover_samples(
        &[],
        app_context.project_path(),
        app_context.config(),
    );
    let mut merged_bank: SampleBank = Vec::new();
    let mut merged_issues: Vec<SampleIssue> = Vec::new();
    let mut compiled_segments: Vec<(u64, ScoreWindow)> = Vec::with_capacity(states.len());

    for (at, state) in states {
        let mut seg_proj = (*state.project).clone();
        if let Some(sec) = state.active_section {
            if sec != seg_proj.start_section
                && seg_proj
                    .graph
                    .node(sec)
                    .is_some_and(|n| matches!(n.body, NodeBody::Section(_)))
            {
                seg_proj.start_section = sec;
            }
        }
        if state.vamp {
            seg_proj.meta.end_rule = EndRule::Loop;
            let start_sec = seg_proj.start_section;
            let outgoing_score: Vec<_> = seg_proj
                .graph
                .wires()
                .iter()
                .filter_map(|(&wid, w)| {
                    (w.from == (start_sec, OutPort::Out) && w.to.1 == InPort::ScoreIn)
                        .then_some(wid)
                })
                .collect();
            for wid in outgoing_score {
                seg_proj.graph.disconnect_wire(wid);
            }
        }
        let plan = compile_execution_plan_with_context(
            &seg_proj,
            Some(&state.live_values),
            sample_rate,
            ctx,
        )
        .or_else(|_| compile_execution_plan_with_context(&seg_proj, None, sample_rate, ctx))?;
        let seg_samples = load_graph_samples_with(
            &seg_proj,
            &mut lib,
            |p| app_context.host_io().is_file(p),
            |p| app_context.host_io().canonicalize(p),
            |p, lbl| app_context.host_io().load_sample_file(p, lbl),
        );
        merged_bank.extend(seg_samples.bank);
        for issue in seg_samples.issues {
            if !merged_issues.contains(&issue) {
                merged_issues.push(issue);
            }
        }
        compiled_segments.push((at, plan.score));
    }

    if !merged_issues.is_empty() {
        cadence_core::assets::ensure_samples_ready(&merged_issues)
            .context("Take needs unavailable samples; pass --sample-dir or open in its folder")?;
    }
    sort_sample_bank(&mut merged_bank);
    let steps = take.render_steps(tail_bars)?;
    let schedule_refs: Vec<(u64, &ScoreWindow)> = compiled_segments
        .iter()
        .map(|(at, score)| (*at, score))
        .collect();
    render_schedule_report(
        &schedule_refs,
        take.header.start_step,
        steps,
        merged_bank,
        dest_wav,
        sample_rate,
    )
}
