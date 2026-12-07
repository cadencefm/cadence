//! Breakpoint jump-vs-sweep curve compression, Douglas-Peucker simplification, `FxTimelines`,
//! and `AutoEmitter` (`CurveClock::Song` for `<= 512` steps; `SectionDelta::Pin` + `CurveClock::Section`
//! `Add` curves for `> 512`-step songs).

use super::super::controls::InterpMode;
use super::super::patterns::alloc_unique_node_name;
use super::super::sections::ArrangedSpan;
use super::super::{RBS_MAX_PATTERN_STEPS, RBS_STEPS_PER_BAR as STEPS_PER_BAR};
use cadence_core::graph::{
    CombineMode, CurveClock, CurveDomain, CurvePoint, CurveSpec, InPort, NodeBody, NodeId, OutPort,
    ParamId, ParamTarget, ProjectGraph, SectionDelta, SegmentShape, WireCurve, WirePayload,
    MAX_NODES, MAX_WIRES,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub(in crate::rbs) fn series_val(map: &BTreeMap<u32, u8>, step: u32, fallback: u8) -> u8 {
    map.range(..=step).next_back().map_or(fallback, |(_, &v)| v)
}

pub(in crate::rbs) fn series_varies(map: &BTreeMap<u32, u8>) -> bool {
    let mut iter = map.values();
    let Some(&first) = iter.next() else {
        return false;
    };
    iter.any(|&v| v != first)
}

pub(in crate::rbs) fn union_step_keys(
    a: &BTreeMap<u32, u8>,
    b: &BTreeMap<u32, u8>,
    include_zero: bool,
) -> Vec<u32> {
    let mut steps: Vec<u32> = a.keys().chain(b.keys()).copied().collect();
    if include_zero {
        steps.push(0);
    }
    steps.sort_unstable();
    steps.dedup();
    steps
}

#[inline]
fn needs_hold_segment(dt: u32, dv: f32) -> bool {
    if dt <= 1 {
        return false;
    }
    if dv >= 0.20 {
        return true;
    }
    if dv <= 0.05 && dt <= 16 {
        return false;
    }
    dt > 4
}

fn simplify_linear_runs(pts: &[CurvePoint], tol: f32) -> Vec<CurvePoint> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    for i in 0..pts.len() {
        if pts[i].shape == SegmentShape::Hold {
            keep[i] = true;
            if i + 1 < pts.len() {
                keep[i + 1] = true;
            }
        }
    }

    let mut run_start = 0usize;
    while run_start + 1 < pts.len() {
        if pts[run_start].shape != SegmentShape::Linear {
            run_start += 1;
            continue;
        }
        let mut run_end = run_start + 1;
        while run_end + 1 < pts.len()
            && !keep[run_end]
            && pts[run_end].shape == SegmentShape::Linear
        {
            run_end += 1;
        }
        let mut stack = vec![(run_start, run_end)];
        while let Some((lo, hi)) = stack.pop() {
            if hi <= lo + 1 {
                continue;
            }
            let (a, b) = (pts[lo], pts[hi]);
            let span = (b.step_pos - a.step_pos).max(1e-5);
            let mut worst_idx = None;
            let mut worst_err = tol;
            for (idx, pt) in pts.iter().enumerate().take(hi).skip(lo + 1) {
                let t = (pt.step_pos - a.step_pos) / span;
                let interp = a.value + (b.value - a.value) * t;
                let err = (pt.value - interp).abs();
                if err > worst_err {
                    worst_err = err;
                    worst_idx = Some(idx);
                }
            }
            if let Some(split) = worst_idx {
                keep[split] = true;
                stack.push((lo, split));
                stack.push((split, hi));
            }
        }
        run_start = run_end;
    }

    pts.iter()
        .zip(keep)
        .filter_map(|(&pt, k)| k.then_some(pt))
        .collect()
}

/// Compress a step-indexed timeline `[0..period_steps)` into `CurvePoint`s within `[vmin, vmax]`.
pub(in crate::rbs) fn compress_curve_points(
    series: &BTreeMap<u32, f32>,
    mode: InterpMode,
    period_steps: u32,
    vmin: f32,
    vmax: f32,
    forced_hold_targets: Option<&HashSet<u32>>,
) -> Vec<CurvePoint> {
    let mut raw: Vec<(u32, f32)> = Vec::new();
    for (&step, &val) in series {
        if step >= period_steps {
            break;
        }
        let v = val.clamp(vmin, vmax);
        if raw.last().is_none_or(|&(_, prev)| (prev - v).abs() > 1e-4) {
            raw.push((step, v));
        }
    }
    if raw.len() < 2 {
        return Vec::new();
    }
    if mode == InterpMode::Hold {
        return raw
            .into_iter()
            .map(|(step, value)| CurvePoint {
                step_pos: step as f32,
                value,
                shape: SegmentShape::Hold,
            })
            .collect();
    }

    let mut shaped = Vec::with_capacity(raw.len());
    for i in 0..raw.len() {
        let (step, value) = raw[i];
        let shape = if i + 1 < raw.len() {
            let (next_step, next_val) = raw[i + 1];
            let dt = next_step.saturating_sub(step);
            let dv = (next_val - value).abs();
            let forced = forced_hold_targets.is_some_and(|s| s.contains(&next_step));
            if forced || needs_hold_segment(dt, dv) {
                SegmentShape::Hold
            } else {
                SegmentShape::Linear
            }
        } else {
            SegmentShape::Hold
        };
        shaped.push(CurvePoint {
            step_pos: step as f32,
            value,
            shape,
        });
    }
    simplify_linear_runs(&shaped, 1.5e-3)
}

/// Pre-extracted Song-Mode initial device state and FX/mixer control timelines.
pub(in crate::rbs) struct FxTimelines {
    pub(in crate::rbs) total_steps: u32,
    pub(in crate::rbs) init_303: [[u8; 9]; 2],
    pub(in crate::rbs) init_808: [u8; 29],
    pub(in crate::rbs) init_909: [u8; 30],
    pub(in crate::rbs) init_delay: [u8; 5],
    pub(in crate::rbs) init_dist: [u8; 3],
    pub(in crate::rbs) init_pcf: [u8; 7],
    pub(in crate::rbs) init_comp: [u8; 3],
    pub(in crate::rbs) init_master_lvl: u8,
    pub(in crate::rbs) master_lvl_series: BTreeMap<u32, u8>,
    pub(in crate::rbs) init_comp_target: u8,
    pub(in crate::rbs) init_pcf_target: u8,
    pub(in crate::rbs) comp_tgt: BTreeMap<u32, u8>,
    pub(in crate::rbs) comp_en: BTreeMap<u32, u8>,
    pub(in crate::rbs) comp_params: [BTreeMap<u32, u8>; 2],
    pub(in crate::rbs) pcf_tgt: BTreeMap<u32, u8>,
    pub(in crate::rbs) pcf_en: BTreeMap<u32, u8>,
    pub(in crate::rbs) pcf_params: [BTreeMap<u32, u8>; 6],
    pub(in crate::rbs) dist_en: BTreeMap<u32, u8>,
    pub(in crate::rbs) dist_amt: BTreeMap<u32, u8>,
    pub(in crate::rbs) dist_shape: BTreeMap<u32, u8>,
    pub(in crate::rbs) ch_init_en: [u8; 4],
    pub(in crate::rbs) ch_en_series: [BTreeMap<u32, u8>; 4],
    pub(in crate::rbs) ch_init_lvl: [u8; 4],
    pub(in crate::rbs) ch_lvl_series: [BTreeMap<u32, u8>; 4],
    pub(in crate::rbs) ch_init_pan: [u8; 4],
    pub(in crate::rbs) ch_send_series: [BTreeMap<u32, u8>; 4],
    pub(in crate::rbs) ch_init_dist: [u8; 4],
    pub(in crate::rbs) ch_dist_series: [BTreeMap<u32, u8>; 4],
    pub(in crate::rbs) dist_activity_steps: [Vec<u32>; 4],
    pub(in crate::rbs) del_pan_series: BTreeMap<u32, u8>,
}

impl FxTimelines {
    pub(in crate::rbs) fn first_active_dist(&self, c: usize) -> Option<u32> {
        union_step_keys(&self.ch_dist_series[c], &self.dist_en, true)
            .into_iter()
            .find(|&s| {
                s < self.total_steps
                    && series_val(&self.ch_dist_series[c], s, self.ch_init_dist[c]) != 0
                    && series_val(&self.dist_en, s, self.init_dist[0]) != 0
            })
    }

    pub(in crate::rbs) fn first_active_pcf(&self, c: usize) -> Option<u32> {
        union_step_keys(&self.pcf_tgt, &self.pcf_en, true)
            .into_iter()
            .find(|&s| {
                s < self.total_steps
                    && series_val(&self.pcf_en, s, self.init_pcf[0]) != 0
                    && series_val(&self.pcf_tgt, s, self.init_pcf_target) == (c + 1) as u8
            })
    }

    pub(in crate::rbs) fn first_active_comp(&self, target_id: u8) -> Option<u32> {
        union_step_keys(&self.comp_tgt, &self.comp_en, true)
            .into_iter()
            .find(|&s| {
                s < self.total_steps
                    && series_val(&self.comp_en, s, self.init_comp[0]) != 0
                    && series_val(&self.comp_tgt, s, self.init_comp_target) == target_id
            })
    }
}

pub(super) struct AutoEmitter<'a> {
    pub(super) graph: &'a mut ProjectGraph,
    pub(super) used_names: &'a mut HashSet<String>,
    pub(super) total_steps: u32,
    arranged: &'a [ArrangedSpan],
    unique_sections: Vec<NodeId>,
    seen_targets: HashSet<ParamTarget>,
    pub(super) count: usize,
}

impl<'a> AutoEmitter<'a> {
    pub(super) fn new(
        graph: &'a mut ProjectGraph,
        used_names: &'a mut HashSet<String>,
        total_steps: u32,
        arranged: &'a [ArrangedSpan],
    ) -> Self {
        let unique_sections: BTreeSet<NodeId> = arranged.iter().map(|s| s.section_id).collect();
        Self {
            graph,
            used_names,
            total_steps,
            arranged,
            unique_sections: unique_sections.into_iter().collect(),
            seen_targets: HashSet::new(),
            count: 0,
        }
    }

    fn dest_for(&self, target: ParamTarget) -> Option<(NodeId, InPort)> {
        match target {
            ParamTarget::Node { node, param } => Some((node, InPort::Param(param))),
            ParamTarget::Wire { wire, param } => {
                let w = self.graph.wire(wire)?;
                Some((w.to.0, InPort::WireParam { wire, param }))
            }
        }
    }

    pub(super) fn emit_norm_series(
        &mut self,
        name: String,
        target: ParamTarget,
        mode: InterpMode,
        series: &BTreeMap<u32, f32>,
        forced_hold: Option<&HashSet<u32>>,
    ) -> bool {
        if self.seen_targets.contains(&target) {
            return false;
        }
        let Some(dest) = self.dest_for(target) else {
            return false;
        };

        if self.total_steps <= u32::from(RBS_MAX_PATTERN_STEPS) {
            let pts = compress_curve_points(series, mode, self.total_steps, 0.0, 1.0, forced_hold);
            if pts.len() < 2
                || self.graph.nodes().len() >= MAX_NODES
                || self.graph.wires().len() + 1 + self.unique_sections.len() > MAX_WIRES
            {
                return false;
            }
            let cname = alloc_unique_node_name(self.used_names, &name);
            let Ok(cid) = self.graph.insert_node(
                cname,
                NodeBody::Curve(CurveSpec {
                    length_steps: self.total_steps as u16,
                    clock: CurveClock::Song,
                    domain: CurveDomain::Unipolar,
                    points: pts,
                    ..CurveSpec::default()
                }),
            ) else {
                return false;
            };
            if self
                .graph
                .connect_wire(
                    (cid, OutPort::Out),
                    dest,
                    WirePayload::Signal {
                        mode: CombineMode::Set,
                        amount: 1.0,
                        range: None,
                        curve: WireCurve::Linear,
                    },
                )
                .is_err()
            {
                let _ = self.graph.remove_node(cid);
                return false;
            }
            for &sid in &self.unique_sections {
                let _ = self.graph.connect_wire(
                    (sid, OutPort::Activate),
                    (cid, InPort::ScoreActivate),
                    WirePayload::activate_default(),
                );
            }
            self.seen_targets.insert(target);
            self.count += 1;
            return true;
        }

        let probe = compress_curve_points(series, mode, self.total_steps, 0.0, 1.0, forced_hold);
        if probe.len() < 2 {
            return false;
        }
        let sample_norm_at = |step: u32| -> f32 {
            series
                .range(..=step)
                .next_back()
                .map_or(0.0, |(_, &v)| v.clamp(0.0, 1.0))
        };
        let mut emitted_any = false;
        for (span_idx, span) in self.arranged.iter().enumerate() {
            let s0 = (span.start_bar * STEPS_PER_BAR) as u32;
            let s1 = (span.end_bar * STEPS_PER_BAR) as u32;
            let span_len = s1.saturating_sub(s0).min(u32::from(RBS_MAX_PATTERN_STEPS));
            let base_v = sample_norm_at(s0);
            if let Some(NodeBody::Section(sec)) =
                self.graph.node_mut(span.section_id).map(|n| &mut n.body)
            {
                sec.deltas.push(SectionDelta::pin(target, base_v));
                emitted_any = true;
            }

            let mut rel_map = BTreeMap::from([(0, 0.0_f32)]);
            let mut rel_forced = HashSet::new();
            for (&k, &v) in series.range(s0..s1) {
                let rel = k - s0;
                rel_map.insert(rel, (v.clamp(0.0, 1.0) - base_v).clamp(-1.0, 1.0));
                if forced_hold.is_some_and(|set| set.contains(&k)) {
                    rel_forced.insert(rel);
                }
            }
            let f_ref = (!rel_forced.is_empty()).then_some(&rel_forced);
            let pts = compress_curve_points(&rel_map, mode, span_len, -1.0, 1.0, f_ref);
            if pts.len() >= 2
                && self.graph.nodes().len() < MAX_NODES
                && self.graph.wires().len() + 2 <= MAX_WIRES
            {
                let cname =
                    alloc_unique_node_name(self.used_names, &format!("{name} S{}", span_idx + 1));
                if let Ok(cid) = self.graph.insert_node(
                    cname,
                    NodeBody::Curve(CurveSpec {
                        length_steps: span_len as u16,
                        clock: CurveClock::Section,
                        domain: CurveDomain::Bipolar,
                        points: pts,
                        ..CurveSpec::default()
                    }),
                ) {
                    let _ = self.graph.connect_wire(
                        (cid, OutPort::Out),
                        dest,
                        WirePayload::Signal {
                            mode: CombineMode::Add,
                            amount: 1.0,
                            range: None,
                            curve: WireCurve::Linear,
                        },
                    );
                    let _ = self.graph.connect_wire(
                        (span.section_id, OutPort::Activate),
                        (cid, InPort::ScoreActivate),
                        WirePayload::activate_default(),
                    );
                }
            }
        }
        if emitted_any {
            self.seen_targets.insert(target);
            self.count += 1;
        }
        emitted_any
    }

    pub(super) fn emit_bipolar_additive_fanout(
        &mut self,
        name: String,
        targets: &[(NodeId, ParamId)],
        delta_norm_series: &BTreeMap<u32, f32>,
    ) -> bool {
        if targets.is_empty() || self.total_steps > u32::from(RBS_MAX_PATTERN_STEPS) {
            return false;
        }
        let scaled: BTreeMap<u32, f32> = delta_norm_series
            .iter()
            .map(|(&s, &d)| (s, (d * 2.0).clamp(-1.0, 1.0)))
            .collect();
        let pts = compress_curve_points(
            &scaled,
            InterpMode::Linear,
            self.total_steps,
            -1.0,
            1.0,
            None,
        );
        if pts.len() < 2
            || self.graph.nodes().len() >= MAX_NODES
            || self.graph.wires().len() + targets.len() + self.unique_sections.len() > MAX_WIRES
        {
            return false;
        }
        let cname = alloc_unique_node_name(self.used_names, &name);
        let Ok(cid) = self.graph.insert_node(
            cname,
            NodeBody::Curve(CurveSpec {
                length_steps: self.total_steps as u16,
                clock: CurveClock::Song,
                domain: CurveDomain::Bipolar,
                points: pts,
                ..CurveSpec::default()
            }),
        ) else {
            return false;
        };
        for &(nid, pid) in targets {
            let _ = self.graph.connect_wire(
                (cid, OutPort::Out),
                (nid, InPort::Param(pid)),
                WirePayload::Signal {
                    mode: CombineMode::Add,
                    amount: 0.5,
                    range: None,
                    curve: WireCurve::Linear,
                },
            );
            self.seen_targets.insert(ParamTarget::node(nid, pid));
        }
        for &sid in &self.unique_sections {
            let _ = self.graph.connect_wire(
                (sid, OutPort::Activate),
                (cid, InPort::ScoreActivate),
                WirePayload::activate_default(),
            );
        }
        self.count += 1;
        true
    }
}
