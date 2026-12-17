//! One bounded selection for a note, including the choke groups it displaces.
use super::{RackPatch, RackZone, MAX_CHOKE_GROUPS, MAX_ZONES};

const _: () = assert!(MAX_ZONES <= u32::BITS as usize);
const _: () = assert!(MAX_CHOKE_GROUPS < u16::BITS as u8);

/// Indices refer to the patch and its compiled graphs in the same order.
/// Collect the entire set before choking any voices from the previous hit.
#[derive(Clone, Copy, Default)]
pub struct MatchedZones {
    slots: u32,
    groups: u16,
}

impl MatchedZones {
    fn include(&mut self, index: usize, zone: &RackZone) {
        if index < MAX_ZONES {
            self.slots |= 1 << index;
            if let Some(group @ 1..=MAX_CHOKE_GROUPS) = zone.choke_group {
                self.groups |= 1 << group;
            }
        }
    }

    pub fn is_empty(self) -> bool {
        self.slots == 0
    }

    pub fn contains(self, index: usize) -> bool {
        index < MAX_ZONES && self.slots & (1 << index) != 0
    }

    pub fn indices(self) -> impl Iterator<Item = usize> {
        let mut bits = self.slots;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let index = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(index)
        })
    }

    pub fn has_chokes(self) -> bool {
        self.groups != 0
    }

    pub fn chokes(self, group: u8) -> bool {
        group <= MAX_CHOKE_GROUPS && self.groups & (1 << group) != 0
    }
}

/// A keyboard note follows the patch. A focused audition inspects one
/// zone even when its mute, solo or velocity split excludes other notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RackAudition {
    Note,
    Zone(std::num::NonZeroU16),
}

impl RackZone {
    pub fn audition_note(&self, midi: u8, velocity: f32) -> (u8, f32) {
        let key = midi.clamp(self.low_midi, self.high_midi);
        let level = if self.matches(key, velocity) {
            velocity
        } else {
            self.low_vel.midpoint(self.high_vel)
        };
        (key, level)
    }

    fn audible(&self, any_solo: bool) -> bool {
        if any_solo {
            self.solo
        } else {
            !self.muted
        }
    }
}

impl RackPatch {
    /// Solo takes precedence over zone mute, independently of the rack fader.
    pub fn zone_audible(&self, zone: &RackZone) -> bool {
        zone.audible(self.any_zone_solo())
    }

    fn audible_zones(&self) -> impl Iterator<Item = (usize, &RackZone)> {
        let solo = self.any_zone_solo();
        self.zones
            .iter()
            .enumerate()
            .filter(move |(_, zone)| zone.audible(solo))
    }

    pub fn matching_zones(&self, midi: u8, velocity: f32) -> MatchedZones {
        let mut found = MatchedZones::default();
        for (index, zone) in self.audible_zones() {
            if zone.matches(midi, velocity) {
                found.include(index, zone);
            }
        }
        found
    }

    /// Explicit inspection never falls back to another layer. The zone
    /// must still contain the key and velocity selected by the caller.
    pub fn audition_zones(&self, target: RackAudition, midi: u8, velocity: f32) -> MatchedZones {
        match target {
            RackAudition::Note => self.matching_zones(midi, velocity),
            RackAudition::Zone(id) => {
                let mut found = MatchedZones::default();
                if let Some(index) = self.zone_index(id.get()) {
                    if let Some(zone) = self.zones.get(index).filter(|z| z.matches(midi, velocity))
                    {
                        found.include(index, zone);
                    }
                }
                found
            }
        }
    }

    /// Standalone preview voices have a separate bank. Only the layers
    /// selected for the requested note need media, including overlapping hits.
    pub fn preview_samples(
        &self,
        midi: u8,
        velocity: f32,
    ) -> impl Iterator<Item = (super::ModuleSampleKey, &RackZone, Option<&str>)> {
        let layers = self.matching_zones(midi, velocity);
        layers
            .indices()
            .filter_map(|index| self.zones.get(index))
            .flat_map(|zone| {
                zone.modules
                    .iter()
                    .filter_map(move |module| match &module.kind {
                        super::ModuleKind::Sampler(sampler) if !module.bypassed => Some((
                            super::module_sample_key(0, zone.id, module.id),
                            zone,
                            sampler.path.as_deref(),
                        )),
                        _ => None,
                    })
            })
    }

    /// Pick an actual playable note for a preset chooser. Explicit key
    /// presses never fall back to an unrelated zone.
    pub fn preview_note(&self, midi: u8, velocity: f32) -> Option<(u8, f32)> {
        if !self.matching_zones(midi, velocity).is_empty() {
            return Some((midi, velocity));
        }
        let (_, zone) = self.audible_zones().next()?;
        Some(zone.audition_note(zone.root_midi, velocity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_preview_chooses_an_audible_key_and_velocity() {
        let mut rack = RackPatch::default_synth();
        let z = &mut rack.zones[0];
        z.low_midi = 36;
        z.high_midi = 38;
        z.low_vel = 0.9;
        assert!(rack.matching_zones(60, 0.8).is_empty());
        let (key, velocity) = rack.preview_note(60, 0.8).unwrap();
        assert!(rack.matching_zones(key, velocity).contains(0));
        assert_eq!(rack.preview_note(37, 1.), Some((37, 1.)));
        rack.zones[0].muted = true;
        assert_eq!(rack.preview_note(60, 0.8), None);
    }
}
