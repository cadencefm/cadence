//! Shared command line for authored Rust scores. Only an explicit write may
//! update the project's canonical copy.
use anyhow::{ensure, Context, Result};
use cadence_core::{
    assets::load_project_samples,
    dsp::{stereo_peak_db, stereo_rms_db, StereoSignalMeter},
    material::{BarMap, Project},
    mixer::LiveFlags,
    sampler::SampleLibrary,
};
use cadence_engine::audio::{render::render_bar_range_report, RenderReport};
use cadence_formats::project::{load_document, save_document};
use clap::Parser;
use std::path::{Path, PathBuf};

/// Build and verify the showcase from its current Rust recipe.
#[derive(Parser)]
struct Options {
    /// Compare the decoded project and live flags without writing (default).
    #[arg(long, conflicts_with_all = ["write", "output"])]
    check: bool,
    /// Render the recipe at 48 kHz and report levels without saving the project.
    #[arg(long, conflicts_with_all = ["write", "output"])]
    analyze: bool,
    /// Save the analysis render to a new WAV file.
    #[arg(long, requires = "analyze", value_name = "NEW_WAV")]
    wav: Option<PathBuf>,
    /// Write a new project JSON with the recipe's original relative asset paths.
    #[arg(long, conflicts_with = "write", value_name = "NEW_JSON")]
    output: Option<PathBuf>,
    /// Regenerate the checked-in project.json from the recipe.
    #[arg(long)]
    write: bool,
}

// A long render must still own an unused destination at publication.
fn create_new<T>(path: &Path, write: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    ensure!(!path.try_exists()?, "Output exists at {}", path.display());
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staged = tempfile::NamedTempFile::new_in(parent)?.into_temp_path();
    let result = write(&staged)?;
    staged
        .persist_noclobber(path)
        .with_context(|| format!("Publishing {}", path.display()))?;
    println!("Wrote {}", path.display());
    Ok(result)
}

pub(super) fn run(slug: &str, build: fn() -> Result<Project>) -> Result<()> {
    let options = Options::parse();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let canonical = root.join("examples").join(slug).join("project.json");
    let project = build()?;
    let flags = LiveFlags::default();
    let grooves =
        cadence_formats::filter_grooves::load_filter_grooves_from_roots(&[root.join("presets")])
            .compiled_bank();
    let score = project.compile_with_grooves(&flags, &[], grooves)?;
    let mut library = SampleLibrary::from_roots_only(&[], Some(&canonical));
    let samples = load_project_samples(&score, &mut library);
    samples.ensure_ready()?;
    describe(&project, samples.bank.len());

    if options.write {
        save_document(&canonical, &project, &flags)?;
        println!("Wrote {}", canonical.display());
        return Ok(());
    }
    if let Some(dest) = options.output {
        return create_new(&dest, |temp| save_document(temp, &project, &flags));
    }
    if options.check || !options.analyze {
        let regenerate = || {
            format!("Check {} against examples/{slug}/build.rs. Regenerate with cargo run --locked --release --no-default-features --example build-{slug} -- --write", canonical.display())
        };
        let (stored, stored_flags) = load_document(&canonical).with_context(regenerate)?;
        ensure!(
            stored == project && stored_flags == flags,
            "Project differs from the current recipe. {}",
            regenerate()
        );
        println!("Verified {}", canonical.display());
    }
    if !options.analyze {
        return Ok(());
    }

    let map = project.bar_map();
    let render = |path: Option<&Path>| {
        render_bar_range_report(
            &score,
            &map,
            0..project.bars.get(),
            samples.bank,
            path,
            48_000,
        )
    };
    let (report, bars) = match options.wav {
        Some(dest) => create_new(&dest, |temp| render(Some(temp)))?,
        None => render(None)?,
    };
    print_analysis(&project, &map, &report, &bars);
    Ok(())
}

fn describe(project: &Project, sample_count: usize) {
    let effects = project.master.chain.len()
        + project
            .racks
            .iter()
            .map(|rack| rack.chain.len())
            .sum::<usize>();
    println!(
        "{} · {} bars · {} BPM · {} sections ({} visits) · {} lanes · {} nodes ({} named)",
        project.title,
        project.bars.get(),
        project.bpm.as_f64(),
        project.sections.len(),
        project.instances.len(),
        project.lanes.len(),
        project.nodes.len(),
        project.nodes.iter().filter(|node| node.is_named()).count(),
    );
    println!(
        "{} racks ({} voices) · {} FX · {} macros · {} samples",
        project.racks.len(),
        project.voice_rack_count(),
        effects,
        project.macros.len(),
        sample_count,
    );
}

fn print_analysis(
    project: &Project,
    map: &BarMap,
    report: &RenderReport,
    bars: &[StereoSignalMeter],
) {
    println!(
        "PCM · {} Hz · {} frames · peak {:.2} dBFS · RMS {:.2} dBFS · tail {:.2} dBFS · {} full-scale samples · DC {:.6}",
        report.sample_rate,
        report.frames,
        stereo_peak_db(report.output.peak),
        stereo_rms_db(report.output.rms),
        stereo_peak_db(report.tail.peak),
        report.output.full_scale_samples,
        report.output.dc[0].abs().max(report.output.dc[1].abs()),
    );
    let combined = |range: &[StereoSignalMeter]| {
        let mut meter = StereoSignalMeter::default();
        for bar in range {
            meter.merge(bar);
        }
        meter
    };
    println!("Float side/mid {:.3}", combined(bars).width());
    for (visit, section) in project.form() {
        let start = u64::from(visit.start_step);
        let end = start + u64::from(section.length_steps);
        let first = map.bar_at_step(start).bar;
        let last = map.bars_covering(end);
        let meter = combined(&bars[first..last]);
        println!(
            "  Bars {}–{} · {} · float peak {:.2} dBFS · RMS {:.2} dBFS · side/mid {:.3}",
            first + 1,
            last,
            section.name,
            meter.peak_db(),
            meter.rms_db(),
            meter.width()
        );
    }
    for rack in &report.racks {
        println!(
            "  {} · pre {:.2} dBFS · post {:.2} dBFS · hot={} clipped={} non-finite={}",
            rack.name,
            stereo_peak_db(rack.input_peak_hold.map(f64::from)),
            stereo_peak_db(rack.output_peak_hold.map(f64::from)),
            rack.hot,
            rack.clipped,
            rack.non_finite
        );
    }
    for effect in &report.effects {
        println!(
            "  FX #{} · max gain reduction {:.2} dB · average {:.2} dB",
            effect.device_id, effect.max_gr_db, effect.avg_gr_db
        );
    }
}
