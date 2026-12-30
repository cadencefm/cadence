//! Render short factory auditions, their editable scores and signal reports.
#[path = "factory/recipes.rs"]
mod recipes;
#[path = "audition/score.rs"]
mod score;

use anyhow::{ensure, Context, Result};
use cadence::host::RenderReportDto;
use cadence_core::wav::WavFormat;
use cadence_core::{
    domain::{NoteGate, Velocity},
    dsp::{stereo_peak_db, stereo_rms_db},
    music::NoteEvent,
    rack::drum_midi::{BD, CH, CP, OH, SD},
    store::Destination,
};
use cadence_engine::audio::{render_schedule_report, WavOutput};
use clap::Parser;
use recipes::SAMPLE_RATE;
use score::{chord, Library, Part, Voicing};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(about)]
struct Args {
    /// New directory for the listening set.
    #[arg(long)]
    output: PathBuf,
    /// Root of the factory content to hear.
    #[arg(long, default_value = env!("CARGO_MANIFEST_DIR"))]
    root: PathBuf,
    /// Hear only the dry synth and sampler for one kit, even in a single-kit workspace.
    #[arg(long)]
    kit: Option<String>,
    /// Optional second library. Both use this build of the engine.
    #[arg(long)]
    compare: Option<PathBuf>,
}

fn articulated(mut note: NoteEvent, velocity: f32, gate: f32) -> NoteEvent {
    note.velocity = Velocity::clamped(velocity);
    note.gate = NoteGate::clamped(gate);
    for tone in &mut note.chord {
        tone.velocity = note.velocity;
        tone.gate = note.gate;
    }
    note
}

fn strikes(hits: &[(u32, u8, f32)]) -> Vec<NoteEvent> {
    hits.iter()
        .map(|&(step, key, velocity)| {
            NoteEvent::midi(step, key).with_velocity(Velocity::clamped(velocity))
        })
        .collect()
}

/// Leave the first bar sparse, then overlap the kick and clap and choke the open hat.
fn drum_phrase() -> Vec<NoteEvent> {
    strikes(&[
        (0, BD, 0.9),
        (4, SD, 0.74),
        (8, CP, 0.82),
        (12, CH, 0.52),
        (14, CH, 0.78),
        (15, CH, 0.42),
        (16, BD, 0.94),
        (18, CH, 0.65),
        (20, BD, 0.8),
        (20, CP, 0.85),
        (22, OH, 0.76),
        (23, CH, 0.61),
        (24, BD, 0.91),
        (26, CH, 0.69),
        (27, SD, 0.42),
        (28, CP, 0.87),
        (29, BD, 0.8),
        (30, CH, 0.7),
    ])
}

fn auditions(
    kits: &[recipes::Recipe],
    only_kit: bool,
    mut play: impl FnMut(&str, &[Part<'_>]) -> Result<()>,
) -> Result<()> {
    for kit in kits {
        for preset in kit.preset_ids() {
            play(
                &preset,
                &[Part {
                    preset: &preset,
                    name: kit.name,
                    period: 32,
                    notes: drum_phrase(),
                }],
            )?;
        }
    }
    if only_kit {
        return Ok(());
    }
    for kit in kits {
        for preset in kit.preset_ids() {
            for voicing in Voicing::ALL {
                play(
                    &format!("{preset}-{}", voicing.name()),
                    &voicing.parts(&preset),
                )?;
            }
        }
    }

    for preset in ["acid-303", "sub-bass", "reese"] {
        let notes = [
            (0, 38, 0.78, 5.0),
            (6, 45, 0.52, 0.5),
            (8, 50, 0.93, 1.5),
            (11, 45, 0.64, 0.75),
            (14, 41, 0.82, 3.0),
            (17, 38, 0.79, 1.0),
            (20, 36, 0.86, 6.5),
            (26, 43, 0.6, 0.5),
            (28, 48, 0.88, 1.0),
        ]
        .map(|(s, k, v, g)| articulated(NoteEvent::midi(s, k), v, g));
        play(
            preset,
            &[Part {
                preset,
                name: "Octaves",
                period: 32,
                notes: notes.into(),
            }],
        )?;
    }
    for preset in ["pluck", "pulse-lead", "warm-pad", "brass-pad"] {
        let notes = vec![
            articulated(chord(0, 50, &[]), 0.64, 2.0),
            articulated(chord(3, 69, &[]), 0.83, 1.5),
            articulated(chord(6, 62, &[65, 69]), 0.78, 8.0),
            articulated(chord(16, 58, &[62, 65, 69]), 0.74, 10.0),
            articulated(chord(25, 72, &[]), 0.9, 2.0),
        ];
        play(
            preset,
            &[Part {
                preset,
                name: "Reach",
                period: 32,
                notes,
            }],
        )?;
    }
    for preset in ["kick", "snare", "closed-hat", "open-hat"] {
        let notes = strikes(&[
            (0, 60, 0.52),
            (4, 60, 0.8),
            (8, 60, 0.96),
            (12, 60, 0.65),
            (14, 60, 0.78),
            (15, 60, 0.55),
        ]);
        play(
            preset,
            &[Part {
                preset,
                name: "Accents",
                period: 16,
                notes,
            }],
        )?;
    }
    Ok(())
}

struct Set {
    library: Library,
    dir: PathBuf,
}

impl Set {
    fn new(root: &Path, dir: PathBuf) -> Result<Self> {
        let library = Library::open(root)?;
        fs::create_dir(&dir)?;
        Ok(Self { library, dir })
    }

    fn render(&mut self, name: &str, parts: &[Part<'_>]) -> Result<(f64, f64, u64)> {
        let project = self.library.project(name, parts)?;
        let path = self.dir.join(name);
        let (score, bank) = self.library.prepare(&project, Some(&path))?;
        let report = render_schedule_report(
            &[(0, &score)],
            0,
            project.arrangement_steps() as u64,
            bank,
            WavOutput {
                destination: &Destination::unused(path.join("audio.wav")),
                format: WavFormat::Pcm16 { dither: false },
                sample_rate: SAMPLE_RATE,
            },
        )?;
        let file = fs::File::create(path.join("report.json"))?;
        serde_json::to_writer_pretty(file, &RenderReportDto::from(&report))?;
        let master = report
            .racks
            .iter()
            .find(|r| r.rack.is_master())
            .context("Missing Master")?;
        Ok((
            stereo_peak_db(master.output_peak_hold.map(f64::from)),
            stereo_rms_db(master.output_rms.map(f64::from)),
            report.output.full_scale_samples,
        ))
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let kits = recipes::select(args.kit.as_deref())?;
    ensure!(
        !args.output.exists(),
        "Choose a new output directory for the auditions"
    );
    fs::create_dir_all(&args.output)?;
    let mut current = Set::new(&args.root, args.output.join("current"))?;
    let mut base = args
        .compare
        .map(|root| Set::new(&root, args.output.join("base")))
        .transpose()?;
    let mut summary = fs::File::create(args.output.join("review.md"))?;
    writeln!(summary, "# Factory auditions\n\nTwo bars at 124 BPM, {SAMPLE_RATE} Hz, with stock faders. Each folder includes an editable project and a detailed report. Comparisons use one engine build. Master peak and stereo RMS are measured before WAV conversion. Deltas are current minus base. Counts refer to full-scale PCM samples.\n")?;
    for kit in kits {
        writeln!(
            summary,
            "- {} assembly trim in this build’s recipe {:+.1} dB",
            kit.name, kit.trim_db
        )?;
    }
    writeln!(summary)?;
    writeln!(summary,"| Passage | Base | Peak dBFS | RMS dBFS | Full scale | Δ peak dB | Δ RMS dB |\n|---|---|---:|---:|---:|---:|---:|")?;
    auditions(kits, args.kit.is_some(), |name, parts| {
        let (peak, rms, full) = current
            .render(name, parts)
            .with_context(|| format!("Rendering {name}"))?;
        let (base_link, diff) = if let Some(set) = &mut base {
            let (old_p, old_r, _) = set
                .render(name, parts)
                .with_context(|| format!("Rendering base {name}"))?;
            (
                format!("[Listen](base/{name}/audio.wav)"),
                format!("{:+.2} | {:+.2}", peak - old_p, rms - old_r),
            )
        } else {
            (String::from("—"), String::from("— | —"))
        };
        writeln!(summary,"| [{name}](current/{name}/audio.wav) | {base_link} | {peak:.2} | {rms:.2} | {full} | {diff} |")?;
        Ok(())
    })?;
    println!("Open {}", args.output.join("review.md").display());
    Ok(())
}
