//! Renders the committed example projects with the rebuilt crates, each to a WAV, so
//! they can be heard beside what the released editor renders of the same files.
//!
//! `cargo run --release --manifest-path baseline/tools/render_now/Cargo.toml -- <directory> [--against <directory>] [example ...]`
//!
//! With no example named, all of them. With `--against`, each is compared with the
//! file of the same name there, which the released editor rendered; [`compare`] says
//! how. Each is read by the reader of the released
//! file format, compiled by `cadence-eval`, rendered whole by `cadence-engine` at
//! 48 kHz, and written as the released editor writes a render: 16 bits to a sample,
//! with the last five milliseconds faded out. A line says what each came to.

mod compare;

use cadence_audio_codec::{decode, encode, MAX_SAMPLE_FILE_BYTES};
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_engine::render::render;
use cadence_eval::walk::Walk;
use cadence_playback::samples::SampleBank;
use cadence_sound::instrument::ModuleKind;
use cadence_sound::mixer::Mixer;
use cadence_sound::sample::{ModuleSampleKey, SampleData, SampleMetadata};
use compare::Mono;
use scores_now::old_project;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const RATE: u32 = 48_000;

const EXAMPLES: [&str; 9] = [
    "demo",
    "drum-machines",
    "fivefold-live",
    "glass-cathedral",
    "iron-circuit",
    "material-lab",
    "meridian",
    "midnight-pulse",
    "shared-ground",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// The sample each sampler of a mixer plays, read from the file the sampler names
/// beside the project in `folder`. A file that is not read is said and left out.
fn samples(mixer: &Mixer, folder: &Path) -> SampleBank {
    let mut bank = Vec::new();
    for rack in mixer.racks() {
        let zones = rack.instrument().into_iter().flat_map(|held| held.zones());
        for (zone, held) in zones {
            for module in held.graph().modules() {
                let ModuleKind::Sampler(sampler) = &module.kind else {
                    continue;
                };
                let Some(path) = &sampler.path else {
                    continue;
                };
                let key = ModuleSampleKey {
                    rack: rack.id(),
                    zone: *zone,
                    module: module.id,
                };
                match sample(&folder.join(path)) {
                    Ok(sample) => bank.push((key, Arc::new(sample))),
                    Err(why) => eprintln!("  {path}: not read: {why}"),
                }
            }
        }
    }
    bank.into_iter().collect()
}

fn sample(path: &Path) -> Result<SampleData, String> {
    let length = std::fs::metadata(path)
        .map_err(|why| why.to_string())?
        .len();
    if length > MAX_SAMPLE_FILE_BYTES {
        return Err(format!("{length} bytes is more than a sample file holds"));
    }
    let bytes = std::fs::read(path).map_err(|why| why.to_string())?;
    let extension = path.extension().and_then(|extension| extension.to_str());
    decode(bytes, extension).map_err(|why| why.to_string())
}

/// What a render came to, for the line that says so.
struct Heard {
    mono: Mono,
    frames: usize,
    lost: u32,
    peak: f32,
    rms: f64,
}

/// Renders an example whole and writes it to `out`.
fn example(name: &str, out: &Path) -> Result<Heard, String> {
    let root = root();
    let folder = root.join("examples").join(name);
    let grooves = old_project::grooves(&root.join("presets/filter_grooves.json"))?;
    let read = old_project::read(&folder.join("project.json"))?;
    let bank = samples(read.project.mixer(), &folder);
    let score = Walk::new(read.project.parts(), &grooves).song(&read.flags);
    let score = score.map_err(|why| format!("not compiled: {why:?}"))?;

    let (mut left, mut right) = (Vec::new(), Vec::new());
    let stretch = (0, score.steps() as u64);
    let rendered = render(score, bank, f64::from(RATE), stretch, |run| {
        left.extend(run.iter().map(|frame| frame[0]));
        right.extend(run.iter().map(|frame| frame[1]));
    });

    let frames = left.len();
    let fade = (RATE as usize / 200).min(frames);
    for (after, at) in (frames - fade..frames).enumerate() {
        let gain = 1.0 - (after + 1) as f32 / fade as f32;
        left[at] *= gain;
        right[at] *= gain;
    }
    let both = || left.iter().chain(&right);
    let peak = both().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    let squares: f64 = both().map(|&sample| f64::from(sample).powi(2)).sum();
    let rms = (squares / (2 * frames).max(1) as f64).sqrt();

    let mono = Mono::of(&left, &right, RATE);
    let audio = SampleFrames::new(RATE, left.into(), Some(right.into()));
    let audio = audio.ok_or("no frames were rendered")?;
    let wav = encode(&audio, &SampleMetadata::default()).map_err(|why| why.to_string())?;
    std::fs::write(out, wav).map_err(|why| why.to_string())?;
    Ok(Heard {
        mono,
        frames,
        lost: rendered.lost,
        peak,
        rms,
    })
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().expect("a directory to write to"));
    std::fs::create_dir_all(&dir).expect("the directory is made");
    let mut named: Vec<String> = args.collect();
    let against = named.iter().position(|arg| arg == "--against").map(|at| {
        let dir = named
            .get(at + 1)
            .expect("a directory to compare with")
            .clone();
        named.drain(at..at + 2);
        PathBuf::from(dir)
    });
    let examples: Vec<&str> = match named.is_empty() {
        true => EXAMPLES.to_vec(),
        false => named.iter().map(String::as_str).collect(),
    };
    for name in examples {
        eprintln!("{name}:");
        match example(name, &dir.join(format!("{name}.wav"))) {
            Ok(heard) => {
                let seconds = heard.frames as f64 / f64::from(RATE);
                let db = |level: f64| 20.0 * level.max(1e-9).log10();
                println!(
                    "{name}\t{} frames\t{seconds:.2} s\tpeak {:.1} dBFS\trms {:.1} dBFS\t{} notes lost",
                    heard.frames,
                    db(f64::from(heard.peak)),
                    db(heard.rms),
                    heard.lost
                );
                if let Some(against) = &against {
                    match Mono::read(&against.join(format!("{name}.wav"))) {
                        Ok(reference) => {
                            println!("{name}	{}", compare::compare(&reference, &heard.mono))
                        }
                        Err(why) => println!("{name}	nothing to compare with: {why}"),
                    }
                }
            }
            Err(why) => println!("{name}\tnot rendered: {why}"),
        }
    }
}
