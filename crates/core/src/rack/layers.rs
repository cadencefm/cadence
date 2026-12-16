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

impl RackZone {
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
            if index < MAX_ZONES && zone.matches(midi, velocity) {
                found.slots |= 1 << index;
                if let Some(group @ 1..=MAX_CHOKE_GROUPS) = zone.choke_group {
                    found.groups |= 1 << group;
                }
            }
        }
        found
    }

    /// Pick an actual playable note for a preset chooser. Explicit key
    /// presses never fall back to an unrelated zone.
    pub fn preview_note(&self, midi: u8, velocity: f32) -> Option<(u8, f32)> {
        if !self.matching_zones(midi, velocity).is_empty() {
            return Some((midi, velocity));
        }
        let (_, zone) = self.audible_zones().next()?;
        let key = zone.root_midi.clamp(zone.low_midi, zone.high_midi);
        let level = if zone.matches(key, velocity) {
            velocity
        } else {
            zone.low_vel.midpoint(zone.high_vel)
        };
        Some((key, level))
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
