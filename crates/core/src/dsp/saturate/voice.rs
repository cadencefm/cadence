//! Per-voice Drive controls. The voice clock smooths dB and advances
//! logarithmic Tone at its control rate. CV reaches the shaper at audio rate.
use super::{
    DriveCircuit, DriveFrame, DRIVE_MAX_OUTPUT_DB, DRIVE_MAX_TONE_HZ, DRIVE_MIN_OUTPUT_DB,
    DRIVE_MIN_TONE_HZ,
};
use crate::dsp::math::{db_to_lin_f64, sanitize_clamp_f32, smooth_step_f32, LogSmoother};
use crate::rack::DriveModule;

/// One voice's Drive signal and controls. Module bypass belongs to the voice graph.
#[derive(Clone, Copy, Debug)]
pub struct VoiceDrive {
    current: DriveModule,
    target: DriveModule,
    circuit: DriveCircuit,
    tone: LogSmoother,
    output_db: f32,
    gain: f64,
}

impl VoiceDrive {
    pub fn new(patch: DriveModule, sample_rate: f64) -> Self {
        let tone = LogSmoother::new_clamped(
            f64::from(patch.tone_hz),
            f64::from(DRIVE_MIN_TONE_HZ),
            f64::from(DRIVE_MAX_TONE_HZ),
        );
        Self {
            target: patch,
            current: patch,
            circuit: DriveCircuit::new(sample_rate, tone.current()),
            tone,
            output_db: 0.0,
            gain: 1.0,
        }
    }

    pub fn sample_rate(&self) -> f64 {
        self.circuit.sample_rate()
    }

    pub fn target(&self) -> DriveModule {
        self.target
    }

    /// Stage all continuous controls together, including the logarithmic tone target.
    pub fn set_target(&mut self, target: DriveModule) {
        if target.tone_hz != self.target.tone_hz {
            self.tone.set_target(f64::from(target.tone_hz));
        }
        self.target = target;
    }

    /// A mono retarget keeps the existing filters and any sounding tail.
    pub fn retarget(&mut self, sample_rate: f64, legato: bool) {
        if legato {
            self.current.mode = self.target.mode;
        } else {
            self.current = self.target;
            self.tone.snap_to_target();
        }
        self.update_tone(sample_rate);
    }

    pub fn advance_controls(&mut self, coeff: f64) {
        let target = self.target;
        let current = &mut self.current;
        smooth_step_f32(&mut current.drive, target.drive, coeff as f32);
        smooth_step_f32(&mut current.asymmetry, target.asymmetry, coeff as f32);
        smooth_step_f32(&mut current.output_db, target.output_db, coeff as f32);
        smooth_step_f32(
            &mut current.mix,
            target.to_drive_patch().wet_mix(),
            coeff as f32,
        );
        self.tone.step(coeff);
    }

    pub fn update_tone(&mut self, sample_rate: f64) {
        self.circuit.set_tone(sample_rate, self.tone.current());
    }

    #[inline]
    pub fn process_stereo(&mut self, input: [f64; 2], cv: f64) -> [f64; 2] {
        let current = self.current;
        let db = sanitize_clamp_f32(
            current.output_db,
            DRIVE_MIN_OUTPUT_DB,
            DRIVE_MAX_OUTPUT_DB,
            0.0,
        );
        if db != self.output_db {
            self.output_db = db;
            self.gain = db_to_lin_f64(f64::from(db));
        }
        let frame = DriveFrame {
            drive: f64::from(current.drive),
            asymmetry: f64::from(current.asymmetry),
            mode: current.mode,
            gain: self.gain,
            mix: f64::from(current.mix),
        };
        self.circuit.process(
            input,
            frame,
            self.target.to_drive_patch(),
            cv,
            current.mode,
            1.0,
        )
    }

    pub fn quiet(&self) -> bool {
        self.circuit.quiet()
    }
}
