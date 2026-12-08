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

#[derive(Clone, Debug, PartialEq)]
pub struct WorkflowDraft {
    pub(super) kind: WorkflowKind,
    pub(super) field: DraftField,
    pub(super) context: WorkflowContext,
    pub(super) name: String,
    pub(super) sound: SoundForm,
    pub(super) placement: PlacementForm,
    pub(super) section: SectionForm,
    pub(super) mixer: MixerForm,
    pub(super) modulation: ModulationForm,
    pub(super) capture: BounceRecordForm,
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

        let mut draft = Self {
            kind,
            field: initial_field,
            context,
            name,
            sound: SoundForm {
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
            },
            placement: PlacementForm {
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
                node_length: init_node_length,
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
                start: init_start_str,
                duration: format_duration_in(init_duration, init_meter),
                phase: init_phase,
                offset: init_offset,
            },
            section: SectionForm {
                key: init_section_key,
                key_custom_scale: init_section_key_custom,
                harmony: init_section_harmony,
                tempo: init_section_tempo,
                feel: init_section_feel,
                time_signature: init_section_time_signature,
            },
            mixer: MixerForm {
                channel_kind: ChannelKind::Audio,
                channel_output: ChannelRef::Master,
                effect_kind: "eq",
                effect_channel: init_fx_ch,
                effect_slot: init_fx_slot,
                send_source: init_send_source,
                send_target: init_send_target,
                send_amount: init_send_amount,
                duck_source: init_duck_src,
                duck_target: init_duck_target,
                duck_depth: init_duck_depth,
                duck_recovery: init_duck_rec,
            },
            modulation: ModulationForm {
                node: init_mod_node_ref,
                target_node: init_mod_target_node,
                target: init_mod_target,
            },
            capture: BounceRecordForm {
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
            },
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
        draft.ensure_reference(project, DraftField::Node);
        draft.ensure_reference(project, DraftField::Instrument);
        draft.ensure_reference(project, DraftField::Lane);
        draft.ensure_reference(project, DraftField::ChannelOutput);
        draft.ensure_reference(project, DraftField::EffectChannel);
        draft.ensure_reference(project, DraftField::SendSource);
        draft.ensure_reference(project, DraftField::SendTarget);
        draft.ensure_reference(project, DraftField::DuckSource);
        draft.ensure_reference(project, DraftField::DuckTarget);
        draft.ensure_reference(project, DraftField::ModNode);
        draft.ensure_reference(project, DraftField::ModTarget);
        draft.ensure_reference(project, DraftField::ModParam);
        draft.ensure_reference(project, DraftField::SectionHarmony);
        if kind == WorkflowKind::Modulation && !draft.input.name_edited {
            draft.name = draft.default_modulation_name(project);
        }
        draft.enter(project, draft.field);
        draft
    }

    pub fn instrument_with_sample(
        project: &Project,
        context: WorkflowContext,
        path: String,
        label: String,
        presets: &PresetCatalog,
    ) -> Self {
        let mut draft = Self::new(WorkflowKind::Instrument, project, context, presets);
        draft.sound.rack_template = RackTemplate::Sampler;
        draft.sound.sampler_source = SamplerSourceChoice::SelectedSample;
        draft.name = unique_name(
            &label,
            project.instruments.iter().map(|i| i.name.as_str()),
            120,
        );
        draft.sound.sample = Some((path, label));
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
        match scope {
            crate::bounce::BounceScope::Lane(id) => {
                draft.capture.scope_kind = BounceScopeKind::Lane;
                draft.capture.lane = Some(id);
            }
            crate::bounce::BounceScope::Node(id) => {
                draft.capture.scope_kind = BounceScopeKind::Node;
                draft.capture.node = Some(id);
            }
            crate::bounce::BounceScope::Range { start_bar, end_bar } => {
                draft.capture.scope_kind = BounceScopeKind::Range;
                draft.capture.range = format!("{start_bar}..{end_bar}");
            }
        }
        draft.apply_bounce_target(target);
        draft.capture.bounce_action = BounceActionChoice::BounceNow;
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
        draft.capture.record_mode = mode;
        draft.capture.record_bars = bars.map_or_else(String::new, |b| b.to_string());
        draft.capture.create_lane = matches!(target, crate::bounce::BounceTarget::NewSampler)
            && mode != crate::recording::RecordingMode::Free;
        draft.apply_bounce_target(target);
        draft.capture.record_action = RecordActionChoice::RecordNow;
        draft.enter(project, DraftField::RecordAction);
        draft
    }

    fn apply_bounce_target(&mut self, target: crate::bounce::BounceTarget) {
        match target {
            crate::bounce::BounceTarget::NewSampler => {
                self.capture.target_kind = BounceTargetKind::NewSampler;
            }
            crate::bounce::BounceTarget::RackZone {
                instrument,
                zone_index,
                midi,
                zone_name,
            } => {
                self.capture.zone_instrument = Some(instrument);
                if let Some(zi) = zone_index {
                    self.capture.target_kind = BounceTargetKind::ReplaceZone;
                    self.capture.zone_index = zi;
                } else {
                    self.capture.target_kind = BounceTargetKind::NewZoneMidi;
                    if let Some(m) = midi {
                        self.capture.zone_midi = note_name(m);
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
        self.sound.sample_folder = folder;
        self.input.replace_on_type = false;
        self.input.error = None;
    }

    pub fn set_error(&mut self, error: String) {
        self.input.error = Some(error);
    }

    pub fn selected_sample(&self) -> Option<(&str, &str)> {
        self.sound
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
        self.sound.sample = Some((path, label.clone()));
        self.sound.rack_template = RackTemplate::Sampler;
        self.sound.sampler_source = SamplerSourceChoice::SelectedSample;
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
                KeyCode::Char('c') => return WorkflowOutcome::Cancel,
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
                KeyCode::Char('j') | KeyCode::Down => self.move_choice(project, 1),
                KeyCode::Char('k') | KeyCode::Up => self.move_choice(project, -1),
                KeyCode::Char('A') if self.field == DraftField::Preset => {
                    return WorkflowOutcome::AuditionPreset(self.sound.preset.clone())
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
                if self.placement.node == Some(RefChoice::New) {
                    fields.push(NodeLength);
                }
                fields.extend([Phase, Offset]);
            }
            WorkflowKind::EditLaunchable { .. } => fields.extend([Phase, Offset]),
            WorkflowKind::FreezeNode(_) => fields.extend([Name, Start, NodeLength]),
            WorkflowKind::Place => {
                fields.push(Node);
                if self.placement.node == Some(RefChoice::New) {
                    fields.push(NodeLength);
                }
                fields.push(Lane);
                if self.placement.lane == Some(RefChoice::New) {
                    fields.push(LaneName);
                    self.lane_voice_and_instrument_fields(&mut fields);
                }
                fields.extend([Start, Duration, Phase, Offset]);
            }
            WorkflowKind::PlacedLane => {
                fields.push(Name);
                fields.push(Node);
                if self.placement.node == Some(RefChoice::New) {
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
                if self.mixer.channel_kind != cadence_core::mixer::ChannelKind::Return {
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
                if self.mixer.send_target == Some(RefChoice::New) {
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
                if !matches!(self.modulation.target_node, Some(ModTargetNode::Macro(_))) {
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
                fields.push(BounceAction);
                fields.push(BounceScope);
                match self.capture.scope_kind {
                    BounceScopeKind::Lane => fields.push(BounceLane),
                    BounceScopeKind::Node => fields.push(BounceNode),
                    BounceScopeKind::Range => fields.push(BounceRange),
                }
                fields.push(BounceTarget);
                match self.capture.target_kind {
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
            WorkflowKind::Record => {
                fields.push(RecordAction);
                fields.push(RecordMode);
                if self.capture.record_mode != crate::recording::RecordingMode::Free {
                    fields.push(RecordBars);
                }
                fields.push(BounceTarget);
                match self.capture.target_kind {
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
        fields
    }

    fn lane_voice_and_instrument_fields(&self, fields: &mut Vec<DraftField>) {
        use DraftField::*;
        fields.push(Instrument);
        if self.sound.instrument == Some(RefChoice::New) {
            fields.push(InstrumentName);
            self.instrument_fields(fields);
        }
        fields.extend([VoiceTranspose, VoiceDynamics]);
    }

    fn instrument_fields(&self, fields: &mut Vec<DraftField>) {
        use DraftField::*;
        fields.push(InstrumentKind);
        match self.sound.rack_template {
            RackTemplate::Synth | RackTemplate::Modular => fields.push(Preset),
            RackTemplate::Sampler => fields.push(Sample),
            RackTemplate::Kit => {
                fields.push(KitSource);
                if self.sound.kit_source == KitSourceChoice::Folder {
                    fields.push(SampleFolder);
                }
            }
        }
        fields.push(Channel);
        if self.sound.channel == Some(RefChoice::New) {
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
            match self.capture.bounce_action {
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
                    self.capture.scope_kind = BounceScopeKind::Range;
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
        if self.field == DraftField::RecordAction {
            match self.capture.record_action {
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
                    if self.capture.record_mode == crate::recording::RecordingMode::Free {
                        self.capture.record_mode = crate::recording::RecordingMode::Quantized;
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
        if self.field == DraftField::Sample
            && self.sound.sampler_source == SamplerSourceChoice::Browse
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
            if let Ok(start) = parse_position_in(&self.placement.start, &bar_map) {
                let remaining = (project.arrangement_steps() as u32).saturating_sub(start);
                let meter = self.effective_meter(project, start);
                let one_bar = meter.steps_per_bar() as u32;
                self.placement.duration = format_duration_in(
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
            }
        }
        if self.field == DraftField::EffectChannel && !self.input.slot_edited {
            if let WorkflowKind::MoveEffect(dev_id) = self.kind {
                let owner = project.device(dev_id).map(|(c, _)| c);
                let count = match self.mixer.effect_channel {
                    ChannelRef::Master => project.mixer.master.inserts.len(),
                    ChannelRef::Channel(id) => project.channel(id).map_or(0, |c| c.inserts.len()),
                };
                if owner != Some(self.mixer.effect_channel) {
                    self.mixer.effect_slot = (count + 1).to_string();
                }
            }
        }
        if matches!(self.field, DraftField::SendSource | DraftField::SendTarget)
            && self.kind == WorkflowKind::Send
        {
            if let (Some(src), Some(RefChoice::Existing(ret))) =
                (self.mixer.send_source, self.mixer.send_target)
            {
                if let Some(existing) = project
                    .channel(src)
                    .and_then(|c| c.sends.iter().find(|s| s.target == ret))
                {
                    self.mixer.send_amount = format!("{:.0}%", existing.amount * 100.0);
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
        if matches!(
            self.kind,
            WorkflowKind::Section | WorkflowKind::EditSection(_)
        ) {
            if let Ok(Some(ts)) = parse_section_time_signature(&self.section.time_signature) {
                return ts;
            }
        }
        project.time_signature_at(u64::from(start_step))
    }

    pub(super) fn text(&self) -> Option<&str> {
        Some(match self.field {
            DraftField::Name => &self.name,
            DraftField::InstrumentName => &self.sound.instrument_name,
            DraftField::ChannelName => &self.sound.channel_name,
            DraftField::LaneName => &self.placement.lane_name,
            DraftField::NodeLength => &self.placement.node_length,
            DraftField::VoiceTranspose => &self.placement.voice_transpose,
            DraftField::VoiceDynamics => &self.placement.voice_dynamics,
            DraftField::Start => &self.placement.start,
            DraftField::Duration => &self.placement.duration,
            DraftField::SectionKey => &self.section.key,
            DraftField::SectionTempo => &self.section.tempo,
            DraftField::SectionFeel => &self.section.feel,
            DraftField::SectionTimeSignature => &self.section.time_signature,
            DraftField::Offset => &self.placement.offset,
            DraftField::SampleFolder => &self.sound.sample_folder,
            DraftField::EffectSlot => &self.mixer.effect_slot,
            DraftField::SendAmount => &self.mixer.send_amount,
            DraftField::DuckDepth => &self.mixer.duck_depth,
            DraftField::DuckRecovery => &self.mixer.duck_recovery,
            DraftField::BounceRange => &self.capture.range,
            DraftField::BounceZoneMidi => &self.capture.zone_midi,
            DraftField::RecordBars => &self.capture.record_bars,
            _ => return None,
        })
    }

    fn text_and_input_mut(&mut self) -> Option<(&mut String, &mut FormInputState)> {
        let text = match self.field {
            DraftField::Name => &mut self.name,
            DraftField::InstrumentName => &mut self.sound.instrument_name,
            DraftField::ChannelName => &mut self.sound.channel_name,
            DraftField::LaneName => &mut self.placement.lane_name,
            DraftField::NodeLength => &mut self.placement.node_length,
            DraftField::VoiceTranspose => &mut self.placement.voice_transpose,
            DraftField::VoiceDynamics => &mut self.placement.voice_dynamics,
            DraftField::Start => &mut self.placement.start,
            DraftField::Duration => &mut self.placement.duration,
            DraftField::SectionKey => &mut self.section.key,
            DraftField::SectionTempo => &mut self.section.tempo,
            DraftField::SectionFeel => &mut self.section.feel,
            DraftField::SectionTimeSignature => &mut self.section.time_signature,
            DraftField::Offset => &mut self.placement.offset,
            DraftField::SampleFolder => &mut self.sound.sample_folder,
            DraftField::EffectSlot => &mut self.mixer.effect_slot,
            DraftField::SendAmount => &mut self.mixer.send_amount,
            DraftField::DuckDepth => &mut self.mixer.duck_depth,
            DraftField::DuckRecovery => &mut self.mixer.duck_recovery,
            DraftField::BounceRange => &mut self.capture.range,
            DraftField::BounceZoneMidi => &mut self.capture.zone_midi,
            DraftField::RecordBars => &mut self.capture.record_bars,
            _ => return None,
        };
        Some((text, &mut self.input))
    }

    pub(super) fn reference(&self, field: DraftField) -> Option<RefChoice> {
        match field {
            DraftField::Node => self.placement.node,
            DraftField::Instrument => self.sound.instrument,
            DraftField::Channel => self.sound.channel,
            DraftField::Lane => self.placement.lane,
            DraftField::SendTarget => self.mixer.send_target,
            DraftField::ModNode => self.modulation.node,
            _ => None,
        }
    }

    pub(super) fn selected_choice(&self, field: DraftField) -> Option<Choice> {
        match field {
            DraftField::InstrumentKind => Some(Choice::Template(self.sound.rack_template)),
            DraftField::Preset => Some(Choice::Preset(self.sound.preset.clone())),
            DraftField::Sample => Some(Choice::SamplerSource(self.sound.sampler_source.clone())),
            DraftField::KitSource => Some(Choice::KitSource(self.sound.kit_source.clone())),
            DraftField::SectionHarmony => Some(Choice::OptionalId(self.section.harmony)),
            DraftField::Phase => Some(Choice::Phase(self.placement.phase)),
            DraftField::ChannelKind => Some(Choice::ChannelKind(self.mixer.channel_kind)),
            DraftField::ChannelOutput => Some(Choice::ChannelRef(self.mixer.channel_output)),
            DraftField::EffectKind => Some(Choice::EffectKind(self.mixer.effect_kind)),
            DraftField::EffectChannel => Some(Choice::ChannelRef(self.mixer.effect_channel)),
            DraftField::SendSource => self.mixer.send_source.map(Choice::ExistingId),
            DraftField::DuckSource => self.mixer.duck_source.map(Choice::ExistingId),
            DraftField::DuckTarget => Some(Choice::ChannelRef(self.mixer.duck_target)),
            DraftField::ModTarget => self.modulation.target_node.map(Choice::ModTargetNode),
            DraftField::ModParam => self.modulation.target.map(Choice::ModTarget),
            DraftField::PresetCategory => Some(Choice::PresetCategory(self.sound.preset_category)),
            DraftField::BounceAction => Some(Choice::BounceAction(self.capture.bounce_action)),
            DraftField::BounceScope => Some(Choice::BounceScopeKind(self.capture.scope_kind)),
            DraftField::BounceLane => self.capture.lane.map(Choice::ExistingId),
            DraftField::BounceNode => self.capture.node.map(Choice::ExistingId),
            DraftField::BounceTarget => Some(Choice::BounceTargetKind(self.capture.target_kind)),
            DraftField::BounceZoneInstrument => {
                self.capture.zone_instrument.map(Choice::ExistingId)
            }
            DraftField::BounceZone => Some(Choice::BounceZoneIndex(self.capture.zone_index)),
            DraftField::BounceCreateLane => Some(Choice::Bool(self.capture.create_lane)),
            DraftField::RecordAction => Some(Choice::RecordAction(self.capture.record_action)),
            DraftField::RecordMode => Some(Choice::RecordMode(self.capture.record_mode)),
            _ => self.reference(field).map(Choice::Reference),
        }
    }

    fn set_choice(&mut self, project: &Project, field: DraftField, choice: Choice) {
        match (field, choice) {
            (DraftField::Node, Choice::Reference(value)) => self.placement.node = Some(value),
            (DraftField::Instrument, Choice::Reference(value)) => {
                self.sound.instrument = Some(value)
            }
            (DraftField::Channel, Choice::Reference(value)) => self.sound.channel = Some(value),
            (DraftField::Lane, Choice::Reference(value)) => self.placement.lane = Some(value),
            (DraftField::SendTarget, Choice::Reference(value)) => {
                self.mixer.send_target = Some(value)
            }
            (DraftField::ModNode, Choice::Reference(value)) => self.modulation.node = Some(value),
            (DraftField::ModTarget, Choice::ModTargetNode(node)) => {
                self.modulation.target_node = Some(node);
                if let ModTargetNode::Macro(index) = node {
                    self.modulation.target = Some(ParamAddress::Macro { index });
                } else if self
                    .modulation
                    .target
                    .is_some_and(|t| ModTargetNode::from_address(t) != node)
                {
                    self.modulation.target = None;
                }
                self.ensure_reference(project, DraftField::ModParam);
            }
            (DraftField::ModParam, Choice::ModTarget(target)) => {
                self.modulation.target = Some(target)
            }
            (DraftField::InstrumentKind, Choice::Template(value)) => {
                self.sound.rack_template = value
            }
            (DraftField::Preset, Choice::Preset(value)) => self.sound.preset = value,
            (DraftField::Sample, Choice::SamplerSource(value)) => {
                if matches!(
                    value,
                    SamplerSourceChoice::Blank | SamplerSourceChoice::Preset(_)
                ) {
                    self.sound.sample = None;
                }
                self.sound.sampler_source = value;
            }
            (DraftField::KitSource, Choice::KitSource(value)) => self.sound.kit_source = value,
            (DraftField::SectionHarmony, Choice::OptionalId(value)) => self.section.harmony = value,
            (DraftField::Phase, Choice::Phase(value)) => self.placement.phase = value,
            (DraftField::ChannelKind, Choice::ChannelKind(value)) => {
                self.mixer.channel_kind = value;
                if !self.input.name_edited && self.kind == WorkflowKind::Channel {
                    self.name = unique_name(
                        value.label(),
                        project.mixer.channels.iter().map(|c| c.name.as_str()),
                        80,
                    );
                }
            }
            (DraftField::ChannelOutput, Choice::ChannelRef(value)) => {
                self.mixer.channel_output = value
            }
            (DraftField::EffectKind, Choice::EffectKind(value)) => self.mixer.effect_kind = value,
            (DraftField::EffectChannel, Choice::ChannelRef(value)) => {
                self.mixer.effect_channel = value
            }
            (DraftField::SendSource, Choice::ExistingId(value)) => {
                self.mixer.send_source = Some(value)
            }
            (DraftField::DuckSource, Choice::ExistingId(value)) => {
                self.mixer.duck_source = Some(value)
            }
            (DraftField::DuckTarget, Choice::ChannelRef(value)) => self.mixer.duck_target = value,
            (DraftField::PresetCategory, Choice::PresetCategory(cat)) => {
                self.sound.preset_category = cat
            }
            (DraftField::BounceAction, Choice::BounceAction(act)) => {
                self.capture.bounce_action = act
            }
            (DraftField::BounceScope, Choice::BounceScopeKind(kind)) => {
                self.capture.scope_kind = kind
            }
            (DraftField::BounceLane, Choice::ExistingId(id)) => self.capture.lane = Some(id),
            (DraftField::BounceNode, Choice::ExistingId(id)) => self.capture.node = Some(id),
            (DraftField::BounceTarget, Choice::BounceTargetKind(kind)) => {
                self.capture.target_kind = kind
            }
            (DraftField::BounceZoneInstrument, Choice::ExistingId(id)) => {
                self.capture.zone_instrument = Some(id);
                if let Some(inst) = project.instrument(id) {
                    self.capture.zone_index = inst.rack.clamp_zone_index(self.capture.zone_index);
                }
            }
            (DraftField::BounceZone, Choice::BounceZoneIndex(idx)) => self.capture.zone_index = idx,
            (DraftField::BounceCreateLane, Choice::Bool(b)) => self.capture.create_lane = b,
            (DraftField::RecordAction, Choice::RecordAction(act)) => {
                self.capture.record_action = act
            }
            (DraftField::RecordMode, Choice::RecordMode(mode)) => {
                self.capture.record_mode = mode;
                if mode == crate::recording::RecordingMode::Free {
                    self.capture.create_lane = false;
                } else if self.capture.target_kind == BounceTargetKind::NewSampler {
                    self.capture.create_lane = true;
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

    pub(crate) fn step_candidate(&mut self, project: &Project, delta: isize) {
        if delta != 0 && is_picker(self.field) {
            self.move_choice(project, delta);
        }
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
                    DraftField::Node => self.placement.node = None,
                    DraftField::Instrument => self.sound.instrument = None,
                    DraftField::Channel => self.sound.channel = None,
                    DraftField::Lane => self.placement.lane = None,
                    DraftField::SendSource => self.mixer.send_source = None,
                    DraftField::SendTarget => self.mixer.send_target = None,
                    DraftField::DuckSource => self.mixer.duck_source = None,
                    DraftField::ModNode => self.modulation.node = None,
                    DraftField::ModTarget => self.modulation.target_node = None,
                    DraftField::ModParam => self.modulation.target = None,
                    DraftField::BounceLane => self.capture.lane = None,
                    DraftField::BounceNode => self.capture.node = None,
                    DraftField::BounceZoneInstrument => self.capture.zone_instrument = None,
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
            assert_eq!(draft.placement.start, expected_start_str);
            assert_eq!(draft.placement.duration, expected_dur_str);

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
        assert_eq!(draft.placement.start, "8");
        assert_eq!(draft.placement.duration, "4");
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
            root_view
                .candidates
                .iter()
                .all(|c| !c.label.contains("--part") && !c.detail.contains("--part")),
            "BounceAction candidates must not leak --part: {:?}",
            root_view.candidates
        );

        send_keys(&mut draft, &project, "l");
        assert_eq!(draft.active_field(), DraftField::BounceCreateLane);
        let create_view = draft.view(&project);
        assert!(
            create_view
                .candidates
                .iter()
                .any(|c| c.label == "Yes" && !c.label.contains("--part")),
            "BounceCreateLane choices must use clean 'Yes', got: {:?}",
            create_view.candidates
        );
        send_keys(&mut draft, &project, "y");
        let after_view = draft.view(&project);
        assert!(
            after_view
                .fields
                .iter()
                .all(|f| !f.label.contains("--part") && !f.value.contains("--part")),
            "Bounce fields must not leak --part: {:?}",
            after_view.fields
        );
    }
}
