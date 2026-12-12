//! Cancellable node authoring drafts and typed source choices covering all source kinds,
//! all 18 `TransformOp` transforms, and `NodeBody::Variation`.
//!
//! A draft owns presentation input only. It never allocates authored identities
//! or edits a Project; its final submission uses the ordinary application commit path.
use super::form::{
    bounded, unique_name, validate_new_name, validate_printable_name, FormInputState,
    INLINE_SIDE_PLACEHOLDER_ID,
};
pub use super::form::{
    DraftCandidate, DraftField, DraftFieldView, DraftInput, DraftOutcome, DraftSubmission,
    DraftView,
};
use super::pattern_choices::{MaterialChoice, MaterialOption};
use super::pattern_view::{preview_project, type_label};
use crate::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crate::param_ops::{parse_normalized, parse_percent};
use crate::ChainSite;
use anyhow::{ensure, Context, Result};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material::{
    ArpMode, Id, NodeBody, NodeType, Project, TransformOp, ValuePoint, ValueUnit, DEGREE_OFFSET,
    EVERY_INTERVAL, MAX_COMBINE_INPUTS, MAX_LITERAL_STEPS, MAX_NAME_LEN, MAX_NODES, SWING_AMOUNT,
    TIME_SCALE_FACTOR,
};
use cadence_core::params::{NodeParam, ValueMode};

const DEFAULT_SEED: &str = "771";
const INITIAL_MATERIAL_STEPS: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NewKind {
    Notes,
    Rhythm,
    Degrees,
    Values,
    Seed,
    SeedDegrees,
    Euclidean,
}

impl NewKind {
    pub(super) const fn default_name(self) -> &'static str {
        match self {
            Self::Notes => "Notes",
            Self::Rhythm => "Rhythm",
            Self::Degrees => "Degrees",
            Self::Values => "Values",
            Self::Seed => "Seed",
            Self::SeedDegrees => "Seed degrees",
            Self::Euclidean => "Euclidean",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Operation {
    Follow,
    Mask,
    Transpose,
    Velocity,
    Shape,
    Control,
    From,
    TimeScale,
    Swing,
    Ratchet,
    Shift,
    Reverse,
    Chance,
    Every,
    Arp,
    RangeFold,
    Concat,
    Stack,
    Variation,
}

impl Operation {
    /// Reference fields in order are the main input followed by side ports.
    fn fields(self) -> &'static [DraftField] {
        use DraftField::*;
        match self {
            Self::Follow => &[Notes, Degrees],
            Self::Mask => &[Notes, Rhythm],
            Self::Transpose => &[Notes, Semitones],
            Self::Velocity => &[Notes, VelocityScale],
            Self::Shape => &[Notes, VelocitySource, GateSource],
            Self::Control => &[Notes, ControlSource, ControlTarget],
            Self::From => &[Degrees, Rhythm, DegreeOffset, Velocity, Gate],
            Self::TimeScale => &[Source, TimeNum, TimeDen],
            Self::Swing => &[Notes, SwingAmount],
            Self::Ratchet => &[Notes, RatchetCount],
            Self::Shift => &[Source, ShiftSteps],
            Self::Reverse => &[Source],
            Self::Chance => &[Source, Probability, Seed],
            Self::Every => &[EveryInterval, Source, AltSource],
            Self::Arp => &[Notes, ArpMode, ArpRate],
            Self::RangeFold => &[Notes, LowMidi, HighMidi],
            Self::Concat | Self::Stack => &[Source, AltSource, ExtraNodes],
            Self::Variation => &[Notes],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct GeneratorForm {
    pub(super) kind: NewKind,
    pub(super) interpolation: ValueMode,
    pub(super) period: String,
    pub(super) pulses: String,
    pub(super) rotation: String,
    pub(super) seed: String,
    pub(super) minimum: String,
    pub(super) maximum: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct TransformForm {
    pub(super) operation: Operation,
    pub(super) bypassed: bool,
    pub(super) arp_mode: ArpMode,
    pub(super) semitones: String,
    pub(super) velocity_scale: String,
    pub(super) control_target: String,
    pub(super) degree_offset: String,
    pub(super) velocity: String,
    pub(super) gate: String,
    pub(super) time_num: String,
    pub(super) time_den: String,
    pub(super) swing_amount: String,
    pub(super) ratchet_count: String,
    pub(super) shift_steps: String,
    pub(super) probability: String,
    pub(super) every_interval: String,
    pub(super) arp_rate: String,
    pub(super) low_midi: String,
    pub(super) high_midi: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SourceLinksForm {
    pub(super) notes: Option<Id>,
    pub(super) degrees: Option<Id>,
    pub(super) rhythm: Option<Id>,
    pub(super) source: Option<Id>,
    pub(super) alt_source: Option<Id>,
    pub(super) extra_nodes: Vec<Id>,
    pub(super) extra_cursor: Option<Id>,
    pub(super) velocity_source: Option<Id>,
    pub(super) gate_source: Option<Id>,
    pub(super) control_source: Option<Id>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub(super) derived: bool,
    /// Set when the form adds a transform to a chain: where it goes, the node it will read
    /// and the name of what reads the chain.
    pub(super) wrap: Option<(ChainSite, Id, String)>,
    pub(super) target: Option<Id>,
    pub(super) preferred: Option<Id>,
    pub(super) field: DraftField,
    pub(super) name: String,
    pub(super) generator: GeneratorForm,
    pub(super) transform: TransformForm,
    pub(super) links: SourceLinksForm,
    pub(super) input: FormInputState,
}

impl GeneratorForm {
    /// Every dependent field must handle a still-edited, invalid period when
    /// the user jumps between rows of the property sheet.
    fn period_steps(&self) -> Result<u32> {
        let maximum = match self.kind {
            NewKind::Notes | NewKind::Rhythm | NewKind::Euclidean => MAX_LITERAL_STEPS,
            NewKind::Degrees | NewKind::Values | NewKind::Seed | NewKind::SeedDegrees => {
                cadence_core::material::MAX_SONG_STEPS
            }
        };
        let steps = self
            .period
            .trim()
            .parse::<u32>()
            .context("Period must be an integer number of steps")?;
        ensure!(
            (1..=maximum).contains(&(steps as usize)),
            "Period must be 1–{maximum} steps"
        );
        Ok(steps)
    }

    fn pulses(&self, period: u32) -> Result<u16> {
        let count = self
            .pulses
            .trim()
            .parse::<u16>()
            .context("Pulses must be an unsigned integer")?;
        ensure!(
            u32::from(count) <= period,
            "Pulses must be 0–{period} (cannot exceed steps)"
        );
        Ok(count)
    }

    fn rotation(&self, period: u32) -> Result<i16> {
        let bound = i16::try_from(period - 1).context("Rotation period is too large")?;
        bounded(&self.rotation, &(-bound..=bound), "Rotation")
    }

    fn seed(&self) -> Result<u64> {
        self.seed
            .trim()
            .parse()
            .context("Seed must be an unsigned integer")
    }

    fn chance_seed(&self) -> Result<u32> {
        self.seed
            .trim()
            .parse()
            .context("Seed must be an unsigned 32-bit integer")
    }

    fn seed_bound(&self, text: &str, label: &str) -> Result<f32> {
        if self.kind == NewKind::SeedDegrees {
            Ok(f32::from(bounded(text, &DEGREE_OFFSET, label)?))
        } else {
            parse_normalized(text)
        }
    }

    fn seed_range(&self) -> Result<(f32, f32)> {
        let min = self.seed_bound(&self.minimum, "Minimum")?;
        let max = self.seed_bound(&self.maximum, "Maximum")?;
        ensure!(min <= max, "Maximum must be at least the minimum");
        Ok((min, max))
    }

    fn body(&self, existing: Option<&NodeBody>) -> Result<NodeBody> {
        let period = self.period_steps()?;
        Ok(match self.kind {
            NewKind::Notes => {
                let events = match existing {
                    Some(NodeBody::Notes { events, .. }) => events
                        .iter()
                        .filter(|ev| ev.step < period)
                        .cloned()
                        .collect(),
                    _ => Vec::new(),
                };
                NodeBody::Notes {
                    length_steps: period,
                    events,
                }
            }
            NewKind::Rhythm => {
                let mut steps = match existing {
                    Some(NodeBody::Rhythm { steps }) => steps.clone(),
                    _ => Vec::new(),
                };
                steps.resize(period as usize, false);
                NodeBody::Rhythm { steps }
            }
            NewKind::Degrees | NewKind::Values => {
                let mut points = match existing {
                    Some(NodeBody::Values { points, .. }) => points
                        .iter()
                        .copied()
                        .filter(|pt| pt.step < period)
                        .collect(),
                    _ => Vec::new(),
                };
                if points.is_empty() {
                    points.push(ValuePoint {
                        step: 0,
                        value: 0.0,
                    });
                }
                NodeBody::Values {
                    unit: if self.kind == NewKind::Degrees {
                        ValueUnit::Degrees
                    } else {
                        ValueUnit::Normalized
                    },
                    period,
                    mode: if self.kind == NewKind::Degrees {
                        ValueMode::Hold
                    } else {
                        self.interpolation
                    },
                    points,
                }
            }
            NewKind::Seed | NewKind::SeedDegrees => {
                let (min, max) = self.seed_range()?;
                NodeBody::SeededValues {
                    unit: if self.kind == NewKind::SeedDegrees {
                        ValueUnit::Degrees
                    } else {
                        ValueUnit::Normalized
                    },
                    period,
                    seed: self.seed()?,
                    min,
                    max,
                }
            }
            NewKind::Euclidean => NodeBody::Euclidean {
                pulses: self.pulses(period)?,
                steps: u16::try_from(period).context("Euclidean period is too large")?,
                rotation: self.rotation(period)?,
            },
        })
    }
}

impl TransformForm {
    fn semitones(&self) -> Result<i16> {
        Ok(NodeParam::Transpose.parse_native(&self.semitones)? as i16)
    }

    fn velocity_scale(&self) -> Result<f32> {
        NodeParam::Velocity.parse_native(&self.velocity_scale)
    }

    fn control_target(&self) -> Result<String> {
        validate_printable_name("Control target", &self.control_target, MAX_NAME_LEN)
    }

    fn degree_offset(&self) -> Result<i16> {
        Ok(NodeParam::DegreeOffset.parse_native(&self.degree_offset)? as i16)
    }

    fn velocity(&self) -> Result<Velocity> {
        Velocity::new(parse_percent(&self.velocity)?)
    }

    fn gate(&self) -> Result<NoteGate> {
        NoteGate::new(NodeParam::NotesGate.parse_native(&self.gate)?)
    }

    fn numerator(&self) -> Result<u16> {
        bounded(&self.time_num, &TIME_SCALE_FACTOR, "Speed numerator")
    }

    fn denominator(&self) -> Result<u16> {
        bounded(&self.time_den, &TIME_SCALE_FACTOR, "Speed denominator")
    }

    fn swing_amount(&self) -> Result<f32> {
        let amount = parse_percent(&self.swing_amount)?;
        ensure!(
            SWING_AMOUNT.contains(&amount),
            "Swing amount must be 0–{:.0}%",
            SWING_AMOUNT.end() * 100.0
        );
        Ok(amount)
    }

    fn ratchet_count(&self) -> Result<u8> {
        Ok(NodeParam::RatchetCount.parse_native(&self.ratchet_count)? as u8)
    }

    fn shift_steps(&self) -> Result<i32> {
        Ok(NodeParam::ShiftSteps.parse_native(&self.shift_steps)? as i32)
    }

    fn probability(&self) -> Result<f32> {
        parse_percent(&self.probability)
    }

    fn every_interval(&self) -> Result<u16> {
        bounded(&self.every_interval, &EVERY_INTERVAL, "Every interval")
    }

    fn arp_rate(&self) -> Result<u8> {
        Ok(NodeParam::ArpRate.parse_native(&self.arp_rate)? as u8)
    }

    fn low_midi(&self) -> Result<u8> {
        let low = NodeParam::RangeLow.parse_native(&self.low_midi)? as u8;
        TransformOp::validate_fold_range(low, NodeParam::RangeHigh.bounds().1 as u8)?;
        Ok(low)
    }

    fn fold_range(&self) -> Result<(u8, u8)> {
        let low = self.low_midi()?;
        let high = NodeParam::RangeHigh.parse_native(&self.high_midi)? as u8;
        TransformOp::validate_fold_range(low, high)?;
        Ok((low, high))
    }

    /// Variations retain sparse note changes and have no transform operator.
    fn parse_operation(&self, generator: &GeneratorForm) -> Result<Option<TransformOp>> {
        Ok(Some(match self.operation {
            Operation::Follow => TransformOp::Follow,
            Operation::Mask => TransformOp::Mask,
            Operation::Transpose => TransformOp::Transpose {
                semitones: self.semitones()?,
            },
            Operation::Velocity => TransformOp::Velocity {
                scale: self.velocity_scale()?,
            },
            Operation::Shape => TransformOp::Shape,
            Operation::Control => TransformOp::Control {
                target: self.control_target()?,
            },
            Operation::From => TransformOp::NotesFromValues {
                degree_offset: self.degree_offset()?,
                velocity: self.velocity()?,
                gate: self.gate()?,
            },
            Operation::TimeScale => TransformOp::TimeScale {
                num: self.numerator()?,
                den: self.denominator()?,
            },
            Operation::Swing => TransformOp::Swing {
                amount: self.swing_amount()?,
            },
            Operation::Ratchet => TransformOp::Ratchet {
                count: self.ratchet_count()?,
            },
            Operation::Shift => TransformOp::Shift {
                steps: self.shift_steps()?,
            },
            Operation::Reverse => TransformOp::Reverse,
            Operation::Chance => TransformOp::Chance {
                probability: self.probability()?,
                seed: generator.chance_seed()?,
            },
            Operation::Every => TransformOp::Every {
                interval: self.every_interval()?,
            },
            Operation::Arp => TransformOp::Arp {
                mode: self.arp_mode,
                rate: self.arp_rate()?,
            },
            Operation::RangeFold => {
                let (low_midi, high_midi) = self.fold_range()?;
                TransformOp::RangeFold {
                    low_midi,
                    high_midi,
                }
            }
            Operation::Concat => TransformOp::Concat,
            Operation::Stack => TransformOp::Stack,
            Operation::Variation => return Ok(None),
        }))
    }
}

#[derive(Clone, Copy)]
pub(super) enum InlineCurve {
    Degrees,
    Velocity,
    Control,
}

impl InlineCurve {
    fn description(self) -> (&'static str, String) {
        let (label, kind) = match self {
            Self::Degrees => ("+ New inline degree curve", "Hold degree"),
            Self::Velocity => ("+ New inline velocity curve", "normalized Ramp"),
            Self::Control => ("+ New inline control curve", "normalized Ramp"),
        };
        (
            label,
            format!("Unnamed {INITIAL_MATERIAL_STEPS}-step {kind} curve owned by this transform"),
        )
    }

    pub(super) fn body(self) -> NodeBody {
        let (unit, mode, value) = match self {
            Self::Degrees => (ValueUnit::Degrees, ValueMode::Hold, 0.0),
            Self::Velocity => (
                ValueUnit::Normalized,
                ValueMode::Ramp,
                Velocity::DEFAULT.as_f32(),
            ),
            Self::Control => (ValueUnit::Normalized, ValueMode::Ramp, 0.5),
        };
        NodeBody::Values {
            unit,
            period: INITIAL_MATERIAL_STEPS,
            mode,
            points: vec![ValuePoint { step: 0, value }],
        }
    }
}

// The property sheet and its keyboard handler address the same text and
// reference slots. Navigation checks just the current field, so an incomplete
// value in another field never blocks the user from reaching it.
macro_rules! material_fields {
    (
        text($draft:ident) { $( $field:ident => $owner:ident.$slot:ident, $parse:expr; )* }
        inputs { $( $port:ident => $link:ident; )* }
    ) => {
        impl Draft {
            pub(super) fn text_for_field(&self, field: DraftField) -> Option<&str> {
                match field {
                    DraftField::Name => Some(&self.name),
                    $( DraftField::$field => Some(&self.$owner.$slot), )*
                    _ => None,
                }
            }

            fn text_and_input_mut(&mut self) -> Option<(&mut String, &mut FormInputState)> {
                let text = match self.field {
                    DraftField::Name => &mut self.name,
                    $( DraftField::$field => &mut self.$owner.$slot, )*
                    _ => return None,
                };
                Some((text, &mut self.input))
            }

            fn check_input(&self, field: DraftField) -> Result<()> {
                let $draft = self;
                match field {
                    $( DraftField::$field => { $parse; } )*
                    _ => {}
                }
                Ok(())
            }

            pub(super) fn reference(&self, field: DraftField) -> Option<Id> {
                match field {
                    $( DraftField::$port => self.links.$link, )*
                    _ => None,
                }
            }

            fn set_reference(&mut self, field: DraftField, value: Option<Id>) {
                match field {
                    $( DraftField::$port => self.links.$link = value, )*
                    _ => {}
                }
            }
        }

        impl DraftField {
            pub(super) fn is_reference(self) -> bool {
                matches!(self, $( Self::$port )|*)
            }
        }
    };
}

material_fields! {
    text(draft) {
        Period => generator.period, draft.generator.period_steps()?;
        Pulses => generator.pulses, draft.generator.pulses(draft.generator.period_steps()?)?;
        Rotation => generator.rotation, draft.generator.rotation(draft.generator.period_steps()?)?;
        Seed => generator.seed, if draft.derived { draft.generator.chance_seed()?; } else { draft.generator.seed()?; };
        Minimum => generator.minimum, draft.generator.seed_bound(&draft.generator.minimum, "Minimum")?;
        Maximum => generator.maximum, draft.generator.seed_range()?;
        Semitones => transform.semitones, draft.transform.semitones()?;
        VelocityScale => transform.velocity_scale, draft.transform.velocity_scale()?;
        ControlTarget => transform.control_target, draft.transform.control_target()?;
        DegreeOffset => transform.degree_offset, draft.transform.degree_offset()?;
        Velocity => transform.velocity, draft.transform.velocity()?;
        Gate => transform.gate, draft.transform.gate()?;
        TimeNum => transform.time_num, draft.transform.numerator()?;
        TimeDen => transform.time_den, draft.transform.denominator()?;
        SwingAmount => transform.swing_amount, draft.transform.swing_amount()?;
        RatchetCount => transform.ratchet_count, draft.transform.ratchet_count()?;
        ShiftSteps => transform.shift_steps, draft.transform.shift_steps()?;
        Probability => transform.probability, draft.transform.probability()?;
        EveryInterval => transform.every_interval, draft.transform.every_interval()?;
        ArpRate => transform.arp_rate, draft.transform.arp_rate()?;
        LowMidi => transform.low_midi, draft.transform.low_midi()?;
        HighMidi => transform.high_midi, draft.transform.fold_range()?;
    }
    inputs {
        Notes => notes;
        Degrees => degrees;
        Rhythm => rhythm;
        Source => source;
        AltSource => alt_source;
        ExtraNodes => extra_cursor;
        VelocitySource => velocity_source;
        GateSource => gate_source;
        ControlSource => control_source;
    }
}

impl Default for Draft {
    fn default() -> Self {
        Self::new_node()
    }
}

impl Draft {
    pub fn new_node() -> Self {
        Self {
            derived: false,
            wrap: None,
            target: None,
            preferred: None,
            field: DraftField::Kind,
            name: String::new(),
            generator: GeneratorForm {
                kind: NewKind::Notes,
                interpolation: ValueMode::Hold,
                period: INITIAL_MATERIAL_STEPS.to_string(),
                pulses: "5".into(),
                rotation: "0".into(),
                seed: DEFAULT_SEED.into(),
                minimum: "0".into(),
                maximum: "1".into(),
            },
            transform: TransformForm {
                operation: Operation::Follow,
                bypassed: false,
                arp_mode: ArpMode::Up,
                semitones: "12".into(),
                velocity_scale: "80%".into(),
                control_target: "cutoff".into(),
                degree_offset: "0".into(),
                velocity: Velocity::DEFAULT.to_string(),
                gate: NoteGate::DEFAULT.as_f32().to_string(),
                time_num: "2".into(),
                time_den: "1".into(),
                swing_amount: "15%".into(),
                ratchet_count: "2".into(),
                shift_steps: "1".into(),
                probability: "75%".into(),
                every_interval: "4".into(),
                arp_rate: "1".into(),
                low_midi: "C3".into(),
                high_midi: "C5".into(),
            },
            links: SourceLinksForm::default(),
            input: FormInputState::default(),
        }
    }

    /// Construct a standalone Bank node creation draft pre-selected to a Create overlay
    /// shortcut key (`n`, `r`, `d`, `v`, `s`, `g`, `e`) and positioned on `DraftField::Name`
    /// with a unique default Bank name ready for `Enter` or `Ctrl+Enter`.
    pub(crate) fn new_node_for_key(choice: char, project: &Project) -> Option<Self> {
        let selected = DraftField::Kind
            .material_options()
            .iter()
            .find(|option| option.key.eq_ignore_ascii_case(&choice))?;
        let mut draft = Self::new_node();
        draft.choose(selected.value, project);
        draft.enter(DraftField::Name, project);
        Some(draft)
    }

    pub fn derive(preferred: Option<Id>) -> Self {
        Self {
            derived: true,
            preferred,
            field: DraftField::Name,
            ..Self::new_node()
        }
    }

    /// A transform to add between `site` and `input`, the node it reads now. The form asks
    /// for the transform and its settings only: its main input is given and the new stage is
    /// created unnamed (`name: None`, inline at 1 pointer) with zero forced naming prompt.
    pub fn wrap(project: &Project, site: ChainSite, input: Id, reader: String) -> Self {
        let mut draft = Self {
            derived: true,
            wrap: Some((site, input, reader)),
            preferred: Some(input),
            ..Self::new_node()
        };
        draft.transform.operation = Operation::Swing;
        draft.links.notes = Some(input);
        draft.links.source = Some(input);
        draft.links.degrees = Some(input);
        draft.enter(DraftField::Operation, project);
        draft
    }

    /// Wrap `site` in a `TransformOp::Velocity` stage, landing directly on `VelocityScale`.
    pub fn wrap_velocity(project: &Project, site: ChainSite, input: Id, reader: String) -> Self {
        let mut draft = Self::wrap(project, site, input, reader);
        draft.transform.operation = Operation::Velocity;
        draft.enter(DraftField::VelocityScale, project);
        draft
    }

    /// Wrap `site` in a `TransformOp::Control` stage, optionally prefilling `target`
    /// (landing on `ControlSource` when a target name is already given, or `ControlTarget`
    /// when none was supplied).
    pub fn wrap_control(
        project: &Project,
        site: ChainSite,
        input: Id,
        reader: String,
        target: Option<String>,
    ) -> Self {
        let mut draft = Self::wrap(project, site, input, reader);
        draft.transform.operation = Operation::Control;
        if let Some(t) = target.filter(|s| !s.trim().is_empty()) {
            draft.transform.control_target = t;
            draft.enter(DraftField::ControlSource, project);
        } else {
            draft.ensure_reference(project, DraftField::ControlSource);
            draft.enter(DraftField::ControlTarget, project);
        }
        draft
    }

    pub fn edit(project: &Project, target: Id) -> Result<Self> {
        let node = project.node(target).context("Node missing")?;
        let name = node.name.clone().unwrap_or_default();
        match &node.body {
            NodeBody::Euclidean {
                pulses,
                steps,
                rotation,
            } => {
                let mut draft = Self::new_node();
                draft.target = Some(target);
                draft.name = name;
                draft.input.name_edited = true;
                draft.generator.kind = NewKind::Euclidean;
                draft.generator.period = steps.to_string();
                draft.generator.pulses = pulses.to_string();
                draft.generator.rotation = rotation.to_string();
                draft.enter(DraftField::Period, project);
                Ok(draft)
            }
            NodeBody::SeededValues {
                unit,
                period,
                seed,
                min,
                max,
            } => {
                let mut draft = Self::new_node();
                draft.target = Some(target);
                draft.name = name;
                draft.input.name_edited = true;
                draft.generator.kind = match unit {
                    ValueUnit::Normalized => NewKind::Seed,
                    ValueUnit::Degrees => NewKind::SeedDegrees,
                };
                draft.generator.period = period.to_string();
                draft.generator.seed = seed.to_string();
                draft.generator.minimum = if *unit == ValueUnit::Degrees {
                    format!("{:.0}", min.round())
                } else {
                    min.to_string()
                };
                draft.generator.maximum = if *unit == ValueUnit::Degrees {
                    format!("{:.0}", max.round())
                } else {
                    max.to_string()
                };
                draft.enter(DraftField::ValueUnit, project);
                Ok(draft)
            }
            NodeBody::Notes { length_steps, .. } => {
                let mut draft = Self::new_node();
                draft.target = Some(target);
                draft.generator.kind = NewKind::Notes;
                draft.name = name;
                draft.input.name_edited = true;
                draft.generator.period = length_steps.to_string();
                draft.enter(DraftField::Name, project);
                Ok(draft)
            }
            NodeBody::Rhythm { steps } => {
                let mut draft = Self::new_node();
                draft.target = Some(target);
                draft.generator.kind = NewKind::Rhythm;
                draft.name = name;
                draft.input.name_edited = true;
                draft.generator.period = steps.len().to_string();
                draft.enter(DraftField::Name, project);
                Ok(draft)
            }
            NodeBody::Values {
                unit, period, mode, ..
            } => {
                let mut draft = Self::new_node();
                draft.target = Some(target);
                draft.generator.kind = if *unit == ValueUnit::Degrees {
                    NewKind::Degrees
                } else {
                    NewKind::Values
                };
                draft.name = name;
                draft.input.name_edited = true;
                draft.generator.period = period.to_string();
                draft.generator.interpolation = *mode;
                draft.enter(DraftField::Name, project);
                Ok(draft)
            }
            NodeBody::Variation { base, .. } => {
                let mut draft = Self::derive(None);
                draft.target = Some(target);
                draft.name = name;
                draft.input.name_edited = true;
                draft.transform.operation = Operation::Variation;
                draft.links.notes = Some(*base);
                draft.enter(DraftField::Operation, project);
                Ok(draft)
            }
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => {
                let mut draft = Self::derive(None);
                draft.target = Some(target);
                draft.name = name;
                draft.input.name_edited = true;
                draft.transform.bypassed = *bypassed;
                match op {
                    TransformOp::Follow => {
                        draft.transform.operation = Operation::Follow;
                        draft.links.notes = Some(*main);
                        draft.links.degrees = side.first().copied();
                    }
                    TransformOp::Mask => {
                        draft.transform.operation = Operation::Mask;
                        draft.links.notes = Some(*main);
                        draft.links.rhythm = side.first().copied();
                    }
                    TransformOp::Transpose { semitones } => {
                        draft.transform.operation = Operation::Transpose;
                        draft.links.notes = Some(*main);
                        draft.transform.semitones = semitones.to_string();
                    }
                    TransformOp::Velocity { scale } => {
                        draft.transform.operation = Operation::Velocity;
                        draft.links.notes = Some(*main);
                        draft.transform.velocity_scale = format!("{:.0}%", scale * 100.0);
                    }
                    TransformOp::Shape => {
                        draft.transform.operation = Operation::Shape;
                        draft.links.notes = Some(*main);
                        draft.links.velocity_source = side.first().copied();
                        draft.links.gate_source = side.get(1).copied();
                    }
                    TransformOp::Control {
                        target: ctrl_target,
                    } => {
                        draft.transform.operation = Operation::Control;
                        draft.links.notes = Some(*main);
                        draft.links.control_source = side.first().copied();
                        draft.transform.control_target = ctrl_target.clone();
                    }
                    TransformOp::NotesFromValues {
                        degree_offset,
                        velocity,
                        gate,
                    } => {
                        draft.transform.operation = Operation::From;
                        draft.links.degrees = Some(*main);
                        draft.links.rhythm = side.first().copied();
                        draft.transform.degree_offset = degree_offset.to_string();
                        draft.transform.velocity = velocity.to_string();
                        draft.transform.gate = gate.as_f32().to_string();
                    }
                    TransformOp::TimeScale { num, den } => {
                        draft.transform.operation = Operation::TimeScale;
                        draft.links.source = Some(*main);
                        draft.transform.time_num = num.to_string();
                        draft.transform.time_den = den.to_string();
                    }
                    TransformOp::Swing { amount } => {
                        draft.transform.operation = Operation::Swing;
                        draft.links.notes = Some(*main);
                        draft.transform.swing_amount = format!("{:.0}%", amount * 100.0);
                    }
                    TransformOp::Ratchet { count } => {
                        draft.transform.operation = Operation::Ratchet;
                        draft.links.notes = Some(*main);
                        draft.transform.ratchet_count = count.to_string();
                    }
                    TransformOp::Shift { steps } => {
                        draft.transform.operation = Operation::Shift;
                        draft.links.source = Some(*main);
                        draft.transform.shift_steps = steps.to_string();
                    }
                    TransformOp::Reverse => {
                        draft.transform.operation = Operation::Reverse;
                        draft.links.source = Some(*main);
                    }
                    TransformOp::Chance { probability, seed } => {
                        draft.transform.operation = Operation::Chance;
                        draft.links.source = Some(*main);
                        draft.transform.probability = format!("{:.0}%", probability * 100.0);
                        draft.generator.seed = seed.to_string();
                    }
                    TransformOp::Every { interval } => {
                        draft.transform.operation = Operation::Every;
                        draft.transform.every_interval = interval.to_string();
                        draft.links.source = Some(*main);
                        draft.links.alt_source = side.first().copied();
                    }
                    TransformOp::Arp { mode, rate } => {
                        draft.transform.operation = Operation::Arp;
                        draft.links.notes = Some(*main);
                        draft.transform.arp_mode = *mode;
                        draft.transform.arp_rate = rate.to_string();
                    }
                    TransformOp::RangeFold {
                        low_midi,
                        high_midi,
                    } => {
                        draft.transform.operation = Operation::RangeFold;
                        draft.links.notes = Some(*main);
                        draft.transform.low_midi = cadence_core::music::note_name(*low_midi);
                        draft.transform.high_midi = cadence_core::music::note_name(*high_midi);
                    }
                    TransformOp::Concat | TransformOp::Stack => {
                        draft.transform.operation = if matches!(op, TransformOp::Concat) {
                            Operation::Concat
                        } else {
                            Operation::Stack
                        };
                        draft.links.source = Some(*main);
                        draft.links.alt_source = side.first().copied();
                        draft.links.extra_nodes =
                            side.get(1..).map(<[Id]>::to_vec).unwrap_or_default();
                        draft.links.extra_cursor = None;
                    }
                }
                draft.enter(DraftField::Operation, project);
                Ok(draft)
            }
        }
    }

    /// True for a new standalone derivation: left without a typed name, it derives an
    /// automatic Bank name from its input and operation so it is not collected at 0 pointers.
    pub(super) fn names_itself(&self) -> bool {
        self.derived && self.target.is_none() && self.wrap.is_none()
    }

    /// True when the node being edited already has `>= 1` incoming pointer and may therefore
    /// safely be left unnamed (`name: None`, inline) without being garbage-collected.
    pub(super) fn allows_unnamed(&self, project: &Project) -> bool {
        if self.wrap.is_some() {
            return true;
        }
        let Some(target) = self.target else {
            return false;
        };
        project.pointer_counts().get(&target).copied().unwrap_or(0) >= 1
    }

    /// True when this draft creates a standalone `0`-pointer source node in the Bank,
    /// which requires a name so it is not collected on commit.
    pub(super) fn requires_bank_name(&self, project: &Project) -> bool {
        !self.derived && !self.allows_unnamed(project)
    }

    pub fn set_error(&mut self, error: String) {
        self.input.error = Some(error);
    }

    fn apply_new_kind(&mut self, kind: NewKind) {
        let prev = self.generator.kind;
        self.generator.kind = kind;
        if kind == NewKind::SeedDegrees && prev != NewKind::SeedDegrees {
            self.generator.minimum = "-7".into();
            self.generator.maximum = "7".into();
        } else if kind == NewKind::Seed && prev == NewKind::SeedDegrees {
            self.generator.minimum = "0".into();
            self.generator.maximum = "1".into();
        }
    }

    fn default_bank_name(&self, project: &Project) -> String {
        unique_name(
            self.generator.kind.default_name(),
            project.nodes.iter().filter_map(|n| n.name_str()),
            MAX_NAME_LEN,
        )
    }

    pub fn handle_key(&mut self, project: &Project, key: KeyEvent) -> DraftOutcome {
        if key.kind == KeyEventKind::Release {
            return DraftOutcome::Continue;
        }
        if key.code == crate::commands::dialog::CANCEL {
            if self.field.is_reference() && (self.input.searching || !self.input.query.is_empty()) {
                self.input.clear_search();
                self.ensure_reference(project, self.field);
                return DraftOutcome::Continue;
            }
            return DraftOutcome::Cancel;
        }
        if key.kind == KeyEventKind::Repeat
            && (matches!(
                key.code,
                crate::commands::dialog::ACCEPT | crate::commands::dialog::BACK
            ) || self.field.is_choice() && matches!(key.code, KeyCode::Char(_)))
        {
            return DraftOutcome::Continue;
        }
        if key.code == crate::commands::dialog::BACK {
            self.previous(project);
            return DraftOutcome::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                crate::commands::COMMIT_ENTRY => return self.commit_defaults(project),
                crate::commands::CLEAR_TEXT => {
                    let field = self.field;
                    if field.is_reference() {
                        self.input.begin_search();
                        self.ensure_reference(project, field);
                    } else if let Some((text, input)) = self.text_and_input_mut() {
                        input.clear_text(text, field == DraftField::Name);
                    }
                }
                _ => {}
            }
            return DraftOutcome::Continue;
        }
        if key.modifiers.contains(KeyModifiers::ALT) {
            return DraftOutcome::Continue;
        }
        if self.field.is_choice() {
            let options = self.field.material_options();
            let current = self
                .selected_option(self.field)
                .map_or(0, |(index, _)| index);
            let selected = match key.code {
                crate::commands::dialog::NEXT => {
                    options.get(current + 1).or_else(|| options.last())
                }
                crate::commands::dialog::PREVIOUS => options.get(current.saturating_sub(1)),
                KeyCode::Char(c) => options
                    .iter()
                    .find(|option| option.key.eq_ignore_ascii_case(&c)),
                _ => None,
            };
            if let Some(option) = selected {
                self.choose(option.value, project);
                self.input.error = None;
                if matches!(key.code, KeyCode::Char(_)) {
                    return self.advance(project);
                }
            }
            return match key.code {
                crate::commands::dialog::ACCEPT => self.advance(project),
                KeyCode::Backspace => {
                    self.previous(project);
                    DraftOutcome::Continue
                }
                _ => DraftOutcome::Continue,
            };
        }
        if self.field.is_reference() {
            match key.code {
                crate::commands::dialog::FILTER if !self.input.searching => {
                    self.input.begin_search();
                }
                KeyCode::Char('x')
                    if !self.input.searching && self.field == DraftField::ExtraNodes =>
                {
                    self.links.extra_nodes.pop();
                    self.input.error = None;
                }
                crate::commands::dialog::NEXT => self.move_reference(project, 1),
                crate::commands::dialog::PREVIOUS => self.move_reference(project, -1),
                KeyCode::Char(c) if self.input.searching && !c.is_control() => {
                    self.input.push_query_char(c);
                    self.ensure_reference(project, self.field);
                    self.input.error = None;
                }
                KeyCode::Backspace if self.input.searching => {
                    self.input.query.pop();
                    self.ensure_reference(project, self.field);
                    self.input.error = None;
                }
                crate::commands::dialog::ACCEPT | crate::commands::dialog::ADVANCE
                    if self.input.searching =>
                {
                    self.input.searching = false;
                }
                KeyCode::Backspace => self.previous(project),
                crate::commands::dialog::ACCEPT => return self.advance(project),
                _ => {}
            }
            return DraftOutcome::Continue;
        }
        match key.code {
            crate::commands::dialog::ACCEPT => self.advance(project),
            KeyCode::Backspace => {
                let field = self.field;
                if let Some((text, input)) = self.text_and_input_mut() {
                    input.backspace_text(text, field == DraftField::Name);
                }
                DraftOutcome::Continue
            }
            KeyCode::Char(c) if !c.is_control() => {
                let field = self.field;
                let maximum = match field {
                    DraftField::Name | DraftField::ControlTarget => MAX_NAME_LEN,
                    _ => 32,
                };
                if let Some((text, input)) = self.text_and_input_mut() {
                    input.push_text_char(text, c, maximum);
                    if field == DraftField::Name {
                        input.name_edited = true;
                    }
                }
                DraftOutcome::Continue
            }
            _ => DraftOutcome::Continue,
        }
    }

    pub(super) fn fields(&self) -> Vec<DraftField> {
        use DraftField::*;
        if self.derived {
            let mut fields = if self.wrap.is_some() {
                vec![Operation]
            } else {
                vec![Name, Operation]
            };
            let parameters = self.transform.operation.fields();
            let hidden_main = self
                .wrap
                .as_ref()
                .and_then(|_| parameters.iter().find(|f| f.is_reference()));
            fields.extend(
                parameters
                    .iter()
                    .filter(|&field| Some(field) != hidden_main)
                    .copied(),
            );
            fields
        } else if self.target.is_some() {
            match self.generator.kind {
                NewKind::Euclidean => vec![Name, Period, Pulses, Rotation],
                NewKind::Seed | NewKind::SeedDegrees => {
                    vec![Name, ValueUnit, Period, Seed, Minimum, Maximum]
                }
                NewKind::Values => vec![Name, Period, Interpolation],
                _ => vec![Name, Period],
            }
        } else {
            let mut fields = vec![Kind, Name, Period];
            match self.generator.kind {
                NewKind::Values => fields.push(Interpolation),
                NewKind::Seed | NewKind::SeedDegrees => fields.extend([Seed, Minimum, Maximum]),
                NewKind::Euclidean => fields.extend([Pulses, Rotation]),
                _ => {}
            }
            fields
        }
    }

    pub(super) fn selected_option(
        &self,
        field: DraftField,
    ) -> Option<(usize, &'static MaterialOption)> {
        field
            .material_options()
            .iter()
            .enumerate()
            .find(|(_, option)| option.value.selected_in(self))
    }

    fn choose(&mut self, value: MaterialChoice, project: &Project) {
        match value {
            MaterialChoice::Kind(kind) => {
                self.apply_new_kind(kind);
                if self.target.is_none() && !self.input.name_edited {
                    self.name = self.default_bank_name(project);
                }
            }
            MaterialChoice::Operation(op) => {
                self.transform.operation = op;
                if op == Operation::Chance && self.generator.seed == DEFAULT_SEED {
                    self.generator.seed = "1".into();
                }
                for field in self.fields().into_iter().filter(|f| f.is_reference()) {
                    self.ensure_reference(project, field);
                }
            }
            MaterialChoice::Interpolation(mode) => self.generator.interpolation = mode,
            MaterialChoice::ArpMode(mode) => self.transform.arp_mode = mode,
        }
    }

    pub(super) fn enter(&mut self, field: DraftField, project: &Project) {
        self.field = field;
        self.input.clear_search();
        if field == DraftField::Name
            && self.requires_bank_name(project)
            && !self.input.name_edited
            && self.name.trim().is_empty()
        {
            self.name = self.default_bank_name(project);
        }
        self.input.replace_on_type = self.text().is_some_and(|s| !s.is_empty());
        if field == DraftField::ExtraNodes {
            self.links.extra_cursor = None;
            self.prune_incompatible_extra_nodes(project);
        }
        if field == DraftField::Operation {
            for reference in self.fields().into_iter().filter(|f| f.is_reference()) {
                self.ensure_reference(project, reference);
            }
        } else if field.is_reference() {
            self.ensure_reference(project, field);
        }
    }

    fn previous(&mut self, project: &Project) {
        let fields = self.fields();
        if let Some(index) = fields
            .iter()
            .position(|&f| f == self.field)
            .filter(|&i| i > 0)
        {
            self.enter(fields[index - 1], project);
        }
    }

    fn commit_defaults(&mut self, project: &Project) -> DraftOutcome {
        if self.field.is_reference() && self.input.searching {
            self.input.searching = false;
        }
        // Accepting an extra node clears its cursor and stays on the field for confirmation.
        let mut visited = std::collections::HashSet::new();
        while visited.insert((self.field, self.links.extra_cursor)) {
            match self.advance(project) {
                DraftOutcome::Continue if self.input.error.is_none() => {}
                outcome => return outcome,
            }
        }
        self.input.error = Some(format!("Could not advance past {}", self.field.label()));
        DraftOutcome::Continue
    }

    fn advance(&mut self, project: &Project) -> DraftOutcome {
        if self.field == DraftField::ExtraNodes {
            if let Some(id) = self.links.extra_cursor {
                if let Err(error) = self.validate_extra_candidate(project, id) {
                    self.input.error = Some(error.to_string());
                    return DraftOutcome::Continue;
                }
                if 2 + self.links.extra_nodes.len() >= MAX_COMBINE_INPUTS {
                    self.input.error =
                        Some(format!("At most {MAX_COMBINE_INPUTS} nodes are supported"));
                    return DraftOutcome::Continue;
                }
                self.links.extra_nodes.push(id);
                self.links.extra_cursor = None;
                self.input.clear_search();
                return DraftOutcome::Continue;
            }
        }
        let fields = self.fields();
        let Some(at) = fields.iter().position(|&f| f == self.field) else {
            self.input.error = Some("This field is no longer available".into());
            return DraftOutcome::Continue;
        };
        let Some(&next) = fields.get(at + 1) else {
            return match self.submission(project) {
                Ok(value) => DraftOutcome::Submit(value),
                Err(error) => {
                    self.input.error = Some(error.to_string());
                    DraftOutcome::Continue
                }
            };
        };
        if let Err(error) = self.validate_field(project, self.field) {
            self.input.error = Some(error.to_string());
            return DraftOutcome::Continue;
        }
        if self.field == DraftField::Name {
            self.name = self.name.trim().into();
        }
        if self.field == DraftField::Source {
            self.prune_incompatible_extra_nodes(project);
            self.ensure_reference(project, DraftField::AltSource);
        }
        self.enter(next, project);
        DraftOutcome::Continue
    }

    pub(super) fn text(&self) -> Option<&str> {
        self.text_for_field(self.field)
    }

    fn is_optional_reference(field: DraftField) -> bool {
        matches!(field, DraftField::GateSource | DraftField::ExtraNodes)
    }

    fn inline_curve(&self, field: DraftField) -> Option<InlineCurve> {
        match field {
            DraftField::ControlSource => Some(InlineCurve::Control),
            DraftField::VelocitySource => Some(InlineCurve::Velocity),
            DraftField::Degrees
                if self.derived && self.transform.operation == Operation::Follow =>
            {
                Some(InlineCurve::Degrees)
            }
            _ => None,
        }
    }

    fn prune_incompatible_extra_nodes(&mut self, project: &Project) {
        let Some(base_type) = self.links.source.and_then(|id| project.node_type(id).ok()) else {
            self.links.extra_nodes.clear();
            return;
        };
        let target = self.target;
        self.links.extra_nodes.retain(|&id| {
            project.node_type(id).ok() == Some(base_type)
                && target.is_none_or(|t| id != t && !project.derives_from(id, t))
        });
    }

    fn eligible(&self, project: &Project, field: DraftField, id: Id) -> bool {
        if id == INLINE_SIDE_PLACEHOLDER_ID {
            return self.inline_curve(field).is_some();
        }
        let Ok(kind) = project.node_type(id) else {
            return false;
        };
        let type_ok = match field {
            DraftField::Notes => kind == NodeType::Notes,
            DraftField::Degrees => kind == NodeType::Values(ValueUnit::Degrees),
            DraftField::Rhythm => matches!(kind, NodeType::Rhythm | NodeType::Notes),
            DraftField::VelocitySource | DraftField::GateSource | DraftField::ControlSource => {
                kind == NodeType::Values(ValueUnit::Normalized)
            }
            DraftField::Source => match self.transform.operation {
                Operation::Chance | Operation::Stack => {
                    matches!(kind, NodeType::Notes | NodeType::Rhythm)
                }
                Operation::TimeScale
                | Operation::Shift
                | Operation::Reverse
                | Operation::Every
                | Operation::Concat => true,
                _ => kind == NodeType::Notes,
            },
            DraftField::AltSource | DraftField::ExtraNodes => {
                match self
                    .links
                    .source
                    .and_then(|src| project.node_type(src).ok())
                {
                    Some(base_type) => kind == base_type,
                    None => match self.transform.operation {
                        Operation::Stack => {
                            matches!(kind, NodeType::Notes | NodeType::Rhythm)
                        }
                        _ => true,
                    },
                }
            }
            _ => false,
        };
        type_ok
            && self
                .target
                .is_none_or(|target| id != target && !project.derives_from(id, target))
    }

    pub(super) fn references(&self, project: &Project, field: DraftField) -> Vec<DraftCandidate> {
        let query = if self.field == field {
            self.input.query.to_lowercase()
        } else {
            String::new()
        };
        let matches_q = |label: &str, detail: &str| {
            let haystack = format!("{label} {detail}").to_lowercase();
            query.split_whitespace().all(|word| haystack.contains(word))
        };
        let mut out = Vec::new();
        if field == DraftField::GateSource {
            let label = "None (keep source gate)";
            let detail = "Leave source note gate lengths unchanged";
            if matches_q(label, detail) {
                out.push(DraftCandidate {
                    id: None,
                    key: None,
                    label: label.into(),
                    detail: detail.into(),
                });
            }
        } else if field == DraftField::ExtraNodes {
            let total = 2 + self.links.extra_nodes.len();
            let label = format!("Done ({total} nodes)");
            let detail = if self.links.extra_nodes.is_empty() {
                format!("Accept 2 nodes · pick a node below to append up to {MAX_COMBINE_INPUTS}")
            } else {
                "Accept nodes · pick below to append".into()
            };
            if matches_q(&label, &detail) {
                out.push(DraftCandidate {
                    id: None,
                    key: None,
                    label,
                    detail,
                });
            }
        }

        let counts = project.pointer_counts();
        let mut named_or_shared = Vec::new();
        let mut inline_nodes = Vec::new();
        for n in project
            .nodes
            .iter()
            .take(MAX_NODES)
            .filter(|n| self.eligible(project, field, n.id))
        {
            let Ok(kind) = project.node_type(n.id) else {
                continue;
            };
            let Ok(period) = project.node_period(n.id) else {
                continue;
            };
            let ptrs = counts.get(&n.id).copied().unwrap_or(0);
            let is_visible = n.is_named() || ptrs >= 2;
            let label = n.display_name();
            let detail = if is_visible {
                format!("{} · {} steps · #{}", type_label(kind), period, n.id)
            } else {
                format!(
                    "{} · {} steps · inline · #{}",
                    type_label(kind),
                    period,
                    n.id
                )
            };
            if matches_q(&label, &detail) {
                let cand = DraftCandidate {
                    id: Some(n.id),
                    key: None,
                    label,
                    detail,
                };
                if is_visible {
                    named_or_shared.push(cand);
                } else {
                    inline_nodes.push(cand);
                }
            }
        }
        out.extend(named_or_shared);
        out.extend(inline_nodes);

        if let Some(curve) = self.inline_curve(field) {
            let (label, detail) = curve.description();
            if matches_q(label, &detail) {
                out.push(DraftCandidate {
                    id: Some(INLINE_SIDE_PLACEHOLDER_ID),
                    key: None,
                    label: label.into(),
                    detail,
                });
            }
        }
        out
    }

    fn ensure_reference(&mut self, project: &Project, field: DraftField) {
        let candidates = self.references(project, field);
        let current = self.reference(field);
        if Self::is_optional_reference(field) {
            if candidates.iter().any(|c| c.id == current) {
                return;
            }
            let selected = candidates.first().and_then(|c| c.id);
            self.set_reference(field, selected);
            return;
        }
        if current.is_some_and(|id| candidates.iter().any(|c| c.id == Some(id))) {
            return;
        }
        let selected = if field == DraftField::AltSource {
            candidates
                .iter()
                .find(|c| c.id != self.links.source)
                .or_else(|| candidates.first())
                .and_then(|c| c.id)
        } else {
            self.preferred
                .filter(|id| candidates.iter().any(|c| c.id == Some(*id)))
                .or_else(|| candidates.first().and_then(|c| c.id))
        };
        self.set_reference(field, selected);
    }

    pub(crate) fn select_candidate_row(&mut self, project: &Project, row: usize) -> bool {
        if self.field.is_choice() {
            let Some(option) = self.field.material_options().get(row) else {
                return false;
            };
            self.choose(option.value, project);
            self.input.error = None;
            true
        } else if self.field.is_reference() {
            let candidates = self.references(project, self.field);
            let Some(candidate) = candidates.get(row) else {
                return false;
            };
            self.set_reference(self.field, candidate.id);
            self.input.searching = false;
            self.input.error = None;
            true
        } else {
            false
        }
    }

    fn move_reference(&mut self, project: &Project, direction: i8) {
        let candidates = self.references(project, self.field);
        if candidates.is_empty() {
            return;
        }
        let current = self.reference(self.field);
        let index = candidates.iter().position(|c| c.id == current);
        let next = match (index, direction > 0) {
            (Some(i), true) => (i + 1).min(candidates.len() - 1),
            (Some(i), false) => i.saturating_sub(1),
            (None, true) => 0,
            (None, false) => candidates.len() - 1,
        };
        self.set_reference(self.field, candidates[next].id);
        self.input.error = None;
    }

    fn validate_extra_candidate(&self, project: &Project, id: Id) -> Result<()> {
        ensure!(
            self.eligible(project, DraftField::ExtraNodes, id),
            "Node is missing, incompatible or would create a cycle"
        );
        if self.field == DraftField::ExtraNodes {
            ensure!(
                self.references(project, DraftField::ExtraNodes)
                    .iter()
                    .any(|c| c.id == Some(id)),
                "Choose a visible source from the filtered list"
            );
        }
        Ok(())
    }

    fn validate_field(&self, project: &Project, field: DraftField) -> Result<()> {
        match field {
            DraftField::Name => {
                if self.name.trim().is_empty() {
                    ensure!(self.names_itself() || self.allows_unnamed(project),
                        "Standalone Bank nodes need a name (1–{MAX_NAME_LEN} chars) so they aren't collected at 0 pointers");
                } else {
                    validate_new_name(
                        &self.name,
                        project
                            .nodes
                            .iter()
                            .filter(|n| Some(n.id) != self.target)
                            .filter_map(|n| n.name_str()),
                        MAX_NAME_LEN,
                    )?;
                }
            }
            DraftField::GateSource => {
                if let Some(id) = self.links.gate_source {
                    ensure!(
                        self.eligible(project, DraftField::GateSource, id),
                        "Gate source is missing, incompatible or would create a cycle"
                    );
                }
                if self.field == DraftField::GateSource {
                    ensure!(
                        self.references(project, DraftField::GateSource)
                            .iter()
                            .any(|c| c.id == self.links.gate_source),
                        "Choose a visible option from the filtered list"
                    );
                }
            }
            DraftField::ExtraNodes => {
                for &id in &self.links.extra_nodes {
                    ensure!(
                        self.eligible(project, DraftField::ExtraNodes, id),
                        "Node is missing, incompatible or would create a cycle"
                    );
                }
                if self.field == DraftField::ExtraNodes && self.links.extra_cursor.is_none() {
                    ensure!(
                        self.references(project, DraftField::ExtraNodes)
                            .iter()
                            .any(|c| c.id.is_none()),
                        "Clear filter to accept or choose a visible node"
                    );
                }
            }
            f if f.is_reference() => {
                let id = self
                    .reference(f)
                    .context("Choose a compatible source from the list")?;
                ensure!(
                    self.eligible(project, f, id),
                    "Source is missing, incompatible or would create a cycle"
                );
                if self.field == f {
                    ensure!(
                        self.references(project, f).iter().any(|c| c.id == Some(id)),
                        "Choose a visible source from the filtered list"
                    );
                }
            }
            _ => self.check_input(field)?,
        }
        Ok(())
    }

    /// Only the fields in the selected operation participate. A stale reference
    /// must fail before the body is passed to either the preview or the document.
    pub(super) fn candidate_body(
        &self,
        project: &Project,
    ) -> Result<(NodeBody, Vec<(usize, NodeBody)>)> {
        let existing = self.target.and_then(|id| project.node(id)).map(|n| &n.body);
        if !self.derived {
            return Ok((self.generator.body(existing)?, Vec::new()));
        }
        let operation = self.transform.operation;
        let mut inputs = operation
            .fields()
            .iter()
            .copied()
            .filter(|field| field.is_reference());
        let main_field = inputs.next().context("Missing main input")?;
        let main = match &self.wrap {
            Some((_, input, _)) => *input,
            None => {
                self.validate_field(project, main_field)?;
                self.reference(main_field).context("Choose a main input")?
            }
        };
        let mut inline_sides = Vec::new();
        let mut side = Vec::new();
        for field in inputs {
            self.validate_field(project, field)?;
            if field == DraftField::ExtraNodes {
                side.extend(&self.links.extra_nodes);
            } else if let Some(id) = self.reference(field) {
                if id == INLINE_SIDE_PLACEHOLDER_ID {
                    let curve = self
                        .inline_curve(field)
                        .context("Missing inline side curve")?;
                    inline_sides.push((side.len(), curve.body()));
                }
                side.push(id);
            }
        }
        let body = if let Some(op) = self.transform.parse_operation(&self.generator)? {
            NodeBody::Apply {
                bypassed: self.transform.bypassed && op.can_bypass(),
                op,
                main,
                side,
            }
        } else {
            let base_period = project.node_period(main)?;
            let changes = match existing {
                Some(NodeBody::Variation { changes, .. }) => changes
                    .iter()
                    .filter(|c| u64::from(c.step) < base_period)
                    .cloned()
                    .collect(),
                _ => Vec::new(),
            };
            NodeBody::Variation {
                base: main,
                changes,
            }
        };
        Ok((body, inline_sides))
    }

    fn submission(&self, project: &Project) -> Result<DraftSubmission> {
        if self.wrap.is_none() {
            self.validate_field(project, DraftField::Name)?;
        }
        let (body, inline_sides) = self.candidate_body(project)?;
        let needed_new = usize::from(self.target.is_none()) + inline_sides.len();
        ensure!(
            project.nodes.len() + needed_new <= MAX_NODES,
            "The node library is full ({MAX_NODES} definitions)"
        );
        if let Some(id) = self.target {
            ensure!(project.node(id).is_some(), "The edited node was removed");
        }
        // Signature validation catches depth, type, and period overflow without compiling
        // the arrangement or touching its instruments/assets.
        let (preview, root) = preview_project(project, &body, &inline_sides, self.target)?;
        preview.node_type(root)?;
        let name = if self.wrap.is_some() {
            // In-place wrapping creates an unnamed 1-pointer inline node.
            None
        } else {
            let trimmed = self.name.trim();
            if trimmed.is_empty() {
                if self.names_itself() {
                    let auto = match &body {
                        NodeBody::Apply { op, main, .. } => {
                            crate::derivation_name(project, op, *main)
                        }
                        NodeBody::Variation { base, .. } => {
                            let source = project
                                .node(*base)
                                .map_or_else(|| "Node".to_string(), |n| n.display_name());
                            unique_name(
                                &format!("{source} variation"),
                                project.nodes.iter().filter_map(|n| n.name_str()),
                                MAX_NAME_LEN,
                            )
                        }
                        _ => self.default_bank_name(project),
                    };
                    Some(auto)
                } else {
                    None
                }
            } else {
                Some(trimmed.to_string())
            }
        };
        Ok(DraftSubmission {
            target: self.target,
            wrap: self.wrap.as_ref().map(|(site, ..)| *site),
            name,
            body,
            inline_sides,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Node;

    fn send_keys(draft: &mut Draft, project: &Project, keys: &str) -> DraftOutcome {
        let mut out = DraftOutcome::Continue;
        for ch in keys.chars() {
            let code = if ch == '\n' {
                KeyCode::Enter
            } else {
                KeyCode::Char(ch)
            };
            out = draft.handle_key(project, KeyEvent::new(code, KeyModifiers::NONE));
        }
        out
    }

    fn ctrl_enter(draft: &mut Draft, project: &Project) -> DraftOutcome {
        draft.handle_key(
            project,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL),
        )
    }

    #[test]
    fn euclidean_rotation_uses_the_same_valid_period_as_preview_and_submission() {
        let project = Project::demo();
        let mut draft = Draft::new_node_for_key('e', &project).unwrap();
        for invalid in ["-32768", "0", "65536", ""] {
            draft.generator.period = invalid.into();
            draft.enter(DraftField::Rotation, &project);
            assert!(draft
                .validate_field(&project, DraftField::Rotation)
                .is_err());
            assert!(draft.candidate_body(&project).is_err());
            assert!(matches!(
                ctrl_enter(&mut draft, &project),
                DraftOutcome::Continue
            ));
            assert!(draft.input.error.is_some());
        }
        draft.generator.period = "16".into();
        draft.generator.rotation = "-15".into();
        draft.enter(DraftField::Rotation, &project);
        let preview = draft.candidate_body(&project).unwrap().0;
        let DraftOutcome::Submit(submission) = ctrl_enter(&mut draft, &project) else {
            panic!("expected valid Euclidean pattern");
        };
        assert_eq!(submission.body, preview);
    }

    #[test]
    fn committing_a_pending_extra_source_advances_to_submission_once() {
        let project = Project::demo();
        let mut draft = Draft::derive(None);
        draft.field = DraftField::Operation;
        draft.choose(MaterialChoice::Operation(Operation::Stack), &project);
        draft.enter(DraftField::ExtraNodes, &project);
        let (row, extra) = draft
            .references(&project, DraftField::ExtraNodes)
            .into_iter()
            .enumerate()
            .find_map(|(i, candidate)| candidate.id.map(|id| (i, id)))
            .expect("compatible extra source");
        assert!(draft.select_candidate_row(&project, row));
        let DraftOutcome::Submit(submission) = ctrl_enter(&mut draft, &project) else {
            panic!("{:?}", draft.input.error);
        };
        let NodeBody::Apply { side, .. } = submission.body else {
            panic!("expected a Stack");
        };
        assert_eq!(side.len(), 2);
        assert_eq!(side[1], extra);
    }

    #[test]
    fn standalone_bank_node_prefills_unique_name_accepts_ctrl_enter_and_rejects_blank() {
        let project = Project::demo();

        // 1. `new_node_for_key('n')` prefills a unique Bank name and commits on Ctrl+Enter.
        let mut draft = Draft::new_node_for_key('n', &project).unwrap();
        assert_eq!(draft.field, DraftField::Name);
        assert!(!draft.name.trim().is_empty());
        assert!(draft.input.replace_on_type);
        let DraftOutcome::Submit(sub) = ctrl_enter(&mut draft, &project) else {
            panic!(
                "Ctrl+Enter on standalone Bank node failed: {:?}",
                draft.input.error
            );
        };
        assert!(sub.name.is_some());
        assert!(matches!(
            sub.body,
            NodeBody::Notes {
                length_steps: 16,
                ref events
            } if events.is_empty()
        ));

        // 2. Clearing the Bank node name explains why unattached 0-pointer nodes require a name.
        let mut blank = Draft::new_node_for_key('r', &project).unwrap();
        blank.handle_key(
            &project,
            KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        assert_eq!(
            send_keys(&mut blank, &project, "\n"),
            DraftOutcome::Continue
        );
        assert!(
            blank
                .input
                .error
                .as_deref()
                .is_some_and(|e| e.contains("0 pointers")),
            "expected 0-pointer Bank naming error, got {:?}",
            blank.input.error
        );

        // 3. Only the 7 source-node shortcuts open a new source draft.
        assert!(Draft::new_node_for_key('m', &project).is_none());
    }

    #[test]
    fn wrap_creates_unnamed_inline_velocity_control_and_follow_with_inline_side_curve() {
        let project = Project::demo();
        let notes_id = project
            .nodes
            .iter()
            .find(|n| project.node_type(n.id).ok() == Some(NodeType::Notes))
            .expect("demo has a Notes node")
            .id;
        let site = ChainSite::Node(notes_id);

        // 1. Wrap Velocity creates an unnamed 1-pointer inline transform with 0..200% scale.
        let mut vel = Draft::wrap_velocity(&project, site, notes_id, "Lead".into());
        assert_eq!(vel.field, DraftField::VelocityScale);
        let DraftOutcome::Submit(vel_sub) = send_keys(&mut vel, &project, "140\n") else {
            panic!("wrap Velocity failed: {:?}", vel.input.error);
        };
        assert_eq!(vel_sub.name, None);
        assert_eq!(vel_sub.wrap, Some(site));
        assert!(matches!(
            vel_sub.body,
            NodeBody::Apply {
                op: TransformOp::Velocity { scale },
                bypassed: false,
                main,
                ref side,
            } if main == notes_id && side.is_empty() && (scale - 1.4).abs() < 1e-6
        ));

        // 2. Wrap Control on a project with zero normalized Values offers `+ New inline control curve`.
        let empty_vals_project = {
            let mut p = Project::empty();
            p.nodes.push(Node::named(
                1,
                "Motif",
                NodeBody::Notes {
                    length_steps: 16,
                    events: Vec::new(),
                },
            ));
            p
        };
        let mut ctrl = Draft::wrap_control(
            &empty_vals_project,
            ChainSite::Node(1),
            1,
            "Lead".into(),
            Some("env_mod".into()),
        );
        assert_eq!(ctrl.field, DraftField::ControlSource);
        assert_eq!(ctrl.links.control_source, Some(INLINE_SIDE_PLACEHOLDER_ID));
        let DraftOutcome::Submit(ctrl_sub) = ctrl_enter(&mut ctrl, &empty_vals_project) else {
            panic!(
                "wrap Control with inline curve failed: {:?}",
                ctrl.input.error
            );
        };
        assert_eq!(ctrl_sub.name, None);
        assert_eq!(ctrl_sub.inline_sides.len(), 1);
        assert_eq!(ctrl_sub.inline_sides[0].0, 0);
        assert!(matches!(
            ctrl_sub.body,
            NodeBody::Apply {
                op: TransformOp::Control { ref target },
                main: 1,
                ref side,
                ..
            } if target == "env_mod" && side.as_slice() == [INLINE_SIDE_PLACEHOLDER_ID]
        ));

        // 3. Standalone Derive Variation auto-names and constructs `NodeBody::Variation`.
        let mut vary = Draft::derive(Some(notes_id));
        let DraftOutcome::Submit(vary_sub) = send_keys(&mut vary, &project, "\na\n") else {
            panic!("Derive Variation failed: {:?}", vary.input.error);
        };
        assert!(vary_sub.name.is_some());
        assert!(matches!(
            vary_sub.body,
            NodeBody::Variation { base, ref changes } if base == notes_id && changes.is_empty()
        ));
    }

    #[test]
    fn percent_node_draft_fields_accept_bare_percent_and_edit_roundtrips_percent() {
        let mut project = Project::demo();
        let next_id = project.max_id() + 1;
        let deg_id = next_id;
        let rhy_id = next_id + 1;
        let from_id = next_id + 2;
        project.nodes.push(Node::named(
            deg_id,
            "TestDeg",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.0,
                }],
            },
        ));
        project.nodes.push(Node::named(
            rhy_id,
            "TestRhy",
            NodeBody::Rhythm {
                steps: vec![true; 16],
            },
        ));
        project.nodes.push(Node::named(
            from_id,
            "FullVelFrom",
            NodeBody::Apply {
                op: TransformOp::NotesFromValues {
                    degree_offset: 0,
                    velocity: Velocity::MAX,
                    gate: NoteGate::new(0.5).unwrap(),
                },
                bypassed: false,
                main: deg_id,
                side: vec![rhy_id],
            },
        ));

        // 1. NotesFromValues Velocity accepts bare "60" as 0.60.
        let mut from_draft = Draft::derive(None);
        send_keys(&mut from_draft, &project, "BareVel\nf\n\n\n");
        assert_eq!(from_draft.field, DraftField::Velocity);
        let DraftOutcome::Submit(sub) = send_keys(&mut from_draft, &project, "60\n0.5\n") else {
            panic!(
                "NotesFromValues bare velocity failed: {:?}",
                from_draft.input.error
            );
        };
        assert!(matches!(
            sub.body,
            NodeBody::Apply {
                op: TransformOp::NotesFromValues { velocity, .. },
                ..
            } if (velocity.as_f32() - 0.60).abs() < 1e-6
        ));

        // Editing an existing NotesFromValues with velocity = 1.0 prefills "100%" and preserves 1.0.
        let mut edit_from = Draft::edit(&project, from_id).unwrap();
        assert_eq!(edit_from.transform.velocity, "100%");
        let DraftOutcome::Submit(edit_sub) = ctrl_enter(&mut edit_from, &project) else {
            panic!("Edit NotesFromValues failed: {:?}", edit_from.input.error);
        };
        assert!(matches!(
            edit_sub.body,
            NodeBody::Apply {
                op: TransformOp::NotesFromValues { velocity, .. },
                ..
            } if (velocity.as_f32() - 1.0).abs() < 1e-6
        ));

        // 2. Swing amount accepts bare "20" as 0.20 and rejects bare "60" (> 45%).
        let mut swing_draft = Draft::derive(None);
        send_keys(&mut swing_draft, &project, "BareSwing\nw\n");
        assert_eq!(swing_draft.field, DraftField::SwingAmount);
        assert_eq!(
            send_keys(&mut swing_draft, &project, "60\n"),
            DraftOutcome::Continue
        );
        assert!(swing_draft
            .input
            .error
            .as_deref()
            .is_some_and(|e| e.contains("0–45%")));
        swing_draft.handle_key(
            &project,
            KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        let DraftOutcome::Submit(swing_sub) = send_keys(&mut swing_draft, &project, "20\n") else {
            panic!("Swing bare 20 failed: {:?}", swing_draft.input.error);
        };
        assert!(matches!(
            swing_sub.body,
            NodeBody::Apply {
                op: TransformOp::Swing { amount },
                ..
            } if (amount - 0.20).abs() < 1e-6
        ));

        // 3. Chance probability accepts bare "60" as 0.60.
        let mut chance_draft = Draft::derive(None);
        send_keys(&mut chance_draft, &project, "BareChance\nc\n");
        assert_eq!(chance_draft.field, DraftField::Probability);
        let DraftOutcome::Submit(chance_sub) = send_keys(&mut chance_draft, &project, "60\n\n")
        else {
            panic!("Chance bare 60 failed: {:?}", chance_draft.input.error);
        };
        assert!(matches!(
            chance_sub.body,
            NodeBody::Apply {
                op: TransformOp::Chance { probability, .. },
                ..
            } if (probability - 0.60).abs() < 1e-6
        ));

        // 4. Normalized SeededValues bounds keep normalized semantics ("0" -> 0.0, "1" -> 1.0).
        let mut seed_draft = Draft::new_node_for_key('s', &project).unwrap();
        let DraftOutcome::Submit(seed_sub) =
            send_keys(&mut seed_draft, &project, "NormSeed\n\n\n\n\n")
        else {
            panic!("SeededValues defaults failed: {:?}", seed_draft.input.error);
        };
        assert!(matches!(
            seed_sub.body,
            NodeBody::SeededValues { min, max, .. }
                if (min - 0.0).abs() < 1e-6 && (max - 1.0).abs() < 1e-6
        ));
    }
}
