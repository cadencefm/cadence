#![allow(dead_code)]

use cadence_core::graph::{InPort, NodeBody, NodeId, OutPort, Project, WireId, WirePayload};
use std::path::{Path, PathBuf};

/// Workspace root directory (`CARGO_MANIFEST_DIR`).
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Shipped factory `SubgraphPreset` directory (`presets/`).
pub fn presets_dir() -> PathBuf {
    repo_root().join("presets")
}

/// Discover the shipped factory `SubgraphPresetCatalog` (`presets/`).
#[cfg(feature = "rbs")]
pub fn factory_preset_catalog() -> cadence_formats::SubgraphPresetCatalog {
    cadence_formats::SubgraphPresetCatalog::discover(&[presets_dir()])
}

/// Concise graph node insertion helper for integration & invariant fixtures.
pub fn add_node(project: &mut Project, name: impl Into<String>, body: NodeBody) -> NodeId {
    project.graph.insert_node(name, body).expect("insert_node")
}

/// Connect a default unity `Signal` `SmartWire` between `from` and `to`.
pub fn wire_signal(project: &mut Project, from: (NodeId, OutPort), to: (NodeId, InPort)) -> WireId {
    project
        .graph
        .connect_wire(from, to, WirePayload::signal_default())
        .expect("connect signal wire")
}

/// Connect a `Section -> ScoreActivate` wire.
pub fn wire_activate(project: &mut Project, section: NodeId, target: NodeId) -> WireId {
    project
        .graph
        .connect_wire(
            (section, OutPort::Activate),
            (target, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .expect("connect activate wire")
}

/// Write a synthetic mono or stereo 16-bit PCM sine WAV fixture (`amp` in `0.0..=1.0`).
pub fn write_sine_wav(
    path: &Path,
    channels: u16,
    sample_rate: u32,
    frames: usize,
    freq_hz: f32,
    amp: f32,
) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let spec = hound::WavSpec {
        channels,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create synthetic sine WAV");
    let scale = amp.clamp(0.0, 1.0) * f32::from(i16::MAX);
    for i in 0..frames {
        let phase = std::f32::consts::TAU * freq_hz * (i as f32 / sample_rate as f32);
        let sample = (phase.sin() * scale).round() as i16;
        for _ in 0..channels {
            writer.write_sample(sample).expect("write WAV sample");
        }
    }
    writer.finalize().expect("finalize synthetic WAV");
}

/// Write a synthetic linearly decaying percussive 16-bit PCM WAV fixture (`amp` in `0.0..=1.0`).
pub fn write_decay_wav(
    path: &Path,
    channels: u16,
    sample_rate: u32,
    frames: usize,
    freq_hz: f32,
    amp: f32,
) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let spec = hound::WavSpec {
        channels,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create synthetic decay WAV");
    let scale = amp.clamp(0.0, 1.0) * f32::from(i16::MAX);
    let denom = frames.max(1) as f32;
    for i in 0..frames {
        let t = i as f32 / sample_rate as f32;
        let env = (1.0 - i as f32 / denom).max(0.0);
        let sample = ((t * freq_hz * std::f32::consts::TAU).sin() * env * scale).round() as i16;
        for _ in 0..channels {
            writer.write_sample(sample).expect("write WAV sample");
        }
    }
    writer.finalize().expect("finalize synthetic decay WAV");
}

/// Compute true stereo power RMS (`sqrt(mean(0.5 * (L^2 + R^2)))`) over `frames[start..end]`.
pub fn stereo_rms(frames: &[[f32; 2]], start: usize, end: usize) -> f64 {
    let slice = &frames[start.min(frames.len())..end.min(frames.len())];
    if slice.is_empty() {
        return 0.0;
    }
    let energy: f64 = slice
        .iter()
        .map(|&[l, r]| 0.5 * (f64::from(l) * f64::from(l) + f64::from(r) * f64::from(r)))
        .sum();
    (energy / slice.len() as f64).sqrt()
}

/// Compute Mid-sum mono RMS (`sqrt(mean(((L + R) * 0.5)^2))`) over `frames[start..end]`.
pub fn mid_rms(frames: &[[f32; 2]], start: usize, end: usize) -> f64 {
    let slice = &frames[start.min(frames.len())..end.min(frames.len())];
    if slice.is_empty() {
        return 0.0;
    }
    let energy: f64 = slice
        .iter()
        .map(|&[l, r]| {
            let mid = 0.5 * (f64::from(l) + f64::from(r));
            mid * mid
        })
        .sum();
    (energy / slice.len() as f64).sqrt()
}

/// Compute single-channel (`0` = Left, `1` = Right) RMS over `frames[start..end]`.
pub fn channel_rms(frames: &[[f32; 2]], ch: usize, start: usize, end: usize) -> f64 {
    let slice = &frames[start.min(frames.len())..end.min(frames.len())];
    if slice.is_empty() {
        return 0.0;
    }
    let energy: f64 = slice
        .iter()
        .map(|f| {
            let s = f64::from(f[ch]);
            s * s
        })
        .sum();
    (energy / slice.len() as f64).sqrt()
}

/// Compute mono-summed zero-crossing rate over `frames[start..end]`.
pub fn zero_crossing_rate(frames: &[[f32; 2]], start: usize, end: usize) -> f64 {
    let slice = &frames[start.min(frames.len())..end.min(frames.len())];
    if slice.len() < 2 {
        return 0.0;
    }
    let mut crossings = 0usize;
    let mut prev = 0.5 * (slice[0][0] + slice[0][1]);
    for &[l, r] in &slice[1..] {
        let cur = 0.5 * (l + r);
        if (prev <= 0.0 && cur > 0.0) || (prev >= 0.0 && cur < 0.0) {
            crossings += 1;
        }
        prev = cur;
    }
    crossings as f64 / (slice.len() - 1) as f64
}
