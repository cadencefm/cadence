//! Writes what the audio codec does at the reference commit: what every committed audio
//! file decodes to and says of itself, what it is written back as, and the same for a
//! table of made-up samples that between them state everything a file can state.
//!
//! Run inside a checkout of the reference commit, as an integration test of `cadence-core`:
//! copy this file to `crates/core/tests/golden_samples.rs`, then
//! `GOLDEN_FILES=<audio-files.txt> GOLDEN_CASES=<sample-cases.tsv> GOLDEN_OUT=<file>
//! cargo test -p cadence-core --test golden_samples`.
//! One fact per line, separated by tabs: what it is about, the kind of fact, its fields.
//! Audio is given as a hash of its samples, so the table says whether two decoders agree
//! to the bit without holding the audio.

use cadence_core::sampler::{
    decode_sample_bytes, encode_wav_with_metadata_bytes, update_wav_riff_metadata_bytes,
    SampleLoopMode, SampleMetadata, SampleSlice,
};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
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

fn stated(meta: &SampleMetadata) -> String {
    let root = match meta.has_root {
        true => meta.root_midi.to_string(),
        false => "-".into(),
    };
    let pair = |low: Option<u8>, high: Option<u8>| match (low, high) {
        (Some(low), Some(high)) => format!("{low}..{high}"),
        (None, None) => "-".into(),
        other => format!("{other:?}"),
    };
    let looped = match meta.loop_mode {
        SampleLoopMode::Off => "-".into(),
        SampleLoopMode::Forward => format!("forward:{}:{}", meta.loop_start, meta.loop_end),
        SampleLoopMode::PingPong => format!("pingpong:{}:{}", meta.loop_start, meta.loop_end),
    };
    format!(
        "root={root}\tfine={:?}\tkeys={}\tvelocities={}\tloop={looped}",
        meta.fine_cents,
        pair(meta.low_midi, meta.high_midi),
        pair(meta.low_vel, meta.high_vel),
    )
}

/// What bytes decode to: the audio, what it says of itself, and its slices.
fn decoded(out: &mut String, about: &str, kind: &str, bytes: &[u8], name: &str) {
    let path = PathBuf::from(name);
    let Ok(sample) = decode_sample_bytes(bytes, "sample".into(), name.into(), path) else {
        writeln!(out, "{about}\t{kind}\tundecoded").unwrap();
        return;
    };
    let right = sample.right.as_deref().map(hash_samples);
    let right = right.map_or("-".into(), |hash| format!("{hash:016x}"));
    let peaks = sample.peaks.iter().flat_map(|(low, high)| [*low, *high]);
    let peaks = hash(peaks.flat_map(|s| s.to_bits().to_le_bytes()));
    writeln!(
        out,
        "{about}\t{kind}\t{}\t{}\t{}\t{:016x}\t{right}\t{}\t{peaks:016x}",
        sample.sample_rate,
        sample.channels,
        sample.frames,
        hash_samples(&sample.left),
        sample.peaks.len(),
    )
    .unwrap();
    writeln!(out, "{about}\t{kind}-stated\t{}", stated(&sample.meta)).unwrap();
    for (index, slice) in sample.meta.slices.iter().enumerate() {
        let label = slice.label.as_deref().unwrap_or("-");
        writeln!(out, "{about}\t{kind}-slice\t{index}\t{}\t{label}", slice.frame).unwrap();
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

/// Metadata that states everything, to restate a file as.
fn everything(frames: usize) -> SampleMetadata {
    SampleMetadata {
        root_midi: 45,
        has_root: true,
        fine_cents: -33.25,
        low_midi: Some(33),
        high_midi: Some(57),
        low_vel: Some(5),
        high_vel: Some(120),
        loop_mode: SampleLoopMode::PingPong,
        loop_start: frames / 4,
        loop_end: frames / 2,
        slices: vec![
            SampleSlice::new(0, Some("In".into())),
            SampleSlice::new(frames / 4, Some("Loop".into())),
            SampleSlice::new(frames / 2, None),
        ],
    }
}

fn file(out: &mut String, name: &str) {
    let about = format!("file:{name}");
    let bytes = std::fs::read(root().join(name)).unwrap();
    decoded(out, &about, "decoded", &bytes, name);
    let path = PathBuf::from(name);
    let Ok(sample) = decode_sample_bytes(&bytes, "sample".into(), name.into(), path) else {
        return;
    };
    let (left, right, rate) = (&sample.left, sample.right.as_deref(), sample.sample_rate);
    let encoded = encode_wav_with_metadata_bytes(left, right, rate, &sample.meta).ok();
    written(out, &about, "encoded", encoded.as_deref());
    if let Some(encoded) = &encoded {
        decoded(out, &about, "reread", encoded, "encoded.wav");
    }
    if bytes.starts_with(b"RIFF") {
        let same = update_wav_riff_metadata_bytes(&bytes, rate, sample.frames, &sample.meta);
        written(out, &about, "restated", same.ok().as_deref());
        let other = everything(sample.frames);
        let other = update_wav_riff_metadata_bytes(&bytes, rate, sample.frames, &other).ok();
        written(out, &about, "restated-as", other.as_deref());
        if let Some(other) = &other {
            decoded(out, &about, "restated-as-read", other, name);
        }
    }
}

fn signal(frames: usize, channel: usize) -> Vec<f32> {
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
    let left = signal(frames, 0);
    let right = (channels == "2").then(|| signal(frames, 1));
    let mut meta = SampleMetadata::default();
    if let Ok(root) = root.parse() {
        (meta.root_midi, meta.has_root) = (root, true);
    }
    meta.fine_cents = fine.parse().unwrap();
    if let Some((low, high)) = pair(keys) {
        (meta.low_midi, meta.high_midi) = (Some(low), Some(high));
    }
    if let Some((low, high)) = pair(velocities) {
        (meta.low_vel, meta.high_vel) = (Some(low), Some(high));
    }
    if let [mode, start, end] = looped.split(':').collect::<Vec<_>>()[..] {
        meta.loop_mode = match mode {
            "forward" => SampleLoopMode::Forward,
            _ => SampleLoopMode::PingPong,
        };
        (meta.loop_start, meta.loop_end) = (start.parse().unwrap(), end.parse().unwrap());
    }
    if slices != "-" {
        for slice in slices.split(';') {
            let (frame, label) = slice.split_once('=').unwrap();
            let label = label.replace("\\n", "\n").replace("\\t", "\t");
            let label = (!label.is_empty()).then_some(label);
            let slice = SampleSlice::new(frame.parse().unwrap(), label);
            meta.slices.push(slice);
        }
    }
    let encoded = encode_wav_with_metadata_bytes(&left, right.as_deref(), rate, &meta).ok();
    written(out, &about, "encoded", encoded.as_deref());
    if let Some(encoded) = &encoded {
        decoded(out, &about, "decoded", encoded, "encoded.wav");
    }
    let plain = SampleMetadata::default();
    let plain = encode_wav_with_metadata_bytes(&left, right.as_deref(), rate, &plain).ok();
    if let Some(plain) = plain {
        let restated = update_wav_riff_metadata_bytes(&plain, rate, frames, &meta).ok();
        written(out, &about, "restated", restated.as_deref());
        if let Some(restated) = &restated {
            decoded(out, &about, "restated-read", restated, "restated.wav");
        }
    }
}

#[test]
fn golden_samples() {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let (Some(files), Some(cases), Some(to)) =
        (var("GOLDEN_FILES"), var("GOLDEN_CASES"), var("GOLDEN_OUT"))
    else {
        return;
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
