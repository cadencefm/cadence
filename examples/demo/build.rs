//! Reproducible builder for Cadence's flagship modern melodic EDM showcase: **"Afterglow"**.
//!
//! 64 unrolled bars · 128 BPM · F natural minor (~2:00 full journey) on the Unified Musical Graph:
//! - `Section` `Δ` inheritance (`Hook Tease`, `Breakdown`, `Outro` inheriting `Intro`; `Climax`
//!   inheriting `Drop` with `Activate`/`Suppress` sub-section windows and pass-2 overrides) +
//!   `ScoreEdge` transitions (`Next`, `LoopBack { repeats: 1 }`, `VoltaPass { pass: 1 }`,
//!   `VoltaPass { pass: 2 }`)
//! - 9-pad stereo `Split` kit (`EDM Kit` referencing MIT `../../factory-samples/edm-kit/*.wav`
//!   with hi-hat choke group 1, `TransformOp::Lock` snare pitch/cutoff build sweeps, and dynamic
//!   rim pan motion) + 8 `GroupScope::Poly` synths (`Kick`, `Perc`, `Bass`, `Chords`, `Lead`,
//!   `Arp`, `Bell`, `FX Sweep`)
//! - 6 multi-target `Macro`s (`M1..M6`, including `WireParam` send/FM modulation, inverse sweeps,
//!   and 64-bar `CurveClock::Song` automation curves)
//! - 5 `SidechainTrig` ducks off `Kick 4x4` & `Kick Build`, rhythmic `Gate Pulse` `Music Filter`,
//!   studio FX buses, and Master `Limiter` (`-0.8 dBFS`).
//!
//! Run from the repository root:
//! ```bash
//! cargo run --release --example build-demo -- --analyze
//! ```

mod patterns;
mod score_mix;
mod synths;

use anyhow::{ensure, Result};
use cadence_core::assets::load_graph_samples;
use cadence_core::dsp::lin_to_db_f64;
use cadence_core::eval::{compile_execution_plan, walk_score};
use cadence_core::graph::{load_project, save_project, Project, ScaleSpec};
use cadence_core::music::{EndRule, TimeSignature};
use cadence_core::sampler::SampleLibrary;
use cadence_engine::audio::render_graph_project_f32;
use std::path::PathBuf;

const ROOT_MIDI: u8 = 53; // F3 (F natural minor)

fn workspace_root() -> Result<PathBuf> {
    let m = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if m.join("examples").is_dir() {
        Ok(m)
    } else {
        Ok(std::env::current_dir()?)
    }
}

pub fn build_afterglow() -> Result<Project> {
    let mut project = Project::new("Afterglow");
    project.meta.bpm = 128.0;
    project.meta.time_signature = TimeSignature::COMMON;
    project.meta.scale = ScaleSpec::minor(ROOT_MIDI);
    project.meta.swing = 0.0;
    project.meta.end_rule = EndRule::Loop;

    let synths = synths::build_all_synths(&mut project.graph)?;
    let pats = patterns::build_all_patterns(&mut project.graph, &synths)?;
    score_mix::wire_console_macros_and_score(&mut project, &synths, &pats)?;

    project.validate()?;
    Ok(project)
}

fn main() -> Result<()> {
    let root = workspace_root()?;
    let out_path = root.join("examples/demo/project.json");
    let project = build_afterglow()?;
    save_project(&out_path, &project)?;

    let reloaded = load_project(&out_path)?;
    ensure!(
        reloaded == project,
        "Afterglow project.json round-trip mismatch"
    );

    let timeline = walk_score(&reloaded)?;
    ensure!(
        timeline.total_bars == 64,
        "Expected 64 unrolled bars in Afterglow, got {}",
        timeline.total_bars
    );
    let plan = compile_execution_plan(&reloaded, 48_000)?;
    let bytes = std::fs::metadata(&out_path)?.len();

    println!(
        "Wrote {} ({} bytes · {} nodes · {} wires · {} groups · {} spans = {} bars)",
        out_path.display(),
        bytes,
        reloaded.graph.nodes().len(),
        reloaded.graph.wires().len(),
        reloaded.graph.groups().len(),
        timeline.spans.len(),
        timeline.total_bars,
    );

    if std::env::args().any(|a| a == "--analyze" || a == "--wav") {
        let mut library = SampleLibrary::from_roots(&[], Some(&out_path));
        let loaded = load_graph_samples(&reloaded, &mut library);
        loaded.ensure_ready()?;

        let sr = 48_000_u32;
        let (report, frames) = render_graph_project_f32(&reloaded, loaded.bank, sr)?;
        ensure!(!frames.is_empty(), "Rendered zero audio frames");
        ensure!(
            frames.iter().all(|s| s[0].is_finite() && s[1].is_finite()),
            "Non-finite sample detected in Afterglow render"
        );

        let mut peak = 0.0_f64;
        let mut mid_sq = 0.0_f64;
        let mut side_sq = 0.0_f64;
        for &[l32, r32] in &frames {
            let (l, r) = (f64::from(l32), f64::from(r32));
            peak = peak.max(l.abs()).max(r.abs());
            let m = 0.5 * (l + r);
            let s = 0.5 * (l - r);
            mid_sq += m * m;
            side_sq += s * s;
        }
        let rms = ((mid_sq + side_sq) / frames.len() as f64).sqrt();
        let width = (side_sq / mid_sq.max(1e-12)).sqrt();
        let dc = report.output.dc[0].abs().max(report.output.dc[1].abs());
        let any_clipped = report.channels.iter().any(|c| c.clipped);

        println!(
            "\nAudio analysis (48 kHz, {:.1}s, PDC={} fr): peak={:+.2} dBFS ({:.4})  RMS={:+.2} dBFS  width={:.2}  dc={:.6}  clipped={}",
            frames.len() as f64 / f64::from(sr),
            plan.master_pdc_frames,
            lin_to_db_f64(peak),
            peak,
            lin_to_db_f64(rms),
            width,
            dc,
            any_clipped,
        );

        let total_steps = timeline.total_steps.max(1) as usize;
        for (i, span) in timeline.spans.iter().enumerate() {
            let s_idx = (span.start_step as usize * frames.len()) / total_steps;
            let e_idx = ((span.end_step as usize * frames.len()) / total_steps).min(frames.len());
            let mut spk = 0.0_f64;
            let mut ssq = 0.0_f64;
            for &[l, r] in &frames[s_idx..e_idx] {
                let (lf, rf) = (f64::from(l), f64::from(r));
                spk = spk.max(lf.abs()).max(rf.abs());
                ssq += 0.5 * (lf * lf + rf * rf);
            }
            let srms = (ssq / (e_idx - s_idx).max(1) as f64).sqrt();
            println!(
                "  S{} {:<12} (pass {}/{}, bars {:>2}..{:>2})  peak={:+6.2} dBFS   RMS={:+6.2} dBFS",
                i + 1,
                span.section_name,
                span.pass_index,
                span.pass_total,
                span.start_bar + 1,
                span.end_bar,
                lin_to_db_f64(spk),
                lin_to_db_f64(srms),
            );
        }

        ensure!(
            peak > 0.25 && peak < 1.0 && !any_clipped && dc < 0.005,
            "Afterglow signal hygiene check failed: peak={peak:.4}, clipped={any_clipped}, dc={dc:.6}"
        );
        ensure!(
            (-24.0..=-5.0).contains(&lin_to_db_f64(rms)),
            "Afterglow RMS {:.2} dBFS out of target musical range [-24, -5] dBFS",
            lin_to_db_f64(rms)
        );
    }

    Ok(())
}
