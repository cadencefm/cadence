//! ADSR / Hold-Decay modular envelope voice node with pre-delay, multi-burst, and external TrigIn.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule, TRIG_THRESHOLD};
use cadence_dsp::env::{HoldDecayEnv, ModularEnv, TriggerMode};
use cadence_dsp::filter::{acid_filter_decay_ms, FilterMode};
use cadence_dsp::smooth::{Pace, Smooth};
use cadence_sound::instrument::{EnvModule, ModuleParam};

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct EnvNode {
    current: EnvModule,
    target: EnvModule,
    sustain: Smooth<f32>,
    env: ModularEnv,
    prev_trig: f64,
    has_trig_in: bool,
    stopped: bool,
}

impl EnvNode {
    #[inline]
    pub(super) fn new(params: EnvModule, sample_rate: f64) -> Self {
        Self {
            current: params,
            target: params,
            sustain: Smooth::new(params.sustain),
            env: ModularEnv::new_idle(sample_rate, params.to_dsp_params()),
            prev_trig: 0.0,
            has_trig_in: false,
            stopped: false,
        }
    }

    /// Whether it runs through once whatever the key does: as the note it is sounding
    /// has it, or with `next` as the note about to start will.
    #[inline]
    pub(in crate::modular_voice) fn runs_once(&self, next: bool) -> bool {
        let env = if next { self.target } else { self.current };
        env.trigger_mode == TriggerMode::OneShot
    }

    #[inline]
    pub(in crate::modular_voice) fn is_releasing(&self) -> bool {
        self.env.is_releasing()
    }

    #[inline]
    pub(in crate::modular_voice) fn is_done(&self) -> bool {
        self.env.is_done()
    }

    #[inline]
    pub(in crate::modular_voice) fn level(&self) -> f64 {
        self.env.level()
    }

    #[inline]
    pub(in crate::modular_voice) fn has_trig_in(&self) -> bool {
        self.has_trig_in
    }

    #[inline]
    pub(in crate::modular_voice) fn is_stopped(&self) -> bool {
        self.stopped
    }
}

impl VoiceModule for EnvNode {
    type Settings = EnvModule;

    #[inline]
    fn target(&mut self) -> &mut EnvModule {
        &mut self.target
    }

    #[inline]
    fn sync_param(&mut self, param: ModuleParam, pace: Pace) {
        if param == ModuleParam::Sustain {
            self.sustain.aim(self.target.sustain, pace);
        }
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        self.stopped = false;
        let target = self.target;
        if ctx.carrying_on {
            self.current.mode = target.mode;
            self.current.attack_ms = target.attack_ms;
            self.current.hold_ms = target.hold_ms;
            self.current.decay_ms = target.decay_ms;
            self.current.release_ms = target.release_ms;
            self.current.trigger_mode = target.trigger_mode;
            self.current.delay_ms = target.delay_ms;
            self.current.bursts = target.bursts;
            self.current.burst_spacing_ms = target.burst_spacing_ms;
            self.sustain.aim(target.sustain, Pace::Glide);
        } else {
            self.current = target;
            self.sustain.snap(target.sustain);
        }

        let mut dsp_params = target.to_dsp_params();
        if let Some(vel_amt) = ctx.acid_vel_amount {
            dsp_params.decay_ms = acid_filter_decay_ms(
                FilterMode::AcidLowPass,
                dsp_params.decay_ms,
                vel_amt,
                ctx.vel,
            );
        }

        if ctx.taking_over {
            if ctx.has_trig_in {
                self.has_trig_in = true;
            } else if ctx.carrying_on {
                let mut next_env = ModularEnv::new(ctx.sample_rate, dsp_params);
                next_env.adopt_progress_from(self.env);
                self.env = next_env;
                self.prev_trig = 0.0;
                self.has_trig_in = false;
            } else {
                self.env.retrigger(ctx.sample_rate, dsp_params);
                self.prev_trig = 0.0;
                self.has_trig_in = false;
            }
            return;
        }

        self.env = if ctx.has_trig_in {
            ModularEnv::new_idle(ctx.sample_rate, dsp_params)
        } else {
            ModularEnv::new(ctx.sample_rate, dsp_params)
        };
        self.prev_trig = 0.0;
        self.has_trig_in = ctx.has_trig_in;
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        self.current.sustain = self.sustain.step(s64 as f32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let env_p = self.current;
        if self.has_trig_in && !self.stopped {
            if self.prev_trig < TRIG_THRESHOLD && inputs.trig_in >= TRIG_THRESHOLD {
                self.env.retrigger(ctx.sample_rate, env_p.to_dsp_params());
            } else if self.prev_trig >= TRIG_THRESHOLD && inputs.trig_in < TRIG_THRESHOLD {
                self.env.release();
            }
            self.prev_trig = inputs.trig_in;
        }
        let v = self.env.next(env_p.sustain);
        [v, v]
    }

    #[inline]
    fn on_note_off(&mut self) {
        if !self.has_trig_in {
            self.env.release();
        }
    }

    #[inline]
    fn on_force_release(&mut self, sample_rate: f64, _fall: HoldDecayEnv) {
        self.stopped = true;
        if self.current.trigger_mode == TriggerMode::OneShot {
            self.env.choke(sample_rate);
        } else {
            self.env.release();
        }
    }

    #[inline]
    fn on_choke(&mut self, sample_rate: f64, _fall: HoldDecayEnv) {
        self.stopped = true;
        self.env.choke(sample_rate);
    }
}

#[cfg(test)]
mod tests {
    use crate::modular_voice::fixture::{
        acid_zone, build_zone, cable, gliding_mono_note, m, module, of, sounding, spec, start,
    };
    use crate::modular_voice::nodes::ModuleNode;
    use crate::modular_voice::{ModularVoice, Struck, VoiceStart};
    use cadence_dsp::env::{AdsrStage, EnvMode, TriggerMode};
    use cadence_dsp::filter::{acid_filter_decay_ms, FilterMode};
    use cadence_dsp::osc::Waveform;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        EnvModule, InPort, LfoModule, LfoShape, ModuleKind, OutModule, PitchTracking, VcaModule,
        VcoModule, Zone,
    };

    /// Where an envelope of a voice is in its course, and its level.
    fn stage_and_level(voice: &ModularVoice, module: u16) -> (AdsrStage, f64) {
        let slot = voice
            .graph()
            .and_then(|graph| graph.slot_for_module(m(module)));
        match &voice.nodes[slot.expect("a module of the zone")] {
            ModuleNode::Env(node) => (node.env.stage(), node.env.level()),
            _ => panic!("module {module} is not an envelope"),
        }
    }

    /// A sine through a VCA whose envelope a 25 Hz square LFO strikes.
    fn clocked_env_zone() -> Zone {
        build_zone(
            vec![
                module(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 440.0,
                        level: 0.9,
                        ..VcoModule::default()
                    }),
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
                module(
                    3,
                    "Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 1.0,
                        decay_ms: 8.0,
                        sustain: 0.0,
                        release_ms: 8.0,
                        trigger_mode: TriggerMode::Gate,
                        ..EnvModule::default()
                    }),
                ),
                module(4, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 2, 3, InPort::TrigIn, 1.0),
                cable(2, 1, 4, InPort::In, 1.0),
                cable(3, 3, 4, InPort::Cv, 1.0),
                cable(4, 4, 5, InPort::In, 1.0),
            ],
        )
    }

    #[test]
    fn bursts_follow_a_delay_and_each_reaches_full_level() {
        let sr = 48_000.0;
        let bank = SampleBank::default();

        // Multi-burst + pre-delay Env (4 bursts spaced 10ms, 10ms pre-delay — TR-909 clap contour!).
        let clap_zone = build_zone(
            vec![
                module(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 1_000.0,
                        level: 1.0,
                        ..VcoModule::default()
                    }),
                ),
                module(2, "VCA", ModuleKind::Vca(VcaModule::default())),
                module(
                    3,
                    "ClapEnv",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 0.5,
                        decay_ms: 40.0,
                        sustain: 0.0,
                        release_ms: 10.0,
                        trigger_mode: TriggerMode::OneShot,
                        delay_ms: 10.0,
                        bursts: 4,
                        burst_spacing_ms: 10.0,
                        ..EnvModule::default()
                    }),
                ),
                module(4, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 3, 2, InPort::Cv, 1.0),
                cable(3, 2, 4, InPort::In, 1.0),
            ],
        );
        let mut vc = sounding(sr, &spec(&clap_zone, 120.0), start(60, None));
        let mut env_trace = Vec::with_capacity(4800);
        for _ in 0..4800 {
            let _ = vc.next_frame(of(&bank));
            let (_, lvl) = stage_and_level(&vc, 3);
            env_trace.push(lvl);
        }
        // First 9.5 ms (~456 frames) must be silent during pre-delay.
        assert!(
            env_trace[..450].iter().all(|&v| v == 0.0),
            "pre-delay must hold silence for 10 ms"
        );
        // Each of the 4 bursts at ~10, 20, 30, 40 ms (480, 960, 1440, 1920) peaks near 1.0!
        for b in 0..4 {
            let center = 480 * (b + 1);
            let pk = env_trace[center..center + 160]
                .iter()
                .copied()
                .fold(0.0_f64, f64::max);
            assert!(pk > 0.85, "burst {b} must peak > 0.85, got {pk}");
        }
        for _ in 0..10_000 {
            vc.next_frame(of(&bank));
        }
        assert!(
            !vc.is_active(),
            "multi-burst OneShot env must finish cleanly"
        );
    }

    #[test]
    fn a_legato_take_over_carries_an_attack_on_from_the_level_it_reached() {
        let bank = SampleBank::default();
        let (_, next_zone, mut voice) = gliding_mono_note();
        let (stage_before, lvl_before) = stage_and_level(&voice, 4);
        assert_eq!(stage_before, AdsrStage::Attack);
        assert!((lvl_before - 0.25).abs() < 1e-6);
        voice
            .stage(&spec(&next_zone, 120.0))
            .take_over(start(50, None), true);
        let (stage_after, lvl_after) = stage_and_level(&voice, 4);
        assert_eq!(stage_after, AdsrStage::Attack);
        assert!((lvl_after - lvl_before).abs() < 1e-9);
        for _ in 0..7200 {
            voice.next_frame(of(&bank));
        }
        let (stage_peak, lvl_peak) = stage_and_level(&voice, 4);
        assert_eq!(stage_peak, AdsrStage::Decay);
        assert!((lvl_peak - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_take_over_of_a_releasing_envelope_attacks_again_from_the_level_it_fell_to() {
        let bank = SampleBank::default();
        let (zone, next_zone, mut voice) = gliding_mono_note();
        voice
            .stage(&spec(&next_zone, 120.0))
            .take_over(start(50, None), true);
        for _ in 0..7200 {
            voice.next_frame(of(&bank));
        }
        // Let the note go, then take over while it releases: the glide carries on and the
        // envelope attacks from the level it is at.
        voice.note_off();
        for _ in 0..200 {
            voice.next_frame(of(&bank));
        }
        let rel_lvl = stage_and_level(&voice, 4).1;
        assert!(rel_lvl > 0.1);
        voice
            .stage(&spec(&zone, 120.0))
            .take_over(start(38, None), true);
        let (st_retrig, lvl_retrig) = stage_and_level(&voice, 4);
        assert_eq!(st_retrig, AdsrStage::Attack);
        assert!(
            (lvl_retrig - rel_lvl).abs() < 1e-9,
            "non-legato/releasing retrigger must preserve level (no drop to 0 click)"
        );
    }

    #[test]
    fn an_accented_note_shortens_the_envelope_that_sweeps_an_acid_filter() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        let zone = acid_zone();

        let mut v_norm = sounding(
            sr,
            &spec(&zone, 120.0),
            VoiceStart {
                velocity: Struck::new(0.70),
                ..start(45, Some(4800))
            },
        );
        let mut v_acc = sounding(
            sr,
            &spec(&zone, 120.0),
            VoiceStart {
                velocity: Struck::new(0.98),
                ..start(45, Some(4800))
            },
        );

        for _ in 0..(96 + 6720) {
            v_norm.next_frame(of(&bank));
            v_acc.next_frame(of(&bank));
        }
        let env_norm = stage_and_level(&v_norm, 5).1;
        let env_acc = stage_and_level(&v_acc, 5).1;
        assert!(
            env_acc < env_norm * 0.5,
            "Acid accent must snap Filter Env decay shorter: norm={env_norm:.4} vs acc={env_acc:.4}"
        );
        assert!(acid_filter_decay_ms(FilterMode::AcidLowPass, 260.0, 2.2, 0.98) < 150.0);
    }

    #[test]
    fn an_envelope_stopped_by_a_forced_release_is_not_struck_again_by_its_trigger_input() {
        let sr = 24_000.0;
        let bank = SampleBank::default();

        // Env driven by a 25 Hz Square LFO on TrigIn: force_release & choke latch stopped = true
        //    so LFO rising edges never retrigger Attack, while starting the voice again clears the latch.
        let env_trig_zone = clocked_env_zone();
        let mut voice = sounding(sr, &spec(&env_trig_zone, 120.0), start(60, None));

        // Advance through 2 full LFO cycles (~80 ms = 1920 frames) confirming normal TrigIn bursts.
        let mut first_cycle_peak = 0.0_f32;
        let mut second_cycle_peak = 0.0_f32;
        for i in 0..1_920 {
            let f = voice.next_frame(of(&bank));
            if i < 960 {
                first_cycle_peak = first_cycle_peak.max(f[0].abs());
            } else {
                second_cycle_peak = second_cycle_peak.max(f[0].abs());
            }
        }
        assert!(
            voice.is_active() && first_cycle_peak > 0.2 && second_cycle_peak > 0.2,
            "LFO TrigIn must keep triggering Env across cycles while held (active={}, first={first_cycle_peak}, second={second_cycle_peak})",
            voice.is_active()
        );

        // force_release() must latch EnvNode::stopped so subsequent LFO rising edges never retrigger.
        voice.force_release();
        let mut late_peak = 0.0_f32;
        let mut env_retriggered = false;
        for i in 0..12_000 {
            let f = voice.next_frame(of(&bank));
            if i >= 600 {
                late_peak = late_peak.max(f[0].abs());
                let (stage, lvl) = stage_and_level(&voice, 3);
                if stage == AdsrStage::Attack && lvl > 0.01 {
                    env_retriggered = true;
                }
            }
            if !voice.is_active() {
                break;
            }
        }
        assert!(
            !env_retriggered,
            "EnvNode TrigIn must never retrigger Attack after force_release"
        );
        assert!(
            late_peak < 0.01,
            "stopped EnvNode must stay silent across subsequent LFO cycles, got {late_peak}"
        );
        assert!(
            !voice.is_active(),
            "EnvNode TrigIn voice must retire cleanly after force_release"
        );
    }

    #[test]
    fn a_voice_started_again_is_struck_by_its_trigger_input_until_it_is_choked() {
        let sr = 24_000.0;
        let bank = SampleBank::default();
        let env_trig_zone = clocked_env_zone();
        let mut voice = sounding(sr, &spec(&env_trig_zone, 120.0), start(60, None));
        for _ in 0..1_920 {
            voice.next_frame(of(&bank));
        }
        voice.force_release();
        for _ in 0..12_000 {
            voice.next_frame(of(&bank));
            if !voice.is_active() {
                break;
            }
        }

        // Starting the same voice again must clear `stopped` and restore TrigIn bursts,
        // and choke() must likewise latch `stopped` and retire cleanly.
        voice
            .stage(&spec(&env_trig_zone, 120.0))
            .start(start(60, None));
        let mut retrigger_peak = 0.0_f32;
        for _ in 0..1_200 {
            retrigger_peak = retrigger_peak.max(voice.next_frame(of(&bank))[0].abs());
        }
        assert!(
            retrigger_peak > 0.2,
            "fresh trigger must clear EnvNode::stopped latch: {retrigger_peak}"
        );
        voice.choke();
        for _ in 0..12_000 {
            let _ = voice.next_frame(of(&bank));
            if !voice.is_active() {
                break;
            }
        }
        assert!(
            !voice.is_active(),
            "EnvNode TrigIn voice must retire cleanly after choke"
        );
    }
}
