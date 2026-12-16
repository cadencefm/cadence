//! Modular stereo sample-player voice node backed by [`SamplerParams`] and [`SamplerCursor`].

use super::{
    tracked_pitch_arg, NodeInputs, ProcessCtx, TrackedPitch, TriggerCtx, TriggerState, VoiceModule,
    TRIG_THRESHOLD,
};
use crate::modular_voice::closing::Closing;
use cadence_dsp::env::HoldDecayEnv;
use cadence_dsp::fade::FAST_RELEASE_MS;
use cadence_dsp::pitch::semitones_to_ratio;
use cadence_dsp::sampler_voice::SamplerCursor;
use cadence_dsp::smooth::{Pace, Smooth};
use cadence_sound::instrument::{FrameControls, ModuleParam, PitchTracking, SamplerParams};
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
    /// Its own release, which a zone with no envelope that decides its length ends
    /// it with once the note is let go, and which ends it when it is cut off.
    release: Closing,
    /// The fall its release takes once the note is let go.
    let_go: HoldDecayEnv,
    stopped: bool,
    coarse_smooth: Smooth<f64>,
    fine_cents: Smooth<f32>,
    level: Smooth<f32>,
    prev_trig: f64,
    has_trig_in: bool,
    source: Source,
    last_step_ratio: f64,
    cached_ratio_key: (u64, u32),
}

impl SamplerNode {
    #[inline]
    pub(super) fn new(params: SamplerParams, sample_rate: f64, source: Source) -> Self {
        Self {
            current: params,
            target: params,
            cursor: SamplerCursor::new(params.sample_start, false),
            release: Closing::OPEN,
            let_go: HoldDecayEnv::new(sample_rate, 0.0, FAST_RELEASE_MS as f32),
            stopped: false,
            coarse_smooth: Smooth::new(f64::from(params.coarse_semitones)),
            fine_cents: Smooth::new(params.fine_cents),
            level: Smooth::new(params.level),
            prev_trig: 0.0,
            has_trig_in: false,
            source,
            last_step_ratio: 1.0,
            cached_ratio_key: (u64::MAX, u32::MAX),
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

    /// Whether the sounding note plays its sample through once whatever the key does.
    #[inline]
    pub(in crate::modular_voice) fn plays_once(&self) -> bool {
        self.current.plays_once()
    }

    #[inline]
    pub(in crate::modular_voice) fn is_playing(&self) -> bool {
        self.cursor.is_playing()
    }

    #[inline]
    pub(in crate::modular_voice) fn is_closing(&self) -> bool {
        self.release.is_closing()
    }

    #[inline]
    pub(in crate::modular_voice) fn has_trig_in(&self) -> bool {
        self.has_trig_in
    }

    #[inline]
    pub(in crate::modular_voice) fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Fades a key-held, non-triggered sampler out over `FAST_RELEASE_MS` on note-off.
    #[inline]
    pub(in crate::modular_voice) fn close_on_note_off(&mut self) {
        if !self.current.plays_once() && !self.has_trig_in && !self.release.is_closing() {
            self.release.close(self.let_go);
        }
    }

    #[inline]
    pub(in crate::modular_voice) fn is_releasing(&self) -> bool {
        !self.cursor.is_playing() || self.release.is_closing()
    }

    /// How loud its release has left it: nothing once it has stopped.
    #[inline]
    pub(in crate::modular_voice) fn level(&self) -> f64 {
        if self.cursor.is_playing() {
            self.release.level()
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
    fn sync_param(&mut self, param: ModuleParam, pace: Pace) {
        match param {
            ModuleParam::CoarseTune => self
                .coarse_smooth
                .aim(f64::from(self.target.coarse_semitones), pace),
            ModuleParam::Fine => self.fine_cents.aim(self.target.fine_cents, pace),
            ModuleParam::Level => self.level.aim(self.target.level, pace),
            _ => {}
        }
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        self.stopped = false;
        let smp = self.target;
        self.release = Closing::OPEN;
        if ctx.taking_over {
            self.current.root_midi = smp.root_midi;
            self.current.sample_start = smp.sample_start;
            self.current.sample_end = smp.sample_end;
            self.current.loop_mode = smp.loop_mode;
            self.current.loop_start = smp.loop_start;
            self.current.loop_end = smp.loop_end;
            self.current.loop_xfade_ms = smp.loop_xfade_ms;
            self.current.one_shot = smp.one_shot;
            self.sync_targets(Pace::Glide);
        } else {
            self.current = smp;
            self.coarse_smooth.snap(f64::from(smp.coarse_semitones));
            self.fine_cents.snap(smp.fine_cents);
            self.level.snap(smp.level);
        }
        self.has_trig_in = ctx.has_trig_in;
        // A note that does not carry on plays the sample again from its start; its level
        // and tuning glide on a take-over all the same.
        if !ctx.carrying_on {
            self.cursor = SamplerCursor::new(smp.sample_start, !ctx.has_trig_in);
            self.prev_trig = 0.0;
            self.last_step_ratio = 1.0;
            self.cached_ratio_key = (u64::MAX, u32::MAX);
        }
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        self.coarse_smooth.step(s64);
        self.current.coarse_semitones = self.target.coarse_semitones;
        self.current.fine_cents = self.fine_cents.step(s32);
        self.current.level = self.level.step(s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let smp = self.current;
        if self.has_trig_in && !self.stopped {
            if self.prev_trig < TRIG_THRESHOLD && inputs.trig_in >= TRIG_THRESHOLD {
                self.cursor.retrigger(smp.sample_start);
                self.release = Closing::OPEN;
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
        // The note, moved as a tracked oscillator's is, above the sample's root.
        let (pitch, _) = tracked_pitch_arg(TrackedPitch {
            mode: PitchTracking::Chromatic,
            fixed_hz: 0.0,
            note_pitch: ctx.note_pitch,
            rack_tune: ctx.rack_tune,
            tune_semitones: self.coarse_smooth.current(),
            fine_cents: smp.fine_cents,
            pitch_cv: inputs.pitch_cv,
        });
        let semis = pitch - f64::from(smp.root_midi);
        let ratio_key = (semis.to_bits(), sample.sample_rate());
        if ratio_key != self.cached_ratio_key {
            self.cached_ratio_key = ratio_key;
            self.last_step_ratio =
                (f64::from(sample.sample_rate()) / sr) * semitones_to_ratio(semis);
        }
        let step_ratio = self.last_step_ratio;
        let raw = self.cursor.step(sample, smp.region(), step_ratio, sr);
        let gain = f64::from(smp.level) * self.release.next();
        if self.release.is_shut() {
            self.cursor.stop();
        }
        [raw[0] * gain, raw[1] * gain]
    }

    #[inline]
    fn on_force_release(&mut self, _sample_rate: f64, fall: HoldDecayEnv) {
        self.stopped = true;
        self.release.close(fall);
    }

    #[inline]
    fn on_choke(&mut self, _sample_rate: f64, fall: HoldDecayEnv) {
        self.stopped = true;
        self.release.close(fall);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
    use super::{SamplerNode, Source};
    use crate::modular_voice::fixture::{
        build_zone, cable, dft_power, in_rack, m, module, of, sample_key, sampler, sounding, spec,
        start, synthetic_sample,
    };
    use crate::modular_voice::ZoneTriggerSpec;
    use cadence_dsp::env::{EnvMode, TriggerMode};
    use cadence_dsp::filter::FilterMode;
    use cadence_dsp::pitch::MOST_SEMITONES;
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_dsp::tempo::Bpm;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        EnvModule, FilterModule, InPort, LfoModule, LfoShape, ModuleKind, OutModule, SamplerParams,
        VcaModule,
    };
    use cadence_sound::sample::SampleData;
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
            sr,
            &ZoneTriggerSpec {
                samples: in_rack(rack),
                ..spec(&pitched_zone, 120.0)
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

    /// What a sampler that plays `tone` gives over `frames` frames, struck on C5 with its
    /// root on C4, a cable bringing `pitch_cv` semitones to its pitch.
    fn heard_moved_by(pitch_cv: f64, tone: &SampleData, frames: usize) -> Vec<[f64; 2]> {
        let sr = 48_000.0;
        let params = SamplerParams {
            root_midi: 60,
            loop_mode: SampleLoopMode::Forward,
            ..SamplerParams::default()
        };
        let mut node = SamplerNode::new(params, sr, Source::Preview);
        let struck = TriggerCtx {
            sample_rate: sr,
            bpm: Bpm::DEFAULT,
            module: m(1),
            base_seed: 1,
            clock: 0.0,
            vel: 1.0,
            target_note_pitch: 72.0,
            target_rack_tune: 0.0,
            phase_reset: true,
            taking_over: false,
            carrying_on: false,
            has_fm_in: false,
            has_trig_in: false,
            has_cv: false,
            acid_vel_amount: None,
        };
        let mut shared = TriggerState {
            resonator_banks: &mut [],
            next_res_bank: 0,
        };
        node.on_trigger(&struck, &mut shared);
        let bank = SampleBank::default();
        let inputs = NodeInputs {
            pitch_cv,
            ..NodeInputs::default()
        };
        (0..frames)
            .map(|_| {
                let mut ctx = ProcessCtx {
                    sample_rate: sr,
                    bpm: Bpm::DEFAULT,
                    note_pitch: 72.0,
                    rack_tune: 0.0,
                    velocity: 1.0,
                    zone_pan: 0.0,
                    control_tick: false,
                    output_gate: 1.0,
                    bank: &bank,
                    preview: Some(tone),
                    resonator_banks: &mut [],
                };
                node.process(&inputs, &mut ctx)
            })
            .collect()
    }

    #[test]
    fn a_sampler_is_moved_by_no_more_than_the_most_semitones_and_by_none_when_not_a_number() {
        let tone = synthetic_sample(48_000, 48_000, 480.0);
        let still = heard_moved_by(0.0, &tone, 4_800);
        // An octave over its root, a tone of 480 Hz is heard at 960.
        let left: Vec<f64> = still.iter().map(|frame| frame[0]).collect();
        let (at_note, at_root) = (
            dft_power(&left, 960.0, 48_000.0),
            dft_power(&left, 480.0, 48_000.0),
        );
        assert!(
            at_note > 1e-2 && at_note > at_root * 100.0,
            "{at_note}, {at_root}"
        );
        // A pitch that is not a number moves it by nothing: the note is heard.
        assert_eq!(heard_moved_by(f64::NAN, &tone, 4_800), still);
        // One past the most semitones moves it by the most and no further.
        assert_eq!(
            heard_moved_by(20_000.0, &tone, 4_800),
            heard_moved_by(MOST_SEMITONES, &tone, 4_800)
        );
        assert_eq!(
            heard_moved_by(-20_000.0, &tone, 4_800),
            heard_moved_by(-MOST_SEMITONES, &tone, 4_800)
        );
        assert_ne!(heard_moved_by(-96.0, &tone, 4_800), still);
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
            sr,
            &ZoneTriggerSpec {
                samples: in_rack(rack),
                ..spec(&trig_zone, 120.0)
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

        let mut voice = sounding(engine_sr, &spec(&zone, 120.0), start(72, Some(2400)));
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
            .stage(&spec(&zone, 120.0))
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
        let mut sv = sounding(sr, &spec(&smp_trig_zone, 120.0), start(60, None));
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

    #[test]
    fn a_looping_sampler_behind_a_long_envelope_ends_once_its_forced_release_shuts() {
        let sr = 48_000.0;
        let key = sample_key(1, 1, 1);
        let sample = synthetic_sample(2_048, sr as u32, 440.0);
        let bank = SampleBank::from([(key, sample)]);
        let zone = build_zone(
            vec![
                module(
                    1,
                    "Smp",
                    sampler(
                        Some("./loop.wav"),
                        SamplerParams {
                            root_midi: 60,
                            sample_end: 2_048,
                            loop_mode: SampleLoopMode::Forward,
                            loop_start: 0,
                            loop_end: 2_048,
                            one_shot: false,
                            ..SamplerParams::default()
                        },
                    ),
                ),
                module(
                    2,
                    "Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 1.0,
                        decay_ms: 10.0,
                        sustain: 1.0,
                        release_ms: 2_000.0,
                        trigger_mode: TriggerMode::Gate,
                        ..EnvModule::default()
                    }),
                ),
                module(
                    3,
                    "VCA",
                    ModuleKind::Vca(VcaModule {
                        gain: 1.0,
                        bias: 0.0,
                    }),
                ),
                module(4, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 3, InPort::In, 1.0),
                cable(2, 2, 3, InPort::Cv, 1.0),
                cable(3, 3, 4, InPort::In, 1.0),
            ],
        );
        let mut voice = sounding(sr, &spec(&zone, 120.0), start(60, None));
        for _ in 0..480 {
            let _ = voice.next_frame(of(&bank));
        }
        assert!(voice.is_active());
        voice.force_release();
        let mut after_release = 0usize;
        while voice.is_active() && after_release < 4_800 {
            let _ = voice.next_frame(of(&bank));
            after_release += 1;
        }
        assert!(
            !voice.is_active(),
            "looping sampler must stop once its forced release shuts instead of waiting for the 2 s envelope"
        );
        assert!(
            (900..2_400).contains(&after_release),
            "expected forced release around 10 ms to -140 dB, got {after_release} frames"
        );
    }

    #[test]
    fn close_on_note_off_ignores_an_externally_triggered_sampler() {
        let sr = 48_000.0;
        let params = SamplerParams {
            one_shot: false,
            loop_mode: SampleLoopMode::Forward,
            ..SamplerParams::default()
        };
        let mut node = SamplerNode::new(params, sr, Source::Preview);
        let mut banks = [];
        let mut tstate = TriggerState {
            resonator_banks: &mut banks,
            next_res_bank: 0,
        };
        let mut tctx = TriggerCtx {
            sample_rate: sr,
            bpm: Bpm::DEFAULT,
            module: m(1),
            base_seed: 1,
            clock: 0.0,
            vel: 1.0,
            target_note_pitch: 60.0,
            target_rack_tune: 0.0,
            phase_reset: true,
            taking_over: false,
            carrying_on: false,
            has_fm_in: false,
            has_trig_in: true,
            has_cv: false,
            acid_vel_amount: None,
        };
        node.on_trigger(&tctx, &mut tstate);
        node.close_on_note_off();
        assert!(
            !node.is_closing(),
            "TrigIn sampler must not close on key note-off"
        );

        tctx.has_trig_in = false;
        node.on_trigger(&tctx, &mut tstate);
        node.close_on_note_off();
        assert!(
            node.is_closing(),
            "key-held sampler without TrigIn must close on note-off"
        );
    }
}
