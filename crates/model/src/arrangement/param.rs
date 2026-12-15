//! The parameters of an arrangement: what a lane or an item plays with, and what a
//! section or an instance sets. Each is set, or left unset to follow what lies under it.

use super::context::{ConductorParam, VoiceParam};
use super::section::SettingsRef;
use super::{Contents, Draft};
use cadence_id::{ItemId, LaneId};
use cadence_notation::spec::Spec;
use cadence_sound::param::ParamError;

/// One parameter somewhere in an arrangement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContextParam {
    /// What a lane plays everything with.
    Lane { lane: LaneId, param: VoiceParam },
    /// What one item plays with, over its lane's.
    Item { item: ItemId, param: VoiceParam },
    /// What a section sets for everything sounding in it, or one instance sets over
    /// its section's.
    Conductor {
        at: SettingsRef,
        param: ConductorParam,
    },
}

impl Contents {
    /// What the parameter at `param` may be, when there is one. A silence plays with
    /// nothing.
    pub fn spec(&self, param: ContextParam) -> Option<Spec<'static>> {
        match param {
            ContextParam::Lane { lane, param } => self.lane(lane).map(|_| *param.spec()),
            ContextParam::Item { item, param } => {
                let (_, item) = self.item(item)?;
                item.play().map(|_| *param.spec())
            }
            ContextParam::Conductor { at, param } => self.settings_of(at).map(|_| *param.spec()),
        }
    }

    /// What is written at `param`: nothing when it is unset, and nothing when it is not
    /// there.
    pub fn written(&self, param: ContextParam) -> Option<f32> {
        match param {
            ContextParam::Lane { lane, param } => self.lane(lane)?.voice.get(param),
            ContextParam::Item { item, param } => self.item(item)?.1.play()?.voice.get(param),
            ContextParam::Conductor { at, param } => self.settings_of(at)?.conductor.get(param),
        }
    }
}

impl Draft {
    /// Sets the parameter at `param` to a value its specification accepts, or with
    /// `None` leaves it unset.
    pub(super) fn set_param(
        &mut self,
        param: ContextParam,
        value: Option<f32>,
    ) -> Result<(), ParamError> {
        match param {
            ContextParam::Lane { lane, param } => {
                let lane = self.lane_mut(lane).ok_or(ParamError::Absent)?;
                lane.voice.set(param, value)?;
            }
            ContextParam::Item { item, param } => {
                let item = self.sheets_mut().find_map(|sheet| sheet.get_mut(item));
                let voice = item.and_then(|item| item.voice_mut());
                voice.ok_or(ParamError::Absent)?.set(param, value)?;
            }
            ContextParam::Conductor { at, param } => {
                let settings = self.settings_of_mut(at).ok_or(ParamError::Absent)?;
                settings.conductor.set(param, value)?;
            }
        }
        Ok(())
    }
}
