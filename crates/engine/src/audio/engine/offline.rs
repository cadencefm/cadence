//! Stream one musical interval without advancing transport into the next one.
use super::{Engine, RenderEffectReport, RenderRackReport, SampleBank, ScoreWindow};
use anyhow::{ensure, Result};
use cadence_core::dsp::AUDIO_SUB_BLOCK_FRAMES;

struct Output<F> {
    sink: F,
    skip: usize,
    remaining: u64,
}

impl<F: FnMut([f32; 2]) -> Result<()>> Output<F> {
    fn deliver(&mut self, block: &[[f32; 2]]) -> Result<()> {
        let skip = self.skip.min(block.len());
        self.skip -= skip;
        let audible = &block[skip..];
        ensure!(
            audible.len() as u64 <= self.remaining,
            "Mixer produced excess output"
        );
        for &frame in audible {
            (self.sink)(frame)?;
        }
        self.remaining -= audible.len() as u64;
        Ok(())
    }
}

impl Engine {
    /// The caller specifies source duration. Consuming the engine keeps
    /// padding out of every destination and prevents a second drain.
    pub(in crate::audio) fn render_interval<'a>(
        mut self,
        frames: u64,
        changes: impl IntoIterator<Item = (u64, &'a ScoreWindow, Option<SampleBank>)>,
        sink: impl FnMut([f32; 2]) -> Result<()>,
    ) -> Result<(Vec<RenderRackReport>, Vec<RenderEffectReport>)> {
        let mut output = Output {
            sink,
            skip: self.mixer.prime_output(),
            remaining: frames,
        };
        let mut changes = changes.into_iter().peekable();
        let mut block = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
        let mut source_left = frames;
        while source_left != 0 {
            // Ordinary publications can wait in the engine's pending slot.
            // Finish the preceding step before replacing any delay lines.
            let mut reroute = false;
            if let Some((_, score, samples)) = changes.next_if(|(at, score, _)| {
                if self.play_step() < *at {
                    return false;
                }
                reroute = !self.mixer.same_delay_paths(&self.project, score);
                !reroute || self.scheduler.is_step_due()
            }) {
                if reroute {
                    self.mixer.drain_output(|part| output.deliver(part))?;
                }
                self.publish_score_update(score.clone(), samples);
                if reroute {
                    // Preserve the scheduler's ordering for late sub-step events.
                    self.fire_due_sub_events();
                    self.commit_pending();
                    output.skip = self.mixer.prime_output();
                }
            }
            let chunk = source_left.min(AUDIO_SUB_BLOCK_FRAMES as u64) as usize;
            // Split at events only while another publication is pending.
            // Otherwise preserve the normal processing block boundaries.
            let rendered = if changes.peek().is_some() {
                self.render_sub_block(&mut block[..chunk])
            } else {
                self.render_block(&mut block[..chunk]);
                chunk
            };
            output.deliver(&block[..rendered])?;
            source_left -= rendered as u64;
        }
        self.mixer.drain_output(|part| output.deliver(part))?;
        ensure!(
            output.remaining == 0 && output.skip == 0,
            "Mixer did not deliver the complete interval"
        );
        Ok(self.collect_render_telemetry())
    }
}
