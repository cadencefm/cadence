//! Exact window measurements, including silence. No ballistic decay or peak hold.
use crate::finite::sanitize_sample;
use crate::gain::stereo_mid;
use crate::level::lin_to_db;

/// Peak of the louder channel, in dBFS.
pub fn stereo_peak_db([left, right]: [f64; 2]) -> f64 {
    lin_to_db(left.max(right))
}

/// Stereo RMS in dBFS, with equal weight per channel.
pub fn stereo_rms_db(rms: [f64; 2]) -> f64 {
    lin_to_db(stereo_mid(rms.map(|level| level * level)).sqrt())
}

/// Integrates stereo frames in one signal domain. Use a separate meter for
/// each side of a resampler or PCM conversion.
#[derive(Clone, Copy, Debug, Default)]
pub struct StereoSignalMeter {
    frames: u64,
    peak: [f64; 2],
    sum: [f64; 2],
    squares: [f64; 2],
    cross: f64,
    full_scale_samples: u64,
    non_finite: bool,
}

impl StereoSignalMeter {
    /// Preserve float headroom. Non-finite samples latch a fault and contribute silence.
    pub fn from_frames(frames: &[[f32; 2]]) -> Self {
        let mut meter = Self::default();
        for &frame in frames {
            meter.observe_frame(frame);
        }
        meter
    }

    #[inline]
    pub fn observe_frame(&mut self, frame: [f32; 2]) {
        self.non_finite |= !frame[0].is_finite() || !frame[1].is_finite();
        self.observe(frame.map(|s| f64::from(sanitize_sample(s))));
    }

    /// Measure the actual encoded samples using the symmetric Cadence i16 scale.
    #[inline]
    pub fn observe_pcm16(&mut self, pcm: [i16; 2]) {
        self.observe(pcm.map(|sample| f64::from(sample) / f64::from(i16::MAX)));
    }

    #[inline]
    fn observe(&mut self, frame: [f64; 2]) {
        self.frames += 1;
        self.cross += frame[0] * frame[1];
        for (((sample, peak), sum), squares) in frame
            .into_iter()
            .zip(&mut self.peak)
            .zip(&mut self.sum)
            .zip(&mut self.squares)
        {
            *peak = peak.max(sample.abs());
            *sum += sample;
            *squares += sample * sample;
            self.full_scale_samples += u64::from(sample.abs() >= 1.0);
        }
    }

    /// Combine disjoint windows by sample energy and frame count, even when
    /// the windows have different lengths.
    pub fn merge(&mut self, other: &Self) {
        self.frames += other.frames;
        self.cross += other.cross;
        for (((peak, other_peak), (sum, other_sum)), (squares, other_squares)) in self
            .peak
            .iter_mut()
            .zip(other.peak)
            .zip(self.sum.iter_mut().zip(other.sum))
            .zip(self.squares.iter_mut().zip(other.squares))
        {
            *peak = peak.max(other_peak);
            *sum += other_sum;
            *squares += other_squares;
        }
        self.full_scale_samples += other.full_scale_samples;
        self.non_finite |= other.non_finite;
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn peak(&self) -> [f64; 2] {
        self.peak
    }

    pub fn peak_db(&self) -> f64 {
        stereo_peak_db(self.peak())
    }

    pub fn rms(&self) -> [f64; 2] {
        self.squares
            .map(|energy| (energy / self.frames.max(1) as f64).sqrt())
    }

    pub fn rms_db(&self) -> f64 {
        stereo_rms_db(self.rms())
    }

    pub fn dc(&self) -> [f64; 2] {
        self.sum.map(|sum| sum / self.frames.max(1) as f64)
    }

    /// Side-to-mid RMS ratio using the energy of (L ± R) / 2. A silent mid
    /// channel has a finite energy floor so a fully inverted pair stays measurable.
    pub fn width(&self) -> f64 {
        const MID_ENERGY_FLOOR: f64 = 1e-12;
        let sum = self.squares[0] + self.squares[1];
        let mid = 0.25 * (sum + 2.0 * self.cross);
        let side = 0.25 * (sum - 2.0 * self.cross);
        (side.max(0.0) / mid.max(MID_ENERGY_FLOOR)).sqrt()
    }

    /// Count individual samples at or above unity. Exact unity is a valid signal.
    pub fn full_scale_samples(&self) -> u64 {
        self.full_scale_samples
    }

    pub fn non_finite(&self) -> bool {
        self.non_finite
    }

    /// Fault or strict overload when this meter observes Master output.
    pub fn clipped(&self) -> bool {
        self.non_finite || self.peak.iter().any(|&peak| peak > 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_uses_joint_channel_energy_over_the_whole_window() {
        let mut meter = StereoSignalMeter::from_frames(&[[0.5, 0.5]]);
        assert_eq!(meter.width(), 0.0);
        meter.merge(&StereoSignalMeter::from_frames(&[[0.5, -0.5]]));
        assert_eq!(meter.width(), 1.0);
    }

    #[test]
    fn full_scale_overload_and_invalid_samples_are_distinct() {
        let mut meter = StereoSignalMeter::default();
        meter.observe_pcm16([i16::MAX, -i16::MAX]);
        assert_eq!(meter.full_scale_samples(), 2);
        assert_eq!(meter.peak_db(), 0.0);
        assert!(!meter.clipped());
        let hot = StereoSignalMeter::from_frames(&[[2.0, 0.0]]);
        assert!(hot.clipped() && !hot.non_finite());
        assert_eq!(hot.peak(), [2.0, 0.0]);
        let fault = StereoSignalMeter::from_frames(&[[f32::NAN, 0.5], [0.25, f32::INFINITY]]);
        assert!(fault.clipped() && fault.non_finite());
        assert_eq!(fault.peak(), [0.25, 0.5]);
        assert_eq!(fault.full_scale_samples(), 0);
        assert_eq!(fault.dc(), [0.125, 0.25]);
    }
}
