//! Semantic workflow specs, plans, and validation rules for staged object creation & editing.
use super::form::{
    bounded_integer, is_name, is_picker, parse_bar_duration_steps, parse_percent_in,
    parse_position_in, parse_section_feel, parse_section_key, parse_section_tempo,
    parse_section_time_signature, validate_new_name, validate_printable_name, DraftField,
};
use super::workflow::{
    BounceScopeKind, BounceTargetKind, KitSourceChoice, RefChoice, SamplerSourceChoice,
    WorkflowDraft,
};
use crate::bounce::{parse_bar_range, parse_zone_midi_token, BounceScope, BounceTarget};
use crate::param_ops::parse_percent;
use crate::recording::RecordingMode;
use anyhow::{ensure, Context, Result};
use cadence_core::macros::{MAX_MACRO_NAME_LEN, MAX_PROJECT_MACROS};
use cadence_core::material::{
    ConductorSlots, Id, Launchable, NodeType, PhaseMode, Project, SectionInstance, ValueUnit,
    VoiceSlots, MAX_GLOBAL_MODULATIONS, MAX_INSTRUMENTS, MAX_LANES, MAX_LITERAL_STEPS, MAX_NODES,
    MAX_PLACEMENTS, MAX_SECTIONS, SWING_AMOUNT, TEMPO_BPM, TRANSPOSE_SEMITONES, VELOCITY_SCALE,
};
use cadence_core::mixer::{
    ChannelKind, ChannelRef, MAX_AUDIO_CHANNELS, MAX_DUCKS, MAX_EFFECT_DEVICES, MAX_GROUPS,
    MAX_INSERTS, MAX_RETURNS, MAX_SENDS,
};
use cadence_core::params::ParamAddress;
use cadence_core::rack::RackTemplate;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkflowKind {
    Instrument,
    RenameInstrument(Id),
    Lane,
    RenameLane(Id),
    AddLaunchable(Id),
    EditLaunchable { lane: Id, node: Id },
    FreezeNode(Id),
    Place,
    PlacedLane,
    Section,
    EditSection(Id),
    Channel,
    RenameChannel(Id),
    RenameMacro(u8),
    Effect,
    RenameEffect(Id),
    MoveEffect(Id),
    Send,
    Duck,
    EditDuck(Id),
    Modulation,
    EditModulation(Id),
    ZoneImportFolder(Id),
    SavePreset(Id),
    Bounce,
    Record,
}

impl WorkflowKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Instrument => "NEW INSTRUMENT",
            Self::RenameInstrument(_) => "RENAME INSTRUMENT",
            Self::Lane => "NEW LANE",
            Self::RenameLane(_) => "RENAME LANE",
            Self::AddLaunchable(_) => "ADD LAUNCH SLOT",
            Self::EditLaunchable { .. } => "EDIT LAUNCH SLOT",
            Self::FreezeNode(_) => "FREEZE NODE",
            Self::Place => "PLACE NODE",
            Self::PlacedLane => "NEW PLACED LANE",
            Self::Section => "NEW SECTION",
            Self::EditSection(_) => "EDIT SECTION",
            Self::Channel => "NEW CHANNEL",
            Self::RenameChannel(_) => "RENAME CHANNEL",
            Self::RenameMacro(_) => "RENAME MACRO",
            Self::Effect => "ADD EFFECT",
            Self::RenameEffect(_) => "RENAME EFFECT",
            Self::MoveEffect(_) => "MOVE EFFECT",
            Self::Send => "CHANNEL SEND",
            Self::Duck => "NEW DUCK",
            Self::EditDuck(_) => "EDIT DUCK",
            Self::Modulation => "NEW MODULATION",
            Self::EditModulation(_) => "EDIT MODULATION",
            Self::ZoneImportFolder(_) => "IMPORT ZONE FOLDER",
            Self::SavePreset(_) => "SAVE PRESET",
            Self::Bounce => "BOUNCE / RESAMPLE",
            Self::Record => "RECORD AUDIO INPUT",
        }
    }
}

fn parse_voice_transpose(text: &str) -> Result<i16> {
    bounded_integer(
        text,
        *TRANSPOSE_SEMITONES.start(),
        *TRANSPOSE_SEMITONES.end(),
        "Voice transpose",
    )
}

fn parse_voice_dynamics(text: &str) -> Result<f32> {
    parse_percent_in(text, &VELOCITY_SCALE, "Voice dynamics")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkflowContext {
    pub node: Option<Id>,
    pub instrument: Option<Id>,
    pub lane: Option<Id>,
    pub channel: Option<Id>,
    pub mixer_channel: Option<ChannelRef>,
    pub effect: Option<Id>,
    pub macro_slot: Option<u8>,
    pub mod_target: Option<ParamAddress>,
    pub send_target: Option<Id>,
    pub arrange_step: u32,
}

/// The instance of `section` that its form edits: the one under the Arrange cursor, or
/// the section's first when the cursor is somewhere else.
pub(crate) fn edited_instance(
    project: &Project,
    section: Id,
    arrange_step: u32,
) -> Option<SectionInstance> {
    project
        .instance_at(u64::from(arrange_step))
        .filter(|(_, covering)| covering.id == section)
        .map(|(instance, _)| instance.clone())
        .or_else(|| {
            project
                .instances_of(section)
                .first()
                .map(|first| (*first).clone())
        })
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModNodeChoice {
    Existing(Id),
    /// In-place unnamed `1`-pointer normalized Ramp `Values` node (or explicitly named if `Some`).
    NewValues {
        name: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeChoice {
    Existing(Id),
    /// In-place unnamed `1`-pointer `NodeBody::Notes` (or explicitly named if `Some`).
    NewNotes {
        name: Option<String>,
        length: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChannelChoice {
    Existing(Id),
    New { name: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SoundChoice {
    Template(RackTemplate),
    Preset(String),
    Sampler {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Folder {
        path: String,
        label: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstrumentSpec {
    pub name: String,
    pub sound: SoundChoice,
    pub channel: ChannelChoice,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InstrumentChoice {
    Existing(Id),
    New(InstrumentSpec),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaneSpec {
    pub name: String,
    pub instrument: InstrumentChoice,
    pub voice: VoiceSlots,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LaneChoice {
    Existing(Id),
    New(LaneSpec),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacementSpec {
    pub node: NodeChoice,
    pub lane: LaneChoice,
    pub start_step: u32,
    pub length_steps: u32,
    pub phase: PhaseMode,
    pub offset_steps: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorkflowPlan {
    Instrument(InstrumentSpec),
    RenameInstrument {
        instrument: Id,
        name: String,
    },
    Lane(LaneSpec),
    RenameLane {
        lane: Id,
        name: String,
    },
    AddLaunchable {
        lane: Id,
        node: NodeChoice,
        phase: PhaseMode,
        offset_steps: i32,
    },
    EditLaunchable {
        lane: Id,
        entry: Launchable,
    },
    FreezeNode {
        node: Id,
        name: String,
        start: i64,
        length: usize,
    },
    Place(PlacementSpec),
    PlacedLane(PlacementSpec),
    Section {
        id: Option<Id>,
        /// The instance the form moves; a new one is placed when there is none.
        instance: Option<Id>,
        name: String,
        start_step: u32,
        length_steps: u32,
        conductor: ConductorSlots,
    },
    Channel {
        name: String,
        kind: ChannelKind,
        output: ChannelRef,
    },
    RenameChannel {
        channel: Id,
        name: String,
    },
    RenameMacro {
        index: u8,
        name: String,
    },
    Effect {
        channel: ChannelRef,
        kind: String,
    },
    RenameEffect {
        device: Id,
        name: String,
    },
    MoveEffect {
        device: Id,
        channel: ChannelRef,
        position: usize,
    },
    Send {
        source: Id,
        target: ChannelChoice,
        amount: f32,
    },
    Duck {
        id: Option<Id>,
        name: String,
        source_lane: Id,
        target: ChannelRef,
        depth: f32,
        recovery_ms: f32,
    },
    Modulation {
        id: Option<Id>,
        name: String,
        node: ModNodeChoice,
        target: ParamAddress,
    },
    ZoneImportFolder {
        instrument: Id,
        folder: String,
    },
    SavePreset {
        instrument: Id,
        name: String,
        category: String,
    },
    Bounce {
        scope: BounceScope,
        name: Option<String>,
        create_lane: bool,
        target: BounceTarget,
    },
    Record {
        mode: RecordingMode,
        bars: Option<usize>,
        name: Option<String>,
        place_in_arrange: bool,
        target: BounceTarget,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorkflowOutcome {
    Continue,
    Cancel,
    ChooseSample,
    BrowseFolder,
    AuditionPreset(Option<String>),
    Submit(Box<WorkflowPlan>),
}

fn channel_insert_count(project: &Project, ch: ChannelRef) -> Option<usize> {
    match ch {
        ChannelRef::Master => Some(project.mixer.master.inserts.len()),
        ChannelRef::Channel(id) => project.channel(id).map(|c| c.inserts.len()),
    }
}

fn total_effect_count(project: &Project) -> usize {
    project.mixer.master.inserts.len()
        + project
            .mixer
            .channels
            .iter()
            .map(|c| c.inserts.len())
            .sum::<usize>()
}

impl WorkflowDraft {
    pub(super) fn validate_field(&self, project: &Project, field: DraftField) -> Result<()> {
        if field == DraftField::Name
            && matches!(self.kind, WorkflowKind::Bounce | WorkflowKind::Record)
        {
            let trimmed = self.name.trim();
            if !trimmed.is_empty() {
                let label = if self.kind == WorkflowKind::Record {
                    "Recording"
                } else {
                    "Bounce"
                };
                validate_printable_name(label, trimmed, 80)?;
            }
            return Ok(());
        }
        if field == DraftField::Name && matches!(self.kind, WorkflowKind::SavePreset(_)) {
            validate_printable_name("Preset", &self.name, 80)?;
            return Ok(());
        }
        if is_name(field) {
            let name = self.named_text(project, field);
            if field == DraftField::Name && matches!(self.kind, WorkflowKind::RenameEffect(_)) {
                validate_printable_name("Effect", &name, 80)?;
                return Ok(());
            }
            if field == DraftField::Name && matches!(self.kind, WorkflowKind::RenameMacro(_)) {
                validate_printable_name("Macro", &name, MAX_MACRO_NAME_LEN)?;
                return Ok(());
            }
            let names: Vec<&str> = match field {
                DraftField::Name => match self.kind {
                    WorkflowKind::Instrument => project
                        .instruments
                        .iter()
                        .map(|i| i.name.as_str())
                        .collect(),
                    WorkflowKind::RenameInstrument(edit_id) => project
                        .instruments
                        .iter()
                        .filter(|i| i.id != edit_id)
                        .map(|i| i.name.as_str())
                        .collect(),
                    WorkflowKind::Lane | WorkflowKind::PlacedLane => {
                        project.lanes.iter().map(|l| l.name.as_str()).collect()
                    }
                    WorkflowKind::RenameLane(edit_id) => project
                        .lanes
                        .iter()
                        .filter(|l| l.id != edit_id)
                        .map(|l| l.name.as_str())
                        .collect(),
                    WorkflowKind::FreezeNode(_) => {
                        project.nodes.iter().filter_map(|n| n.name_str()).collect()
                    }
                    WorkflowKind::Section => {
                        project.sections.iter().map(|s| s.name.as_str()).collect()
                    }
                    WorkflowKind::EditSection(edit_id) => project
                        .sections
                        .iter()
                        .filter(|s| s.id != edit_id)
                        .map(|s| s.name.as_str())
                        .collect(),
                    WorkflowKind::Channel => project
                        .mixer
                        .channels
                        .iter()
                        .map(|c| c.name.as_str())
                        .collect(),
                    WorkflowKind::RenameChannel(edit_id) => project
                        .mixer
                        .channels
                        .iter()
                        .filter(|c| c.id != edit_id)
                        .map(|c| c.name.as_str())
                        .collect(),
                    WorkflowKind::Duck => project.ducks.iter().map(|d| d.name.as_str()).collect(),
                    WorkflowKind::EditDuck(edit_id) => project
                        .ducks
                        .iter()
                        .filter(|d| d.id != edit_id)
                        .map(|d| d.name.as_str())
                        .collect(),
                    WorkflowKind::Modulation => project
                        .modulations
                        .iter()
                        .map(|m| m.name.as_str())
                        .collect(),
                    WorkflowKind::EditModulation(edit_id) => project
                        .modulations
                        .iter()
                        .filter(|m| m.id != edit_id)
                        .map(|m| m.name.as_str())
                        .collect(),
                    _ => project.lanes.iter().map(|l| l.name.as_str()).collect(),
                },
                DraftField::InstrumentName => project
                    .instruments
                    .iter()
                    .map(|i| i.name.as_str())
                    .collect(),
                DraftField::ChannelName => project
                    .mixer
                    .channels
                    .iter()
                    .map(|c| c.name.as_str())
                    .collect(),
                DraftField::LaneName => project.lanes.iter().map(|l| l.name.as_str()).collect(),
                _ => Vec::new(),
            };
            let limit = if field == DraftField::ChannelName
                || matches!(
                    self.kind,
                    WorkflowKind::Channel
                        | WorkflowKind::RenameChannel(_)
                        | WorkflowKind::RenameInstrument(_)
                        | WorkflowKind::Duck
                        | WorkflowKind::EditDuck(_)
                ) {
                80
            } else {
                120
            };
            validate_new_name(&name, names.into_iter(), limit)?;
        } else {
            match field {
                DraftField::NodeLength => {
                    let placement = self.placement().context("Missing placement form")?;
                    let n: usize = placement
                        .node_length
                        .trim()
                        .parse()
                        .context("Enter a whole number of note steps")?;
                    ensure!(
                        (1..=MAX_LITERAL_STEPS).contains(&n),
                        "Note length must be 1..{MAX_LITERAL_STEPS} steps"
                    );
                }
                DraftField::VoiceTranspose => {
                    let placement = self.placement().context("Missing placement form")?;
                    parse_voice_transpose(&placement.voice_transpose)?;
                }
                DraftField::VoiceDynamics => {
                    let placement = self.placement().context("Missing placement form")?;
                    parse_voice_dynamics(&placement.voice_dynamics)?;
                }
                DraftField::Start => {
                    let bar_map = project.bar_map();
                    let raw_start = self.start_text().context("Missing start field")?;
                    if matches!(self.kind, WorkflowKind::FreezeNode(_)) {
                        let pos = parse_position_in(raw_start, &bar_map)?;
                        ensure!(pos <= 1_048_576, "Freeze start step is out of range");
                    } else {
                        ensure!(
                            parse_position_in(raw_start, &bar_map)?
                                < project.arrangement_steps() as u32,
                            "Start is outside the arrangement"
                        );
                    }
                }
                DraftField::Duration => {
                    let bar_map = project.bar_map();
                    let raw_start = self.start_text().context("Missing start field")?;
                    let raw_duration = self.duration_text().context("Missing duration field")?;
                    let start = parse_position_in(raw_start, &bar_map)?;
                    let meter = self.effective_meter(project, start);
                    let length = parse_bar_duration_steps(raw_duration, meter)?;
                    let label = if matches!(
                        self.kind,
                        WorkflowKind::Section | WorkflowKind::EditSection(_)
                    ) {
                        "Section"
                    } else {
                        "Placement"
                    };
                    ensure!(
                        start
                            .checked_add(length)
                            .is_some_and(|end| end <= project.arrangement_steps() as u32),
                        "{label} must fit the arrangement; shorten its duration or extend the song first"
                    );
                }
                DraftField::SectionKey => {
                    let section = self.section().context("Missing section form")?;
                    parse_section_key(
                        &section.key,
                        &project.scale,
                        section.key_custom_scale.as_deref(),
                    )?;
                }
                DraftField::SectionTempo => {
                    let section = self.section().context("Missing section form")?;
                    parse_section_tempo(&section.tempo)?;
                }
                DraftField::SectionFeel => {
                    let section = self.section().context("Missing section form")?;
                    parse_section_feel(&section.feel)?;
                }
                DraftField::SectionTimeSignature => {
                    let section = self.section().context("Missing section form")?;
                    let ts = parse_section_time_signature(&section.time_signature)?;
                    let bar_map = project.bar_map();
                    if let Ok(start) = parse_position_in(&section.start, &bar_map) {
                        let meter =
                            ts.unwrap_or_else(|| project.time_signature_at(u64::from(start)));
                        let length = parse_bar_duration_steps(&section.duration, meter)?;
                        ensure!(
                            start
                                .checked_add(length)
                                .is_some_and(|end| end <= project.arrangement_steps() as u32),
                            "Section must fit the arrangement; shorten its duration or extend the song first"
                        );
                    }
                }
                DraftField::Offset => {
                    let placement = self.placement().context("Missing placement form")?;
                    let offset: i32 = placement
                        .offset
                        .trim()
                        .parse()
                        .context("Enter a signed step offset")?;
                    ensure!(
                        offset.unsigned_abs() <= 1_048_576,
                        "Offset must be within ±1048576 steps"
                    );
                }
                DraftField::EffectSlot => {
                    let mixer = self.mixer().context("Missing mixer form")?;
                    let slot: usize = mixer
                        .effect_slot
                        .trim()
                        .parse()
                        .context("Enter a 1-based insert slot number")?;
                    ensure!(slot >= 1, "Insert slots start at 1");
                    let WorkflowKind::MoveEffect(device_id) = self.kind else {
                        return Ok(());
                    };
                    let owner = project.device(device_id).map(|(c, _)| c);
                    let dest = mixer.effect_channel;
                    let count = channel_insert_count(project, dest).unwrap_or(0);
                    let max_slot = if owner == Some(dest) {
                        count.max(1)
                    } else {
                        (count + 1).min(MAX_INSERTS)
                    };
                    ensure!(
                        slot <= max_slot,
                        "Slot must be 1..={max_slot} on this channel"
                    );
                }
                DraftField::SendAmount => {
                    let mixer = self.mixer().context("Missing mixer form")?;
                    if !mixer.send_amount.trim().eq_ignore_ascii_case("off") {
                        parse_percent(&mixer.send_amount)?;
                    }
                }
                DraftField::DuckDepth => {
                    let mixer = self.mixer().context("Missing mixer form")?;
                    parse_percent(&mixer.duck_depth)?;
                }
                DraftField::DuckRecovery => {
                    let mixer = self.mixer().context("Missing mixer form")?;
                    let ms = crate::param_ops::parse_ms(&mixer.duck_recovery)?;
                    ensure!(
                        (cadence_core::mixer::DUCK_RECOVERY_MIN_MS
                            ..=cadence_core::mixer::DUCK_RECOVERY_MAX_MS)
                            .contains(&ms),
                        "Duck recovery must be {}..{} ms",
                        cadence_core::mixer::DUCK_RECOVERY_MIN_MS,
                        cadence_core::mixer::DUCK_RECOVERY_MAX_MS
                    );
                }
                DraftField::Sample => {
                    let sound = self.sound().context("Missing sound form")?;
                    if let Some((p, _)) = &sound.sample {
                        ensure!(!p.trim().is_empty(), "Sample path cannot be empty");
                    }
                    let current = self.selected_choice(DraftField::Sample);
                    ensure!(
                        self.choices(project, DraftField::Sample)
                            .iter()
                            .any(|c| Some(&c.choice) == current.as_ref()),
                        "Choose a visible Sampler source"
                    );
                }
                DraftField::SampleFolder => {
                    let sound = self.sound().context("Missing sound form")?;
                    ensure!(
                        !sound.sample_folder.trim().is_empty(),
                        "Enter a sample folder path (relative to project or sample root)"
                    );
                }
                DraftField::BounceRange => {
                    let capture = self.capture().context("Missing capture form")?;
                    let tok = capture.range.trim().to_string();
                    let (start_bar, end_bar, _) = parse_bar_range(&[tok])?;
                    let max_bars = project.bars.max(1);
                    ensure!(
                        start_bar >= 1 && start_bar <= end_bar && end_bar <= max_bars,
                        "Bar range must satisfy 1 <= start <= end <= {max_bars}"
                    );
                }
                DraftField::BounceZoneMidi => {
                    let capture = self.capture().context("Missing capture form")?;
                    parse_zone_midi_token(&capture.zone_midi)
                        .context("Enter MIDI note 0..127 or note name (e.g. C5, F#2)")?;
                }
                DraftField::RecordBars => {
                    let capture = self.capture().context("Missing capture form")?;
                    let trimmed = capture.record_bars.trim();
                    if !trimmed.is_empty()
                        && !trimmed.eq_ignore_ascii_case("open")
                        && !trimmed.eq_ignore_ascii_case("auto")
                    {
                        let n: usize = trimmed
                            .trim_end_matches("bars")
                            .trim_end_matches("bar")
                            .trim()
                            .parse()
                            .context("Enter 1..=64 bars or leave blank for open/loop")?;
                        ensure!(
                            (1..=64).contains(&n),
                            "Recording length must be 1..=64 bars"
                        );
                    }
                }
                f if is_picker(f) => {
                    let current = self.selected_choice(f);
                    ensure!(
                        self.choices(project, f)
                            .iter()
                            .any(|c| Some(&c.choice) == current.as_ref()),
                        "Choose a visible compatible {}",
                        f.label().to_lowercase()
                    );
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn plan(&self, project: &Project) -> Result<WorkflowPlan> {
        for field in self.fields() {
            self.validate_field(project, field)?;
        }
        let plan = match self.kind {
            WorkflowKind::Instrument => WorkflowPlan::Instrument(self.instrument_spec(project)?),
            WorkflowKind::RenameInstrument(instrument) => WorkflowPlan::RenameInstrument {
                instrument,
                name: self.name.trim().into(),
            },
            WorkflowKind::Lane => WorkflowPlan::Lane(self.lane_spec(project)?),
            WorkflowKind::RenameLane(lane) => WorkflowPlan::RenameLane {
                lane,
                name: self.name.trim().into(),
            },
            WorkflowKind::AddLaunchable(lane) => {
                let placement = self.placement().context("Missing placement form")?;
                WorkflowPlan::AddLaunchable {
                    lane,
                    node: self.node_choice()?,
                    phase: placement.phase,
                    offset_steps: placement
                        .offset
                        .trim()
                        .parse()
                        .context("Enter a signed step offset")?,
                }
            }
            WorkflowKind::EditLaunchable { lane, node } => {
                let placement = self.placement().context("Missing placement form")?;
                WorkflowPlan::EditLaunchable {
                    lane,
                    entry: Launchable {
                        node,
                        phase: placement.phase,
                        offset_steps: placement
                            .offset
                            .trim()
                            .parse()
                            .context("Enter a signed step offset")?,
                    },
                }
            }
            WorkflowKind::FreezeNode(node) => {
                let placement = self.placement().context("Missing placement form")?;
                WorkflowPlan::FreezeNode {
                    node,
                    name: self.name.trim().into(),
                    start: i64::from(parse_position_in(&placement.start, &project.bar_map())?),
                    length: placement
                        .node_length
                        .trim()
                        .parse()
                        .context("Enter a whole number of steps to freeze")?,
                }
            }
            WorkflowKind::Place => WorkflowPlan::Place(self.placement_spec(project)?),
            WorkflowKind::PlacedLane => WorkflowPlan::PlacedLane(self.placement_spec(project)?),
            WorkflowKind::Section => {
                let section = self.section().context("Missing section form")?;
                let start_step = parse_position_in(&section.start, &project.bar_map())?;
                let conductor = self.section_conductor(project)?;
                let meter = conductor
                    .time_signature
                    .unwrap_or_else(|| project.time_signature_at(u64::from(start_step)));
                WorkflowPlan::Section {
                    id: None,
                    instance: None,
                    name: self.name.trim().into(),
                    start_step,
                    length_steps: parse_bar_duration_steps(&section.duration, meter)?,
                    conductor,
                }
            }
            WorkflowKind::EditSection(id) => {
                let section = self.section().context("Missing section form")?;
                let start_step = parse_position_in(&section.start, &project.bar_map())?;
                let conductor = self.section_conductor(project)?;
                let meter = conductor
                    .time_signature
                    .unwrap_or_else(|| project.time_signature_at(u64::from(start_step)));
                WorkflowPlan::Section {
                    id: Some(id),
                    instance: edited_instance(project, id, self.context.arrange_step)
                        .map(|instance| instance.id),
                    name: self.name.trim().into(),
                    start_step,
                    length_steps: parse_bar_duration_steps(&section.duration, meter)?,
                    conductor,
                }
            }
            WorkflowKind::Channel => {
                let mixer = self.mixer().context("Missing mixer form")?;
                WorkflowPlan::Channel {
                    name: self.name.trim().into(),
                    kind: mixer.channel_kind,
                    output: if mixer.channel_kind == ChannelKind::Return {
                        ChannelRef::Master
                    } else {
                        mixer.channel_output
                    },
                }
            }
            WorkflowKind::RenameChannel(channel) => WorkflowPlan::RenameChannel {
                channel,
                name: self.name.trim().into(),
            },
            WorkflowKind::RenameMacro(index) => WorkflowPlan::RenameMacro {
                index,
                name: self.name.trim().into(),
            },
            WorkflowKind::Effect => {
                let mixer = self.mixer().context("Missing mixer form")?;
                WorkflowPlan::Effect {
                    channel: mixer.effect_channel,
                    kind: mixer.effect_kind.into(),
                }
            }
            WorkflowKind::RenameEffect(device) => WorkflowPlan::RenameEffect {
                device,
                name: self.name.trim().into(),
            },
            WorkflowKind::MoveEffect(device) => {
                let mixer = self.mixer().context("Missing mixer form")?;
                let slot: usize = mixer.effect_slot.trim().parse()?;
                WorkflowPlan::MoveEffect {
                    device,
                    channel: mixer.effect_channel,
                    position: slot.saturating_sub(1),
                }
            }
            WorkflowKind::Send => {
                let mixer = self.mixer().context("Missing mixer form")?;
                let source = mixer.send_source.context("Choose a source channel")?;
                let target = match mixer.send_target.context("Choose a Return channel")? {
                    RefChoice::Existing(id) => ChannelChoice::Existing(id),
                    RefChoice::New => ChannelChoice::New {
                        name: self
                            .named_text(project, DraftField::ChannelName)
                            .trim()
                            .into(),
                    },
                };
                let amount = if mixer.send_amount.trim().eq_ignore_ascii_case("off") {
                    0.0
                } else {
                    parse_percent(&mixer.send_amount)?
                };
                WorkflowPlan::Send {
                    source,
                    target,
                    amount,
                }
            }
            WorkflowKind::Duck => {
                let mixer = self.mixer().context("Missing mixer form")?;
                WorkflowPlan::Duck {
                    id: None,
                    name: self.name.trim().into(),
                    source_lane: mixer
                        .duck_source
                        .context("Choose a sidechain trigger lane")?,
                    target: mixer.duck_target,
                    depth: parse_percent(&mixer.duck_depth)?,
                    recovery_ms: crate::param_ops::parse_ms(&mixer.duck_recovery)?,
                }
            }
            WorkflowKind::EditDuck(id) => {
                let mixer = self.mixer().context("Missing mixer form")?;
                WorkflowPlan::Duck {
                    id: Some(id),
                    name: self.name.trim().into(),
                    source_lane: mixer
                        .duck_source
                        .context("Choose a sidechain trigger lane")?,
                    target: mixer.duck_target,
                    depth: parse_percent(&mixer.duck_depth)?,
                    recovery_ms: crate::param_ops::parse_ms(&mixer.duck_recovery)?,
                }
            }
            WorkflowKind::Modulation | WorkflowKind::EditModulation(_) => {
                let modulation = self.modulation().context("Missing modulation form")?;
                let edit_id = match self.kind {
                    WorkflowKind::EditModulation(id) => Some(id),
                    _ => None,
                };
                let node = match modulation
                    .node
                    .context("Choose a normalized Values curve")?
                {
                    RefChoice::Existing(id) => ModNodeChoice::Existing(id),
                    RefChoice::New => ModNodeChoice::NewValues { name: None },
                };
                let target = modulation
                    .target
                    .context("Choose a modulation target and parameter")?;
                WorkflowPlan::Modulation {
                    id: edit_id,
                    name: self.named_text(project, DraftField::Name).trim().into(),
                    node,
                    target,
                }
            }
            WorkflowKind::ZoneImportFolder(instrument) => {
                let sound = self.sound().context("Missing sound form")?;
                WorkflowPlan::ZoneImportFolder {
                    instrument,
                    folder: sound.sample_folder.trim().into(),
                }
            }
            WorkflowKind::SavePreset(instrument) => {
                let sound = self.sound().context("Missing sound form")?;
                WorkflowPlan::SavePreset {
                    instrument,
                    name: self.name.trim().into(),
                    category: sound.preset_category.to_string(),
                }
            }
            WorkflowKind::Bounce => {
                let capture = self.capture().context("Missing capture form")?;
                let scope = match capture.scope_kind {
                    BounceScopeKind::Lane => {
                        let lane_id = capture
                            .lane
                            .context("Choose a Lane to bounce (or switch Scope to Range)")?;
                        BounceScope::Lane(lane_id)
                    }
                    BounceScopeKind::Node => {
                        let node_id = capture.node.context("Choose a Notes node to bounce")?;
                        BounceScope::Node(node_id)
                    }
                    BounceScopeKind::Range => {
                        let (start_bar, end_bar, _) =
                            parse_bar_range(&[capture.range.trim().to_string()])?;
                        BounceScope::Range { start_bar, end_bar }
                    }
                };
                let name = {
                    let trimmed = self.name.trim();
                    (!trimmed.is_empty()).then(|| trimmed.to_string())
                };
                let target = self.bounce_target_spec(project, name.clone())?;
                WorkflowPlan::Bounce {
                    scope,
                    name,
                    create_lane: capture.create_lane,
                    target,
                }
            }
            WorkflowKind::Record => {
                let capture = self.capture().context("Missing capture form")?;
                let name = {
                    let trimmed = self.name.trim();
                    (!trimmed.is_empty()).then(|| trimmed.to_string())
                };
                let bars = {
                    let trimmed = capture.record_bars.trim();
                    if trimmed.is_empty()
                        || trimmed.eq_ignore_ascii_case("open")
                        || trimmed.eq_ignore_ascii_case("auto")
                    {
                        None
                    } else {
                        let n: usize = trimmed
                            .trim_end_matches("bars")
                            .trim_end_matches("bar")
                            .trim()
                            .parse()
                            .context("Enter 1..=64 bars or leave blank for open/loop")?;
                        ensure!(
                            (1..=64).contains(&n),
                            "Recording length must be 1..=64 bars"
                        );
                        Some(n)
                    }
                };
                let target = self.bounce_target_spec(project, name.clone())?;
                WorkflowPlan::Record {
                    mode: capture.record_mode,
                    bars,
                    name,
                    place_in_arrange: capture.create_lane,
                    target,
                }
            }
        };
        plan.validate(project)?;
        Ok(plan)
    }

    fn bounce_target_spec(
        &self,
        project: &Project,
        zone_name: Option<String>,
    ) -> Result<BounceTarget> {
        let capture = self.capture().context("Missing capture form")?;
        Ok(match capture.target_kind {
            BounceTargetKind::NewSampler => BounceTarget::NewSampler,
            BounceTargetKind::ReplaceZone => {
                let inst_id = capture
                    .zone_instrument
                    .context("Choose a target Rack instrument")?;
                let inst = project
                    .instrument(inst_id)
                    .context("Target Rack instrument missing")?;
                let z_idx = inst.rack.clamp_zone_index(capture.zone_index);
                BounceTarget::RackZone {
                    instrument: inst_id,
                    zone_index: Some(z_idx),
                    midi: None,
                    zone_name,
                }
            }
            BounceTargetKind::NewZoneMidi => {
                let inst_id = capture
                    .zone_instrument
                    .context("Choose a target Rack instrument")?;
                let midi = parse_zone_midi_token(&capture.zone_midi)
                    .context("Enter MIDI note 0..127 or note name (e.g. C5)")?;
                BounceTarget::RackZone {
                    instrument: inst_id,
                    zone_index: None,
                    midi: Some(midi),
                    zone_name,
                }
            }
        })
    }

    fn section_conductor(&self, project: &Project) -> Result<ConductorSlots> {
        let section = self.section().context("Missing section form")?;
        Ok(ConductorSlots {
            key: parse_section_key(
                &section.key,
                &project.scale,
                section.key_custom_scale.as_deref(),
            )?,
            harmony: section.harmony,
            tempo: parse_section_tempo(&section.tempo)?,
            feel: parse_section_feel(&section.feel)?,
            time_signature: parse_section_time_signature(&section.time_signature)?,
        })
    }

    fn node_choice(&self) -> Result<NodeChoice> {
        let placement = self.placement().context("Missing placement form")?;
        match placement.node.context("Choose note material")? {
            RefChoice::Existing(id) => Ok(NodeChoice::Existing(id)),
            RefChoice::New => Ok(NodeChoice::NewNotes {
                // In-place creation produces an unnamed 1-pointer inline node.
                name: None,
                length: placement.node_length.trim().parse()?,
            }),
        }
    }

    fn instrument_spec(&self, project: &Project) -> Result<InstrumentSpec> {
        let sound_form = self.sound().context("Missing sound form")?;
        let sound = match sound_form.rack_template {
            RackTemplate::Synth => match &sound_form.preset {
                Some(id) => SoundChoice::Preset(id.clone()),
                None => SoundChoice::Template(RackTemplate::Synth),
            },
            RackTemplate::Modular => match &sound_form.preset {
                Some(id) => SoundChoice::Preset(id.clone()),
                None => SoundChoice::Template(RackTemplate::Modular),
            },
            RackTemplate::Sampler => match &sound_form.sampler_source {
                SamplerSourceChoice::SelectedSample => match &sound_form.sample {
                    Some((path, label)) => SoundChoice::Sampler {
                        path: Some(path.clone()),
                        label: Some(label.clone()),
                    },
                    None => SoundChoice::Template(RackTemplate::Sampler),
                },
                SamplerSourceChoice::Blank | SamplerSourceChoice::Browse => {
                    SoundChoice::Template(RackTemplate::Sampler)
                }
                SamplerSourceChoice::Preset(id) => SoundChoice::Preset(id.clone()),
            },
            RackTemplate::Kit | RackTemplate::SynthKit => match &sound_form.kit_source {
                KitSourceChoice::Blank => SoundChoice::Template(RackTemplate::Kit),
                KitSourceChoice::BlankSynth => SoundChoice::Template(RackTemplate::SynthKit),
                KitSourceChoice::Preset(kit) => SoundChoice::Preset(kit.clone()),
                KitSourceChoice::Folder => {
                    let path = sound_form.sample_folder.trim().to_string();
                    ensure!(!path.is_empty(), "Enter a sample folder path");
                    let label = std::path::Path::new(&path)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Kit")
                        .to_string();
                    SoundChoice::Folder { path, label }
                }
            },
        };
        let channel = match sound_form.channel.context("Choose an Audio destination")? {
            RefChoice::Existing(id) => ChannelChoice::Existing(id),
            RefChoice::New => ChannelChoice::New {
                name: self
                    .named_text(project, DraftField::ChannelName)
                    .trim()
                    .into(),
            },
        };
        Ok(InstrumentSpec {
            name: self.instrument_name(project).trim().into(),
            sound,
            channel,
        })
    }

    fn lane_spec(&self, project: &Project) -> Result<LaneSpec> {
        let sound = self.sound().context("Missing sound form")?;
        let placement = self.placement().context("Missing placement form")?;
        let instrument = match sound.instrument.context("Choose an instrument")? {
            RefChoice::Existing(id) => InstrumentChoice::Existing(id),
            RefChoice::New => InstrumentChoice::New(self.instrument_spec(project)?),
        };
        let transpose = parse_voice_transpose(&placement.voice_transpose)?;
        let dynamics = parse_voice_dynamics(&placement.voice_dynamics)?;
        let voice = VoiceSlots {
            transpose: (transpose != 0).then_some(transpose),
            dynamics: ((dynamics - 1.0).abs() > 1e-4).then_some(dynamics),
            feel: None,
        };
        Ok(LaneSpec {
            name: self.lane_name(project).trim().into(),
            instrument,
            voice,
        })
    }

    fn placement_spec(&self, project: &Project) -> Result<PlacementSpec> {
        let placement = self.placement().context("Missing placement form")?;
        let node = self.node_choice()?;
        let lane = if self.kind == WorkflowKind::PlacedLane {
            LaneChoice::New(self.lane_spec(project)?)
        } else {
            match placement.lane.context("Choose a lane")? {
                RefChoice::Existing(id) => LaneChoice::Existing(id),
                RefChoice::New => LaneChoice::New(self.lane_spec(project)?),
            }
        };
        let bar_map = project.bar_map();
        let start_step = parse_position_in(&placement.start, &bar_map)?;
        let meter = project.time_signature_at(u64::from(start_step));
        Ok(PlacementSpec {
            node,
            lane,
            start_step,
            length_steps: parse_bar_duration_steps(&placement.duration, meter)?,
            phase: placement.phase,
            offset_steps: placement.offset.trim().parse()?,
        })
    }
}

impl WorkflowPlan {
    pub fn validate(&self, project: &Project) -> Result<()> {
        let mut counts = [0usize; 4]; // nodes, instruments, Audio channels, lanes
        match self {
            Self::Instrument(i) => validate_instrument(project, i, &mut counts)?,
            Self::RenameInstrument { instrument, name } => {
                ensure!(
                    project.instrument(*instrument).is_some(),
                    "Instrument no longer exists"
                );
                validate_new_name(
                    name,
                    project
                        .instruments
                        .iter()
                        .filter(|i| i.id != *instrument)
                        .map(|i| i.name.as_str()),
                    80,
                )?;
            }
            Self::Lane(l) => validate_lane(project, l, &mut counts)?,
            Self::RenameLane { lane, name } => {
                ensure!(project.lane(*lane).is_some(), "Lane no longer exists");
                validate_new_name(
                    name,
                    project
                        .lanes
                        .iter()
                        .filter(|l| l.id != *lane)
                        .map(|l| l.name.as_str()),
                    120,
                )?;
            }
            Self::AddLaunchable {
                lane,
                node,
                offset_steps,
                ..
            } => {
                ensure!(project.lane(*lane).is_some(), "Lane no longer exists");
                validate_node_choice(project, node, &mut counts)?;
                ensure!(
                    offset_steps.unsigned_abs() <= 1_048_576,
                    "Offset must be within ±1048576 steps"
                );
            }
            Self::EditLaunchable { lane, entry } => {
                ensure!(project.lane(*lane).is_some(), "Lane no longer exists");
                ensure!(
                    project.node_type(entry.node).ok() == Some(NodeType::Notes),
                    "Launch slot node no longer exists"
                );
                ensure!(
                    entry.offset_steps.unsigned_abs() <= 1_048_576,
                    "Offset must be within ±1048576 steps"
                );
            }
            Self::FreezeNode {
                node, name, length, ..
            } => {
                ensure!(project.node(*node).is_some(), "Node no longer exists");
                validate_new_name(name, project.nodes.iter().filter_map(|n| n.name_str()), 120)?;
                ensure!(
                    (1..=MAX_LITERAL_STEPS).contains(length),
                    "Freeze length must be 1..{MAX_LITERAL_STEPS} steps"
                );
                counts[0] += 1;
            }
            Self::Place(p) | Self::PlacedLane(p) => {
                validate_node_choice(project, &p.node, &mut counts)?;
                let lane = match &p.lane {
                    LaneChoice::Existing(id) => {
                        let lane = project.lane(*id).context("Lane no longer exists")?;
                        Some(lane)
                    }
                    LaneChoice::New(spec) => {
                        validate_lane(project, spec, &mut counts)?;
                        None
                    }
                };
                let end = p
                    .start_step
                    .checked_add(p.length_steps)
                    .context("Placement range overflow")?;
                ensure!(
                    p.length_steps > 0 && end <= project.arrangement_steps() as u32,
                    "Placement must fit the arrangement"
                );
                ensure!(
                    p.offset_steps.unsigned_abs() <= 1_048_576,
                    "Offset must be within ±1048576 steps"
                );
                let overlaps = |start: i32, length: u32| {
                    let s = i64::from(start);
                    s < i64::from(end) && i64::from(p.start_step) < s + i64::from(length)
                };
                if let Some(lane) = lane {
                    ensure!(
                        !lane
                            .placements
                            .iter()
                            .any(|q| overlaps(q.start_step, q.length_steps)),
                        "Placement overlaps existing material in this lane; choose another time or lane"
                    );
                }
                let total_placements = project
                    .lanes
                    .iter()
                    .map(|l| l.placements.len())
                    .sum::<usize>()
                    + project.sheet_items().count();
                ensure!(total_placements < MAX_PLACEMENTS, "Placement limit reached");
            }
            Self::Section {
                id,
                name,
                start_step,
                length_steps,
                conductor,
                ..
            } => {
                if let Some(edit_id) = *id {
                    ensure!(
                        project.sections.iter().any(|s| s.id == edit_id),
                        "Section no longer exists"
                    );
                } else {
                    ensure!(
                        project.sections.len() < MAX_SECTIONS,
                        "Section limit reached ({MAX_SECTIONS})"
                    );
                }
                validate_new_name(
                    name,
                    project
                        .sections
                        .iter()
                        .filter(|s| Some(s.id) != *id)
                        .map(|s| s.name.as_str()),
                    120,
                )?;
                let end = start_step
                    .checked_add(*length_steps)
                    .context("Section range overflow")?;
                ensure!(
                    *length_steps > 0 && end <= project.arrangement_steps() as u32,
                    "Section must fit the arrangement"
                );
                if let Some(key) = &conductor.key {
                    ensure!(
                        key.root_midi <= 127
                            && !key.scale.is_empty()
                            && key.scale.len() <= 12
                            && key.scale[0] == 0
                            && key.scale.iter().all(|v| (0..=11).contains(v))
                            && key.scale.windows(2).all(|w| w[0] < w[1]),
                        "Section key/scale is invalid"
                    );
                }
                if let Some(harm_id) = conductor.harmony {
                    ensure!(
                        project.node_type(harm_id).ok()
                            == Some(NodeType::Values(ValueUnit::Degrees)),
                        "Section harmony must be a Degrees Values node"
                    );
                }
                if let Some(tempo) = conductor.tempo {
                    ensure!(
                        tempo.is_finite() && TEMPO_BPM.contains(&tempo),
                        "Section tempo must be {}..={} BPM",
                        *TEMPO_BPM.start(),
                        *TEMPO_BPM.end()
                    );
                }
                if let Some(feel) = conductor.feel {
                    ensure!(
                        feel.is_finite() && SWING_AMOUNT.contains(&feel),
                        "Section feel must be 0%..45%"
                    );
                }
            }
            Self::Channel { name, kind, output } => {
                validate_new_name(
                    name,
                    project.mixer.channels.iter().map(|c| c.name.as_str()),
                    80,
                )?;
                let (existing, limit, label) = match kind {
                    ChannelKind::Audio => (
                        project
                            .mixer
                            .channels
                            .iter()
                            .filter(|c| c.kind == ChannelKind::Audio)
                            .count(),
                        MAX_AUDIO_CHANNELS,
                        "Audio",
                    ),
                    ChannelKind::Group => (
                        project
                            .mixer
                            .channels
                            .iter()
                            .filter(|c| c.kind == ChannelKind::Group)
                            .count(),
                        MAX_GROUPS,
                        "Group",
                    ),
                    ChannelKind::Return => (
                        project
                            .mixer
                            .channels
                            .iter()
                            .filter(|c| c.kind == ChannelKind::Return)
                            .count(),
                        MAX_RETURNS,
                        "Return",
                    ),
                };
                ensure!(existing < limit, "{label}-channel limit reached ({limit})");
                match output {
                    ChannelRef::Master => {}
                    ChannelRef::Channel(dest_id) => {
                        ensure!(
                            *kind != ChannelKind::Return,
                            "Return channels always route to Master"
                        );
                        ensure!(
                            project
                                .channel(*dest_id)
                                .is_some_and(|c| c.kind == ChannelKind::Group),
                            "Output destination must be Master or an existing Group channel"
                        );
                    }
                }
            }
            Self::RenameChannel { channel, name } => {
                ensure!(
                    project.channel(*channel).is_some(),
                    "Channel no longer exists"
                );
                validate_new_name(
                    name,
                    project
                        .mixer
                        .channels
                        .iter()
                        .filter(|c| c.id != *channel)
                        .map(|c| c.name.as_str()),
                    80,
                )?;
            }
            Self::RenameEffect { device, name } => {
                ensure!(project.device(*device).is_some(), "Effect no longer exists");
                validate_printable_name("Effect", name, 80)?;
            }
            Self::RenameMacro { index, name } => {
                ensure!(
                    usize::from(*index) < MAX_PROJECT_MACROS,
                    "Macro slot must be 1..={MAX_PROJECT_MACROS}"
                );
                validate_printable_name("Macro", name, MAX_MACRO_NAME_LEN)?;
            }
            Self::Effect { channel, kind } => {
                ensure!(
                    cadence_core::mixer::EffectDevice::is_kind_name(kind),
                    "Unknown effect kind '{kind}'"
                );
                let inserts = channel_insert_count(project, *channel)
                    .context("Target channel no longer exists")?;
                ensure!(
                    inserts < MAX_INSERTS,
                    "Channel already has {MAX_INSERTS} inserts"
                );
                ensure!(
                    total_effect_count(project) < MAX_EFFECT_DEVICES,
                    "Effect device limit reached ({MAX_EFFECT_DEVICES})"
                );
            }
            Self::MoveEffect {
                device,
                channel,
                position,
            } => {
                let (owner, _) = project
                    .device(*device)
                    .context("Effect device no longer exists")?;
                let inserts = channel_insert_count(project, *channel)
                    .context("Target channel no longer exists")?;
                if owner == *channel {
                    ensure!(*position < inserts, "Target slot is out of range");
                } else {
                    ensure!(
                        inserts < MAX_INSERTS,
                        "Destination channel already has {MAX_INSERTS} inserts"
                    );
                    ensure!(*position <= inserts, "Target slot is out of range");
                }
            }
            Self::Send {
                source,
                target,
                amount,
            } => {
                let src = project
                    .channel(*source)
                    .context("Source channel no longer exists")?;
                ensure!(
                    src.kind != ChannelKind::Return,
                    "Return channels cannot send to another Return"
                );
                ensure!(
                    amount.is_finite() && (0.0..=1.0).contains(amount),
                    "Send amount must be 0..1"
                );
                match target {
                    ChannelChoice::Existing(ret_id) => {
                        ensure!(
                            project
                                .channel(*ret_id)
                                .is_some_and(|c| c.kind == ChannelKind::Return),
                            "Send target must be an existing Return channel"
                        );
                        let already = src.sends.iter().any(|s| s.target == *ret_id);
                        ensure!(
                            already || src.sends.len() < MAX_SENDS,
                            "Channel already has {MAX_SENDS} sends"
                        );
                    }
                    ChannelChoice::New { name } => {
                        validate_new_name(
                            name,
                            project.mixer.channels.iter().map(|c| c.name.as_str()),
                            80,
                        )?;
                        let returns = project
                            .mixer
                            .channels
                            .iter()
                            .filter(|c| c.kind == ChannelKind::Return)
                            .count();
                        ensure!(
                            returns < MAX_RETURNS,
                            "Return-channel limit reached ({MAX_RETURNS})"
                        );
                        ensure!(
                            src.sends.len() < MAX_SENDS,
                            "Channel already has {MAX_SENDS} sends"
                        );
                    }
                }
            }
            Self::Duck {
                id,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => {
                if let Some(edit_id) = *id {
                    ensure!(
                        project.ducks.iter().any(|d| d.id == edit_id),
                        "Duck no longer exists"
                    );
                } else {
                    ensure!(
                        project.ducks.len() < MAX_DUCKS,
                        "Duck limit reached ({MAX_DUCKS})"
                    );
                }
                validate_new_name(
                    name,
                    project
                        .ducks
                        .iter()
                        .filter(|d| Some(d.id) != *id)
                        .map(|d| d.name.as_str()),
                    80,
                )?;
                ensure!(
                    project.lane(*source_lane).is_some(),
                    "Sidechain source lane no longer exists"
                );
                ensure!(
                    channel_insert_count(project, *target).is_some(),
                    "Duck target channel no longer exists"
                );
                ensure!(
                    depth.is_finite() && (0.0..=1.0).contains(depth),
                    "Duck depth must be 0..1"
                );
                ensure!(
                    recovery_ms.is_finite()
                        && (cadence_core::mixer::DUCK_RECOVERY_MIN_MS
                            ..=cadence_core::mixer::DUCK_RECOVERY_MAX_MS)
                            .contains(recovery_ms),
                    "Duck recovery must be {}..{} ms",
                    cadence_core::mixer::DUCK_RECOVERY_MIN_MS,
                    cadence_core::mixer::DUCK_RECOVERY_MAX_MS
                );
            }
            Self::Modulation {
                id,
                name,
                node,
                target,
            } => {
                if let Some(edit_id) = *id {
                    ensure!(
                        project.modulations.iter().any(|m| m.id == edit_id),
                        "Modulation no longer exists"
                    );
                } else {
                    ensure!(
                        project.modulations.len() < MAX_GLOBAL_MODULATIONS,
                        "Modulation limit reached ({MAX_GLOBAL_MODULATIONS})"
                    );
                }
                validate_new_name(
                    name,
                    project
                        .modulations
                        .iter()
                        .filter(|m| Some(m.id) != *id)
                        .map(|m| m.name.as_str()),
                    120,
                )?;
                match node {
                    ModNodeChoice::Existing(node_id) => ensure!(
                        project.node_type(*node_id).ok()
                            == Some(NodeType::Values(ValueUnit::Normalized)),
                        "Modulation source must be a normalized Values node"
                    ),
                    ModNodeChoice::NewValues { name: opt_name } => {
                        if let Some(n) = opt_name {
                            validate_new_name(
                                n,
                                project.nodes.iter().filter_map(|x| x.name_str()),
                                120,
                            )?;
                        }
                        counts[0] += 1;
                    }
                }
                if let ParamAddress::Macro { index } = *target {
                    ensure!(
                        usize::from(index) < MAX_PROJECT_MACROS,
                        "Macro slot must be 1..={MAX_PROJECT_MACROS}"
                    );
                } else {
                    project.validate_address(*target)?;
                }
            }
            Self::ZoneImportFolder { instrument, folder } => {
                ensure!(
                    project.instrument(*instrument).is_some(),
                    "Target Rack instrument no longer exists"
                );
                ensure!(
                    !folder.trim().is_empty(),
                    "Sample folder path cannot be empty"
                );
            }
            Self::SavePreset {
                instrument, name, ..
            } => {
                ensure!(
                    project.instrument(*instrument).is_some(),
                    "Instrument no longer exists"
                );
                validate_printable_name("Preset", name, 80)?;
            }
            Self::Bounce {
                scope,
                name,
                target,
                ..
            } => {
                if let Some(n) = name {
                    validate_printable_name("Bounce", n, 80)?;
                }
                match *scope {
                    BounceScope::Lane(id) => {
                        ensure!(project.lane(id).is_some(), "Bounce source lane missing");
                    }
                    BounceScope::Node(id) => {
                        ensure!(
                            project.node_type(id).ok() == Some(NodeType::Notes),
                            "Bounce source node must produce notes"
                        );
                    }
                    BounceScope::Range { start_bar, end_bar } => {
                        let max_bars = project.bars.max(1);
                        ensure!(
                            start_bar >= 1 && start_bar <= end_bar && end_bar <= max_bars,
                            "Bar range must satisfy 1 <= start <= end <= {max_bars}"
                        );
                    }
                }
                if let BounceTarget::RackZone { instrument, .. } = target {
                    ensure!(
                        project.instrument(*instrument).is_some(),
                        "Bounce target Rack instrument missing"
                    );
                }
            }
            Self::Record {
                bars, name, target, ..
            } => {
                if let Some(n) = name {
                    validate_printable_name("Recording", n, 80)?;
                }
                if let Some(b) = *bars {
                    ensure!(
                        (1..=64).contains(&b),
                        "Recording length must be 1..=64 bars"
                    );
                }
                if let BounceTarget::RackZone { instrument, .. } = target {
                    ensure!(
                        project.instrument(*instrument).is_some(),
                        "Recording target Rack instrument missing"
                    );
                }
            }
        }
        ensure!(
            project.nodes.len() + counts[0] <= MAX_NODES,
            "Node limit reached"
        );
        ensure!(
            project.instruments.len() + counts[1] <= MAX_INSTRUMENTS,
            "Instrument limit reached"
        );
        ensure!(
            project
                .mixer
                .channels
                .iter()
                .filter(|c| c.kind == ChannelKind::Audio)
                .count()
                + counts[2]
                <= MAX_AUDIO_CHANNELS,
            "Audio-channel limit reached"
        );
        ensure!(
            project.lanes.len() + counts[3] <= MAX_LANES,
            "Lane limit reached"
        );
        Ok(())
    }

    pub fn new_object_count(&self) -> usize {
        fn inst(i: &InstrumentSpec) -> usize {
            1 + usize::from(matches!(i.channel, ChannelChoice::New { .. }))
        }
        fn lane(l: &LaneSpec) -> usize {
            1 + match &l.instrument {
                InstrumentChoice::Existing(_) => 0,
                InstrumentChoice::New(i) => inst(i),
            }
        }
        match self {
            Self::Instrument(i) => inst(i),
            Self::Lane(l) => lane(l),
            Self::Channel { .. } => 1,
            Self::AddLaunchable { node, .. } => {
                usize::from(matches!(node, NodeChoice::NewNotes { .. }))
            }
            Self::RenameInstrument { .. }
            | Self::RenameLane { .. }
            | Self::EditLaunchable { .. }
            | Self::FreezeNode { .. }
            | Self::RenameChannel { .. }
            | Self::RenameEffect { .. }
            | Self::RenameMacro { .. }
            | Self::Effect { .. }
            | Self::MoveEffect { .. }
            | Self::ZoneImportFolder { .. }
            | Self::SavePreset { .. }
            | Self::Bounce { .. }
            | Self::Record { .. } => 0,
            Self::Section { id, instance, .. } => {
                usize::from(id.is_none()) + usize::from(instance.is_none())
            }
            Self::Duck { id, .. } => usize::from(id.is_none()),
            Self::Modulation { id, node, .. } => {
                usize::from(id.is_none())
                    + usize::from(matches!(node, ModNodeChoice::NewValues { .. }))
            }
            Self::Send { target, .. } => usize::from(matches!(target, ChannelChoice::New { .. })),
            Self::Place(p) | Self::PlacedLane(p) => {
                1 + usize::from(matches!(p.node, NodeChoice::NewNotes { .. }))
                    + match &p.lane {
                        LaneChoice::Existing(_) => 0,
                        LaneChoice::New(l) => lane(l),
                    }
            }
        }
    }
}

fn validate_instrument(
    project: &Project,
    instrument: &InstrumentSpec,
    counts: &mut [usize; 4],
) -> Result<()> {
    validate_new_name(
        &instrument.name,
        project.instruments.iter().map(|i| i.name.as_str()),
        120,
    )?;
    counts[1] += 1;
    match &instrument.sound {
        SoundChoice::Sampler { path: Some(p), .. } => {
            ensure!(!p.trim().is_empty(), "Sample path cannot be empty");
        }
        SoundChoice::Folder { path, .. } => {
            ensure!(
                !path.trim().is_empty(),
                "Sample folder path cannot be empty"
            );
        }
        _ => {}
    }
    match &instrument.channel {
        ChannelChoice::Existing(id) => ensure!(
            project
                .channel(*id)
                .is_some_and(|c| c.kind == ChannelKind::Audio),
            "Destination must be an existing Audio channel"
        ),
        ChannelChoice::New { name } => {
            validate_new_name(
                name,
                project.mixer.channels.iter().map(|c| c.name.as_str()),
                80,
            )?;
            counts[2] += 1;
        }
    }
    Ok(())
}

fn validate_lane(project: &Project, lane: &LaneSpec, counts: &mut [usize; 4]) -> Result<()> {
    validate_new_name(
        &lane.name,
        project.lanes.iter().map(|l| l.name.as_str()),
        120,
    )?;
    counts[3] += 1;
    match &lane.instrument {
        InstrumentChoice::Existing(id) => {
            project
                .instrument(*id)
                .context("Instrument no longer exists")?;
        }
        InstrumentChoice::New(instrument) => validate_instrument(project, instrument, counts)?,
    }
    if let Some(t) = lane.voice.transpose {
        ensure!(
            TRANSPOSE_SEMITONES.contains(&t),
            "Lane transpose out of range"
        );
    }
    if let Some(d) = lane.voice.dynamics {
        ensure!(
            d.is_finite() && VELOCITY_SCALE.contains(&d),
            "Lane dynamics out of range"
        );
    }
    if let Some(f) = lane.voice.feel {
        ensure!(
            f.is_finite() && SWING_AMOUNT.contains(&f),
            "Lane feel out of range"
        );
    }
    Ok(())
}

fn validate_node_choice(
    project: &Project,
    choice: &NodeChoice,
    counts: &mut [usize; 4],
) -> Result<()> {
    match choice {
        NodeChoice::Existing(id) => ensure!(
            project.node_type(*id).ok() == Some(NodeType::Notes),
            "Needs an existing Notes node"
        ),
        NodeChoice::NewNotes { name, length } => {
            if let Some(n) = name {
                validate_new_name(n, project.nodes.iter().filter_map(|x| x.name_str()), 120)?;
            }
            ensure!(
                (1..=MAX_LITERAL_STEPS).contains(length),
                "Notes length must be 1..{MAX_LITERAL_STEPS} steps"
            );
            counts[0] += 1;
        }
    }
    Ok(())
}
