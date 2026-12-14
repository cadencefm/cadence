//! Modular stereo sample-player voice node backed by [`SamplerParams`] and [`SamplerCursor`].

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule, TRIG_THRESHOLD};
use cadence_dsp::math::{
    decay_coeff_60db_ms, semitones_to_ratio_f64, smooth_step_f32, smooth_step_f64, FAST_RELEASE_MS,
    TAIL_SILENCE_FLOOR_F64,
};
use cadence_dsp::sampler_voice::{SampleLoopMode, SamplerCursor};
use cadence_sound::instrument::{FrameControls, SamplerParams};
use cadence_sound::sample::{ModuleSampleKey, SampleData};

/// Where a sampler's sample comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::modular_voice) enum Source {
    /// The song's sample bank, under the sampler's key. `place` is where the sample
    /// lay in the bank when it was last found, which saves finding it again.
    Bank {
        key: ModuleSampleKey,
        place: Option<usize>,
    },
    /// The sample being auditioned by itself.
    Preview,
}

impl Source {
    /// The song's bank, for a sampler not yet looked up in it.
    pub(in crate::modular_voice) const fn bank(key: ModuleSampleKey) -> Self {
        Self::Bank { key, place: None }
    }

    fn same_sample(self, other: Self) -> bool {
        match (self, other) {
            (Self::Preview, Self::Preview) => true,
            (Self::Bank { key, .. }, Self::Bank { key: other, .. }) => key == other,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct SamplerNode {
    current: SamplerParams,
    target: SamplerParams,
    cursor: SamplerCursor,
    releasing: bool,
    stopped: bool,
    release_gain: f64,
    release_coeff: f64,
    coarse_smooth: f64,
    prev_trig: f64,
    has_trig_in: bool,
    source: Source,
    last_step_ratio: f64,
    cached_ratio_key: (u64, u32, u64),
}

impl SamplerNode {
    #[inline]
    pub(super) fn new(params: SamplerParams, sample_rate: f64, source: Source) -> Self {
        Self {
            current: params,
            target: params,
            cursor: SamplerCursor::new(params.sample_start, false),
            releasing: false,
            stopped: false,
            release_gain: 1.0,
            release_coeff: decay_coeff_60db_ms(FAST_RELEASE_MS, sample_rate),
            coarse_smooth: f64::from(params.coarse_semitones),
            prev_trig: 0.0,
            has_trig_in: false,
            source,
            last_step_ratio: 1.0,
            cached_ratio_key: (u64::MAX, u32::MAX, u64::MAX),
        }
    }

    /// Says where its sample comes from. What it knew of where the sample lies in a
    /// bank is kept while it is the same sampler's.
    #[inline]
    pub(super) fn play_from(&mut self, source: Source) {
        if !self.source.same_sample(source) {
            self.source = source;
        }
    }

    /// Moves, for the note about to start, the key its sample is tuned against, by as
    /// many keys as the note moves its zone's root.
    #[inline]
    pub(in crate::modular_voice) fn move_root(&mut self, keys: i16) {
        self.target.move_root(keys);
    }

    /// Sets, for the note about to start, what is counted in frames of its sample.
    #[inline]
    pub(in crate::modular_voice) fn set_frames(&mut self, controls: FrameControls, frames: usize) {
        self.target.apply_frame_controls(controls, frames);
    }

    /// Whether the note about to start plays its sample through once whatever the
    /// key does.
    #[inline]
    pub(in crate::modular_voice) fn plays_once(&self) -> bool {
        self.target.one_shot && self.target.loop_mode == SampleLoopMode::Off
    }

    #[inline]
    pub(in crate::modular_voice) fn is_playing(&self) -> bool {
        self.cursor.is_playing()
    }

    #[inline]
    pub(in crate::modular_voice) fn is_releasing(&self) -> bool {
        !self.cursor.is_playing() || self.releasing
    }

    /// How loud its release has left it: nothing once it has stopped.
    #[inline]
    pub(in crate::modular_voice) fn level(&self) -> f64 {
        if self.cursor.is_playing() {
            self.release_gain
        } else {
            0.0
        }
    }
}

impl VoiceModule for SamplerNode {
    type Settings = SamplerParams;

    #[inline]
    fn target(&mut self) -> &mut SamplerParams {
        &mut self.target
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        self.stopped = false;
        let smp = self.target;
        self.release_coeff = decay_coeff_60db_ms(FAST_RELEASE_MS, ctx.sample_rate);
        if ctx.carrying_on {
            self.current.root_midi = smp.root_midi;
            self.current.sample_start = smp.sample_start;
            self.current.sample_end = smp.sample_end;
            self.current.loop_mode = smp.loop_mode;
            self.current.loop_start = smp.loop_start;
            self.current.loop_end = smp.loop_end;
            self.current.loop_xfade_ms = smp.loop_xfade_ms;
            self.current.one_shot = smp.one_shot;
            self.has_trig_in = ctx.has_trig_in;
            self.releasing = false;
            self.release_gain = 1.0;
        } else {
            self.current = smp;
            self.cursor = SamplerCursor::new(smp.sample_start, !ctx.has_trig_in);
            self.releasing = false;
            self.release_gain = 1.0;
            self.coarse_smooth = f64::from(smp.coarse_semitones);
            self.prev_trig = 0.0;
            self.has_trig_in = ctx.has_trig_in;
            self.last_step_ratio = 1.0;
            self.cached_ratio_key = (u64::MAX, u32::MAX, u64::MAX);
        }
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step_f64(
            &mut self.coarse_smooth,
            f64::from(self.target.coarse_semitones),
            s64,
        );
        self.current.coarse_semitones = self.target.coarse_semitones;
        smooth_step_f32(&mut self.current.fine_cents, self.target.fine_cents, s32);
        smooth_step_f32(&mut self.current.level, self.target.level, s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let smp = self.current;
        if self.has_trig_in && !self.stopped {
            if self.prev_trig < TRIG_THRESHOLD && inputs.trig_in >= TRIG_THRESHOLD {
                self.cursor.retrigger(smp.sample_start);
                self.releasing = false;
                self.release_gain = 1.0;
            }
            self.prev_trig = inputs.trig_in;
        }
        let sample = match &mut self.source {
            Source::Preview => ctx.preview,
            Source::Bank { key, place } => {
                let held = place.and_then(|place| ctx.bank.at(place, *key));
                let found = held.map(|sample| (*place, sample)).or_else(|| {
                    let (place, sample) = ctx.bank.find(*key)?;
                    Some((Some(place), sample))
                });
                *place = found.and_then(|(place, _)| place);
                found.map(|(_, sample)| &**sample)
            }
        };
        if !self.cursor.is_playing() {
            return [0.0, 0.0];
        }
        let Some(sample) = sample.map(SampleData::audio) else {
            self.cursor.stop();
            return [0.0, 0.0];
        };

        let sr = ctx.sample_rate;
        let semis = ((ctx.note_pitch - f64::from(smp.root_midi))
            + ctx.rack_tune
            + self.coarse_smooth
            + f64::from(smp.fine_cents) * 0.01
            + inputs.pitch_cv)
            .clamp(-96.0, 96.0);
        let ratio_key = (semis.to_bits(), sample.sample_rate(), sr.to_bits());
        if ratio_key != self.cached_ratio_key {
            self.cached_ratio_key = ratio_key;
            self.last_step_ratio =
                (f64::from(sample.sample_rate()) / sr) * semitones_to_ratio_f64(semis);
        }
        let step_ratio = self.last_step_ratio;
        let raw = self.cursor.step(sample, smp.region(), step_ratio, sr);
        let mut gain = f64::from(smp.level);
        if self.releasing {
            gain *= self.release_gain;
            self.release_gain *= self.release_coeff;
            if self.release_gain < TAIL_SILENCE_FLOOR_F64 {
                self.release_gain = 0.0;
                self.cursor.stop();
            }
        }
        [raw[0] * gain, raw[1] * gain]
    }

    #[inline]
    fn on_note_off(&mut self, has_lifetime_envs: bool) {
        if !has_lifetime_envs
            && !(self.current.one_shot && self.current.loop_mode == SampleLoopMode::Off)
        {
            self.releasing = true;
        }
    }

    #[inline]
    fn on_force_release(&mut self, _sample_rate: f64, rel_coeff: f64) {
        self.stopped = true;
        self.releasing = true;
        self.release_coeff = rel_coeff;
    }

    #[inline]
    fn on_choke(&mut self, _sample_rate: f64, choke_coeff: f64) {
        self.stopped = true;
        self.releasing = true;
        self.release_coeff = choke_coeff;
    }
}

#[cfg(test)]
mod tests {
    use crate::modular_voice::fixture::{
        build_zone, cable, dft_power, in_rack, module, of, sample_key, sampler, sounding, spec,
        start, synthetic_sample,
    };
    use crate::modular_voice::ZoneTriggerSpec;
    use cadence_dsp::env::{EnvMode, TriggerMode};
    use cadence_dsp::filter::FilterMode;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        EnvModule, FilterModule, InPort, LfoModule, LfoShape, ModuleKind, OutModule, SamplerParams,
    };
    use std::sync::Arc;

    #[test]
    fn pitch_cv_of_an_octave_plays_a_sample_an_octave_up() {
        let sr = 24_000.0;
        let sample = synthetic_sample(4800, sr as u32, 220.0);
        let rack = 7u64;
        let key = sample_key(rack, 1, 1);
        let bank = SampleBank::from([(key, Arc::clone(&sample))]);

        // Sampler with +12 st PitchCv from HoldDecay Env -> shifts 220 Hz sample up to 440 Hz!
        let pitched_zone = build_zone(
            vec![
                module(
                    1,
                    "Smp",
                    sampler(
                        Some("./test.wav"),
                        SamplerParams {
                            root_midi: 60,
                            sample_end: 4800,
                            one_shot: true,
                            ..SamplerParams::default()
                        },
                    ),
                ),
                module(
                    2,
                    "PEnv",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::HoldDecay,
                        hold_ms: 250.0, // stays at +1.0 for entire 200ms sample!
                        decay_ms: 50.0,
                        trigger_mode: TriggerMode::OneShot,
                        ..EnvModule::default()
                    }),
                ),
                module(
                    3,
                    "LP",
                    ModuleKind::Filter(FilterModule {
                        mode: FilterMode::LowPass,
                        cutoff_hz: 12_000.0,
                        ..FilterModule::default()
                    }),
                ),
                module(4, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 2, 1, InPort::PitchCv, 12.0), // +12 st octave up!
                cable(2, 1, 3, InPort::In, 1.0),
                cable(3, 3, 4, InPort::In, 1.0),
            ],
        );
        let mut voice = sounding(
            &ZoneTriggerSpec {
                samples: in_rack(rack),
                ..spec(&pitched_zone, sr, 120.0)
            },
            start(60, None),
        );
        let mut buf = Vec::with_capacity(2000);
        for i in 0..2200 {
            let f = voice.next_frame(of(&bank));
            if i >= 200 {
                buf.push(f64::from(f[0]));
            }
        }
        let p220 = dft_power(&buf, 220.0, sr);
        let p440 = dft_power(&buf, 440.0, sr);
        assert!(
            p440 > p220 * 50.0 && p440 > 1e-2,
            "Sampler +12 st PitchCv must play 220 Hz sample at 440 Hz: p220={p220}, p440={p440}"
        );
        // Let one-shot sample finish: voice must deactivate cleanly!
        for _ in 0..10_000 {
            voice.next_frame(of(&bank));
        }
        assert!(
            !voice.is_active(),
            "one-shot sampler zone must terminate after sample_end"
        );
    }

    #[test]
    fn a_trigger_input_strikes_a_sampler_again_on_each_rising_edge() {
        let sr = 24_000.0;
        let rack = 7u64;
        let key = sample_key(rack, 1, 1);
        // TrigIn retrigger: Square LFO at 20 Hz (50ms period) retriggers a short 10ms (exact 5-cycle) sample twice!
        let short_sample = synthetic_sample(240, sr as u32, 500.0); // 10 ms, exact 5 cycles (zero DC integral)
        let short_bank = SampleBank::from([(key, short_sample)]);
        let trig_zone = build_zone(
            vec![
                module(
                    1,
                    "Smp",
                    sampler(
                        Some("./short.wav"),
                        SamplerParams {
                            root_midi: 60,
                            sample_end: 240,
                            one_shot: true,
                            ..SamplerParams::default()
                        },
                    ),
                ),
                module(
                    2,
                    "Clock",
                    ModuleKind::Lfo(LfoModule {
                        shape: LfoShape::Square,
                        rate_hz: 20.0, // 1200 frames/cycle at 24 kHz
                        retrigger: true,
                        bipolar: true,
                        ..LfoModule::default()
                    }),
                ),
                module(3, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 2, 1, InPort::TrigIn, 1.0),
                cable(2, 1, 3, InPort::In, 1.0),
            ],
        );
        let mut vt = sounding(
            &ZoneTriggerSpec {
                samples: in_rack(rack),
                ..spec(&trig_zone, sr, 120.0)
            },
            start(60, None),
        );
        let mut frames = Vec::with_capacity(1600);
        for _ in 0..1600 {
            frames.push(vt.next_frame(of(&short_bank))[0].abs());
        }
        let burst1 = frames[10..200].iter().copied().fold(0.0_f32, f32::max);
        let gap = frames[800..1150].iter().copied().fold(0.0_f32, f32::max);
        let burst2 = frames[1210..1400].iter().copied().fold(0.0_f32, f32::max);
        assert!(
            burst1 > 0.2,
            "initial LFO rising edge triggers sampler: {burst1}"
        );
        assert!(
            gap < 0.002,
            "silence between LFO retriggers after DC settle: {gap}"
        );
        assert!(
            burst2 > 0.2,
            "second LFO rising edge retriggers sampler: {burst2}"
        );
    }

    #[test]
    fn a_sampler_struck_again_keeps_the_pitch_of_a_sample_at_another_rate() {
        let engine_sr = 48_000.0_f64;
        let sample_sr = 44_100_u32;
        let base_hz = 440.0_f64;
        // 44.1 kHz sample played on a 48 kHz engine one octave above root (midi 72 vs root 60):
        // expected played frequency is 880 Hz (step_ratio = (44100/48000) * 2.0 != 1.0).
        let sample = synthetic_sample(sample_sr as usize, sample_sr, base_hz);
        let zone = build_zone(
            vec![
                module(
                    1,
                    "Smp",
                    sampler(
                        None,
                        SamplerParams {
                            root_midi: 60,
                            one_shot: false,
                            ..SamplerParams::default()
                        },
                    ),
                ),
                module(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        );
        let sample_key = sample_key(1, 1, 1);
        let bank = SampleBank::from([(sample_key, sample)]);

        let mut voice = sounding(&spec(&zone, engine_sr, 120.0), start(72, Some(2400)));
        let mut first_buf = Vec::with_capacity(2048);
        for _ in 0..2048 {
            first_buf.push(f64::from(voice.next_frame(of(&bank))[0]));
        }
        let expected_hz = base_hz * 2.0; // 880 Hz
        let wrong_unity_hz = base_hz * (engine_sr / f64::from(sample_sr)); // ~478.9 Hz if step_ratio==1.0
        let p1_expected = dft_power(&first_buf, expected_hz, engine_sr);
        let p1_wrong = dft_power(&first_buf, wrong_unity_hz, engine_sr);
        assert!(
            p1_expected > p1_wrong * 50.0,
            "first trigger should play at {expected_hz} Hz (p_exp={p1_expected}, p_wrong={p1_wrong})"
        );

        // A take-over without legato at the same MIDI note & sample rate must NOT fall back to ratio 1.0.
        voice
            .stage(&spec(&zone, engine_sr, 120.0))
            .take_over(start(72, Some(2400)), false);
        let mut second_buf = Vec::with_capacity(2048);
        for _ in 0..2048 {
            second_buf.push(f64::from(voice.next_frame(of(&bank))[0]));
        }
        let p2_expected = dft_power(&second_buf, expected_hz, engine_sr);
        let p2_wrong = dft_power(&second_buf, wrong_unity_hz, engine_sr);
        assert!(
            p2_expected > p2_wrong * 50.0,
            "a note struck again without legato must keep {expected_hz} Hz ratio (p_exp={p2_expected}, p_wrong={p2_wrong})"
        );
    }

    #[test]
    fn a_sampler_stopped_by_a_forced_release_is_not_struck_again_by_its_trigger_input() {
        let sr = 24_000.0;
        // Sampler driven by LFO TrigIn must likewise block retriggers after force_release.
        let key = sample_key(1, 1, 1);
        let sample = synthetic_sample(480, sr as u32, 440.0);
        let smp_bank = SampleBank::from([(key, sample)]);
        let smp_trig_zone = build_zone(
            vec![
                module(
                    1,
                    "Smp",
                    sampler(
                        Some("./hit.wav"),
                        SamplerParams {
                            root_midi: 60,
                            sample_end: 480,
                            one_shot: true,
                            ..SamplerParams::default()
                        },
                    ),
                ),
                module(
                    2,
                    "Clock",
                    ModuleKind::Lfo(LfoModule {
                        shape: LfoShape::Square,
                        rate_hz: 25.0,
                        retrigger: true,
                        bipolar: true,
                        ..LfoModule::default()
                    }),
                ),
                module(3, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 2, 1, InPort::TrigIn, 1.0),
                cable(2, 1, 3, InPort::In, 1.0),
            ],
        );
        let mut sv = sounding(&spec(&smp_trig_zone, sr, 120.0), start(60, None));
        for _ in 0..600 {
            let _ = sv.next_frame(of(&smp_bank));
        }
        sv.force_release();
        for _ in 0..12_000 {
            let _ = sv.next_frame(of(&smp_bank));
            if !sv.is_active() {
                break;
            }
        }
        assert!(
            !sv.is_active(),
            "SamplerNode TrigIn voice must retire cleanly after force_release"
        );
    }
}
