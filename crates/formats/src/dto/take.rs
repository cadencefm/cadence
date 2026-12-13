//! Strict on-disk JSONL DTOs for performance takes (`.take.jsonl`).

use super::config::FilterEnvPresetDto;
use super::project::{EditDto, LaunchableDto, OverrideDto, ProjectDto};
use super::rack::LiveFlagsDto;
use super::{ParamRefDto, SegmentDto};
use anyhow::Result;
use cadence_core::material::{Edit, Id, Project};
use cadence_core::take::{TakeChange, TakeEvent, TakeHeader};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeHeaderDto {
    pub take: u32,
    pub title: String,
    pub start_step: u64,
    pub active: Vec<OverrideDto>,
    pub project: Box<ProjectDto>,
    #[serde(default, skip_serializing_if = "LiveFlagsDto::is_empty")]
    pub flags: LiveFlagsDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment: Option<SegmentDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filter_grooves: Vec<FilterEnvPresetDto>,
}

impl From<&TakeHeader> for TakeHeaderDto {
    fn from(h: &TakeHeader) -> Self {
        Self {
            take: h.take,
            title: h.title.clone(),
            start_step: h.start_step,
            active: h.active.iter().copied().map(Into::into).collect(),
            project: Box::new(ProjectDto::from(h.project.as_ref())),
            flags: (&h.flags).into(),
            segment: h.segment.map(Into::into),
            filter_grooves: h
                .filter_grooves
                .iter()
                .map(FilterEnvPresetDto::from)
                .collect(),
        }
    }
}

impl TryFrom<TakeHeaderDto> for TakeHeader {
    type Error = anyhow::Error;

    fn try_from(dto: TakeHeaderDto) -> Result<Self> {
        Ok(Self {
            take: dto.take,
            title: dto.title,
            start_step: dto.start_step,
            active: dto.active.into_iter().map(Into::into).collect(),
            project: Box::new(Project::try_from(*dto.project)?),
            flags: dto.flags.into(),
            segment: dto.segment.map(Into::into),
            filter_grooves: dto.filter_grooves.into_iter().map(Into::into).collect(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum TakeChangeDto {
    Launch {
        lane: Id,
        entry: LaunchableDto,
    },
    Release {
        lane: Id,
    },
    ReleaseAll,
    Flags {
        flags: LiveFlagsDto,
    },
    LiveValue {
        target: ParamRefDto,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f32>,
    },
    Edits {
        edits: Vec<EditDto>,
    },
    Replace {
        project: Box<ProjectDto>,
    },
    Segment {
        segment: SegmentDto,
    },
}

impl From<&TakeChange> for TakeChangeDto {
    fn from(c: &TakeChange) -> Self {
        match c {
            TakeChange::Launch { lane, entry } => Self::Launch {
                lane: *lane,
                entry: (*entry).into(),
            },
            TakeChange::Release { lane } => Self::Release { lane: *lane },
            TakeChange::ReleaseAll => Self::ReleaseAll,
            TakeChange::Flags { flags } => Self::Flags {
                flags: flags.into(),
            },
            TakeChange::LiveValue { target, value } => Self::LiveValue {
                target: (*target).into(),
                value: *value,
            },
            TakeChange::Edits { edits } => Self::Edits {
                edits: edits.iter().map(Into::into).collect(),
            },
            TakeChange::Replace { project } => Self::Replace {
                project: Box::new(ProjectDto::from(project.as_ref())),
            },
            TakeChange::Segment { segment } => Self::Segment {
                segment: (*segment).into(),
            },
        }
    }
}

impl TryFrom<TakeChangeDto> for TakeChange {
    type Error = anyhow::Error;

    fn try_from(dto: TakeChangeDto) -> Result<Self> {
        Ok(match dto {
            TakeChangeDto::Launch { lane, entry } => Self::Launch {
                lane,
                entry: entry.into(),
            },
            TakeChangeDto::Release { lane } => Self::Release { lane },
            TakeChangeDto::ReleaseAll => Self::ReleaseAll,
            TakeChangeDto::Flags { flags } => Self::Flags {
                flags: flags.into(),
            },
            TakeChangeDto::LiveValue { target, value } => Self::LiveValue {
                target: target.into(),
                value,
            },
            TakeChangeDto::Edits { edits } => Self::Edits {
                edits: edits
                    .into_iter()
                    .map(Edit::try_from)
                    .collect::<Result<Vec<_>>>()?,
            },
            TakeChangeDto::Replace { project } => Self::Replace {
                project: Box::new(Project::try_from(*project)?),
            },
            TakeChangeDto::Segment { segment } => Self::Segment {
                segment: segment.into(),
            },
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeEventDto {
    pub at: u64,
    pub label: String,
    pub change: TakeChangeDto,
}

impl From<&TakeEvent> for TakeEventDto {
    fn from(e: &TakeEvent) -> Self {
        Self {
            at: e.at,
            label: e.label.clone(),
            change: (&e.change).into(),
        }
    }
}

impl TryFrom<TakeEventDto> for TakeEvent {
    type Error = anyhow::Error;

    fn try_from(dto: TakeEventDto) -> Result<Self> {
        Ok(Self {
            at: dto.at,
            label: dto.label,
            change: TakeChange::try_from(dto.change)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeMarkDto {
    pub mark: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeEndDto {
    pub end: u64,
}
