//! Musical form section boundary detection, reusable `NodeBody::Section` deduplication,
//! and `ScoreEdge` (`Next`, `LoopBack`, `VoltaPass`) roadmap assembly.

mod segments;

pub(super) use segments::DiscreteVariantQuantizer;

use super::automation::{series_val, FxTimelines};
use super::calibration::{bank_slot_label, rbs_channel_gain_scale, rbs_level};
use super::drums::Tr808SelectorMode;
use super::model::RbsSong;
use super::patterns::{
    alloc_unique_node_name, drum_pattern_non_empty, tb303_pattern_non_empty, DevicePatternCatalog,
    MaterializedChain,
};
use super::RBS_STEPS_PER_BAR as STEPS_PER_BAR;
use anyhow::Result;
use cadence_core::graph::{
    InPort, NodeBody, NodeId, OutPort, ParamTarget, ProjectGraph, ScoreEdge, SectionDelta,
    SectionSpec, TransformOp, WirePayload,
};
use segments::{DeviceSegmentPlan, DrumTimelineInputs, SegmentState, SpanSliceRange};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Detected bar span `[start_bar, end_bar)` (`1 <= end_bar - start_bar <= 32`) mapped onto a
/// deduplicated `NodeBody::Section` node.
#[derive(Clone, Copy, Debug)]
pub(super) struct ArrangedSpan {
    pub start_bar: usize,
    pub end_bar: usize,
    pub section_id: NodeId,
}

fn bar_channel_audible(fx: &FxTimelines, ch: usize, bar_idx: usize) -> bool {
    const AUDIBLE_GAIN_THRESHOLD: f32 = 0.015;
    let scale = rbs_channel_gain_scale(ch);
    let start = (bar_idx * STEPS_PER_BAR) as u32;
    let end = start + STEPS_PER_BAR as u32;
    (start..end).any(|s| {
        let en = series_val(&fx.ch_en_series[ch], s, fx.ch_init_en[ch]) != 0;
        if !en {
            return false;
        }
        let lvl = series_val(&fx.ch_lvl_series[ch], s, fx.ch_init_lvl[ch]);
        rbs_level(lvl) * scale > AUDIBLE_GAIN_THRESHOLD
    })
}

fn detect_section_bounds(
    song: &RbsSong,
    bars: usize,
    dev_count: usize,
    fx: &FxTimelines,
    bar_states: &[Vec<Option<(usize, u8)>>; 4],
    pat_non_empty: &[Vec<bool>; 4],
) -> (Vec<(usize, usize)>, Vec<u8>) {
    const MAX_RBS_SECTIONS: usize = 32;
    const MIN_SECTION_BARS: usize = 4;
    const MAX_SECTION_BARS: usize = 32;

    let mut active_mask = vec![0u8; bars];
    let mut pat_sig: Vec<[Option<(usize, u8)>; 4]> = vec![[None; 4]; bars];
    for b in 0..bars {
        let mut mask = 0u8;
        for d in 0..dev_count {
            if !bar_channel_audible(fx, d, b) {
                continue;
            }
            if let Some((p_idx, var)) = bar_states[d].get(b).copied().flatten() {
                if pat_non_empty[d].get(p_idx).copied().unwrap_or(false) {
                    mask |= 1 << d;
                    pat_sig[b][d] = Some((p_idx, var));
                }
            }
        }
        active_mask[b] = mask;
    }

    let loop_region = if song.loop_on
        && song.loop_start_bar < song.loop_end_bar
        && (song.loop_start_bar as usize) < bars
    {
        let ls = song.loop_start_bar as usize;
        let le = (song.loop_end_bar as usize).min(bars);
        (ls < le).then_some((ls, le))
    } else {
        None
    };

    #[derive(Clone, Copy)]
    struct Boundary {
        bar: usize,
        priority: u32,
        pinned: bool,
    }

    let mut bounds = Vec::with_capacity(64);
    bounds.push(Boundary {
        bar: 0,
        priority: u32::MAX,
        pinned: true,
    });

    for b in 1..bars {
        let is_loop_edge = loop_region.is_some_and(|(ls, le)| b == ls || b == le);
        let prev_mask = active_mask[b - 1];
        let cur_mask = active_mask[b];
        let mask_changed = cur_mask != prev_mask;
        let switches = (0..4)
            .filter(|&d| pat_sig[b][d] != pat_sig[b - 1][d])
            .count();

        if is_loop_edge || mask_changed || switches >= 2 {
            let prev_drums = (prev_mask & 0x0C) != 0;
            let cur_drums = (cur_mask & 0x0C) != 0;
            let grid_bonus = if b % 16 == 0 {
                8
            } else if b % 8 == 0 {
                5
            } else if b % 4 == 0 {
                3
            } else {
                0
            };
            let mut priority = grid_bonus;
            if is_loop_edge {
                priority += 100;
            }
            if cur_drums != prev_drums {
                priority += 40;
            } else if mask_changed {
                priority += 25;
            } else {
                priority += 10 + (switches as u32) * 3;
            }
            bounds.push(Boundary {
                bar: b,
                priority,
                pinned: is_loop_edge,
            });
        }
    }
    bounds.push(Boundary {
        bar: bars,
        priority: u32::MAX,
        pinned: true,
    });

    // 1. Collapse 1–3 bar micro-blips unless both endpoints are pinned.
    loop {
        let mut best_gap: Option<(usize, usize)> = None;
        for i in 0..bounds.len().saturating_sub(1) {
            let gap = bounds[i + 1].bar - bounds[i].bar;
            if gap < MIN_SECTION_BARS
                && (!bounds[i].pinned || !bounds[i + 1].pinned)
                && best_gap.is_none_or(|(_, g)| gap < g)
            {
                best_gap = Some((i, gap));
            }
        }
        let Some((i, _)) = best_gap else {
            break;
        };
        let remove_idx = if bounds[i].pinned {
            i + 1
        } else if bounds[i + 1].pinned || bounds[i].priority <= bounds[i + 1].priority {
            i
        } else {
            i + 1
        };
        bounds.remove(remove_idx);
    }

    // 2. Cap span count cleanly.
    let max_spans = MAX_RBS_SECTIONS.max(bars.div_ceil(MAX_SECTION_BARS));
    while bounds.len().saturating_sub(1) > max_spans {
        let mut best: Option<(usize, (u8, u32, usize))> = None;
        for i in 1..bounds.len() - 1 {
            if bounds[i].pinned {
                continue;
            }
            let merged_len = bounds[i + 1].bar - bounds[i - 1].bar;
            let key = (
                u8::from(merged_len > MAX_SECTION_BARS),
                bounds[i].priority,
                merged_len,
            );
            if best.is_none_or(|(_, bk)| key < bk) {
                best = Some((i, key));
            }
        }
        let Some((remove_idx, _)) = best else {
            break;
        };
        bounds.remove(remove_idx);
    }

    // 3. Hard-enforce `span_bars <= 32` (`<= 512` 16th steps = `MAX_STEPS_PER_PATTERN`) on EVERY span!
    while let Some((long_idx, long_len)) = (0..bounds.len().saturating_sub(1))
        .map(|i| (i, bounds[i + 1].bar - bounds[i].bar))
        .max_by_key(|&(_, len)| len)
    {
        if long_len <= MAX_SECTION_BARS {
            break;
        }
        let left = bounds[long_idx].bar;
        let right = bounds[long_idx + 1].bar;
        let mid = (left + right) / 2;
        let margin = MIN_SECTION_BARS.min(long_len / 2);
        let lo = left + margin;
        let hi = right - margin;
        let split = [16usize, 8, 4, 1]
            .into_iter()
            .find_map(|grid| {
                (lo..=hi)
                    .filter(|&b| b % grid == 0)
                    .min_by_key(|&b| (b.abs_diff(mid), usize::from(pat_sig[b] == pat_sig[b - 1])))
            })
            .unwrap_or(mid);
        bounds.insert(
            long_idx + 1,
            Boundary {
                bar: split,
                priority: 1,
                pinned: false,
            },
        );
    }

    let spans = bounds.windows(2).map(|w| (w[0].bar, w[1].bar)).collect();
    (spans, active_mask)
}

impl RbsSong {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_sections_and_patterns(
        &self,
        graph: &mut ProjectGraph,
        used_names: &mut HashSet<String>,
        bars: usize,
        total_steps: u32,
        song_bpm: f64,
        swing_amount: f32,
        dev_count: usize,
        prefixes: &[&str; 4],
        fx: &FxTimelines,
        sel_modes_808: [Tr808SelectorMode; 5],
        sel_series_808: &[BTreeMap<u32, u8>; 5],
        accent_series_808: &BTreeMap<u32, u8>,
        accent_quant_808: &DiscreteVariantQuantizer,
        accent_moves_808: bool,
        accent_series_909: &BTreeMap<u32, u8>,
        accent_quant_909: &DiscreteVariantQuantizer,
        accent_moves_909: bool,
        flam_series_909: &BTreeMap<u32, u8>,
        flam_quant_909: &DiscreteVariantQuantizer,
        flam_moves_909: bool,
        catalogs: &mut [DevicePatternCatalog],
        pcf_groove_curves: &[NodeId],
    ) -> Result<(NodeId, Vec<ArrangedSpan>, [Vec<NodeId>; 4])> {
        let drum_inputs = DrumTimelineInputs {
            sel_modes_808,
            sel_series_808,
            accent_series_808,
            accent_quant_808,
            accent_moves_808,
            accent_series_909,
            accent_quant_909,
            accent_moves_909,
            flam_series_909,
            flam_quant_909,
            flam_moves_909,
        };
        let DeviceSegmentPlan {
            dev_segments,
            bar_states,
            placed_p_idxs,
        } = self.resolve_device_segments(bars, total_steps, dev_count, fx, &drum_inputs);

        let pat_non_empty: [Vec<bool>; 4] = [
            self.tb303[0]
                .patterns
                .iter()
                .map(tb303_pattern_non_empty)
                .collect(),
            self.tb303[1]
                .patterns
                .iter()
                .map(tb303_pattern_non_empty)
                .collect(),
            self.tr808
                .patterns
                .iter()
                .map(drum_pattern_non_empty)
                .collect(),
            self.tr909
                .patterns
                .iter()
                .map(drum_pattern_non_empty)
                .collect(),
        ];
        let (spans, active_mask) =
            detect_section_bounds(self, bars, dev_count, fx, &bar_states, &pat_non_empty);

        let mut device_terminals: [Vec<NodeId>; 4] = std::array::from_fn(|_| Vec::new());
        let mut state_cache: [HashMap<SegmentState, Option<MaterializedChain>>; 4] =
            std::array::from_fn(|_| HashMap::new());
        let mut slot_variants: [HashMap<usize, usize>; 4] = std::array::from_fn(|_| HashMap::new());
        let mut span_chains: Vec<Vec<MaterializedChain>> = Vec::with_capacity(spans.len());

        for (span_idx, &(sb, eb)) in spans.iter().enumerate() {
            let s0 = (sb * STEPS_PER_BAR) as u32;
            let s1 = (eb * STEPS_PER_BAR) as u32;
            let mut active_in_span = Vec::with_capacity(dev_count);
            for dev in 0..dev_count {
                let chain_opt = if let Some(st) = self.can_use_looping_pattern_in_span(
                    dev,
                    s0,
                    s1,
                    total_steps,
                    &dev_segments[dev],
                ) {
                    if let Some(&cached) = state_cache[dev].get(&st) {
                        cached
                    } else {
                        let slot_lbl = bank_slot_label(st.p_idx);
                        let seen = slot_variants[dev].entry(st.p_idx).or_insert(0);
                        let name = if *seen == 0 {
                            format!("{} {slot_lbl}", prefixes[dev])
                        } else {
                            format!("{} {slot_lbl} v{}", prefixes[dev], *seen + 1)
                        };
                        let (len, evs, shuf) = self.build_single_pattern_spans(dev, st, song_bpm);
                        let built = catalogs[dev].materialize_placed(
                            graph,
                            used_names,
                            dev < 2,
                            &name,
                            len,
                            evs,
                            shuf,
                        )?;
                        if built.is_some() {
                            *seen += 1;
                        }
                        state_cache[dev].insert(st, built);
                        built
                    }
                } else {
                    let range = SpanSliceRange {
                        s0,
                        s1,
                        total_steps,
                        swing_amount,
                        song_bpm,
                    };
                    let (len, evs, shuf) = self.render_span_slice(dev, range, &dev_segments[dev]);
                    let name = format!("{} S{}", prefixes[dev], span_idx + 1);
                    catalogs[dev].materialize_placed(
                        graph,
                        used_names,
                        dev < 2,
                        &name,
                        len,
                        evs,
                        shuf,
                    )?
                };
                if let Some(ch) = chain_opt {
                    device_terminals[dev].push(ch.terminal_events_id);
                    active_in_span.push(ch);
                }
            }
            span_chains.push(active_in_span);
        }

        // Pass 2: Materialize remaining non-empty authored bank slots (`A1..D8`) into the graph.
        for dev in 0..dev_count {
            let bank_len = match dev {
                0 => self.tb303[0].patterns.len(),
                1 => self.tb303[1].patterns.len(),
                2 => self.tr808.patterns.len(),
                _ => self.tr909.patterns.len(),
            }
            .min(32);
            for (p_idx, &non_empty) in pat_non_empty[dev].iter().enumerate().take(bank_len) {
                if placed_p_idxs[dev].contains(&p_idx) || !non_empty {
                    continue;
                }
                let st = SegmentState {
                    p_idx,
                    sel_mask: 0,
                    accent: if dev == 2 {
                        fx.init_808[2]
                    } else if dev == 3 {
                        fx.init_909[2]
                    } else {
                        0
                    },
                    flam_iv: if dev == 3 { fx.init_909[29] } else { 0 },
                };
                let name = format!("{} {}", prefixes[dev], bank_slot_label(p_idx));
                let (len, evs, shuf) = self.build_single_pattern_spans(dev, st, song_bpm);
                if let Some(tid) = catalogs[dev].materialize_unplaced_bank_slot(
                    graph,
                    used_names,
                    dev < 2,
                    &name,
                    len,
                    evs,
                    shuf,
                )? {
                    let is_shared_tx = matches!(
                        graph.node(tid).map(|n| &n.body),
                        Some(NodeBody::Transform(TransformOp::Transpose { .. }))
                    );
                    if !is_shared_tx {
                        device_terminals[dev].push(tid);
                    }
                }
            }
        }

        let allow_section_dedup = total_steps <= 512;
        struct UniqueSec {
            bars: u16,
            roots: Vec<NodeId>,
            pins: Vec<(ParamTarget, u32)>,
            audible_masks: Vec<u8>,
            occurrences: Vec<usize>,
        }
        let mut unique_secs: Vec<UniqueSec> = Vec::with_capacity(spans.len());
        let mut span_to_sec_idx: Vec<usize> = Vec::with_capacity(spans.len());

        for (span_idx, &(sb, eb)) in spans.iter().enumerate() {
            let s_bars = (eb - sb) as u16;
            let mut roots: Vec<NodeId> = span_chains[span_idx]
                .iter()
                .map(|c| c.root_notes_id)
                .collect();
            roots.sort_unstable();
            roots.dedup();
            let mut pins: Vec<(ParamTarget, u32)> = span_chains[span_idx]
                .iter()
                .filter_map(|c| c.transpose_pin.map(|(t, v)| (t, v.to_bits())))
                .collect();
            pins.sort_by_key(|&(t, _)| t);
            let masks = active_mask[sb..eb].to_vec();

            if allow_section_dedup {
                if let Some(idx) = unique_secs.iter().position(|u| {
                    u.bars == s_bars
                        && u.roots == roots
                        && u.pins == pins
                        && u.audible_masks == masks
                }) {
                    unique_secs[idx].occurrences.push(span_idx);
                    span_to_sec_idx.push(idx);
                    continue;
                }
            }
            let idx = unique_secs.len();
            unique_secs.push(UniqueSec {
                bars: s_bars,
                roots,
                pins,
                audible_masks: masks,
                occurrences: vec![span_idx],
            });
            span_to_sec_idx.push(idx);
        }

        let song_has_drums = active_mask.iter().any(|&m| (m & 0x0C) != 0);
        let loop_sub = (self.loop_on
            && (self.loop_start_bar > 0 || (self.loop_end_bar as usize) < bars))
            .then_some((
                self.loop_start_bar as usize,
                (self.loop_end_bar as usize).min(bars),
            ));

        let span_stats: Vec<(bool, bool, f32)> = spans
            .iter()
            .map(|&(sb, eb)| {
                let len = (eb - sb).max(1);
                let syn = (sb..eb).filter(|&b| (active_mask[b] & 0x03) != 0).count();
                let drm = (sb..eb).filter(|&b| (active_mask[b] & 0x0C) != 0).count();
                let tot: usize = (sb..eb).map(|b| active_mask[b].count_ones() as usize).sum();
                (
                    syn * 2 >= len || (syn > 0 && drm == 0),
                    drm * 2 >= len || (drm > 0 && syn == 0),
                    tot as f32 / len as f32,
                )
            })
            .collect();
        let max_devs = span_stats.iter().map(|s| s.2).fold(0.0_f32, f32::max);

        let base_labels: Vec<&'static str> = unique_secs
            .iter()
            .map(|u| {
                let first = u.occurrences[0];
                let (has_syn, has_drm, avg) = span_stats[first];
                let matches_loop = u.occurrences.iter().any(|&i| loop_sub == Some(spans[i]));
                if u.occurrences.len() == 1 && first == 0 && spans.len() > 1 {
                    "Intro"
                } else if matches_loop {
                    "Loop"
                } else if u.occurrences.len() == 1
                    && first + 1 == spans.len()
                    && spans.len() >= 3
                    && ((!has_drm && song_has_drums) || avg + 0.25 < max_devs)
                {
                    "Outro"
                } else if !has_drm && (song_has_drums || !has_syn) {
                    "Break"
                } else if has_drm
                    && has_syn
                    && u.occurrences.iter().any(|&i| i > 0 && !span_stats[i - 1].1)
                {
                    "Drop"
                } else if has_drm && !has_syn {
                    "Drums"
                } else if has_syn && !has_drm {
                    "Acid"
                } else {
                    "Main"
                }
            })
            .collect();

        let mut lbl_totals: HashMap<&'static str, usize> = HashMap::new();
        for &l in &base_labels {
            *lbl_totals.entry(l).or_insert(0) += 1;
        }
        let mut lbl_seen: HashMap<&'static str, usize> = HashMap::new();

        let mut sec_ids = Vec::with_capacity(unique_secs.len());
        for (u, lbl) in unique_secs.iter().zip(&base_labels) {
            let name = if lbl_totals[lbl] <= 1 {
                (*lbl).to_string()
            } else {
                let n = lbl_seen.entry(lbl).or_insert(0);
                *n += 1;
                format!("{lbl} {n}")
            };
            let deltas: Vec<SectionDelta> = u
                .pins
                .iter()
                .map(|&(target, bits)| SectionDelta::pin(target, f32::from_bits(bits)))
                .collect();
            let sid = graph.insert_node(
                alloc_unique_node_name(used_names, &name),
                NodeBody::Section(SectionSpec {
                    bars: u.bars,
                    bpm: None,
                    time_signature: None,
                    scale: None,
                    swing: None,
                    base_section: None,
                    deltas,
                }),
            )?;
            for &root_nid in &u.roots {
                graph.connect_wire(
                    (sid, OutPort::Activate),
                    (root_nid, InPort::ScoreActivate),
                    WirePayload::Activate,
                )?;
            }
            for &gcid in pcf_groove_curves {
                graph.connect_wire(
                    (sid, OutPort::Activate),
                    (gcid, InPort::ScoreActivate),
                    WirePayload::Activate,
                )?;
            }
            sec_ids.push(sid);
        }

        for (u_idx, u) in unique_secs.iter().enumerate() {
            let sid = sec_ids[u_idx];
            let occ = &u.occurrences;
            let is_contiguous = occ.windows(2).all(|w| w[1] == w[0] + 1);
            if is_contiguous {
                let repeats = occ.len().saturating_sub(1);
                if repeats > 0 {
                    graph.connect_wire(
                        (sid, OutPort::Out),
                        (sid, InPort::ScoreIn),
                        WirePayload::Score(ScoreEdge::loop_back(repeats.min(64) as u8)),
                    )?;
                }
                let last_occ = *occ.last().unwrap_or(&0);
                if last_occ + 1 < spans.len() {
                    let next_sid = sec_ids[span_to_sec_idx[last_occ + 1]];
                    graph.connect_wire(
                        (sid, OutPort::Out),
                        (next_sid, InPort::ScoreIn),
                        WirePayload::Score(ScoreEdge::next()),
                    )?;
                }
            } else {
                for (visit_idx, &span_idx) in occ.iter().enumerate() {
                    if span_idx + 1 < spans.len() {
                        let next_sid = sec_ids[span_to_sec_idx[span_idx + 1]];
                        let pass = (visit_idx + 1).min(32) as u8;
                        graph.connect_wire(
                            (sid, OutPort::Out),
                            (next_sid, InPort::ScoreIn),
                            WirePayload::Score(ScoreEdge::volta(pass)),
                        )?;
                    }
                }
            }
        }

        let arranged: Vec<ArrangedSpan> = spans
            .into_iter()
            .enumerate()
            .map(|(i, (start_bar, end_bar))| ArrangedSpan {
                start_bar,
                end_bar,
                section_id: sec_ids[span_to_sec_idx[i]],
            })
            .collect();
        let start_section = arranged.first().map(|a| a.section_id).unwrap_or(sec_ids[0]);
        Ok((start_section, arranged, device_terminals))
    }
}
