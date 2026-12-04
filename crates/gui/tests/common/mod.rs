//! Shared synthetic fixtures and Lens geometry helpers for `cadence-gui` integration suites.

#![allow(dead_code)]

use cadence_app::view::prelude::NodeId;
use cadence_app::view::WorkspaceView;
use cadence_app::App;
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata, SampleSlice, PEAK_BINS};
use cadence_gui::canvas::lenses::workspace_lens_stage_rect;
use cadence_gui::display::Rect;
use cadence_gui::metrics::UiMetrics;
use std::path::PathBuf;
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

pub fn active_lens_stage_rect(view: &WorkspaceView, viewport: Rect) -> Rect {
    let ui = UiMetrics::for_family(viewport, view.ui_scale, view.font_family);
    workspace_lens_stage_rect(view, viewport, &ui)
}

pub fn synth_stereo_sample(
    path_label: &str,
    name: &str,
    frames: usize,
    slice_count: usize,
) -> Arc<SampleData> {
    let sr = 48_000_u32;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        let hit_env = (1.0 - ((i % 7_200) as f32 / 7_200.0)).powf(2.1);
        let tail = (1.0 - (i as f32 / frames as f32) * 0.35).max(0.18);
        let tone = (t * 146.8 * std::f32::consts::TAU).sin()
            + 0.48 * (t * 293.6 * std::f32::consts::TAU).sin()
            + 0.28 * (t * 440.0 * std::f32::consts::TAU).cos();
        let s = (tone * hit_env * tail * 0.86).clamp(-0.98, 0.98);
        left.push(s);
        right.push((s * 0.92 + 0.06 * (t * 9.0).sin()).clamp(-0.98, 0.98));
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
            loop_mode: SampleLoopMode::Forward,
            loop_start: frames / 6,
            loop_end: (frames * 5) / 6,
            slices,
            ..SampleMetadata::default()
        },
    })
}
