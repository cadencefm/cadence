//! Musical form section detection, loop-region pinning, and reusable `Section` /
//! `SectionInstance` deduplication for imported `.rbs` songs.

use super::model::RbsSong;
use super::RBS_STEPS_PER_BAR as STEPS_PER_BAR;
use cadence_core::material::{
    eval_value_points, Id, Item, Lane, Modulation, Node, NodeBody, PhaseMode, Placement, Section,
    SectionInstance, TransformOp, VoiceSlots, MAX_PLACEMENTS,
};
use cadence_core::mixer::{Channel, ChannelParam, ChannelRef};
use cadence_core::music::StepChange;
use cadence_core::params::ParamAddress;
use std::collections::HashMap;

/// Whether `channel` is audible during bar `bar_idx` after accounting for both static
/// `strip.gain` and any Song-Mode `ChannelParam::Gain` fade-to-0 / silence curve.
fn bar_channel_audible(
    channel: &Channel,
    bar_idx: usize,
    modulations: &[Modulation],
    nodes: &[Node],
) -> bool {
    const AUDIBLE_GAIN_THRESHOLD: f32 = 0.015;
    if channel.strip.gain <= AUDIBLE_GAIN_THRESHOLD {
        return false;
    }
    let cref = ChannelRef::Channel(channel.id);
    let Some(gain_mod) = modulations.iter().rev().find(|m| {
        m.target
            == ParamAddress::Channel {
                channel: cref,
                param: ChannelParam::Gain,
            }
    }) else {
        return true;
    };
    let Some(NodeBody::Values {
        period,
        mode,
        points,
        ..
    }) = nodes
        .iter()
        .find(|n| n.id == gain_mod.node)
        .map(|n| &n.body)
    else {
        return true;
    };
    let start = (bar_idx * STEPS_PER_BAR) as u32;
    let end = start + STEPS_PER_BAR as u32;
    (start..end).any(|step| {
        channel.strip.gain
            * eval_value_points(*period, *mode, points, f64::from(step)).unwrap_or(1.0)
            > AUDIBLE_GAIN_THRESHOLD
    })
}

/// Static repeat period of a musical node produced by the `.rbs` importer (`Notes`,
/// `Swing`, `Transpose`).
fn rbs_node_period(nodes: &[Node], id: Id) -> u64 {
    let Some(node) = nodes.iter().find(|n| n.id == id) else {
        return STEPS_PER_BAR as u64;
    };
    match &node.body {
        NodeBody::Notes { length_steps, .. } => u64::from((*length_steps).max(1)),
        NodeBody::Apply { op, main, .. } => {
            let p = rbs_node_period(nodes, *main);
            match op {
                TransformOp::Swing { .. } => {
                    if p.is_multiple_of(2) {
                        p
                    } else {
                        p * 2
                    }
                }
                _ => p,
            }
        }
        _ => STEPS_PER_BAR as u64,
    }
}

/// One section-relative clipped slice of a lane's placement inside a detected span.
#[derive(Clone, Debug, PartialEq)]
struct RelativeSlice {
    start_step: i32,
    length_steps: u32,
    node: Id,
    phase: PhaseMode,
    offset_steps: i32,
    voice: VoiceSlots,
    exceptions: Vec<StepChange>,
}

/// Content-addressed signature for a section-relative sheet item (ignoring per-item IDs)
/// so identical detected song spans deduplicate into one reusable [`Section`] definition.
#[derive(Clone, Debug, PartialEq)]
enum CanonicalItem {
    Play {
        lane: Id,
        start_step: i32,
        length_steps: u32,
        node: Id,
        phase: PhaseMode,
        offset_steps: i32,
        voice: VoiceSlots,
        exceptions: Vec<StepChange>,
    },
    Silence {
        lane: Id,
        start_step: i32,
        length_steps: u32,
    },
}

/// How a lane splits its placements between the Song sheet and Section sheets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LaneSheetMode {
    /// Single uninterrupted full-song placement kept on the Song sheet; sections omit this lane.
    FullSong,
    /// Dominant bar-locked bed on the Song sheet (`bed_node`); sections emit `Item::Silence`
    /// and/or `Item::Play` only where the lane deviates from the bed.
    DominantBed(Id),
    /// Section-owned lane (empty Song sheet); sections emit relative `Item::Play` items directly.
    SectionOwned,
}

/// Clip a lane's flat song placements into the span `[s0, s1)`, converting coordinates and
/// phases to section-relative form while preserving exact pattern time at every step.
fn slice_lane_placements(
    placements: &[Placement],
    s0: u32,
    s1: u32,
    nodes: &[Node],
) -> Vec<RelativeSlice> {
    let mut slices = Vec::new();
    for p in placements {
        if p.start_step < 0 {
            continue;
        }
        let p_start = p.start_step as u32;
        let p_end = p_start.saturating_add(p.length_steps);
        if p_end <= s0 {
            continue;
        }
        if p_start >= s1 {
            break;
        }
        let clip_start = p_start.max(s0);
        let clip_end = p_end.min(s1);
        let skip = clip_start - p_start;
        let clip_len = clip_end - clip_start;
        let trimmed = p.trimmed(skip, clip_len);
        let period = (rbs_node_period(nodes, trimmed.node) as i32).max(1);
        let (phase, offset_steps) = match trimmed.phase {
            PhaseMode::Song => {
                if (STEPS_PER_BAR as i32) % period == 0 {
                    (
                        PhaseMode::Section,
                        (trimmed.offset_steps + s0 as i32).rem_euclid(period),
                    )
                } else {
                    (PhaseMode::Song, trimmed.offset_steps)
                }
            }
            PhaseMode::Section => (PhaseMode::Section, trimmed.offset_steps.rem_euclid(period)),
            PhaseMode::Restart => (PhaseMode::Restart, trimmed.offset_steps.rem_euclid(period)),
        };
        slices.push(RelativeSlice {
            start_step: (clip_start - s0) as i32,
            length_steps: clip_len,
            node: trimmed.node,
            phase,
            offset_steps,
            voice: trimmed.voice,
            exceptions: trimmed.exceptions,
        });
    }
    slices
}

impl RbsSong {
    /// Detect musical form sections from `loop_start_bar..loop_end_bar` and real bar-by-bar
    /// arrangement transitions (active device mask changes — including `ChannelParam::Gain`
    /// fade-to-0 / silence curves — & multi-device pattern switches), lift section-varying
    /// placements into relative `Item::Play` / `Item::Silence` section items (leaving full-song
    /// and dominant-bed lanes on the Song sheet), and deduplicate identical spans into reusable
    /// [`Section`] definitions placed as [`SectionInstance`]s.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn detect_musical_sections(
        &self,
        bars: usize,
        dev_count: usize,
        bar_states: &[Vec<Option<(usize, u8)>>; 4],
        pat_non_empty: &[Vec<bool>; 4],
        channels: &[Channel],
        modulations: &[Modulation],
        nodes: &[Node],
        lanes: &mut [Lane],
        fresh: &mut dyn FnMut() -> u64,
    ) -> (Vec<Section>, Vec<SectionInstance>) {
        const MAX_RBS_SECTIONS: usize = 32;
        const MIN_SECTION_BARS: usize = 4;
        const MAX_SECTION_BARS: usize = 32;

        let mut active_mask = vec![0u8; bars];
        let mut pat_sig: Vec<[Option<(usize, u8)>; 4]> = vec![[None; 4]; bars];
        for b in 0..bars {
            let mut mask = 0u8;
            for d in 0..dev_count {
                if let Some(ch) = channels.get(d) {
                    if !bar_channel_audible(ch, b, modulations, nodes) {
                        continue;
                    }
                } else if !self.mixer.channels[d].enabled {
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

        let loop_region = if self.loop_on
            && self.loop_start_bar < self.loop_end_bar
            && (self.loop_start_bar as usize) < bars
        {
            let ls = self.loop_start_bar as usize;
            let le = (self.loop_end_bar as usize).min(bars);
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

        // 1. Collapse 1–3 bar micro-blips unless both endpoints are pinned (start/end/loop).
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

        // 2. Cap total span count at `<= 32` by dropping lowest-priority removable boundaries.
        while bounds.len().saturating_sub(1) > MAX_RBS_SECTIONS {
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
                if best.is_none_or(|(_, best_key)| key < best_key) {
                    best = Some((i, key));
                }
            }
            let Some((remove_idx, _)) = best else {
                break;
            };
            bounds.remove(remove_idx);
        }

        // 3. Subdivide any span longer than 32 bars cleanly on phrase grid boundaries.
        while bounds.len().saturating_sub(1) < MAX_RBS_SECTIONS {
            let Some((long_idx, long_len)) = (0..bounds.len().saturating_sub(1))
                .map(|i| (i, bounds[i + 1].bar - bounds[i].bar))
                .max_by_key(|&(_, len)| len)
            else {
                break;
            };
            if long_len <= MAX_SECTION_BARS {
                break;
            }
            let left = bounds[long_idx].bar;
            let right = bounds[long_idx + 1].bar;
            let mid = (left + right) / 2;
            let lo = left + MIN_SECTION_BARS;
            let hi = right - MIN_SECTION_BARS;
            let split = [16usize, 8, 4, 1]
                .into_iter()
                .find_map(|grid| {
                    (lo..=hi).filter(|&b| b % grid == 0).min_by_key(|&b| {
                        (b.abs_diff(mid), usize::from(pat_sig[b] == pat_sig[b - 1]))
                    })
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

        // 4. Compute per-span musical instrumentation stats.
        struct SpanStats {
            start: usize,
            end: usize,
            has_synths: bool,
            has_drums: bool,
            avg_devs: f32,
        }

        let span_count = bounds.len().saturating_sub(1);
        let mut stats = Vec::with_capacity(span_count);
        for i in 0..span_count {
            let start = bounds[i].bar;
            let end = bounds[i + 1].bar;
            let len = (end - start).max(1);
            let synths_bars = (start..end)
                .filter(|&b| (active_mask[b] & 0x03) != 0)
                .count();
            let drums_bars = (start..end)
                .filter(|&b| (active_mask[b] & 0x0C) != 0)
                .count();
            let total_devs: usize = (start..end)
                .map(|b| active_mask[b].count_ones() as usize)
                .sum();
            stats.push(SpanStats {
                start,
                end,
                has_synths: synths_bars * 2 >= len || (synths_bars > 0 && drums_bars == 0),
                has_drums: drums_bars * 2 >= len || (drums_bars > 0 && synths_bars == 0),
                avg_devs: total_devs as f32 / len as f32,
            });
        }

        // 5. Partition lane placements cleanly across Song sheet (full-song & dominant-bed lanes)
        //    vs Section sheets (relative `Item::Play` / `Item::Silence`), then deduplicate
        //    identical spans into reusable `Section` definitions.
        let total_steps = (bars * STEPS_PER_BAR) as u32;
        let use_section_sheets = span_count >= 2 && !lanes.is_empty();

        // Pre-slice every lane's placements across every detected span.
        let per_lane_slices: Vec<Vec<Vec<RelativeSlice>>> = if use_section_sheets {
            lanes
                .iter()
                .map(|lane| {
                    stats
                        .iter()
                        .map(|st| {
                            let s0 = (st.start * STEPS_PER_BAR) as u32;
                            let s1 = (st.end * STEPS_PER_BAR) as u32;
                            slice_lane_placements(&lane.placements, s0, s1, nodes)
                        })
                        .collect()
                })
                .collect()
        } else {
            Vec::new()
        };

        let lane_modes: Vec<LaneSheetMode> = if use_section_sheets {
            lanes
                .iter()
                .enumerate()
                .map(|(idx, lane)| {
                    if lane.placements.len() == 1 {
                        let p = &lane.placements[0];
                        if p.start_step == 0
                            && p.length_steps == total_steps
                            && p.exceptions.is_empty()
                        {
                            return LaneSheetMode::FullSong;
                        }
                    }
                    // Check for a strict-majority bar-locked Song bed node across spans.
                    let mut counts: HashMap<Id, usize> = HashMap::new();
                    for (span_idx, st) in stats.iter().enumerate() {
                        let span_len = ((st.end - st.start) * STEPS_PER_BAR) as u32;
                        let slices = &per_lane_slices[idx][span_idx];
                        if slices.len() == 1 {
                            let sl = &slices[0];
                            let period = rbs_node_period(nodes, sl.node);
                            if sl.start_step == 0
                                && sl.length_steps == span_len
                                && sl.phase == PhaseMode::Section
                                && sl.offset_steps == 0
                                && sl.voice.is_empty()
                                && sl.exceptions.is_empty()
                                && (STEPS_PER_BAR as u64).is_multiple_of(period)
                            {
                                *counts.entry(sl.node).or_insert(0) += 1;
                            }
                        }
                    }
                    if let Some((bed_node, count)) = counts
                        .into_iter()
                        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                    {
                        if count >= 2 && count * 2 > span_count {
                            return LaneSheetMode::DominantBed(bed_node);
                        }
                    }
                    LaneSheetMode::SectionOwned
                })
                .collect()
        } else {
            Vec::new()
        };

        // Build each span's canonical relative sheet items.
        let mut span_items: Vec<Vec<CanonicalItem>> = (0..span_count).map(|_| Vec::new()).collect();
        if use_section_sheets {
            for (span_idx, st) in stats.iter().enumerate() {
                let span_len = ((st.end - st.start) * STEPS_PER_BAR) as u32;
                let items = &mut span_items[span_idx];
                for (lane_idx, lane) in lanes.iter().enumerate() {
                    let slices = &per_lane_slices[lane_idx][span_idx];
                    match lane_modes[lane_idx] {
                        LaneSheetMode::FullSong => {}
                        LaneSheetMode::SectionOwned => {
                            for sl in slices {
                                items.push(CanonicalItem::Play {
                                    lane: lane.id,
                                    start_step: sl.start_step,
                                    length_steps: sl.length_steps,
                                    node: sl.node,
                                    phase: sl.phase,
                                    offset_steps: sl.offset_steps,
                                    voice: sl.voice,
                                    exceptions: sl.exceptions.clone(),
                                });
                            }
                        }
                        LaneSheetMode::DominantBed(bed_node) => {
                            let mut cursor = 0u32;
                            for sl in slices {
                                let sl_start = sl.start_step as u32;
                                if sl_start > cursor {
                                    items.push(CanonicalItem::Silence {
                                        lane: lane.id,
                                        start_step: cursor as i32,
                                        length_steps: sl_start - cursor,
                                    });
                                }
                                let matches_bed = sl.node == bed_node
                                    && sl.phase == PhaseMode::Section
                                    && sl.offset_steps == 0
                                    && sl.voice.is_empty()
                                    && sl.exceptions.is_empty();
                                if !matches_bed {
                                    items.push(CanonicalItem::Play {
                                        lane: lane.id,
                                        start_step: sl.start_step,
                                        length_steps: sl.length_steps,
                                        node: sl.node,
                                        phase: sl.phase,
                                        offset_steps: sl.offset_steps,
                                        voice: sl.voice,
                                        exceptions: sl.exceptions.clone(),
                                    });
                                }
                                cursor = sl_start + sl.length_steps;
                            }
                            if cursor < span_len {
                                items.push(CanonicalItem::Silence {
                                    lane: lane.id,
                                    start_step: cursor as i32,
                                    length_steps: span_len - cursor,
                                });
                            }
                        }
                    }
                }
            }
        }

        // Deduplicate identical spans into reusable `Section` definitions.
        struct UniqueSectionDef {
            length_steps: u32,
            items: Vec<CanonicalItem>,
            audible_masks: Vec<u8>,
            occurrences: Vec<usize>,
        }

        let mut unique_defs: Vec<UniqueSectionDef> = Vec::with_capacity(span_count);
        let mut span_to_def: Vec<usize> = Vec::with_capacity(span_count);
        for (span_idx, st) in stats.iter().enumerate() {
            let length_steps = ((st.end - st.start) * STEPS_PER_BAR) as u32;
            let audible_masks = active_mask[st.start..st.end].to_vec();
            let items = &span_items[span_idx];
            if let Some(def_idx) = unique_defs.iter().position(|def| {
                def.length_steps == length_steps
                    && def.items == *items
                    && def.audible_masks == audible_masks
            }) {
                unique_defs[def_idx].occurrences.push(span_idx);
                span_to_def.push(def_idx);
            } else {
                let def_idx = unique_defs.len();
                unique_defs.push(UniqueSectionDef {
                    length_steps,
                    items: items.clone(),
                    audible_masks,
                    occurrences: vec![span_idx],
                });
                span_to_def.push(def_idx);
            }
        }

        // Guard against exceeding `MAX_PLACEMENTS` on pathological fragmented arrangements:
        // only commit lifted section items if Song + Section placements stay within bounds.
        let lifted_song_count: usize = if use_section_sheets {
            lane_modes
                .iter()
                .filter(|m| matches!(m, LaneSheetMode::FullSong | LaneSheetMode::DominantBed(_)))
                .count()
        } else {
            lanes.iter().map(|l| l.placements.len()).sum()
        };
        let lifted_section_items: usize = unique_defs.iter().map(|d| d.items.len()).sum();
        let commit_section_items =
            use_section_sheets && lifted_song_count + lifted_section_items <= MAX_PLACEMENTS;

        if commit_section_items {
            for (lane_idx, lane) in lanes.iter_mut().enumerate() {
                match lane_modes[lane_idx] {
                    LaneSheetMode::FullSong => {}
                    LaneSheetMode::DominantBed(bed_node) => {
                        lane.placements.clear();
                        lane.placements
                            .push(Placement::new(fresh(), bed_node, 0, total_steps));
                    }
                    LaneSheetMode::SectionOwned => {
                        lane.placements.clear();
                    }
                }
            }
        }

        // 6. Assign descriptive, unique musical labels to each deduplicated Section definition.
        let song_has_drums = active_mask.iter().any(|&m| (m & 0x0C) != 0);
        let song_max_devs = stats.iter().map(|s| s.avg_devs).fold(0.0_f32, f32::max);
        let explicit_subloop = loop_region.filter(|&(ls, le)| ls > 0 || le < bars);

        let mut base_labels: Vec<&'static str> = Vec::with_capacity(unique_defs.len());
        for def in &unique_defs {
            let label = if def.occurrences.len() == 1 {
                let idx = def.occurrences[0];
                let st = &stats[idx];
                let prev = idx.checked_sub(1).map(|p| &stats[p]);
                if idx == 0 {
                    "Intro"
                } else if explicit_subloop == Some((st.start, st.end)) {
                    "Loop"
                } else if idx + 1 == stats.len()
                    && stats.len() >= 3
                    && ((!st.has_drums && song_has_drums)
                        || st.avg_devs + 0.25 < song_max_devs
                        || prev.is_some_and(|p| st.avg_devs + 0.25 < p.avg_devs))
                {
                    "Outro"
                } else if !st.has_drums
                    && ((song_has_drums && prev.is_some_and(|p| p.has_drums)) || !st.has_synths)
                {
                    "Break"
                } else if st.has_drums && prev.is_some_and(|p| !p.has_drums) && st.has_synths {
                    "Drop"
                } else if st.has_drums && !st.has_synths {
                    "Drums"
                } else if st.has_synths && !st.has_drums {
                    "Acid"
                } else {
                    "Main"
                }
            } else {
                let first_idx = def.occurrences[0];
                let st = &stats[first_idx];
                let matches_subloop = def
                    .occurrences
                    .iter()
                    .any(|&idx| explicit_subloop == Some((stats[idx].start, stats[idx].end)));
                let follows_no_drums = def
                    .occurrences
                    .iter()
                    .any(|&idx| idx > 0 && !stats[idx - 1].has_drums);
                if matches_subloop {
                    "Loop"
                } else if !st.has_drums && !st.has_synths {
                    "Break"
                } else if !st.has_drums && st.has_synths {
                    if first_idx > 0 && song_has_drums {
                        "Break"
                    } else {
                        "Acid"
                    }
                } else if st.has_drums && !st.has_synths {
                    "Drums"
                } else if follows_no_drums {
                    "Drop"
                } else {
                    "Main"
                }
            };
            base_labels.push(label);
        }

        let mut total_counts: HashMap<&'static str, usize> = HashMap::new();
        for &lbl in &base_labels {
            *total_counts.entry(lbl).or_insert(0) += 1;
        }
        let mut seen_counts: HashMap<&'static str, usize> = HashMap::new();

        let mut sections = Vec::with_capacity(unique_defs.len());
        for (def, lbl) in unique_defs.into_iter().zip(base_labels) {
            let count = total_counts[lbl];
            let name = if count <= 1 {
                lbl.to_string()
            } else {
                let n = seen_counts.entry(lbl).or_insert(0);
                *n += 1;
                format!("{lbl} {n}")
            };
            let mut section = Section::new(fresh(), name, def.length_steps);
            if commit_section_items {
                section.items = def
                    .items
                    .into_iter()
                    .map(|item| match item {
                        CanonicalItem::Play {
                            lane,
                            start_step,
                            length_steps,
                            node,
                            phase,
                            offset_steps,
                            voice,
                            exceptions,
                        } => {
                            let mut pl =
                                Placement::in_section(fresh(), node, start_step, length_steps);
                            pl.phase = phase;
                            pl.offset_steps = offset_steps;
                            pl.voice = voice;
                            pl.exceptions = exceptions;
                            Item::Play {
                                lane,
                                placement: pl,
                            }
                        }
                        CanonicalItem::Silence {
                            lane,
                            start_step,
                            length_steps,
                        } => Item::Silence {
                            id: fresh(),
                            lane,
                            start_step,
                            length_steps,
                        },
                    })
                    .collect();
            }
            sections.push(section);
        }

        let mut instances = Vec::with_capacity(span_count);
        for (span_idx, st) in stats.iter().enumerate() {
            let section_id = sections[span_to_def[span_idx]].id;
            instances.push(SectionInstance::new(
                fresh(),
                section_id,
                (st.start * STEPS_PER_BAR) as u32,
            ));
        }
        (sections, instances)
    }
}
