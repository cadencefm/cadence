//! Multi-mode ZDF filter voice node (SVF 12 dB, Acid ladder 18/24 dB, and TPT 6 dB LPF).

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::biquad::TptOnePoleLpf;
use cadence_dsp::filter::{
    filter_velocity_mod, AcidCoeffs, AcidLadder, FilterMode, Svf, SvfCoeffs,
};
use cadence_dsp::finite::sanitize_clamp;
use cadence_dsp::gain::mix_stereo;
use cadence_dsp::pitch::octaves_to_ratio;
use cadence_dsp::rate::{clamp_freq_hz, control_stride_mask};
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::saturate::SoftClipCoeffs;
use cadence_dsp::smooth::{smooth_step, LogSmoother};
use cadence_sound::instrument::FilterModule;

const FILTER_CV_RATE_HZ: f64 = 12_000.0;
const BIG_CV_JUMP_OCTAVES: f64 = 0.25;

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct FilterNode {
    current: FilterModule,
    target: FilterModule,
    svf: Svf,
    acid: AcidLadder,
    one_pole: TptOnePoleLpf,
    svf_coeffs: SvfCoeffs,
    acid_coeffs: AcidCoeffs,
    cutoff: LogSmoother,
    last_cv_octaves: f64,
    cv_sub_counter: u32,
    cv_subrate_mask: u32,
    has_cv: bool,
    cached_drive_bits: u64,
    cached_drive_coeffs: SoftClipCoeffs,
    cached_coeff_key: (FilterMode, u64, u32, u64),
}

impl FilterNode {
    #[inline]
    pub(super) fn new(params: FilterModule, sample_rate: f64) -> Self {
        let fc = clamp_freq_hz(f64::from(params.cutoff_hz), 20.0, sample_rate, 1_000.0);
        let drv = f64::from(sanitize_clamp(params.drive, 0.0, 1.0, 0.0));
        Self {
            current: params,
            target: params,
            svf: Svf::default(),
            acid: AcidLadder::default(),
            one_pole: TptOnePoleLpf::new(sample_rate, fc),
            svf_coeffs: SvfCoeffs::new(sample_rate, fc, params.resonance),
            acid_coeffs: AcidCoeffs::new(sample_rate, fc, params.resonance),
            cutoff: LogSmoother::new(f64::from(params.cutoff_hz), 20.0),
            last_cv_octaves: f64::NAN,
            cv_sub_counter: 0,
            cv_subrate_mask: control_stride_mask(sample_rate, FILTER_CV_RATE_HZ),
            has_cv: false,
            cached_drive_bits: drv.to_bits(),
            cached_drive_coeffs: SoftClipCoeffs::new(drv),
            cached_coeff_key: (
                params.mode,
                fc.to_bits(),
                params.resonance.to_bits(),
                sample_rate.to_bits(),
            ),
        }
    }

    /// How much a note's velocity opens it when an envelope drives it: only an acid
    /// filter that takes velocity is opened so.
    #[inline]
    pub(in crate::modular_voice) fn accent_amount(&self) -> Option<f32> {
        let accented = self.target.mode == FilterMode::AcidLowPass && self.target.vel_amount > 0.0;
        accented.then_some(self.target.vel_amount)
    }

    #[inline]
    fn update_coeffs(
        &mut self,
        sample_rate: f64,
        mode: FilterMode,
        cutoff_hz: f64,
        resonance: f32,
    ) {
        let key = (
            mode,
            cutoff_hz.to_bits(),
            resonance.to_bits(),
            sample_rate.to_bits(),
        );
        if key == self.cached_coeff_key {
            return;
        }
        self.cached_coeff_key = key;
        match mode {
            FilterMode::AcidLowPass => {
                self.acid_coeffs = AcidCoeffs::new(sample_rate, cutoff_hz, resonance);
            }
            FilterMode::LowPass6 => {
                self.one_pole.set_cutoff(sample_rate, cutoff_hz);
            }
            _ => {
                self.svf_coeffs = SvfCoeffs::new(sample_rate, cutoff_hz, resonance);
            }
        }
    }
}

impl VoiceModule for FilterNode {
    type Settings = FilterModule;

    #[inline]
    fn target(&mut self) -> &mut FilterModule {
        &mut self.target
    }

    #[inline]
    fn sync_target_logs(&mut self) {
        self.cutoff.set_target(f64::from(self.target.cutoff_hz));
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        let prev_mode = self.current.mode;
        let flt = self.target;
        if ctx.carrying_on {
            self.current.mode = flt.mode;
        } else {
            self.current = flt;
        }

        let sr = ctx.sample_rate;
        self.cv_subrate_mask = control_stride_mask(sr, FILTER_CV_RATE_HZ);
        self.cv_sub_counter = 0;
        if ctx.taking_over {
            if prev_mode != flt.mode {
                self.svf.reset();
                self.acid.reset();
                self.one_pole.reset();
                self.last_cv_octaves = f64::NAN;
            }
            self.has_cv = ctx.has_cv;
            self.cutoff.set_target(f64::from(flt.cutoff_hz));
            if !ctx.carrying_on {
                self.cutoff.snap_to_target();
            }
            let fc = clamp_freq_hz(self.cutoff.current(), 20.0, sr, 1_000.0);
            self.update_coeffs(sr, self.current.mode, fc, self.current.resonance);
            return;
        }

        let fc = clamp_freq_hz(f64::from(flt.cutoff_hz), 20.0, sr, 1_000.0);
        self.svf = Svf::default();
        self.acid = AcidLadder::default();
        self.one_pole = TptOnePoleLpf::new(sr, fc);
        self.svf_coeffs = SvfCoeffs::new(sr, fc, flt.resonance);
        self.acid_coeffs = AcidCoeffs::new(sr, fc, flt.resonance);
        self.cached_coeff_key = (
            flt.mode,
            fc.to_bits(),
            flt.resonance.to_bits(),
            sr.to_bits(),
        );
        self.cutoff = LogSmoother::new(f64::from(flt.cutoff_hz), 20.0);
        self.last_cv_octaves = f64::NAN;
        self.has_cv = ctx.has_cv;
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        self.current.cutoff_hz = self.cutoff.step(s64) as f32;
        smooth_step(&mut self.current.resonance, self.target.resonance, s32);
        smooth_step(&mut self.current.drive, self.target.drive, s32);
        smooth_step(
            &mut self.current.key_tracking,
            self.target.key_tracking,
            s32,
        );
        smooth_step(&mut self.current.vel_amount, self.target.vel_amount, s32);
        smooth_step(&mut self.current.mix, self.target.mix, s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let flt = self.current;
        let sr = ctx.sample_rate;
        let cv_octaves = inputs.cv_mono();
        let cv_uninit = !self.last_cv_octaves.is_finite();
        let cv_delta = if cv_uninit {
            0.0
        } else {
            (cv_octaves - self.last_cv_octaves).abs()
        };
        let sub_tick = self.cv_sub_counter == 0;
        let big_jump = self.has_cv && cv_delta >= BIG_CV_JUMP_OCTAVES;
        let need_update = cv_uninit
            || ctx.control_tick
            || big_jump
            || (self.has_cv && sub_tick && cv_delta > 1e-5);
        self.cv_sub_counter = if need_update {
            1 & self.cv_subrate_mask
        } else {
            self.cv_sub_counter.wrapping_add(1) & self.cv_subrate_mask
        };
        if need_update {
            self.last_cv_octaves = cv_octaves;
            let key_oct = (ctx.note_pitch - 60.0) / 12.0 * f64::from(flt.key_tracking);
            let vel_mod = filter_velocity_mod(
                flt.mode,
                ctx.velocity,
                inputs.filter_env_level,
                flt.vel_amount,
                flt.resonance,
            );
            let total_oct = sanitize_clamp(
                key_oct + cv_octaves + vel_mod.cutoff_octaves,
                -12.0,
                12.0,
                0.0,
            );
            let fc = clamp_freq_hz(
                self.cutoff.current() * octaves_to_ratio(total_oct),
                20.0,
                sr,
                1_000.0,
            );
            self.update_coeffs(sr, flt.mode, fc, vel_mod.resonance);
        }

        let drv = f64::from(sanitize_clamp(flt.drive, 0.0, 1.0, 0.0));
        let driven = if drv > 0.0 {
            let drv_bits = drv.to_bits();
            if drv_bits != self.cached_drive_bits {
                self.cached_drive_bits = drv_bits;
                self.cached_drive_coeffs = SoftClipCoeffs::new(drv);
            }
            let c = self.cached_drive_coeffs;
            [c.shape(inputs.in_audio[0]), c.shape(inputs.in_audio[1])]
        } else {
            inputs.in_audio
        };
        let wet = match flt.mode {
            FilterMode::AcidLowPass => self.acid.process_stereo(driven, self.acid_coeffs),
            FilterMode::LowPass6 => self.one_pole.process_stereo(driven),
            mode => self.svf.process_stereo(driven, self.svf_coeffs, mode),
        };
        mix_stereo(inputs.in_audio, wet, f64::from(flt.mix))
    }

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        self.svf.quiet() && self.acid.quiet() && self.one_pole.quiet()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap_probe::assert_no_heap_operations;
    use crate::modular_voice::fixture::{
        acid_zone, held_voice_following_an_edited_zone, lfo_swept_filter_zone, m, of, sounding,
        spec, start,
    };
    use crate::modular_voice::nodes::ModuleNode;
    use crate::modular_voice::{ModularVoice, Struck, VoiceStart};
    use cadence_playback::samples::SampleBank;

    fn filter(voice: &ModularVoice, slot: usize) -> &FilterNode {
        match &voice.nodes[slot] {
            ModuleNode::Filter(node) => node,
            _ => panic!("expected FilterNode at slot {slot}"),
        }
    }

    /// The cutoff the first filter of a voice is running at, with all that moves it.
    fn running_cutoff_hz(voice: &ModularVoice) -> f32 {
        let cutoff = voice.running().iter().find_map(|node| match node {
            ModuleNode::Filter(flt) => Some(f64::from_bits(flt.cached_coeff_key.1) as f32),
            _ => None,
        });
        cutoff.expect("a filter in the zone")
    }

    #[test]
    fn an_accented_note_opens_an_acid_filter_further() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        let zone = acid_zone();

        let mut v_norm = sounding(
            &spec(&zone, sr, 120.0),
            VoiceStart {
                velocity: Struck::new(0.70),
                ..start(45, Some(4800))
            },
        );
        let mut v_acc = sounding(
            &spec(&zone, sr, 120.0),
            VoiceStart {
                velocity: Struck::new(0.98),
                ..start(45, Some(4800))
            },
        );

        // After 2 ms (96 frames), accented Acid 303 opens filter cutoff significantly higher!
        for _ in 0..96 {
            v_norm.next_frame(of(&bank));
            v_acc.next_frame(of(&bank));
        }
        let cut_norm = running_cutoff_hz(&v_norm);
        let cut_acc = running_cutoff_hz(&v_acc);
        assert!(
            cut_acc > cut_norm * 2.0,
            "Acid accent must open cutoff dramatically: norm={cut_norm} Hz vs acc={cut_acc} Hz"
        );
    }

    #[test]
    fn a_cutoff_a_note_holds_stays_while_a_free_resonance_follows_the_zone() {
        let voice = held_voice_following_an_edited_zone();
        let slot = voice.graph().and_then(|graph| graph.slot_for_module(m(2)));
        let f = filter(&voice, slot.unwrap()).target;
        assert!(
            (f.cutoff_hz - 7_000.0).abs() < 2.0,
            "locked cutoff drifted: {}",
            f.cutoff_hz
        );
        assert!(
            (f.resonance - 0.75).abs() < 1e-4,
            "unlocked resonance missed: {}",
            f.resonance
        );
    }

    #[test]
    fn the_cv_sub_rate_follows_the_sample_rate() {
        let bank = SampleBank::default();
        let zone = lfo_swept_filter_zone();
        let graph = zone.graph().compiled();
        let filter_slot = graph.slot_for_module(m(2)).unwrap();

        let expected_cases = [
            (8_000.0_f64, 0_u32),
            (44_100.0, 3),
            (48_000.0, 3),
            (96_000.0, 7),
            (192_000.0, 15),
        ];

        for (sr, exp_flt_mask) in expected_cases {
            let voice = sounding(&spec(&zone, sr, 120.0), start(60, None));
            assert_eq!(
                filter(&voice, filter_slot).cv_subrate_mask,
                exp_flt_mask,
                "sr={sr}: unexpected FilterNode cv_subrate_mask"
            );
        }

        // Taking a note over at another rate sets the mask again, without the heap.
        let mut voice = sounding(&spec(&zone, 48_000.0, 120.0), start(60, None));
        assert_no_heap_operations(|| {
            for (sr, exp_flt_mask) in [
                (96_000.0, 7_u32),
                (192_000.0, 15),
                (44_100.0, 3),
                (48_000.0, 3),
            ] {
                voice
                    .stage(&spec(&zone, sr, 120.0))
                    .take_over(start(64, None), true);
                assert_eq!(filter(&voice, filter_slot).cv_subrate_mask, exp_flt_mask);
                for _ in 0..128 {
                    let f = voice.next_frame(of(&bank));
                    assert!(f[0].is_finite() && f[1].is_finite());
                }
            }
        });
    }
}
