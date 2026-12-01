//! Adaptive In-Context Leaf Drawers (`LeafController` + `cadence_core::dsp::*` curve & peak evaluators).

pub mod input;

pub use input::LeafKeyOutcome;

use crate::keys::KeyEvent;
use crate::score_walk::{collect_section_bound_nodes, resolve_live_param_norm};
use cadence_core::dsp::{
    compute_waveform_peaks_window, drive_shape_mode_asym, eq_response_db, eval_modular_env_curve,
    filter_mix_magnitude_db,
    math::{db_to_lin, norm_to_log},
};
use cadence_core::eval::ControlEvalCtx;
use cadence_core::graph::{BusRole, NodeBody, NodeId, ParamTarget, Project, UpdatePolicy};
use cadence_core::sampler::{SampleData, PEAK_BINS};
use std::collections::BTreeMap;

/// Active adaptive drawer mode resolved from `center_id` (or pinned via `g -> b`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafMode {
    PianoRoll(NodeId),
    EnsembleStave(NodeId),
    Curve(NodeId),
    Waveform(NodeId),
    ConsoleStrip,
}

/// Persistent adaptive Leaf Drawer state.
#[derive(Clone, Debug)]
pub struct LeafController {
    pub open: bool,
    pub console_pinned: bool,
    pub cursor_step: u16,
    pub cursor_midi: u8,
    pub cursor_lane: usize,
    pub selected_point: usize,
    pub selected_slice: usize,
    pub selected_bus: usize,
    pub selected_curve_param: usize,
    pub zoom_power: u8,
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
            console_pinned: false,
            cursor_step: 0,
            cursor_midi: 60,
            cursor_lane: 0,
            selected_point: 0,
            selected_slice: 0,
            selected_bus: 0,
            selected_curve_param: 0,
            zoom_power: 0,
        }
    }

    #[inline]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    pub fn open_for_hub(&mut self) {
        self.open = true;
        self.console_pinned = false;
    }

    pub fn open_console_strip(&mut self) {
        self.open = true;
        self.console_pinned = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.console_pinned = false;
    }

    pub fn active_mode(&self, project: &Project, center_id: NodeId) -> Option<LeafMode> {
        if !self.open {
            return None;
        }
        if self.console_pinned {
            return Some(LeafMode::ConsoleStrip);
        }
        let node = project.graph.node(center_id)?;
        let mode = match &node.body {
            NodeBody::Notes(_) | NodeBody::Euclidean(_) => LeafMode::PianoRoll(center_id),
            NodeBody::Section(_) => LeafMode::EnsembleStave(center_id),
            NodeBody::Sampler(_) => LeafMode::Waveform(center_id),
            NodeBody::Bus(_) => LeafMode::ConsoleStrip,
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
                        if ev.step < length_steps {
                            ghosts.push((ev.step, sib));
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
        let n_bins = bins.max(8);
        let Some(node) = project.graph.node(node_id) else {
            return Vec::new();
        };
        let mut effective_body = node.body.clone();
        for spec in effective_body.param_specs() {
            if spec.policy != UpdatePolicy::Structural {
                if let Some(eff) = resolve_live_param_norm(
                    &project.graph,
                    ParamTarget::node(node_id, spec.id),
                    eval_ctx,
                ) {
                    let _ = effective_body.write_param_norm(spec.id, eff);
                }
            }
        }
        match &effective_body {
            NodeBody::Curve(spec) => {
                let len = f32::from(spec.length_steps.max(1));
                let (vmin, vmax) = spec.domain.value_bounds();
                let span = (vmax - vmin).max(1e-4);
                (0..n_bins)
                    .map(|i| {
                        let t = i as f32 / (n_bins - 1) as f32;
                        [t, ((spec.sample(t * len) - vmin) / span).clamp(0.0, 1.0)]
                    })
                    .collect()
            }
            NodeBody::Env(env) => eval_modular_env_curve(env.to_dsp_params(), n_bins)
                .into_iter()
                .map(|(x, y)| [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)])
                .collect(),
            NodeBody::Filter(flt) => (0..n_bins)
                .map(|i| {
                    let t = i as f32 / (n_bins - 1) as f32;
                    let freq = f64::from(norm_to_log(t, 20.0, 20_000.0));
                    let db = filter_mix_magnitude_db(
                        flt.mode,
                        flt.cutoff_hz,
                        flt.resonance,
                        flt.mix,
                        freq,
                        48_000.0,
                    ) as f32;
                    [t, ((db + 36.0) / 54.0).clamp(0.0, 1.0)]
                })
                .collect(),
            NodeBody::Eq(eq) => (0..n_bins)
                .map(|i| {
                    let t = i as f32 / (n_bins - 1) as f32;
                    let freq = f64::from(norm_to_log(t, 20.0, 20_000.0));
                    let db = eq_response_db(eq, freq, 48_000.0) as f32;
                    [t, ((db + 18.0) / 36.0).clamp(0.0, 1.0)]
                })
                .collect(),
            NodeBody::Drive(drv) => {
                let out_gain = db_to_lin(drv.output_db);
                (0..n_bins)
                    .map(|i| {
                        let t = i as f32 / (n_bins - 1) as f32;
                        let x = t * 2.0 - 1.0;
                        let wet =
                            drive_shape_mode_asym(x, drv.drive, drv.asymmetry, drv.mode) * out_gain;
                        let mixed = x * (1.0 - drv.mix) + wet * drv.mix;
                        [t, ((mixed.clamp(-1.5, 1.5) + 1.5) / 3.0).clamp(0.0, 1.0)]
                    })
                    .collect()
            }
            _ => (0..n_bins)
                .map(|i| [i as f32 / (n_bins - 1) as f32, 0.5])
                .collect(),
        }
    }

    pub fn compute_waveform_window(
        &self,
        sample: Option<&SampleData>,
    ) -> (usize, usize, Vec<(f32, f32)>) {
        let Some(data) = sample.filter(|d| d.frames > 0) else {
            return (0, 0, Vec::new());
        };
        let div = 1_usize << self.zoom_power.min(6);
        let span = (data.frames / div).max(16).min(data.frames);
        let peaks =
            compute_waveform_peaks_window(&data.left, data.right.as_deref(), 0, span, PEAK_BINS);
        (0, span, peaks)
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
