//! Shared form field descriptors, input views, unit parsers, and validation helpers.
use crate::ChainSite;
use anyhow::{ensure, Context, Result};
use cadence_core::material::{BarMap, Id, Key, NodeBody, NodeType, Project, MAX_NODES};
use cadence_core::music::TimeSignature;
use cadence_core::params::ConductorSlotParam;

macro_rules! draft_fields {
    ($($field:ident => $label:literal,)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum DraftField { $($field,)+ }

        impl DraftField {
            #[cfg(test)]
            pub(super) const ALL: &'static [Self] = &[$(Self::$field,)+];

            pub const fn label(self) -> &'static str {
                match self { $(Self::$field => $label,)+ }
            }
        }
    };
}

draft_fields! {
    Kind => "Kind",
    Name => "Name",
    Period => "Period / steps",
    Interpolation => "Interpolation",
    ValueUnit => "Value unit",
    Pulses => "Pulses",
    Rotation => "Rotation",
    Seed => "Seed",
    Minimum => "Minimum",
    Maximum => "Maximum",
    Operation => "Operation",
    Notes => "Notes source",
    Degrees => "Degree curve",
    Rhythm => "Trigger source",
    Source => "Source node",
    AltSource => "Second / alt source",
    ExtraNodes => "Additional nodes",
    VelocitySource => "Velocity curve",
    GateSource => "Gate curve",
    ControlSource => "Control curve",
    ControlTarget => "Control target",
    Semitones => "Semitones",
    VelocityScale => "Velocity scale",
    DegreeOffset => "Degree offset",
    Velocity => "Velocity",
    Gate => "Gate / steps",
    TimeNum => "Speed numerator",
    TimeDen => "Speed denominator",
    SwingAmount => "Swing amount",
    RatchetCount => "Ratchet hits",
    ShiftSteps => "Shift / steps",
    Probability => "Probability",
    EveryInterval => "Every N cycles",
    ArpMode => "Arp order",
    ArpRate => "Arp rate / step",
    LowMidi => "Low note / MIDI",
    HighMidi => "High note / MIDI",
    RackTemplate => "Rack template",
    Preset => "Preset",
    KitSource => "Kit / Folder source",
    Sample => "Sample",
    SampleFolder => "Sample folder",
    Node => "Note material",
    NodeLength => "Note length / steps",
    Rack => "Sound Rack",
    VoiceTranspose => "Transpose / semitones",
    VoiceDynamics => "Dynamics / velocity",
    Lane => "Lane",
    Start => "Start / bar or step",
    Duration => "Duration / bars or steps",
    SectionKey => "Key (blank=Song)",
    SectionHarmony => "Harmony",
    SectionTempo => "Tempo (blank=Song)",
    SectionFeel => "Feel / swing (blank=Song)",
    SectionTimeSignature => "Meter (blank=Song)",
    Phase => "Clock phase",
    Offset => "Offset / steps",
    RackName => "New Rack name",
    ReturnName => "New Return Rack",
    LaneName => "New lane name",
    RackRole => "Rack role",
    RackOutput => "Output bus",
    EffectKind => "Effect type",
    EffectRack => "Target Rack",
    SendSource => "Source Rack",
    SendTarget => "Return Rack",
    SendAmount => "Send level",
    DuckSource => "Sidechain lane",
    DuckTarget => "Target Rack",
    DuckDepth => "Duck depth",
    DuckRecovery => "Recovery / ms",
    ModNode => "Value curve",
    ModTarget => "Target",
    ModParam => "Target parameter",
    PresetCategory => "Preset category",
    BounceAction => "Action",
    BounceScope => "Bounce scope",
    BounceLane => "Source lane",
    BounceNode => "Source node",
    BounceRange => "Bar range (A..B)",
    BounceTarget => "Bounce target",
    BounceZoneRack => "Target Rack",
    BounceZone => "Target zone",
    BounceZoneMidi => "Zone MIDI note",
    BounceCreateLane => "Arrange lane",
    RecordAction => "Action",
    RecordMode => "Timing mode",
    RecordBars => "Length (bars, blank=open)",
}

impl DraftField {
    pub(super) fn input_kind(self) -> DraftInput {
        if let Some(kind) = self.picker_input() {
            return kind;
        }
        match self {
            field if field.is_reference() => DraftInput::Reference,
            field if field.is_choice() => DraftInput::Choice,
            field if is_name(field) => DraftInput::Text,
            Self::ControlTarget
            | Self::LowMidi
            | Self::HighMidi
            | Self::SampleFolder
            | Self::SectionKey
            | Self::SectionTempo
            | Self::SectionFeel
            | Self::SectionTimeSignature
            | Self::BounceRange
            | Self::BounceZoneMidi
            | Self::RecordBars => DraftInput::Text,
            _ => DraftInput::Number,
        }
    }

    pub(super) fn searchable(self) -> bool {
        self.is_reference() || self.picker_input().is_some()
    }

    pub(super) fn previous(self, fields: &[Self]) -> Option<Self> {
        let index = fields.iter().position(|&field| field == self)?;
        Some(fields[index.checked_sub(1)?])
    }
}

/// Shared modal form text-entry and candidate-filter state composed by `WorkflowDraft`
/// and `Draft` (`pattern.rs`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FormInputState {
    pub query: String,
    pub searching: bool,
    pub replace_on_type: bool,
    pub name_edited: bool,
    pub duration_edited: bool,
    pub error: Option<String>,
}

pub(super) enum TextEdit {
    Clear,
    Backspace,
    Insert(char),
}

/// The field owns input focus. Only navigation and domain work escape the editor.
pub(super) enum FormAction {
    Stay,
    Cancel,
    Commit,
    Advance,
    Back,
    Refilter,
    Move(isize),
    Shortcut(char),
    Edit(TextEdit),
}

impl FormInputState {
    pub(super) fn clear_search(&mut self) {
        self.query.clear();
        self.searching = false;
        self.error = None;
    }

    pub(super) fn focus_search(&mut self, field: DraftField) {
        if field.searchable() {
            self.searching = true;
            self.error = None;
        }
    }

    pub(super) fn handle_key(&mut self, field: DraftField, key: crate::KeyEvent) -> FormAction {
        use crate::commands::{dialog, CLEAR_TEXT, COMMIT_ENTRY};
        use crate::{KeyCode, KeyEventKind, KeyModifiers};
        use FormAction::*;

        const MAX_QUERY_CHARS: usize = 120;
        let repeat = key.kind == KeyEventKind::Repeat;
        if key.kind == KeyEventKind::Release
            || repeat && matches!(key.code, dialog::ACCEPT | dialog::BACK)
        {
            return Stay;
        }
        if key.code == dialog::CANCEL {
            if self.searching || !self.query.is_empty() {
                self.clear_search();
                return Refilter;
            }
            return Cancel;
        }
        if key.code == dialog::BACK {
            return Back;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return match key.code {
                COMMIT_ENTRY => {
                    self.searching = false;
                    Commit
                }
                CLEAR_TEXT if field.searchable() => {
                    self.query.clear();
                    self.focus_search(field);
                    Refilter
                }
                CLEAR_TEXT => Edit(TextEdit::Clear),
                _ => Stay,
            };
        }
        if key.modifiers.contains(KeyModifiers::ALT) {
            return Stay;
        }

        let list = matches!(
            field.input_kind(),
            DraftInput::Reference | DraftInput::Choice
        );
        match key.code {
            dialog::ACCEPT | dialog::ADVANCE if self.searching => {
                self.searching = false;
                Stay
            }
            dialog::ACCEPT => Advance,
            dialog::NEXT if list => Move(1),
            dialog::PREVIOUS if list => Move(-1),
            KeyCode::Backspace if self.searching => {
                self.query.pop();
                self.error = None;
                Refilter
            }
            KeyCode::Backspace if list => Back,
            KeyCode::Backspace => Edit(TextEdit::Backspace),
            KeyCode::Char(c) if self.searching && !c.is_control() => {
                if self.query.chars().count() < MAX_QUERY_CHARS {
                    self.query.push(c);
                }
                self.error = None;
                Refilter
            }
            dialog::FILTER if field.searchable() => {
                self.query.clear();
                self.focus_search(field);
                Refilter
            }
            KeyCode::Char(c) if !list && !c.is_control() => Edit(TextEdit::Insert(c)),
            KeyCode::Char(c) if !repeat => Shortcut(c),
            _ => Stay,
        }
    }

    pub(super) fn edit(
        &mut self,
        field: DraftField,
        text: &mut String,
        edit: TextEdit,
        limit: usize,
    ) {
        self.error = None;
        if std::mem::take(&mut self.replace_on_type) {
            text.clear();
        }
        match edit {
            TextEdit::Clear => text.clear(),
            TextEdit::Backspace => {
                text.pop();
            }
            TextEdit::Insert(c) if text.chars().count() < limit => text.push(c),
            TextEdit::Insert(_) => {
                self.error = Some(format!("Input is limited to {limit} characters"))
            }
        }
        self.name_edited |= field == DraftField::Name;
        self.duration_edited |= field == DraftField::Duration;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftInput {
    Text,
    Number,
    Choice,
    Reference,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DraftFieldView {
    pub label: String,
    pub value: String,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DraftCandidate {
    pub id: Option<Id>,
    pub key: Option<char>,
    pub label: String,
    pub detail: String,
}

impl DraftCandidate {
    pub(super) fn matches(&self, lowercase_query: &str) -> bool {
        if lowercase_query.is_empty() {
            return true;
        }
        let text = format!("{} {}", self.label, self.detail).to_lowercase();
        lowercase_query
            .split_whitespace()
            .all(|word| text.contains(word))
    }
}

/// Keep Bank order, followed by compatible inline nodes in project order.
/// Each caller chooses eligible inputs and supplies its own typed payload.
pub(super) fn material_rows(
    project: &Project,
    describe: impl Fn(Id, NodeType) -> Option<&'static str>,
    mut emit: impl FnMut(Id, String, String),
) {
    let counts = project.pointer_counts();
    let mut inline = Vec::new();
    for node in project.nodes.iter().take(MAX_NODES) {
        let Ok(kind) = project.node_type(node.id) else {
            continue;
        };
        let Some(tag) = describe(node.id, kind) else {
            continue;
        };
        let Ok(period) = project.node_period(node.id) else {
            continue;
        };
        if crate::workspace::is_bank_material(node, &counts) {
            emit(
                node.id,
                node.display_name(),
                format!("{tag} · {period} steps · #{}", node.id),
            );
        } else {
            inline.push((node, tag, period));
        }
    }
    for (node, tag, period) in inline {
        emit(
            node.id,
            node.display_name(),
            format!("{tag} · {period} steps · inline · #{}", node.id),
        );
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DraftView {
    pub title: String,
    pub fields: Vec<DraftFieldView>,
    pub field: DraftField,
    pub field_label: String,
    pub input: DraftInput,
    pub text: String,
    /// A prefilled field is selected on entry; typing replaces that selection.
    pub replace_on_type: bool,
    pub query: String,
    pub searching: bool,
    pub candidates: Vec<DraftCandidate>,
    pub selected: Option<usize>,
    pub scroll_offset: Option<usize>,
    pub summary: String,
    pub preview: Vec<String>,
    pub error: Option<String>,
    pub can_commit: bool,
    pub hints: Vec<(String, String)>,
}

/// Placeholder ID used inside `DraftSubmission::body.side` for inline side-input nodes
/// that `commit_authoring` materializes atomically before inserting the parent node.
pub(crate) const INLINE_SIDE_PLACEHOLDER_ID: Id = 0;

#[derive(Clone, Debug, PartialEq)]
pub struct DraftSubmission {
    pub target: Option<Id>,
    /// Where the new transform goes when the form adds one to a chain.
    pub wrap: Option<ChainSite>,
    /// `None` creates/keeps an inline unnamed node; `Some` names it in the Bank.
    pub name: Option<String>,
    pub body: NodeBody,
    /// Inline unnamed side-input nodes `(side_index, NodeBody)` created atomically with `body`.
    pub inline_sides: Vec<(usize, NodeBody)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DraftOutcome {
    Continue,
    Cancel,
    Submit(DraftSubmission),
}

pub(super) fn is_picker(field: DraftField) -> bool {
    field.picker_input().is_some()
}

pub(super) fn is_name(field: DraftField) -> bool {
    matches!(
        field,
        DraftField::Name | DraftField::RackName | DraftField::ReturnName | DraftField::LaneName
    )
}

/// Shared single-point-of-truth validation for 1..=limit printable names across
/// workflows, `Action::RenameRack`, and `Action::RenameEffect`.
pub(crate) fn validate_printable_name(entity: &str, name: &str, limit: usize) -> Result<String> {
    let trimmed = name.trim();
    cadence_core::params::validate_entity_name(trimmed, limit, entity)?;
    Ok(trimmed.to_string())
}

pub(crate) fn validate_new_name<'a>(
    name: &str,
    names: impl Iterator<Item = &'a str>,
    limit: usize,
) -> Result<()> {
    let trimmed = validate_printable_name("Entity", name, limit)?;
    ensure!(
        !names
            .into_iter()
            .any(|other| other.eq_ignore_ascii_case(&trimmed)),
        "Name '{trimmed}' already exists; choose another name"
    );
    Ok(())
}

pub(super) fn unique_name<'a>(
    base: &str,
    names: impl Iterator<Item = &'a str>,
    limit: usize,
) -> String {
    crate::unique_name(base, names, Some(limit))
}

/// Parse an integer field and hold it to `bounds`, one of the parameter bounds in
/// `cadence_core::material`.
pub(super) fn bounded<T>(text: &str, bounds: &std::ops::RangeInclusive<T>, label: &str) -> Result<T>
where
    T: std::str::FromStr + PartialOrd + std::fmt::Display + Copy,
{
    let value = text
        .trim()
        .parse::<T>()
        .ok()
        .with_context(|| format!("{label} must be an integer"))?;
    ensure!(
        bounds.contains(&value),
        "{label} must be {}..{}",
        bounds.start(),
        bounds.end()
    );
    Ok(value)
}

fn section_override(raw: &str) -> Option<&str> {
    let text = raw.trim();
    (!["", "song", "none", "inherit"]
        .iter()
        .any(|alias| text.eq_ignore_ascii_case(alias)))
    .then_some(text)
}

/// A blank field inherits the song key. A note may include a scale name.
pub(super) fn parse_section_key(
    raw: &str,
    default_scale: &[i8],
    custom_scale: Option<&[i8]>,
) -> Result<Option<Key>> {
    let Some(trimmed) = section_override(raw) else {
        return Ok(None);
    };
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let root_tok = parts.next().unwrap_or("");
    let root_midi = cadence_core::music::parse_root_midi(root_tok).context(
        "Key expects a note and optional scale (e.g. F major, D minor, Bb3 dorian) or blank for Song",
    )?;
    let scale = match parts.next().map(str::trim).filter(|s| !s.is_empty()) {
        None => default_scale.to_vec(),
        Some(rest) if rest.eq_ignore_ascii_case("custom") => custom_scale
            .map(<[i8]>::to_vec)
            .context("Enter a named scale (e.g. major, minor, dorian, harmonic minor)")?,
        Some(rest) => cadence_core::music::named_scale(rest).with_context(|| {
            format!(
                "Unknown scale '{rest}'; try major, minor, dorian, phrygian, lydian, mixolydian, harmonic minor, pentatonic, blues, chromatic"
            )
        })?,
    };
    Ok(Some(Key::new(root_midi, scale)?))
}

pub(super) fn parse_section_tempo(raw: &str) -> Result<Option<f64>> {
    use cadence_core::domain::Bpm;
    section_override(raw)
        .map(|text| Bpm::parse(text).map(Bpm::as_f64))
        .transpose()
}

pub(super) fn parse_section_feel(raw: &str) -> Result<Option<f32>> {
    section_override(raw)
        .map(|text| ConductorSlotParam::Feel.parse_native(text))
        .transpose()
        .context("Section feel must be 0%..45% (or 'straight', or blank for Song)")
}

pub(super) fn parse_section_time_signature(raw: &str) -> Result<Option<TimeSignature>> {
    section_override(raw).map(TimeSignature::parse).transpose()
}

fn parse_units(text: &str) -> Result<(u32, bool)> {
    let text = text.trim();
    let (digits, steps) = if let Some(t) = text.strip_suffix(['s', 'S']) {
        (t, true)
    } else if let Some(t) = text.strip_suffix(['b', 'B']) {
        (t, false)
    } else {
        (text, false)
    };
    let value: u32 = digits
        .trim()
        .parse()
        .context("Use whole bars (4 or 4b), or sixteenth steps (5s)")?;
    ensure!(value > 0, "Positions and durations start at 1");
    Ok((value, steps))
}

pub fn parse_position_in(text: &str, bar_map: &BarMap) -> Result<u32> {
    let (value, steps) = parse_units(text)?;
    if steps {
        Ok(value - 1)
    } else {
        let step = bar_map.bar_start((value - 1) as usize);
        u32::try_from(step).context("Start position overflow")
    }
}

/// Parsed placement start: either a 1-based song bar/step (`"2"`, `"2b"`, `"17s"`) or a
/// signed negative pickup offset before the owning section's start (`"-4s"`, `"-2"`, `"-1b"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlacementPosition {
    Absolute(u32),
    Pickup(i32),
}

/// Parse a placement start position, allowing signed negative pickup offsets (`-4s`, `-2`, `-1b`)
/// alongside standard 1-based song bars/steps (`2`, `2b`, `17s`).
pub(crate) fn parse_placement_position_in(
    text: &str,
    bar_map: &BarMap,
    meter: TimeSignature,
) -> Result<PlacementPosition> {
    const FMT_ERR: &str =
        "Use whole bars (4 or 4b), sixteenth steps (5s), or a negative pickup (-4s, -2, -1b)";
    let trimmed = text.trim();
    if let Some(neg) = trimmed.strip_prefix('-') {
        let neg = neg.trim();
        let (digits, bars) = if let Some(t) = neg.strip_suffix(['b', 'B']) {
            (t.trim(), true)
        } else if let Some(t) = neg.strip_suffix(['s', 'S']) {
            (t.trim(), false)
        } else {
            (neg, false)
        };
        ensure!(!digits.starts_with('+'), "{FMT_ERR}");
        let count_u32: u32 = digits.parse().context(FMT_ERR)?;
        ensure!(
            count_u32 > 0,
            "Pickup offset must be at least 1 step before start (e.g. -4s or -1b)"
        );
        let count = i32::try_from(count_u32).context("Pickup offset overflow")?;
        let steps = if bars {
            count
                .checked_mul(meter.steps_per_bar() as i32)
                .context("Pickup offset overflow")?
        } else {
            count
        };
        let signed = steps.checked_neg().context("Pickup offset overflow")?;
        return Ok(PlacementPosition::Pickup(signed));
    }
    Ok(PlacementPosition::Absolute(parse_position_in(
        trimmed, bar_map,
    )?))
}

pub(crate) fn parse_bar_duration_steps(text: &str, meter: TimeSignature) -> Result<u32> {
    let steps = cadence_core::music::parse_duration_in_meter(
        text,
        meter,
        cadence_core::music::DefaultUnit::Bars,
    )?;
    ensure!(steps > 0, "Durations start at 1");
    u32::try_from(steps).context("Duration overflow")
}

pub(super) fn format_start_in(step: u32, bar_map: &BarMap) -> String {
    let span = bar_map.bar_at_step(u64::from(step));
    if u64::from(step) == span.start_step {
        (span.bar + 1).to_string()
    } else {
        format!("{}s", step + 1)
    }
}

pub(super) fn format_duration_in(length: u32, meter: TimeSignature) -> String {
    let spb = meter.steps_per_bar() as u32;
    if length.is_multiple_of(spb) {
        (length / spb).to_string()
    } else {
        format!("{length}s")
    }
}
