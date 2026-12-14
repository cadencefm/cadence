//! The parameters of an arrangement: what a lane or an item plays with, and what a
//! section or an instance sets. Each is set, or left unset to follow what lies under it.

use super::context::{ConductorParam, VoiceParam};
use super::{Contents, Draft};
use cadence_id::{InstanceId, ItemId, LaneId, SectionId};
use cadence_notation::spec::Spec;
use cadence_sound::param::ParamError;

/// One parameter somewhere in an arrangement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContextParam {
    /// What a lane plays everything with.
    Lane { lane: LaneId, param: VoiceParam },
    /// What one item plays with, over its lane's.
    Item { item: ItemId, param: VoiceParam },
    /// What a section sets for everything sounding in it.
    Section {
        section: SectionId,
        param: ConductorParam,
    },
    /// What one instance sets, over its section's.
    Instance {
        instance: InstanceId,
        param: ConductorParam,
    },
}

impl Contents {
    /// What the parameter at `param` may be, when there is one. A silence plays with
    /// nothing.
    pub fn spec(&self, param: ContextParam) -> Option<Spec<'static>> {
        match param {
            ContextParam::Lane { lane, param } => self.lane(lane).map(|_| param.spec()),
            ContextParam::Item { item, param } => {
                let (_, item) = self.item(item)?;
                item.play().map(|_| param.spec())
            }
            ContextParam::Section { section, param } => self.section(section).map(|_| param.spec()),
            ContextParam::Instance { instance, param } => {
                self.instance(instance).map(|_| param.spec())
            }
        }
    }

    /// What is written at `param`: nothing when it is unset, and nothing when it is not
    /// there.
    pub fn written(&self, param: ContextParam) -> Option<f32> {
        match param {
            ContextParam::Lane { lane, param } => self.lane(lane)?.voice.get(param),
            ContextParam::Item { item, param } => self.item(item)?.1.play()?.voice.get(param),
            ContextParam::Section { section, param } => self.section(section)?.conductor.get(param),
            ContextParam::Instance { instance, param } => {
                self.instance(instance)?.conductor.get(param)
            }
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
            ContextParam::Section { section, param } => {
                let section = self.section_mut(section).ok_or(ParamError::Absent)?;
                section.conductor.set(param, value)?;
            }
            ContextParam::Instance { instance, param } => {
                let instance = self.instance_mut(instance).ok_or(ParamError::Absent)?;
                instance.conductor.set(param, value)?;
            }
        }
        Ok(())
    }
}
