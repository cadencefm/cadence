//! Shared form field descriptors, input views, unit parsers, and validation helpers.
use crate::ChainSite;
use anyhow::{ensure, Context, Result};
use cadence_core::material::{BarMap, Id, Key, NodeBody, SWING_AMOUNT};
use cadence_core::music::TimeSignature;
use cadence_core::params::ConductorSlotParam;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftField {
    Kind,
    Name,
    Period,
    Interpolation,
    ValueUnit,
    Pulses,
    Rotation,
    Seed,
    Minimum,
    Maximum,
    Operation,
    Notes,
    Degrees,
    Rhythm,
    Source,
    AltSource,
    ExtraNodes,
    VelocitySource,
    GateSource,
    ControlSource,
    ControlTarget,
    Semitones,
    VelocityScale,
    DegreeOffset,
    Velocity,
    Gate,
    TimeNum,
    TimeDen,
    SwingAmount,
    RatchetCount,
    ShiftSteps,
    Probability,
    EveryInterval,
    ArpMode,
    ArpRate,
    LowMidi,
    HighMidi,
    InstrumentKind,
    Preset,
    KitSource,
    Sample,
    SampleFolder,
    Channel,
    Node,
    NodeLength,
    Instrument,
    VoiceTranspose,
    VoiceDynamics,
    Lane,
    Start,
    Duration,
    SectionKey,
    SectionHarmony,
    SectionTempo,
    SectionFeel,
    SectionTimeSignature,
    Phase,
    Offset,
    InstrumentName,
    ChannelName,
    LaneName,
    ChannelKind,
    ChannelOutput,
    EffectKind,
    EffectChannel,
    EffectSlot,
    SendSource,
    SendTarget,
    SendAmount,
    DuckSource,
    DuckTarget,
    DuckDepth,
    DuckRecovery,
    ModNode,
    ModTarget,
    ModParam,
    PresetCategory,
    BounceAction,
    BounceScope,
    BounceLane,
    BounceNode,
    BounceRange,
    BounceTarget,
    BounceZoneInstrument,
    BounceZone,
    BounceZoneMidi,
    BounceCreateLane,
    RecordAction,
    RecordMode,
    RecordBars,
}

impl DraftField {
    pub const ALL: [Self; 90] = [
        Self::Kind,
        Self::Name,
        Self::Period,
        Self::Interpolation,
        Self::ValueUnit,
        Self::Pulses,
        Self::Rotation,
        Self::Seed,
        Self::Minimum,
        Self::Maximum,
        Self::Operation,
        Self::Notes,
        Self::Degrees,
        Self::Rhythm,
        Self::Source,
        Self::AltSource,
        Self::ExtraNodes,
        Self::VelocitySource,
        Self::GateSource,
        Self::ControlSource,
        Self::ControlTarget,
        Self::Semitones,
        Self::VelocityScale,
        Self::DegreeOffset,
        Self::Velocity,
        Self::Gate,
        Self::TimeNum,
        Self::TimeDen,
        Self::SwingAmount,
        Self::RatchetCount,
        Self::ShiftSteps,
        Self::Probability,
        Self::EveryInterval,
        Self::ArpMode,
        Self::ArpRate,
        Self::LowMidi,
        Self::HighMidi,
        Self::InstrumentKind,
        Self::Preset,
        Self::KitSource,
        Self::Sample,
        Self::SampleFolder,
        Self::Channel,
        Self::Node,
        Self::NodeLength,
        Self::Instrument,
        Self::VoiceTranspose,
        Self::VoiceDynamics,
        Self::Lane,
        Self::Start,
        Self::Duration,
        Self::SectionKey,
        Self::SectionHarmony,
        Self::SectionTempo,
        Self::SectionFeel,
        Self::SectionTimeSignature,
        Self::Phase,
        Self::Offset,
        Self::InstrumentName,
        Self::ChannelName,
        Self::LaneName,
        Self::ChannelKind,
        Self::ChannelOutput,
        Self::EffectKind,
        Self::EffectChannel,
        Self::EffectSlot,
        Self::SendSource,
        Self::SendTarget,
        Self::SendAmount,
        Self::DuckSource,
        Self::DuckTarget,
        Self::DuckDepth,
        Self::DuckRecovery,
        Self::ModNode,
        Self::ModTarget,
        Self::ModParam,
        Self::PresetCategory,
        Self::BounceAction,
        Self::BounceScope,
        Self::BounceLane,
        Self::BounceNode,
        Self::BounceRange,
        Self::BounceTarget,
        Self::BounceZoneInstrument,
        Self::BounceZone,
        Self::BounceZoneMidi,
        Self::BounceCreateLane,
        Self::RecordAction,
        Self::RecordMode,
        Self::RecordBars,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Kind => "Kind",
            Self::Name => "Name",
            Self::Period => "Period / steps",
            Self::Interpolation => "Interpolation",
            Self::ValueUnit => "Value unit",
            Self::Pulses => "Pulses",
            Self::Rotation => "Rotation",
            Self::Seed => "Seed",
            Self::Minimum => "Minimum",
            Self::Maximum => "Maximum",
            Self::Operation => "Operation",
            Self::Notes => "Notes source",
            Self::Degrees => "Degree curve",
            Self::Rhythm => "Trigger source",
            Self::Source => "Source node",
            Self::AltSource => "Second / alt source",
            Self::ExtraNodes => "Additional nodes",
            Self::VelocitySource => "Velocity curve",
            Self::GateSource => "Gate curve",
            Self::ControlSource => "Control curve",
            Self::ControlTarget => "Control target",
            Self::Semitones => "Semitones",
            Self::VelocityScale => "Velocity scale",
            Self::DegreeOffset => "Degree offset",
            Self::Velocity => "Velocity",
            Self::Gate => "Gate / steps",
            Self::TimeNum => "Speed numerator",
            Self::TimeDen => "Speed denominator",
            Self::SwingAmount => "Swing amount",
            Self::RatchetCount => "Ratchet hits",
            Self::ShiftSteps => "Shift / steps",
            Self::Probability => "Probability",
            Self::EveryInterval => "Every N cycles",
            Self::ArpMode => "Arp order",
            Self::ArpRate => "Arp rate / step",
            Self::LowMidi => "Low note / MIDI",
            Self::HighMidi => "High note / MIDI",
            Self::InstrumentKind => "Rack template",
            Self::Preset => "Preset",
            Self::KitSource => "Kit / Folder source",
            Self::Sample => "Sample",
            Self::SampleFolder => "Sample folder",
            Self::Channel => "Audio destination",
            Self::Node => "Note material",
            Self::NodeLength => "Note length / steps",
            Self::Instrument => "Instrument",
            Self::VoiceTranspose => "Transpose / semitones",
            Self::VoiceDynamics => "Dynamics / velocity",
            Self::Lane => "Lane",
            Self::Start => "Start / bar or step",
            Self::Duration => "Duration / bars or steps",
            Self::SectionKey => "Key (blank=Song)",
            Self::SectionHarmony => "Harmony",
            Self::SectionTempo => "Tempo (blank=Song)",
            Self::SectionFeel => "Feel / swing (blank=Song)",
            Self::SectionTimeSignature => "Meter (blank=Song)",
            Self::Phase => "Clock phase",
            Self::Offset => "Offset / steps",
            Self::InstrumentName => "New instrument name",
            Self::ChannelName => "New Audio channel",
            Self::LaneName => "New lane name",
            Self::ChannelKind => "Channel type",
            Self::ChannelOutput => "Output bus",
            Self::EffectKind => "Effect type",
            Self::EffectChannel => "Target channel",
            Self::EffectSlot => "Insert slot",
            Self::SendSource => "Source channel",
            Self::SendTarget => "Return channel",
            Self::SendAmount => "Send level",
            Self::DuckSource => "Sidechain lane",
            Self::DuckTarget => "Target channel",
            Self::DuckDepth => "Duck depth",
            Self::DuckRecovery => "Recovery / ms",
            Self::ModNode => "Value curve",
            Self::ModTarget => "Target",
            Self::ModParam => "Target parameter",
            Self::PresetCategory => "Preset category",
            Self::BounceAction => "Action",
            Self::BounceScope => "Bounce scope",
            Self::BounceLane => "Source lane",
            Self::BounceNode => "Source node",
            Self::BounceRange => "Bar range (A..B)",
            Self::BounceTarget => "Bounce target",
            Self::BounceZoneInstrument => "Target Rack",
            Self::BounceZone => "Target zone",
            Self::BounceZoneMidi => "Zone MIDI note",
            Self::BounceCreateLane => "Arrange lane",
            Self::RecordAction => "Action",
            Self::RecordMode => "Timing mode",
            Self::RecordBars => "Length (bars, blank=open)",
        }
    }

    pub(super) fn is_reference(self) -> bool {
        matches!(
            self,
            Self::Notes
                | Self::Degrees
                | Self::Rhythm
                | Self::Source
                | Self::AltSource
                | Self::ExtraNodes
                | Self::VelocitySource
                | Self::GateSource
                | Self::ControlSource
        )
    }

    pub(super) fn is_choice(self) -> bool {
        matches!(
            self,
            Self::Kind | Self::Operation | Self::Interpolation | Self::ValueUnit | Self::ArpMode
        )
    }

    pub(super) fn workflow_input_kind(self) -> DraftInput {
        if is_picker(self) {
            if matches!(
                self,
                Self::InstrumentKind
                    | Self::Sample
                    | Self::KitSource
                    | Self::Phase
                    | Self::ChannelKind
                    | Self::EffectKind
                    | Self::PresetCategory
                    | Self::BounceAction
                    | Self::BounceScope
                    | Self::BounceTarget
                    | Self::BounceCreateLane
                    | Self::RecordAction
                    | Self::RecordMode
            ) {
                DraftInput::Choice
            } else {
                DraftInput::Reference
            }
        } else if is_name(self)
            || matches!(
                self,
                Self::SampleFolder
                    | Self::SectionKey
                    | Self::SectionTempo
                    | Self::SectionFeel
                    | Self::SectionTimeSignature
                    | Self::BounceRange
                    | Self::BounceZoneMidi
                    | Self::RecordBars
            )
        {
            DraftInput::Text
        } else {
            DraftInput::Number
        }
    }

    pub(super) fn pattern_input_kind(self) -> DraftInput {
        if self.is_reference() {
            DraftInput::Reference
        } else if self.is_choice() {
            DraftInput::Choice
        } else if matches!(
            self,
            Self::Name | Self::ControlTarget | Self::LowMidi | Self::HighMidi
        ) {
            DraftInput::Text
        } else {
            DraftInput::Number
        }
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
    pub slot_edited: bool,
    pub error: Option<String>,
}

impl FormInputState {
    pub(super) fn reset_on_enter(&mut self) {
        self.query.clear();
        self.searching = false;
        self.error = None;
    }

    pub(super) fn begin_search(&mut self) {
        self.query.clear();
        self.searching = true;
        self.error = None;
    }

    pub(super) fn clear_search(&mut self) {
        self.query.clear();
        self.searching = false;
        self.error = None;
    }

    pub(super) fn clear_text(&mut self, text: &mut String, mark_name_edited: bool) {
        text.clear();
        self.replace_on_type = false;
        if mark_name_edited {
            self.name_edited = true;
        }
        self.error = None;
    }

    pub(super) fn backspace_text(&mut self, text: &mut String, mark_name_edited: bool) {
        if self.replace_on_type {
            text.clear();
        } else {
            text.pop();
        }
        if mark_name_edited {
            self.name_edited = true;
        }
        self.replace_on_type = false;
        self.error = None;
    }

    pub(super) fn push_text_char(&mut self, text: &mut String, c: char, max_chars: usize) {
        if self.replace_on_type {
            text.clear();
        }
        if text.chars().count() < max_chars {
            text.push(c);
            self.error = None;
        } else {
            self.error = Some(format!("Input is limited to {max_chars} characters"));
        }
        self.replace_on_type = false;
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
    pub hints: Vec<(&'static str, &'static str)>,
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
    matches!(
        field,
        DraftField::Node
            | DraftField::Instrument
            | DraftField::Channel
            | DraftField::Lane
            | DraftField::InstrumentKind
            | DraftField::Preset
            | DraftField::Sample
            | DraftField::KitSource
            | DraftField::SectionHarmony
            | DraftField::Phase
            | DraftField::ChannelKind
            | DraftField::ChannelOutput
            | DraftField::EffectKind
            | DraftField::EffectChannel
            | DraftField::SendSource
            | DraftField::SendTarget
            | DraftField::DuckSource
            | DraftField::DuckTarget
            | DraftField::ModNode
            | DraftField::ModTarget
            | DraftField::ModParam
            | DraftField::PresetCategory
            | DraftField::BounceAction
            | DraftField::BounceScope
            | DraftField::BounceLane
            | DraftField::BounceNode
            | DraftField::BounceTarget
            | DraftField::BounceZoneInstrument
            | DraftField::BounceZone
            | DraftField::BounceCreateLane
            | DraftField::RecordAction
            | DraftField::RecordMode
    )
}

pub(super) fn is_name(field: DraftField) -> bool {
    matches!(
        field,
        DraftField::Name
            | DraftField::InstrumentName
            | DraftField::ChannelName
            | DraftField::LaneName
    )
}

/// Shared single-point-of-truth validation for 1..=limit printable names across
/// workflows, `Action::RenameInstrument`, `Action::RenameChannel`, and `Action::RenameEffect`.
pub(crate) fn validate_printable_name(entity: &str, name: &str, limit: usize) -> Result<String> {
    let trimmed = name.trim();
    ensure!(
        !trimmed.is_empty()
            && trimmed.chars().count() <= limit
            && !trimmed.chars().any(char::is_control),
        "{entity} name must be 1–{limit} printable characters"
    );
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

pub(super) fn bounded_integer(text: &str, low: i16, high: i16, label: &str) -> Result<i16> {
    let value = text
        .trim()
        .parse::<i16>()
        .with_context(|| format!("{label} must be an integer"))?;
    ensure!(
        (low..=high).contains(&value),
        "{label} must be {low}..{high}"
    );
    Ok(value)
}

/// Parse a percentage or unit-decimal scalar held within `bounds` (e.g. `0.0..=2.0` accepts
/// `80`, `80%`, `0.8`, `150`, `150%`, `1.5`, `200%`).
pub(super) fn parse_percent_in(
    raw: &str,
    bounds: &std::ops::RangeInclusive<f32>,
    label: &str,
) -> Result<f32> {
    let lo_pct = (*bounds.start() * 100.0).round();
    let hi_pct = (*bounds.end() * 100.0).round();
    let msg = format!("{label} must be {lo_pct:.0}%..{hi_pct:.0}% (e.g. 80, 80%, or 0.8)");
    let trimmed = raw.trim();
    let value = if let Some(percent) = trimmed.strip_suffix('%') {
        let pct = percent.trim().parse::<f32>().with_context(|| msg.clone())?;
        ensure!(pct.is_finite(), "{msg}");
        pct / 100.0
    } else {
        let num = trimmed.parse::<f32>().with_context(|| msg.clone())?;
        ensure!(num.is_finite(), "{msg}");
        if trimmed.contains('.') && bounds.contains(&num) {
            num
        } else {
            num / 100.0
        }
    };
    ensure!(value.is_finite() && bounds.contains(&value), "{msg}");
    Ok(if value == 0.0 { 0.0 } else { value })
}

/// Parse a section key override (`""`/`"song"`/`"none"`/`"inherit"` -> `None`, or `"F major"` / `"D3 dorian"`).
pub(super) fn parse_section_key(
    raw: &str,
    default_scale: &[i8],
    custom_scale: Option<&[i8]>,
) -> Result<Option<Key>> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("song")
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("inherit")
    {
        return Ok(None);
    }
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
    Ok(Some(Key { root_midi, scale }))
}

/// Parse a section tempo override (`""`/`"song"`/`"none"`/`"inherit"` -> `None`, or BPM in `TEMPO_BPM`).
pub(super) fn parse_section_tempo(raw: &str) -> Result<Option<f64>> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("song")
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("inherit")
    {
        return Ok(None);
    }
    let bpm = ConductorSlotParam::Tempo.parse_native(trimmed)?;
    Ok(Some(f64::from(bpm)))
}

/// Parse a section feel/swing override (`""`/`"song"`/`"none"`/`"inherit"` -> `None`, `"straight"` -> `Some(0.0)`, or `0%..45%`).
pub(super) fn parse_section_feel(raw: &str) -> Result<Option<f32>> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("song")
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("inherit")
    {
        return Ok(None);
    }
    if trimmed.eq_ignore_ascii_case("straight") {
        return Ok(Some(0.0));
    }
    let amount = crate::param_ops::parse_percent(trimmed)?;
    ensure!(
        SWING_AMOUNT.contains(&amount),
        "Section feel must be 0%..45% (or 'straight', or blank for Song)"
    );
    Ok(Some(amount))
}

/// Parse a section meter override (`""`/`"song"`/`"none"`/`"inherit"` -> `None`, or `N/D`).
pub(super) fn parse_section_time_signature(raw: &str) -> Result<Option<TimeSignature>> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("song")
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("inherit")
    {
        return Ok(None);
    }
    Ok(Some(TimeSignature::parse(trimmed)?))
}

pub(super) fn parse_midi_note(text: &str) -> Result<u8> {
    let trimmed = text.trim();
    if let Ok(n) = trimmed.parse::<u8>() {
        ensure!(n <= 127, "MIDI note must be 0..=127");
        return Ok(n);
    }
    cadence_core::music::parse_root_midi(trimmed)
        .context("Enter a MIDI note 0..=127 or note name (e.g. C3, F#4)")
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
