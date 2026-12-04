//! Adaptive In-Context Leaf Drawers (`LeafController` + `cadence_core::dsp::*` curve & peak evaluators).

pub mod dsp_eval;
pub mod input;

pub use input::LeafKeyOutcome;

use crate::keys::KeyEvent;
use crate::score_walk::collect_section_bound_nodes;
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::eval::ControlEvalCtx;
use cadence_core::graph::{BusRole, NodeBody, NodeId, ParamTarget, Project, WireId, WirePayload};
use cadence_core::sampler::{SampleData, PEAK_BINS};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// Active adaptive drawer mode resolved from `center_id` (or pinned via `g -> b` / `g -> m`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafMode {
    PianoRoll(NodeId),
    EnsembleStave(NodeId),
    Curve(NodeId),
    Waveform(NodeId),
    SplitStrip(NodeId),
    ConsoleStrip,
    MacroStrip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PinnedDock {
    #[default]
    None,
    ConsoleStrip,
    MacroStrip,
}

/// Cached zoomed waveform window and full-sample overview peaks returned by
/// [`LeafController::compute_waveform_window`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WaveformWindow {
    pub view_start: usize,
    pub view_end: usize,
    pub peaks: Vec<(f32, f32)>,
    pub overview_peaks: Vec<(f32, f32)>,
}

#[derive(Clone, Debug)]
struct WaveformPeaksCache {
    node_id: NodeId,
    sample_ptr: usize,
    sample_frames: usize,
    view_start: usize,
    view_end: usize,
    peaks: Vec<(f32, f32)>,
}

#[derive(Clone, Debug)]
struct OverviewPeaksCache {
    node_id: NodeId,
    sample_ptr: usize,
    sample_frames: usize,
    peaks: Vec<(f32, f32)>,
}

/// Persistent adaptive Leaf Drawer state with 60 Hz waveform peak caching.
#[derive(Clone, Debug)]
pub struct LeafController {
    pub open: bool,
    pinned_dock: PinnedDock,
    pub cursor_step: u16,
    pub cursor_midi: u8,
    pub cursor_lane: usize,
    pub selected_point: usize,
    pub selected_slice: usize,
    pub selected_bus: usize,
    pub selected_macro: usize,
    pub selected_split_zone: usize,
    pub selected_curve_param: usize,
    pub zoom_power: u8,
    pub waveform_pan: f32,
    peaks_cache: RefCell<Option<WaveformPeaksCache>>,
    overview_cache: RefCell<Option<OverviewPeaksCache>>,
    waveform_cache_recomputes: Cell<u64>,
}

impl Default for LeafController {
    fn default() -> Self {
        Self::new()
    }
}

impl LeafController {
    pub const fn new() -> Self {
        Self {
            open: false,
            pinned_dock: PinnedDock::None,
            cursor_step: 0,
            cursor_midi: 60,
            cursor_lane: 0,
            selected_point: 0,
            selected_slice: 0,
            selected_bus: 0,
            selected_macro: 0,
            selected_split_zone: 0,
            selected_curve_param: 0,
            zoom_power: 0,
            waveform_pan: 0.0,
            peaks_cache: RefCell::new(None),
            overview_cache: RefCell::new(None),
            waveform_cache_recomputes: Cell::new(0),
        }
    }

    #[inline]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// True when the active leaf dock is capturing inline text input (never true for control docks).
    #[inline]
    pub const fn is_text_entry(&self) -> bool {
        false
    }

    /// Number of full-window PCM peak recomputations performed (for cache verification).
    #[inline]
    pub fn waveform_cache_recomputes(&self) -> u64 {
        self.waveform_cache_recomputes.get()
    }

    pub fn open_for_hub(&mut self) {
        self.open = true;
        self.pinned_dock = PinnedDock::None;
    }

    pub fn open_console_strip(&mut self) {
        self.open = true;
        self.pinned_dock = PinnedDock::ConsoleStrip;
    }

    pub fn open_macro_strip(&mut self) {
        self.open = true;
        self.pinned_dock = PinnedDock::MacroStrip;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.pinned_dock = PinnedDock::None;
    }

    pub fn active_mode(&self, project: &Project, center_id: NodeId) -> Option<LeafMode> {
        if !self.open {
            return None;
        }
        match self.pinned_dock {
            PinnedDock::ConsoleStrip => return Some(LeafMode::ConsoleStrip),
            PinnedDock::MacroStrip => return Some(LeafMode::MacroStrip),
            PinnedDock::None => {}
        }
        let node = project.graph.node(center_id)?;
        let mode = match &node.body {
            NodeBody::Notes(_) | NodeBody::Euclidean(_) => LeafMode::PianoRoll(center_id),
            NodeBody::Section(_) => LeafMode::EnsembleStave(center_id),
            NodeBody::Sampler(_) => LeafMode::Waveform(center_id),
            NodeBody::Split(_) => LeafMode::SplitStrip(center_id),
            NodeBody::Bus(_) => LeafMode::ConsoleStrip,
            NodeBody::Macro(_) => LeafMode::MacroStrip,
            _ => LeafMode::Curve(center_id),
        };
        Some(mode)
    }

    pub fn ordered_buses(project: &Project) -> Vec<NodeId> {
        let mut buses: Vec<(u8, NodeId)> = project
            .graph
            .nodes()
            .iter()
            .filter_map(|(&nid, n)| match &n.body {
                NodeBody::Bus(b) => {
                    let rank = match b.role {
                        BusRole::Group => 0,
                        BusRole::Return => 1,
                        BusRole::Master => 2,
                    };
                    Some((rank, nid))
                }
                _ => None,
            })
            .collect();
        buses.sort_by_key(|&(rank, nid)| (rank, nid));
        buses.into_iter().map(|(_, nid)| nid).collect()
    }

    pub fn ordered_macros(project: &Project) -> Vec<NodeId> {
        let mut macros: Vec<NodeId> = project
            .graph
            .nodes()
            .iter()
            .filter_map(|(&nid, n)| matches!(n.body, NodeBody::Macro(_)).then_some(nid))
            .collect();
        macros.sort_unstable();
        macros
    }

    pub fn ordered_split_zones(project: &Project, split_id: NodeId) -> Vec<WireId> {
        let mut zones: Vec<(u8, u8, WireId)> = project
            .graph
            .wires()
            .iter()
            .filter_map(|(&wid, w)| {
                if w.from.0 != split_id {
                    return None;
                }
                let WirePayload::Events(route) = &w.payload else {
                    return None;
                };
                Some((route.low_midi, route.high_midi, wid))
            })
            .collect();
        zones.sort_by_key(|&(lo, hi, wid)| (lo, hi, wid));
        zones.into_iter().map(|(_, _, wid)| wid).collect()
    }

    pub fn section_stave_generators(project: &Project, section_id: NodeId) -> Vec<NodeId> {
        let Ok(resolved) = project.resolve_section(section_id) else {
            return Vec::new();
        };
        resolved
            .active_nodes
            .into_iter()
            .filter(|&nid| {
                matches!(
                    project.graph.node(nid).map(|n| &n.body),
                    Some(NodeBody::Notes(_) | NodeBody::Euclidean(_))
                )
            })
            .collect()
    }

    pub fn ghost_reference_hits(
        project: &Project,
        active_section: NodeId,
        current_node: NodeId,
        length_steps: u16,
    ) -> Vec<(u16, NodeId)> {
        let mut ghosts = Vec::new();
        let Ok(resolved) = project.resolve_section(active_section) else {
            return ghosts;
        };
        for sib in resolved.active_nodes {
            if sib == current_node {
                continue;
            }
            match project.graph.node(sib).map(|n| &n.body) {
                Some(NodeBody::Notes(ns)) => {
                    for ev in &ns.events {
                        let st = ev.step_index();
                        if st < length_steps {
                            ghosts.push((st, sib));
                        }
                    }
                }
                Some(NodeBody::Euclidean(eu)) => {
                    for st in 0..length_steps {
                        if eu.hit(i64::from(st)) {
                            ghosts.push((st, sib));
                        }
                    }
                }
                _ => {}
            }
        }
        ghosts
    }

    /// Compute exact analytical curve samples `[x_norm, y_norm]` composing `cadence_core::dsp::*`
    /// over live-modulated effective parameter values (`cadence_core::eval::resolve_target_norm`).
    pub fn compute_curve_samples(
        project: &Project,
        node_id: NodeId,
        bins: usize,
        section_pins: Option<&BTreeMap<ParamTarget, f32>>,
        live_values: Option<&BTreeMap<ParamTarget, f32>>,
        _node_activity: Option<&BTreeMap<NodeId, f32>>,
    ) -> Vec<[f32; 2]> {
        let bound = collect_section_bound_nodes(&project.graph);
        let ctx = ControlEvalCtx::at_song_step(0.0, project.meta.bpm)
            .with_section(0.0, section_pins)
            .with_live(live_values)
            .with_activation(None, Some(&bound));
        Self::compute_curve_samples_with_ctx(project, node_id, bins, &ctx)
    }

    /// Compute analytical curve samples `[x_norm, y_norm]` under an explicit [`ControlEvalCtx`].
    pub fn compute_curve_samples_with_ctx(
        project: &Project,
        node_id: NodeId,
        bins: usize,
        eval_ctx: &ControlEvalCtx<'_>,
    ) -> Vec<[f32; 2]> {
        dsp_eval::eval_primary_curve(project, node_id, bins, eval_ctx)
    }

    /// Pan the zoomed waveform view horizontally by `delta` (`-1.0..=1.0`).
    pub fn pan_waveform(&mut self, delta: f32) {
        if delta.is_finite() {
            self.waveform_pan = (self.waveform_pan + delta).clamp(0.0, 1.0);
        }
    }

    /// Adjust `waveform_pan` so `frame` stays inside the visible zoomed window.
    pub fn ensure_frame_visible(&mut self, frame: usize, total_frames: usize) {
        if total_frames == 0 || self.zoom_power == 0 {
            self.waveform_pan = 0.0;
            return;
        }
        let div = 1_usize << self.zoom_power.min(6);
        let span = (total_frames / div).max(16).min(total_frames);
        let max_start = total_frames.saturating_sub(span);
        if max_start == 0 {
            self.waveform_pan = 0.0;
            return;
        }
        let cur_start = ((max_start as f32) * self.waveform_pan.clamp(0.0, 1.0)).round() as usize;
        let cur_end = cur_start.saturating_add(span);
        if frame < cur_start || frame > cur_end {
            let desired_start = frame.saturating_sub(span / 2).min(max_start);
            self.waveform_pan = (desired_start as f32 / max_start as f32).clamp(0.0, 1.0);
        }
    }

    /// Compute zoomed waveform window `(view_start, view_end, peaks, overview_peaks)`
    /// using an interior cache keyed by `(node_id, sample_ptr, sample_frames, view_start, view_end)`
    /// so steady-state 60 Hz redraws perform zero full-PCM recomputation.
    pub fn compute_waveform_window(
        &self,
        node_id: NodeId,
        sample: Option<&SampleData>,
    ) -> WaveformWindow {
        self.compute_waveform_window_at(node_id, sample, self.zoom_power, self.waveform_pan)
    }

    /// Compute zoomed waveform window for explicit `(zoom_power, waveform_pan)` view parameters.
    pub fn compute_waveform_window_at(
        &self,
        node_id: NodeId,
        sample: Option<&SampleData>,
        zoom_power: u8,
        waveform_pan: f32,
    ) -> WaveformWindow {
        let Some(data) = sample.filter(|d| d.frames > 0) else {
            return WaveformWindow::default();
        };
        let sample_ptr = std::ptr::from_ref(data) as usize;
        let div = 1_usize << zoom_power.min(6);
        let span = (data.frames / div).max(16).min(data.frames);
        let max_start = data.frames.saturating_sub(span);
        let view_start = ((max_start as f32) * waveform_pan.clamp(0.0, 1.0)).round() as usize;
        let view_end = view_start.saturating_add(span).min(data.frames);

        let overview_peaks = {
            let mut ov = self.overview_cache.borrow_mut();
            if let Some(hit) = ov.as_ref().filter(|c| {
                c.node_id == node_id && c.sample_ptr == sample_ptr && c.sample_frames == data.frames
            }) {
                hit.peaks.clone()
            } else {
                let peaks = if !data.peaks.is_empty() {
                    data.peaks.to_vec()
                } else {
                    compute_waveform_peaks_window(
                        &data.left,
                        data.right.as_deref(),
                        0,
                        data.frames,
                        PEAK_BINS,
                    )
                };
                *ov = Some(OverviewPeaksCache {
                    node_id,
                    sample_ptr,
                    sample_frames: data.frames,
                    peaks: peaks.clone(),
                });
                peaks
            }
        };

        let window_peaks = {
            let mut cache = self.peaks_cache.borrow_mut();
            if let Some(hit) = cache.as_ref().filter(|c| {
                c.node_id == node_id
                    && c.sample_ptr == sample_ptr
                    && c.sample_frames == data.frames
                    && c.view_start == view_start
                    && c.view_end == view_end
            }) {
                hit.peaks.clone()
            } else {
                self.waveform_cache_recomputes
                    .set(self.waveform_cache_recomputes.get().saturating_add(1));
                let peaks =
                    if view_start == 0 && view_end == data.frames && !overview_peaks.is_empty() {
                        overview_peaks.clone()
                    } else {
                        compute_waveform_peaks_window(
                            &data.left,
                            data.right.as_deref(),
                            view_start,
                            view_end,
                            PEAK_BINS,
                        )
                    };
                *cache = Some(WaveformPeaksCache {
                    node_id,
                    sample_ptr,
                    sample_frames: data.frames,
                    view_start,
                    view_end,
                    peaks: peaks.clone(),
                });
                peaks
            }
        };

        WaveformWindow {
            view_start,
            view_end,
            peaks: window_peaks,
            overview_peaks,
        }
    }

    #[inline]
    pub fn handle_key(
        &mut self,
        key: KeyEvent,
        project: &Project,
        center_id: NodeId,
        sample_frames: Option<usize>,
    ) -> LeafKeyOutcome {
        input::handle_leaf_key(self, key, project, center_id, sample_frames)
    }
}
