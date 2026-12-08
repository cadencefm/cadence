//! Cancellable node authoring drafts and typed source choices covering all source kinds,
//! all 18 `TransformOp` transforms, and `NodeBody::Variation`.
//!
//! A draft owns presentation input only. It never allocates authored identities
//! or edits a Project; its final submission uses the ordinary application commit path.
use super::form::{
    bounded, bounded_integer, parse_midi_note, parse_percent_in, unique_name,
    INLINE_SIDE_PLACEHOLDER_ID,
};
pub use super::form::{
    DraftCandidate, DraftField, DraftFieldView, DraftInput, DraftOutcome, DraftSubmission,
    DraftView,
};
use super::pattern_view::{preview_project, type_label};
use crate::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crate::param_ops::{parse_normalized, parse_percent};
use crate::ChainSite;
use anyhow::{ensure, Context, Result};
use cadence_core::material::{
    ArpMode, Id, NodeBody, NodeType, Project, TransformOp, ValuePoint, ValueUnit, ARP_RATE,
    DEGREE_OFFSET, EVERY_INTERVAL, MAX_BARS, MAX_LITERAL_STEPS, MAX_NODES, RATCHET_COUNT,
    SHIFT_STEPS, SWING_AMOUNT, TIME_SCALE_FACTOR, TRANSPOSE_SEMITONES, VELOCITY_SCALE,
};
use cadence_core::music::MAX_STEPS_PER_BAR;
use cadence_core::params::ValueMode;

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

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub(super) derived: bool,
    /// Set when the form adds a transform to a chain: where it goes, the node it will read
    /// and the name of what reads the chain.
    pub(super) wrap: Option<(ChainSite, Id, String)>,
    pub(super) target: Option<Id>,
    pub(super) preferred: Option<Id>,
    pub(super) field: DraftField,
    pub(super) kind: NewKind,
    pub(super) operation: Operation,
    pub(super) bypassed: bool,
    pub(super) interpolation: ValueMode,
    pub(super) arp_mode: ArpMode,
    pub(super) name: String,
    pub(super) name_edited: bool,
    pub(super) period: String,
    pub(super) pulses: String,
    pub(super) rotation: String,
    pub(super) seed: String,
    pub(super) minimum: String,
    pub(super) maximum: String,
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
    pub(super) replace_on_type: bool,
    pub(super) query: String,
    pub(super) searching: bool,
    pub(super) error: Option<String>,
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
            kind: NewKind::Notes,
            operation: Operation::Follow,
            bypassed: false,
            interpolation: ValueMode::Hold,
            arp_mode: ArpMode::Up,
            name: String::new(),
            name_edited: false,
            period: "16".into(),
            pulses: "5".into(),
            rotation: "0".into(),
            seed: "771".into(),
            minimum: "0".into(),
            maximum: "1".into(),
            semitones: "12".into(),
            velocity_scale: "80%".into(),
            control_target: "cutoff".into(),
            degree_offset: "0".into(),
            velocity: "80%".into(),
            gate: "0.75".into(),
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
            notes: None,
            degrees: None,
            rhythm: None,
            source: None,
            alt_source: None,
            extra_nodes: Vec::new(),
            extra_cursor: None,
            velocity_source: None,
            gate_source: None,
            control_source: None,
            replace_on_type: false,
            query: String::new(),
            searching: false,
            error: None,
        }
    }

    /// Construct a standalone Bank node creation draft pre-selected to a `Mode::Create`
    /// shortcut key (`n`, `r`, `d`, `v`, `s`, `g`, `e`) and positioned on `DraftField::Name`
    /// with a unique default Bank name ready for `Enter` or `Ctrl+Enter`.
    pub(crate) fn new_node_for_key(choice: char, project: &Project) -> Option<Self> {
        let kind = match choice.to_ascii_lowercase() {
            'n' => NewKind::Notes,
            'r' => NewKind::Rhythm,
            'd' => NewKind::Degrees,
            'v' => NewKind::Values,
            's' => NewKind::Seed,
            'g' => NewKind::SeedDegrees,
            'e' => NewKind::Euclidean,
            _ => return None,
        };
        let mut draft = Self::new_node();
        draft.apply_new_kind(kind);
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
            operation: Operation::Swing,
            notes: Some(input),
            source: Some(input),
            degrees: Some(input),
            ..Self::new_node()
        };
        draft.enter(DraftField::Operation, project);
        draft
    }

    /// Wrap `site` in a `TransformOp::Velocity` stage, landing directly on `VelocityScale`.
    pub fn wrap_velocity(project: &Project, site: ChainSite, input: Id, reader: String) -> Self {
        let mut draft = Self::wrap(project, site, input, reader);
        draft.operation = Operation::Velocity;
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
        draft.operation = Operation::Control;
        if let Some(t) = target.filter(|s| !s.trim().is_empty()) {
            draft.control_target = t;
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
                draft.name_edited = true;
                draft.kind = NewKind::Euclidean;
                draft.period = steps.to_string();
                draft.pulses = pulses.to_string();
                draft.rotation = rotation.to_string();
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
                draft.name_edited = true;
                draft.kind = match unit {
                    ValueUnit::Normalized => NewKind::Seed,
                    ValueUnit::Degrees => NewKind::SeedDegrees,
                };
                draft.period = period.to_string();
                draft.seed = seed.to_string();
                draft.minimum = if *unit == ValueUnit::Degrees {
                    format!("{:.0}", min.round())
                } else {
                    min.to_string()
                };
                draft.maximum = if *unit == ValueUnit::Degrees {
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
                draft.kind = NewKind::Notes;
                draft.name = name;
                draft.name_edited = true;
                draft.period = length_steps.to_string();
                draft.enter(DraftField::Name, project);
                Ok(draft)
            }
            NodeBody::Rhythm { steps } => {
                let mut draft = Self::new_node();
                draft.target = Some(target);
                draft.kind = NewKind::Rhythm;
                draft.name = name;
                draft.name_edited = true;
                draft.period = steps.len().to_string();
                draft.enter(DraftField::Name, project);
                Ok(draft)
            }
            NodeBody::Values {
                unit, period, mode, ..
            } => {
                let mut draft = Self::new_node();
                draft.target = Some(target);
                draft.kind = if *unit == ValueUnit::Degrees {
                    NewKind::Degrees
                } else {
                    NewKind::Values
                };
                draft.name = name;
                draft.name_edited = true;
                draft.period = period.to_string();
                draft.interpolation = *mode;
                draft.enter(DraftField::Name, project);
                Ok(draft)
            }
            NodeBody::Variation { base, .. } => {
                let mut draft = Self::derive(None);
                draft.target = Some(target);
                draft.name = name;
                draft.name_edited = true;
                draft.operation = Operation::Variation;
                draft.notes = Some(*base);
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
                draft.name_edited = true;
                draft.bypassed = *bypassed;
                match op {
                    TransformOp::Follow => {
                        draft.operation = Operation::Follow;
                        draft.notes = Some(*main);
                        draft.degrees = side.first().copied();
                    }
                    TransformOp::Mask => {
                        draft.operation = Operation::Mask;
                        draft.notes = Some(*main);
                        draft.rhythm = side.first().copied();
                    }
                    TransformOp::Transpose { semitones } => {
                        draft.operation = Operation::Transpose;
                        draft.notes = Some(*main);
                        draft.semitones = semitones.to_string();
                    }
                    TransformOp::Velocity { scale } => {
                        draft.operation = Operation::Velocity;
                        draft.notes = Some(*main);
                        draft.velocity_scale = format!("{:.0}%", scale * 100.0);
                    }
                    TransformOp::Shape => {
                        draft.operation = Operation::Shape;
                        draft.notes = Some(*main);
                        draft.velocity_source = side.first().copied();
                        draft.gate_source = side.get(1).copied();
                    }
                    TransformOp::Control {
                        target: ctrl_target,
                    } => {
                        draft.operation = Operation::Control;
                        draft.notes = Some(*main);
                        draft.control_source = side.first().copied();
                        draft.control_target = ctrl_target.clone();
                    }
                    TransformOp::NotesFromValues {
                        degree_offset,
                        velocity,
                        gate,
                    } => {
                        draft.operation = Operation::From;
                        draft.degrees = Some(*main);
                        draft.rhythm = side.first().copied();
                        draft.degree_offset = degree_offset.to_string();
                        draft.velocity = format!("{:.0}%", velocity * 100.0);
                        draft.gate = gate.to_string();
                    }
                    TransformOp::TimeScale { num, den } => {
                        draft.operation = Operation::TimeScale;
                        draft.source = Some(*main);
                        draft.time_num = num.to_string();
                        draft.time_den = den.to_string();
                    }
                    TransformOp::Swing { amount } => {
                        draft.operation = Operation::Swing;
                        draft.notes = Some(*main);
                        draft.swing_amount = format!("{:.0}%", amount * 100.0);
                    }
                    TransformOp::Ratchet { count } => {
                        draft.operation = Operation::Ratchet;
                        draft.notes = Some(*main);
                        draft.ratchet_count = count.to_string();
                    }
                    TransformOp::Shift { steps } => {
                        draft.operation = Operation::Shift;
                        draft.source = Some(*main);
                        draft.shift_steps = steps.to_string();
                    }
                    TransformOp::Reverse => {
                        draft.operation = Operation::Reverse;
                        draft.source = Some(*main);
                    }
                    TransformOp::Chance { probability, seed } => {
                        draft.operation = Operation::Chance;
                        draft.source = Some(*main);
                        draft.probability = format!("{:.0}%", probability * 100.0);
                        draft.seed = seed.to_string();
                    }
                    TransformOp::Every { interval } => {
                        draft.operation = Operation::Every;
                        draft.every_interval = interval.to_string();
                        draft.source = Some(*main);
                        draft.alt_source = side.first().copied();
                    }
                    TransformOp::Arp { mode, rate } => {
                        draft.operation = Operation::Arp;
                        draft.notes = Some(*main);
                        draft.arp_mode = *mode;
                        draft.arp_rate = rate.to_string();
                    }
                    TransformOp::RangeFold {
                        low_midi,
                        high_midi,
                    } => {
                        draft.operation = Operation::RangeFold;
                        draft.notes = Some(*main);
                        draft.low_midi = cadence_core::music::note_name(*low_midi);
                        draft.high_midi = cadence_core::music::note_name(*high_midi);
                    }
                    TransformOp::Concat => {
                        draft.operation = Operation::Concat;
                        draft.source = Some(*main);
                        draft.alt_source = side.first().copied();
                        draft.extra_nodes = side.get(1..).map(<[Id]>::to_vec).unwrap_or_default();
                        draft.extra_cursor = None;
                    }
                    TransformOp::Stack => {
                        draft.operation = Operation::Stack;
                        draft.source = Some(*main);
                        draft.alt_source = side.first().copied();
                        draft.extra_nodes = side.get(1..).map(<[Id]>::to_vec).unwrap_or_default();
                        draft.extra_cursor = None;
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
        self.error = Some(error);
    }

    fn apply_new_kind(&mut self, kind: NewKind) {
        let prev = self.kind;
        self.kind = kind;
        if kind == NewKind::SeedDegrees && prev != NewKind::SeedDegrees {
            self.minimum = "-7".into();
            self.maximum = "7".into();
        } else if kind == NewKind::Seed && prev == NewKind::SeedDegrees {
            self.minimum = "0".into();
            self.maximum = "1".into();
        }
    }

    fn default_bank_name(&self, project: &Project) -> String {
        unique_name(
            self.kind.default_name(),
            project.nodes.iter().filter_map(|n| n.name_str()),
            120,
        )
    }

    pub fn handle_key(&mut self, project: &Project, key: KeyEvent) -> DraftOutcome {
        if key.kind == KeyEventKind::Release {
            return DraftOutcome::Continue;
        }
        if key.code == KeyCode::Esc {
            if self.field.is_reference() && (self.searching || !self.query.is_empty()) {
                self.searching = false;
                self.query.clear();
                self.error = None;
                self.ensure_reference(project, self.field);
                return DraftOutcome::Continue;
            }
            return DraftOutcome::Cancel;
        }
        if key.kind == KeyEventKind::Repeat
            && (matches!(key.code, KeyCode::Enter | KeyCode::BackTab)
                || self.field.is_choice()
                    && matches!(key.code, KeyCode::Char(c) if c != 'j' && c != 'k'))
        {
            return DraftOutcome::Continue;
        }
        if key.code == KeyCode::BackTab {
            self.previous(project);
            return DraftOutcome::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Enter => return self.commit_defaults(project),
                KeyCode::Char('u') => {
                    if self.field.is_reference() {
                        self.query.clear();
                        self.searching = true;
                        self.ensure_reference(project, self.field);
                    } else if let Some(text) = self.text_mut() {
                        text.clear();
                        self.replace_on_type = false;
                        if self.field == DraftField::Name {
                            self.name_edited = true;
                        }
                    }
                    self.error = None;
                }
                _ => {}
            }
            return DraftOutcome::Continue;
        }
        if key.modifiers.contains(KeyModifiers::ALT) {
            return DraftOutcome::Continue;
        }
        if self.field.is_choice() {
            let options = self.choices();
            let current = self.choice_index();
            let select = match key.code {
                KeyCode::Char('j') | KeyCode::Down => Some((current + 1).min(options.len() - 1)),
                KeyCode::Char('k') | KeyCode::Up => Some(current.saturating_sub(1)),
                KeyCode::Char(c) => options
                    .iter()
                    .position(|choice| choice.0 == c.to_ascii_lowercase()),
                _ => None,
            };
            if let Some(index) = select {
                self.choose(index, project);
                self.error = None;
                if matches!(key.code, KeyCode::Char(c) if c != 'j' && c != 'k') {
                    return self.advance(project);
                }
            }
            return match key.code {
                KeyCode::Enter => self.advance(project),
                KeyCode::Backspace => {
                    self.previous(project);
                    DraftOutcome::Continue
                }
                _ => DraftOutcome::Continue,
            };
        }
        if self.field.is_reference() {
            match key.code {
                KeyCode::Char('/') if !self.searching => {
                    self.searching = true;
                    self.query.clear();
                    self.error = None;
                }
                KeyCode::Char('x') if !self.searching && self.field == DraftField::ExtraNodes => {
                    self.extra_nodes.pop();
                    self.error = None;
                }
                KeyCode::Down => self.move_reference(project, 1),
                KeyCode::Up => self.move_reference(project, -1),
                KeyCode::Char('j') if !self.searching => self.move_reference(project, 1),
                KeyCode::Char('k') if !self.searching => self.move_reference(project, -1),
                KeyCode::Char(c) if self.searching && !c.is_control() => {
                    if self.query.chars().count() < 120 {
                        self.query.push(c);
                    }
                    self.ensure_reference(project, self.field);
                    self.error = None;
                }
                KeyCode::Backspace if self.searching => {
                    self.query.pop();
                    self.ensure_reference(project, self.field);
                    self.error = None;
                }
                KeyCode::Enter | KeyCode::Tab if self.searching => {
                    self.searching = false;
                }
                KeyCode::Backspace => self.previous(project),
                KeyCode::Enter => return self.advance(project),
                _ => {}
            }
            return DraftOutcome::Continue;
        }
        match key.code {
            KeyCode::Enter => self.advance(project),
            KeyCode::Backspace => {
                let replace = self.replace_on_type;
                if let Some(text) = self.text_mut() {
                    if replace {
                        text.clear();
                    } else {
                        text.pop();
                    }
                }
                if self.field == DraftField::Name {
                    self.name_edited = true;
                }
                self.replace_on_type = false;
                self.error = None;
                DraftOutcome::Continue
            }
            KeyCode::Char(c) if !c.is_control() => {
                let replace = self.replace_on_type;
                let maximum = match self.field {
                    DraftField::Name | DraftField::ControlTarget => 120,
                    _ => 32,
                };
                if let Some(text) = self.text_mut() {
                    if replace {
                        text.clear();
                    }
                    if text.chars().count() < maximum {
                        text.push(c);
                    } else {
                        self.error = Some(format!("Input is limited to {maximum} characters"));
                    }
                }
                if self.field == DraftField::Name {
                    self.name_edited = true;
                }
                self.replace_on_type = false;
                if self.text().is_some_and(|s| s.chars().count() < maximum) {
                    self.error = None;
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
            let main_input = match self.operation {
                self::Operation::From => Degrees,
                self::Operation::TimeScale
                | self::Operation::Shift
                | self::Operation::Reverse
                | self::Operation::Chance
                | self::Operation::Every
                | self::Operation::Concat
                | self::Operation::Stack => Source,
                _ => Notes,
            };
            let wrapping = self.wrap.is_some();
            fields.extend(
                match self.operation {
                    self::Operation::Follow => vec![Notes, Degrees],
                    self::Operation::Mask => vec![Notes, Rhythm],
                    self::Operation::Transpose => vec![Notes, Semitones],
                    self::Operation::Velocity => vec![Notes, VelocityScale],
                    self::Operation::Shape => vec![Notes, VelocitySource, GateSource],
                    self::Operation::Control => vec![Notes, ControlSource, ControlTarget],
                    self::Operation::From => {
                        vec![Degrees, Rhythm, DegreeOffset, Velocity, Gate]
                    }
                    self::Operation::TimeScale => vec![Source, TimeNum, TimeDen],
                    self::Operation::Swing => vec![Notes, SwingAmount],
                    self::Operation::Ratchet => vec![Notes, RatchetCount],
                    self::Operation::Shift => vec![Source, ShiftSteps],
                    self::Operation::Reverse => vec![Source],
                    self::Operation::Chance => vec![Source, Probability, Seed],
                    self::Operation::Every => vec![EveryInterval, Source, AltSource],
                    self::Operation::Arp => vec![Notes, ArpMode, ArpRate],
                    self::Operation::RangeFold => vec![Notes, LowMidi, HighMidi],
                    self::Operation::Concat | self::Operation::Stack => {
                        vec![Source, AltSource, ExtraNodes]
                    }
                    self::Operation::Variation => vec![Notes],
                }
                .into_iter()
                .filter(|field| !(wrapping && *field == main_input)),
            );
            fields
        } else if self.target.is_some() {
            match self.kind {
                NewKind::Euclidean => vec![Name, Period, Pulses, Rotation],
                NewKind::Seed | NewKind::SeedDegrees => {
                    vec![Name, ValueUnit, Period, Seed, Minimum, Maximum]
                }
                NewKind::Values => vec![Name, Period, Interpolation],
                _ => vec![Name, Period],
            }
        } else {
            let mut fields = vec![Kind, Name, Period];
            match self.kind {
                NewKind::Values => fields.push(Interpolation),
                NewKind::Seed | NewKind::SeedDegrees => fields.extend([Seed, Minimum, Maximum]),
                NewKind::Euclidean => fields.extend([Pulses, Rotation]),
                _ => {}
            }
            fields
        }
    }

    pub(super) fn choices(&self) -> &'static [(char, &'static str, &'static str)] {
        Self::choices_for_field(self.field)
    }

    pub(super) fn choices_for_field(
        field: DraftField,
    ) -> &'static [(char, &'static str, &'static str)] {
        match field {
            DraftField::Kind => &[
                ('n', "Notes", "Literal notes/chords; starts empty"),
                ('r', "Rhythm", "Literal trigger steps; starts empty"),
                ('d', "Degrees", "Held scale-degree offsets; starts at zero"),
                ('v', "Values", "Normalized 0–1 control points"),
                ('s', "Seeded values", "Deterministic normalized values"),
                ('g', "Seeded degrees", "Deterministic scale-degree offsets"),
                ('e', "Euclidean", "Bjorklund rhythm E(pulses, steps, rot)"),
            ],
            DraftField::Operation => &[
                (
                    'l',
                    "Follow",
                    "Notes shifted by a degree curve (replaces inherited harmony)",
                ),
                ('m', "Mask", "Notes gated by Rhythm or Notes onsets"),
                ('t', "Transpose", "Degree notes shifted in semitones"),
                ('y', "Velocity", "Multiply note velocities by 0–200%"),
                ('g', "Shape", "Envelope Notes velocity (and optional gate)"),
                (
                    'u',
                    "Control",
                    "Per-note Rack parameter lock from a normalized curve",
                ),
                (
                    'f',
                    "Notes from values",
                    "Degree values played on a trigger source",
                ),
                ('x', "Time scale", "Fast/slow ratio num/den on any node"),
                ('w', "Swing", "Sub-step 16th-note swing delay (0–45%)"),
                (
                    'r',
                    "Ratchet",
                    "Subdivide each active hit into 1–8 retriggers",
                ),
                ('h', "Shift", "Rotate any node in time by signed steps"),
                ('v', "Reverse", "Play any node backwards over its period"),
                ('c', "Chance", "Deterministic per-hit probability gate"),
                ('e', "Every", "Switch to alt node every Nth cycle"),
                ('p', "Arp", "Arpeggiate held chord tones (up/down/ud/rand)"),
                ('o', "Range fold", "Octave-fold notes into [low, high] MIDI"),
                ('n', "Concat", "Sequence 2–16 same-type nodes end-to-end"),
                ('s', "Stack", "Layer 2–16 Notes or Rhythm nodes together"),
                (
                    'a',
                    "Variation",
                    "Sparse per-step override following a base Notes node",
                ),
            ],
            DraftField::Interpolation => &[
                ('h', "Hold", "Keep each point until the next point"),
                ('r', "Ramp", "Interpolate continuously between points"),
            ],
            DraftField::ValueUnit => &[
                ('n', "Normalized", "Scalar values in 0.0–1.0"),
                ('d', "Degrees", "Integer scale-degree offsets (-63..63)"),
            ],
            DraftField::ArpMode => &[
                ('u', "Up", "Ascending chord order"),
                ('d', "Down", "Descending chord order"),
                ('p', "Up-Down", "Ping-pong ascending then descending"),
                ('r', "Random", "Deterministic pseudo-random chord tone"),
            ],
            _ => &[],
        }
    }

    pub(super) fn choice_index(&self) -> usize {
        match self.field {
            DraftField::Kind => match self.kind {
                NewKind::Notes => 0,
                NewKind::Rhythm => 1,
                NewKind::Degrees => 2,
                NewKind::Values => 3,
                NewKind::Seed => 4,
                NewKind::SeedDegrees => 5,
                NewKind::Euclidean => 6,
            },
            DraftField::Operation => match self.operation {
                Operation::Follow => 0,
                Operation::Mask => 1,
                Operation::Transpose => 2,
                Operation::Velocity => 3,
                Operation::Shape => 4,
                Operation::Control => 5,
                Operation::From => 6,
                Operation::TimeScale => 7,
                Operation::Swing => 8,
                Operation::Ratchet => 9,
                Operation::Shift => 10,
                Operation::Reverse => 11,
                Operation::Chance => 12,
                Operation::Every => 13,
                Operation::Arp => 14,
                Operation::RangeFold => 15,
                Operation::Concat => 16,
                Operation::Stack => 17,
                Operation::Variation => 18,
            },
            DraftField::Interpolation => usize::from(self.interpolation == ValueMode::Ramp),
            DraftField::ValueUnit => usize::from(self.kind == NewKind::SeedDegrees),
            DraftField::ArpMode => match self.arp_mode {
                ArpMode::Up => 0,
                ArpMode::Down => 1,
                ArpMode::UpDown => 2,
                ArpMode::Random => 3,
            },
            _ => 0,
        }
    }

    fn choose(&mut self, index: usize, project: &Project) {
        match self.field {
            DraftField::Kind => {
                let kind = [
                    NewKind::Notes,
                    NewKind::Rhythm,
                    NewKind::Degrees,
                    NewKind::Values,
                    NewKind::Seed,
                    NewKind::SeedDegrees,
                    NewKind::Euclidean,
                ][index];
                self.apply_new_kind(kind);
                if self.target.is_none() && !self.name_edited {
                    self.name = self.default_bank_name(project);
                }
            }
            DraftField::Operation => {
                self.operation = [
                    Operation::Follow,
                    Operation::Mask,
                    Operation::Transpose,
                    Operation::Velocity,
                    Operation::Shape,
                    Operation::Control,
                    Operation::From,
                    Operation::TimeScale,
                    Operation::Swing,
                    Operation::Ratchet,
                    Operation::Shift,
                    Operation::Reverse,
                    Operation::Chance,
                    Operation::Every,
                    Operation::Arp,
                    Operation::RangeFold,
                    Operation::Concat,
                    Operation::Stack,
                    Operation::Variation,
                ][index];
                if self.operation == Operation::Chance && self.seed == "771" {
                    self.seed = "1".into();
                }
                for field in self.fields().into_iter().filter(|f| f.is_reference()) {
                    self.ensure_reference(project, field);
                }
            }
            DraftField::Interpolation => {
                self.interpolation = if index == 0 {
                    ValueMode::Hold
                } else {
                    ValueMode::Ramp
                }
            }
            DraftField::ValueUnit => {
                let target_kind = if index == 0 {
                    NewKind::Seed
                } else {
                    NewKind::SeedDegrees
                };
                self.apply_new_kind(target_kind);
            }
            DraftField::ArpMode => {
                self.arp_mode =
                    [ArpMode::Up, ArpMode::Down, ArpMode::UpDown, ArpMode::Random][index];
            }
            _ => {}
        }
    }

    fn enter(&mut self, field: DraftField, project: &Project) {
        self.field = field;
        self.error = None;
        self.searching = false;
        self.query.clear();
        if field == DraftField::Name
            && self.requires_bank_name(project)
            && !self.name_edited
            && self.name.trim().is_empty()
        {
            self.name = self.default_bank_name(project);
        }
        self.replace_on_type = self.text().is_some_and(|s| !s.is_empty());
        if field == DraftField::ExtraNodes {
            self.extra_cursor = None;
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
        if self.field.is_reference() && self.searching {
            self.searching = false;
        }
        for _ in 0..32 {
            let prev = (self.field, self.extra_cursor);
            let outcome = self.advance(project);
            if !matches!(outcome, DraftOutcome::Continue) {
                return outcome;
            }
            if self.error.is_some() || (self.field, self.extra_cursor) == prev {
                return DraftOutcome::Continue;
            }
        }
        DraftOutcome::Continue
    }

    fn advance(&mut self, project: &Project) -> DraftOutcome {
        if self.field == DraftField::ExtraNodes {
            if let Some(id) = self.extra_cursor {
                if let Err(error) = self.validate_extra_candidate(project, id) {
                    self.error = Some(error.to_string());
                    return DraftOutcome::Continue;
                }
                if 2 + self.extra_nodes.len() >= 16 {
                    self.error = Some("At most 16 nodes are supported".into());
                    return DraftOutcome::Continue;
                }
                self.extra_nodes.push(id);
                self.extra_cursor = None;
                self.searching = false;
                self.query.clear();
                self.error = None;
                return DraftOutcome::Continue;
            }
        }
        if let Err(error) = self.validate_field(project, self.field) {
            self.error = Some(error.to_string());
            return DraftOutcome::Continue;
        }
        if self.field == DraftField::Name {
            self.name = self.name.trim().into();
        }
        if self.field == DraftField::ControlTarget {
            self.control_target = self.control_target.trim().into();
        }
        if self.field == DraftField::Source {
            self.prune_incompatible_extra_nodes(project);
            self.ensure_reference(project, DraftField::AltSource);
        }
        let fields = self.fields();
        let index = fields.iter().position(|&f| f == self.field).unwrap_or(0);
        if let Some(&next) = fields.get(index + 1) {
            self.enter(next, project);
            DraftOutcome::Continue
        } else {
            match self.submission(project) {
                Ok(value) => DraftOutcome::Submit(value),
                Err(error) => {
                    self.error = Some(error.to_string());
                    DraftOutcome::Continue
                }
            }
        }
    }

    pub(super) fn text(&self) -> Option<&str> {
        Some(match self.field {
            DraftField::Name => &self.name,
            DraftField::Period => &self.period,
            DraftField::Pulses => &self.pulses,
            DraftField::Rotation => &self.rotation,
            DraftField::Seed => &self.seed,
            DraftField::Minimum => &self.minimum,
            DraftField::Maximum => &self.maximum,
            DraftField::Semitones => &self.semitones,
            DraftField::VelocityScale => &self.velocity_scale,
            DraftField::ControlTarget => &self.control_target,
            DraftField::DegreeOffset => &self.degree_offset,
            DraftField::Velocity => &self.velocity,
            DraftField::Gate => &self.gate,
            DraftField::TimeNum => &self.time_num,
            DraftField::TimeDen => &self.time_den,
            DraftField::SwingAmount => &self.swing_amount,
            DraftField::RatchetCount => &self.ratchet_count,
            DraftField::ShiftSteps => &self.shift_steps,
            DraftField::Probability => &self.probability,
            DraftField::EveryInterval => &self.every_interval,
            DraftField::ArpRate => &self.arp_rate,
            DraftField::LowMidi => &self.low_midi,
            DraftField::HighMidi => &self.high_midi,
            _ => return None,
        })
    }

    fn text_mut(&mut self) -> Option<&mut String> {
        Some(match self.field {
            DraftField::Name => &mut self.name,
            DraftField::Period => &mut self.period,
            DraftField::Pulses => &mut self.pulses,
            DraftField::Rotation => &mut self.rotation,
            DraftField::Seed => &mut self.seed,
            DraftField::Minimum => &mut self.minimum,
            DraftField::Maximum => &mut self.maximum,
            DraftField::Semitones => &mut self.semitones,
            DraftField::VelocityScale => &mut self.velocity_scale,
            DraftField::ControlTarget => &mut self.control_target,
            DraftField::DegreeOffset => &mut self.degree_offset,
            DraftField::Velocity => &mut self.velocity,
            DraftField::Gate => &mut self.gate,
            DraftField::TimeNum => &mut self.time_num,
            DraftField::TimeDen => &mut self.time_den,
            DraftField::SwingAmount => &mut self.swing_amount,
            DraftField::RatchetCount => &mut self.ratchet_count,
            DraftField::ShiftSteps => &mut self.shift_steps,
            DraftField::Probability => &mut self.probability,
            DraftField::EveryInterval => &mut self.every_interval,
            DraftField::ArpRate => &mut self.arp_rate,
            DraftField::LowMidi => &mut self.low_midi,
            DraftField::HighMidi => &mut self.high_midi,
            _ => return None,
        })
    }

    pub(super) fn reference(&self, field: DraftField) -> Option<Id> {
        match field {
            DraftField::Notes => self.notes,
            DraftField::Degrees => self.degrees,
            DraftField::Rhythm => self.rhythm,
            DraftField::Source => self.source,
            DraftField::AltSource => self.alt_source,
            DraftField::ExtraNodes => self.extra_cursor,
            DraftField::VelocitySource => self.velocity_source,
            DraftField::GateSource => self.gate_source,
            DraftField::ControlSource => self.control_source,
            _ => None,
        }
    }

    fn set_reference(&mut self, field: DraftField, value: Option<Id>) {
        match field {
            DraftField::Notes => self.notes = value,
            DraftField::Degrees => self.degrees = value,
            DraftField::Rhythm => self.rhythm = value,
            DraftField::Source => self.source = value,
            DraftField::AltSource => self.alt_source = value,
            DraftField::ExtraNodes => self.extra_cursor = value,
            DraftField::VelocitySource => self.velocity_source = value,
            DraftField::GateSource => self.gate_source = value,
            DraftField::ControlSource => self.control_source = value,
            _ => {}
        }
    }

    fn is_optional_reference(field: DraftField) -> bool {
        matches!(field, DraftField::GateSource | DraftField::ExtraNodes)
    }

    /// True when `field` represents a side-input curve that can stage a fresh unnamed
    /// inline `1`-pointer `Values` node directly without leaving the form.
    pub(super) fn supports_inline_side_curve(&self, field: DraftField) -> bool {
        match field {
            DraftField::ControlSource | DraftField::VelocitySource => true,
            DraftField::Degrees => self.derived && self.operation == Operation::Follow,
            _ => false,
        }
    }

    pub(super) fn inline_side_curve_body(&self, field: DraftField) -> Option<NodeBody> {
        match field {
            DraftField::ControlSource => Some(NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.5,
                }],
            }),
            DraftField::VelocitySource => Some(NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.8,
                }],
            }),
            DraftField::Degrees if self.derived && self.operation == Operation::Follow => {
                Some(NodeBody::Values {
                    unit: ValueUnit::Degrees,
                    period: 16,
                    mode: ValueMode::Hold,
                    points: vec![ValuePoint {
                        step: 0,
                        value: 0.0,
                    }],
                })
            }
            _ => None,
        }
    }

    fn prune_incompatible_extra_nodes(&mut self, project: &Project) {
        let Some(base_type) = self.source.and_then(|id| project.node_type(id).ok()) else {
            self.extra_nodes.clear();
            return;
        };
        let target = self.target;
        self.extra_nodes.retain(|&id| {
            project.node_type(id).ok() == Some(base_type)
                && target.is_none_or(|t| id != t && !project.derives_from(id, t))
        });
    }

    fn eligible(&self, project: &Project, field: DraftField, id: Id) -> bool {
        if id == INLINE_SIDE_PLACEHOLDER_ID {
            return self.supports_inline_side_curve(field);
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
            DraftField::Source => match self.operation {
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
                match self.source.and_then(|src| project.node_type(src).ok()) {
                    Some(base_type) => kind == base_type,
                    None => match self.operation {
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
            self.query.to_lowercase()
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
            let total = 2 + self.extra_nodes.len();
            let label = format!("Done ({total} nodes)");
            let detail = if self.extra_nodes.is_empty() {
                "Accept 2 nodes · pick a node below to append up to 16"
            } else {
                "Accept nodes · pick below to append · x removes last extra"
            };
            if matches_q(&label, detail) {
                out.push(DraftCandidate {
                    id: None,
                    key: None,
                    label,
                    detail: detail.into(),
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

        if self.supports_inline_side_curve(field) {
            let (label, detail) = match field {
                DraftField::Degrees => (
                    "+ New inline degree curve",
                    "Unnamed 16-step Hold degree curve owned by this transform",
                ),
                DraftField::VelocitySource => (
                    "+ New inline velocity curve",
                    "Unnamed 16-step normalized Ramp curve owned by this transform",
                ),
                _ => (
                    "+ New inline control curve",
                    "Unnamed 16-step normalized Ramp curve owned by this transform",
                ),
            };
            if matches_q(label, detail) {
                out.push(DraftCandidate {
                    id: Some(INLINE_SIDE_PLACEHOLDER_ID),
                    key: None,
                    label: label.into(),
                    detail: detail.into(),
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
                .find(|c| c.id != self.source)
                .or_else(|| candidates.first())
                .and_then(|c| c.id)
        } else {
            self.preferred
                .filter(|id| candidates.iter().any(|c| c.id == Some(*id)))
                .or_else(|| candidates.first().and_then(|c| c.id))
        };
        self.set_reference(field, selected);
    }

    pub(crate) fn focus_search(&mut self) -> bool {
        if self.field.is_reference() {
            self.searching = true;
            self.error = None;
            true
        } else {
            false
        }
    }

    pub(crate) fn step_candidate(&mut self, project: &Project, delta: isize) {
        if delta == 0 {
            return;
        }
        if self.field.is_choice() {
            let options = self.choices();
            if options.is_empty() {
                return;
            }
            let cur = self.choice_index();
            let next = (cur as isize + delta).clamp(0, options.len() as isize - 1) as usize;
            self.choose(next, project);
            self.error = None;
        } else if self.field.is_reference() {
            let steps = delta.unsigned_abs();
            let dir = if delta > 0 { 1 } else { -1 };
            for _ in 0..steps {
                self.move_reference(project, dir);
            }
        }
    }

    pub(crate) fn select_candidate_row(&mut self, project: &Project, row: usize) -> bool {
        if self.field.is_choice() {
            let options = self.choices();
            if options.is_empty() {
                return false;
            }
            self.choose(row.min(options.len() - 1), project);
            self.error = None;
            true
        } else if self.field.is_reference() {
            let candidates = self.references(project, self.field);
            if candidates.is_empty() {
                return false;
            }
            let idx = row.min(candidates.len() - 1);
            self.set_reference(self.field, candidates[idx].id);
            self.searching = false;
            self.error = None;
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
        self.error = None;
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

    fn is_degree_seed(&self) -> bool {
        !self.derived && self.kind == NewKind::SeedDegrees
    }

    fn parse_seed_bound(&self, text: &str, label: &str) -> Result<f32> {
        if self.is_degree_seed() {
            Ok(f32::from(bounded_integer(text, -63, 63, label)?))
        } else {
            parse_normalized(text)
        }
    }

    fn validate_field(&self, project: &Project, field: DraftField) -> Result<()> {
        match field {
            DraftField::Name => {
                let name = self.name.trim();
                if name.is_empty() {
                    if self.names_itself() || self.allows_unnamed(project) {
                        return Ok(());
                    }
                    anyhow::bail!(
                        "Standalone Bank nodes need a name (1–120 chars) so they aren't collected at 0 pointers"
                    );
                }
                ensure!(
                    name.chars().count() <= 120 && !name.chars().any(char::is_control),
                    "Use a name with 1–120 printable characters"
                );
                ensure!(
                    !project.nodes.iter().any(|n| {
                        Some(n.id) != self.target
                            && n.name_str()
                                .is_some_and(|existing| existing.eq_ignore_ascii_case(name))
                    }),
                    "A node named '{name}' already exists"
                );
            }
            DraftField::Period => {
                let maximum = if matches!(
                    self.kind,
                    NewKind::Notes | NewKind::Rhythm | NewKind::Euclidean
                ) {
                    MAX_LITERAL_STEPS
                } else {
                    MAX_BARS * MAX_STEPS_PER_BAR
                };
                let period = self
                    .period
                    .trim()
                    .parse::<usize>()
                    .context("Period must be an integer number of steps")?;
                ensure!(
                    (1..=maximum).contains(&period),
                    "Period must be 1–{maximum} steps"
                );
            }
            DraftField::Pulses => {
                let steps = self
                    .period
                    .trim()
                    .parse::<u16>()
                    .context("Steps must be 1–1024")?;
                let pulses = self
                    .pulses
                    .trim()
                    .parse::<u16>()
                    .context("Pulses must be an unsigned integer")?;
                ensure!(
                    pulses <= steps,
                    "Pulses must be 0–{steps} (cannot exceed steps)"
                );
            }
            DraftField::Rotation => {
                let steps = self
                    .period
                    .trim()
                    .parse::<i16>()
                    .unwrap_or(MAX_LITERAL_STEPS as i16);
                let bound = steps.saturating_sub(1);
                bounded_integer(&self.rotation, -bound, bound, "Rotation")?;
            }
            DraftField::Seed => {
                if self.derived && self.operation == Operation::Chance {
                    self.seed
                        .trim()
                        .parse::<u32>()
                        .context("Seed must be an unsigned 32-bit integer")?;
                } else {
                    self.seed
                        .trim()
                        .parse::<u64>()
                        .context("Seed must be an unsigned integer")?;
                }
            }
            DraftField::Minimum | DraftField::Maximum => {
                let value = self.parse_seed_bound(
                    if field == DraftField::Minimum {
                        &self.minimum
                    } else {
                        &self.maximum
                    },
                    field.label(),
                )?;
                if field == DraftField::Maximum {
                    ensure!(
                        self.parse_seed_bound(&self.minimum, "Minimum")? <= value,
                        "Maximum must be at least the minimum"
                    );
                }
            }
            DraftField::Semitones => {
                bounded(&self.semitones, &TRANSPOSE_SEMITONES, "Transpose")?;
            }
            DraftField::VelocityScale => {
                parse_percent_in(&self.velocity_scale, &VELOCITY_SCALE, "Velocity scale")?;
            }
            DraftField::ControlTarget => {
                let target = self.control_target.trim();
                ensure!(
                    !target.is_empty()
                        && target.chars().count() <= 120
                        && !target.chars().any(char::is_control),
                    "Control target name requires 1–120 printable characters (e.g. cutoff, env_mod, Filter.resonance)"
                );
            }
            DraftField::DegreeOffset => {
                bounded(&self.degree_offset, &DEGREE_OFFSET, "Degree offset")?;
            }
            DraftField::Velocity => {
                parse_percent(&self.velocity)?;
            }
            DraftField::Gate => {
                let gate = self
                    .gate
                    .trim()
                    .parse::<f32>()
                    .context("Gate must be a number of steps")?;
                ensure!(
                    gate.is_finite()
                        && (crate::param_ops::MIN_STEP_GATE..=crate::param_ops::MAX_STEP_GATE)
                            .contains(&gate),
                    "Gate must be 0.05–64 steps"
                );
            }
            DraftField::TimeNum => {
                bounded(&self.time_num, &TIME_SCALE_FACTOR, "Speed numerator")?;
            }
            DraftField::TimeDen => {
                bounded(&self.time_den, &TIME_SCALE_FACTOR, "Speed denominator")?;
            }
            DraftField::SwingAmount => {
                let amt = parse_percent(&self.swing_amount)?;
                ensure!(
                    SWING_AMOUNT.contains(&amt),
                    "Swing amount must be 0–45% (0.0–0.45)"
                );
            }
            DraftField::RatchetCount => {
                bounded(&self.ratchet_count, &RATCHET_COUNT, "Ratchet hits")?;
            }
            DraftField::ShiftSteps => {
                bounded(&self.shift_steps, &SHIFT_STEPS, "Shift")?;
            }
            DraftField::Probability => {
                parse_percent(&self.probability)?;
            }
            DraftField::EveryInterval => {
                bounded(&self.every_interval, &EVERY_INTERVAL, "Every interval")?;
            }
            DraftField::ArpRate => {
                bounded(&self.arp_rate, &ARP_RATE, "Arp rate")?;
            }
            DraftField::LowMidi => {
                let low = parse_midi_note(&self.low_midi)?;
                ensure!(low <= 116, "Low note must be ≤ 116 (need ≥ 1 octave span)");
            }
            DraftField::HighMidi => {
                let low = parse_midi_note(&self.low_midi)?;
                let high = parse_midi_note(&self.high_midi)?;
                ensure!(
                    low <= high && high <= 127 && (high - low) >= 11,
                    "High note must be at least 11 semitones above low note (0..=127)"
                );
            }
            DraftField::GateSource => {
                if let Some(id) = self.gate_source {
                    ensure!(
                        self.eligible(project, DraftField::GateSource, id),
                        "Gate source is missing, incompatible or would create a cycle"
                    );
                }
                if self.field == DraftField::GateSource {
                    ensure!(
                        self.references(project, DraftField::GateSource)
                            .iter()
                            .any(|c| c.id == self.gate_source),
                        "Choose a visible option from the filtered list"
                    );
                }
            }
            DraftField::ExtraNodes => {
                for &id in &self.extra_nodes {
                    ensure!(
                        self.eligible(project, DraftField::ExtraNodes, id),
                        "Node is missing, incompatible or would create a cycle"
                    );
                }
                if self.field == DraftField::ExtraNodes && self.extra_cursor.is_none() {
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
            _ => {}
        }
        Ok(())
    }

    pub(super) fn candidate_body(
        &self,
        project: &Project,
    ) -> Result<(NodeBody, Vec<(usize, NodeBody)>)> {
        for field in self.fields().into_iter().filter(|f| *f != DraftField::Name) {
            self.validate_field(project, field)?;
        }
        let mut inline_sides = Vec::new();
        let body = if self.derived {
            let apply = |op: TransformOp, main: Id, side: Vec<Id>| NodeBody::Apply {
                bypassed: self.bypassed && op.can_bypass(),
                op,
                main,
                side,
            };
            match self.operation {
                Operation::Follow => {
                    let main = self.notes.context("Choose notes")?;
                    let deg = self.degrees.context("Choose degree curve")?;
                    if deg == INLINE_SIDE_PLACEHOLDER_ID {
                        if let Some(side_body) = self.inline_side_curve_body(DraftField::Degrees) {
                            inline_sides.push((0, side_body));
                        }
                    }
                    apply(TransformOp::Follow, main, vec![deg])
                }
                Operation::Mask => apply(
                    TransformOp::Mask,
                    self.notes.context("Choose notes")?,
                    vec![self.rhythm.context("Choose a trigger source")?],
                ),
                Operation::Transpose => apply(
                    TransformOp::Transpose {
                        semitones: bounded(&self.semitones, &TRANSPOSE_SEMITONES, "Transpose")?,
                    },
                    self.notes.context("Choose notes")?,
                    Vec::new(),
                ),
                Operation::Velocity => apply(
                    TransformOp::Velocity {
                        scale: parse_percent_in(
                            &self.velocity_scale,
                            &VELOCITY_SCALE,
                            "Velocity scale",
                        )?,
                    },
                    self.notes.context("Choose notes")?,
                    Vec::new(),
                ),
                Operation::Shape => {
                    let vel = self
                        .velocity_source
                        .context("Choose normalized velocity curve")?;
                    if vel == INLINE_SIDE_PLACEHOLDER_ID {
                        if let Some(side_body) =
                            self.inline_side_curve_body(DraftField::VelocitySource)
                        {
                            inline_sides.push((0, side_body));
                        }
                    }
                    let mut side = vec![vel];
                    if let Some(gate) = self.gate_source {
                        side.push(gate);
                    }
                    apply(
                        TransformOp::Shape,
                        self.notes.context("Choose notes")?,
                        side,
                    )
                }
                Operation::Control => {
                    let ctrl = self
                        .control_source
                        .context("Choose normalized control curve")?;
                    if ctrl == INLINE_SIDE_PLACEHOLDER_ID {
                        if let Some(side_body) =
                            self.inline_side_curve_body(DraftField::ControlSource)
                        {
                            inline_sides.push((0, side_body));
                        }
                    }
                    apply(
                        TransformOp::Control {
                            target: self.control_target.trim().into(),
                        },
                        self.notes.context("Choose notes")?,
                        vec![ctrl],
                    )
                }
                Operation::From => apply(
                    TransformOp::NotesFromValues {
                        degree_offset: bounded(
                            &self.degree_offset,
                            &DEGREE_OFFSET,
                            "Degree offset",
                        )?,
                        velocity: parse_percent(&self.velocity)?,
                        gate: self.gate.trim().parse()?,
                    },
                    self.degrees.context("Choose degree curve")?,
                    vec![self.rhythm.context("Choose a trigger source")?],
                ),
                Operation::TimeScale => apply(
                    TransformOp::TimeScale {
                        num: bounded(&self.time_num, &TIME_SCALE_FACTOR, "Speed numerator")?,
                        den: bounded(&self.time_den, &TIME_SCALE_FACTOR, "Speed denominator")?,
                    },
                    self.source.context("Choose source node")?,
                    Vec::new(),
                ),
                Operation::Swing => apply(
                    TransformOp::Swing {
                        amount: parse_percent(&self.swing_amount)?,
                    },
                    self.notes.context("Choose notes")?,
                    Vec::new(),
                ),
                Operation::Ratchet => apply(
                    TransformOp::Ratchet {
                        count: bounded(&self.ratchet_count, &RATCHET_COUNT, "Ratchet hits")?,
                    },
                    self.notes.context("Choose notes")?,
                    Vec::new(),
                ),
                Operation::Shift => apply(
                    TransformOp::Shift {
                        steps: bounded(&self.shift_steps, &SHIFT_STEPS, "Shift")?,
                    },
                    self.source.context("Choose source node")?,
                    Vec::new(),
                ),
                Operation::Reverse => apply(
                    TransformOp::Reverse,
                    self.source.context("Choose source node")?,
                    Vec::new(),
                ),
                Operation::Chance => apply(
                    TransformOp::Chance {
                        probability: parse_percent(&self.probability)?,
                        seed: self.seed.trim().parse()?,
                    },
                    self.source.context("Choose source node")?,
                    Vec::new(),
                ),
                Operation::Every => apply(
                    TransformOp::Every {
                        interval: bounded(&self.every_interval, &EVERY_INTERVAL, "Every interval")?,
                    },
                    self.source.context("Choose base node")?,
                    vec![self.alt_source.context("Choose alternate node")?],
                ),
                Operation::Arp => apply(
                    TransformOp::Arp {
                        mode: self.arp_mode,
                        rate: bounded(&self.arp_rate, &ARP_RATE, "Arp rate")?,
                    },
                    self.notes.context("Choose notes")?,
                    Vec::new(),
                ),
                Operation::RangeFold => apply(
                    TransformOp::RangeFold {
                        low_midi: parse_midi_note(&self.low_midi)?,
                        high_midi: parse_midi_note(&self.high_midi)?,
                    },
                    self.notes.context("Choose notes")?,
                    Vec::new(),
                ),
                Operation::Concat => {
                    let main = self.source.context("Choose first node")?;
                    let mut side = vec![self.alt_source.context("Choose second node")?];
                    side.extend(&self.extra_nodes);
                    apply(TransformOp::Concat, main, side)
                }
                Operation::Stack => {
                    let main = self.source.context("Choose first node")?;
                    let mut side = vec![self.alt_source.context("Choose second node")?];
                    side.extend(&self.extra_nodes);
                    apply(TransformOp::Stack, main, side)
                }
                Operation::Variation => {
                    let base = self.notes.context("Choose base Notes node")?;
                    let base_period = project.node_period(base).unwrap_or(0);
                    let changes = match self.target.and_then(|id| project.node(id)).map(|n| &n.body)
                    {
                        Some(NodeBody::Variation { changes, .. }) => changes
                            .iter()
                            .filter(|c| u64::from(c.step) < base_period)
                            .cloned()
                            .collect(),
                        _ => Vec::new(),
                    };
                    NodeBody::Variation { base, changes }
                }
            }
        } else {
            let period = self.period.trim().parse::<u32>()?;
            let existing = self.target.and_then(|id| project.node(id));
            match self.kind {
                NewKind::Notes => {
                    let events = match existing.map(|n| &n.body) {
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
                    let mut steps = match existing.map(|n| &n.body) {
                        Some(NodeBody::Rhythm { steps }) => steps.clone(),
                        _ => Vec::new(),
                    };
                    steps.resize(period as usize, false);
                    NodeBody::Rhythm { steps }
                }
                NewKind::Degrees | NewKind::Values => {
                    let mut points = match existing.map(|n| &n.body) {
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
                NewKind::Seed | NewKind::SeedDegrees => NodeBody::SeededValues {
                    unit: if self.kind == NewKind::SeedDegrees {
                        ValueUnit::Degrees
                    } else {
                        ValueUnit::Normalized
                    },
                    period,
                    seed: self.seed.trim().parse()?,
                    min: self.parse_seed_bound(&self.minimum, "Minimum")?,
                    max: self.parse_seed_bound(&self.maximum, "Maximum")?,
                },
                NewKind::Euclidean => NodeBody::Euclidean {
                    pulses: self.pulses.trim().parse()?,
                    steps: period as u16,
                    rotation: self.rotation.trim().parse()?,
                },
            }
        };
        let body = match &self.wrap {
            Some((_, input, _)) => body
                .with_main_source(*input)
                .context("Choose a transform or variation")?,
            None => body,
        };
        Ok((body, inline_sides))
    }

    fn submission(&self, project: &Project) -> Result<DraftSubmission> {
        if self.wrap.is_none() {
            self.validate_field(project, DraftField::Name)?;
        }
        let needed_new = usize::from(self.target.is_none()) + self.inline_side_count(project);
        ensure!(
            project.nodes.len() + needed_new <= MAX_NODES,
            "The node library is full ({MAX_NODES} definitions)"
        );
        if let Some(id) = self.target {
            ensure!(project.node(id).is_some(), "The edited node was removed");
        }
        let (body, inline_sides) = self.candidate_body(project)?;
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
                                120,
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

    fn inline_side_count(&self, _project: &Project) -> usize {
        if !self.derived {
            return 0;
        }
        match self.operation {
            Operation::Control => {
                usize::from(self.control_source == Some(INLINE_SIDE_PLACEHOLDER_ID))
            }
            Operation::Shape => {
                usize::from(self.velocity_source == Some(INLINE_SIDE_PLACEHOLDER_ID))
            }
            Operation::Follow => usize::from(self.degrees == Some(INLINE_SIDE_PLACEHOLDER_ID)),
            _ => 0,
        }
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
    fn standalone_bank_node_prefills_unique_name_accepts_ctrl_enter_and_rejects_blank() {
        let project = Project::demo();

        // 1. `new_node_for_key('n')` prefills a unique Bank name and commits on Ctrl+Enter.
        let mut draft = Draft::new_node_for_key('n', &project).unwrap();
        assert_eq!(draft.field, DraftField::Name);
        assert!(!draft.name.trim().is_empty());
        assert!(draft.replace_on_type);
        let DraftOutcome::Submit(sub) = ctrl_enter(&mut draft, &project) else {
            panic!(
                "Ctrl+Enter on standalone Bank node failed: {:?}",
                draft.error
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
                .error
                .as_deref()
                .is_some_and(|e| e.contains("0 pointers")),
            "expected 0-pointer Bank naming error, got {:?}",
            blank.error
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
            panic!("wrap Velocity failed: {:?}", vel.error);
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
        assert_eq!(ctrl.control_source, Some(INLINE_SIDE_PLACEHOLDER_ID));
        let DraftOutcome::Submit(ctrl_sub) = ctrl_enter(&mut ctrl, &empty_vals_project) else {
            panic!("wrap Control with inline curve failed: {:?}", ctrl.error);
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
            panic!("Derive Variation failed: {:?}", vary.error);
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
                    velocity: 1.0,
                    gate: 0.5,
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
                from_draft.error
            );
        };
        assert!(matches!(
            sub.body,
            NodeBody::Apply {
                op: TransformOp::NotesFromValues { velocity, .. },
                ..
            } if (velocity - 0.60).abs() < 1e-6
        ));

        // Editing an existing NotesFromValues with velocity = 1.0 prefills "100%" and preserves 1.0.
        let mut edit_from = Draft::edit(&project, from_id).unwrap();
        assert_eq!(edit_from.velocity, "100%");
        let DraftOutcome::Submit(edit_sub) = ctrl_enter(&mut edit_from, &project) else {
            panic!("Edit NotesFromValues failed: {:?}", edit_from.error);
        };
        assert!(matches!(
            edit_sub.body,
            NodeBody::Apply {
                op: TransformOp::NotesFromValues { velocity, .. },
                ..
            } if (velocity - 1.0).abs() < 1e-6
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
            .error
            .as_deref()
            .is_some_and(|e| e.contains("0–45%")));
        swing_draft.handle_key(
            &project,
            KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        let DraftOutcome::Submit(swing_sub) = send_keys(&mut swing_draft, &project, "20\n") else {
            panic!("Swing bare 20 failed: {:?}", swing_draft.error);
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
            panic!("Chance bare 60 failed: {:?}", chance_draft.error);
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
            panic!("SeededValues defaults failed: {:?}", seed_draft.error);
        };
        assert!(matches!(
            seed_sub.body,
            NodeBody::SeededValues { min, max, .. }
                if (min - 0.0).abs() < 1e-6 && (max - 1.0).abs() < 1e-6
        ));
    }
}
