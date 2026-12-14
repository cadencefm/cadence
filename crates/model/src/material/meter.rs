//! Single point of truth for song and per-section meter / bar-boundary mapping (`BarMap`).
//!
//! Songs without section meter overrides use a zero-allocation `Uniform(TimeSignature)` fast path.
//! Songs with per-section or per-instance `ConductorSlots.time_signature` overrides partition the
//! timeline `[0, ∞)` into exact contiguous [`BarSpan`]s, starting a fresh downbeat whenever the
//! effective meter changes.

use super::Project;
use cadence_music::time::TimeSignature;

/// One bar on the song timeline with its exact step span and active meter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarSpan {
    /// Zero-based bar index (`0` = bar 1).
    pub bar: usize,
    /// Inclusive starting song step.
    pub start_step: u64,
    /// Length of this bar in 16th-note steps (`meter.steps_per_bar()` unless truncated by a
    /// mid-bar meter transition).
    pub length_steps: u32,
    /// Active meter of this bar.
    pub meter: TimeSignature,
}

impl BarSpan {
    /// Exclusive ending song step (`start_step + length_steps`).
    #[inline]
    pub fn end_step(self) -> u64 {
        self.start_step + u64::from(self.length_steps)
    }
}

/// Authoritative map between song steps (`u64`) and musical bars (`BarSpan`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BarMap {
    /// Constant meter across the entire timeline (zero allocation, `O(1)` math).
    Uniform(TimeSignature),
    /// Variable meter across sections: precomputed prefix up to `tail_start`, followed by
    /// uniform `default` bars from `tail_start` onward.
    Variable {
        default: TimeSignature,
        bars: Vec<BarSpan>,
        tail_start: u64,
    },
}

impl BarMap {
    /// Constant-meter bar map.
    pub const fn uniform(meter: TimeSignature) -> Self {
        Self::Uniform(meter)
    }

    /// Build the authoritative bar map for `project`, honoring section and instance
    /// `ConductorSlots.time_signature` overrides.
    pub fn for_project(project: &Project) -> Self {
        let default = project.time_signature;
        let has_override = project.placed_sections().any(|(inst, sec)| {
            inst.conductor
                .time_signature
                .or(sec.conductor.time_signature)
                .is_some_and(|ts| ts != default)
        });
        if !has_override {
            return Self::Uniform(default);
        }

        let mut boundaries: Vec<u64> = Vec::with_capacity(project.instances.len() * 2 + 1);
        boundaries.push(0);
        for (inst, sec) in project.placed_sections() {
            let start = u64::from(inst.start_step);
            let end = start.saturating_add(u64::from(sec.length_steps));
            boundaries.push(start);
            boundaries.push(end);
        }
        boundaries.sort_unstable();
        boundaries.dedup();
        let last_boundary = boundaries.last().copied().unwrap_or(0);

        let mut bars = Vec::new();
        let mut step = 0u64;
        let mut bar_idx = 0usize;
        while step < last_boundary {
            let meter = project.time_signature_at(step);
            let full_end = step.saturating_add(meter.steps_per_bar() as u64);
            let mut end = full_end;
            let first_after = boundaries.partition_point(|&b| b <= step);
            for &b in &boundaries[first_after..] {
                if b >= full_end {
                    break;
                }
                if project.time_signature_at(b) != meter {
                    end = b;
                    break;
                }
            }
            let len = end.saturating_sub(step).max(1) as u32;
            bars.push(BarSpan {
                bar: bar_idx,
                start_step: step,
                length_steps: len,
                meter,
            });
            step += u64::from(len);
            bar_idx += 1;
        }

        Self::Variable {
            default,
            bars,
            tail_start: step,
        }
    }

    /// True if every bar shares the same time signature.
    pub fn is_uniform(&self) -> bool {
        matches!(self, Self::Uniform(_))
    }

    /// Return the exact [`BarSpan`] for 0-based `bar`.
    pub fn bar_span(&self, bar: usize) -> BarSpan {
        match self {
            Self::Uniform(meter) => {
                let spb = meter.steps_per_bar() as u64;
                BarSpan {
                    bar,
                    start_step: bar as u64 * spb,
                    length_steps: spb as u32,
                    meter: *meter,
                }
            }
            Self::Variable {
                default,
                bars,
                tail_start,
            } => {
                if let Some(&span) = bars.get(bar) {
                    span
                } else {
                    let spb = default.steps_per_bar() as u64;
                    let extra = (bar - bars.len()) as u64;
                    BarSpan {
                        bar,
                        start_step: *tail_start + extra * spb,
                        length_steps: spb as u32,
                        meter: *default,
                    }
                }
            }
        }
    }

    /// Return the [`BarSpan`] containing song `step`.
    pub fn bar_at_step(&self, step: u64) -> BarSpan {
        match self {
            Self::Uniform(meter) => {
                let spb = meter.steps_per_bar() as u64;
                let bar = (step / spb) as usize;
                BarSpan {
                    bar,
                    start_step: bar as u64 * spb,
                    length_steps: spb as u32,
                    meter: *meter,
                }
            }
            Self::Variable {
                default,
                bars,
                tail_start,
            } => {
                if step < *tail_start && !bars.is_empty() {
                    let idx = bars
                        .partition_point(|b| b.start_step <= step)
                        .saturating_sub(1);
                    bars[idx]
                } else {
                    let spb = default.steps_per_bar() as u64;
                    let extra = (step - *tail_start) / spb;
                    BarSpan {
                        bar: bars.len() + extra as usize,
                        start_step: *tail_start + extra * spb,
                        length_steps: spb as u32,
                        meter: *default,
                    }
                }
            }
        }
    }

    /// Inclusive start step of 0-based `bar` (equivalently, the exclusive end step of the first
    /// `bar` bars).
    #[inline]
    pub fn bar_start(&self, bar: usize) -> u64 {
        self.bar_span(bar).start_step
    }

    /// Exclusive end step of 0-based `bar`.
    #[inline]
    pub fn bar_end(&self, bar: usize) -> u64 {
        self.bar_span(bar).end_step()
    }

    /// Minimum number of bars whose combined steps cover `[0, end_step)`.
    pub fn bars_covering(&self, end_step: u64) -> usize {
        if end_step == 0 {
            return 0;
        }
        self.bar_at_step(end_step - 1).bar + 1
    }

    /// One-based `(bar, beat, step_in_beat)` position of `step`.
    pub fn step_to_bar_beat_step(&self, step: u64) -> (usize, usize, usize) {
        let span = self.bar_at_step(step);
        let rel = (step - span.start_step) as usize;
        let sp_beat = span.meter.steps_per_beat().max(1);
        (span.bar + 1, rel / sp_beat + 1, rel % sp_beat + 1)
    }

    /// Canonical `BBB.B.S` transport readout (e.g. `001.1.1`, `009.7.2`).
    pub fn format_pos(&self, step: u64) -> String {
        let (bar, beat, sub) = self.step_to_bar_beat_step(step);
        format!("{bar:03}.{beat}.{sub}")
    }

    /// Floor `step` to the start of its containing bar.
    #[inline]
    pub fn snap_bar_down(&self, step: u64) -> u64 {
        self.bar_at_step(step).start_step
    }

    /// Ceil `step` to the next bar start (returning `step` unchanged if already on a bar start).
    #[inline]
    pub fn snap_bar_up(&self, step: u64) -> u64 {
        let span = self.bar_at_step(step);
        if step == span.start_step {
            step
        } else {
            span.end_step()
        }
    }

    /// Previous bar downbeat before `step` (if mid-bar, jumps to this bar's downbeat; if on a
    /// downbeat, jumps to the prior bar's downbeat).
    pub fn prev_bar_start(&self, step: u64) -> u64 {
        let span = self.bar_at_step(step);
        if step > span.start_step {
            span.start_step
        } else {
            self.bar_start(span.bar.saturating_sub(1))
        }
    }

    /// Next bar downbeat strictly after `step`.
    #[inline]
    pub fn next_bar_start(&self, step: u64) -> u64 {
        self.bar_at_step(step).end_step()
    }

    /// `(previous, upcoming)` beat boundaries around `next`, where `upcoming >= next` and
    /// `previous < next` (or `0` at step `0`). Used by live launch quantization.
    pub fn prev_and_next_beat(&self, next: u64) -> (u64, u64) {
        let span = self.bar_at_step(next);
        let sp_beat = span.meter.steps_per_beat().max(1) as u64;
        let rel = next - span.start_step;
        let upcoming = if rel.is_multiple_of(sp_beat) {
            next
        } else {
            let next_beat = span.start_step + rel.div_ceil(sp_beat) * sp_beat;
            next_beat.min(span.end_step())
        };
        let previous = if next == 0 {
            0
        } else if rel > 0 {
            let prev_rel = (rel - 1) / sp_beat * sp_beat;
            span.start_step + prev_rel
        } else {
            // `next == span.start_step` (> 0): last beat inside the preceding bar.
            let prev_bar = self.bar_span(span.bar - 1);
            let prev_sp_beat = prev_bar.meter.steps_per_beat().max(1) as u64;
            let last_rel =
                (u64::from(prev_bar.length_steps).saturating_sub(1)) / prev_sp_beat * prev_sp_beat;
            prev_bar.start_step + last_rel
        };
        (previous, upcoming)
    }

    /// `(previous, upcoming)` `bar_count`-bar boundaries around `next`, where `upcoming >= next`
    /// and `previous < next` (or `0` at step `0`).
    pub fn prev_and_next_bar_group(&self, next: u64, bar_count: u32) -> (u64, u64) {
        let c = (bar_count.max(1)) as usize;
        let span = self.bar_at_step(next);
        if next == span.start_step && span.bar.is_multiple_of(c) {
            let previous = if span.bar >= c {
                self.bar_start(span.bar - c)
            } else {
                0
            };
            (previous, next)
        } else {
            let prev_group_bar = (span.bar / c) * c;
            let previous = self.bar_start(prev_group_bar);
            let upcoming = self.bar_start(prev_group_bar + c);
            (previous, upcoming)
        }
    }

    /// All [`BarSpan`]s intersecting `[start_step, end_step)`.
    pub fn spans_in_step_range(&self, start_step: u64, end_step: u64) -> Vec<BarSpan> {
        if end_step <= start_step {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut span = self.bar_at_step(start_step);
        while span.start_step < end_step {
            out.push(span);
            span = self.bar_span(span.bar + 1);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{ConductorSlots, Project, Section, SectionInstance};

    #[test]
    fn time_signature_steps_and_compound_beat_grouping() {
        let cases = [
            (4, 4, 16, 4, 4, false),
            (3, 4, 12, 4, 3, false),
            (5, 4, 20, 4, 5, false),
            (2, 2, 16, 8, 2, false),
            (3, 8, 6, 2, 3, false),
            (5, 8, 10, 2, 5, false),
            (6, 8, 12, 6, 2, true),
            (7, 8, 14, 2, 7, false),
            (9, 8, 18, 6, 3, true),
            (12, 8, 24, 6, 4, true),
            (7, 16, 7, 1, 7, false),
            (11, 16, 11, 1, 11, false),
        ];
        for (n, d, spb, beat, beats, compound) in cases {
            let ts = TimeSignature::new(n, d).unwrap();
            assert_eq!(ts.steps_per_bar(), spb, "{ts}");
            assert_eq!(ts.steps_per_beat(), beat, "{ts}");
            assert_eq!(ts.beats_per_bar(), beats, "{ts}");
            assert_eq!(ts.is_compound(), compound, "{ts}");
            assert_eq!(TimeSignature::parse(&ts.label()).unwrap(), ts);
        }
        assert!(TimeSignature::new(0, 4).is_err());
        assert!(TimeSignature::new(4, 3).is_err());
        assert!(TimeSignature::new(17, 4).is_err());
        assert!(TimeSignature::new(33, 16).is_err());
    }

    #[test]
    fn variable_bar_map_handles_mixed_meter_sections_and_boundaries() {
        let mut p = Project::empty();
        p.time_signature = TimeSignature::COMMON; // 4/4 (16 steps)
        p.bars = Default::default();

        // Verse: bars 1..4 in 4/4 (64 steps)
        // Bridge: 4 bars of 7/8 (4 * 14 = 56 steps) at step 64..120
        // Chorus: 4 bars of 6/8 (4 * 12 = 48 steps) at step 120..168
        // Outro: remaining 4 bars in 4/4 (64 steps) at step 168..232
        let mut bridge = Section::new(1, "Bridge", 56);
        bridge.conductor = ConductorSlots {
            time_signature: Some(TimeSignature::new(7, 8).unwrap()),
            ..ConductorSlots::default()
        };
        let mut chorus = Section::new(2, "Chorus", 48);
        chorus.conductor = ConductorSlots {
            time_signature: Some(TimeSignature::new(6, 8).unwrap()),
            ..ConductorSlots::default()
        };
        p.sections = vec![bridge, chorus];
        p.instances = vec![
            SectionInstance::new(10, 1, 64),
            SectionInstance::new(11, 2, 120),
        ];

        let map = p.bar_map();
        assert!(!map.is_uniform());
        assert_eq!(p.arrangement_steps(), 232);
        assert_eq!(map.bar_start(0), 0);
        assert_eq!(map.bar_start(4), 64);
        assert_eq!(map.bar_span(4).length_steps, 14);
        assert_eq!(map.bar_span(4).meter, TimeSignature::new(7, 8).unwrap());
        assert_eq!(map.bar_start(8), 120);
        assert_eq!(map.bar_span(8).length_steps, 12);
        assert_eq!(map.bar_span(8).meter, TimeSignature::new(6, 8).unwrap());
        assert_eq!(map.bar_start(12), 168);
        assert_eq!(map.bar_span(12).length_steps, 16);
        assert_eq!(map.bar_start(16), 232);

        // Bar/Beat/Step formatting across 4/4, 7/8, and compound 6/8.
        assert_eq!(map.format_pos(0), "001.1.1");
        assert_eq!(map.format_pos(64), "005.1.1");
        assert_eq!(map.format_pos(77), "005.7.2"); // last 16th of 7/8 bar 5
        assert_eq!(map.format_pos(120), "009.1.1");
        assert_eq!(map.format_pos(126), "009.2.1"); // compound dotted-quarter beat 2 of 6/8
        assert_eq!(map.format_pos(131), "009.2.6");
        assert_eq!(map.format_pos(168), "013.1.1");

        // Boundary beat & bar snapping across mixed meters.
        assert_eq!(map.prev_and_next_bar_group(79, 1), (78, 92)); // 1 step past 7/8 bar 6 downbeat
        assert_eq!(map.prev_and_next_beat(127), (126, 132)); // 1 step past compound 6/8 beat 2
        assert_eq!(map.bars_covering(232), 16);
        assert_eq!(map.bars_covering(233), 17);
    }

    #[test]
    fn mid_bar_meter_change_truncates_preceding_bar_and_resets_downbeat() {
        let mut p = Project::empty();
        let mut odd = Section::new(1, "Odd", 14);
        odd.conductor.time_signature = Some(TimeSignature::new(7, 8).unwrap());
        p.sections = vec![odd];
        // Placed at step 8 (halfway through 4/4 bar 1).
        p.instances = vec![SectionInstance::new(10, 1, 8)];

        let map = p.bar_map();
        let b0 = map.bar_span(0);
        assert_eq!((b0.start_step, b0.length_steps), (0, 8));
        let b1 = map.bar_span(1);
        assert_eq!((b1.start_step, b1.length_steps), (8, 14));
        let b2 = map.bar_span(2);
        assert_eq!((b2.start_step, b2.length_steps), (22, 16));
    }
}
