//! The transforms: what each needs of its input, how long its output takes to come
//! round, and its settings.
//!
//! Everything that differs from one transform to the next is stated once, on
//! [`TransformKind`]. Typing a graph, checking a node and reading or writing a setting
//! are each written once against that table.

use super::kind::{Kind, Need, Side, Sides, ValueUnit, DEGREES};
use crate::measures;
use cadence_music::note::{NoteGate, Velocity};
use cadence_notation::name::Name;
use cadence_notation::spec::{Param, Refusal, Span, Spec, Step};
use cadence_notation::unit;
use cadence_sound::param::ParamError;

/// The most inputs a transform that combines its inputs takes, its main one included.
pub const MAX_COMBINE_INPUTS: usize = 16;

/// The fewest semitones a fold window spans, both ends included: every pitch class.
const FOLD_WINDOW: u8 = 11;

/// What a control transform calls the control it locks. The rack a lane plays decides
/// which of its controls answers to the name.
pub type ControlName = Name<120>;

cadence_notation::define_choice_enum! {
    /// The order an arpeggio takes the notes of a chord in.
    pub enum ArpMode [array] {
        Up => ("up", "up", ["u"]),
        Down => ("down", "down", ["dn", "d"]),
        UpDown => ("up_down", "up-down", ["updown", "ud", "pingpong"]),
        Random => ("random", "random", ["rand", "rnd", "r"]),
    }
}

cadence_notation::define_choice_enum! {
    /// Which transform, apart from its settings.
    pub enum TransformKind {
        Follow => ("follow", "Follow"),
        Mask => ("mask", "Mask"),
        Transpose => ("transpose", "Transpose"),
        Velocity => ("velocity", "Velocity"),
        Shape => ("shape", "Shape"),
        Control => ("control", "Control"),
        NotesFromValues => ("notes_from_values", "Notes from values"),
        TimeScale => ("time_scale", "Time scale"),
        Swing => ("swing", "Swing"),
        Ratchet => ("ratchet", "Ratchet"),
        Shift => ("shift", "Shift"),
        Reverse => ("reverse", "Reverse"),
        Chance => ("chance", "Chance"),
        Every => ("every", "Every"),
        Arp => ("arp", "Arp"),
        RangeFold => ("range_fold", "Range fold"),
        Concat => ("concat", "Concat"),
        Stack => ("stack", "Stack"),
    }
}

impl TransformKind {
    /// What it needs of its main input.
    pub const fn needs(self) -> Need {
        match self {
            Self::TimeScale | Self::Shift | Self::Reverse | Self::Every | Self::Concat => {
                Need::Time
            }
            Self::Chance | Self::Stack => Need::Occurrences,
            Self::Transpose => Need::Pitch,
            Self::Velocity => Need::Level,
            Self::Follow
            | Self::Mask
            | Self::Shape
            | Self::Control
            | Self::Swing
            | Self::Ratchet
            | Self::Arp
            | Self::RangeFold => Need::Notes,
            Self::NotesFromValues => Need::Curve(ValueUnit::Degrees),
        }
    }

    /// The side inputs it takes.
    pub const fn sides(self) -> Sides {
        match self {
            Self::Follow => Sides::one(Side::Curve(ValueUnit::Degrees)),
            Self::Control => Sides::one(Side::Curve(ValueUnit::Normalized)),
            Self::Shape => Sides {
                each: Side::Curve(ValueUnit::Normalized),
                at_least: 1,
                at_most: 2,
            },
            Self::Mask | Self::NotesFromValues => Sides::one(Side::Gate),
            Self::Every => Sides::one(Side::Same),
            Self::Concat | Self::Stack => Sides {
                each: Side::Same,
                at_least: 0,
                at_most: MAX_COMBINE_INPUTS - 1,
            },
            Self::Transpose
            | Self::Velocity
            | Self::TimeScale
            | Self::Swing
            | Self::Ratchet
            | Self::Shift
            | Self::Reverse
            | Self::Chance
            | Self::Arp
            | Self::RangeFold => Sides::NONE,
        }
    }

    /// Whether it yields what its main input is, changed: every transform but the one
    /// that makes notes of a curve.
    pub const fn passes_on(self) -> bool {
        !matches!(self, Self::NotesFromValues)
    }

    /// What it yields from a main input of this kind.
    pub const fn yields(self, main: Kind) -> Kind {
        if self.passes_on() {
            main
        } else {
            Kind::Notes
        }
    }

    /// Whether it may be switched off in place, passing its main input through.
    pub const fn bypassable(self) -> bool {
        !matches!(
            self,
            Self::NotesFromValues | Self::TimeScale | Self::Every | Self::Concat | Self::Stack
        )
    }

    /// Its settings that are numbers, the one a dial is given first.
    pub const fn params(self) -> &'static [NodeParam] {
        match self {
            Self::Transpose => &[NodeParam::Transpose],
            Self::Velocity => &[NodeParam::Velocity],
            Self::Swing => &[NodeParam::SwingAmount],
            Self::Ratchet => &[NodeParam::RatchetCount],
            Self::Shift => &[NodeParam::ShiftSteps],
            Self::Chance => &[NodeParam::ChanceProb],
            Self::Arp => &[NodeParam::ArpRate],
            Self::RangeFold => &[NodeParam::RangeLow, NodeParam::RangeHigh],
            Self::NotesFromValues => &[
                NodeParam::DegreeOffset,
                NodeParam::NotesVel,
                NodeParam::NotesGate,
            ],
            Self::TimeScale => &[NodeParam::TimeNum, NodeParam::TimeDen],
            Self::Every => &[NodeParam::EveryInterval],
            Self::Follow
            | Self::Mask
            | Self::Shape
            | Self::Control
            | Self::Reverse
            | Self::Concat
            | Self::Stack => &[],
        }
    }
}

cadence_notation::define_choice_enum! {
    /// A setting of a transform that is a number. Each kind of transform has some.
    #[derive(PartialOrd, Ord)]
    pub enum NodeParam {
        Transpose => ("transpose", "Transpose", ["semitones", "semi", "st"]),
        Velocity => ("velocity", "Velocity", ["vel", "scale", "velocity_scale"]),
        SwingAmount => ("swing_amount", "Swing", ["swing", "amount"]),
        RatchetCount => ("ratchet_count", "Ratchet", ["ratchet", "count"]),
        ShiftSteps => ("shift_steps", "Shift", ["shift", "steps"]),
        ChanceProb => ("chance_prob", "Chance", ["chance", "probability", "prob"]),
        ArpRate => ("arp_rate", "Arp Rate", ["arp", "rate"]),
        RangeLow => ("range_low", "Range Low", ["low", "low_midi"]),
        RangeHigh => ("range_high", "Range High", ["high", "high_midi"]),
        DegreeOffset => ("degree_offset", "Degree Offset", ["degree", "offset"]),
        NotesVel => ("notes_vel", "Notes Velocity", ["note_vel", "notes_velocity"]),
        NotesGate => ("notes_gate", "Notes Gate", ["note_gate", "gate"]),
        TimeNum => ("time_num", "Time ×", ["num", "numerator"]),
        TimeDen => ("time_den", "Time ÷", ["den", "denominator"]),
        EveryInterval => ("every_interval", "Every", ["every", "interval"]),
    }
}

/// A share from nothing to all, in steps of five hundredths.
const fn share(rest: f32) -> Spec<'static> {
    Spec::linear(
        0.0,
        1.0,
        &unit::Percent::PLAIN,
        Step::quanta(100.0, 5.0, 15.0),
    )
    .resting_at(rest)
}

/// A whole multiple.
const fn multiple(high: f32, coarse: f32) -> Spec<'static> {
    Spec::whole(1.0, high, &unit::Multiplier, Step::whole(coarse)).resting_at(1.0)
}

/// One end of a fold window, an octave at a coarse step.
const fn fold_end(rest: f32) -> Spec<'static> {
    Spec::whole(0.0, 127.0, &unit::Note, Step::whole(12.0)).resting_at(rest)
}

impl Param for NodeParam {
    fn spec(self) -> &'static Spec<'static> {
        NodeParam::spec(self)
    }
}

impl NodeParam {
    /// What its value may be.
    pub const fn spec(self) -> &'static Spec<'static> {
        match self {
            Self::Transpose => const { &measures::TRANSPOSE },
            Self::Velocity => const { &measures::DYNAMICS },
            Self::SwingAmount => const { &measures::SWING },
            Self::RatchetCount => const { &multiple(8.0, 2.0) },
            Self::ShiftSteps => {
                const { &Spec::whole(-64.0, 64.0, &unit::Shift, Step::whole(4.0)).resting_at(0.0) }
            }
            Self::ChanceProb => const { &share(1.0) },
            Self::ArpRate => const { &multiple(4.0, 1.0) },
            Self::RangeLow => const { &fold_end(36.0) },
            Self::RangeHigh => const { &fold_end(84.0) },
            Self::DegreeOffset => {
                const {
                    &Spec::whole(
                        *DEGREES.start() as f32,
                        *DEGREES.end() as f32,
                        &unit::ScaleDegrees,
                        Step::whole(7.0),
                    )
                    .resting_at(0.0)
                }
            }
            Self::NotesVel => {
                const {
                    &Spec::linear(
                        Velocity::MIN.as_f32(),
                        Velocity::MAX.as_f32(),
                        &unit::Percent::PLAIN,
                        Step::quanta(100.0, 5.0, 15.0),
                    )
                    .resting_at(Velocity::DEFAULT.as_f32())
                }
            }
            Self::NotesGate => {
                const {
                    &Spec::logarithmic(
                        NoteGate::MIN.as_f32(),
                        NoteGate::MAX.as_f32(),
                        &unit::Steps,
                        Step::ratio(1.15, 1.5),
                    )
                    .resting_at(NoteGate::DEFAULT.as_f32())
                }
            }
            Self::TimeNum | Self::TimeDen => const { &multiple(16.0, 4.0) },
            Self::EveryInterval => {
                const { &Spec::whole(2.0, 64.0, &unit::Plain::COUNT, Step::whole(4.0)).resting_at(2.0) }
            }
        }
    }

    /// Whether changing it changes how long its node takes to come round. Such a setting
    /// is set by an edit and is never driven while the song plays.
    pub const fn is_structural(self) -> bool {
        matches!(self, Self::TimeNum | Self::TimeDen | Self::EveryInterval)
    }
}

/// A transform with its settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Transform {
    /// Moves degree notes by a degree curve.
    Follow,
    /// Passes notes only where its side input sounds.
    Mask,
    /// Moves notes by semitones.
    Transpose { semitones: i16 },
    /// Plays notes harder or softer by a constant share.
    Velocity { scale: f32 },
    /// Sets each note's velocity from a curve, and its gate from a second.
    Shape,
    /// Locks a control of the rack to a curve, note by note.
    Control { target: ControlName },
    /// Makes notes of a degree curve wherever its side input sounds.
    NotesFromValues {
        degree_offset: i16,
        velocity: Velocity,
        gate: NoteGate,
    },
    /// Stretches time by `num / den`.
    TimeScale { num: u16, den: u16 },
    /// Delays every second sixteenth by a share of a step.
    Swing { amount: f32 },
    /// Splits every hit into evenly spaced retriggers.
    Ratchet { count: u8 },
    /// Moves everything later or earlier by whole steps.
    Shift { steps: i32 },
    /// Plays its input backwards over its period.
    Reverse,
    /// Keeps each occurrence with a probability, the same way every time for one seed.
    Chance { probability: f32, seed: u32 },
    /// Plays its main input, and its side input every `interval`-th time round.
    Every { interval: u16 },
    /// Spreads a held chord into single notes, `rate` to the step.
    Arp { mode: ArpMode, rate: u8 },
    /// Folds notes by octaves into a window of pitches.
    RangeFold { low_midi: u8, high_midi: u8 },
    /// Plays its inputs one after another.
    Concat,
    /// Plays its inputs at once.
    Stack,
}

/// Which field of which transform each parameter names, and how the field holds a number.
macro_rules! settings {
    ($( $variant:ident . $field:ident : $param:ident as $how:ident ),+ $(,)?) => {
        impl Transform {
            /// The value of one of its settings. Nothing when it has no such setting.
            pub fn param(&self, param: NodeParam) -> Option<f32> {
                match (self, param) {
                    $( (Self::$variant { $field, .. }, NodeParam::$param) => {
                        Some(settings!(@read $how $field))
                    } )+
                    _ => None,
                }
            }

            /// Stores a value its specification has accepted.
            fn store(&mut self, param: NodeParam, value: f32) {
                match (self, param) {
                    $( (Self::$variant { $field, .. }, NodeParam::$param) => {
                        settings!(@write $how $field value)
                    } )+
                    _ => {}
                }
            }
        }
    };
    (@read whole $field:ident) => { *$field as f32 };
    (@read real $field:ident) => { *$field };
    (@read velocity $field:ident) => { $field.as_f32() };
    (@read gate $field:ident) => { $field.as_f32() };
    (@write whole $field:ident $value:ident) => { *$field = $value.round() as _ };
    (@write real $field:ident $value:ident) => { *$field = $value };
    (@write velocity $field:ident $value:ident) => { *$field = Velocity::clamped($value) };
    (@write gate $field:ident $value:ident) => { *$field = NoteGate::clamped($value) };
}

settings! {
    Transpose.semitones: Transpose as whole,
    Velocity.scale: Velocity as real,
    Swing.amount: SwingAmount as real,
    Ratchet.count: RatchetCount as whole,
    Shift.steps: ShiftSteps as whole,
    Chance.probability: ChanceProb as real,
    Arp.rate: ArpRate as whole,
    RangeFold.low_midi: RangeLow as whole,
    RangeFold.high_midi: RangeHigh as whole,
    NotesFromValues.degree_offset: DegreeOffset as whole,
    NotesFromValues.velocity: NotesVel as velocity,
    NotesFromValues.gate: NotesGate as gate,
    TimeScale.num: TimeNum as whole,
    TimeScale.den: TimeDen as whole,
    Every.interval: EveryInterval as whole,
}

impl Transform {
    /// Which transform this is.
    pub const fn kind(&self) -> TransformKind {
        match self {
            Self::Follow => TransformKind::Follow,
            Self::Mask => TransformKind::Mask,
            Self::Transpose { .. } => TransformKind::Transpose,
            Self::Velocity { .. } => TransformKind::Velocity,
            Self::Shape => TransformKind::Shape,
            Self::Control { .. } => TransformKind::Control,
            Self::NotesFromValues { .. } => TransformKind::NotesFromValues,
            Self::TimeScale { .. } => TransformKind::TimeScale,
            Self::Swing { .. } => TransformKind::Swing,
            Self::Ratchet { .. } => TransformKind::Ratchet,
            Self::Shift { .. } => TransformKind::Shift,
            Self::Reverse => TransformKind::Reverse,
            Self::Chance { .. } => TransformKind::Chance,
            Self::Every { .. } => TransformKind::Every,
            Self::Arp { .. } => TransformKind::Arp,
            Self::RangeFold { .. } => TransformKind::RangeFold,
            Self::Concat => TransformKind::Concat,
            Self::Stack => TransformKind::Stack,
        }
    }

    /// Sets one of its settings to a value its specification accepts. The ends of a fold
    /// window also keep an octave between them.
    pub fn set_param(&mut self, param: NodeParam, value: f32) -> Result<(), ParamError> {
        if self.param(param).is_none() {
            return Err(ParamError::Absent);
        }
        let value = param.spec().check(value)?;
        if let Self::RangeFold {
            low_midi,
            high_midi,
        } = self
        {
            let (low, high) = (f32::from(*low_midi), f32::from(*high_midi));
            let window = f32::from(FOLD_WINDOW);
            let allowed = match param {
                NodeParam::RangeLow => Span::new(0.0, high - window),
                _ => Span::new(low + window, 127.0),
            };
            if !allowed.contains(value) {
                return Err(Refusal::OutOfRange(allowed).into());
            }
        }
        self.store(param, value);
        Ok(())
    }

    /// The first of its settings its specification refuses, or that its fold window is
    /// narrower than an octave.
    pub fn unfit(&self) -> Option<Unfit> {
        for &param in self.kind().params() {
            let value = self.param(param)?;
            if let Err(refusal) = param.spec().check(value) {
                return Some(Unfit::Setting { param, refusal });
            }
        }
        match self {
            Self::RangeFold {
                low_midi,
                high_midi,
            } if high_midi.saturating_sub(*low_midi) < FOLD_WINDOW => Some(Unfit::FoldWindow),
            _ => None,
        }
    }

    /// Whether it does the same every time its inputs come round. A chance and an
    /// arpeggio in random order draw by the clock, which does not come round.
    pub const fn repeats(&self) -> bool {
        !matches!(
            self,
            Self::Chance { .. }
                | Self::Arp {
                    mode: ArpMode::Random,
                    ..
                }
        )
    }

    /// How many steps its output takes to come round, given its inputs' periods. Nothing
    /// when that is more than can be counted.
    pub fn period(&self, main: u64, sides: &[u64]) -> Option<u64> {
        let all = |start: u64| {
            sides
                .iter()
                .try_fold(start, |period, &side| lcm(period, side))
        };
        match self {
            Self::TimeScale { num, den } => {
                let (num, den) = (u64::from((*num).max(1)), u64::from((*den).max(1)));
                Some((lcm(main.checked_mul(den)?, num)? / num).max(1))
            }
            Self::Swing { .. } => lcm(main, 2),
            Self::Every { interval } => all(main.checked_mul(u64::from((*interval).max(1)))?),
            Self::Concat => sides
                .iter()
                .try_fold(main, |total, &side| total.checked_add(side)),
            Self::Follow
            | Self::Mask
            | Self::Shape
            | Self::Control { .. }
            | Self::NotesFromValues { .. }
            | Self::Stack => all(main),
            Self::Transpose { .. }
            | Self::Velocity { .. }
            | Self::Ratchet { .. }
            | Self::Shift { .. }
            | Self::Reverse
            | Self::Chance { .. }
            | Self::Arp { .. }
            | Self::RangeFold { .. } => Some(main),
        }
    }
}

/// What is wrong with a transform's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unfit {
    /// A setting holds a value its specification refuses.
    Setting { param: NodeParam, refusal: Refusal },
    /// A fold window narrower than an octave.
    FoldWindow,
}

/// The least number both divide, when both are positive and it can be counted.
pub(super) fn lcm(a: u64, b: u64) -> Option<u64> {
    if a == 0 || b == 0 {
        return None;
    }
    let (mut x, mut y) = (a, b);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    (a / x).checked_mul(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_notation::name;

    /// One transform of every kind, with settings that are allowed.
    fn one_of_each() -> Vec<Transform> {
        vec![
            Transform::Follow,
            Transform::Mask,
            Transform::Transpose { semitones: 7 },
            Transform::Velocity { scale: 0.8 },
            Transform::Shape,
            Transform::Control {
                target: name!("Cutoff"),
            },
            Transform::NotesFromValues {
                degree_offset: 0,
                velocity: Velocity::DEFAULT,
                gate: NoteGate::DEFAULT,
            },
            Transform::TimeScale { num: 3, den: 2 },
            Transform::Swing { amount: 0.2 },
            Transform::Ratchet { count: 2 },
            Transform::Shift { steps: -4 },
            Transform::Reverse,
            Transform::Chance {
                probability: 0.5,
                seed: 9,
            },
            Transform::Every { interval: 4 },
            Transform::Arp {
                mode: ArpMode::Up,
                rate: 2,
            },
            Transform::RangeFold {
                low_midi: 36,
                high_midi: 84,
            },
            Transform::Concat,
            Transform::Stack,
        ]
    }

    #[test]
    fn every_kind_has_the_settings_its_table_lists_and_no_other() {
        let all = one_of_each();
        let kinds: Vec<_> = all.iter().map(Transform::kind).collect();
        assert_eq!(kinds, TransformKind::ALL);
        for transform in &all {
            assert_eq!(transform.unfit(), None, "{transform:?}");
            for &param in NodeParam::ALL {
                let listed = transform.kind().params().contains(&param);
                assert_eq!(
                    transform.param(param).is_some(),
                    listed,
                    "{transform:?} {param:?}"
                );
            }
        }
    }

    #[test]
    fn a_setting_takes_what_its_specification_accepts_and_keeps_it() {
        for mut transform in one_of_each() {
            for &param in transform.kind().params() {
                let spec = param.spec();
                let rest = spec.default();
                let fits_window = !matches!(transform, Transform::RangeFold { .. });
                if fits_window {
                    assert_eq!(transform.set_param(param, rest), Ok(()), "{param:?}");
                    assert_eq!(transform.param(param), Some(rest), "{param:?}");
                }
                let before = transform.clone();
                for bad in [f32::NAN, spec.span().high + 1.0, spec.span().low - 1.0] {
                    assert!(transform.set_param(param, bad).is_err(), "{param:?} {bad}");
                }
                assert_eq!(transform, before);
            }
            let absent = NodeParam::ALL
                .iter()
                .find(|p| !transform.kind().params().contains(p))
                .unwrap();
            assert_eq!(transform.set_param(*absent, 1.0), Err(ParamError::Absent));
        }
    }

    #[test]
    fn a_setting_holds_the_value_its_specification_holds() {
        let mut tried = 0;
        for mut transform in one_of_each() {
            for &param in transform.kind().params() {
                if param.spec().check(-0.0).is_err() || transform.set_param(param, -0.0).is_err() {
                    continue;
                }
                let held = transform.param(param).map(f32::to_bits);
                assert_eq!(held, Some(0.0_f32.to_bits()), "{param:?}");
                tried += 1;
            }
        }
        assert!(tried > 0);
    }

    #[test]
    fn a_setting_is_nudged_by_its_own_fine_and_coarse_step() {
        use cadence_notation::spec::Direction::{self, Down, Up};
        use cadence_notation::spec::Stride::{self, Coarse, Fine};

        /// The transform one nudge of a setting leaves.
        fn nudged(
            mut transform: Transform,
            param: NodeParam,
            direction: Direction,
            stride: Stride,
        ) -> Transform {
            let value = transform.param(param).unwrap();
            let next = param.spec().nudge(value, direction, stride);
            transform.set_param(param, next).unwrap();
            transform
        }

        let chance = |probability| Transform::Chance {
            probability,
            seed: 7,
        };
        let param = NodeParam::ChanceProb;
        assert_eq!(nudged(chance(0.3), param, Up, Fine), chance(0.35));
        assert_eq!(nudged(chance(0.3), param, Down, Coarse), chance(0.15));

        let swing = |amount| Transform::Swing { amount };
        let param = NodeParam::SwingAmount;
        assert_eq!(nudged(swing(0.18), param, Up, Fine), swing(0.19));
        assert_eq!(nudged(swing(0.0), param, Up, Coarse), swing(0.05));

        let velocity = |scale| Transform::Velocity { scale };
        let param = NodeParam::Velocity;
        assert_eq!(nudged(velocity(1.0), param, Up, Fine), velocity(1.05));
        assert_eq!(nudged(velocity(1.0), param, Up, Coarse), velocity(1.2));

        let transpose = |semitones| Transform::Transpose { semitones };
        let param = NodeParam::Transpose;
        assert_eq!(nudged(transpose(0), param, Up, Fine), transpose(1));
        assert_eq!(nudged(transpose(0), param, Up, Coarse), transpose(12));

        let faster = |num| Transform::TimeScale { num, den: 1 };
        let param = NodeParam::TimeNum;
        assert_eq!(nudged(faster(2), param, Up, Fine), faster(3));
        assert_eq!(nudged(faster(2), param, Up, Coarse), faster(6));

        let shift = |steps| Transform::Shift { steps };
        let param = NodeParam::ShiftSteps;
        assert_eq!(nudged(shift(0), param, Down, Fine), shift(-1));
        assert_eq!(nudged(shift(0), param, Down, Coarse), shift(-4));
    }

    #[test]
    fn a_fold_window_keeps_an_octave_between_its_ends() {
        let mut fold = Transform::RangeFold {
            low_midi: 36,
            high_midi: 84,
        };
        assert_eq!(fold.set_param(NodeParam::RangeLow, 73.0), Ok(()));
        assert_eq!(
            fold.set_param(NodeParam::RangeLow, 74.0),
            Err(Refusal::OutOfRange(Span::new(0.0, 73.0)).into())
        );
        assert_eq!(
            fold.set_param(NodeParam::RangeHigh, 83.0),
            Err(Refusal::OutOfRange(Span::new(84.0, 127.0)).into())
        );
        let narrow = Transform::RangeFold {
            low_midi: 60,
            high_midi: 70,
        };
        assert_eq!(narrow.unfit(), Some(Unfit::FoldWindow));
        let high = Transform::Transpose { semitones: 97 };
        assert!(matches!(
            high.unfit(),
            Some(Unfit::Setting {
                param: NodeParam::Transpose,
                ..
            })
        ));
    }

    #[test]
    fn a_period_follows_from_the_inputs() {
        let period = |transform: Transform, main, sides: &[u64]| transform.period(main, sides);
        assert_eq!(
            period(Transform::Transpose { semitones: 1 }, 16, &[]),
            Some(16)
        );
        assert_eq!(period(Transform::Swing { amount: 0.1 }, 3, &[]), Some(6));
        assert_eq!(period(Transform::Mask, 16, &[12]), Some(48));
        assert_eq!(period(Transform::Shape, 4, &[6, 8]), Some(24));
        assert_eq!(period(Transform::Stack, 4, &[6, 10]), Some(60));
        assert_eq!(period(Transform::Concat, 16, &[8, 4]), Some(28));
        assert_eq!(
            period(Transform::Every { interval: 4 }, 16, &[16]),
            Some(64)
        );
        assert_eq!(period(Transform::Every { interval: 2 }, 3, &[4]), Some(12));
        assert_eq!(
            period(Transform::TimeScale { num: 2, den: 1 }, 16, &[]),
            Some(8)
        );
        assert_eq!(
            period(Transform::TimeScale { num: 1, den: 2 }, 16, &[]),
            Some(32)
        );
        assert_eq!(
            period(Transform::TimeScale { num: 3, den: 1 }, 16, &[]),
            Some(16)
        );
        assert_eq!(period(Transform::Concat, u64::MAX, &[1]), None);
        assert_eq!(period(Transform::Mask, 16, &[0]), None);
    }
}
