//! Holding sound back, so that what reaches a strip by ways of different lengths
//! arrives together.

use cadence_dsp::delay::DelayLine;

/// The last frames of something, kept for as long as the longest wait on it.
pub(super) struct Held {
    line: DelayLine,
    /// How many frames back the oldest frame anything waits for lies.
    longest: usize,
    /// How many more frames something that is not silence is still to be read from.
    ringing: usize,
}

impl Held {
    /// Room to hold sound back by up to `longest` frames, or nothing when nothing
    /// waits.
    pub fn new(longest: usize) -> Option<Self> {
        (longest > 0).then(|| Self {
            line: DelayLine::new(longest),
            longest,
            ringing: 0,
        })
    }

    /// How many frames back the oldest frame anything waits for lies.
    pub const fn longest(&self) -> usize {
        self.longest
    }

    /// Whether everything kept that was not silence has been read, so that it can be
    /// left alone until there is sound again.
    pub fn is_drained(&self) -> bool {
        self.ringing == 0
    }

    /// Keeps a block, after every frame of it has been read by whatever waits.
    pub fn keep(&mut self, block: &[[f32; 2]]) {
        for &frame in block {
            self.ringing = match frame {
                [0.0, 0.0] => self.ringing.saturating_sub(1),
                _ => self.longest,
            };
            self.line.write(frame);
        }
    }
}

/// The frame that is heard at `frame` of `block` by something that waits `back`
/// frames: one of the block itself, or one `held` from before it.
#[inline]
pub(super) fn waited(
    held: Option<&Held>,
    block: &[[f32; 2]],
    frame: usize,
    back: usize,
) -> [f32; 2] {
    match frame.checked_sub(back) {
        Some(at) => block.get(at).copied().unwrap_or([0.0; 2]),
        None => held.map_or([0.0; 2], |held| held.line.read_integer(back - frame)),
    }
}
