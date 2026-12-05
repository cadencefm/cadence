//! Shared synthetic fixtures, Lens geometry helpers, and screenshot output directory
//! management for `cadence-gui` integration suites.

#![allow(dead_code)]

use cadence_app::view::prelude::{NodeId, ThemeId};
use cadence_app::view::WorkspaceView;
use cadence_app::{App, KeySequence, KeyStep};
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata, SampleSlice, PEAK_BINS};
use cadence_gui::canvas::lenses::{lens_header_and_body_rects, workspace_lens_stage_rect};
use cadence_gui::display::Rect;
use cadence_gui::headless::{distinct_pixel_ratio, save_rgba8_png, HeadlessGpu};
use cadence_gui::metrics::UiMetrics;
use cadence_gui::theme::Theme;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn find_node(app: &App, name: &str) -> NodeId {
    app.project()
        .graph
        .nodes()
        .iter()
        .find(|(_, n)| n.name == name)
        .map(|(&id, _)| id)
        .unwrap_or_else(|| panic!("expected node named {name:?} in canonical open-graph project"))
}

pub fn press_steps(app: &mut App, steps: &[&str]) {
    let seq = KeySequence::from_steps(steps.iter().map(|s| KeyStep::stroke(*s)))
        .expect("valid key sequence");
    app.handle_key_sequence(&seq);
}

pub fn active_lens_stage_rect(view: &WorkspaceView, viewport: Rect) -> Rect {
    let ui = UiMetrics::for_family(viewport, view.ui_scale, view.font_family);
    workspace_lens_stage_rect(view, viewport, &ui)
}

pub fn active_lens_body_rect(view: &WorkspaceView, viewport: Rect) -> Rect {
    let ui = UiMetrics::for_family(viewport, view.ui_scale, view.font_family);
    let stage = workspace_lens_stage_rect(view, viewport, &ui);
    lens_header_and_body_rects(stage, &ui).1
}

/// Output directory for GPU screenshot tests: uses `CADENCE_SCREENSHOT_DIR` when explicitly
/// requested by a caller/CI capture run, and otherwise uses a self-cleaning `tempfile::TempDir`.
pub struct ScreenshotDir {
    _temp: Option<tempfile::TempDir>,
    path: PathBuf,
}

impl ScreenshotDir {
    pub fn new() -> Self {
        if let Some(env_dir) = std::env::var_os("CADENCE_SCREENSHOT_DIR") {
            let path = PathBuf::from(env_dir);
            std::fs::create_dir_all(&path).expect("create CADENCE_SCREENSHOT_DIR");
            Self { _temp: None, path }
        } else {
            let temp = tempfile::tempdir().expect("create temporary screenshot dir");
            let path = temp.path().to_path_buf();
            Self {
                _temp: Some(temp),
                path,
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub fn save_scene_png(
    gpu: &mut HeadlessGpu,
    view: &WorkspaceView,
    theme_id: ThemeId,
    out_path: &Path,
    min_distinct_ratio: f32,
) -> Vec<u8> {
    let mut themed = view.clone();
    themed.theme = theme_id;
    let theme = Theme::from_id(theme_id);
    let rgba = gpu
        .render_rgba8(&themed, &theme)
        .unwrap_or_else(|e| panic!("GPU render failed for {}: {e:#}", out_path.display()));
    assert_eq!(rgba.len(), (gpu.width() * gpu.height() * 4) as usize);
    let ratio = distinct_pixel_ratio(&rgba, theme.surface.canvas);
    assert!(
        ratio > min_distinct_ratio,
        "rendered frame {} should contain rich UI content, got ratio={ratio:.4}",
        out_path.display()
    );
    save_rgba8_png(out_path, gpu.width(), gpu.height(), &rgba).expect("write Metal GPU PNG");
    rgba
}

pub fn synth_pitched_sample(
    name: &str,
    path_label: &str,
    frames: usize,
    base_hz: f32,
    slice_count: usize,
    loop_mode: SampleLoopMode,
) -> Arc<SampleData> {
    let sr = 48_000_u32;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        let transient = (1.0 - ((i % 6_000) as f32 / 6_000.0)).powf(2.2);
        let env = (1.0 - (i as f32 / frames as f32) * 0.45).max(0.15);
        let carrier = (t * base_hz * std::f32::consts::TAU).sin();
        let overtone = 0.45 * (t * base_hz * 2.01 * std::f32::consts::TAU).sin();
        let sub = 0.25 * (t * base_hz * 0.5 * std::f32::consts::TAU).cos();
        let s = ((carrier + overtone + sub) * transient * env * 0.85).clamp(-0.98, 0.98);
        left.push(s);
        right.push((s * 0.92 + 0.06 * (t * 7.0).sin()).clamp(-0.98, 0.98));
    }
    let lbox = left.into_boxed_slice();
    let rbox = right.into_boxed_slice();
    let peaks =
        compute_waveform_peaks_window(&lbox, Some(&rbox), 0, frames, PEAK_BINS).into_boxed_slice();
    let slices = (0..slice_count.max(1))
        .map(|idx| SampleSlice {
            frame: (frames * idx) / slice_count.max(1),
            label: Some(format!("S{}", idx + 1)),
        })
        .collect();
    Arc::new(SampleData {
        path_label: path_label.into(),
        resolved_path: PathBuf::from(path_label),
        name: name.into(),
        sample_rate: sr,
        channels: 2,
        frames,
        left: lbox,
        right: Some(rbox),
        peaks,
        meta: SampleMetadata {
            root_midi: 60,
            has_root: true,
            loop_mode,
            loop_start: frames / 6,
            loop_end: (frames * 5) / 6,
            slices,
            ..SampleMetadata::default()
        },
    })
}

pub fn synth_stereo_sample(
    path_label: &str,
    name: &str,
    frames: usize,
    slice_count: usize,
) -> Arc<SampleData> {
    synth_pitched_sample(
        name,
        path_label,
        frames,
        146.8,
        slice_count,
        SampleLoopMode::Forward,
    )
}
