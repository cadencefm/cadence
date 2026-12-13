//! Jam: the computer keyboard as an instrument. The number row moves the song to a section,
//! the q row names lanes and the bottom two rows play notes. Jam is the Alt
//! layer locked on: the same section and lane keys work from every mode with Alt.
use super::keyboard::{midi_note, note_key, ACCENT_VELOCITY, VELOCITY};
use super::*;
use crate::commands::performance::{JamVerb, PerformanceBank, PART_KEYS};

impl crate::Editor {
    pub fn is_jam(&self) -> bool {
        self.overlays().is_empty() && self.input().mode() == crate::state::WorkspaceMode::Jam
    }

    /// The lane whose layer is open after a lane key.
    pub fn lane_layer(&self) -> Option<Id> {
        self.input().lane_layer()
    }

    /// The lane performance keys act on: the last one named with a lane key,
    /// otherwise the selected lane.
    pub fn focused_lane(&self) -> Option<Id> {
        self.input()
            .focused_lane()
            .or(self.workspace().selection().lane())
    }

    /// The octave the bottom-row notes play in.
    pub fn note_octave(&self) -> i8 {
        self.input().octave()
    }
}

/// Narrow outcome of a Jam or Alt-layer keyboard event.
pub(in crate::controller) enum JamOutcome {
    Done,
    Message(String),
    Leave,
    PlayOrStopPreview,
    Live(LiveOp),
    FireStage,
    JumpSection(Id),
    OpenPalette,
    OpenHelp,
    Note {
        key: char,
        midi: u8,
        velocity: f32,
        sustain: bool,
    },
}

/// Narrow outcome of a performance key (section jump or lane layer toggle).
pub(in crate::controller) enum PerformanceKeyOutcome {
    JumpSection(Id),
    Message(String),
}

/// Narrow outcome of an open lane layer key.
pub(in crate::controller) enum LayerKeyOutcome {
    Done,
    Message(String),
    LaunchPart(usize),
    ToggleLane(Id),
}

impl Input {
    pub(in crate::controller) fn jam_key(
        &mut self,
        project: &Project,
        key: KeyEvent,
        sustain: bool,
    ) -> Result<JamOutcome> {
        if key.kind == KeyEventKind::Repeat {
            return Ok(JamOutcome::Done);
        }
        let Some(verb) = JamVerb::resolve(key.code) else {
            let KeyCode::Char(c) = key.code else {
                return Ok(JamOutcome::Done);
            };
            if let Some(outcome) = self.performance_key(project, c)? {
                return Ok(match outcome {
                    PerformanceKeyOutcome::JumpSection(id) => JamOutcome::JumpSection(id),
                    PerformanceKeyOutcome::Message(msg) => JamOutcome::Message(msg),
                });
            }
            return Ok(note_key(c).map_or(JamOutcome::Done, |(semitone, accent)| {
                JamOutcome::Note {
                    key: c,
                    midi: midi_note(self.octave(), semitone),
                    velocity: if accent { ACCENT_VELOCITY } else { VELOCITY },
                    sustain,
                }
            }));
        };
        Ok(match verb {
            JamVerb::Leave => JamOutcome::Leave,
            JamVerb::Play => JamOutcome::PlayOrStopPreview,
            JamVerb::CancelQueued => JamOutcome::Live(LiveOp::CancelPending { all: false }),
            JamVerb::ToggleLoop => JamOutcome::Live(LiveOp::Loop(LoopChange::Toggle)),
            JamVerb::Fire => JamOutcome::FireStage,
            JamVerb::PreviousBank | JamVerb::NextBank => {
                let delta = if verb == JamVerb::PreviousBank { -1 } else { 1 };
                let bank = self.step_bank(PerformanceBank::count_for(project), delta);
                JamOutcome::Message(format!("Bank {}", bank + 1))
            }
            JamVerb::Palette => JamOutcome::OpenPalette,
            JamVerb::Help => JamOutcome::OpenHelp,
            JamVerb::Octave(step) => {
                JamOutcome::Message(format!("Octave {}", self.shift_octave(step)))
            }
        })
    }

    /// The section and lane rows have the same meaning in Jam and the Alt layer.
    pub(super) fn performance_key(
        &mut self,
        project: &Project,
        key: char,
    ) -> Result<Option<PerformanceKeyOutcome>> {
        let bank = PerformanceBank::new(project, self);
        if let Some(slot) = SECTION_KEYS.iter().position(|&k| k == key) {
            let section = bank
                .sections()
                .nth(slot)
                .with_context(|| format!("No section on {key}"))?;
            return Ok(Some(PerformanceKeyOutcome::JumpSection(section)));
        }
        let Some(slot) = LANE_KEYS
            .iter()
            .position(|&k| k == key.to_ascii_lowercase())
        else {
            return Ok(None);
        };
        let lane = bank
            .lanes()
            .nth(slot)
            .and_then(|id| project.lane(id))
            .with_context(|| format!("No lane on {key}"))?;
        self.open_lane_layer(lane.id);
        Ok(Some(PerformanceKeyOutcome::Message(format!(
            "Live launch · {}",
            lane.name
        ))))
    }

    /// A different key drops the layer and continues through its normal responder.
    pub(in crate::controller::editor) fn layer_key(
        &mut self,
        project: &Project,
        key: KeyEvent,
        enabled: bool,
    ) -> Option<LayerKeyOutcome> {
        let lane = self.lane_layer()?;
        if enabled && key.kind == KeyEventKind::Repeat {
            return Some(LayerKeyOutcome::Done);
        }
        if enabled {
            if let KeyCode::Char(c) = key.code {
                if let Some(slot) = PART_KEYS.iter().position(|&k| k == c) {
                    return Some(LayerKeyOutcome::LaunchPart(slot));
                }
            }
        }
        self.take_lane_layer();
        if !enabled {
            return None;
        }
        match key.code {
            crate::commands::dialog::CANCEL => {
                Some(LayerKeyOutcome::Message("Lane layer closed".into()))
            }
            KeyCode::Char(c)
                if Some(c.to_ascii_lowercase())
                    == PerformanceBank::new(project, self).lane_key(lane) =>
            {
                Some(LayerKeyOutcome::ToggleLane(lane))
            }
            _ => None,
        }
    }
}

impl Editor {
    /// An explicitly named Jam lane wins. Otherwise resolve lane and sound
    /// together so the MIDI attack and a subsequent recording share a target.
    fn jam_destination(&self, project: &Project) -> Result<Option<(Id, Option<Id>)>> {
        if let Some(lane) = self.input().focused_lane().and_then(|id| project.lane(id)) {
            return Ok(Some((lane.rack, Some(lane.id))));
        }
        let (rack, lane) = if let Some(context) = self
            .workspace()
            .pattern_canvas_focused()
            .then(|| self.workspace().material_context(project))
        {
            (
                context.destination()?,
                context
                    .lane_id()
                    .or_else(|| self.workspace().selection().lane()),
            )
        } else {
            (
                self.workspace().active_voice_rack(project),
                self.workspace().selection().lane(),
            )
        };
        Ok(rack.map(|id| {
            (
                id,
                lane.filter(|&lane| project.lane(lane).is_some_and(|l| l.rack == id)),
            )
        }))
    }

    pub(crate) fn jam_rack(&self, project: &Project) -> Option<Id> {
        self.jam_destination(project)
            .ok()
            .flatten()
            .map(|(rack, _)| rack)
    }

    pub(crate) fn jam_attack(
        &self,
        project: &Project,
        midi: u8,
        velocity: f32,
        sustain: bool,
    ) -> Result<Option<RackNoteOn>> {
        Ok(self
            .jam_destination(project)?
            .map(|(rack_id, lane_id)| RackNoteOn {
                rack_id,
                midi,
                velocity,
                sustain,
                lane_id,
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Project;
    use cadence_core::mixer::{Rack, RackRef};
    use cadence_core::rack::{RackPatch, RackZone};

    fn make_kit(pads: &[(u8, &str)]) -> RackPatch {
        let zones = pads
            .iter()
            .enumerate()
            .map(|(i, &(midi, name))| {
                let mut z = RackZone::blank_sample((i + 1) as u16, name);
                z.low_midi = midi;
                z.high_midi = midi;
                z.root_midi = midi;
                z
            })
            .collect();
        RackPatch {
            kit_name: "Kit".into(),
            zones,
            panel_pins: Vec::new(),
            ..RackPatch::default_synth()
        }
    }

    #[test]
    fn enter_jam_snaps_out_of_range_octave_for_kit_and_preserves_in_range_or_synth() {
        let mut project = Project::empty();
        let synth_id = 2;
        let kit_id = 3;
        project
            .racks
            .push(Rack::voice(synth_id, "Lead", RackPatch::default_synth()));
        project.racks.push(Rack::voice(
            kit_id,
            "Drums",
            make_kit(&[(36, "Kick"), (38, "Snare"), (42, "Hat"), (51, "Ride")]),
        ));

        let mut app = App::new_in_memory(project, "jam-kit-octave.json".into()).unwrap();

        // Single-zone synth keeps current octave untouched.
        app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(synth_id)))
            .unwrap();
        assert_eq!(app.editor().note_octave(), 4);
        app.studio(crate::StudioCommand::ToggleJam).unwrap();
        assert_eq!(app.editor().note_octave(), 4);
        app.studio(crate::StudioCommand::LeaveJam).unwrap();

        // Multi-zone kit with out-of-range octave (4 = MIDI 60..71 vs pads 36..51) snaps to 2.
        app.studio(crate::StudioCommand::OpenRack(RackRef::Rack(kit_id)))
            .unwrap();
        assert_eq!(app.editor().note_octave(), 4);
        app.studio(crate::StudioCommand::ToggleJam).unwrap();
        assert_eq!(app.editor().note_octave(), 2);
        app.studio(crate::StudioCommand::LeaveJam).unwrap();

        // Multi-zone kit with overlapping octave (3 = MIDI 48..59 overlaps Ride 51) preserves 3.
        app.studio(StudioCommand::ToggleJam).unwrap();
        app.press_key(">").unwrap();
        app.studio(StudioCommand::LeaveJam).unwrap();
        app.studio(crate::StudioCommand::ToggleJam).unwrap();
        assert_eq!(app.editor().note_octave(), 3);
    }
}
