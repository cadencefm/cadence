//! Strict wire JSON DTOs for `--script`, `--stdio`, `--ctl`, `--key-script`, and `cadence mcp`.
//!
//! All serialization and deserialization of [`HostOp`], [`KeySequence`], and selection enums
//! lives strictly in the host protocol layer (reusing [`cadence_formats::dto`] for core domain
//! payloads) so `cadence-app` and `cadence-core` remain 100% free of `serde`.
mod actions;
mod primitives;
#[cfg(test)]
mod tests;

pub use actions::ActionDto;
pub use primitives::{
    ArrangeViewDto, BounceScopeDto, BounceTargetDto, ChainSiteDto, DetailDto, EditScopeDto,
    KeyEventKindDto, KeySequenceDto, KeyStepDto, PlacedSoundDto, SampleEditOpDto, SoundChoiceDto,
    StageChoiceDto, WorkspaceDto,
};

use anyhow::{anyhow, Result};
use cadence_app::{
    HardwareOp, HistoryStep, KeySequence, LiveOp, MaterialEdit, ParamOp, RackOp, SampleSongOp,
    ScoreEdit, SessionOp, SongOp, ViewOp,
};
use cadence_core::material::Id;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Decoded host wire request: either a host-level read query (`GetState`, `Inspect*`)
/// or a capability-scoped domain operation.
#[derive(Clone, Debug)]
pub enum HostOp {
    GetState,
    Inspect { node: Option<Id> },
    InspectAssets,
    View(ViewOp),
    Live(LiveOp),
    Song(SongOp),
    Hardware(HardwareOp),
    Session(SessionOp),
}

impl HostOp {
    /// Execute a decoded wire request using the narrowest matching capability on [`App`].
    pub fn dispatch(self, app: &mut cadence_app::App) -> Result<cadence_app::Outcome> {
        match self {
            Self::GetState => Ok(cadence_app::Outcome::default()),
            Self::Inspect { node } => Ok(cadence_app::Outcome {
                inspection: Some(cadence_app::InspectionReport::Node(Box::new(
                    app.inspect_node(node),
                ))),
                ..cadence_app::Outcome::default()
            }),
            Self::InspectAssets => Ok(cadence_app::Outcome {
                inspection: Some(cadence_app::InspectionReport::Assets(app.inspect_assets())),
                ..cadence_app::Outcome::default()
            }),
            Self::View(op) => app.view(op),
            Self::Live(op) => app.live(op),
            Self::Song(op) => app.author(op),
            Self::Hardware(op) => app.hardware(op),
            Self::Session(op) => app.session(op),
        }
    }
}

impl From<ViewOp> for HostOp {
    fn from(v: ViewOp) -> Self {
        Self::View(v)
    }
}
impl From<LiveOp> for HostOp {
    fn from(v: LiveOp) -> Self {
        Self::Live(v)
    }
}
impl From<SongOp> for HostOp {
    fn from(v: SongOp) -> Self {
        Self::Song(v)
    }
}
impl From<MaterialEdit> for HostOp {
    fn from(v: MaterialEdit) -> Self {
        Self::Song(v.into())
    }
}
impl From<ScoreEdit> for HostOp {
    fn from(v: ScoreEdit) -> Self {
        Self::Song(v.into())
    }
}
impl From<RackOp> for HostOp {
    fn from(v: RackOp) -> Self {
        Self::Song(v.into())
    }
}
impl From<SampleSongOp> for HostOp {
    fn from(v: SampleSongOp) -> Self {
        Self::Song(v.into())
    }
}
impl From<ParamOp> for HostOp {
    fn from(v: ParamOp) -> Self {
        Self::Song(v.into())
    }
}
impl From<HistoryStep> for HostOp {
    fn from(v: HistoryStep) -> Self {
        Self::Song(v.into())
    }
}
impl From<HardwareOp> for HostOp {
    fn from(v: HardwareOp) -> Self {
        Self::Hardware(v)
    }
}
impl From<SessionOp> for HostOp {
    fn from(v: SessionOp) -> Self {
        Self::Session(v)
    }
}

/// Parse a wire JSON [`HostOp`] string through [`ActionDto`].
pub fn parse_action_json(json: &str) -> Result<HostOp> {
    let dto: ActionDto = serde_json::from_str(json)?;
    HostOp::try_from(dto)
}

/// Serialize a [`HostOp`] to wire JSON through [`ActionDto`].
pub fn serialize_action_json(action: &HostOp) -> Result<String> {
    let dto = ActionDto::try_from(action)?;
    Ok(serde_json::to_string(&dto)?)
}

/// Parse a wire JSON [`KeySequence`] string through [`KeySequenceDto`].
pub fn parse_key_sequence_json(json: &str) -> Result<KeySequence> {
    let dto: KeySequenceDto = serde_json::from_str(json).map_err(|e| anyhow!("{e}"))?;
    Ok(dto.0)
}

/// `#[serde(with)]` adapter for [`HostOp`].
pub mod action_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        action: &HostOp,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        ActionDto::try_from(action)
            .map_err(serde::ser::Error::custom)?
            .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<HostOp, D::Error> {
        let dto = ActionDto::deserialize(deserializer)?;
        HostOp::try_from(dto).map_err(serde::de::Error::custom)
    }
}

/// `#[serde(with)]` adapter for `Option<HostOp>`.
pub mod opt_action_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        action: &Option<HostOp>,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let dto = action
            .as_ref()
            .map(ActionDto::try_from)
            .transpose()
            .map_err(serde::ser::Error::custom)?;
        dto.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Option<HostOp>, D::Error> {
        let opt = Option::<ActionDto>::deserialize(deserializer)?;
        opt.map(HostOp::try_from)
            .transpose()
            .map_err(serde::de::Error::custom)
    }
}

/// `#[serde(with)]` adapter for `Vec<HostOp>`.
pub mod vec_action_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        actions: &[HostOp],
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let dtos: Vec<ActionDto> = actions
            .iter()
            .map(ActionDto::try_from)
            .collect::<Result<_>>()
            .map_err(serde::ser::Error::custom)?;
        dtos.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Vec<HostOp>, D::Error> {
        let dtos = Vec::<ActionDto>::deserialize(deserializer)?;
        dtos.into_iter()
            .map(HostOp::try_from)
            .collect::<Result<Vec<_>>>()
            .map_err(serde::de::Error::custom)
    }
}

/// `#[serde(with)]` adapter for `KeySequence`.
pub mod key_sequence_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        seq: &KeySequence,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        KeySequenceDto(seq.clone()).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<KeySequence, D::Error> {
        KeySequenceDto::deserialize(deserializer).map(|d| d.0)
    }
}

/// `#[serde(with)]` adapter for `Option<KeySequence>`.
pub mod opt_key_sequence_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        seq: &Option<KeySequence>,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        seq.as_ref()
            .map(|s| KeySequenceDto(s.clone()))
            .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Option<KeySequence>, D::Error> {
        Option::<KeySequenceDto>::deserialize(deserializer).map(|opt| opt.map(|d| d.0))
    }
}
