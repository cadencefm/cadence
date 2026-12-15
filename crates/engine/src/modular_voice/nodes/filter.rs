//! A voice's filter module: the filter stage, tuned to where the voice moves its cutoff.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::filter::{filter_velocity_mod, FilterMode, FilterStage, LOWEST_CUTOFF_HZ};
use cadence_dsp::rate::control_stride_mask;
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::smooth::{smooth_step, LogSmoother};
use cadence_sound::instrument::FilterModule;

/// How often, at most, the filter follows a cutoff that a cable moves, in hertz.
const FILTER_CV_RATE_HZ: f64 = 12_000.0;
/// How far a cable must move the cutoff, in octaves, to be followed at once.
const BIG_CV_JUMP_OCTAVES: f64 = 0.25;

/// The amounts of a filter that a voice moves from frame to frame, but for the cutoff,
/// which moves in octaves. What mode it is in, its stage keeps.
#[derive(Clone, Copy, Debug)]
struct Amounts {
    resonance: f32,
    drive: f32,
    key_tracking: f32,
    vel_amount: f32,
    mix: f32,
}

impl Amounts {
    #[inline]
    fn of(module: &FilterModule) -> Self {
        Self {
            resonance: module.resonance,
            drive: module.drive,
            key_tracking: module.key_tracking,
            vel_amount: module.vel_amount,
            mix: module.mix,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct FilterNode {
    target: FilterModule,
    /// The amounts as far as they have come towards the target's.
    reached: Amounts,
    /// The cutoff as far as it has come towards the target's.
    cutoff: LogSmoother,
    stage: FilterStage,
    last_cv_octaves: f64,
    cv_sub_counter: u32,
    cv_subrate_mask: u32,
    has_cv: bool,
}

impl FilterNode {
    #[inline]
    pub(super) fn new(params: FilterModule, sample_rate: f64) -> Self {
        let cutoff_hz = f64::from(params.cutoff_hz);
        Self {
            target: params,
            reached: Amounts::of(&params),
            cutoff: LogSmoother::new(cutoff_hz, LOWEST_CUTOFF_HZ),
            stage: FilterStage::new(sample_rate, params.mode, cutoff_hz, params.resonance),
            last_cv_octaves: f64::NAN,
            cv_sub_counter: 0,
            cv_subrate_mask: control_stride_mask(sample_rate, FILTER_CV_RATE_HZ),
            has_cv: false,
        }
    }

    /// How much a note's velocity opens it when an envelope drives it: only an acid
    /// filter that takes velocity is opened so.
    #[inline]
    pub(in crate::modular_voice) fn accent_amount(&self) -> Option<f32> {
        let accented = self.target.mode == FilterMode::AcidLowPass && self.target.vel_amount > 0.0;
        accented.then_some(self.target.vel_amount)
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
        let set = self.target;
        if !ctx.carrying_on {
            self.reached = Amounts::of(&set);
        }
        self.cutoff.set_target(f64::from(set.cutoff_hz));
        if !ctx.carrying_on {
            self.cutoff.snap_to_target();
        }
        self.cv_subrate_mask = control_stride_mask(ctx.sample_rate, FILTER_CV_RATE_HZ);
        self.cv_sub_counter = 0;
        self.has_cv = ctx.has_cv;
        if !ctx.taking_over || self.stage.sample_rate() != ctx.sample_rate {
            // A voice that starts from nothing holds no sound, and is where it is set.
            let cutoff_hz = self.cutoff.current();
            self.stage = FilterStage::new(ctx.sample_rate, set.mode, cutoff_hz, set.resonance);
            self.last_cv_octaves = f64::NAN;
            return;
        }
        // One that takes over a sounding voice keeps the sound, and crosses over to
        // another mode.
        self.stage.set_mode(set.mode);
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        self.cutoff.step(s64);
        let (reached, target) = (&mut self.reached, &self.target);
        smooth_step(&mut reached.resonance, target.resonance, s32);
        smooth_step(&mut reached.drive, target.drive, s32);
        smooth_step(&mut reached.key_tracking, target.key_tracking, s32);
        smooth_step(&mut reached.vel_amount, target.vel_amount, s32);
        smooth_step(&mut reached.mix, target.mix, s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let at = self.reached;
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
            let key_oct = (ctx.note_pitch - 60.0) / 12.0 * f64::from(at.key_tracking);
            let vel_mod = filter_velocity_mod(
                self.stage.mode(),
                ctx.velocity,
                inputs.filter_env_level,
                at.vel_amount,
                at.resonance,
            );
            let moved = key_oct + cv_octaves + vel_mod.cutoff_octaves;
            self.stage
                .tune(self.cutoff.current(), moved, vel_mod.resonance);
        }
        let (drive, mix) = (f64::from(at.drive), f64::from(at.mix));
        self.stage.process(inputs.in_audio, drive, mix)
    }

    #[inline]
    fn is_tail_quiet(&self, _resonator_banks: &[ModalResonator]) -> bool {
        self.stage.quiet()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap_probe::assert_no_heap_operations;
    use crate::modular_voice::fixture::{
        acid_zone, build_zone, cable, dft_power, held_voice_following_an_edited_zone,
        lfo_swept_filter_zone, m, module, of, sounding, spec, start,
    };
    use crate::modular_voice::nodes::ModuleNode;
    use crate::modular_voice::{ModularVoice, Struck, VoiceStart};
    use cadence_dsp::osc::Waveform;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        Cable, EnvModule, InPort, Module, ModuleKind, ModuleParam, OutModule, PitchTracking,
        VcoModule, Zone,
    };

    fn filter(voice: &ModularVoice, slot: usize) -> &FilterNode {
        match &voice.nodes[slot] {
            ModuleNode::Filter(node) => node,
            _ => panic!("expected FilterNode at slot {slot}"),
        }
    }

    /// The next `frames` of a voice's left channel.
    fn heard(voice: &mut ModularVoice, bank: &SampleBank, frames: usize) -> Vec<f64> {
        (0..frames)
            .map(|_| f64::from(voice.next_frame(of(bank))[0]))
            .collect()
    }

    /// How bright a stretch of sound is: the power of how it moves from one frame to
    /// the next against its own, which rises with how high its partials lie and does
    /// not depend on how loud it is.
    fn brightness(sound: &[f64]) -> f64 {
        let moved: f64 = sound
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).powi(2))
            .sum();
        let power: f64 = sound.iter().map(|x| x * x).sum();
        moved / power
    }

    #[test]
    fn an_accented_note_sounds_brighter_through_an_acid_filter() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        let zone = acid_zone();
        let played = |velocity| {
            let note = VoiceStart {
                velocity: Struck::new(velocity),
                ..start(45, Some(4800))
            };
            let mut voice = sounding(&spec(&zone, sr, 120.0), note);
            brightness(&heard(&mut voice, &bank, 480))
        };
        let (plain, accented) = (played(0.70), played(0.98));
        assert!(
            accented > plain * 1.5,
            "an accent must open the filter: {plain} plain against {accented} accented"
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

    /// A zone of a steady tone through a filter: a sine of `level` at `hz` (1), the
    /// filter (2), the output (3), and `more` modules cabled by `cables` beside them. Its
    /// oscillator keeps its phase from one note to the next.
    fn tone_through(
        hz: f32,
        level: f32,
        filter: FilterModule,
        more: Vec<Module>,
        cables: Vec<Cable>,
    ) -> Zone {
        let mut modules = vec![
            module(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: hz,
                    level,
                    ..VcoModule::default()
                }),
            ),
            module(2, "Filter", ModuleKind::Filter(filter)),
            module(3, "Out", ModuleKind::Out(OutModule::default())),
        ];
        modules.extend(more);
        let mut all = vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
        ];
        all.extend(cables);
        let mut zone = build_zone(modules, all);
        let voice = zone.playing().voice();
        zone.set_voice(voice.with_phase_reset(false));
        zone
    }

    /// A steady 300 Hz tone through a filter in `mode` at 1 kHz.
    fn in_mode(mode: FilterMode) -> Zone {
        let filter = FilterModule {
            mode,
            cutoff_hz: 1_000.0,
            resonance: 0.5,
            ..FilterModule::default()
        };
        tone_through(300.0, 0.5, filter, vec![], vec![])
    }

    /// An envelope that opens at once and holds at its top.
    fn held(number: u16) -> Module {
        module(
            number,
            "Env",
            ModuleKind::Env(EnvModule {
                attack_ms: 0.2,
                decay_ms: 1.0,
                sustain: 1.0,
                ..EnvModule::default()
            }),
        )
    }

    /// The largest step from one frame to the next of a stretch of sound.
    fn largest_step(sound: &[f64]) -> f64 {
        sound
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f64::max)
    }

    /// The level of a stretch of sound, as the root of its mean square.
    fn level(sound: &[f64]) -> f64 {
        (sound.iter().map(|x| x * x).sum::<f64>() / sound.len() as f64).sqrt()
    }

    #[test]
    fn a_filter_that_changes_mode_under_a_sounding_note_crosses_over_to_it() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // How each mode is heard at rest: the largest step and the level of a stretch of
        // whole turns of the tone.
        let resting = FilterMode::ALL.map(|mode| {
            let mut voice = sounding(&spec(&in_mode(mode), sr, 120.0), start(60, None));
            heard(&mut voice, &bank, 4_800);
            let sound = heard(&mut voice, &bank, 4_800);
            (largest_step(&sound), level(&sound))
        });
        for (a, &(_, at_a)) in FilterMode::ALL.iter().zip(&resting) {
            for (b, &(_, at_b)) in FilterMode::ALL.iter().zip(&resting) {
                assert!(a == b || (at_a / at_b - 1.0).abs() > 0.03, "{a:?} {b:?}");
            }
        }
        for legato in [true, false] {
            for (from, &(from_step, _)) in FilterMode::ALL.iter().zip(&resting) {
                for (to, &(to_step, to_level)) in FilterMode::ALL.iter().zip(&resting) {
                    if from == to {
                        continue;
                    }
                    let mut voice = sounding(&spec(&in_mode(*from), sr, 120.0), start(60, None));
                    let mut sound = heard(&mut voice, &bank, 4_800);
                    voice
                        .stage(&spec(&in_mode(*to), sr, 120.0))
                        .take_over(start(60, None), legato);
                    sound.extend(heard(&mut voice, &bank, 7_200));
                    // A frame moves no further than the tone does in either mode, and a
                    // small share of the way between the two.
                    let step = largest_step(&sound[4_799..]);
                    let gentle = from_step.max(to_step) + 0.03 * to_level;
                    assert!(
                        step < gentle,
                        "{from:?} to {to:?}, legato {legato}: a step of {step} where {gentle} is the most"
                    );
                    // And it ends in the mode it was taken over in.
                    let tail = level(&sound[sound.len() - 2_400..]);
                    assert!(
                        (tail / to_level - 1.0).abs() < 0.005,
                        "{from:?} to {to:?}, legato {legato}: {tail} where {to_level} is"
                    );
                }
            }
        }
    }

    #[test]
    fn a_voice_taken_over_at_another_rate_filters_as_one_started_at_that_rate_does() {
        let bank = SampleBank::default();
        // A 6 kHz tone through a low-pass two octaves below it.
        let filter = FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 1_500.0,
            resonance: 0.0,
            ..FilterModule::default()
        };
        let zone = tone_through(6_000.0, 0.5, filter, vec![], vec![]);
        let power = |voice: &mut ModularVoice| {
            let sound = heard(voice, &bank, 19_200);
            level(&sound[9_600..])
        };
        let mut started = sounding(&spec(&zone, 96_000.0, 120.0), start(60, None));
        let mut taken = sounding(&spec(&zone, 48_000.0, 120.0), start(60, None));
        heard(&mut taken, &bank, 64);
        taken
            .stage(&spec(&zone, 96_000.0, 120.0))
            .take_over(start(62, None), true);
        // A filter left tuned for the other rate would sit an octave off, and pass the
        // tone some ten decibels louder.
        let change_db = 20.0 * (power(&mut taken) / power(&mut started)).log10();
        assert!(
            change_db.abs() < 0.1,
            "the tone came out {change_db} dB apart"
        );
    }

    #[test]
    fn a_filter_mixes_and_drives_what_it_is_given_as_far_as_it_is_set_to() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        let played = |zone: &Zone| {
            let mut voice = sounding(&spec(zone, sr, 120.0), start(60, None));
            heard(&mut voice, &bank, 9_600).split_off(4_800)
        };
        // A 2 kHz tone through a low-pass three octaves below it, mixed in not at all,
        // is heard as the tone with no filter.
        let closed = |mix| FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 250.0,
            resonance: 0.0,
            mix,
            ..FilterModule::default()
        };
        let straight = build_zone(
            vec![
                module(
                    1,
                    "VCO",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 2_000.0,
                        level: 0.5,
                        ..VcoModule::default()
                    }),
                ),
                module(3, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 3, InPort::In, 1.0)],
        );
        let tone = level(&played(&straight));
        let unmixed = level(&played(&tone_through(
            2_000.0,
            0.5,
            closed(0.0),
            vec![],
            vec![],
        )));
        let mixed = level(&played(&tone_through(
            2_000.0,
            0.5,
            closed(1.0),
            vec![],
            vec![],
        )));
        assert!((unmixed / tone - 1.0).abs() < 1e-6, "{unmixed} of {tone}");
        assert!(mixed < tone * 0.05, "{mixed} of {tone}");

        // A 200 Hz tone through an open filter driven hard gives its third harmonic, and
        // driven not at all gives none.
        let open = |drive| FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 18_000.0,
            resonance: 0.0,
            drive,
            ..FilterModule::default()
        };
        let third = |drive| {
            let sound = played(&tone_through(200.0, 0.5, open(drive), vec![], vec![]));
            dft_power(&sound, 600.0, sr) / dft_power(&sound, 200.0, sr)
        };
        assert!(third(0.0) < 1e-9, "{} undriven", third(0.0));
        assert!(third(1.0) > 1e-3, "{} driven", third(1.0));
    }

    #[test]
    fn a_filters_mix_and_drive_moved_under_a_sounding_note_glide_to_where_they_are_set() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // A slow tone, whose height is the moment each is moved at.
        let slow = |filter| tone_through(20.0, 0.5, filter, vec![], vec![]);
        let at_height = {
            let mut voice = sounding(
                &spec(&slow(FilterModule::default()), sr, 120.0),
                start(60, None),
            );
            let sound = heard(&mut voice, &bank, 7_200);
            (4_800..7_200)
                .max_by(|&a, &b| sound[a].abs().total_cmp(&sound[b].abs()))
                .unwrap_or(4_800)
        };
        // Through a high-pass that takes the tone away, mixed in in full and then not at
        // all; and through an open low-pass, driven not at all and then in full.
        let high = FilterModule {
            mode: FilterMode::HighPass,
            cutoff_hz: 2_000.0,
            resonance: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        };
        let open = FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 18_000.0,
            resonance: 0.0,
            drive: 0.0,
            ..FilterModule::default()
        };
        for (from, param, to, there) in [
            (
                high,
                ModuleParam::Mix,
                0.0,
                FilterModule { mix: 0.0, ..high },
            ),
            (
                open,
                ModuleParam::Drive,
                1.0,
                FilterModule { drive: 1.0, ..open },
            ),
        ] {
            let mut voice = sounding(&spec(&slow(from), sr, 120.0), start(60, None));
            let mut sound = heard(&mut voice, &bank, at_height);
            voice.dial(m(2), param, param.spec().normalize(to));
            sound.extend(heard(&mut voice, &bank, 19_200 - at_height));
            let step = largest_step(&sound[at_height - 1..]);
            assert!(step < 0.01, "{param:?}: a step of {step}");
            // It arrives: it is heard as a voice set there from the start.
            let mut set = sounding(&spec(&slow(there), sr, 120.0), start(60, None));
            let arrived = heard(&mut set, &bank, 19_200);
            for n in 14_400..19_200 {
                assert!(
                    (sound[n] - arrived[n]).abs() < 1e-6,
                    "{param:?}: frame {n}: {} where {} is",
                    sound[n],
                    arrived[n]
                );
            }
        }
    }

    #[test]
    fn an_accent_raises_an_acid_filters_resonance_as_well_as_its_cutoff() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // A low tone through an acid filter that an envelope holding at its top sweeps
        // by nothing but its accent.
        let acid = |cutoff_hz, resonance, vel_amount| {
            let filter = FilterModule {
                mode: FilterMode::AcidLowPass,
                cutoff_hz,
                resonance,
                vel_amount,
                ..FilterModule::default()
            };
            tone_through(
                110.0,
                0.05,
                filter,
                vec![held(4)],
                vec![cable(3, 4, 2, InPort::Cv, 0.0)],
            )
        };
        let note = VoiceStart {
            velocity: Struck::new(1.0),
            ..start(60, None)
        };
        let played = |zone: &Zone| {
            let mut voice = sounding(&spec(zone, sr, 120.0), note);
            heard(&mut voice, &bank, 9_600).split_off(4_800)
        };
        // Accented, it is heard as the filter set where the accent takes it.
        let accent = filter_velocity_mod(FilterMode::AcidLowPass, 1.0, 1.0, 4.0, 0.6);
        assert!(
            accent.resonance > 0.7 && accent.cutoff_octaves > 1.0,
            "{accent:?}"
        );
        let accented = played(&acid(400.0, 0.6, 4.0));
        let moved = 400.0 * 2.0_f64.powf(accent.cutoff_octaves);
        let there = played(&acid(moved as f32, accent.resonance, 0.0));
        let apart: Vec<f64> = accented.iter().zip(&there).map(|(a, b)| a - b).collect();
        assert!(
            level(&apart) < level(&there) * 1e-3,
            "{} apart in {}",
            level(&apart),
            level(&there)
        );
    }

    #[test]
    fn a_filter_is_moved_by_any_number_of_octaves_up_to_the_top_of_its_range() {
        // At a rate whose top is more than twelve octaves above the bottom of a filter's
        // range, a 20 kHz tone through a high-pass that two envelopes and its key tracking
        // push fourteen octaves up.
        let sr = 384_000.0;
        let bank = SampleBank::default();
        let pushed = |cutoff_hz| {
            let filter = FilterModule {
                mode: FilterMode::HighPass,
                cutoff_hz,
                resonance: 0.0,
                key_tracking: 1.0,
                ..FilterModule::default()
            };
            let zone = tone_through(
                20_000.0,
                0.3,
                filter,
                vec![held(4), held(5)],
                vec![
                    cable(3, 4, 2, InPort::Cv, 6.0),
                    cable(4, 5, 2, InPort::Cv, 6.0),
                ],
            );
            let mut voice = sounding(&spec(&zone, sr, 120.0), start(84, None));
            level(&heard(&mut voice, &bank, 38_400)[19_200..])
        };
        // From the bottom of its range it reaches the top, as it does from the top.
        let (from_bottom, from_top) = (pushed(20.0), pushed(20_000.0));
        assert!(
            (from_bottom / from_top - 1.0).abs() < 1e-3,
            "{from_bottom} from the bottom where {from_top} is from the top"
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
