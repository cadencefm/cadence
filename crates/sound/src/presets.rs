//! A preset: the patch of a rack, kept under a name.
//!
//! No preset is built into the program. A template makes the bare patch a rack starts
//! from, and everything else comes from files.

use crate::instrument::{Instrument, RackTemplate};
use cadence_notation::name;
use cadence_notation::name::Name;

/// What a preset is called.
pub type PresetName = Name<80>;

/// What the presets of one sort are called together.
pub type PresetCategory = Name<48>;

#[derive(Clone, Debug, PartialEq)]
pub struct RackPreset {
    pub name: PresetName,
    pub category: Option<PresetCategory>,
    pub patch: Instrument,
}

impl RackPreset {
    /// The preset a template makes with nothing loaded.
    pub fn bare(template: RackTemplate) -> Self {
        Self {
            name: Self::bare_name(template),
            category: None,
            patch: Instrument::from_template(template),
        }
    }

    /// What the bare preset of a template is called.
    pub fn bare_name(template: RackTemplate) -> PresetName {
        match template {
            RackTemplate::Synth => name!("Init Synth"),
            RackTemplate::Sampler => name!("Blank Sampler"),
            RackTemplate::Kit => name!("Blank Kit"),
            RackTemplate::SynthKit => name!("Blank Synth Kit"),
            RackTemplate::Modular => name!("Blank Modular"),
        }
    }

    /// Whether the preset is a kit: its patch is one, or its category says so.
    pub fn is_kit(&self) -> bool {
        self.patch.is_kit()
            || self
                .category
                .as_ref()
                .is_some_and(|category| category.to_ascii_lowercase().contains("kit"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instrument::{KeyRange, Zone};
    use cadence_id::id;

    fn preset(name: &'static str, category: Option<&'static str>, patch: Instrument) -> RackPreset {
        RackPreset {
            name: PresetName::new(name).unwrap(),
            category: category.map(|category| PresetCategory::new(category).unwrap()),
            patch,
        }
    }

    #[test]
    fn every_template_makes_a_bare_preset() {
        for &template in RackTemplate::ALL {
            let bare = RackPreset::bare(template);
            assert_eq!(bare.category, None);
            assert_eq!(bare.patch, Instrument::from_template(template));
        }
    }

    #[test]
    fn a_preset_is_a_kit_by_its_patch_or_its_category() {
        // Zones spread over ranges of keys are played by pitch: a multisample, not a kit.
        let split = |name, low, high| {
            let mut zone = Zone::sample_player(name);
            zone.set_keys(KeyRange::new(low, high).unwrap());
            zone
        };
        let multisample = Instrument::new(
            None,
            vec![
                (id!(ZoneId(1)), split(name!("Low"), 24, 59)),
                (id!(ZoneId(2)), split(name!("High"), 60, 96)),
            ],
        )
        .unwrap();
        assert!(!preset("Grand Piano", Some("Keys"), multisample).is_kit());

        // Pads that each answer one key are a kit whatever the category says.
        let pad = |name, key, path| Zone::sample_pad(name, key, path).unwrap();
        let pads = Instrument::new(
            None,
            vec![
                (id!(ZoneId(1)), pad(name!("BD"), 36, "kit/01-bd.wav")),
                (id!(ZoneId(2)), pad(name!("SD"), 38, "kit/02-sd.wav")),
            ],
        )
        .unwrap();
        assert!(preset("Custom Pads", None, pads).is_kit());

        // One zone is a kit when the category calls it one.
        assert!(preset(
            "One-Pad Kit",
            Some("Drum Kits"),
            Instrument::default_sampler()
        )
        .is_kit());
        assert!(!preset("Acid 303", Some("Bass"), Instrument::acid_303()).is_kit());
    }
}
