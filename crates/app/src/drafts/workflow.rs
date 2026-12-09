//! Cancellable drafts for sound, lane, arrangement, section, and mixer workflows.
//!
//! Existing objects are referenced by ID. New objects remain semantic specs until
//! the application accepts the whole plan as one validated transaction. This layer
//! allocates no authored IDs and never mutates the Project.
pub use super::form::parse_position_in;
use super::form::{
    format_duration_in, format_start_in, is_name, is_picker, parse_section_time_signature,
    unique_name, DraftCandidate, DraftField, FormInputState,
};
pub use super::plan::{
    ChannelChoice, InstrumentChoice, InstrumentSpec, LaneChoice, LaneSpec, ModNodeChoice,
    NodeChoice, PlacementSpec, SoundChoice, WorkflowContext, WorkflowKind, WorkflowOutcome,
    WorkflowPlan,
};
use crate::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_core::macros::{MacroControl, MAX_PROJECT_MACROS};
use cadence_core::material::{Id, NodeType, PhaseMode, Project, ValueUnit};
use cadence_core::mixer::{ChannelKind, ChannelRef};
use cadence_core::music::{note_name, scale_label, scale_spec};
use cadence_core::params::ParamAddress;
use cadence_core::presets::PresetCatalog;
use cadence_core::rack::RackTemplate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModTargetNode {
    Instrument(Id),
    Effect(Id),
    Channel(ChannelRef),
    Macro(u8),
    Node(Id),
    Lane(Id),
    Placement(Id),
    Song,
    Section(Id),
}

impl ModTargetNode {
    pub(super) fn from_address(target: ParamAddress) -> Self {
        match target {
            ParamAddress::Rack { instrument, .. }
            | ParamAddress::Zone { instrument, .. }
            | ParamAddress::Module { instrument, .. }
            | ParamAddress::Cable { instrument, .. } => Self::Instrument(instrument),
            ParamAddress::Effect { device, .. } => Self::Effect(device),
            ParamAddress::Channel { channel, .. } | ParamAddress::Send { channel, .. } => {
                Self::Channel(channel)
            }
            ParamAddress::Macro { index } => Self::Macro(index),
            ParamAddress::Node { node, .. } => Self::Node(node),
            ParamAddress::Lane { lane, .. } => Self::Lane(lane),
            ParamAddress::Placement { placement, .. } => Self::Placement(placement),
            ParamAddress::Song { .. } => Self::Song,
            ParamAddress::Section { section, .. } => Self::Section(section),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RefChoice {
    Existing(Id),
    New,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SamplerSourceChoice {
    SelectedSample,
    Blank,
    Browse,
    Preset(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum KitSourceChoice {
    Blank,
    BlankSynth,
    Preset(String),
    Folder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BounceActionChoice {
    BounceNow,
    EditScope,
    EditRange,
    EditTarget,
    EditName,
    EditCreateLane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RecordActionChoice {
    RecordNow,
    EditMode,
    EditBars,
    EditTarget,
    EditName,
    EditArrange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BounceScopeKind {
    Lane,
    Node,
    Range,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BounceTargetKind {
    NewSampler,
    ReplaceZone,
    NewZoneMidi,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Reference(RefChoice),
    Template(RackTemplate),
    Preset(Option<String>),
    SamplerSource(SamplerSourceChoice),
    KitSource(KitSourceChoice),
    Phase(PhaseMode),
    ChannelKind(ChannelKind),
    ChannelRef(ChannelRef),
    EffectKind(&'static str),
    ExistingId(Id),
    OptionalId(Option<Id>),
    ModTargetNode(ModTargetNode),
    ModTarget(ParamAddress),
    PresetCategory(&'static str),
    BounceAction(BounceActionChoice),
    BounceScopeKind(BounceScopeKind),
    BounceTargetKind(BounceTargetKind),
    BounceZoneIndex(usize),
    RecordAction(RecordActionChoice),
    RecordMode(crate::recording::RecordingMode),
    Bool(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PresetChoiceItem {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) category: Option<String>,
    pub(super) is_kit: bool,
}

pub(super) struct Candidate {
    pub(super) view: DraftCandidate,
    pub(super) choice: Choice,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct SoundForm {
    pub(super) instrument: Option<RefChoice>,
    pub(super) instrument_name: String,
    pub(super) channel: Option<RefChoice>,
    pub(super) channel_name: String,
    pub(super) rack_template: RackTemplate,
    pub(super) preset: Option<String>,
    pub(super) sampler_source: SamplerSourceChoice,
    pub(super) kit_source: KitSourceChoice,
    pub(super) rack_presets: Vec<PresetChoiceItem>,
    pub(super) sample: Option<(String, String)>,
    pub(super) sample_folder: String,
    pub(super) preset_category: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlacementForm {
    pub(super) node: Option<RefChoice>,
    pub(super) node_length: String,
    pub(super) lane: Option<RefChoice>,
    pub(super) lane_name: String,
    pub(super) voice_transpose: String,
    pub(super) voice_dynamics: String,
    pub(super) start: String,
    pub(super) duration: String,
    pub(super) phase: PhaseMode,
    pub(super) offset: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct SectionForm {
    pub(super) start: String,
    pub(super) duration: String,
    pub(super) key: String,
    pub(super) key_custom_scale: Option<Vec<i8>>,
    pub(super) harmony: Option<Id>,
    pub(super) tempo: String,
    pub(super) feel: String,
    pub(super) time_signature: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct MixerForm {
    pub(super) channel_kind: ChannelKind,
    pub(super) channel_output: ChannelRef,
    pub(super) effect_kind: &'static str,
    pub(super) effect_channel: ChannelRef,
    pub(super) effect_slot: String,
    pub(super) send_source: Option<Id>,
    pub(super) send_target: Option<RefChoice>,
    pub(super) send_channel_name: String,
    pub(super) send_amount: String,
    pub(super) duck_source: Option<Id>,
    pub(super) duck_target: ChannelRef,
    pub(super) duck_depth: String,
    pub(super) duck_recovery: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ModulationForm {
    pub(super) node: Option<RefChoice>,
    pub(super) target_node: Option<ModTargetNode>,
    pub(super) target: Option<ParamAddress>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct BounceRecordForm {
    pub(super) bounce_action: BounceActionChoice,
    pub(super) scope_kind: BounceScopeKind,
    pub(super) lane: Option<Id>,
    pub(super) node: Option<Id>,
    pub(super) range: String,
    pub(super) target_kind: BounceTargetKind,
    pub(super) zone_instrument: Option<Id>,
    pub(super) zone_index: usize,
    pub(super) zone_midi: String,
    pub(super) create_lane: bool,
    pub(super) record_action: RecordActionChoice,
    pub(super) record_mode: crate::recording::RecordingMode,
    pub(super) record_bars: String,
}

/// Exclusive domain sub-form owned by a [`WorkflowDraft`], making cross-workflow
/// form state unrepresentable by construction.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum WorkflowForm {
    Rename,
    Sound(Box<SoundForm>),
    PlacementOnly(PlacementForm),
    PlacedSound {
        placement: PlacementForm,
        sound: Box<SoundForm>,
    },
    Section(SectionForm),
    Mixer(MixerForm),
    Modulation(ModulationForm),
    Capture(BounceRecordForm),
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkflowDraft {
    pub(super) kind: WorkflowKind,
    pub(super) field: DraftField,
    pub(super) context: WorkflowContext,
    pub(super) name: String,
    pub(super) form: WorkflowForm,
    pub(super) input: FormInputState,
}

/// True when `lane_id`'s instrument routes into `target` directly or through a Group bus chain.
fn lane_routes_to_channel(project: &Project, lane_id: Id, target: ChannelRef) -> bool {
    let ChannelRef::Channel(target_id) = target else {
        return false;
    };
    let Some(mut ch_id) = project
        .lane(lane_id)
        .and_then(|l| project.instrument(l.instrument))
        .map(|i| i.channel)
    else {
        return false;
    };
    for _ in 0..=project.mixer.channels.len() {
        if ch_id == target_id {
            return true;
        }
        match project.channel(ch_id).map(|c| c.output) {
            Some(ChannelRef::Channel(next)) => ch_id = next,
            _ => break,
        }
    }
    false
}

fn format_tempo_input(bpm: f64) -> String {
    if (bpm - bpm.round()).abs() < 0.05 {
        format!("{:.0}", bpm.round())
    } else {
        format!("{bpm:.1}")
    }
}

impl WorkflowDraft {
    pub fn new(
        kind: WorkflowKind,
        project: &Project,
        context: WorkflowContext,
        presets: &PresetCatalog,
    ) -> Self {
        let horizon = project.arrangement_steps().max(1) as u32;
        let start = context.arrange_step.min(horizon - 1);
        let default_mixer_ch = context
            .mixer_channel
            .filter(|ch| match ch {
                ChannelRef::Master => true,
                ChannelRef::Channel(id) => project.channel(*id).is_some(),
            })
            .or_else(|| context.channel.map(ChannelRef::Channel))
            .unwrap_or(ChannelRef::Master);

        let name = match kind {
            WorkflowKind::Instrument => unique_name(
                "Instrument",
                project.instruments.iter().map(|i| i.name.as_str()),
                120,
            ),
            WorkflowKind::Lane | WorkflowKind::PlacedLane | WorkflowKind::Place => {
                unique_name("Lane", project.lanes.iter().map(|l| l.name.as_str()), 120)
            }
            WorkflowKind::RenameLane(id) => project
                .lane(id)
                .map_or_else(|| "Lane".into(), |l| l.name.clone()),
            WorkflowKind::AddLaunchable(_) | WorkflowKind::EditLaunchable { .. } => String::new(),
            WorkflowKind::FreezeNode(id) => {
                let base = project
                    .node(id)
                    .map_or_else(|| "Node".to_string(), |n| n.display_name());
                unique_name(
                    &format!("{base} frozen"),
                    project.nodes.iter().filter_map(|n| n.name_str()),
                    120,
                )
            }
            WorkflowKind::Section => unique_name(
                "Section",
                project.sections.iter().map(|s| s.name.as_str()),
                120,
            ),
            WorkflowKind::EditSection(id) => project
                .sections
                .iter()
                .find(|s| s.id == id)
                .map_or_else(|| "Section".into(), |s| s.name.clone()),
            WorkflowKind::Channel => unique_name(
                "Audio",
                project.mixer.channels.iter().map(|c| c.name.as_str()),
                80,
            ),
            WorkflowKind::RenameInstrument(id) => project
                .instrument(id)
                .map_or_else(|| "Instrument".into(), |i| i.name.clone()),
            WorkflowKind::RenameChannel(id) => project
                .channel(id)
                .map_or_else(|| "Channel".into(), |c| c.name.clone()),
            WorkflowKind::RenameEffect(id) => project
                .device(id)
                .map_or_else(|| "Effect".into(), |(_, d)| d.name.clone()),
            WorkflowKind::RenameMacro(index) => project
                .macro_control(index)
                .map_or_else(|| MacroControl::default_name(index), |m| m.name.clone()),
            WorkflowKind::Effect | WorkflowKind::MoveEffect(_) | WorkflowKind::Send => {
                String::new()
            }
            WorkflowKind::Duck => {
                unique_name("Duck", project.ducks.iter().map(|d| d.name.as_str()), 80)
            }
            WorkflowKind::EditDuck(id) => project
                .ducks
                .iter()
                .find(|d| d.id == id)
                .map_or_else(|| "Duck".into(), |d| d.name.clone()),
            WorkflowKind::Modulation => unique_name(
                "Mod",
                project.modulations.iter().map(|m| m.name.as_str()),
                120,
            ),
            WorkflowKind::EditModulation(id) => project
                .modulations
                .iter()
                .find(|m| m.id == id)
                .map_or_else(|| "Mod".into(), |m| m.name.clone()),
            WorkflowKind::ZoneImportFolder(_) | WorkflowKind::Bounce | WorkflowKind::Record => {
                String::new()
            }
            WorkflowKind::SavePreset(id) => project
                .instrument(id)
                .map_or_else(|| "Preset".into(), |i| i.name.clone()),
        };

        let bar_map = project.bar_map();
        let snap_bar = |step: u32| (bar_map.snap_bar_down(u64::from(step)) as u32).min(horizon - 1);
        let bar_len_at = |step: u32| bar_map.bar_at_step(u64::from(step)).length_steps;
        let (init_start, init_duration) = match kind {
            WorkflowKind::EditSection(id) => {
                let fallback_bar = bar_len_at(start);
                project
                    .section(id)
                    .map_or((start, fallback_bar.min(horizon - start)), |section| {
                        (
                            super::plan::edited_instance(project, id, start)
                                .map_or(start, |instance| instance.start_step),
                            section.length_steps,
                        )
                    })
            }
            WorkflowKind::Section => {
                let bar_start = snap_bar(start);
                let remaining = horizon - bar_start;
                let one_bar = bar_len_at(bar_start);
                let four_bars = one_bar.saturating_mul(4);
                (
                    bar_start,
                    four_bars.min(remaining).max(one_bar.min(remaining)).max(1),
                )
            }
            WorkflowKind::PlacedLane => {
                let bar_start = snap_bar(start);
                (bar_start, horizon - bar_start)
            }
            _ => {
                let one_bar = bar_len_at(start);
                (start, one_bar.min(horizon - start))
            }
        };

        let (
            init_section_key,
            init_section_key_custom,
            init_section_harmony,
            init_section_tempo,
            init_section_feel,
            init_section_time_signature,
        ) = match kind {
            WorkflowKind::EditSection(id) => project.section(id).map_or_else(
                || {
                    (
                        String::new(),
                        None,
                        None,
                        String::new(),
                        String::new(),
                        String::new(),
                    )
                },
                |s| {
                    let (key_str, custom) = match &s.conductor.key {
                        Some(k) => (
                            format!("{} {}", note_name(k.root_midi), scale_label(&k.scale)),
                            scale_spec(&k.scale).is_none().then(|| k.scale.clone()),
                        ),
                        None => (String::new(), None),
                    };
                    let tempo_str = s
                        .conductor
                        .tempo
                        .map(format_tempo_input)
                        .unwrap_or_default();
                    let feel_str = s
                        .conductor
                        .feel
                        .map(|f| format!("{:.0}%", f * 100.0))
                        .unwrap_or_default();
                    let meter_str = s
                        .conductor
                        .time_signature
                        .map(|ts| ts.label())
                        .unwrap_or_default();
                    (
                        key_str,
                        custom,
                        s.conductor.harmony,
                        tempo_str,
                        feel_str,
                        meter_str,
                    )
                },
            ),
            _ => (
                String::new(),
                None,
                None,
                String::new(),
                String::new(),
                String::new(),
            ),
        };

        let (init_fx_ch, init_fx_slot) = match kind {
            WorkflowKind::MoveEffect(dev_id) => {
                if let Some((owner, _)) = project.device(dev_id) {
                    let inserts = match owner {
                        ChannelRef::Master => &project.mixer.master.inserts,
                        ChannelRef::Channel(id) => project
                            .channel(id)
                            .map_or(&[][..], |c| c.inserts.as_slice()),
                    };
                    let slot = inserts
                        .iter()
                        .position(|d| d.id == dev_id)
                        .map_or(1, |i| i + 1);
                    (owner, slot.to_string())
                } else {
                    (default_mixer_ch, "1".into())
                }
            }
            _ => (default_mixer_ch, "1".into()),
        };

        let init_send_source = match default_mixer_ch {
            ChannelRef::Channel(id)
                if project
                    .channel(id)
                    .is_some_and(|c| c.kind != ChannelKind::Return) =>
            {
                Some(id)
            }
            _ => project
                .mixer
                .channels
                .iter()
                .find(|c| c.kind != ChannelKind::Return)
                .map(|c| c.id),
        };
        let init_send_target = context
            .send_target
            .filter(|&id| {
                project
                    .channel(id)
                    .is_some_and(|c| c.kind == ChannelKind::Return)
            })
            .map(RefChoice::Existing)
            .or_else(|| {
                project
                    .mixer
                    .channels
                    .iter()
                    .find(|c| c.kind == ChannelKind::Return)
                    .map(|c| RefChoice::Existing(c.id))
            })
            .or(Some(RefChoice::New));
        let init_send_amount = match (init_send_source, init_send_target) {
            (Some(src), Some(RefChoice::Existing(ret))) => project
                .channel(src)
                .and_then(|c| c.sends.iter().find(|s| s.target == ret))
                .map_or_else(|| "30%".into(), |s| format!("{:.0}%", s.amount * 100.0)),
            _ => "30%".into(),
        };

        let (init_mod_node_ref, init_mod_target_node, init_mod_target) = match kind {
            WorkflowKind::EditModulation(id) => project
                .modulations
                .iter()
                .find(|m| m.id == id)
                .map_or((None, None, None), |m| {
                    (
                        Some(RefChoice::Existing(m.node)),
                        Some(ModTargetNode::from_address(m.target)),
                        Some(m.target),
                    )
                }),
            _ => {
                let curve = context
                    .node
                    .filter(|&id| {
                        project.node_type(id).ok() == Some(NodeType::Values(ValueUnit::Normalized))
                    })
                    .or_else(|| {
                        project
                            .nodes
                            .iter()
                            .find(|n| {
                                project.node_type(n.id).ok()
                                    == Some(NodeType::Values(ValueUnit::Normalized))
                            })
                            .map(|n| n.id)
                    })
                    .map(RefChoice::Existing)
                    .or(Some(RefChoice::New));
                let (node, target) = if let Some(t) = context.mod_target {
                    (Some(ModTargetNode::from_address(t)), Some(t))
                } else {
                    let node = context
                        .effect
                        .filter(|&id| project.device(id).is_some())
                        .map(ModTargetNode::Effect)
                        .or_else(|| {
                            context
                                .macro_slot
                                .filter(|&idx| usize::from(idx) < MAX_PROJECT_MACROS)
                                .map(ModTargetNode::Macro)
                        })
                        .or_else(|| {
                            context
                                .mixer_channel
                                .filter(|ch| match ch {
                                    ChannelRef::Master => true,
                                    ChannelRef::Channel(id) => project.channel(*id).is_some(),
                                })
                                .map(ModTargetNode::Channel)
                        })
                        .or_else(|| {
                            context
                                .instrument
                                .filter(|&id| project.instrument(id).is_some())
                                .map(ModTargetNode::Instrument)
                        })
                        .or_else(|| {
                            context
                                .node
                                .filter(|&id| {
                                    project
                                        .node(id)
                                        .is_some_and(|n| !n.body.supported_params().is_empty())
                                })
                                .map(ModTargetNode::Node)
                        })
                        .or_else(|| {
                            context
                                .lane
                                .filter(|&id| project.lane(id).is_some())
                                .map(ModTargetNode::Lane)
                        })
                        .or_else(|| {
                            project
                                .instruments
                                .first()
                                .map(|i| ModTargetNode::Instrument(i.id))
                        })
                        .or(Some(ModTargetNode::Channel(ChannelRef::Master)));
                    let target = match node {
                        Some(ModTargetNode::Macro(index)) => Some(ParamAddress::Macro { index }),
                        _ => None,
                    };
                    (node, target)
                };
                (curve, node, target)
            }
        };

        let (init_duck_src, init_duck_target, init_duck_depth, init_duck_rec) = match kind {
            WorkflowKind::EditDuck(id) => project.ducks.iter().find(|d| d.id == id).map_or_else(
                || {
                    (
                        context.lane.or_else(|| project.lanes.first().map(|l| l.id)),
                        default_mixer_ch,
                        "50%".into(),
                        "160ms".into(),
                    )
                },
                |d| {
                    (
                        Some(d.source_lane),
                        d.target,
                        format!("{:.0}%", d.depth * 100.0),
                        format!("{:.0}ms", d.recovery_ms),
                    )
                },
            ),
            _ => {
                let target = default_mixer_ch;
                let source = context
                    .lane
                    .filter(|&id| {
                        project.lane(id).is_some() && !lane_routes_to_channel(project, id, target)
                    })
                    .or_else(|| {
                        project
                            .lanes
                            .iter()
                            .find(|l| !lane_routes_to_channel(project, l.id, target))
                            .map(|l| l.id)
                    })
                    .or_else(|| context.lane.filter(|&id| project.lane(id).is_some()))
                    .or_else(|| project.lanes.first().map(|l| l.id));
                (source, target, "50%".into(), "160ms".into())
            }
        };

        let initial_field = match kind {
            WorkflowKind::Place | WorkflowKind::AddLaunchable(_) => DraftField::Node,
            WorkflowKind::EditLaunchable { .. } => DraftField::Phase,
            WorkflowKind::Channel => DraftField::ChannelKind,
            WorkflowKind::Effect => DraftField::EffectKind,
            WorkflowKind::MoveEffect(_) => DraftField::EffectChannel,
            WorkflowKind::Send => DraftField::SendSource,
            WorkflowKind::Modulation | WorkflowKind::EditModulation(_) => DraftField::ModNode,
            WorkflowKind::ZoneImportFolder(_) => DraftField::SampleFolder,
            WorkflowKind::Bounce => DraftField::BounceAction,
            WorkflowKind::Record => DraftField::RecordAction,
            _ => DraftField::Name,
        };
        let init_preset_category = match kind {
            WorkflowKind::SavePreset(id) => project
                .instrument(id)
                .map(|i| crate::App::default_preset_category(&i.rack))
                .unwrap_or("Synth"),
            _ => "Synth",
        };
        let default_bounce_lane = context
            .lane
            .filter(|&id| project.lane(id).is_some())
            .or_else(|| project.lanes.first().map(|l| l.id));
        let default_bounce_node = context
            .node
            .filter(|&id| project.node_type(id).ok() == Some(NodeType::Notes))
            .or_else(|| {
                project
                    .nodes
                    .iter()
                    .find(|n| project.node_type(n.id).ok() == Some(NodeType::Notes))
                    .map(|n| n.id)
            });
        let default_bounce_inst = context
            .instrument
            .filter(|&id| project.instrument(id).is_some())
            .or_else(|| project.instruments.first().map(|i| i.id));

        let (init_phase, init_offset) = match kind {
            WorkflowKind::EditLaunchable { lane, node } => project
                .lane(lane)
                .and_then(|l| l.launch.iter().find(|e| e.node == node))
                .map_or((PhaseMode::Song, "0".into()), |e| {
                    (e.phase, e.offset_steps.to_string())
                }),
            _ => (PhaseMode::Song, "0".into()),
        };

        let init_meter = match kind {
            WorkflowKind::EditSection(id) => project
                .section(id)
                .and_then(|s| s.conductor.time_signature)
                .unwrap_or_else(|| project.time_signature_at(u64::from(init_start))),
            _ => project.time_signature_at(u64::from(init_start)),
        };
        let init_node_length = match kind {
            WorkflowKind::FreezeNode(id) => project
                .node_period(id)
                .unwrap_or_else(|_| init_meter.steps_per_bar() as u64)
                .clamp(1, cadence_core::material::MAX_LITERAL_STEPS as u64)
                .to_string(),
            _ => init_meter.steps_per_bar().to_string(),
        };

        let init_start_str = match kind {
            WorkflowKind::FreezeNode(_) => format_start_in(0, &bar_map),
            _ => format_start_in(init_start, &bar_map),
        };
        let init_duration_str = format_duration_in(init_duration, init_meter);

        let build_sound_form = || SoundForm {
            instrument: if kind == WorkflowKind::PlacedLane {
                Some(RefChoice::New)
            } else {
                context
                    .instrument
                    .filter(|&id| project.instrument(id).is_some())
                    .map(RefChoice::Existing)
                    .or(Some(RefChoice::New))
            },
            instrument_name: String::new(),
            channel: if kind == WorkflowKind::PlacedLane {
                Some(RefChoice::New)
            } else {
                context
                    .channel
                    .filter(|&id| {
                        project
                            .channel(id)
                            .is_some_and(|c| c.kind == ChannelKind::Audio)
                    })
                    .map(RefChoice::Existing)
                    .or(Some(RefChoice::New))
            },
            channel_name: String::new(),
            rack_template: RackTemplate::Synth,
            preset: None,
            sampler_source: SamplerSourceChoice::Blank,
            kit_source: KitSourceChoice::Blank,
            rack_presets: presets
                .entries()
                .iter()
                .map(|e| PresetChoiceItem {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    category: e.category.clone(),
                    is_kit: e.is_kit(),
                })
                .collect(),
            sample: None,
            sample_folder: String::new(),
            preset_category: init_preset_category,
        };
        let build_placement_form = |start_str: String, dur_str: String| PlacementForm {
            node: if matches!(
                kind,
                WorkflowKind::PlacedLane | WorkflowKind::AddLaunchable(_)
            ) {
                Some(RefChoice::New)
            } else {
                context
                    .node
                    .filter(|&id| project.node_type(id).ok() == Some(NodeType::Notes))
                    .map(RefChoice::Existing)
            },
            node_length: init_node_length.clone(),
            lane: if kind == WorkflowKind::PlacedLane {
                Some(RefChoice::New)
            } else {
                context
                    .lane
                    .filter(|&id| project.lane(id).is_some())
                    .map(RefChoice::Existing)
            },
            lane_name: String::new(),
            voice_transpose: "0".into(),
            voice_dynamics: "100%".into(),
            start: start_str,
            duration: dur_str,
            phase: init_phase,
            offset: init_offset.clone(),
        };

        let form = match kind {
            WorkflowKind::RenameInstrument(_)
            | WorkflowKind::RenameLane(_)
            | WorkflowKind::RenameChannel(_)
            | WorkflowKind::RenameEffect(_)
            | WorkflowKind::RenameMacro(_) => WorkflowForm::Rename,
            WorkflowKind::Instrument
            | WorkflowKind::ZoneImportFolder(_)
            | WorkflowKind::SavePreset(_) => WorkflowForm::Sound(Box::new(build_sound_form())),
            WorkflowKind::AddLaunchable(_)
            | WorkflowKind::EditLaunchable { .. }
            | WorkflowKind::FreezeNode(_) => {
                WorkflowForm::PlacementOnly(build_placement_form(init_start_str, init_duration_str))
            }
            WorkflowKind::Lane | WorkflowKind::Place | WorkflowKind::PlacedLane => {
                WorkflowForm::PlacedSound {
                    placement: build_placement_form(init_start_str, init_duration_str),
                    sound: Box::new(build_sound_form()),
                }
            }
            WorkflowKind::Section | WorkflowKind::EditSection(_) => {
                WorkflowForm::Section(SectionForm {
                    start: init_start_str,
                    duration: init_duration_str,
                    key: init_section_key,
                    key_custom_scale: init_section_key_custom,
                    harmony: init_section_harmony,
                    tempo: init_section_tempo,
                    feel: init_section_feel,
                    time_signature: init_section_time_signature,
                })
            }
            WorkflowKind::Channel
            | WorkflowKind::Effect
            | WorkflowKind::MoveEffect(_)
            | WorkflowKind::Send
            | WorkflowKind::Duck
            | WorkflowKind::EditDuck(_) => WorkflowForm::Mixer(MixerForm {
                channel_kind: ChannelKind::Audio,
                channel_output: ChannelRef::Master,
                effect_kind: "eq",
                effect_channel: init_fx_ch,
                effect_slot: init_fx_slot,
                send_source: init_send_source,
                send_target: init_send_target,
                send_channel_name: String::new(),
                send_amount: init_send_amount,
                duck_source: init_duck_src,
                duck_target: init_duck_target,
                duck_depth: init_duck_depth,
                duck_recovery: init_duck_rec,
            }),
            WorkflowKind::Modulation | WorkflowKind::EditModulation(_) => {
                WorkflowForm::Modulation(ModulationForm {
                    node: init_mod_node_ref,
                    target_node: init_mod_target_node,
                    target: init_mod_target,
                })
            }
            WorkflowKind::Bounce | WorkflowKind::Record => {
                WorkflowForm::Capture(BounceRecordForm {
                    bounce_action: BounceActionChoice::BounceNow,
                    scope_kind: if default_bounce_lane.is_some() {
                        BounceScopeKind::Lane
                    } else if default_bounce_node.is_some() {
                        BounceScopeKind::Node
                    } else {
                        BounceScopeKind::Range
                    },
                    lane: default_bounce_lane,
                    node: default_bounce_node,
                    range: format!("1..{}", project.bars.max(1)),
                    target_kind: BounceTargetKind::NewSampler,
                    zone_instrument: default_bounce_inst,
                    zone_index: 0,
                    zone_midi: "C4".into(),
                    create_lane: false,
                    record_action: RecordActionChoice::RecordNow,
                    record_mode: crate::recording::RecordingMode::Quantized,
                    record_bars: String::new(),
                })
            }
        };

        let mut draft = Self {
            kind,
            field: initial_field,
            context,
            name,
            form,
            input: FormInputState {
                query: String::new(),
                searching: false,
                replace_on_type: true,
                name_edited: matches!(
                    kind,
                    WorkflowKind::RenameInstrument(_)
                        | WorkflowKind::RenameLane(_)
                        | WorkflowKind::RenameChannel(_)
                        | WorkflowKind::RenameEffect(_)
                        | WorkflowKind::RenameMacro(_)
                        | WorkflowKind::EditSection(_)
                        | WorkflowKind::EditDuck(_)
                        | WorkflowKind::EditModulation(_)
                        | WorkflowKind::FreezeNode(_)
                ),
                duration_edited: matches!(kind, WorkflowKind::EditSection(_)),
                slot_edited: false,
                error: None,
            },
        };
        // A complete empty-workspace journey must not require leaving a picker.
        draft.ensure_initial_references(project);
        if kind == WorkflowKind::Modulation && !draft.input.name_edited {
            draft.name = draft.default_modulation_name(project);
        }
        draft.enter(project, draft.field);
        draft
    }

    fn ensure_initial_references(&mut self, project: &Project) {
        let initial_fields: &[DraftField] = match &self.form {
            WorkflowForm::Rename => &[],
            WorkflowForm::Sound(_) => &[DraftField::Instrument, DraftField::Channel],
            WorkflowForm::PlacementOnly(_) => &[DraftField::Node],
            WorkflowForm::PlacedSound { .. } => &[
                DraftField::Node,
                DraftField::Instrument,
                DraftField::Channel,
                DraftField::Lane,
            ],
            WorkflowForm::Section(_) => &[DraftField::SectionHarmony],
            WorkflowForm::Mixer(_) => &[
                DraftField::ChannelOutput,
                DraftField::EffectChannel,
                DraftField::SendSource,
                DraftField::SendTarget,
                DraftField::DuckSource,
                DraftField::DuckTarget,
            ],
            WorkflowForm::Modulation(_) => &[
                DraftField::ModNode,
                DraftField::ModTarget,
                DraftField::ModParam,
            ],
            WorkflowForm::Capture(_) => &[
                DraftField::BounceLane,
                DraftField::BounceNode,
                DraftField::BounceZoneInstrument,
            ],
        };
        for &field in initial_fields {
            self.ensure_reference(project, field);
        }
    }

    pub(super) fn sound(&self) -> Option<&SoundForm> {
        match &self.form {
            WorkflowForm::Sound(s) | WorkflowForm::PlacedSound { sound: s, .. } => Some(s),
            _ => None,
        }
    }

    pub(super) fn sound_mut(&mut self) -> Option<&mut SoundForm> {
        match &mut self.form {
            WorkflowForm::Sound(s) | WorkflowForm::PlacedSound { sound: s, .. } => Some(s),
            _ => None,
        }
    }

    pub(super) fn placement(&self) -> Option<&PlacementForm> {
        match &self.form {
            WorkflowForm::PlacementOnly(p) | WorkflowForm::PlacedSound { placement: p, .. } => {
                Some(p)
            }
            _ => None,
        }
    }

    pub(super) fn placement_mut(&mut self) -> Option<&mut PlacementForm> {
        match &mut self.form {
            WorkflowForm::PlacementOnly(p) | WorkflowForm::PlacedSound { placement: p, .. } => {
                Some(p)
            }
            _ => None,
        }
    }

    pub(super) fn section(&self) -> Option<&SectionForm> {
        match &self.form {
            WorkflowForm::Section(s) => Some(s),
            _ => None,
        }
    }

    pub(super) fn section_mut(&mut self) -> Option<&mut SectionForm> {
        match &mut self.form {
            WorkflowForm::Section(s) => Some(s),
            _ => None,
        }
    }

    pub(super) fn mixer(&self) -> Option<&MixerForm> {
        match &self.form {
            WorkflowForm::Mixer(m) => Some(m),
            _ => None,
        }
    }

    pub(super) fn mixer_mut(&mut self) -> Option<&mut MixerForm> {
        match &mut self.form {
            WorkflowForm::Mixer(m) => Some(m),
            _ => None,
        }
    }

    pub(super) fn modulation(&self) -> Option<&ModulationForm> {
        match &self.form {
            WorkflowForm::Modulation(m) => Some(m),
            _ => None,
        }
    }

    pub(super) fn modulation_mut(&mut self) -> Option<&mut ModulationForm> {
        match &mut self.form {
            WorkflowForm::Modulation(m) => Some(m),
            _ => None,
        }
    }

    pub(super) fn capture(&self) -> Option<&BounceRecordForm> {
        match &self.form {
            WorkflowForm::Capture(c) => Some(c),
            _ => None,
        }
    }

    pub(super) fn capture_mut(&mut self) -> Option<&mut BounceRecordForm> {
        match &mut self.form {
            WorkflowForm::Capture(c) => Some(c),
            _ => None,
        }
    }

    pub(super) fn start_text(&self) -> Option<&str> {
        match &self.form {
            WorkflowForm::PlacementOnly(p) | WorkflowForm::PlacedSound { placement: p, .. } => {
                Some(&p.start)
            }
            WorkflowForm::Section(s) => Some(&s.start),
            _ => None,
        }
    }

    pub(super) fn duration_text(&self) -> Option<&str> {
        match &self.form {
            WorkflowForm::PlacementOnly(p) | WorkflowForm::PlacedSound { placement: p, .. } => {
                Some(&p.duration)
            }
            WorkflowForm::Section(s) => Some(&s.duration),
            _ => None,
        }
    }

    pub(super) fn channel_name_text(&self) -> Option<&str> {
        match &self.form {
            WorkflowForm::Sound(s) | WorkflowForm::PlacedSound { sound: s, .. } => {
                Some(&s.channel_name)
            }
            WorkflowForm::Mixer(m) => Some(&m.send_channel_name),
            _ => None,
        }
    }

    pub fn instrument_with_sample(
        project: &Project,
        context: WorkflowContext,
        path: String,
        label: String,
        presets: &PresetCatalog,
    ) -> Self {
        let mut draft = Self::new(WorkflowKind::Instrument, project, context, presets);
        if let Some(sound) = draft.sound_mut() {
            sound.rack_template = RackTemplate::Sampler;
            sound.sampler_source = SamplerSourceChoice::SelectedSample;
            sound.sample = Some((path, label.clone()));
        }
        draft.name = unique_name(
            &label,
            project.instruments.iter().map(|i| i.name.as_str()),
            120,
        );
        draft.input.replace_on_type = true;
        draft
    }

    pub fn bounce(
        project: &Project,
        context: WorkflowContext,
        scope: crate::bounce::BounceScope,
        target: crate::bounce::BounceTarget,
        presets: &PresetCatalog,
    ) -> Self {
        let mut draft = Self::new(WorkflowKind::Bounce, project, context, presets);
        if let Some(capture) = draft.capture_mut() {
            match scope {
                crate::bounce::BounceScope::Lane(id) => {
                    capture.scope_kind = BounceScopeKind::Lane;
                    capture.lane = Some(id);
                }
                crate::bounce::BounceScope::Node(id) => {
                    capture.scope_kind = BounceScopeKind::Node;
                    capture.node = Some(id);
                }
                crate::bounce::BounceScope::Range { start_bar, end_bar } => {
                    capture.scope_kind = BounceScopeKind::Range;
                    capture.range = format!("{start_bar}..{end_bar}");
                }
            }
            capture.bounce_action = BounceActionChoice::BounceNow;
        }
        draft.apply_bounce_target(target);
        draft.enter(project, DraftField::BounceAction);
        draft
    }

    pub fn record(
        project: &Project,
        context: WorkflowContext,
        mode: crate::recording::RecordingMode,
        bars: Option<usize>,
        target: crate::bounce::BounceTarget,
        presets: &PresetCatalog,
    ) -> Self {
        let mut draft = Self::new(WorkflowKind::Record, project, context, presets);
        if let Some(capture) = draft.capture_mut() {
            capture.record_mode = mode;
            capture.record_bars = bars.map_or_else(String::new, |b| b.to_string());
            capture.create_lane = matches!(target, crate::bounce::BounceTarget::NewSampler)
                && mode != crate::recording::RecordingMode::Free;
            capture.record_action = RecordActionChoice::RecordNow;
        }
        draft.apply_bounce_target(target);
        draft.enter(project, DraftField::RecordAction);
        draft
    }

    fn apply_bounce_target(&mut self, target: crate::bounce::BounceTarget) {
        match target {
            crate::bounce::BounceTarget::NewSampler => {
                if let Some(capture) = self.capture_mut() {
                    capture.target_kind = BounceTargetKind::NewSampler;
                }
            }
            crate::bounce::BounceTarget::RackZone {
                instrument,
                zone_index,
                midi,
                zone_name,
            } => {
                if let Some(capture) = self.capture_mut() {
                    capture.zone_instrument = Some(instrument);
                    if let Some(zi) = zone_index {
                        capture.target_kind = BounceTargetKind::ReplaceZone;
                        capture.zone_index = zi;
                    } else {
                        capture.target_kind = BounceTargetKind::NewZoneMidi;
                        if let Some(m) = midi {
                            capture.zone_midi = note_name(m);
                        }
                    }
                }
                if let Some(zn) = zone_name {
                    self.name = zn;
                }
            }
        }
    }

    pub fn kind(&self) -> WorkflowKind {
        self.kind
    }

    pub fn active_field(&self) -> DraftField {
        self.field
    }

    pub fn set_sample_folder(&mut self, folder: String) {
        if let Some(sound) = self.sound_mut() {
            sound.sample_folder = folder;
        }
        self.input.replace_on_type = false;
        self.input.error = None;
    }

    pub fn set_error(&mut self, error: String) {
        self.input.error = Some(error);
    }

    pub fn selected_sample(&self) -> Option<(&str, &str)> {
        self.sound()?
            .sample
            .as_ref()
            .map(|(path, label)| (path.as_str(), label.as_str()))
    }

    pub fn sample_target_label(&self, project: &Project) -> String {
        format!("{} · staged Sampler", self.instrument_name(project))
    }

    pub fn set_sample(
        &mut self,
        project: &Project,
        path: String,
        label: String,
    ) -> WorkflowOutcome {
        if path.trim().is_empty() {
            self.input.error = Some("Choose a sample file".into());
            return WorkflowOutcome::Continue;
        }
        if let Some(sound) = self.sound_mut() {
            sound.sample = Some((path, label.clone()));
            sound.rack_template = RackTemplate::Sampler;
            sound.sampler_source = SamplerSourceChoice::SelectedSample;
        }
        self.input.error = None;
        if self.kind == WorkflowKind::Instrument && !self.input.name_edited {
            self.name = unique_name(
                &label,
                project.instruments.iter().map(|i| i.name.as_str()),
                120,
            );
        }
        if self.field == DraftField::Sample {
            self.advance(project)
        } else {
            WorkflowOutcome::Continue
        }
    }

    pub fn handle_key(&mut self, project: &Project, key: KeyEvent) -> WorkflowOutcome {
        if key.kind == KeyEventKind::Release {
            return WorkflowOutcome::Continue;
        }
        if key.code == KeyCode::Esc {
            if self.input.searching || (is_picker(self.field) && !self.input.query.is_empty()) {
                self.input.clear_search();
                self.ensure_reference(project, self.field);
                return WorkflowOutcome::Continue;
            }
            return WorkflowOutcome::Cancel;
        }
        if key.kind == KeyEventKind::Repeat && matches!(key.code, KeyCode::Enter | KeyCode::BackTab)
        {
            return WorkflowOutcome::Continue;
        }
        if key.code == KeyCode::BackTab {
            self.previous(project);
            return WorkflowOutcome::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Enter => return self.commit_defaults(project),
                KeyCode::Char('f') if self.field == DraftField::SampleFolder => {
                    return WorkflowOutcome::BrowseFolder;
                }
                KeyCode::Char('u') => {
                    let field = self.field;
                    if is_picker(field) {
                        self.input.begin_search();
                        self.ensure_reference(project, field);
                    } else if let Some((text, input)) = self.text_and_input_mut() {
                        input.clear_text(text, is_name(field));
                    }
                }
                _ => {}
            }
            return WorkflowOutcome::Continue;
        }
        if key.modifiers.contains(KeyModifiers::ALT) {
            return WorkflowOutcome::Continue;
        }
        if is_picker(self.field) {
            if self.input.searching {
                match key.code {
                    KeyCode::Enter | KeyCode::Tab => {
                        self.input.searching = false;
                        return WorkflowOutcome::Continue;
                    }
                    KeyCode::Char(c)
                        if !c.is_control() && self.input.query.chars().count() < 120 =>
                    {
                        self.input.query.push(c)
                    }
                    KeyCode::Backspace => {
                        self.input.query.pop();
                    }
                    KeyCode::Up => {
                        self.move_choice(project, -1);
                        return WorkflowOutcome::Continue;
                    }
                    KeyCode::Down => {
                        self.move_choice(project, 1);
                        return WorkflowOutcome::Continue;
                    }
                    _ => return WorkflowOutcome::Continue,
                }
                self.ensure_reference(project, self.field);
                self.input.error = None;
                return WorkflowOutcome::Continue;
            }
            match key.code {
                KeyCode::Char('/') => {
                    self.input.begin_search();
                }
                KeyCode::Down => self.move_choice(project, 1),
                KeyCode::Up => self.move_choice(project, -1),
                KeyCode::Char('A') if self.field == DraftField::Preset => {
                    return WorkflowOutcome::AuditionPreset(
                        self.sound().and_then(|s| s.preset.clone()),
                    )
                }
                KeyCode::Enter => return self.advance(project),
                KeyCode::Backspace => self.previous(project),
                KeyCode::Char(c) if key.kind != KeyEventKind::Repeat => {
                    let choices = self.choices(project, self.field);
                    if let Some(choice) = choices
                        .iter()
                        .find(|p| p.view.key == Some(c.to_ascii_lowercase()))
                    {
                        self.set_choice(project, self.field, choice.choice.clone());
                        self.input.error = None;
                        if matches!(
                            choice.choice,
                            Choice::SamplerSource(SamplerSourceChoice::Browse)
                        ) {
                            return WorkflowOutcome::ChooseSample;
                        }
                        return self.advance(project);
                    }
                }
                _ => {}
            }
            return WorkflowOutcome::Continue;
        }
        match key.code {
            KeyCode::Enter => self.advance(project),
            KeyCode::Backspace => {
                let field = self.field;
                if let Some((text, input)) = self.text_and_input_mut() {
                    input.backspace_text(text, is_name(field));
                }
                WorkflowOutcome::Continue
            }
            KeyCode::Char(c) if !c.is_control() => {
                let field = self.field;
                let max = if field == DraftField::SampleFolder {
                    512
                } else if is_name(field) {
                    120
                } else {
                    48
                };
                if let Some((text, input)) = self.text_and_input_mut() {
                    input.push_text_char(text, c, max);
                    if field == DraftField::Name {
                        input.name_edited = true;
                    }
                    if field == DraftField::Duration {
                        input.duration_edited = true;
                    }
                    if field == DraftField::EffectSlot {
                        input.slot_edited = true;
                    }
                }
                WorkflowOutcome::Continue
            }
            _ => WorkflowOutcome::Continue,
        }
    }

    pub(super) fn fields(&self) -> Vec<DraftField> {
        use DraftField::*;
        let mut fields = Vec::new();
        match self.kind {
            WorkflowKind::Instrument => {
                fields.push(Name);
                self.instrument_fields(&mut fields);
            }
            WorkflowKind::Lane => {
                fields.push(Name);
                self.lane_voice_and_instrument_fields(&mut fields);
            }
            WorkflowKind::AddLaunchable(_) => {
                fields.push(Node);
                if self.placement().and_then(|p| p.node) == Some(RefChoice::New) {
                    fields.push(NodeLength);
                }
                fields.extend([Phase, Offset]);
            }
            WorkflowKind::EditLaunchable { .. } => fields.extend([Phase, Offset]),
            WorkflowKind::FreezeNode(_) => fields.extend([Name, Start, NodeLength]),
            WorkflowKind::Place => {
                fields.push(Node);
                if self.placement().and_then(|p| p.node) == Some(RefChoice::New) {
                    fields.push(NodeLength);
                }
                fields.push(Lane);
                if self.placement().and_then(|p| p.lane) == Some(RefChoice::New) {
                    fields.push(LaneName);
                    self.lane_voice_and_instrument_fields(&mut fields);
                }
                fields.extend([Start, Duration, Phase, Offset]);
            }
            WorkflowKind::PlacedLane => {
                fields.push(Name);
                fields.push(Node);
                if self.placement().and_then(|p| p.node) == Some(RefChoice::New) {
                    fields.push(NodeLength);
                }
                self.lane_voice_and_instrument_fields(&mut fields);
                fields.extend([Start, Duration, Phase, Offset]);
            }
            WorkflowKind::Section | WorkflowKind::EditSection(_) => {
                fields.extend([
                    Name,
                    Start,
                    Duration,
                    SectionKey,
                    SectionHarmony,
                    SectionTempo,
                    SectionFeel,
                    SectionTimeSignature,
                ]);
            }
            WorkflowKind::Channel => {
                fields.extend([ChannelKind, Name]);
                if self.mixer().map(|m| m.channel_kind)
                    != Some(cadence_core::mixer::ChannelKind::Return)
                {
                    fields.push(ChannelOutput);
                }
            }
            WorkflowKind::RenameInstrument(_)
            | WorkflowKind::RenameChannel(_)
            | WorkflowKind::RenameEffect(_)
            | WorkflowKind::RenameLane(_)
            | WorkflowKind::RenameMacro(_) => {
                fields.push(Name);
            }
            WorkflowKind::Effect => {
                fields.extend([EffectKind, EffectChannel]);
            }
            WorkflowKind::MoveEffect(_) => {
                fields.extend([EffectChannel, EffectSlot]);
            }
            WorkflowKind::Send => {
                fields.extend([SendSource, SendTarget]);
                if self.mixer().and_then(|m| m.send_target) == Some(RefChoice::New) {
                    fields.push(ChannelName);
                }
                fields.push(SendAmount);
            }
            WorkflowKind::Duck | WorkflowKind::EditDuck(_) => {
                fields.extend([Name, DuckSource, DuckTarget, DuckDepth, DuckRecovery]);
            }
            WorkflowKind::Modulation | WorkflowKind::EditModulation(_) => {
                fields.push(ModNode);
                fields.push(ModTarget);
                if !matches!(
                    self.modulation().and_then(|m| m.target_node),
                    Some(ModTargetNode::Macro(_))
                ) {
                    fields.push(ModParam);
                }
                fields.push(Name);
            }
            WorkflowKind::ZoneImportFolder(_) => {
                fields.push(SampleFolder);
            }
            WorkflowKind::SavePreset(_) => {
                fields.extend([Name, PresetCategory]);
            }
            WorkflowKind::Bounce => {
                if let Some(capture) = self.capture() {
                    fields.push(BounceAction);
                    fields.push(BounceScope);
                    match capture.scope_kind {
                        BounceScopeKind::Lane => fields.push(BounceLane),
                        BounceScopeKind::Node => fields.push(BounceNode),
                        BounceScopeKind::Range => fields.push(BounceRange),
                    }
                    fields.push(BounceTarget);
                    match capture.target_kind {
                        BounceTargetKind::NewSampler => {}
                        BounceTargetKind::ReplaceZone => {
                            fields.extend([BounceZoneInstrument, BounceZone]);
                        }
                        BounceTargetKind::NewZoneMidi => {
                            fields.extend([BounceZoneInstrument, BounceZoneMidi]);
                        }
                    }
                    fields.extend([Name, BounceCreateLane]);
                }
            }
            WorkflowKind::Record => {
                if let Some(capture) = self.capture() {
                    fields.push(RecordAction);
                    fields.push(RecordMode);
                    if capture.record_mode != crate::recording::RecordingMode::Free {
                        fields.push(RecordBars);
                    }
                    fields.push(BounceTarget);
                    match capture.target_kind {
                        BounceTargetKind::NewSampler => {}
                        BounceTargetKind::ReplaceZone => {
                            fields.extend([BounceZoneInstrument, BounceZone]);
                        }
                        BounceTargetKind::NewZoneMidi => {
                            fields.extend([BounceZoneInstrument, BounceZoneMidi]);
                        }
                    }
                    fields.extend([Name, BounceCreateLane]);
                }
            }
        }
        fields
    }

    fn lane_voice_and_instrument_fields(&self, fields: &mut Vec<DraftField>) {
        use DraftField::*;
        fields.push(Instrument);
        if self.sound().and_then(|s| s.instrument) == Some(RefChoice::New) {
            fields.push(InstrumentName);
            self.instrument_fields(fields);
        }
        fields.extend([VoiceTranspose, VoiceDynamics]);
    }

    fn instrument_fields(&self, fields: &mut Vec<DraftField>) {
        use DraftField::*;
        let Some(sound) = self.sound() else {
            return;
        };
        fields.push(InstrumentKind);
        match sound.rack_template {
            RackTemplate::Synth | RackTemplate::Modular => fields.push(Preset),
            RackTemplate::Sampler => fields.push(Sample),
            RackTemplate::Kit | RackTemplate::SynthKit => {
                fields.push(KitSource);
                if sound.kit_source == KitSourceChoice::Folder {
                    fields.push(SampleFolder);
                }
            }
        }
        fields.push(Channel);
        if sound.channel == Some(RefChoice::New) {
            fields.push(ChannelName);
        }
    }

    fn enter(&mut self, project: &Project, field: DraftField) {
        self.field = field;
        self.input.reset_on_enter();
        self.ensure_reference(project, field);
        if is_name(field)
            && !matches!(self.kind, WorkflowKind::Bounce | WorkflowKind::Record)
            && self.text().is_some_and(str::is_empty)
        {
            let name = self.name_default(project, field);
            if let Some((text, _)) = self.text_and_input_mut() {
                *text = name;
            }
        }
        self.input.replace_on_type = self.text().is_some_and(|s| !s.is_empty());
    }

    fn previous(&mut self, project: &Project) {
        let fields = self.fields();
        if let Some(index) = fields
            .iter()
            .position(|f| *f == self.field)
            .filter(|i| *i > 0)
        {
            self.enter(project, fields[index - 1]);
        }
    }

    fn commit_defaults(&mut self, project: &Project) -> WorkflowOutcome {
        if is_picker(self.field) && self.input.searching {
            self.input.searching = false;
        }
        for _ in 0..64 {
            let prev_field = self.field;
            let outcome = self.advance(project);
            if !matches!(outcome, WorkflowOutcome::Continue) {
                return outcome;
            }
            if self.input.error.is_some() || self.field == prev_field {
                return WorkflowOutcome::Continue;
            }
        }
        WorkflowOutcome::Continue
    }

    fn advance(&mut self, project: &Project) -> WorkflowOutcome {
        if self.field == DraftField::BounceAction {
            if let Some(bounce_action) = self.capture().map(|c| c.bounce_action) {
                match bounce_action {
                    BounceActionChoice::BounceNow => {
                        return match self.plan(project) {
                            Ok(plan) => WorkflowOutcome::Submit(Box::new(plan)),
                            Err(e) => {
                                self.input.error = Some(e.to_string());
                                WorkflowOutcome::Continue
                            }
                        };
                    }
                    BounceActionChoice::EditScope => {
                        self.enter(project, DraftField::BounceScope);
                        return WorkflowOutcome::Continue;
                    }
                    BounceActionChoice::EditRange => {
                        if let Some(capture) = self.capture_mut() {
                            capture.scope_kind = BounceScopeKind::Range;
                        }
                        self.enter(project, DraftField::BounceRange);
                        return WorkflowOutcome::Continue;
                    }
                    BounceActionChoice::EditTarget => {
                        self.enter(project, DraftField::BounceTarget);
                        return WorkflowOutcome::Continue;
                    }
                    BounceActionChoice::EditName => {
                        self.enter(project, DraftField::Name);
                        return WorkflowOutcome::Continue;
                    }
                    BounceActionChoice::EditCreateLane => {
                        self.enter(project, DraftField::BounceCreateLane);
                        return WorkflowOutcome::Continue;
                    }
                }
            }
        }
        if self.field == DraftField::RecordAction {
            if let Some(record_action) = self.capture().map(|c| c.record_action) {
                match record_action {
                    RecordActionChoice::RecordNow => {
                        return match self.plan(project) {
                            Ok(plan) => WorkflowOutcome::Submit(Box::new(plan)),
                            Err(e) => {
                                self.input.error = Some(e.to_string());
                                WorkflowOutcome::Continue
                            }
                        };
                    }
                    RecordActionChoice::EditMode => {
                        self.enter(project, DraftField::RecordMode);
                        return WorkflowOutcome::Continue;
                    }
                    RecordActionChoice::EditBars => {
                        if let Some(capture) = self.capture_mut() {
                            if capture.record_mode == crate::recording::RecordingMode::Free {
                                capture.record_mode = crate::recording::RecordingMode::Quantized;
                            }
                        }
                        self.enter(project, DraftField::RecordBars);
                        return WorkflowOutcome::Continue;
                    }
                    RecordActionChoice::EditTarget => {
                        self.enter(project, DraftField::BounceTarget);
                        return WorkflowOutcome::Continue;
                    }
                    RecordActionChoice::EditName => {
                        self.enter(project, DraftField::Name);
                        return WorkflowOutcome::Continue;
                    }
                    RecordActionChoice::EditArrange => {
                        self.enter(project, DraftField::BounceCreateLane);
                        return WorkflowOutcome::Continue;
                    }
                }
            }
        }
        if self.field == DraftField::Sample
            && self.sound().map(|s| &s.sampler_source) == Some(&SamplerSourceChoice::Browse)
        {
            return WorkflowOutcome::ChooseSample;
        }
        if let Err(e) = self.validate_field(project, self.field) {
            self.input.error = Some(e.to_string());
            return WorkflowOutcome::Continue;
        }
        if is_name(self.field) {
            let field = self.field;
            if let Some((text, input)) = self.text_and_input_mut() {
                *text = text.trim().into();
                if field == DraftField::Name {
                    input.name_edited = true;
                }
            }
        }
        if self.field == DraftField::Start && !self.input.duration_edited {
            let bar_map = project.bar_map();
            if let Some(start) = self
                .start_text()
                .and_then(|raw| parse_position_in(raw, &bar_map).ok())
            {
                let remaining = (project.arrangement_steps() as u32).saturating_sub(start);
                let meter = self.effective_meter(project, start);
                let one_bar = meter.steps_per_bar() as u32;
                let new_dur = format_duration_in(
                    if self.kind == WorkflowKind::PlacedLane {
                        remaining
                    } else if self.kind == WorkflowKind::Section {
                        (one_bar * 4)
                            .min(remaining)
                            .max(one_bar.min(remaining))
                            .max(1)
                    } else {
                        one_bar.min(remaining)
                    },
                    meter,
                );
                match &mut self.form {
                    WorkflowForm::PlacementOnly(p)
                    | WorkflowForm::PlacedSound { placement: p, .. } => p.duration = new_dur,
                    WorkflowForm::Section(s) => s.duration = new_dur,
                    _ => {}
                }
            }
        }
        if self.field == DraftField::EffectChannel && !self.input.slot_edited {
            if let WorkflowKind::MoveEffect(dev_id) = self.kind {
                if let Some(mixer) = self.mixer_mut() {
                    let owner = project.device(dev_id).map(|(c, _)| c);
                    let count = match mixer.effect_channel {
                        ChannelRef::Master => project.mixer.master.inserts.len(),
                        ChannelRef::Channel(id) => {
                            project.channel(id).map_or(0, |c| c.inserts.len())
                        }
                    };
                    if owner != Some(mixer.effect_channel) {
                        mixer.effect_slot = (count + 1).to_string();
                    }
                }
            }
        }
        if matches!(self.field, DraftField::SendSource | DraftField::SendTarget)
            && self.kind == WorkflowKind::Send
        {
            if let Some(mixer) = self.mixer_mut() {
                if let (Some(src), Some(RefChoice::Existing(ret))) =
                    (mixer.send_source, mixer.send_target)
                {
                    if let Some(existing) = project
                        .channel(src)
                        .and_then(|c| c.sends.iter().find(|s| s.target == ret))
                    {
                        mixer.send_amount = format!("{:.0}%", existing.amount * 100.0);
                    }
                }
            }
        }
        if matches!(self.field, DraftField::ModTarget | DraftField::ModParam)
            && self.kind == WorkflowKind::Modulation
            && !self.input.name_edited
        {
            self.name = self.default_modulation_name(project);
        }
        let fields = self.fields();
        let index = fields.iter().position(|f| *f == self.field).unwrap_or(0);
        if let Some(&next) = fields.get(index + 1) {
            self.enter(project, next);
            WorkflowOutcome::Continue
        } else {
            match self.plan(project) {
                Ok(plan) => WorkflowOutcome::Submit(Box::new(plan)),
                Err(e) => {
                    self.input.error = Some(e.to_string());
                    WorkflowOutcome::Continue
                }
            }
        }
    }

    pub(super) fn effective_meter(
        &self,
        project: &Project,
        start_step: u32,
    ) -> cadence_core::music::TimeSignature {
        if let Some(section) = self.section() {
            if let Ok(Some(ts)) = parse_section_time_signature(&section.time_signature) {
                return ts;
            }
        }
        project.time_signature_at(u64::from(start_step))
    }

    pub(super) fn text(&self) -> Option<&str> {
        match self.field {
            DraftField::Name => Some(&self.name),
            DraftField::InstrumentName => self.sound().map(|s| s.instrument_name.as_str()),
            DraftField::ChannelName => self.channel_name_text(),
            DraftField::LaneName => self.placement().map(|p| p.lane_name.as_str()),
            DraftField::NodeLength => self.placement().map(|p| p.node_length.as_str()),
            DraftField::VoiceTranspose => self.placement().map(|p| p.voice_transpose.as_str()),
            DraftField::VoiceDynamics => self.placement().map(|p| p.voice_dynamics.as_str()),
            DraftField::Start => self.start_text(),
            DraftField::Duration => self.duration_text(),
            DraftField::SectionKey => self.section().map(|s| s.key.as_str()),
            DraftField::SectionTempo => self.section().map(|s| s.tempo.as_str()),
            DraftField::SectionFeel => self.section().map(|s| s.feel.as_str()),
            DraftField::SectionTimeSignature => self.section().map(|s| s.time_signature.as_str()),
            DraftField::Offset => self.placement().map(|p| p.offset.as_str()),
            DraftField::SampleFolder => self.sound().map(|s| s.sample_folder.as_str()),
            DraftField::EffectSlot => self.mixer().map(|m| m.effect_slot.as_str()),
            DraftField::SendAmount => self.mixer().map(|m| m.send_amount.as_str()),
            DraftField::DuckDepth => self.mixer().map(|m| m.duck_depth.as_str()),
            DraftField::DuckRecovery => self.mixer().map(|m| m.duck_recovery.as_str()),
            DraftField::BounceRange => self.capture().map(|c| c.range.as_str()),
            DraftField::BounceZoneMidi => self.capture().map(|c| c.zone_midi.as_str()),
            DraftField::RecordBars => self.capture().map(|c| c.record_bars.as_str()),
            _ => None,
        }
    }

    fn text_and_input_mut(&mut self) -> Option<(&mut String, &mut FormInputState)> {
        fn sound_mut(f: &mut WorkflowForm) -> Option<&mut SoundForm> {
            match f {
                WorkflowForm::Sound(s) | WorkflowForm::PlacedSound { sound: s, .. } => Some(s),
                _ => None,
            }
        }
        fn placement_mut(f: &mut WorkflowForm) -> Option<&mut PlacementForm> {
            match f {
                WorkflowForm::PlacementOnly(p) | WorkflowForm::PlacedSound { placement: p, .. } => {
                    Some(p)
                }
                _ => None,
            }
        }
        fn section_mut(f: &mut WorkflowForm) -> Option<&mut SectionForm> {
            match f {
                WorkflowForm::Section(s) => Some(s),
                _ => None,
            }
        }
        fn mixer_mut(f: &mut WorkflowForm) -> Option<&mut MixerForm> {
            match f {
                WorkflowForm::Mixer(m) => Some(m),
                _ => None,
            }
        }
        fn capture_mut(f: &mut WorkflowForm) -> Option<&mut BounceRecordForm> {
            match f {
                WorkflowForm::Capture(c) => Some(c),
                _ => None,
            }
        }
        let field = self.field;
        let name = &mut self.name;
        let form = &mut self.form;
        let input = &mut self.input;
        let text =
            match field {
                DraftField::Name => name,
                DraftField::InstrumentName => &mut sound_mut(form)?.instrument_name,
                DraftField::ChannelName => match form {
                    WorkflowForm::Sound(s) | WorkflowForm::PlacedSound { sound: s, .. } => {
                        &mut s.channel_name
                    }
                    WorkflowForm::Mixer(m) => &mut m.send_channel_name,
                    _ => return None,
                },
                DraftField::LaneName => &mut placement_mut(form)?.lane_name,
                DraftField::NodeLength => &mut placement_mut(form)?.node_length,
                DraftField::VoiceTranspose => &mut placement_mut(form)?.voice_transpose,
                DraftField::VoiceDynamics => &mut placement_mut(form)?.voice_dynamics,
                DraftField::Start => match form {
                    WorkflowForm::PlacementOnly(p)
                    | WorkflowForm::PlacedSound { placement: p, .. } => &mut p.start,
                    WorkflowForm::Section(s) => &mut s.start,
                    _ => return None,
                },
                DraftField::Duration => match form {
                    WorkflowForm::PlacementOnly(p)
                    | WorkflowForm::PlacedSound { placement: p, .. } => &mut p.duration,
                    WorkflowForm::Section(s) => &mut s.duration,
                    _ => return None,
                },
                DraftField::SectionKey => &mut section_mut(form)?.key,
                DraftField::SectionTempo => &mut section_mut(form)?.tempo,
                DraftField::SectionFeel => &mut section_mut(form)?.feel,
                DraftField::SectionTimeSignature => &mut section_mut(form)?.time_signature,
                DraftField::Offset => &mut placement_mut(form)?.offset,
                DraftField::SampleFolder => &mut sound_mut(form)?.sample_folder,
                DraftField::EffectSlot => &mut mixer_mut(form)?.effect_slot,
                DraftField::SendAmount => &mut mixer_mut(form)?.send_amount,
                DraftField::DuckDepth => &mut mixer_mut(form)?.duck_depth,
                DraftField::DuckRecovery => &mut mixer_mut(form)?.duck_recovery,
                DraftField::BounceRange => &mut capture_mut(form)?.range,
                DraftField::BounceZoneMidi => &mut capture_mut(form)?.zone_midi,
                DraftField::RecordBars => &mut capture_mut(form)?.record_bars,
                _ => return None,
            };
        Some((text, input))
    }

    pub(super) fn reference(&self, field: DraftField) -> Option<RefChoice> {
        match field {
            DraftField::Node => self.placement()?.node,
            DraftField::Instrument => self.sound()?.instrument,
            DraftField::Channel => self.sound()?.channel,
            DraftField::Lane => self.placement()?.lane,
            DraftField::SendTarget => self.mixer()?.send_target,
            DraftField::ModNode => self.modulation()?.node,
            _ => None,
        }
    }

    pub(super) fn selected_choice(&self, field: DraftField) -> Option<Choice> {
        match field {
            DraftField::InstrumentKind => Some(Choice::Template(self.sound()?.rack_template)),
            DraftField::Preset => Some(Choice::Preset(self.sound()?.preset.clone())),
            DraftField::Sample => Some(Choice::SamplerSource(self.sound()?.sampler_source.clone())),
            DraftField::KitSource => Some(Choice::KitSource(self.sound()?.kit_source.clone())),
            DraftField::SectionHarmony => Some(Choice::OptionalId(self.section()?.harmony)),
            DraftField::Phase => Some(Choice::Phase(self.placement()?.phase)),
            DraftField::ChannelKind => Some(Choice::ChannelKind(self.mixer()?.channel_kind)),
            DraftField::ChannelOutput => Some(Choice::ChannelRef(self.mixer()?.channel_output)),
            DraftField::EffectKind => Some(Choice::EffectKind(self.mixer()?.effect_kind)),
            DraftField::EffectChannel => Some(Choice::ChannelRef(self.mixer()?.effect_channel)),
            DraftField::SendSource => self.mixer()?.send_source.map(Choice::ExistingId),
            DraftField::DuckSource => self.mixer()?.duck_source.map(Choice::ExistingId),
            DraftField::DuckTarget => Some(Choice::ChannelRef(self.mixer()?.duck_target)),
            DraftField::ModTarget => self.modulation()?.target_node.map(Choice::ModTargetNode),
            DraftField::ModParam => self.modulation()?.target.map(Choice::ModTarget),
            DraftField::PresetCategory => {
                Some(Choice::PresetCategory(self.sound()?.preset_category))
            }
            DraftField::BounceAction => Some(Choice::BounceAction(self.capture()?.bounce_action)),
            DraftField::BounceScope => Some(Choice::BounceScopeKind(self.capture()?.scope_kind)),
            DraftField::BounceLane => self.capture()?.lane.map(Choice::ExistingId),
            DraftField::BounceNode => self.capture()?.node.map(Choice::ExistingId),
            DraftField::BounceTarget => Some(Choice::BounceTargetKind(self.capture()?.target_kind)),
            DraftField::BounceZoneInstrument => {
                self.capture()?.zone_instrument.map(Choice::ExistingId)
            }
            DraftField::BounceZone => Some(Choice::BounceZoneIndex(self.capture()?.zone_index)),
            DraftField::BounceCreateLane => Some(Choice::Bool(self.capture()?.create_lane)),
            DraftField::RecordAction => Some(Choice::RecordAction(self.capture()?.record_action)),
            DraftField::RecordMode => Some(Choice::RecordMode(self.capture()?.record_mode)),
            _ => self.reference(field).map(Choice::Reference),
        }
    }

    fn set_choice(&mut self, project: &Project, field: DraftField, choice: Choice) {
        match (field, choice) {
            (DraftField::Node, Choice::Reference(value)) => {
                if let Some(p) = self.placement_mut() {
                    p.node = Some(value);
                }
            }
            (DraftField::Instrument, Choice::Reference(value)) => {
                if let Some(s) = self.sound_mut() {
                    s.instrument = Some(value);
                }
            }
            (DraftField::Channel, Choice::Reference(value)) => {
                if let Some(s) = self.sound_mut() {
                    s.channel = Some(value);
                }
            }
            (DraftField::Lane, Choice::Reference(value)) => {
                if let Some(p) = self.placement_mut() {
                    p.lane = Some(value);
                }
            }
            (DraftField::SendTarget, Choice::Reference(value)) => {
                if let Some(m) = self.mixer_mut() {
                    m.send_target = Some(value);
                }
            }
            (DraftField::ModNode, Choice::Reference(value)) => {
                if let Some(m) = self.modulation_mut() {
                    m.node = Some(value);
                }
            }
            (DraftField::ModTarget, Choice::ModTargetNode(node)) => {
                if let Some(m) = self.modulation_mut() {
                    m.target_node = Some(node);
                    if let ModTargetNode::Macro(index) = node {
                        m.target = Some(ParamAddress::Macro { index });
                    } else if m
                        .target
                        .is_some_and(|t| ModTargetNode::from_address(t) != node)
                    {
                        m.target = None;
                    }
                }
                self.ensure_reference(project, DraftField::ModParam);
            }
            (DraftField::ModParam, Choice::ModTarget(target)) => {
                if let Some(m) = self.modulation_mut() {
                    m.target = Some(target);
                }
            }
            (DraftField::InstrumentKind, Choice::Template(value)) => {
                if let Some(s) = self.sound_mut() {
                    s.rack_template = value;
                }
            }
            (DraftField::Preset, Choice::Preset(value)) => {
                if let Some(s) = self.sound_mut() {
                    s.preset = value;
                }
            }
            (DraftField::Sample, Choice::SamplerSource(value)) => {
                if let Some(s) = self.sound_mut() {
                    if matches!(
                        value,
                        SamplerSourceChoice::Blank | SamplerSourceChoice::Preset(_)
                    ) {
                        s.sample = None;
                    }
                    s.sampler_source = value;
                }
            }
            (DraftField::KitSource, Choice::KitSource(value)) => {
                if let Some(s) = self.sound_mut() {
                    s.kit_source = value;
                }
            }
            (DraftField::SectionHarmony, Choice::OptionalId(value)) => {
                if let Some(s) = self.section_mut() {
                    s.harmony = value;
                }
            }
            (DraftField::Phase, Choice::Phase(value)) => {
                if let Some(p) = self.placement_mut() {
                    p.phase = value;
                }
            }
            (DraftField::ChannelKind, Choice::ChannelKind(value)) => {
                if let Some(m) = self.mixer_mut() {
                    m.channel_kind = value;
                }
                if !self.input.name_edited && self.kind == WorkflowKind::Channel {
                    self.name = unique_name(
                        value.label(),
                        project.mixer.channels.iter().map(|c| c.name.as_str()),
                        80,
                    );
                }
            }
            (DraftField::ChannelOutput, Choice::ChannelRef(value)) => {
                if let Some(m) = self.mixer_mut() {
                    m.channel_output = value;
                }
            }
            (DraftField::EffectKind, Choice::EffectKind(value)) => {
                if let Some(m) = self.mixer_mut() {
                    m.effect_kind = value;
                }
            }
            (DraftField::EffectChannel, Choice::ChannelRef(value)) => {
                if let Some(m) = self.mixer_mut() {
                    m.effect_channel = value;
                }
            }
            (DraftField::SendSource, Choice::ExistingId(value)) => {
                if let Some(m) = self.mixer_mut() {
                    m.send_source = Some(value);
                }
            }
            (DraftField::DuckSource, Choice::ExistingId(value)) => {
                if let Some(m) = self.mixer_mut() {
                    m.duck_source = Some(value);
                }
            }
            (DraftField::DuckTarget, Choice::ChannelRef(value)) => {
                if let Some(m) = self.mixer_mut() {
                    m.duck_target = value;
                }
            }
            (DraftField::PresetCategory, Choice::PresetCategory(cat)) => {
                if let Some(s) = self.sound_mut() {
                    s.preset_category = cat;
                }
            }
            (DraftField::BounceAction, Choice::BounceAction(act)) => {
                if let Some(c) = self.capture_mut() {
                    c.bounce_action = act;
                }
            }
            (DraftField::BounceScope, Choice::BounceScopeKind(kind)) => {
                if let Some(c) = self.capture_mut() {
                    c.scope_kind = kind;
                }
            }
            (DraftField::BounceLane, Choice::ExistingId(id)) => {
                if let Some(c) = self.capture_mut() {
                    c.lane = Some(id);
                }
            }
            (DraftField::BounceNode, Choice::ExistingId(id)) => {
                if let Some(c) = self.capture_mut() {
                    c.node = Some(id);
                }
            }
            (DraftField::BounceTarget, Choice::BounceTargetKind(kind)) => {
                if let Some(c) = self.capture_mut() {
                    c.target_kind = kind;
                }
            }
            (DraftField::BounceZoneInstrument, Choice::ExistingId(id)) => {
                if let Some(c) = self.capture_mut() {
                    c.zone_instrument = Some(id);
                    if let Some(inst) = project.instrument(id) {
                        c.zone_index = inst.rack.clamp_zone_index(c.zone_index);
                    }
                }
            }
            (DraftField::BounceZone, Choice::BounceZoneIndex(idx)) => {
                if let Some(c) = self.capture_mut() {
                    c.zone_index = idx;
                }
            }
            (DraftField::BounceCreateLane, Choice::Bool(b)) => {
                if let Some(c) = self.capture_mut() {
                    c.create_lane = b;
                }
            }
            (DraftField::RecordAction, Choice::RecordAction(act)) => {
                if let Some(c) = self.capture_mut() {
                    c.record_action = act;
                }
            }
            (DraftField::RecordMode, Choice::RecordMode(mode)) => {
                if let Some(c) = self.capture_mut() {
                    c.record_mode = mode;
                    if mode == crate::recording::RecordingMode::Free {
                        c.create_lane = false;
                    } else if c.target_kind == BounceTargetKind::NewSampler {
                        c.create_lane = true;
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn focus_search(&mut self) -> bool {
        if is_picker(self.field) {
            self.input.searching = true;
            self.input.error = None;
            true
        } else {
            false
        }
    }

    pub(crate) fn select_field_index(&mut self, project: &Project, index: usize) -> bool {
        let fields = self.fields();
        let Some(&field) = fields.get(index) else {
            return false;
        };
        if field != self.field {
            self.enter(project, field);
        }
        self.input.error = None;
        true
    }

    pub(crate) fn select_candidate_row(&mut self, project: &Project, row: usize) -> bool {
        if !is_picker(self.field) {
            return false;
        }
        let choices = self.choices(project, self.field);
        if choices.is_empty() {
            return false;
        }
        let idx = row.min(choices.len() - 1);
        self.set_choice(project, self.field, choices[idx].choice.clone());
        self.input.searching = false;
        self.input.error = None;
        true
    }

    fn move_choice(&mut self, project: &Project, delta: isize) {
        let choices = self.choices(project, self.field);
        if choices.is_empty() {
            return;
        }
        let current = self.selected_choice(self.field);
        let at = choices
            .iter()
            .position(|c| Some(&c.choice) == current.as_ref())
            .unwrap_or(0);
        let next = (at as isize + delta).clamp(0, choices.len() as isize - 1) as usize;
        self.set_choice(project, self.field, choices[next].choice.clone());
        self.input.error = None;
    }

    fn ensure_reference(&mut self, project: &Project, field: DraftField) {
        if !is_picker(field) {
            return;
        }
        let choices = self.choices(project, field);
        let selected = self.selected_choice(field);
        if !choices.iter().any(|c| Some(&c.choice) == selected.as_ref()) {
            if let Some(first) = choices.first() {
                self.set_choice(project, field, first.choice.clone());
            } else {
                match field {
                    DraftField::Node => {
                        if let Some(p) = self.placement_mut() {
                            p.node = None;
                        }
                    }
                    DraftField::Instrument => {
                        if let Some(s) = self.sound_mut() {
                            s.instrument = None;
                        }
                    }
                    DraftField::Channel => {
                        if let Some(s) = self.sound_mut() {
                            s.channel = None;
                        }
                    }
                    DraftField::Lane => {
                        if let Some(p) = self.placement_mut() {
                            p.lane = None;
                        }
                    }
                    DraftField::SendSource => {
                        if let Some(m) = self.mixer_mut() {
                            m.send_source = None;
                        }
                    }
                    DraftField::SendTarget => {
                        if let Some(m) = self.mixer_mut() {
                            m.send_target = None;
                        }
                    }
                    DraftField::DuckSource => {
                        if let Some(m) = self.mixer_mut() {
                            m.duck_source = None;
                        }
                    }
                    DraftField::ModNode => {
                        if let Some(m) = self.modulation_mut() {
                            m.node = None;
                        }
                    }
                    DraftField::ModTarget => {
                        if let Some(m) = self.modulation_mut() {
                            m.target_node = None;
                        }
                    }
                    DraftField::ModParam => {
                        if let Some(m) = self.modulation_mut() {
                            m.target = None;
                        }
                    }
                    DraftField::BounceLane => {
                        if let Some(c) = self.capture_mut() {
                            c.lane = None;
                        }
                    }
                    DraftField::BounceNode => {
                        if let Some(c) = self.capture_mut() {
                            c.node = None;
                        }
                    }
                    DraftField::BounceZoneInstrument => {
                        if let Some(c) = self.capture_mut() {
                            c.zone_instrument = None;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::music::TimeSignature;
    use cadence_core::params::{ConductorSlotParam, VoiceSlotParam};

    fn send_keys(draft: &mut WorkflowDraft, project: &Project, keys: &str) -> WorkflowOutcome {
        let mut out = WorkflowOutcome::Continue;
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

    fn ctrl_enter(draft: &mut WorkflowDraft, project: &Project) -> WorkflowOutcome {
        draft.handle_key(
            project,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL),
        )
    }

    #[test]
    fn percent_workflow_fields_accept_bare_percent_explicit_percent_and_unit_decimals() {
        let project = Project::demo();
        let presets = PresetCatalog::empty();
        let cases = [
            ("40", 0.40_f32),
            ("0", 0.0),
            ("100", 1.0),
            ("40%", 0.40),
            ("0.4", 0.40),
            ("1.0", 1.0),
            ("12.5", 0.125),
        ];

        for (raw, expected) in cases {
            let mut send = WorkflowDraft::new(
                WorkflowKind::Send,
                &project,
                WorkflowContext::default(),
                &presets,
            );
            send_keys(&mut send, &project, "\n\n");
            assert_eq!(send.active_field(), DraftField::SendAmount);
            let WorkflowOutcome::Submit(plan) = send_keys(&mut send, &project, &format!("{raw}\n"))
            else {
                panic!("SendAmount '{raw}' did not submit: {:?}", send.input.error);
            };
            let WorkflowPlan::Send { amount, .. } = *plan else {
                panic!("expected Send plan");
            };
            assert!(
                (amount - expected).abs() < 1e-6,
                "SendAmount({raw:?}) = {amount}, expected {expected}"
            );

            let mut duck = WorkflowDraft::new(
                WorkflowKind::Duck,
                &project,
                WorkflowContext::default(),
                &presets,
            );
            send_keys(&mut duck, &project, "\n\n\n");
            assert_eq!(duck.active_field(), DraftField::DuckDepth);
            send_keys(&mut duck, &project, &format!("{raw}\n"));
            assert_eq!(
                duck.active_field(),
                DraftField::DuckRecovery,
                "DuckDepth '{raw}' failed: {:?}",
                duck.input.error
            );
            let WorkflowOutcome::Submit(plan) = ctrl_enter(&mut duck, &project) else {
                panic!("Duck did not submit for '{raw}': {:?}", duck.input.error);
            };
            let WorkflowPlan::Duck { depth, .. } = *plan else {
                panic!("expected Duck plan");
            };
            assert!(
                (depth - expected).abs() < 1e-6,
                "DuckDepth({raw:?}) = {depth}, expected {expected}"
            );

            let first_inst = project.instruments[0].id;
            let mut lane = WorkflowDraft::new(
                WorkflowKind::Lane,
                &project,
                WorkflowContext {
                    instrument: Some(first_inst),
                    ..Default::default()
                },
                &presets,
            );
            send_keys(&mut lane, &project, "VelLane\n\n\n");
            assert_eq!(lane.active_field(), DraftField::VoiceDynamics);
            let WorkflowOutcome::Submit(plan) = send_keys(&mut lane, &project, &format!("{raw}\n"))
            else {
                panic!(
                    "VoiceDynamics '{raw}' did not submit: {:?}",
                    lane.input.error
                );
            };
            let WorkflowPlan::Lane(spec) = *plan else {
                panic!("expected Lane plan");
            };
            let effective = spec.voice.dynamics.unwrap_or(1.0);
            assert!(
                (effective - expected).abs() < 1e-6,
                "VoiceDynamics({raw:?}) = {effective}, expected {expected}"
            );
        }

        // SendAmount preserves `"off"` as 0.0 and rejects out-of-range inputs cleanly.
        let mut send_off = WorkflowDraft::new(
            WorkflowKind::Send,
            &project,
            WorkflowContext::default(),
            &presets,
        );
        send_keys(&mut send_off, &project, "\n\n");
        let WorkflowOutcome::Submit(plan) = send_keys(&mut send_off, &project, "off\n") else {
            panic!("SendAmount 'off' must submit");
        };
        assert!(matches!(*plan, WorkflowPlan::Send { amount, .. } if amount == 0.0));

        for invalid in ["-5", "101", "150%"] {
            let mut send = WorkflowDraft::new(
                WorkflowKind::Send,
                &project,
                WorkflowContext::default(),
                &presets,
            );
            send_keys(&mut send, &project, "\n\n");
            assert_eq!(
                send_keys(&mut send, &project, &format!("{invalid}\n")),
                WorkflowOutcome::Continue
            );
            assert_eq!(send.active_field(), DraftField::SendAmount);
            assert!(
                send.input
                    .error
                    .as_deref()
                    .is_some_and(|e| e.contains("0%..100%")),
                "expected range error for SendAmount '{invalid}', got {:?}",
                send.input.error
            );

            let mut duck = WorkflowDraft::new(
                WorkflowKind::Duck,
                &project,
                WorkflowContext::default(),
                &presets,
            );
            send_keys(&mut duck, &project, "\n\n\n");
            assert_eq!(
                send_keys(&mut duck, &project, &format!("{invalid}\n")),
                WorkflowOutcome::Continue
            );
            assert_eq!(duck.active_field(), DraftField::DuckDepth);
            assert!(
                duck.input
                    .error
                    .as_deref()
                    .is_some_and(|e| e.contains("0%..100%")),
                "expected range error for DuckDepth '{invalid}', got {:?}",
                duck.input.error
            );
        }
    }

    #[test]
    fn placed_lane_creates_unnamed_inline_notes_and_snaps_sub_bar_cursor() {
        let project = Project::demo();
        let horizon = project.arrangement_steps() as u32;
        let presets = PresetCatalog::empty();

        for (cursor_step, expected_start_str, expected_dur_str, expected_start_step) in [
            (124, "8", "9", 112),
            (128, "9", "8", 128),
            (255, "16", "1", 240),
            (0, "1", "16", 0),
        ] {
            let mut draft = WorkflowDraft::new(
                WorkflowKind::PlacedLane,
                &project,
                WorkflowContext {
                    arrange_step: cursor_step,
                    ..Default::default()
                },
                &presets,
            );
            assert_eq!(draft.start_text(), Some(expected_start_str));
            assert_eq!(draft.duration_text(), Some(expected_dur_str));

            let plan = loop {
                match send_keys(&mut draft, &project, "\n") {
                    WorkflowOutcome::Submit(plan) => break *plan,
                    WorkflowOutcome::Continue => {
                        assert!(
                            draft.input.error.is_none(),
                            "unexpected error: {:?}",
                            draft.input.error
                        );
                    }
                    other => panic!("unexpected outcome: {other:?}"),
                }
            };
            let WorkflowPlan::PlacedLane(spec) = plan else {
                panic!("expected PlacedLane plan");
            };
            assert!(matches!(
                spec.node,
                NodeChoice::NewNotes {
                    name: None,
                    length: 16
                }
            ));
            assert_eq!(spec.start_step, expected_start_step);
            assert_eq!(spec.length_steps, horizon - expected_start_step);
            let bar_steps = project.time_signature.steps_per_bar() as u32;
            assert_eq!(spec.start_step % bar_steps, 0);
            assert_eq!(spec.length_steps % bar_steps, 0);
        }
    }

    #[test]
    fn section_workflow_exposes_conductor_slots_and_snaps_bar_downbeat() {
        let project = Project::demo();
        let presets = PresetCatalog::empty();

        let mut draft = WorkflowDraft::new(
            WorkflowKind::Section,
            &project,
            WorkflowContext {
                arrange_step: 124,
                ..Default::default()
            },
            &presets,
        );
        assert_eq!(draft.start_text(), Some("8"));
        assert_eq!(draft.duration_text(), Some("4"));
        // Name -> Start -> Duration -> SectionKey -> SectionHarmony -> SectionTempo -> SectionFeel -> SectionTimeSignature
        send_keys(&mut draft, &project, "Chorus\n\n\n");
        assert_eq!(draft.active_field(), DraftField::SectionKey);
        send_keys(&mut draft, &project, "F major\n");
        assert_eq!(draft.active_field(), DraftField::SectionHarmony);
        send_keys(&mut draft, &project, "\n");
        assert_eq!(draft.active_field(), DraftField::SectionTempo);
        send_keys(&mut draft, &project, "128\n");
        assert_eq!(draft.active_field(), DraftField::SectionFeel);
        send_keys(&mut draft, &project, "straight\n");
        assert_eq!(draft.active_field(), DraftField::SectionTimeSignature);
        let WorkflowOutcome::Submit(plan) = send_keys(&mut draft, &project, "7/8\n") else {
            panic!(
                "Section with ConductorSlots did not submit: {:?}",
                draft.input.error
            );
        };
        let WorkflowPlan::Section {
            start_step,
            length_steps,
            conductor,
            ..
        } = *plan
        else {
            panic!("expected Section plan");
        };
        assert_eq!(start_step, 112);
        assert_eq!(length_steps, 56);
        assert_eq!(conductor.key.as_ref().map(|k| k.root_midi), Some(65));
        assert_eq!(conductor.tempo, Some(128.0));
        assert_eq!(conductor.feel, Some(0.0));
        assert_eq!(
            conductor.time_signature,
            Some(TimeSignature::new(7, 8).unwrap())
        );

        let summary = draft.view(&project).summary;
        assert!(summary.contains("jump with Alt+1–0"));
        assert!(summary.contains("128 BPM"));
        assert!(summary.contains("straight"));
        assert!(summary.contains("7/8"));
    }

    #[test]
    fn modulation_workflow_targets_score_and_sound_param_addresses() {
        let project = Project::demo();
        let presets = PresetCatalog::empty();
        let lane_id = project.lanes[0].id;
        let lane_target = ParamAddress::Lane {
            lane: lane_id,
            slot: VoiceSlotParam::Dynamics,
        };
        let mut draft = WorkflowDraft::new(
            WorkflowKind::Modulation,
            &project,
            WorkflowContext {
                mod_target: Some(lane_target),
                ..Default::default()
            },
            &presets,
        );
        let WorkflowOutcome::Submit(plan) = ctrl_enter(&mut draft, &project) else {
            panic!("Lane Score modulation failed: {:?}", draft.input.error);
        };
        assert!(matches!(
            *plan,
            WorkflowPlan::Modulation { target, .. } if target == lane_target
        ));

        let song_target = ParamAddress::Song {
            slot: ConductorSlotParam::Tempo,
        };
        let mut song_mod = WorkflowDraft::new(
            WorkflowKind::Modulation,
            &project,
            WorkflowContext {
                mod_target: Some(song_target),
                ..Default::default()
            },
            &presets,
        );
        let WorkflowOutcome::Submit(song_plan) = ctrl_enter(&mut song_mod, &project) else {
            panic!("Song Score modulation failed: {:?}", song_mod.input.error);
        };
        assert!(matches!(
            *song_plan,
            WorkflowPlan::Modulation { target, .. } if target == song_target
        ));
    }

    #[test]
    fn bounce_workflow_labels_and_choices_describe_arrange_lane_option() {
        let project = Project::demo();
        let presets = PresetCatalog::empty();
        assert_eq!(DraftField::BounceCreateLane.label(), "Arrange lane");

        let mut draft = WorkflowDraft::new(
            WorkflowKind::Bounce,
            &project,
            WorkflowContext::default(),
            &presets,
        );
        let root_view = draft.view(&project);
        assert!(
            !root_view.candidates.is_empty()
                && root_view
                    .candidates
                    .iter()
                    .all(|c| !c.label.is_empty() && !c.detail.is_empty()),
            "BounceAction candidates must expose non-empty labels and details: {:?}",
            root_view.candidates
        );

        send_keys(&mut draft, &project, "l");
        assert_eq!(draft.active_field(), DraftField::BounceCreateLane);
        let create_view = draft.view(&project);
        assert!(
            create_view.candidates.iter().any(|c| c.label == "Yes"),
            "BounceCreateLane choices must include 'Yes', got: {:?}",
            create_view.candidates
        );
        send_keys(&mut draft, &project, "y");
        let after_view = draft.view(&project);
        assert!(
            after_view
                .fields
                .iter()
                .any(|f| f.label.contains("Trigger") || f.value == "Yes"),
            "Bounce fields must surface the enabled trigger lane setting: {:?}",
            after_view.fields
        );
    }

    #[test]
    fn workflow_draft_owns_exclusive_form_variant_per_workflow_kind() {
        let project = Project::demo();
        let presets = PresetCatalog::empty();
        let ctx = WorkflowContext::default();
        let inst_id = project.instruments[0].id;
        let lane_id = project.lanes[0].id;
        let node_id = project.nodes[0].id;
        let ch_id = project.mixer.channels[0].id;

        let rename = WorkflowDraft::new(
            WorkflowKind::RenameInstrument(inst_id),
            &project,
            ctx,
            &presets,
        );
        assert!(matches!(rename.form, WorkflowForm::Rename));
        assert!(rename.sound().is_none() && rename.placement().is_none());

        let sound = WorkflowDraft::new(WorkflowKind::Instrument, &project, ctx, &presets);
        assert!(matches!(sound.form, WorkflowForm::Sound(_)));
        assert!(sound.sound().is_some() && sound.mixer().is_none() && sound.section().is_none());

        let freeze = WorkflowDraft::new(WorkflowKind::FreezeNode(node_id), &project, ctx, &presets);
        assert!(matches!(freeze.form, WorkflowForm::PlacementOnly(_)));
        assert!(freeze.placement().is_some() && freeze.sound().is_none());

        let placed = WorkflowDraft::new(WorkflowKind::PlacedLane, &project, ctx, &presets);
        assert!(matches!(placed.form, WorkflowForm::PlacedSound { .. }));
        assert!(placed.placement().is_some() && placed.sound().is_some());

        let section = WorkflowDraft::new(WorkflowKind::Section, &project, ctx, &presets);
        assert!(matches!(section.form, WorkflowForm::Section(_)));
        assert!(section.section().is_some() && section.placement().is_none());

        let mixer = WorkflowDraft::new(WorkflowKind::Send, &project, ctx, &presets);
        assert!(matches!(mixer.form, WorkflowForm::Mixer(_)));
        assert!(mixer.mixer().is_some() && mixer.sound().is_none());

        let modulation = WorkflowDraft::new(WorkflowKind::Modulation, &project, ctx, &presets);
        assert!(matches!(modulation.form, WorkflowForm::Modulation(_)));
        assert!(modulation.modulation().is_some() && modulation.mixer().is_none());

        let capture = WorkflowDraft::new(WorkflowKind::Bounce, &project, ctx, &presets);
        assert!(matches!(capture.form, WorkflowForm::Capture(_)));
        assert!(capture.capture().is_some() && capture.sound().is_none());

        let _ = (lane_id, ch_id);
    }
}
