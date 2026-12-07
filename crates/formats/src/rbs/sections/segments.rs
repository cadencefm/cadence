//! Event-driven device segment coalescing, polyrhythmic phase anchors, and span slice rendering.

use super::super::automation::{series_val, FxTimelines};
use super::super::controls::{DEV_CTRL_ENABLE, DEV_CTRL_PATTERN, TR808_SELECTOR_SPECS};
use super::super::drums::Tr808SelectorMode;
use super::super::model::RbsSong;
use super::super::patterns::{
    drum_pattern_has_accent, drum_pattern_to_spans, tb303_pattern_to_spans, tb303_step_to_span,
    tile_single_cycle_to_bar, Tb303NextStep,
};
use super::super::RBS_STEPS_PER_BAR as STEPS_PER_BAR;
use cadence_core::graph::{NoteSpan, TICKS_PER_STEP};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::rbs) struct SegmentState {
    pub p_idx: usize,
    pub sel_mask: u8,
    pub accent: u8,
    pub flam_iv: u8,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ResolvedSegment {
    pub start_step: u32,
    pub end_step: u32,
    pub state: Option<SegmentState>,
    pub anchor_step: u32,
}

impl ResolvedSegment {
    #[inline]
    pub(super) fn pat_time_at(self, song_step: u32) -> u32 {
        song_step.saturating_sub(self.anchor_step)
    }
}

/// Quantize varying discrete drum parameters (Global Accent / 909 Flam Interval) into `<= 9` buckets.
pub(in crate::rbs) struct DiscreteVariantQuantizer {
    exact: bool,
    preserve_zero: bool,
}

impl DiscreteVariantQuantizer {
    pub(in crate::rbs) fn from_series(series: &BTreeMap<u32, u8>, preserve_zero: bool) -> Self {
        let distinct: HashSet<u8> = series.values().copied().collect();
        Self {
            exact: distinct.len() <= 8,
            preserve_zero,
        }
    }

    pub(in crate::rbs) fn quantize(&self, raw: u8) -> u8 {
        let v = raw.min(127);
        if self.exact || (self.preserve_zero && v == 0) {
            return v;
        }
        if self.preserve_zero {
            (((v - 1) / 16 + 1) * 16).min(127)
        } else {
            ((v / 16) * 16 + 8).min(127)
        }
    }
}

pub(super) struct DrumTimelineInputs<'a> {
    pub sel_modes_808: [Tr808SelectorMode; 5],
    pub sel_series_808: &'a [BTreeMap<u32, u8>; 5],
    pub accent_series_808: &'a BTreeMap<u32, u8>,
    pub accent_quant_808: &'a DiscreteVariantQuantizer,
    pub accent_moves_808: bool,
    pub accent_series_909: &'a BTreeMap<u32, u8>,
    pub accent_quant_909: &'a DiscreteVariantQuantizer,
    pub accent_moves_909: bool,
    pub flam_series_909: &'a BTreeMap<u32, u8>,
    pub flam_quant_909: &'a DiscreteVariantQuantizer,
    pub flam_moves_909: bool,
}

#[derive(Clone, Copy)]
pub(super) struct SpanSliceRange {
    pub s0: u32,
    pub s1: u32,
    pub total_steps: u32,
    pub swing_amount: f32,
    pub song_bpm: f64,
}

pub(super) struct DeviceSegmentPlan {
    pub dev_segments: [Vec<ResolvedSegment>; 4],
    pub bar_states: [Vec<Option<(usize, u8)>>; 4],
    pub placed_p_idxs: [HashSet<usize>; 4],
}

impl RbsSong {
    pub(super) fn device_pattern_len(&self, dev: usize, p_idx: usize) -> usize {
        match dev {
            0 | 1 => self.tb303[dev]
                .patterns
                .get(p_idx)
                .map_or(16, |p| usize::from(p.length.clamp(1, 16))),
            2 => self
                .tr808
                .patterns
                .get(p_idx)
                .map_or(16, |p| usize::from(p.length.clamp(1, 16))),
            _ => self
                .tr909
                .patterns
                .get(p_idx)
                .map_or(16, |p| usize::from(p.length.clamp(1, 16))),
        }
    }

    pub(super) fn device_pattern_shuffle(&self, dev: usize, p_idx: usize) -> bool {
        match dev {
            0 | 1 => self.tb303[dev]
                .patterns
                .get(p_idx)
                .is_some_and(|p| p.shuffle),
            2 => self.tr808.patterns.get(p_idx).is_some_and(|p| p.shuffle),
            _ => self.tr909.patterns.get(p_idx).is_some_and(|p| p.shuffle),
        }
    }

    pub(in crate::rbs) fn build_single_pattern_spans(
        &self,
        dev: usize,
        state: SegmentState,
        song_bpm: f64,
    ) -> (u16, Vec<NoteSpan>, bool) {
        match dev {
            0 | 1 => {
                let Some(pat) = self.tb303[dev].patterns.get(state.p_idx) else {
                    return (1, Vec::new(), false);
                };
                let (len, evs) = tb303_pattern_to_spans(pat);
                (1, tile_single_cycle_to_bar(len, evs), pat.shuffle)
            }
            2 => {
                let Some(pat) = self.tr808.patterns.get(state.p_idx) else {
                    return (1, Vec::new(), false);
                };
                let (len, evs) =
                    drum_pattern_to_spans(pat, false, state.sel_mask, state.accent, 0, song_bpm);
                (1, tile_single_cycle_to_bar(len, evs), pat.shuffle)
            }
            _ => {
                let Some(pat) = self.tr909.patterns.get(state.p_idx) else {
                    return (1, Vec::new(), false);
                };
                let (len, evs) =
                    drum_pattern_to_spans(pat, true, 0, state.accent, state.flam_iv, song_bpm);
                (1, tile_single_cycle_to_bar(len, evs), pat.shuffle)
            }
        }
    }

    pub(super) fn resolve_device_segments(
        &self,
        bars: usize,
        total_steps: u32,
        dev_count: usize,
        fx: &FxTimelines,
        drums: &DrumTimelineInputs<'_>,
    ) -> DeviceSegmentPlan {
        let init_enables = [
            fx.init_303[0][0] != 0,
            fx.init_303[1][0] != 0,
            fx.init_808[0] != 0,
            fx.init_909[0] != 0,
        ];
        let init_pats = [
            fx.init_303[0][1].min(31) as usize,
            fx.init_303[1][1].min(31) as usize,
            fx.init_808[1].min(31) as usize,
            fx.init_909[1].min(31) as usize,
        ];

        let mut dev_segments: [Vec<ResolvedSegment>; 4] = std::array::from_fn(|_| Vec::new());
        let mut bar_states: [Vec<Option<(usize, u8)>>; 4] = std::array::from_fn(|_| Vec::new());
        let mut placed_p_idxs: [HashSet<usize>; 4] = std::array::from_fn(|_| HashSet::new());

        for dev in 0..dev_count {
            let dev_track = 1 + dev;
            let en_series = self.ctrl_series(
                dev_track,
                DEV_CTRL_ENABLE,
                u8::from(init_enables[dev]),
                total_steps,
            );
            let pat_series = self.ctrl_series(
                dev_track,
                DEV_CTRL_PATTERN,
                init_pats[dev] as u8,
                total_steps,
            );
            let mut boundaries = vec![0, total_steps];
            boundaries.extend(en_series.keys().copied().filter(|&s| s < total_steps));
            boundaries.extend(pat_series.keys().copied().filter(|&s| s < total_steps));
            if dev == 2 {
                for i in 0..5 {
                    if drums.sel_modes_808[i] == Tr808SelectorMode::Dynamic {
                        boundaries.extend(
                            drums.sel_series_808[i]
                                .keys()
                                .copied()
                                .filter(|&s| s < total_steps),
                        );
                    }
                }
                if drums.accent_moves_808 {
                    boundaries.extend(
                        drums
                            .accent_series_808
                            .keys()
                            .copied()
                            .filter(|&s| s < total_steps),
                    );
                }
            } else if dev == 3 {
                if drums.flam_moves_909 {
                    boundaries.extend(
                        drums
                            .flam_series_909
                            .keys()
                            .copied()
                            .filter(|&s| s < total_steps),
                    );
                }
                if drums.accent_moves_909 {
                    boundaries.extend(
                        drums
                            .accent_series_909
                            .keys()
                            .copied()
                            .filter(|&s| s < total_steps),
                    );
                }
            }
            boundaries.sort_unstable();
            boundaries.dedup();

            let mut coalesced: Vec<(u32, u32, Option<SegmentState>)> = Vec::new();
            for win in boundaries.windows(2) {
                let (start_step, end_step) = (win[0], win[1]);
                if start_step >= end_step {
                    continue;
                }
                let en = series_val(&en_series, start_step, u8::from(init_enables[dev])) != 0;
                let state = if !en {
                    None
                } else {
                    let p_idx =
                        series_val(&pat_series, start_step, init_pats[dev] as u8).min(31) as usize;
                    placed_p_idxs[dev].insert(p_idx);
                    Some(match dev {
                        0 | 1 => SegmentState {
                            p_idx,
                            sel_mask: 0,
                            accent: 0,
                            flam_iv: 0,
                        },
                        2 => {
                            let pat = self.tr808.patterns.get(p_idx);
                            let pat_len = pat.map_or(16, |p| usize::from(p.length.clamp(1, 16)));
                            let mut mask = 0u8;
                            if let Some(p) = pat {
                                for (i, sel) in TR808_SELECTOR_SPECS.into_iter().enumerate() {
                                    if drums.sel_modes_808[i] == Tr808SelectorMode::Dynamic
                                        && p.steps[..pat_len]
                                            .iter()
                                            .any(|row| row[sel.pattern_col] != 0)
                                        && series_val(
                                            &drums.sel_series_808[i],
                                            start_step,
                                            fx.init_808[usize::from(sel.ctrl)],
                                        ) == 0
                                    {
                                        mask |= 1 << i;
                                    }
                                }
                            }
                            let accent = if pat.is_some_and(|p| drum_pattern_has_accent(p, false)) {
                                drums.accent_quant_808.quantize(series_val(
                                    drums.accent_series_808,
                                    start_step,
                                    fx.init_808[2],
                                ))
                            } else {
                                0
                            };
                            SegmentState {
                                p_idx,
                                sel_mask: mask,
                                accent,
                                flam_iv: 0,
                            }
                        }
                        _ => {
                            let pat = self.tr909.patterns.get(p_idx);
                            let pat_len = pat.map_or(16, |p| usize::from(p.length.clamp(1, 16)));
                            let has_flam = pat.is_some_and(|p| {
                                p.steps[..pat_len]
                                    .iter()
                                    .any(|row| row[1..12].iter().any(|&v| v >= 3))
                            });
                            let flam_iv = if has_flam {
                                drums.flam_quant_909.quantize(series_val(
                                    drums.flam_series_909,
                                    start_step,
                                    fx.init_909[29],
                                ))
                            } else {
                                0
                            };
                            let accent = if pat.is_some_and(|p| drum_pattern_has_accent(p, true)) {
                                drums.accent_quant_909.quantize(series_val(
                                    drums.accent_series_909,
                                    start_step,
                                    fx.init_909[2],
                                ))
                            } else {
                                0
                            };
                            SegmentState {
                                p_idx,
                                sel_mask: 0,
                                accent,
                                flam_iv,
                            }
                        }
                    })
                };
                if let Some(last) = coalesced.last_mut() {
                    if last.2 == state {
                        last.1 = end_step;
                        continue;
                    }
                }
                coalesced.push((start_step, end_step, state));
            }

            let mut resolved = Vec::with_capacity(coalesced.len());
            let mut last_odd_p: Option<usize> = None;
            let mut odd_anchor = 0u32;
            for (start_step, end_step, state) in coalesced {
                let anchor_step = match state {
                    None => 0,
                    Some(st) => {
                        let pat_len = self.device_pattern_len(dev, st.p_idx);
                        if pat_len == STEPS_PER_BAR {
                            last_odd_p = None;
                            0
                        } else {
                            if last_odd_p != Some(st.p_idx) {
                                odd_anchor = start_step - (start_step % STEPS_PER_BAR as u32);
                                last_odd_p = Some(st.p_idx);
                            }
                            odd_anchor
                        }
                    }
                };
                resolved.push(ResolvedSegment {
                    start_step,
                    end_step,
                    state,
                    anchor_step,
                });
            }

            let mut b_state = Vec::with_capacity(bars);
            for bar in 0..bars {
                let b0 = (bar * STEPS_PER_BAR) as u32;
                let b1 = b0 + STEPS_PER_BAR as u32;
                let mut best: Option<(u32, (usize, u8))> = None;
                for seg in &resolved {
                    if seg.end_step <= b0 {
                        continue;
                    }
                    if seg.start_step >= b1 {
                        break;
                    }
                    if let Some(st) = seg.state {
                        let ov = seg.end_step.min(b1) - seg.start_step.max(b0);
                        if best.is_none_or(|(bov, _)| ov > bov) {
                            best = Some((ov, (st.p_idx, st.sel_mask)));
                        }
                    }
                }
                b_state.push(best.map(|(_, k)| k));
            }
            bar_states[dev] = b_state;
            dev_segments[dev] = resolved;
        }

        DeviceSegmentPlan {
            dev_segments,
            bar_states,
            placed_p_idxs,
        }
    }

    pub(super) fn can_use_looping_pattern_in_span(
        &self,
        dev: usize,
        s0: u32,
        s1: u32,
        total_steps: u32,
        segments: &[ResolvedSegment],
    ) -> Option<SegmentState> {
        let seg = segments
            .iter()
            .copied()
            .find(|seg| seg.start_step <= s0 && seg.end_step >= s1)?;
        let st = seg.state?;
        let pat_len = self.device_pattern_len(dev, st.p_idx) as u32;
        if !(STEPS_PER_BAR as u32).is_multiple_of(pat_len) || seg.pat_time_at(s0) % pat_len != 0 {
            return None;
        }
        if dev < 2 {
            let pat = self.tb303[dev].patterns.get(st.p_idx)?;
            let last_idx = (seg.pat_time_at(s1 - 1) % pat_len) as usize;
            let last_s = pat.steps[last_idx];
            if !last_s.rest && last_s.slide {
                let assumed = if pat.steps[(last_idx + 1) % pat_len as usize].rest {
                    Tb303NextStep::Rest
                } else {
                    Tb303NextStep::Note
                };
                let next_step = if s1 < total_steps {
                    Some(s1)
                } else if !self.song_mode || self.loop_on {
                    Some(0)
                } else {
                    None
                };
                let actual = match next_step {
                    None => Tb303NextStep::Stop,
                    Some(ns_pos) => {
                        let nseg = segments
                            .iter()
                            .find(|g| g.start_step <= ns_pos && ns_pos < g.end_step)?;
                        match nseg.state {
                            None => Tb303NextStep::Stop,
                            Some(nst) => {
                                let npat = self.tb303[dev].patterns.get(nst.p_idx)?;
                                let nlen = u32::from(npat.length.clamp(1, 16));
                                let nidx = (nseg.pat_time_at(ns_pos) % nlen) as usize;
                                if npat.steps[nidx].rest {
                                    Tb303NextStep::Rest
                                } else {
                                    Tb303NextStep::Note
                                }
                            }
                        }
                    }
                };
                if actual != assumed {
                    return None;
                }
            }
        }
        Some(st)
    }

    pub(super) fn render_span_slice(
        &self,
        dev: usize,
        range: SpanSliceRange,
        segments: &[ResolvedSegment],
    ) -> (u16, Vec<NoteSpan>, bool) {
        let SpanSliceRange {
            s0,
            s1,
            total_steps,
            swing_amount,
            song_bpm,
        } = range;
        let span_bars = ((s1 - s0) / STEPS_PER_BAR as u32).max(1) as u16;
        let max_ticks = u32::from(span_bars) * (STEPS_PER_BAR as u32) * TICKS_PER_STEP;
        let mut active_shuffles = Vec::new();
        for seg in segments {
            if seg.end_step > s0 && seg.start_step < s1 {
                if let Some(st) = seg.state {
                    active_shuffles.push(self.device_pattern_shuffle(dev, st.p_idx));
                }
            }
        }
        let uniform_shuffle = !active_shuffles.is_empty() && active_shuffles.iter().all(|&b| b);
        let mixed_shuffle = !uniform_shuffle && active_shuffles.iter().any(|&b| b);

        let seg_at = |song_step: u32| -> Option<ResolvedSegment> {
            let idx = segments.partition_point(|seg| seg.end_step <= song_step);
            segments
                .get(idx)
                .copied()
                .filter(|seg| seg.start_step <= song_step && song_step < seg.end_step)
        };

        let tb303_next_at = |next_song_step: u32| -> Tb303NextStep {
            let wrapped = if next_song_step < total_steps {
                Some(next_song_step)
            } else if !self.song_mode || self.loop_on {
                Some(0)
            } else {
                None
            };
            let Some(target_step) = wrapped else {
                return Tb303NextStep::Stop;
            };
            let Some(nseg) = seg_at(target_step) else {
                return Tb303NextStep::Stop;
            };
            let Some(nst) = nseg.state else {
                return Tb303NextStep::Stop;
            };
            let Some(npat) = self.tb303[dev].patterns.get(nst.p_idx) else {
                return Tb303NextStep::Stop;
            };
            let nlen = u32::from(npat.length.clamp(1, 16));
            let nidx = (nseg.pat_time_at(target_step) % nlen) as usize;
            if npat.steps[nidx].rest {
                Tb303NextStep::Rest
            } else {
                Tb303NextStep::Note
            }
        };

        let mut events = Vec::new();
        for song_step in s0..s1 {
            let Some(seg) = seg_at(song_step) else {
                continue;
            };
            let Some(st) = seg.state else {
                continue;
            };
            let rel_step = (song_step - s0) as u16;
            let pat_time = seg.pat_time_at(song_step);
            let pat_len = self.device_pattern_len(dev, st.p_idx) as u32;
            let pat_idx = (pat_time % pat_len) as usize;
            let bake_swing_micro = if mixed_shuffle
                && self.device_pattern_shuffle(dev, st.p_idx)
                && swing_amount > 0.01
                && pat_time % 2 == 1
            {
                (swing_amount * 100.0).round().clamp(0.0, 45.0) as i8
            } else {
                0
            };

            if dev < 2 {
                if let Some(pat) = self.tb303[dev].patterns.get(st.p_idx) {
                    let s303 = pat.steps[pat_idx];
                    let next = if !s303.rest && s303.slide {
                        tb303_next_at(song_step + 1)
                    } else {
                        Tb303NextStep::Note
                    };
                    if let Some(mut span) = tb303_step_to_span(rel_step, s303, next) {
                        if bake_swing_micro != 0 {
                            let micro = span
                                .micro_percent()
                                .saturating_add(bake_swing_micro)
                                .clamp(-45, 45);
                            span.set_micro_percent(micro, max_ticks);
                        }
                        events.push(span);
                    }
                }
            } else {
                let pat_spans = match dev {
                    2 => self.tr808.patterns.get(st.p_idx).map(|pat| {
                        drum_pattern_to_spans(pat, false, st.sel_mask, st.accent, 0, song_bpm).1
                    }),
                    _ => self.tr909.patterns.get(st.p_idx).map(|pat| {
                        drum_pattern_to_spans(pat, true, 0, st.accent, st.flam_iv, song_bpm).1
                    }),
                };
                if let Some(spans) = pat_spans {
                    for mut span in spans {
                        if usize::from(span.step_index()) == pat_idx {
                            let prev_micro = span.micro_percent();
                            span.start_tick = u32::from(rel_step) * TICKS_PER_STEP;
                            let micro = prev_micro.saturating_add(bake_swing_micro).clamp(-45, 45);
                            if micro != 0 {
                                span.set_micro_percent(micro, max_ticks);
                            }
                            events.push(span);
                        }
                    }
                }
            }
        }

        (span_bars, events, uniform_shuffle)
    }
}
