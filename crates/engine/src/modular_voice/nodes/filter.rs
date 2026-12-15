//! A voice's filter module: the filter stage, tuned to where the voice moves its cutoff.

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule};
use cadence_dsp::filter::{filter_velocity_mod, FilterMode, FilterStage, Tuning, LOWEST_CUTOFF_HZ};
use cadence_dsp::pitch::semitones_to_octaves;
use cadence_dsp::rate::control_stride_mask;
use cadence_dsp::resonator::ModalResonator;
use cadence_dsp::smooth::{smooth_step, LogSmoother};
use cadence_sound::instrument::FilterModule;

/// How often the filter follows a cutoff that a cable is moving, in hertz. It is tuned
/// at the voice's control rate as well, whether the cable moves or not, and at once
/// when the cable jumps [`BIG_CV_JUMP_OCTAVES`].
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
    /// Where a cable moved the cutoff when the stage was last tuned, in octaves.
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
            last_cv_octaves: 0.0,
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
        if !ctx.taking_over || !self.stage.runs_at(ctx.sample_rate) {
            // A voice that starts from nothing holds no sound, and is where it is set.
            let cutoff_hz = self.cutoff.current();
            self.stage = FilterStage::new(ctx.sample_rate, set.mode, cutoff_hz, set.resonance);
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
        // The voice's first frame after any note starts is a control tick, so the stage
        // is tuned there wherever a cable has the cutoff.
        let cv_delta = (cv_octaves - self.last_cv_octaves).abs();
        let sub_tick = self.cv_sub_counter == 0;
        let big_jump = self.has_cv && cv_delta >= BIG_CV_JUMP_OCTAVES;
        let need_update =
            ctx.control_tick || big_jump || (self.has_cv && sub_tick && cv_delta > 0.0);
        self.cv_sub_counter = if need_update {
            1 & self.cv_subrate_mask
        } else {
            self.cv_sub_counter.wrapping_add(1) & self.cv_subrate_mask
        };
        if need_update {
            self.last_cv_octaves = cv_octaves;
            let key_oct = semitones_to_octaves(ctx.note_pitch - 60.0) * f64::from(at.key_tracking);
            let (velocity, env_level) = (ctx.velocity, inputs.filter_env_level);
            self.stage.tune(self.cutoff.current(), |mode| {
                let by_velocity =
                    filter_velocity_mod(mode, velocity, env_level, at.vel_amount, at.resonance);
                Tuning {
                    octaves: key_oct + cv_octaves + by_velocity.octaves,
                    resonance: by_velocity.resonance,
                }
            });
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
        acid_zone, build_zone, cable, dft_power, held_voice_following_an_edited_zone, m, module,
        of, sounding, spec, start,
    };
    use crate::modular_voice::nodes::ModuleNode;
    use crate::modular_voice::{ModularVoice, Struck, VoiceStart};
    use cadence_dsp::osc::Waveform;
    use cadence_dsp::smooth::one_pole_coeff_ms;
    use cadence_dsp::tempo::Bpm;
    use cadence_playback::samples::SampleBank;
    use cadence_sound::instrument::{
        Cable, EnvModule, InPort, LfoModule, LfoShape, Module, ModuleKind, ModuleParam, OutModule,
        PitchTracking, VcoModule, Zone,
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
    fn a_filter_leaving_the_path_is_tuned_for_its_own_mode_until_it_has_gone() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // A low tone through a filter that velocity moves by four octaves at most, under
        // an envelope that holds at its top: the acid mode by its accent, the others
        // by velocity alone, so the two tune the cutoff far apart.
        let zone = |mode| {
            let filter = FilterModule {
                mode,
                cutoff_hz: 400.0,
                resonance: 0.6,
                vel_amount: 4.0,
                ..FilterModule::default()
            };
            tone_through(
                220.0,
                0.3,
                filter,
                vec![held(4)],
                vec![cable(3, 4, 2, InPort::Cv, 0.0)],
            )
        };
        for velocity in [0.85, 1.0] {
            let note = VoiceStart {
                velocity: Struck::new(velocity),
                ..start(60, None)
            };
            let resting = |mode| {
                let mut voice = sounding(&spec(&zone(mode), sr, 120.0), note);
                heard(&mut voice, &bank, 4_800);
                let sound = heard(&mut voice, &bank, 4_800);
                (largest_step(&sound), level(&sound))
            };
            for (from, to) in [
                (FilterMode::LowPass, FilterMode::AcidLowPass),
                (FilterMode::AcidLowPass, FilterMode::LowPass),
                (FilterMode::HighPass, FilterMode::AcidLowPass),
                (FilterMode::AcidLowPass, FilterMode::LowPass6),
            ] {
                let ((from_step, _), (to_step, to_level)) = (resting(from), resting(to));
                let mut voice = sounding(&spec(&zone(from), sr, 120.0), note);
                let mut sound = heard(&mut voice, &bank, 9_600);
                voice
                    .stage(&spec(&zone(to), sr, 120.0))
                    .take_over(note, true);
                sound.extend(heard(&mut voice, &bank, 960));
                let step = largest_step(&sound[9_599..]);
                let gentle = from_step.max(to_step) + 0.03 * to_level;
                assert!(
                    step < gentle,
                    "{from:?} to {to:?} at {velocity}: a step of {step} where {gentle} is the most"
                );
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
        assert!(accent.resonance > 0.7 && accent.octaves > 1.0, "{accent:?}");
        let accented = played(&acid(400.0, 0.6, 4.0));
        let moved = 400.0 * 2.0_f64.powf(accent.octaves);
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

    /// The filter a cable moves in these tests: a low-pass at 1 kHz.
    fn low_pass() -> FilterModule {
        FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 1_000.0,
            resonance: 0.5,
            ..FilterModule::default()
        }
    }

    /// The tone these tests filter, at frame `n` at `sr`.
    fn tone_at(n: usize, sr: f64) -> f64 {
        (std::f64::consts::TAU * 1_100.0 * n as f64 / sr).sin() * 0.4
    }

    /// Starts a note on a voice's filter at `sr`, with a cable into its cutoff, from
    /// rest or taking over the note it plays.
    fn strike(node: &mut FilterNode, sr: f64, taking_over: bool) {
        let ctx = TriggerCtx {
            sample_rate: sr,
            bpm: Bpm::DEFAULT,
            module: m(2),
            base_seed: 1,
            clock: 0.0,
            vel: 0.8,
            target_note_pitch: 60.0,
            target_rack_tune: 0.0,
            phase_reset: true,
            taking_over,
            carrying_on: false,
            has_fm_in: false,
            has_trig_in: false,
            has_cv: true,
            acid_vel_amount: None,
        };
        let mut state = TriggerState {
            resonator_banks: &mut [],
            next_res_bank: 0,
        };
        node.on_trigger(&ctx, &mut state);
    }

    /// `frames` of the tone through a voice's filter at `sr` whose cutoff a cable moves
    /// to `cv(n)` octaves at frame `n`, the voice's control ticks falling every
    /// `control` frames, and its cutoff dialled to `dialled` at frame `dial_at`.
    fn through_the_node(
        node: &mut FilterNode,
        sr: f64,
        cv: &dyn Fn(usize) -> f64,
        control: usize,
        dial: (usize, f32),
        frames: usize,
    ) -> Vec<f64> {
        let mut heard = vec![0.0; frames];
        play_into(node, sr, cv, control, dial, &mut heard);
        heard
    }

    /// As [`through_the_node`], into `heard`.
    fn play_into(
        node: &mut FilterNode,
        sr: f64,
        cv: &dyn Fn(usize) -> f64,
        control: usize,
        (dial_at, dialled): (usize, f32),
        heard: &mut [f64],
    ) {
        let bank = SampleBank::default();
        let glide = one_pole_coeff_ms(5.0, sr);
        for (n, out) in heard.iter_mut().enumerate() {
            *out = {
                if n == dial_at {
                    node.target().cutoff_hz = dialled;
                    node.sync_target_logs();
                }
                node.smooth_step(glide);
                let inputs = NodeInputs {
                    in_audio: [tone_at(n, sr); 2],
                    cv_stereo: [cv(n); 2],
                    ..NodeInputs::default()
                };
                let mut ctx = ProcessCtx {
                    sample_rate: sr,
                    bpm: Bpm::DEFAULT,
                    note_pitch: 60.0,
                    rack_tune: 0.0,
                    velocity: 0.8,
                    zone_pan: 0.0,
                    control_tick: n.is_multiple_of(control),
                    use_fallback_gate: false,
                    fallback_env: 1.0,
                    bank: &bank,
                    preview: None,
                    resonator_banks: &mut [],
                };
                node.process(&inputs, &mut ctx)[0]
            };
        }
    }

    /// The same frames through a stage made as a note makes a voice's filter, with its
    /// cutoff gliding as the voice glides it, tuned to the cutoff moved by `cv(n)`
    /// octaves on the frames `tuned` says.
    fn by_hand(
        sr: f64,
        cv: &dyn Fn(usize) -> f64,
        tuned: &dyn Fn(usize) -> bool,
        (dial_at, dialled): (usize, f32),
        frames: usize,
    ) -> Vec<f64> {
        let mut cutoff = LogSmoother::new(1_000.0, LOWEST_CUTOFF_HZ);
        cutoff.set_target(1_000.0);
        cutoff.snap_to_target();
        let mut stage = FilterStage::new(sr, FilterMode::LowPass, cutoff.current(), 0.5);
        let glide = one_pole_coeff_ms(5.0, sr);
        (0..frames)
            .map(|n| {
                if n == dial_at {
                    cutoff.set_target(f64::from(dialled));
                }
                cutoff.step(glide);
                if tuned(n) {
                    let moved = Tuning {
                        octaves: cv(n),
                        resonance: 0.5,
                    };
                    stage.tune(cutoff.current(), |_| moved);
                }
                stage.process([tone_at(n, sr); 2], 0.0, 1.0)[0]
            })
            .collect()
    }

    /// A cutoff left where it is.
    const LEFT: (usize, f32) = (usize::MAX, 1_000.0);

    #[test]
    fn a_cable_that_jumps_a_quarter_of_an_octave_moves_the_filter_on_that_frame() {
        let sr = 48_000.0;
        // The voice's control ticks every sixteenth frame; the jump comes on the
        // twenty-first.
        for (jump, tuned_on) in [(0.25, 21), (-0.25, 21), (3.0, 21), (0.24, 24), (-0.24, 24)] {
            let cv = move |n: usize| if n < 21 { 0.0 } else { jump };
            let mut node = FilterNode::new(low_pass(), sr);
            strike(&mut node, sr, false);
            let heard = through_the_node(&mut node, sr, &cv, 16, LEFT, 1_000);
            let tuned = move |n: usize| n.is_multiple_of(16) || n == tuned_on;
            // A smaller one waits for the next twelve-thousandth of a second.
            assert!(
                heard == by_hand(sr, &cv, &tuned, LEFT, 1_000),
                "a jump of {jump} octaves"
            );
        }
    }

    #[test]
    fn a_cable_that_moves_at_all_moves_the_filter_twelve_thousand_times_a_second() {
        // Every fourth frame at 48 kHz, to the nearest whole power of two of frames.
        for (sr, every) in [
            (8_000.0, 1),
            (44_100.0, 4),
            (48_000.0, 4),
            (96_000.0, 8),
            (192_000.0, 16),
        ] {
            for per_frame in [1e-7, 1e-3, -2e-3] {
                let cv = move |n: usize| n.saturating_sub(40) as f64 * per_frame;
                let mut node = FilterNode::new(low_pass(), sr);
                strike(&mut node, sr, false);
                let heard = through_the_node(&mut node, sr, &cv, every * 4, LEFT, 2_000);
                let tuned = move |n: usize| n.is_multiple_of(every);
                assert!(
                    heard == by_hand(sr, &cv, &tuned, LEFT, 2_000),
                    "at {sr}, moving {per_frame} octaves a frame"
                );
            }
        }
    }

    #[test]
    fn a_filter_whose_cable_is_still_is_tuned_at_the_voices_control_rate() {
        let sr = 48_000.0;
        let still = |_: usize| 0.5;
        let dialled = (100, 4_000.0);
        let mut node = FilterNode::new(low_pass(), sr);
        strike(&mut node, sr, false);
        let heard = through_the_node(&mut node, sr, &still, 16, dialled, 2_000);
        let tuned = |n: usize| n.is_multiple_of(16);
        assert!(heard == by_hand(sr, &still, &tuned, dialled, 2_000));
    }

    #[test]
    fn a_filter_taken_over_at_another_rate_follows_its_cable_at_that_rate_without_the_heap() {
        let cv = |n: usize| n.saturating_sub(40) as f64 * 1e-3;
        let mut node = FilterNode::new(low_pass(), 48_000.0);
        strike(&mut node, 48_000.0, false);
        through_the_node(&mut node, 48_000.0, &cv, 16, LEFT, 500);
        for (sr, every) in [(96_000.0, 8), (192_000.0, 16), (44_100.0, 4)] {
            let mut heard = vec![0.0; 2_000];
            assert_no_heap_operations(|| {
                strike(&mut node, sr, true);
                play_into(&mut node, sr, &cv, every * 4, LEFT, &mut heard);
            });
            let tuned = move |n: usize| n.is_multiple_of(every);
            assert!(heard == by_hand(sr, &cv, &tuned, LEFT, 2_000), "at {sr}");
        }
    }

    #[test]
    fn a_cable_into_the_cutoff_moves_the_filter_from_the_first_frame_of_any_note() {
        let sr = 48_000.0;
        let bank = SampleBank::default();
        // A square wave that holds at its top for ten seconds, cabled two octaves into a
        // filter at 300 Hz; and the filter at 1.2 kHz with nothing on that cable.
        let zone = |cutoff_hz, octaves| {
            let filter = FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz,
                resonance: 0.5,
                ..FilterModule::default()
            };
            let square = module(
                4,
                "LFO",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Square,
                    rate_hz: 0.05,
                    retrigger: true,
                    bipolar: true,
                    ..LfoModule::default()
                }),
            );
            tone_through(
                3_000.0,
                0.5,
                filter,
                vec![square],
                vec![cable(3, 4, 2, InPort::Cv, octaves)],
            )
        };
        let (moved, set) = (zone(300.0, 2.0), zone(1_200.0, 0.0));
        let first = |voice: &mut ModularVoice| heard(voice, &bank, 64);
        let alike = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
        // From rest.
        let mut cabled = sounding(&spec(&moved, sr, 120.0), start(60, None));
        let mut uncabled = sounding(&spec(&set, sr, 120.0), start(60, None));
        assert!(
            alike(&first(&mut cabled), &first(&mut uncabled)),
            "from rest"
        );
        // Taking over a sounding note partway between two of the voice's control ticks.
        let under = zone(300.0, 0.0);
        for voice in [&mut cabled, &mut uncabled] {
            voice
                .stage(&spec(&under, sr, 120.0))
                .take_over(start(60, None), false);
            heard(voice, &bank, 37);
        }
        cabled
            .stage(&spec(&moved, sr, 120.0))
            .take_over(start(60, None), false);
        uncabled
            .stage(&spec(&set, sr, 120.0))
            .take_over(start(60, None), false);
        assert!(
            alike(&first(&mut cabled), &first(&mut uncabled)),
            "taking over"
        );
    }
}
