//! The contract every insert effect kernel meets.

use crate::finite::sanitize_frame;

/// Uniform zero-allocation stereo insert effect contract implemented by all
/// native Cadence studio effects (`Eq`, `RhythmicFilter`, `Compressor`,
/// `Limiter`, `Drive`, `Chorus`, `Delay`, `Reverb`).
///
/// What is not a number, or has no end, does not enter an effect: a sample of it is
/// heard as silence, through the effect and past it while it is bypassed.
pub trait StereoEffect {
    /// Process one stereo sample frame; when `bypassed` is true, pass dry audio
    /// with click-free crossfade and consistent delay/tail handling.
    fn process(&mut self, input: [f32; 2], bypassed: bool) -> [f32; 2];

    /// Fast block-level check for idle-bypassed state (typically delegates to
    /// [`crate::fade::BypassFader::check_idle_bypass`]).
    ///
    /// When `true`, [`StereoEffect::process_block`] sanitizes the buffer in place and
    /// advances silent state in O(1) without executing per-frame audio DSP.
    /// Fixed-latency effects (`Limiter`) keep the default `false` so PDC delay stays aligned.
    #[inline]
    fn check_idle_bypass(&mut self, _bypassed: bool) -> bool {
        false
    }

    /// Process a contiguous stereo sub-block in place with bit-exact parity to
    /// frame-by-frame [`StereoEffect::process`].
    #[inline]
    fn process_block(&mut self, buf: &mut [[f32; 2]], bypassed: bool) {
        if buf.is_empty() {
            return;
        }
        if self.check_idle_bypass(bypassed) {
            for frame in buf.iter_mut() {
                *frame = sanitize_frame(*frame);
            }
            self.advance_silent_frames(buf.len(), true);
            return;
        }
        for frame in buf.iter_mut() {
            *frame = self.process(*frame, bypassed);
        }
    }

    /// Process a contiguous stereo sub-block in place, additionally writing per-frame
    /// instantaneous gain reduction in dB into `gr_out` for dynamics processors.
    ///
    /// Returns `true` if this effect produces dynamics gain-reduction telemetry
    /// (`Compressor`, `Limiter`), or `false` otherwise.
    #[inline]
    fn process_block_with_gr(
        &mut self,
        buf: &mut [[f32; 2]],
        bypassed: bool,
        _gr_out: &mut [f32],
    ) -> bool {
        self.process_block(buf, bypassed);
        false
    }

    /// Clear internal filter/delay/envelope state without heap allocation.
    fn reset(&mut self);

    /// Fixed processing latency in sample frames reported for parallel PDC.
    fn latency_frames(&self) -> usize {
        0
    }

    /// Instantaneous dynamics gain reduction in dB (`>= 0.0`) for dynamics processors.
    fn gain_reduction_db(&self) -> Option<f32> {
        None
    }

    /// True when internal delay/reverb/filter/envelope/lookahead state is completely
    /// drained and bypass crossfade is settled for `bypassed`, so feeding `[0.0, 0.0]`
    /// produces `[0.0, 0.0]` with no ringing tail or state drift.
    ///
    /// What a delay, a reverb or a chorus holds is taken to have drained once its
    /// input and what it reads have stayed below [`crate::fade::TAIL_SILENCE_FLOOR`]
    /// for as long as it reads back: it then clears its lines, and sleeping through
    /// what follows leaves it as hearing it would.
    fn is_quiet(&self, bypassed: bool) -> bool;

    /// Advance parameter smoothers, control-rate coefficient caches, and free-running
    /// clocks/LFOs across `frames` silent or idle-bypassed samples without running the
    /// audio processing path.
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool);
}
