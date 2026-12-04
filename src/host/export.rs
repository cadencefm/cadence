//! Built-in default musical graph showcase, multi-stem WAV exporter, and
//! `.take.jsonl` dynamic schedule WAV renderer.

use super::bridge::ExportWavSummary;
use super::protocol::StereoLevelSummary;
use super::{build_sample_bank_for_plan, build_sample_bank_for_score, slugify_filename};
use anyhow::{bail, ensure, Context, Result};
use cadence_app::{App, HostIo};
use cadence_core::assets::{load_graph_samples_with, SampleIssue};
use cadence_core::config::UserConfig;
use cadence_core::eval::{compile_execution_plan_with_context, CompileContext};
use cadence_core::graph::demo::canonical_open_graph_project;
use cadence_core::graph::{InPort, NodeBody, NodeId, OutPort, Project};
use cadence_core::music::EndRule;
use cadence_core::runtime::{sort_sample_bank, SampleBank};
use cadence_core::sampler::SampleLibrary;
use cadence_core::score::ScoreWindow;
use cadence_core::take::Take;
use cadence_engine::audio::{render_schedule_measure, render_schedule_report, RenderReport};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Build the single canonical self-contained open-graph studio showcase (`960 PPQ`,
/// 9-span nonlinear roadmap, four synthetic rigs, and full `Group`/`Return`/`Master` console).
pub fn default_demo_project(_config: &UserConfig) -> Project {
    canonical_open_graph_project()
}

/// Output paths and master telemetry from a multi-stem graph export.
#[derive(Clone, Debug)]
pub struct GraphStemExportSummary {
    pub master_path: PathBuf,
    pub stem_paths: Vec<PathBuf>,
    pub master_report: RenderReport,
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
        let keep: BTreeSet<NodeId> = vg
            .group_id
            .and_then(|gid| solo_proj.graph.group(gid).map(|grp| grp.members.clone()))
            .unwrap_or_else(|| BTreeSet::from([member_nid]));
        solo_proj.graph.solo_only_nodes(&keep);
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
            slugify_filename(inst_name, "Stem", false)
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
    let (levels, peak_lr_db) = StereoLevelSummary::from_channel_stats(
        report.output.peak,
        report.output.rms,
        report.output.full_scale_samples > 0,
    );
    Ok(ExportWavSummary {
        target: path.display().to_string(),
        files_written,
        duration_sec,
        peak_left_db: peak_lr_db[0],
        peak_right_db: peak_lr_db[1],
        rms_db: levels.rms_db,
        clips: report.output.full_scale_samples,
        sample_rate: report.sample_rate,
    })
}

struct PreparedTakeSchedule {
    segments: Vec<(u64, ScoreWindow)>,
    bank: SampleBank,
    steps: u64,
}

fn prepare_take_schedule(
    take: &Take,
    tail_bars: u32,
    host_io: &dyn HostIo,
    mut lib: SampleLibrary,
    sample_rate: u32,
    ctx: &CompileContext<'_>,
) -> Result<PreparedTakeSchedule> {
    let states = take.replay_states()?;
    if states.is_empty() {
        bail!("Take contains no replay states");
    }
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
            |p| host_io.is_file(p),
            |p| host_io.canonicalize(p),
            |p, lbl| host_io.load_sample_file(p, lbl),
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
    Ok(PreparedTakeSchedule {
        segments: compiled_segments,
        bank: merged_bank,
        steps,
    })
}

/// Replay and measure a recorded `.take.jsonl` [`Take`] in memory without writing a WAV file.
pub fn render_take_measure(
    take: &Take,
    tail_bars: u32,
    app_context: &App,
    sample_rate: u32,
) -> Result<RenderReport> {
    render_take_measure_with_context(
        take,
        tail_bars,
        app_context,
        sample_rate,
        &CompileContext::default(),
    )
}

/// Replay and measure a recorded `.take.jsonl` [`Take`] in memory using an explicit [`CompileContext`].
pub fn render_take_measure_with_context(
    take: &Take,
    tail_bars: u32,
    app_context: &App,
    sample_rate: u32,
    ctx: &CompileContext<'_>,
) -> Result<RenderReport> {
    let lib = app_context.host_io().discover_samples(
        &[],
        app_context.project_path(),
        app_context.config(),
    );
    let prepared = prepare_take_schedule(
        take,
        tail_bars,
        app_context.host_io(),
        lib,
        sample_rate,
        ctx,
    )?;
    let schedule_refs: Vec<(u64, &ScoreWindow)> = prepared
        .segments
        .iter()
        .map(|(at, score)| (*at, score))
        .collect();
    render_schedule_measure(
        &schedule_refs,
        take.header.start_step,
        prepared.steps,
        prepared.bank,
        sample_rate,
    )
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
    let lib = app_context.host_io().discover_samples(
        &[],
        app_context.project_path(),
        app_context.config(),
    );
    let prepared = prepare_take_schedule(
        take,
        tail_bars,
        app_context.host_io(),
        lib,
        sample_rate,
        ctx,
    )?;
    let schedule_refs: Vec<(u64, &ScoreWindow)> = prepared
        .segments
        .iter()
        .map(|(at, score)| (*at, score))
        .collect();
    render_schedule_report(
        &schedule_refs,
        take.header.start_step,
        prepared.steps,
        prepared.bank,
        dest_wav,
        sample_rate,
    )
}
