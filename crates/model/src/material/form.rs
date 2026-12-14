//! The song's form: which section instance covers a song step, and the key, meter and
//! harmony its conductor gives.
use crate::material::{ContextMode, Id, InstanceAt, Project, Section, SectionInstance};

/// Resolved Conductor anchor for a placement or evaluation query.
///
/// Distinguishes anchoring to the Song's own conductor (ignoring section overrides) from
/// anchoring to a specific section instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConductorAnchor {
    Song,
    Instance(InstanceAt),
}

impl Project {
    /// The section instance that covers `song_step`, with its section. Instances do not
    /// overlap, so there is at most one.
    pub fn instance_at(&self, song_step: u64) -> Option<(&SectionInstance, &Section)> {
        self.placed_sections().find(|(instance, section)| {
            let start = u64::from(instance.start_step);
            (start..start + u64::from(section.length_steps)).contains(&song_step)
        })
    }

    /// Every instance with its section, in file order.
    pub fn placed_sections(&self) -> impl Iterator<Item = (&SectionInstance, &Section)> {
        self.instances
            .iter()
            .filter_map(|instance| Some((instance, self.section(instance.section)?)))
    }

    /// The song's form: every instance with its section, in the order they play.
    pub fn form(&self) -> Vec<(&SectionInstance, &Section)> {
        let mut form: Vec<_> = self.placed_sections().collect();
        form.sort_by_key(|(instance, _)| instance.start_step);
        form
    }

    /// The instances of one section, in the order they play.
    pub fn instances_of(&self, section: Id) -> Vec<&SectionInstance> {
        let mut instances: Vec<_> = self
            .instances
            .iter()
            .filter(|instance| instance.section == section)
            .collect();
        instances.sort_by_key(|instance| instance.start_step);
        instances
    }

    /// Resolve the active section instance (or Song) covering `song_step`.
    pub fn conductor_at(&self, song_step: u64) -> ConductorAnchor {
        self.instance_at(song_step)
            .map_or(ConductorAnchor::Song, |(inst, _)| {
                ConductorAnchor::Instance(InstanceAt::from(inst))
            })
    }

    /// Resolve which conductor anchor (`Song` or a section `Instance`) supplies Conductor context
    /// (`key`, `harmony`, `feel`, `time_signature`) for a placement using `context` at `song_step`,
    /// given its sheet owner `owner`.
    pub fn conductor_owner(
        &self,
        song_step: u64,
        context: ContextMode,
        owner: Option<InstanceAt>,
    ) -> ConductorAnchor {
        match context {
            ContextMode::Follow => self.conductor_at(song_step),
            ContextMode::Own => owner.map_or(ConductorAnchor::Song, ConductorAnchor::Instance),
            ContextMode::Instance(id) => self
                .instance(id)
                .map(|inst| ConductorAnchor::Instance(InstanceAt::from(inst)))
                .unwrap_or_else(|| self.conductor_at(song_step)),
        }
    }

    pub fn resolve_conductor(
        &self,
        anchor: ConductorAnchor,
    ) -> Option<(Option<&SectionInstance>, &Section, u32)> {
        match anchor {
            ConductorAnchor::Song => None,
            ConductorAnchor::Instance(at) => {
                let inst = self.instance(at.id);
                let sec = self.section(at.section)?;
                Some((inst, sec, inst.map_or(at.start_step, |i| i.start_step)))
            }
        }
    }

    /// The key at `song_step`: `Instance.conductor.key` -> `Section.conductor.key` -> song key.
    pub fn key_at(&self, song_step: u64) -> (u8, &[i8]) {
        self.key_for(song_step, self.conductor_at(song_step))
    }

    /// The time signature at `song_step`: `Instance.conductor.time_signature` ->
    /// `Section.conductor.time_signature` -> `self.time_signature`.
    pub fn time_signature_at(&self, song_step: u64) -> cadence_music::time::TimeSignature {
        self.time_signature_for(song_step, self.conductor_at(song_step))
    }

    /// The time signature for an item at `song_step` with a resolved conductor anchor.
    pub fn time_signature_for(
        &self,
        _song_step: u64,
        anchor: ConductorAnchor,
    ) -> cadence_music::time::TimeSignature {
        if let Some((inst, sec, _)) = self.resolve_conductor(anchor) {
            if let Some(ts) = inst
                .and_then(|i| i.conductor.time_signature)
                .or(sec.conductor.time_signature)
            {
                return ts;
            }
        }
        self.time_signature
    }

    /// The key for an item at `song_step` with a resolved conductor anchor.
    pub fn key_for(&self, _song_step: u64, anchor: ConductorAnchor) -> (u8, &[i8]) {
        if let Some((inst, sec, _)) = self.resolve_conductor(anchor) {
            if let Some(key) = inst
                .and_then(|i| i.conductor.key.as_ref())
                .or(sec.conductor.key.as_ref())
            {
                return (key.root_midi(), key.scale());
            }
        }
        (self.root_midi, self.scale.as_slice())
    }

    /// The harmony at `song_step`: `(curve_node_id, curve_time)`.
    pub fn harmony_at(&self, song_step: u64) -> Option<(Id, u64)> {
        self.harmony_for(song_step, self.conductor_at(song_step))
    }

    /// The harmony for an item at `song_step`: checks `Instance.conductor.harmony` ->
    /// `Section.conductor.harmony` -> song harmony, clamping negative pickup offsets to step `0`.
    pub fn harmony_for(&self, song_step: u64, anchor: ConductorAnchor) -> Option<(Id, u64)> {
        if let Some((inst, sec, start_step)) = self.resolve_conductor(anchor) {
            if let Some(curve) = inst
                .and_then(|i| i.conductor.harmony)
                .or(sec.conductor.harmony)
            {
                let time = (song_step as i64 - i64::from(start_step)).max(0) as u64;
                return Some((curve, time));
            }
        }
        Some((self.harmony?, song_step))
    }
}

impl Project {
    /// Native value pinned for `address` at `song_step` by the covering section instance
    /// (`Instance.values` wins over `Section.values`).
    pub fn section_value_at(&self, address: ParamRef, song_step: u64) -> Option<f32> {
        let (instance, section) = self.instance_at(song_step)?;
        instance
            .values
            .iter()
            .rev()
            .find(|(addr, _)| *addr == address)
            .or_else(|| {
                section
                    .values
                    .iter()
                    .rev()
                    .find(|(addr, _)| *addr == address)
            })
            .map(|(_, value)| *value)
    }
}
