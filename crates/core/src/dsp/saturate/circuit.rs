//! Shared stereo Drive signal path. The insert and voice supply their
//! own smoothed controls. Only this circuit decides what reaches the output.
use super::{shape_drive_oversampled_2x_coeffs, DriveShaperCoeffs, Halfband2x, Halfband2xDryAlign};
use crate::dsp::biquad::{DcBlocker, TptOnePoleLpf};
use crate::dsp::math::{
    mix_stereo_f64, sanitize_clamp_f64, sanitize_sample_f64, BypassFader, BypassStep, LIN_FLOOR_F64,
};
use crate::mixer::{DriveMode, DrivePatch};

/// The values heard on this frame, after control smoothing.
pub(super) struct DriveFrame {
    pub(super) drive: f64,
    pub(super) asymmetry: f64,
    pub(super) mode: DriveMode,
    pub(super) gain: f64,
    pub(super) mix: f64,
}

/// Oversampling, phase matching, DC removal and Tone form a single
/// switchable path. A neutral setting keeps only the requested wet trim.
#[derive(Clone, Copy, Debug)]
pub(super) struct DriveCircuit {
    os: Halfband2x,
    dry_align: Halfband2xDryAlign,
    tone: TptOnePoleLpf,
    dc: DcBlocker,
    tone_hz: f64,
    sample_rate: f64,
    shaper_key: (u64, u64, DriveMode),
    shaper: DriveShaperCoeffs,
    color: BypassFader,
}

impl DriveCircuit {
    pub(super) fn new(sample_rate: f64, tone_hz: f64) -> Self {
        Self {
            os: Halfband2x::new(),
            dry_align: Halfband2xDryAlign::new(),
            tone: TptOnePoleLpf::new(sample_rate, tone_hz),
            dc: DcBlocker::new(sample_rate),
            tone_hz,
            sample_rate,
            shaper_key: (0, 0, DriveMode::Tape),
            shaper: DriveShaperCoeffs::BYPASS,
            color: BypassFader::new(sample_rate),
        }
    }

    pub(super) fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    pub(super) fn set_tone(&mut self, rate: f64, hz: f64) {
        if rate != self.sample_rate || hz != self.tone_hz {
            if rate != self.sample_rate {
                self.dc.set_sample_rate(rate);
                self.color = BypassFader::new(rate);
                self.sample_rate = rate;
            }
            self.tone.set_cutoff(rate, hz);
            self.tone_hz = hz;
        }
    }

    fn clear_audio(&mut self) {
        self.os.reset();
        self.dry_align.reset();
        self.dc.reset();
        self.tone.reset();
    }

    pub(super) fn reset(&mut self) {
        self.clear_audio();
        self.color.reset();
    }

    pub(super) fn quiet(&self) -> bool {
        self.os.quiet() && self.dry_align.quiet() && self.tone.quiet() && self.dc.quiet()
    }

    /// A sleeping insert may cross either end of the fade during automation.
    /// Skip the steady part of a silent block, but advance the transition just
    /// as if those zero frames had passed through the effect.
    pub(super) fn advance_silent(&mut self, target: DrivePatch, frames: usize) {
        let neutral = !target.uses_drive_circuit(0.0);
        for _ in 0..frames {
            if self.color.is_settled_for(neutral) {
                self.color.advance_silent(neutral);
                break;
            }
            self.color_weight(neutral);
        }
    }

    #[inline]
    fn color_weight(&mut self, neutral: bool) -> f64 {
        match self.color.step(neutral) {
            BypassStep::Idle => 0.0,
            BypassStep::SettledBypass => {
                self.clear_audio();
                self.color.mark_idle();
                0.0
            }
            BypassStep::Active(weight) => weight,
        }
    }

    #[inline]
    pub(super) fn process(
        &mut self,
        input: [f64; 2],
        frame: DriveFrame,
        target: DrivePatch,
        cv: f64,
        previous: DriveMode,
        mode_mix: f64,
    ) -> [f64; 2] {
        let dry = input.map(sanitize_sample_f64);
        // The control destination starts the fade immediately. Waiting for
        // the last smoothed value to reach zero would delay the transition.
        let neutral = || {
            if frame.gain == 1.0 {
                dry
            } else {
                mix_stereo_f64(dry, dry.map(|v| v * frame.gain), frame.mix)
            }
        };
        let color = self.color_weight(!target.uses_drive_circuit(cv));
        if color == 0.0 {
            return neutral();
        }

        let drive = sanitize_clamp_f64(frame.drive + cv, 0.0, 1.0, 0.0);
        let asym = sanitize_clamp_f64(frame.asymmetry, -1.0, 1.0, 0.0);
        let aligned = self.dry_align.process_stereo(dry);
        let shaped = if drive <= 0.0 || mode_mix >= 1.0 - LIN_FLOOR_F64 {
            let key = (drive.to_bits(), asym.to_bits(), frame.mode);
            if key != self.shaper_key {
                self.shaper = DriveShaperCoeffs::new(drive, asym, frame.mode);
                self.shaper_key = key;
            }
            shape_drive_oversampled_2x_coeffs(&mut self.os, dry, self.shaper)
        } else {
            let a = DriveShaperCoeffs::new(drive, asym, previous);
            let b = DriveShaperCoeffs::new(drive, asym, frame.mode);
            self.os.process_stereo_with(dry, |pair| {
                pair.map(|x| a.shape(x) * (1.0 - mode_mix) + b.shape(x) * mode_mix)
            })
        };
        let wet = self
            .tone
            .process_stereo(self.dc.process_stereo(shaped))
            .map(|v| v * frame.gain);
        let colored = mix_stereo_f64(aligned, wet, frame.mix);
        if color == 1.0 {
            colored
        } else {
            mix_stereo_f64(neutral(), colored, color)
        }
    }
}

impl DrivePatch {
    /// Snap the destination before smoothing so a fade toward the dry
    /// endpoint can actually reach it from above.
    #[inline]
    pub(super) fn wet_mix(&self) -> f32 {
        let (lo, hi) = crate::mixer::EffectParam::Mix.range();
        let mix = crate::dsp::math::sanitize_clamp_f32(self.mix, lo, hi, Self::default().mix);
        if mix <= crate::dsp::math::LIN_FLOOR_F32 {
            0.0
        } else {
            mix
        }
    }

    /// True when the tone and nonlinear stages participate at this setting.
    #[inline]
    pub fn uses_drive_circuit(&self, cv: f64) -> bool {
        self.wet_mix() > 0.0 && f64::from(self.drive) + cv > LIN_FLOOR_F64
    }
}
