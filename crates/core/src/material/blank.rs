//! What a new song starts from.

use super::{LiveTiming, Project, DEFAULT_PROJECT_BPM, VERSION};
use crate::mixer::Rack;
use crate::music::{EndRule, TimeSignature};

impl Project {
    pub fn empty() -> Self {
        Self {
            version: VERSION,
            title: crate::domain::SongName::parse("Untitled").expect("valid project title"),
            bpm: crate::domain::Bpm::clamped(DEFAULT_PROJECT_BPM),
            time_signature: TimeSignature::COMMON,
            root_midi: 62,
            scale: vec![0, 2, 3, 5, 7, 8, 10],
            bars: crate::domain::BarCount::default(),
            harmony: None,
            feel: None,
            nodes: Vec::new(),
            racks: Vec::new(),
            master: Rack::master(),
            lanes: Vec::new(),
            sections: Vec::new(),
            instances: Vec::new(),
            ducks: Vec::new(),
            modulations: Vec::new(),
            macros: Vec::new(),
            timing: LiveTiming::default(),
            // A new, empty song keeps playing past its end.
            end: EndRule::Continue,
        }
    }

    /// Empty project pre-populated with user preferences (`default_bpm`, `default_root_midi`, `default_scale`).
    pub fn empty_with_config(config: &crate::config::UserConfig) -> Self {
        use crate::config::{MAX_DEFAULT_ROOT_MIDI, MIN_DEFAULT_ROOT_MIDI};
        let mut project = Self::empty();
        if config.default_bpm.is_finite() {
            project.bpm = crate::domain::Bpm::clamped(config.default_bpm);
        }
        project.root_midi = config
            .default_root_midi
            .clamp(MIN_DEFAULT_ROOT_MIDI, MAX_DEFAULT_ROOT_MIDI);
        if let Some(scale) = crate::music::named_scale(&config.default_scale) {
            project.scale = scale;
        }
        project
    }
}
