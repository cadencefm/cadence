//! Per-stage arrival windows for offline mixer output.
use super::{MixerEngine, RackPlan};
use cadence_core::dsp::AUDIO_SUB_BLOCK_FRAMES;
use cadence_core::mixer::{EffectKindTag, Rack};
use cadence_core::score::ScoreWindow;

/// Offline processing begins at the first input arrival and ends at the
/// last output arrival. A device with lookahead needs its own delay in
/// zeroes, while a musical delay must advance only for actual song time.
#[derive(Default, Clone, Copy)]
pub(super) struct StageWindow {
    before_input: usize,
    before_output: usize,
    drain: Option<usize>,
}

impl StageWindow {
    /// Range of the block to process, and how much of that range precedes
    /// the first output for gain-reduction reporting.
    #[inline]
    pub(super) fn take(&mut self, frames: usize) -> (std::ops::Range<usize>, usize) {
        let end = match &mut self.drain {
            Some(left) => {
                let n = (*left).min(frames);
                *left -= n;
                n
            }
            None => frames,
        };
        let start = self.before_input.min(end);
        self.before_input -= start;
        let lead = self.before_output.min(end);
        self.before_output -= lead;
        (start..end, lead.saturating_sub(start))
    }
}

impl MixerEngine {
    /// Bypass, fader and parameter changes keep the same delay lines. Before
    /// replacing a delayed path, deliver any frames still in the old graph.
    pub(crate) fn same_delay_paths(&self, a: &ScoreWindow, b: &ScoreWindow) -> bool {
        let rate = self.sample_rate as u32;
        fn devices(rack: &Rack, rate: u32) -> impl Iterator<Item = (u64, EffectKindTag, u32)> + '_ {
            rack.chain
                .iter()
                .map(move |device| (device.id, device.kind.tag(), device.latency_frames(rate)))
        }
        let same_rack = |a: &Rack, b: &Rack| {
            a.id == b.id
                && a.role() == b.role()
                && a.out.output == b.out.output
                && a.out
                    .sends
                    .iter()
                    .map(|s| s.target)
                    .eq(b.out.sends.iter().map(|s| s.target))
                && devices(a, rate).eq(devices(b, rate))
        };
        same_rack(&a.master, &b.master)
            && a.racks.len() == b.racks.len()
            && a.racks
                .iter()
                .zip(&b.racks)
                .all(|(a, b)| same_rack(&a.rack, &b.rack))
    }

    /// Walk each chain backwards from the arrival calculated by the router.
    /// Stage boundaries move with the graph, even on a bypassed insert.
    fn visit_arrivals(&mut self, mut visit: impl FnMut(&mut StageWindow, usize, usize)) {
        for rack in &self.racks {
            let mut output = rack.output_latency;
            for &id in rack.chain.iter().rev().flatten() {
                let effect = &mut self.effects[usize::from(id)];
                let input = output.saturating_sub(effect.latency_frames());
                visit(&mut effect.window, input, output);
                output = input;
            }
        }
        for duck in &mut self.ducks {
            let arrival = duck.pdc_delay as usize;
            visit(&mut duck.window, arrival, arrival);
        }
    }

    pub(crate) fn prime_output(&mut self) -> usize {
        self.visit_arrivals(|window, input, output| {
            *window = StageWindow {
                before_input: input,
                before_output: output,
                drain: None,
            };
        });
        self.total_output_latency_frames()
    }

    /// Flush only what is already in flight. An insert upstream of a limiter
    /// has completed its work before that limiter delivers its final sample.
    pub(crate) fn drain_output(
        &mut self,
        mut emit: impl FnMut(&[[f32; 2]]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let latency = self.total_output_latency_frames();
        if latency == 0 {
            return Ok(());
        }
        // The extra mixer ticks carry audio that belongs before the cut. Use
        // the existing adoption buffers to keep strip smoothing
        // at the musical boundary for the next score.
        self.previous_racks.copy_from_slice(&self.racks);
        self.visit_arrivals(|window, _, output| window.drain = Some(output));
        let mut block = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
        let mut left = latency;
        while left != 0 {
            let frames = left.min(block.len());
            self.process_block_inner(
                super::StripTime::default(),
                &[],
                0,
                &[],
                &[],
                &mut block[..frames],
            );
            emit(&block[..frames])?;
            left -= frames;
        }
        // Every rack has the same amount of padding, split between leading
        // and trailing silence according to its path through the mixer.
        for (rack, saved) in self.racks.iter_mut().zip(self.previous_racks.iter()) {
            rack.meter.ballistics.discard_silent_render_frames(latency);
            *rack = RackPlan {
                meter: rack.meter,
                ..*saved
            };
        }
        for line in &mut self.pdc_lines {
            line.reset();
        }
        self.pdc_active_frames.fill(0);
        for history in &mut self.strip_history {
            history.reset();
        }
        Ok(())
    }
}
