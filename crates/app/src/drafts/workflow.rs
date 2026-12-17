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
    LaneChoice, LaneSpec, ModNodeChoice, NodeChoice, PlacementSpec, RackChoice, RackSpec,
    ReturnChoice, SoundChoice, WorkflowContext, WorkflowKind, WorkflowOutcome, WorkflowPlan,
};
use crate::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_core::macros::MAX_PROJECT_MACROS;
use cadence_core::material::{Id, NodeType, PhaseMode, Project, ValueUnit, MAX_NAME_LEN};
use cadence_core::mixer::{EffectKindTag, RackRef, RackRole, MAX_MIXER_NAME_LEN};
use cadence_core::music::{note_name, scale_label, scale_spec};
use cadence_core::params::ParamRef;
use cadence_core::presets::PresetCatalog;
use cadence_core::rack::RackTemplate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModTargetNode {
    Rack(RackRef),
    Effect(Id),
    Macro(u8),
    Node(Id),
    Lane(Id),
    Placement(Id),
    Song,
    Section(Id),
}

impl ModTargetNode {
    pub(super) fn from_address(target: ParamRef) -> Self {
        match target {
            ParamRef::Rack { rack, .. }
            | ParamRef::Zone { rack, .. }
            | ParamRef::Module { rack, .. }
            | ParamRef::Cable { rack, .. } => Self::Rack(RackRef::Rack(rack)),
            ParamRef::Effect { device, .. } => Self::Effect(device),
            ParamRef::Out { rack, .. }
            | ParamRef::Send { rack, .. }
            | ParamRef::RackMod { rack, .. }
            | ParamRef::RackModLink { rack, .. } => Self::Rack(rack),
            ParamRef::Macro { index } => Self::Macro(index),
            ParamRef::Node { node, .. } => Self::Node(node),
            ParamRef::Lane { lane, .. } => Self::Lane(lane),
            ParamRef::Placement { placement, .. } => Self::Placement(placement),
            ParamRef::Song { .. } => Self::Song,
            ParamRef::Section { section, .. } => Self::Section(section),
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

impl BounceActionChoice {
    fn edit_field(self) -> Option<DraftField> {
        Some(match self {
            Self::BounceNow => return None,
            Self::EditScope => DraftField::BounceScope,
            Self::EditRange => DraftField::BounceRange,
            Self::EditTarget => DraftField::BounceTarget,
            Self::EditName => DraftField::Name,
            Self::EditCreateLane => DraftField::BounceCreateLane,
        })
    }
}

impl RecordActionChoice {
    fn edit_field(self) -> Option<DraftField> {
        Some(match self {
            Self::RecordNow => return None,
            Self::EditMode => DraftField::RecordMode,
            Self::EditBars => DraftField::RecordBars,
            Self::EditTarget => DraftField::BounceTarget,
            Self::EditName => DraftField::Name,
            Self::EditArrange => DraftField::BounceCreateLane,
        })
    }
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

mod choices;
#[cfg(test)]
mod selection_tests;
use choices::{Candidate, Choice};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PresetChoiceItem {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) category: Option<String>,
    pub(super) is_kit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct SoundForm {
    pub(super) rack: Option<RefChoice>,
    pub(super) rack_name: String,
    pub(super) output: RackRef,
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
    /// Capture the visit once. A moved or removed visit cannot redirect the edit.
    pub(super) instance: Option<Id>,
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
    pub(super) rack_role: RackRole,
    pub(super) rack_output: RackRef,
    pub(super) effect_kind: EffectKindTag,
    pub(super) effect_rack: RackRef,
    pub(super) send_source: Option<Id>,
    pub(super) send_target: Option<RefChoice>,
    pub(super) return_name: String,
    pub(super) send_amount: String,
    pub(super) duck_source: Option<Id>,
    pub(super) duck_target: RackRef,
    pub(super) duck_depth: String,
    pub(super) duck_recovery: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ModulationForm {
    pub(super) node: Option<RefChoice>,
    pub(super) target_node: Option<ModTargetNode>,
    pub(super) target: Option<ParamRef>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct BounceRecordForm {
    pub(super) bounce_action: BounceActionChoice,
    pub(super) scope_kind: BounceScopeKind,
    pub(super) lane: Option<Id>,
    pub(super) node: Option<Id>,
    pub(super) range: String,
    pub(super) target_kind: BounceTargetKind,
    pub(super) zone_rack: Option<Id>,
    pub(super) zone_id: Option<u16>,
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
    pub(super) name: String,
    pub(super) form: WorkflowForm,
    pub(super) input: FormInputState,
}

impl WorkflowForm {
    fn output_mut(&mut self) -> Option<&mut RackRef> {
        match self {
            Self::Mixer(mixer) => Some(&mut mixer.rack_output),
            Self::Sound(sound) | Self::PlacedSound { sound, .. } => Some(&mut sound.output),
            _ => None,
        }
    }

    fn sound_mut(&mut self) -> Option<&mut SoundForm> {
        match self {
            Self::Sound(s) | Self::PlacedSound { sound: s, .. } => Some(s),
            _ => None,
        }
    }

    fn placement_mut(&mut self) -> Option<&mut PlacementForm> {
        match self {
            Self::PlacementOnly(p) | Self::PlacedSound { placement: p, .. } => Some(p),
            _ => None,
        }
    }

    fn section_mut(&mut self) -> Option<&mut SectionForm> {
        match self {
            Self::Section(s) => Some(s),
            _ => None,
        }
    }

    fn mixer_mut(&mut self) -> Option<&mut MixerForm> {
        match self {
            Self::Mixer(m) => Some(m),
            _ => None,
        }
    }

    fn modulation_mut(&mut self) -> Option<&mut ModulationForm> {
        match self {
            Self::Modulation(m) => Some(m),
            _ => None,
        }
    }

    fn capture_mut(&mut self) -> Option<&mut BounceRecordForm> {
        match self {
            Self::Capture(c) => Some(c),
            _ => None,
        }
    }
}

/// True when `lane_id`'s Sound Rack routes into `target` directly or through a Bus chain.
fn lane_routes_to_rack(project: &Project, lane_id: Id, target: RackRef) -> bool {
    let RackRef::Rack(target_id) = target else {
        return false;
    };
    let Some(mut rack_id) = project.lane(lane_id).map(|l| l.rack) else {
        return false;
    };
    for _ in 0..=project.racks.len() {
        if rack_id == target_id {
            return true;
        }
        match project.rack(rack_id).map(|r| r.out.output) {
            Some(RackRef::Rack(next)) => rack_id = next,
            _ => break,
        }
    }
    false
}

/// Preserve exact floating-point input when scaling to percent would round.
fn percent_input(value: f32) -> String {
    let percent = format!("{}%", value * 100.0);
    if crate::param_ops::parse_percent(&percent).is_ok_and(|parsed| parsed == value) {
        percent
    } else {
        value.to_string()
    }
}

fn send_amount_input(project: &Project, source: Option<Id>, target: Option<RefChoice>) -> String {
    let existing = match (source, target) {
        (Some(source), Some(RefChoice::Existing(target))) => project
            .rack(source)
            .and_then(|r| r.out.sends.iter().find(|send| send.target == target)),
        _ => None,
    };
    existing.map_or_else(|| "30%".into(), |send| percent_input(send.amount))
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
        let default_rack_ref = context
            .rack
            .filter(|r| project.rack_ref(*r).is_some())
            .unwrap_or(RackRef::Master);
        let default_voice_rack = context
            .rack
            .and_then(RackRef::id)
            .filter(|&id| project.voice_rack(id).is_some());

        let name = match kind {
            WorkflowKind::Rack => unique_name(
                "Rack",
                project.racks.iter().map(|r| r.name.as_str()),
                MAX_MIXER_NAME_LEN,
            ),
            WorkflowKind::Lane | WorkflowKind::PlacedLane | WorkflowKind::Place => unique_name(
                "Lane",
                project.lanes.iter().map(|l| l.name.as_str()),
                MAX_NAME_LEN,
            ),
            WorkflowKind::EditLaunchable { .. } => String::new(),
            WorkflowKind::FreezeNode(id) => {
                let base = project
                    .node(id)
                    .map_or_else(|| "Node".to_string(), |n| n.display_name());
                unique_name(
                    &format!("{base} frozen"),
                    project.nodes.iter().filter_map(|n| n.name_str()),
                    MAX_NAME_LEN,
                )
            }
            WorkflowKind::Section => unique_name(
                "Section",
                project.sections.iter().map(|s| s.name.as_str()),
                MAX_NAME_LEN,
            ),
            WorkflowKind::EditSection(id) => project
                .sections
                .iter()
                .find(|s| s.id == id)
                .map_or_else(|| "Section".into(), |s| s.name.clone()),
            WorkflowKind::BusRack => unique_name(
                "Bus",
                project.racks.iter().map(|r| r.name.as_str()),
                MAX_MIXER_NAME_LEN,
            ),
            WorkflowKind::Effect | WorkflowKind::Send => String::new(),
            WorkflowKind::Duck => unique_name(
                "Duck",
                project.ducks.iter().map(|d| d.name.as_str()),
                MAX_MIXER_NAME_LEN,
            ),
            WorkflowKind::EditDuck(id) => project
                .ducks
                .iter()
                .find(|d| d.id == id)
                .map_or_else(|| "Duck".into(), |d| d.name.clone()),
            WorkflowKind::Modulation => unique_name(
                "Mod",
                project.modulations.iter().map(|m| m.name.as_str()),
                MAX_NAME_LEN,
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
                .rack(id)
                .map_or_else(|| "Preset".into(), |r| r.name.clone()),
        };

        let bar_map = project.bar_map();
        let snap_bar = |step: u32| (bar_map.snap_bar_down(u64::from(step)) as u32).min(horizon - 1);
        let bar_len_at = |step: u32| bar_map.bar_at_step(u64::from(step)).length_steps;
        let selected_visit = match kind {
            WorkflowKind::EditSection(id) => project
                .instance_at(u64::from(start))
                .filter(|(_, section)| section.id == id)
                .map(|(instance, _)| instance)
                .or_else(|| {
                    project
                        .instances
                        .iter()
                        .filter(|instance| instance.section == id)
                        .min_by_key(|instance| instance.start_step)
                }),
            _ => None,
        };
        let (init_start, init_duration) = match kind {
            WorkflowKind::EditSection(id) => {
                let fallback_bar = bar_len_at(start);
                project
                    .section(id)
                    .map_or((start, fallback_bar.min(horizon - start)), |section| {
                        (
                            selected_visit.map_or(start, |instance| instance.start_step),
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
                        .map(|bpm| bpm.to_string())
                        .unwrap_or_default();
                    let feel_str = s.conductor.feel.map(percent_input).unwrap_or_default();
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

        let init_send_source = match default_rack_ref {
            RackRef::Rack(id) if project.rack(id).is_some_and(|r| r.role().can_send()) => Some(id),
            _ => project
                .racks
                .iter()
                .find(|r| r.role().can_send())
                .map(|r| r.id),
        };
        let init_send_target = context
            .send_target
            .filter(|&id| {
                project
                    .rack(id)
                    .is_some_and(|r| r.role() == RackRole::Return)
            })
            .map(RefChoice::Existing)
            .or_else(|| {
                project
                    .racks
                    .iter()
                    .find(|r| r.role() == RackRole::Return)
                    .map(|r| RefChoice::Existing(r.id))
            })
            .or(Some(RefChoice::New));
        let init_send_amount = send_amount_input(project, init_send_source, init_send_target);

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
                                .rack
                                .filter(|r| project.rack_ref(*r).is_some())
                                .map(ModTargetNode::Rack)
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
                                .racks
                                .first()
                                .map(|r| ModTargetNode::Rack(r.rack_ref()))
                        })
                        .or(Some(ModTargetNode::Rack(RackRef::Master)));
                    let target = match node {
                        Some(ModTargetNode::Macro(index)) => Some(ParamRef::Macro { index }),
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
                        default_rack_ref,
                        "50%".into(),
                        "160ms".into(),
                    )
                },
                |d| {
                    (
                        Some(d.source_lane),
                        d.target,
                        percent_input(d.depth),
                        format!("{}ms", d.recovery_ms),
                    )
                },
            ),
            _ => {
                let target = default_rack_ref;
                let source = context
                    .lane
                    .filter(|&id| {
                        project.lane(id).is_some() && !lane_routes_to_rack(project, id, target)
                    })
                    .or_else(|| {
                        project
                            .lanes
                            .iter()
                            .find(|l| !lane_routes_to_rack(project, l.id, target))
                            .map(|l| l.id)
                    })
                    .or_else(|| context.lane.filter(|&id| project.lane(id).is_some()))
                    .or_else(|| project.lanes.first().map(|l| l.id));
                (source, target, "50%".into(), "160ms".into())
            }
        };

        let initial_field = match kind {
            WorkflowKind::Place => DraftField::Node,
            WorkflowKind::EditLaunchable { .. } => DraftField::Phase,
            WorkflowKind::BusRack => DraftField::RackRole,
            WorkflowKind::Effect => DraftField::EffectKind,
            WorkflowKind::Send => DraftField::SendSource,
            WorkflowKind::Modulation | WorkflowKind::EditModulation(_) => DraftField::ModNode,
            WorkflowKind::ZoneImportFolder(_) => DraftField::SampleFolder,
            WorkflowKind::Bounce => DraftField::BounceAction,
            WorkflowKind::Record => DraftField::RecordAction,
            _ => DraftField::Name,
        };
        let init_preset_category = match kind {
            WorkflowKind::SavePreset(id) => project
                .voice_rack(id)
                .and_then(|r| r.voice_patch())
                .map(crate::App::default_preset_category)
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
        let default_bounce_rack =
            default_voice_rack.or_else(|| project.voice_racks().next().map(|r| r.id));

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
            rack: if kind == WorkflowKind::PlacedLane {
                Some(RefChoice::New)
            } else {
                default_voice_rack
                    .map(RefChoice::Existing)
                    .or(Some(RefChoice::New))
            },
            rack_name: String::new(),
            output: RackRef::Master,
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
            node: if kind == WorkflowKind::PlacedLane {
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
            WorkflowKind::Rack
            | WorkflowKind::ZoneImportFolder(_)
            | WorkflowKind::SavePreset(_) => WorkflowForm::Sound(Box::new(build_sound_form())),
            WorkflowKind::EditLaunchable { .. } | WorkflowKind::FreezeNode(_) => {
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
                    instance: selected_visit.map(|visit| visit.id),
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
            WorkflowKind::BusRack
            | WorkflowKind::Effect
            | WorkflowKind::Send
            | WorkflowKind::Duck
            | WorkflowKind::EditDuck(_) => WorkflowForm::Mixer(MixerForm {
                rack_role: RackRole::Bus,
                rack_output: RackRef::Master,
                effect_kind: EffectKindTag::Eq,
                effect_rack: default_rack_ref,
                send_source: init_send_source,
                send_target: init_send_target,
                return_name: String::new(),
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
                    range: format!("1..{}", project.bars.get()),
                    target_kind: BounceTargetKind::NewSampler,
                    zone_rack: default_bounce_rack,
                    zone_id: None,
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
            name,
            form,
            input: FormInputState {
                query: String::new(),
                searching: false,
                replace_on_type: true,
                name_edited: matches!(
                    kind,
                    WorkflowKind::EditSection(_)
                        | WorkflowKind::EditDuck(_)
                        | WorkflowKind::EditModulation(_)
                        | WorkflowKind::FreezeNode(_)
                ),
                duration_edited: matches!(kind, WorkflowKind::EditSection(_)),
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
            WorkflowForm::Sound(_) => &[DraftField::Rack, DraftField::RackOutput],
            WorkflowForm::PlacementOnly(_) => &[DraftField::Node],
            WorkflowForm::PlacedSound { .. } => {
                &[DraftField::Node, DraftField::Rack, DraftField::Lane]
            }
            WorkflowForm::Section(_) => &[DraftField::SectionHarmony],
            WorkflowForm::Mixer(_) => &[
                DraftField::RackOutput,
                DraftField::EffectRack,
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
                DraftField::BounceZoneRack,
                DraftField::BounceZone,
            ],
        };
        for &field in initial_fields {
            self.initialize_selection(project, field);
        }
    }

    pub(super) fn sound(&self) -> Option<&SoundForm> {
        match &self.form {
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

    pub(super) fn section(&self) -> Option<&SectionForm> {
        match &self.form {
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

    pub(super) fn modulation(&self) -> Option<&ModulationForm> {
        match &self.form {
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

    pub fn rack_with_sample(
        project: &Project,
        context: WorkflowContext,
        path: String,
        label: String,
        presets: &PresetCatalog,
    ) -> Self {
        let mut draft = Self::new(WorkflowKind::Rack, project, context, presets);
        if let Some(sound) = draft.form.sound_mut() {
            sound.rack_template = RackTemplate::Sampler;
            sound.sampler_source = SamplerSourceChoice::SelectedSample;
            sound.sample = Some((path, label.clone()));
        }
        draft.name = unique_name(
            &label,
            project.racks.iter().map(|r| r.name.as_str()),
            MAX_MIXER_NAME_LEN,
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
        if let Some(capture) = draft.form.capture_mut() {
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
        if let Some(capture) = draft.form.capture_mut() {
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
        use crate::bounce::BounceTarget;
        let Some(capture) = self.form.capture_mut() else {
            return;
        };
        let name = match target {
            BounceTarget::NewSampler => {
                capture.target_kind = BounceTargetKind::NewSampler;
                None
            }
            BounceTarget::ReplaceZone {
                rack,
                zone_id,
                zone_name,
            } => {
                capture.zone_rack = Some(rack);
                capture.zone_id = Some(zone_id);
                capture.target_kind = BounceTargetKind::ReplaceZone;
                zone_name
            }
            BounceTarget::NewZone {
                rack,
                midi,
                zone_name,
            } => {
                capture.zone_rack = Some(rack);
                capture.zone_midi = note_name(midi);
                capture.target_kind = BounceTargetKind::NewZoneMidi;
                zone_name
            }
        };
        if let Some(name) = name {
            self.name = name;
        }
    }

    pub fn kind(&self) -> WorkflowKind {
        self.kind
    }

    pub fn active_field(&self) -> DraftField {
        self.field
    }

    pub fn set_sample_folder(&mut self, folder: String) {
        if let Some(sound) = self.form.sound_mut() {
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
        format!("{} · staged Sampler", self.rack_name(project))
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
        if let Some(sound) = self.form.sound_mut() {
            sound.sample = Some((path, label.clone()));
            sound.rack_template = RackTemplate::Sampler;
            sound.sampler_source = SamplerSourceChoice::SelectedSample;
        }
        self.input.error = None;
        if self.kind == WorkflowKind::Rack && !self.input.name_edited {
            self.name = unique_name(
                &label,
                project.racks.iter().map(|r| r.name.as_str()),
                MAX_MIXER_NAME_LEN,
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
        if key.code == crate::commands::dialog::CANCEL {
            if self.input.searching || (is_picker(self.field) && !self.input.query.is_empty()) {
                self.input.clear_search();
                self.ensure_reference(project, self.field);
                return WorkflowOutcome::Continue;
            }
            return WorkflowOutcome::Cancel;
        }
        if key.kind == KeyEventKind::Repeat
            && matches!(
                key.code,
                crate::commands::dialog::ACCEPT | crate::commands::dialog::BACK
            )
        {
            return WorkflowOutcome::Continue;
        }
        if key.code == crate::commands::dialog::BACK {
            self.previous(project);
            return WorkflowOutcome::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                crate::commands::COMMIT_ENTRY => return self.commit_defaults(project),
                KeyCode::Char('f') if self.field == DraftField::SampleFolder => {
                    return WorkflowOutcome::BrowseFolder;
                }
                crate::commands::CLEAR_TEXT => {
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
                    crate::commands::dialog::ACCEPT | crate::commands::dialog::ADVANCE => {
                        self.input.searching = false;
                        return WorkflowOutcome::Continue;
                    }
                    KeyCode::Char(c) if !c.is_control() => self.input.push_query_char(c),
                    KeyCode::Backspace => {
                        self.input.query.pop();
                    }
                    crate::commands::dialog::PREVIOUS => {
                        self.move_choice(project, -1);
                        return WorkflowOutcome::Continue;
                    }
                    crate::commands::dialog::NEXT => {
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
                crate::commands::dialog::FILTER => {
                    self.input.begin_search();
                }
                crate::commands::dialog::NEXT => self.move_choice(project, 1),
                crate::commands::dialog::PREVIOUS => self.move_choice(project, -1),
                KeyCode::Char('A')
                    if matches!(
                        self.field,
                        DraftField::Preset | DraftField::Sample | DraftField::KitSource
                    ) =>
                {
                    if let Err(error) = self.validate_field(project, self.field) {
                        self.input.error = Some(error.to_string());
                        return WorkflowOutcome::Continue;
                    }
                    let Some(sound) = self.sound() else {
                        return WorkflowOutcome::Continue;
                    };
                    let id = match (&self.field, &sound.sampler_source, &sound.kit_source) {
                        (DraftField::Preset, _, _) => sound.preset.clone(),
                        (DraftField::Sample, SamplerSourceChoice::Preset(id), _)
                        | (DraftField::KitSource, _, KitSourceChoice::Preset(id)) => {
                            Some(id.clone())
                        }
                        _ => return WorkflowOutcome::Continue,
                    };
                    return WorkflowOutcome::AuditionPreset(id);
                }
                crate::commands::dialog::ACCEPT => return self.advance(project),
                KeyCode::Backspace => self.previous(project),
                KeyCode::Char(c) if key.kind != KeyEventKind::Repeat => {
                    if let Some(candidate) = self
                        .choices(project, self.field)
                        .into_iter()
                        .find(|p| p.view.key == Some(c.to_ascii_lowercase()))
                    {
                        if self.set_choice(project, candidate.choice) {
                            return self.advance(project);
                        }
                    }
                }
                _ => {}
            }
            return WorkflowOutcome::Continue;
        }
        match key.code {
            crate::commands::dialog::ACCEPT => self.advance(project),
            KeyCode::Backspace => {
                let field = self.field;
                if let Some((text, input)) = self.text_and_input_mut() {
                    input.backspace_text(text, is_name(field));
                }
                WorkflowOutcome::Continue
            }
            KeyCode::Char(c) if !c.is_control() => {
                let field = self.field;
                const MAX_FOLDER_CHARS: usize = 512;
                const MAX_VALUE_CHARS: usize = 48;
                let max = match field {
                    DraftField::SampleFolder => MAX_FOLDER_CHARS,
                    f if is_name(f) => self.name_limit(f),
                    _ => MAX_VALUE_CHARS,
                };
                if let Some((text, input)) = self.text_and_input_mut() {
                    input.push_text_char(text, c, max);
                    if field == DraftField::Name {
                        input.name_edited = true;
                    }
                    if field == DraftField::Duration {
                        input.duration_edited = true;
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
            WorkflowKind::Rack => {
                fields.push(Name);
                self.rack_fields(&mut fields);
                fields.push(RackOutput);
            }
            WorkflowKind::Lane => {
                fields.push(Name);
                self.lane_voice_and_rack_fields(&mut fields);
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
                    self.lane_voice_and_rack_fields(&mut fields);
                }
                fields.extend([Start, Duration, Phase, Offset]);
            }
            WorkflowKind::PlacedLane => {
                fields.push(Name);
                fields.push(Node);
                if self.placement().and_then(|p| p.node) == Some(RefChoice::New) {
                    fields.push(NodeLength);
                }
                self.lane_voice_and_rack_fields(&mut fields);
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
            WorkflowKind::BusRack => {
                fields.extend([RackRole, Name]);
                if self.mixer().map(|m| m.rack_role) != Some(cadence_core::mixer::RackRole::Return)
                {
                    fields.push(RackOutput);
                }
            }
            WorkflowKind::Effect => {
                fields.extend([EffectKind, EffectRack]);
            }
            WorkflowKind::Send => {
                fields.extend([SendSource, SendTarget]);
                if self.mixer().and_then(|m| m.send_target) == Some(RefChoice::New) {
                    fields.push(ReturnName);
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
            WorkflowKind::Bounce | WorkflowKind::Record => {
                if let Some(capture) = self.capture() {
                    if self.kind == WorkflowKind::Bounce {
                        fields.extend([
                            BounceAction,
                            BounceScope,
                            match capture.scope_kind {
                                BounceScopeKind::Lane => BounceLane,
                                BounceScopeKind::Node => BounceNode,
                                BounceScopeKind::Range => BounceRange,
                            },
                        ]);
                    } else {
                        fields.extend([RecordAction, RecordMode]);
                        if capture.record_mode != crate::recording::RecordingMode::Free {
                            fields.push(RecordBars);
                        }
                    }
                    fields.push(BounceTarget);
                    match capture.target_kind {
                        BounceTargetKind::NewSampler => {}
                        BounceTargetKind::ReplaceZone => {
                            fields.extend([BounceZoneRack, BounceZone])
                        }
                        BounceTargetKind::NewZoneMidi => {
                            fields.extend([BounceZoneRack, BounceZoneMidi])
                        }
                    }
                    fields.extend([Name, BounceCreateLane]);
                }
            }
        }
        fields
    }

    fn lane_voice_and_rack_fields(&self, fields: &mut Vec<DraftField>) {
        use DraftField::*;
        fields.push(Rack);
        if self.sound().and_then(|s| s.rack) == Some(RefChoice::New) {
            fields.push(RackName);
            self.rack_fields(fields);
        }
        fields.extend([VoiceTranspose, VoiceDynamics]);
    }

    fn rack_fields(&self, fields: &mut Vec<DraftField>) {
        use DraftField::*;
        let Some(sound) = self.sound() else {
            return;
        };
        fields.push(RackTemplate);
        match sound.rack_template {
            cadence_core::rack::RackTemplate::Synth | cadence_core::rack::RackTemplate::Modular => {
                fields.push(Preset)
            }
            cadence_core::rack::RackTemplate::Sampler => fields.push(Sample),
            cadence_core::rack::RackTemplate::Kit | cadence_core::rack::RackTemplate::SynthKit => {
                fields.push(KitSource);
                if sound.kit_source == KitSourceChoice::Folder {
                    fields.push(SampleFolder);
                }
            }
        }
    }

    pub(super) fn enter(&mut self, project: &Project, field: DraftField) {
        self.field = field;
        self.input.clear_search();
        self.initialize_selection(project, field);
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
        // Advancing can reveal new fields, so track actual visits instead of a fixed form length.
        let mut visited = std::collections::HashSet::new();
        while visited.insert(self.field) {
            match self.advance(project) {
                WorkflowOutcome::Continue if self.input.error.is_none() => {}
                outcome => return outcome,
            }
        }
        self.input.error = Some(format!("Could not advance past {}", self.field.label()));
        WorkflowOutcome::Continue
    }

    fn submit_plan(&mut self, project: &Project) -> WorkflowOutcome {
        match self.plan(project) {
            Ok(plan) => WorkflowOutcome::Submit(Box::new(plan)),
            Err(e) => {
                self.input.error = Some(e.to_string());
                WorkflowOutcome::Continue
            }
        }
    }

    fn advance(&mut self, project: &Project) -> WorkflowOutcome {
        // A filtered-out action must not open another field or the sample browser.
        if let Err(e) = self.validate_field(project, self.field) {
            self.input.error = Some(e.to_string());
            return WorkflowOutcome::Continue;
        }
        if matches!(
            self.field,
            DraftField::BounceAction | DraftField::RecordAction
        ) {
            let field = self.field;
            if let Some(capture) = self.form.capture_mut() {
                let edit = match field {
                    DraftField::BounceAction => capture.bounce_action.edit_field(),
                    DraftField::RecordAction => capture.record_action.edit_field(),
                    _ => None,
                };
                let Some(next) = edit else {
                    return self.submit_plan(project);
                };
                if next == DraftField::BounceRange {
                    capture.scope_kind = BounceScopeKind::Range;
                }
                if next == DraftField::RecordBars
                    && capture.record_mode == crate::recording::RecordingMode::Free
                {
                    capture.record_mode = crate::recording::RecordingMode::Quantized;
                }
                self.enter(project, next);
                return WorkflowOutcome::Continue;
            }
        }
        if self.field == DraftField::Sample
            && self.sound().map(|s| &s.sampler_source) == Some(&SamplerSourceChoice::Browse)
        {
            return WorkflowOutcome::ChooseSample;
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
            self.submit_plan(project)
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
            DraftField::RackName => self.sound().map(|s| s.rack_name.as_str()),
            DraftField::ReturnName => self.mixer().map(|m| m.return_name.as_str()),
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
        let field = self.field;
        let name = &mut self.name;
        let form = &mut self.form;
        let input = &mut self.input;
        let text =
            match field {
                DraftField::Name => name,
                DraftField::RackName => &mut form.sound_mut()?.rack_name,
                DraftField::ReturnName => &mut form.mixer_mut()?.return_name,
                DraftField::LaneName => &mut form.placement_mut()?.lane_name,
                DraftField::NodeLength => &mut form.placement_mut()?.node_length,
                DraftField::VoiceTranspose => &mut form.placement_mut()?.voice_transpose,
                DraftField::VoiceDynamics => &mut form.placement_mut()?.voice_dynamics,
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
                DraftField::SectionKey => &mut form.section_mut()?.key,
                DraftField::SectionTempo => &mut form.section_mut()?.tempo,
                DraftField::SectionFeel => &mut form.section_mut()?.feel,
                DraftField::SectionTimeSignature => &mut form.section_mut()?.time_signature,
                DraftField::Offset => &mut form.placement_mut()?.offset,
                DraftField::SampleFolder => &mut form.sound_mut()?.sample_folder,
                DraftField::SendAmount => &mut form.mixer_mut()?.send_amount,
                DraftField::DuckDepth => &mut form.mixer_mut()?.duck_depth,
                DraftField::DuckRecovery => &mut form.mixer_mut()?.duck_recovery,
                DraftField::BounceRange => &mut form.capture_mut()?.range,
                DraftField::BounceZoneMidi => &mut form.capture_mut()?.zone_midi,
                DraftField::RecordBars => &mut form.capture_mut()?.record_bars,
                _ => return None,
            };
        Some((text, input))
    }

    pub(super) fn reference(&self, field: DraftField) -> Option<RefChoice> {
        match self.selected_choice(field)? {
            Choice::Node(reference)
            | Choice::Rack(reference)
            | Choice::Lane(reference)
            | Choice::SendTarget(reference)
            | Choice::ModNode(reference) => Some(reference),
            _ => None,
        }
    }

    pub(super) fn field_label(&self, field: DraftField) -> &'static str {
        match (self.kind, field) {
            (WorkflowKind::Record, DraftField::BounceCreateLane) => "Place in Arrange",
            (WorkflowKind::Record, DraftField::BounceTarget) => "Record target",
            _ => field.label(),
        }
    }

    /// Resolve against the actual filtered choices, so navigation, validation and
    /// the visible cursor all agree when the query hides the previous selection.
    pub(super) fn selected_index(
        &self,
        field: DraftField,
        candidates: &[Candidate],
    ) -> Option<usize> {
        let selected = self.selected_choice(field)?;
        candidates
            .iter()
            .position(|candidate| candidate.choice == selected)
    }

    /// Store the typed selection before refreshing fields whose choices depend on it.
    fn set_choice(&mut self, project: &Project, choice: Choice) -> bool {
        let Some((field, changed)) = self.store(choice) else {
            self.input.error = Some("This field is no longer available".into());
            return false;
        };
        self.input.error = None;
        if !changed {
            return true;
        }
        match field {
            DraftField::ModTarget => {
                self.clear_selection(DraftField::ModParam);
                self.ensure_reference(project, DraftField::ModParam);
            }
            DraftField::Sample => {
                if let Some(sound) = self.form.sound_mut() {
                    if matches!(
                        sound.sampler_source,
                        SamplerSourceChoice::Blank | SamplerSourceChoice::Preset(_)
                    ) {
                        sound.sample = None;
                    }
                }
            }
            DraftField::RackRole
                if !self.input.name_edited && self.kind == WorkflowKind::BusRack =>
            {
                if let Some(mixer) = self.mixer() {
                    self.name = unique_name(
                        mixer.rack_role.label(),
                        project.racks.iter().map(|r| r.name.as_str()),
                        MAX_MIXER_NAME_LEN,
                    );
                }
            }
            DraftField::SendSource | DraftField::SendTarget => {
                if let Some(mixer) = self.form.mixer_mut() {
                    mixer.send_amount =
                        send_amount_input(project, mixer.send_source, mixer.send_target);
                }
            }
            DraftField::BounceZoneRack => {
                self.clear_selection(DraftField::BounceZone);
                self.ensure_reference(project, DraftField::BounceZone);
            }
            DraftField::RecordMode => {
                if let Some(c) = self.form.capture_mut() {
                    if c.record_mode == crate::recording::RecordingMode::Free {
                        c.create_lane = false;
                    } else if c.target_kind == BounceTargetKind::NewSampler {
                        c.create_lane = true;
                    }
                }
            }
            _ => {}
        }
        true
    }

    pub(crate) fn select_candidate_row(&mut self, project: &Project, row: usize) -> bool {
        if !is_picker(self.field) {
            return false;
        }
        let Some(candidate) = self.choices(project, self.field).into_iter().nth(row) else {
            return false;
        };
        self.input.searching = false;
        self.set_choice(project, candidate.choice)
    }

    fn move_choice(&mut self, project: &Project, delta: isize) {
        let choices = self.choices(project, self.field);
        if choices.is_empty() {
            return;
        }
        let next = self.selected_index(self.field, &choices).map_or(0, |at| {
            (at as isize + delta).clamp(0, choices.len() as isize - 1) as usize
        });
        self.set_choice(project, choices[next].choice.clone());
    }

    /// Advancing to a picker must keep a selected identity even if it disappeared
    /// while the sheet was open. Acceptance will then ask for an explicit choice.
    fn initialize_selection(&mut self, project: &Project, field: DraftField) {
        if self.selected_choice(field).is_none() {
            self.ensure_reference(project, field);
        }
    }

    fn ensure_reference(&mut self, project: &Project, field: DraftField) {
        if !is_picker(field) {
            return;
        }
        let choices = self.choices(project, field);
        if self.selected_index(field, &choices).is_none() {
            if let Some(first) = choices.into_iter().next() {
                self.set_choice(project, first.choice);
            } else {
                self.clear_selection(field);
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

            let first_rack = project.voice_racks().next().unwrap().id;
            let mut lane = WorkflowDraft::new(
                WorkflowKind::Lane,
                &project,
                WorkflowContext {
                    rack: Some(RackRef::Rack(first_rack)),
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
        assert!(summary.contains(&crate::commands::performance::sections(
            crate::KeyModifiers::ALT
        )));
        assert!(summary.contains("128 BPM"));
        assert!(summary.contains("straight"));
        assert!(summary.contains("7/8"));
    }

    #[test]
    fn modulation_workflow_targets_score_and_sound_param_addresses() {
        let project = Project::demo();
        let presets = PresetCatalog::empty();
        let lane_id = project.lanes[0].id;
        let lane_target = ParamRef::Lane {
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

        let song_target = ParamRef::Song {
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
    fn rack_modulator_and_link_targets_survive_accepting_the_sheet() {
        use cadence_core::mixer::{OutParam, RackModLink, RackModTarget, RackModulator};
        let mut project = Project::demo();
        let lfo = RackModulator::lfo(1, "Pulse");
        let rate = lfo.kind.params()[0];
        project.master.modulators = vec![lfo];
        project.master.mod_links = vec![RackModLink::new(
            2,
            1,
            RackModTarget::Out {
                param: OutParam::Pan,
            },
            0.25,
        )];
        for address in [
            ParamRef::RackMod {
                rack: RackRef::Master,
                modulator: 1,
                param: rate,
            },
            ParamRef::RackModLink {
                rack: RackRef::Master,
                link: 2,
            },
        ] {
            let mut draft = WorkflowDraft::new(
                WorkflowKind::Modulation,
                &project,
                WorkflowContext {
                    mod_target: Some(address),
                    ..Default::default()
                },
                &PresetCatalog::empty(),
            );
            let mut missing = draft.clone();
            let WorkflowOutcome::Submit(plan) = ctrl_enter(&mut draft, &project) else {
                panic!("could not author modulation: {:?}", draft.input.error)
            };
            assert!(matches!(*plan, WorkflowPlan::Modulation { target, .. } if target == address));
            let mut changed = project.clone();
            changed.master.mod_links.clear();
            changed.master.modulators.clear();
            assert!(matches!(
                ctrl_enter(&mut missing, &changed),
                WorkflowOutcome::Continue
            ));
            assert_eq!(missing.field, DraftField::ModParam);
            assert!(missing.input.error.is_some());
        }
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
    fn displayed_workflow_candidates_select_the_payload_validated_for_the_plan() {
        let project = Project::demo();
        let presets = PresetCatalog::empty();
        let rack = project.voice_racks().next().unwrap().id;
        let context = WorkflowContext::default();
        let mut forms = vec![
            WorkflowKind::Lane,
            WorkflowKind::Place,
            WorkflowKind::PlacedLane,
            WorkflowKind::Rack,
            WorkflowKind::Section,
            WorkflowKind::BusRack,
            WorkflowKind::Effect,
            WorkflowKind::Send,
            WorkflowKind::Duck,
            WorkflowKind::Modulation,
            WorkflowKind::SavePreset(rack),
            WorkflowKind::Bounce,
            WorkflowKind::Record,
        ]
        .into_iter()
        .map(|kind| WorkflowDraft::new(kind, &project, context, &presets))
        .collect::<Vec<_>>();
        for template in [
            RackTemplate::Sampler,
            RackTemplate::Kit,
            RackTemplate::Modular,
        ] {
            let mut form = WorkflowDraft::new(WorkflowKind::Rack, &project, context, &presets);
            form.set_choice(&project, Choice::RackTemplate(template));
            forms.push(form);
        }
        for scope in [BounceScopeKind::Lane, BounceScopeKind::Node] {
            let mut form = WorkflowDraft::new(WorkflowKind::Bounce, &project, context, &presets);
            form.set_choice(&project, Choice::BounceScope(scope));
            form.set_choice(
                &project,
                Choice::BounceTarget(BounceTargetKind::ReplaceZone),
            );
            forms.push(form);
        }
        let mut reordered = project.clone();
        reordered.racks.reverse();
        reordered.lanes.reverse();
        reordered.nodes.reverse();
        reordered.sections.reverse();
        let mut exercised = std::collections::HashSet::new();
        for mut draft in forms {
            for field in draft.fields().into_iter().filter(|field| is_picker(*field)) {
                draft.enter(&project, field);
                let visible = draft.choices(&project, field);
                let projected = draft.view(&project);
                assert_eq!(projected.candidates.len(), visible.len());
                assert_eq!(
                    projected.field_label,
                    projected
                        .fields
                        .iter()
                        .find(|row| row.active)
                        .unwrap()
                        .label
                );
                for (row, candidate) in visible.iter().enumerate() {
                    exercised.insert(field);
                    assert_eq!(projected.candidates[row], candidate.view);
                    let mut picked = draft.clone();
                    assert!(picked.select_candidate_row(&project, row));
                    assert_eq!(
                        picked.selected_choice(field).as_ref(),
                        Some(&candidate.choice),
                        "{:?} {field:?} row {row}",
                        draft.kind
                    );
                    let after = picked.view(&project);
                    let selected = after.selected.expect("selected candidate remains visible");
                    assert_eq!(
                        &after.candidates[selected].label, &candidate.view.label,
                        "{field:?} selected label changed"
                    );
                    picked
                        .validate_field(&project, field)
                        .unwrap_or_else(|error| {
                            panic!("{field:?}: {:?} - {error}", candidate.choice)
                        });
                    let rows = picked.choices(&reordered, field);
                    let index = picked.selected_index(field, &rows).unwrap();
                    assert_eq!(rows[index].choice, candidate.choice);
                    picked.input.query = "no matching candidate".into();
                    assert!(picked.view(&reordered).selected.is_none());
                    assert!(matches!(
                        ctrl_enter(&mut picked, &reordered),
                        WorkflowOutcome::Continue
                    ));
                    assert_eq!(picked.field, field);
                    assert!(picked.input.error.is_some());
                }
                let before = draft.clone();
                assert!(!draft.select_candidate_row(&project, visible.len()));
                assert_eq!(draft, before);
            }
        }
        assert_eq!(
            exercised,
            DraftField::ALL
                .into_iter()
                .filter(|field| field.picker_input().is_some())
                .collect()
        );
    }

    #[test]
    fn replace_zone_tracks_its_identity_when_the_patch_is_reordered() {
        use crate::bounce::{BounceScope, BounceTarget};
        let mut project = Project::demo();
        let rack = project.voice_racks().next().unwrap().id;
        let patch = project
            .voice_rack_mut(rack)
            .unwrap()
            .voice_patch_mut()
            .unwrap();
        let zone_id = patch.zones[0].id;
        let mut other = patch.zones[0].clone();
        other.id = patch.zones.iter().map(|z| z.id).max().unwrap() + 1;
        other.name = "Other".into();
        patch.zones.insert(1, other);
        let mut draft = WorkflowDraft::bounce(
            &project,
            WorkflowContext::default(),
            BounceScope::Range {
                start_bar: 1,
                end_bar: 1,
            },
            BounceTarget::ReplaceZone {
                rack,
                zone_id,
                zone_name: None,
            },
            &PresetCatalog::empty(),
        );
        let patch = project
            .voice_rack_mut(rack)
            .unwrap()
            .voice_patch_mut()
            .unwrap();
        patch.zones.swap(0, 1);
        assert!(matches!(
            draft.plan(&project).unwrap(),
            WorkflowPlan::Bounce {
                target: BounceTarget::ReplaceZone {
                    zone_id:id,
                    ..
                },
                ..
            } if id==zone_id
        ));
        project
            .voice_rack_mut(rack)
            .unwrap()
            .voice_patch_mut()
            .unwrap()
            .zones
            .remove(1);
        assert!(draft.plan(&project).is_err());
        assert!(matches!(
            ctrl_enter(&mut draft, &project),
            WorkflowOutcome::Continue
        ));
        assert!(draft.input.error.is_some());
    }

    #[test]
    fn rack_name_limit_is_checked_before_publishing_a_workflow_plan() {
        let project = Project::demo();
        let mut draft = WorkflowDraft::new(
            WorkflowKind::Rack,
            &project,
            WorkflowContext::default(),
            &PresetCatalog::empty(),
        );
        draft.name = "é".repeat(MAX_MIXER_NAME_LEN);
        assert!(draft.plan(&project).is_ok());
        draft.name.push('x');
        assert!(draft.validate_field(&project, DraftField::Name).is_err());
        assert!(draft.plan(&project).is_err());
    }

    #[test]
    fn filtered_out_record_action_cannot_redirect_the_sheet_on_commit() {
        let project = Project::demo();
        let mut draft = WorkflowDraft::new(
            WorkflowKind::Record,
            &project,
            WorkflowContext::default(),
            &PresetCatalog::empty(),
        );
        draft.set_choice(&project, Choice::RecordAction(RecordActionChoice::EditName));
        draft.input.searching = true;
        draft.input.query = "no matching source".into();
        assert!(draft.view(&project).candidates.is_empty());
        assert!(matches!(
            ctrl_enter(&mut draft, &project),
            WorkflowOutcome::Continue
        ));
        assert_eq!(draft.field, DraftField::RecordAction);
        assert!(draft.input.error.is_some());
    }

    #[test]
    fn browsing_requires_a_sample_or_an_explicit_blank_sampler() {
        let project = Project::demo();
        let mut draft = WorkflowDraft::new(
            WorkflowKind::Rack,
            &project,
            WorkflowContext::default(),
            &PresetCatalog::empty(),
        );
        draft.set_choice(&project, Choice::RackTemplate(RackTemplate::Sampler));
        draft.enter(&project, DraftField::Sample);
        let select_source = |draft: &mut WorkflowDraft, source| {
            let target = Choice::Sample(source);
            let index = draft
                .choices(&project, DraftField::Sample)
                .iter()
                .position(|candidate| candidate.choice == target)
                .unwrap();
            assert!(draft.select_candidate_row(&project, index));
        };
        select_source(&mut draft, SamplerSourceChoice::Browse);
        assert!(matches!(
            draft.advance(&project),
            WorkflowOutcome::ChooseSample
        ));
        assert!(draft.plan(&project).is_err());
        select_source(&mut draft, SamplerSourceChoice::Blank);
        assert!(matches!(
            draft.plan(&project).unwrap(),
            WorkflowPlan::Rack(RackSpec {
                sound: SoundChoice::Template(RackTemplate::Sampler),
                ..
            })
        ));
    }

    #[test]
    fn free_recording_ignores_hidden_length_and_restores_it_when_quantized() {
        use crate::recording::RecordingMode;
        let project = Project::demo();
        let mut draft = WorkflowDraft::new(
            WorkflowKind::Record,
            &project,
            WorkflowContext::default(),
            &PresetCatalog::empty(),
        );
        draft.form.capture_mut().unwrap().record_bars = "4 bars".into();
        draft.set_choice(&project, Choice::RecordMode(RecordingMode::Free));
        assert!(!draft.fields().contains(&DraftField::RecordBars));
        assert!(matches!(
            draft.plan(&project).unwrap(),
            WorkflowPlan::Record {
                mode: RecordingMode::Free,
                bars: None,
                ..
            }
        ));
        draft.set_choice(&project, Choice::RecordMode(RecordingMode::Quantized));
        assert!(draft.fields().contains(&DraftField::RecordBars));
        assert!(matches!(
            draft.plan(&project).unwrap(),
            WorkflowPlan::Record { bars: Some(4), .. }
        ));
        draft.form.capture_mut().unwrap().record_bars = "65 bars".into();
        assert!(draft
            .validate_field(&project, DraftField::RecordBars)
            .is_err());
        assert!(draft.plan(&project).is_err());
    }

    #[test]
    fn workflow_draft_owns_exclusive_form_variant_per_workflow_kind() {
        let project = Project::demo();
        let presets = PresetCatalog::empty();
        let ctx = WorkflowContext::default();
        let node_id = project.nodes[0].id;

        let sound = WorkflowDraft::new(WorkflowKind::Rack, &project, ctx, &presets);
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
    }
}
