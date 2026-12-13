//! Jam: the computer keyboard as an instrument. The number row moves the song to a section,
//! the q row names lanes and the bottom two rows play notes. Jam is the Alt
//! layer locked on: the same section and lane keys work from every mode with Alt.
use super::keyboard::{midi_note, note_key, ACCENT_VELOCITY, VELOCITY};
use super::*;
use crate::commands::performance::{JamVerb, PART_KEYS};

impl App {
    pub fn is_jam(&self) -> bool {
        self.overlays.is_empty() && self.input.mode() == crate::state::WorkspaceMode::Jam
    }

    /// The lane whose layer is open after a lane key.
    pub fn lane_layer(&self) -> Option<Id> {
        self.input.lane_layer()
    }

    /// The lane performance keys act on: the last one named with a lane key,
    /// otherwise the selected lane.
    pub fn focused_lane(&self) -> Option<Id> {
        self.input.focused_lane().or(self.selected_lane())
    }

    /// The octave the bottom-row notes play in.
    pub fn note_octave(&self) -> i8 {
        self.input.octave()
    }

    pub(crate) fn enter_jam(&mut self) -> Outcome {
        let out = match self.cancel_active_preview_browser() {
            Ok(out) => out,
            Err(error) => {
                self.feedback.show(error.to_string());
                return Outcome::default();
            }
        };
        self.dismiss_transient_modals();
        self.input.enter_jam();
        self.workspace.set_bloom_active(false);
        let jam_rack = self.jam_rack();
        if let Some(layout) =
            jam_rack.and_then(|id| crate::navigation::kit_zone_layout(self.doc.project(), id))
        {
            self.input.align_kit_octave(layout, false);
        }
        self.feedback
            .show(match jam_rack.and_then(|id| self.rack(id)) {
                Some(rack) => format!("Jam · notes play {}", rack.name),
                None => "Jam".into(),
            });
        out
    }

    pub(crate) fn leave_jam(&mut self) -> Outcome {
        self.input.enter_studio();
        self.feedback.show("Left Jam".into());
        let mut out = self.release_held();
        if self.has_preview_audition() {
            out.merge(self.stop_preview_audition_silent());
        }
        out
    }

    pub(crate) fn handle_jam(&mut self, key: KeyEvent, sustain_notes: bool) -> Result<Outcome> {
        if key.kind == KeyEventKind::Repeat {
            return Ok(Outcome::default());
        }
        let Some(verb) = JamVerb::resolve(key.code) else {
            return match key.code {
                KeyCode::Char(c) if SECTION_KEYS.contains(&c) => self.number_key(c),
                KeyCode::Char(c) if LANE_KEYS.contains(&c.to_ascii_lowercase()) => {
                    self.open_lane_layer(c.to_ascii_lowercase())
                }
                KeyCode::Char(c) => Ok(self.jam_note(c, sustain_notes)?.unwrap_or_default()),
                _ => Ok(Outcome::default()),
            };
        };
        match verb {
            JamVerb::Leave => Ok(self.leave_jam()),
            JamVerb::Play => self.toggle_play_or_stop_preview(),
            JamVerb::CancelQueued => self.cancel_pending(false),
            JamVerb::ToggleLoop => self.toggle_song_loop(),
            JamVerb::Fire => match self.session.staging() {
                None => Ok(Outcome::default()),
                Some([]) => {
                    let out = self.finish_staging(StageChoice::Discard)?;
                    self.feedback.show("Exited staging".into());
                    Ok(out)
                }
                Some(_) => self.finish_staging(StageChoice::Fire),
            },
            JamVerb::PreviousBank | JamVerb::NextBank => {
                let delta = if verb == JamVerb::PreviousBank { -1 } else { 1 };
                let bank = self.input.step_bank(self.jam_bank_count(), delta);
                self.feedback.show(format!("Bank {}", bank + 1));
                Ok(Outcome::default())
            }
            JamVerb::Palette => {
                self.open_palette(String::new());
                Ok(Outcome::default())
            }
            JamVerb::Help => {
                self.open_help_overlay();
                Ok(Outcome::default())
            }
            JamVerb::Octave(step) => {
                let octave = self.input.shift_octave(step);
                self.feedback.show(format!("Octave {octave}"));
                Ok(Outcome::default())
            }
        }
    }

    /// A number-row key chooses a section in the current bank.
    pub(crate) fn number_key(&mut self, key: char) -> Result<Outcome> {
        let index = SECTION_KEYS
            .iter()
            .position(|k| *k == key)
            .context("Not a number key")?;
        self.trigger_bank_section_key(index)
    }

    /// Name a lane: it becomes the focused lane and the next key chooses a
    /// part or toggles it.
    pub(crate) fn open_lane_layer(&mut self, key: char) -> Result<Outcome> {
        let index = LANE_KEYS
            .iter()
            .position(|k| *k == key)
            .context("Not a lane key")?;
        let lane = self
            .play_bank_lanes()
            .get(index)
            .copied()
            .with_context(|| format!("No lane on {key}"))?;
        self.input.open_lane_layer(lane);
        let name = self.lane(lane).map_or("?".into(), |l| l.name.clone());
        self.feedback.show(format!("Live launch · {name}"));
        Ok(Outcome::default())
    }

    /// The key that names a lane in the current bank.
    fn lane_key(&self, lane: Id) -> Option<char> {
        self.lane_key_char(lane)
    }

    /// The key after a lane key, in any mode: a digit launches that part
    /// (launching the part already playing restarts it) and the lane key again
    /// toggles the lane. Any other key closes the layer and acts normally, so
    /// a lane key and then a note focuses the lane and plays the note.
    pub(crate) fn lane_layer_key(&mut self, lane: Id, key: KeyEvent) -> Option<Result<Outcome>> {
        if key.kind == KeyEventKind::Repeat {
            self.input.open_lane_layer(lane);
            return Some(Ok(Outcome::default()));
        }
        match key.code {
            crate::commands::dialog::CANCEL => {
                self.feedback.show("Lane layer closed".into());
                Some(Ok(Outcome::default()))
            }
            KeyCode::Char(c) if Some(c.to_ascii_lowercase()) == self.lane_key(lane) => {
                Some(self.toggle_lane(lane, None))
            }
            KeyCode::Char(c) => {
                let index = PART_KEYS.iter().position(|&tag| tag == c)?;
                Some(
                    self.lane_launch_at(lane, index)
                        .and_then(|entry| self.launch(lane, entry, None)),
                )
            }
            _ => None,
        }
    }

    /// An explicitly named Jam lane wins. Otherwise resolve lane and sound
    /// together so the MIDI attack and a subsequent recording share a target.
    fn jam_destination(&self) -> Result<Option<(Id, Option<Id>)>> {
        if let Some(lane) = self.input.focused_lane().and_then(|id| self.lane(id)) {
            return Ok(Some((lane.rack, Some(lane.id))));
        }
        let (rack, lane) = if let Some(context) = self.focused_material_context() {
            (
                context.destination()?,
                context.lane_id().or_else(|| self.selected_lane()),
            )
        } else {
            (self.active_voice_rack_id(), self.selected_lane())
        };
        Ok(rack.map(|id| {
            (
                id,
                lane.filter(|&lane| self.lane(lane).is_some_and(|l| l.rack == id)),
            )
        }))
    }

    pub(crate) fn jam_rack(&self) -> Option<Id> {
        self.jam_destination().ok().flatten().map(|(rack, _)| rack)
    }

    pub(crate) fn jam_attack(
        &self,
        midi: u8,
        velocity: f32,
        sustain: bool,
    ) -> Result<Option<RackNoteOn>> {
        Ok(self
            .jam_destination()?
            .map(|(rack_id, lane_id)| RackNoteOn {
                rack_id,
                midi,
                velocity,
                sustain,
                lane_id,
            }))
    }

    /// Play a note key. Without any Voice Rack, the preview patch sounds.
    pub(crate) fn jam_note(&mut self, c: char, sustain_notes: bool) -> Result<Option<Outcome>> {
        let Some((semitone, accent)) = note_key(c) else {
            return Ok(None);
        };
        let midi = midi_note(self.input.octave(), semitone);
        let velocity = if accent { ACCENT_VELOCITY } else { VELOCITY };
        let Some(attack) = self.jam_attack(midi, velocity, sustain_notes)? else {
            let mut out = Outcome::default();
            self.start_transient_note_audition(&mut out, None, midi, velocity);
            return Ok(Some(out));
        };
        self.rack_samples_ready(attack.rack_id)?;
        Ok(Some(self.capture.press_jam_key(c, attack)))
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
        app.set_selected_rack(RackRef::Rack(synth_id));
        app.input.shift_octave(4 - app.note_octave());
        app.enter_jam();
        assert_eq!(app.note_octave(), 4);
        app.leave_jam();

        // Multi-zone kit with out-of-range octave (4 = MIDI 60..71 vs pads 36..51) snaps to 2.
        app.set_selected_rack(RackRef::Rack(kit_id));
        app.input.shift_octave(4 - app.note_octave());
        app.enter_jam();
        assert_eq!(app.note_octave(), 2);
        app.leave_jam();

        // Multi-zone kit with overlapping octave (3 = MIDI 48..59 overlaps Ride 51) preserves 3.
        app.input.shift_octave(3 - app.note_octave());
        app.enter_jam();
        assert_eq!(app.note_octave(), 3);
    }
}
