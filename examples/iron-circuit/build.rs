//! Reproducible builder for Cadence's Acid Electro / Hardware Groovebox showcase:
//! **"Iron Circuit"**.
//!
//! 48 bars · 132 BPM · 4/4 · A natural minor (~1:27 full hardware-groovebox journey)
//! on the Unified Musical Graph:
//! - Dual sampled `Split` kit drum machines (`TR-808` 15 percussion pads + dedicated `808 Kick`
//!   channel driving `Synths` `SidechainTrig` ducking, plus `TR-909` 10 percussion pads with
//!   hi-hat choke groups and per-hit `TransformOp::Lock` filter sweeps)
//! - Standalone Detroit chord `Sampler` (`Electro Stab` using `../../examples/demo/samples/brass-pad.wav`)
//!   and three sculpted `GroupScope::Poly` modular synths (`Acid 303` with native `AcidLowPass`
//!   velocity accent & mono legato glide, `Fold Bass` into `Drive::Fold`, and `Gate Pad` shaped by
//!   a rhythmic `Pad Gate` `Filter` insert triggered via `InPort::TrigIn`)
//! - Nested `Group -> Group` console routing (`808 Kit` + `909 Kit` -> `Percussion` -> `Rhythm`
//!   joined by `Fold Bass` -> `Master`, plus `Acid 303` + `Electro Stab` + `Gate Pad` -> `Synths`
//!   -> `Master`, and three parallel returns `Dub Tape` 3/16, `PingPong` 6/16, `Room`) with owned
//!   `BusSpec::inserts` chains
//! - All 8 assignable Project `Macro`s (`M1..M8`, including inverted counter-bindings on `M6`, `M7`,
//!   `M8`) plus 7 song-clock `Curve` automation tracks across the 48-bar 6-section arrangement.
//!
//! Run from the repository root:
//! ```bash
//! cargo run --release --example build-iron-circuit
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

const ROOT_MIDI: u8 = 45; // A2 (110 Hz, A natural minor)

fn workspace_root() -> Result<PathBuf> {
    let m = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if m.join("examples").is_dir() {
        Ok(m)
    } else {
        Ok(std::env::current_dir()?)
    }
}

pub fn build_iron_circuit() -> Result<Project> {
    let mut project = Project::new("Iron Circuit");
    project.meta.bpm = 132.0;
    project.meta.time_signature = TimeSignature::COMMON;
    project.meta.scale = ScaleSpec::minor(ROOT_MIDI);
    project.meta.swing = 0.0;
    project.meta.end_rule = EndRule::Stop;

    let synths = synths::build_all_synths(&mut project.graph)?;
    let pats = patterns::build_all_patterns(&mut project.graph, &synths)?;
    score_mix::wire_console_macros_and_score(&mut project, &synths, &pats)?;

    project.validate()?;
    Ok(project)
}

fn main() -> Result<()> {
    let root = workspace_root()?;
    let out_path = root.join("examples/iron-circuit/project.json");
    let project = build_iron_circuit()?;
    save_project(&out_path, &project)?;

    let reloaded = load_project(&out_path)?;
    ensure!(
        reloaded == project,
        "Iron Circuit project.json round-trip mismatch"
    );

    let timeline = walk_score(&reloaded)?;
    ensure!(
        timeline.total_bars == 48 && timeline.total_steps == 768,
        "Expected 48 bars / 768 steps in Iron Circuit, got {} bars / {} steps",
        timeline.total_bars,
        timeline.total_steps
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

    let mut library = SampleLibrary::from_roots(&[], Some(&out_path));
    let loaded = load_graph_samples(&reloaded, &mut library);
    loaded.ensure_ready()?;

    let sr = 48_000_u32;
    let (report, frames) = render_graph_project_f32(&reloaded, loaded.bank, sr)?;
    ensure!(!frames.is_empty(), "Rendered zero audio frames");
    ensure!(
        frames.iter().all(|s| s[0].is_finite() && s[1].is_finite()),
        "Non-finite audio sample in Iron Circuit render!"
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
        "Iron Circuit 48 kHz ({:.1}s, {} fr, PDC={} fr): peak={:+.2} dBFS ({:.4})  RMS={:+.2} dBFS  width={:.2}  dc={:.6}  clipped={}",
        frames.len() as f64 / f64::from(sr),
        frames.len(),
        plan.master_pdc_frames,
        lin_to_db_f64(peak),
        peak,
        lin_to_db_f64(rms),
        width,
        dc,
        any_clipped,
    );

    let total_steps = timeline.total_steps.max(1) as usize;
    for (idx, span) in timeline.spans.iter().enumerate() {
        let f0 = (span.start_step as usize * frames.len()) / total_steps;
        let f1 = ((span.end_step as usize * frames.len()) / total_steps).min(frames.len());
        if f1 > f0 {
            let mut pk = 0.0_f64;
            let mut sq = 0.0_f64;
            for &[l, r] in &frames[f0..f1] {
                let (lf, rf) = (f64::from(l), f64::from(r));
                pk = pk.max(lf.abs()).max(rf.abs());
                sq += 0.5 * (lf * lf + rf * rf);
            }
            let srms = (sq / (f1 - f0).max(1) as f64).sqrt();
            println!(
                "  S{} {:<14} (bars {:>2}..{:>2})  peak={:+6.2} dBFS   RMS={:+6.2} dBFS",
                idx + 1,
                span.section_name,
                span.start_bar + 1,
                span.end_bar,
                lin_to_db_f64(pk),
                lin_to_db_f64(srms),
            );
        }
    }

    ensure!(
        peak > 0.25 && peak < 1.0 && !any_clipped && dc < 0.005,
        "Iron Circuit signal hygiene check failed: peak={peak:.4}, clipped={any_clipped}, dc={dc:.6}"
    );
    ensure!(
        (-24.0..=-5.0).contains(&lin_to_db_f64(rms)),
        "Iron Circuit RMS {:.2} dBFS out of target musical range [-24, -5] dBFS",
        lin_to_db_f64(rms)
    );

    Ok(())
}
