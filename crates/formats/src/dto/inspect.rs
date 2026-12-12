//! Shared read-only inspection, arrangement-key, and sample-diagnostic DTOs for edge clients.
use super::NoteEventDto;
use cadence_core::arrangement_view::{
    ArrangementInspection, ArrangementNote, EventKey, SourcePoint,
};
use cadence_core::assets::SampleIssue;
use cadence_core::material::{Consumer, Id, NodeValue, PreviewStep};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventKeyDto {
    pub placement: Id,
    pub song_step: u32,
    pub sub_step: u16,
    pub tone: u8,
}

impl From<EventKey> for EventKeyDto {
    fn from(k: EventKey) -> Self {
        Self {
            placement: k.placement,
            song_step: k.song_step,
            sub_step: k.sub_step,
            tone: k.tone,
        }
    }
}

impl From<EventKeyDto> for EventKey {
    fn from(k: EventKeyDto) -> Self {
        Self {
            placement: k.placement,
            song_step: k.song_step,
            sub_step: k.sub_step,
            tone: k.tone,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleIssueDto {
    pub rack_id: u64,
    pub zone_id: u16,
    pub module_id: u16,
    pub rack_name: String,
    pub path: Option<String>,
    pub message: String,
}

impl From<&SampleIssue> for SampleIssueDto {
    fn from(s: &SampleIssue) -> Self {
        Self {
            rack_id: s.key.rack_id,
            zone_id: s.key.zone_id,
            module_id: s.key.module_id,
            rack_name: s.rack_name.clone(),
            path: s.path.clone(),
            message: s.message.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConsumerDto {
    pub kind: String,
    pub id: Id,
    pub name: String,
}

impl From<&Consumer> for ConsumerDto {
    fn from(c: &Consumer) -> Self {
        Self {
            kind: c.kind.clone(),
            id: c.id,
            name: c.name.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum NodeValueDto {
    Notes(Vec<NoteEventDto>),
    Rhythm(bool),
    Value(f32),
}

impl From<&NodeValue> for NodeValueDto {
    fn from(v: &NodeValue) -> Self {
        match v {
            NodeValue::Notes(events) => {
                Self::Notes(events.iter().map(NoteEventDto::from).collect())
            }
            NodeValue::Rhythm(active) => Self::Rhythm(*active),
            NodeValue::Value(x) => Self::Value(*x),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PreviewStepDto {
    pub time: i64,
    pub value: NodeValueDto,
}

impl From<&PreviewStep> for PreviewStepDto {
    fn from(s: &PreviewStep) -> Self {
        Self {
            time: s.time,
            value: NodeValueDto::from(&s.value),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ArrangementNoteDto {
    pub key: EventKeyDto,
    pub offset: f32,
    pub lane: Id,
    pub node: Id,
    pub rack: Id,
    pub local_step: u32,
    pub pattern_time: i64,
    pub source_step: usize,
    pub midi: u8,
    pub velocity: f32,
    pub gate: f32,
    pub local_exception: bool,
    pub rack_muted: bool,
}

impl From<&ArrangementNote> for ArrangementNoteDto {
    fn from(n: &ArrangementNote) -> Self {
        Self {
            key: EventKeyDto::from(n.key),
            offset: n.offset,
            lane: n.lane,
            node: n.node,
            rack: n.rack,
            local_step: n.local_step,
            pattern_time: n.pattern_time,
            source_step: n.source_step,
            midi: n.midi,
            velocity: n.velocity,
            gate: n.gate,
            local_exception: n.local_exception,
            rack_muted: n.rack_muted,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SourcePointDto {
    pub node: Id,
    pub parent: Option<Id>,
    pub role: String,
    pub depth: usize,
    pub time: i64,
    pub step: usize,
    pub period: usize,
    pub value: NodeValueDto,
    pub displaced: bool,
    pub reference_only: bool,
}

impl From<&SourcePoint> for SourcePointDto {
    fn from(s: &SourcePoint) -> Self {
        Self {
            node: s.node,
            parent: s.parent,
            role: s.role.clone(),
            depth: s.depth,
            time: s.time,
            step: s.step,
            period: s.period,
            value: NodeValueDto::from(&s.value),
            displaced: s.displaced,
            reference_only: s.reference_only,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ArrangementInspectionDto {
    pub note: ArrangementNoteDto,
    pub sources: Vec<SourcePointDto>,
}

impl From<&ArrangementInspection> for ArrangementInspectionDto {
    fn from(i: &ArrangementInspection) -> Self {
        Self {
            note: ArrangementNoteDto::from(&i.note),
            sources: i.sources.iter().map(SourcePointDto::from).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlWarningKindDto {
    DuplicateTarget { resolved: String },
    ExceedsMaxLinks { limit: usize },
    Unresolved,
    Ambiguous { matches: Vec<String> },
}

impl From<&cadence_core::material::ControlWarningKind> for ControlWarningKindDto {
    fn from(kind: &cadence_core::material::ControlWarningKind) -> Self {
        use cadence_core::material::ControlWarningKind;
        match kind {
            ControlWarningKind::DuplicateTarget { resolved } => Self::DuplicateTarget {
                resolved: resolved.clone(),
            },
            ControlWarningKind::ExceedsMaxLinks { limit } => {
                Self::ExceedsMaxLinks { limit: *limit }
            }
            ControlWarningKind::Unresolved => Self::Unresolved,
            ControlWarningKind::Ambiguous { matches } => Self::Ambiguous {
                matches: matches.clone(),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ControlWarningDto {
    pub lane_id: Id,
    pub lane_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_name: Option<String>,
    pub rack_id: Id,
    pub rack_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(flatten)]
    pub kind: ControlWarningKindDto,
    pub message: String,
}

impl From<&cadence_core::material::ControlWarning> for ControlWarningDto {
    fn from(w: &cadence_core::material::ControlWarning) -> Self {
        Self {
            lane_id: w.lane_id,
            lane_name: w.lane_name.clone(),
            node_id: w.node_id,
            node_name: w.node_name.clone(),
            rack_id: w.rack_id,
            rack_name: w.rack_name.clone(),
            target: w.target.clone(),
            kind: ControlWarningKindDto::from(&w.kind),
            message: w.message.clone(),
        }
    }
}
