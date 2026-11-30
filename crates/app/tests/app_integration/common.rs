#![allow(dead_code)]

use cadence_app::view::FrameView;
use cadence_app::App;
use cadence_core::material::Project;
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::{write_wav_with_metadata, SampleLibrary, SampleMetadata};
use std::path::{Path, PathBuf};

/// Workspace root directory resolved from `crates/app`.
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

/// Pure in-memory session pre-loaded with [`Project::demo`] (zero OS filesystem I/O).
pub fn demo_app() -> App {
    App::new_in_memory(Project::demo(), PathBuf::from("demo.json")).unwrap()
}

/// Pure in-memory session pre-loaded with [`Project::empty`] (zero OS filesystem I/O).
pub fn empty_app() -> App {
    App::new_in_memory(Project::empty(), PathBuf::from("empty.json")).unwrap()
}

/// Hermetic disk-backed [`App`] isolated from host sample roots and user config.
pub fn hermetic_app(project: Project, save_path: PathBuf) -> App {
    hermetic_app_with_roots(project, save_path, &[])
}

/// Hermetic disk-backed [`App`] with explicit sample search roots (isolated from host config).
pub fn hermetic_app_with_roots(project: Project, save_path: PathBuf, roots: &[PathBuf]) -> App {
    let lib = SampleLibrary::from_roots(roots, Some(&save_path));
    App::new_with_library(project, save_path, lib).unwrap()
}

/// Project the current [`FrameView`] using a snapshot synchronized with `app`'s transport state.
pub fn snap_view(app: &App) -> FrameView {
    let snap = AudioSnapshot {
        playing: app.playing(),
        absolute_step: app.transport_step(),
        sample_rate: 48_000,
        ..AudioSnapshot::default()
    };
    app.frame_view(&snap, "Test · 48 kHz")
}

/// Hermetic [`SampleLibrary`] pointing strictly at `factory-samples/` (plus optional project assets),
/// isolated from host `./samples/`, `~/Samples`, and `~/.config/cadence/config.json`.
pub fn factory_sample_library(
    project_path: Option<&Path>,
    include_project_assets: bool,
) -> SampleLibrary {
    SampleLibrary::from_prefixed_roots(
        &[(Some("factory-samples"), repo_root().join("factory-samples"))],
        project_path,
        include_project_assets,
    )
}

/// Write a synthetic mono 16-bit PCM sine WAV fixture at `-6 dBFS` amplitude.
pub fn write_synthetic_wav(path: &Path, sample_rate: u32, frames: usize, freq_hz: f32) {
    write_sine_wav(path, 1, sample_rate, frames, freq_hz, 0.5);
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
    let scale = amp.clamp(0.0, 1.0);
    let samples: Vec<f32> = (0..frames)
        .map(|i| (std::f32::consts::TAU * freq_hz * (i as f32 / sample_rate as f32)).sin() * scale)
        .collect();
    let right = (channels >= 2).then_some(samples.as_slice());
    write_wav_with_metadata(
        path,
        &samples,
        right,
        sample_rate,
        &SampleMetadata::default(),
    )
    .expect("write synthetic sine WAV");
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
    let scale = amp.clamp(0.0, 1.0);
    let denom = frames.max(1) as f32;
    let samples: Vec<f32> = (0..frames)
        .map(|i| {
            let t = i as f32 / sample_rate as f32;
            let env = (1.0 - i as f32 / denom).max(0.0);
            (t * freq_hz * std::f32::consts::TAU).sin() * env * scale
        })
        .collect();
    let right = (channels >= 2).then_some(samples.as_slice());
    write_wav_with_metadata(
        path,
        &samples,
        right,
        sample_rate,
        &SampleMetadata::default(),
    )
    .expect("write synthetic decay WAV");
}
