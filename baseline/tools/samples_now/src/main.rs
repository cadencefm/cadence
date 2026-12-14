//! Writes what the rebuilt audio codec does, line for line as `golden_samples.rs` wrote
//! what the codec did at the reference commit: what every committed audio file decodes
//! to and says of itself, what it is written back as, and the same for the table of
//! made-up samples.
//!
//! `samples-now <audio-files.txt> <sample-cases.tsv> <out.tsv>`

use cadence_audio_codec::{decode, encode, restate};
use cadence_dsp::sampler_voice::{SampleFrames, SampleLoopMode};
use cadence_notation::note::MidiNote;
use cadence_sound::instrument::{KeyRange, MidiVelocities};
use cadence_sound::sample::{FineTune, Loop, SampleMetadata, SampleSlice, SliceLabel};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn hash(bytes: impl IntoIterator<Item = u8>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn hash_samples(samples: &[f32]) -> u64 {
    hash(samples.iter().flat_map(|s| s.to_bits().to_le_bytes()))
}

fn stated(stated: &SampleMetadata) -> String {
    let root = stated
        .root
        .map_or("-".into(), |root| root.get().to_string());
    let keys = stated.keys.map_or("-".into(), |keys| {
        format!("{}..{}", keys.low(), keys.high())
    });
    let velocities = stated.velocities;
    let velocities = velocities.map_or("-".into(), |v| format!("{}..{}", v.low(), v.high()));
    let looped = stated.looped.map_or("-".into(), |looped| {
        let mode = match looped.mode() {
            SampleLoopMode::PingPong => "pingpong",
            _ => "forward",
        };
        format!("{mode}:{}:{}", looped.start(), looped.end())
    });
    format!(
        "root={root}\tfine={:?}\tkeys={keys}\tvelocities={velocities}\tloop={looped}",
        stated.fine.cents(),
    )
}

/// What bytes decode to: the audio, what it says of itself, and its slices.
fn decoded(out: &mut String, about: &str, kind: &str, bytes: &[u8], name: &str) {
    let extension = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str());
    let Ok(sample) = decode(bytes.to_vec(), extension) else {
        writeln!(out, "{about}\t{kind}\tundecoded").unwrap();
        return;
    };
    let audio = sample.audio();
    let right = audio.right().map(hash_samples);
    let right = right.map_or("-".into(), |hash| format!("{hash:016x}"));
    let peaks = sample.peaks().iter().flat_map(|(low, high)| [*low, *high]);
    let peaks = hash(peaks.flat_map(|s| s.to_bits().to_le_bytes()));
    writeln!(
        out,
        "{about}\t{kind}\t{}\t{}\t{}\t{:016x}\t{right}\t{}\t{peaks:016x}",
        audio.sample_rate(),
        if audio.right().is_some() { 2 } else { 1 },
        sample.frames(),
        hash_samples(audio.left()),
        sample.peaks().len(),
    )
    .unwrap();
    writeln!(out, "{about}\t{kind}-stated\t{}", stated(sample.stated())).unwrap();
    for (index, slice) in sample.stated().slices.iter().enumerate() {
        let label = slice.label.as_ref().map_or("-", |label| label.as_str());
        writeln!(
            out,
            "{about}\t{kind}-slice\t{index}\t{}\t{label}",
            slice.frame
        )
        .unwrap();
    }
}

fn written(out: &mut String, about: &str, kind: &str, bytes: Option<&[u8]>) {
    match bytes {
        Some(bytes) => {
            let hash = hash(bytes.iter().copied());
            writeln!(out, "{about}\t{kind}\t{}\t{hash:016x}", bytes.len()).unwrap();
        }
        None => writeln!(out, "{about}\t{kind}\trefused").unwrap(),
    }
}

fn slice(frame: usize, label: &str) -> SampleSlice {
    let label = SliceLabel::salvaged(label);
    SampleSlice { frame, label }
}

/// Metadata that states everything, to restate a file as.
fn everything(frames: usize) -> SampleMetadata {
    SampleMetadata {
        root: MidiNote::new(45),
        fine: FineTune::nearest(-33.25),
        keys: KeyRange::new(33, 57),
        velocities: MidiVelocities::new(5, 120),
        looped: Loop::new(SampleLoopMode::PingPong, frames / 4, frames / 2),
        slices: [
            slice(0, "In"),
            slice(frames / 4, "Loop"),
            slice(frames / 2, ""),
        ]
        .into_iter()
        .collect(),
    }
}

fn file(out: &mut String, name: &str) {
    let about = format!("file:{name}");
    let bytes = std::fs::read(root().join(name)).unwrap();
    decoded(out, &about, "decoded", &bytes, name);
    let extension = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str());
    let Ok(sample) = decode(bytes.clone(), extension) else {
        return;
    };
    let encoded = encode(sample.audio(), sample.stated()).ok();
    written(out, &about, "encoded", encoded.as_deref());
    if let Some(encoded) = &encoded {
        decoded(out, &about, "reread", encoded, "encoded.wav");
    }
    if bytes.starts_with(b"RIFF") {
        let same = restate(&bytes, &sample, sample.stated());
        written(out, &about, "restated", same.ok().as_deref());
        let other = everything(sample.frames());
        let other = restate(&bytes, &sample, &other).ok();
        written(out, &about, "restated-as", other.as_deref());
        if let Some(other) = &other {
            decoded(out, &about, "restated-as-read", other, name);
        }
    }
}

fn signal(frames: usize, channel: usize) -> Box<[f32]> {
    let sample = |i: usize| ((i * 37 + channel * 11) % 200) as f32 / 100.0 - 1.0;
    (0..frames).map(sample).collect()
}

fn pair(text: &str) -> Option<(u8, u8)> {
    let (low, high) = text.split_once("..")?;
    Some((low.parse().ok()?, high.parse().ok()?))
}

fn case(out: &mut String, line: &str) {
    let fields: Vec<&str> = line.split('\t').collect();
    let [name, channels, rate, frames, root, fine, keys, velocities, looped, slices] = fields[..]
    else {
        panic!("a case has ten fields: {line}");
    };
    let about = format!("case:{name}");
    let (rate, frames): (u32, usize) = (rate.parse().unwrap(), frames.parse().unwrap());
    let right = (channels == "2").then(|| signal(frames, 1));
    let audio = SampleFrames::new(rate, signal(frames, 0), right).unwrap();
    let mut stated = SampleMetadata {
        root: root.parse().ok().and_then(MidiNote::new),
        fine: FineTune::nearest(fine.parse().unwrap()),
        keys: pair(keys).and_then(|(low, high)| KeyRange::new(low, high)),
        velocities: pair(velocities).and_then(|(low, high)| MidiVelocities::new(low, high)),
        ..SampleMetadata::default()
    };
    if let [mode, start, end] = looped.split(':').collect::<Vec<_>>()[..] {
        let mode = match mode {
            "forward" => SampleLoopMode::Forward,
            _ => SampleLoopMode::PingPong,
        };
        stated.looped = Loop::new(mode, start.parse().unwrap(), end.parse().unwrap());
    }
    if slices != "-" {
        let slices = slices.split(';').map(|text| {
            let (frame, label) = text.split_once('=').unwrap();
            let label = label.replace("\\n", "\n").replace("\\t", "\t");
            slice(frame.parse().unwrap(), &label)
        });
        stated.slices = slices.collect();
    }
    let encoded = encode(&audio, &stated).ok();
    written(out, &about, "encoded", encoded.as_deref());
    if let Some(encoded) = &encoded {
        decoded(out, &about, "decoded", encoded, "encoded.wav");
    }
    if let Ok(plain) = encode(&audio, &SampleMetadata::default()) {
        let sample = decode(plain.clone(), Some("wav")).unwrap();
        let restated = restate(&plain, &sample, &stated).ok();
        written(out, &about, "restated", restated.as_deref());
        if let Some(restated) = &restated {
            decoded(out, &about, "restated-read", restated, "restated.wav");
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [files, cases, to] = &args[..] else {
        panic!("samples-now <audio-files.txt> <sample-cases.tsv> <out.tsv>");
    };
    let mut out = String::new();
    for name in std::fs::read_to_string(files).unwrap().lines() {
        file(&mut out, name);
    }
    let cases = std::fs::read_to_string(cases).unwrap();
    for line in cases.lines().filter(|line| !line.starts_with('#')) {
        case(&mut out, line);
    }
    std::fs::write(to, out).unwrap();
}
