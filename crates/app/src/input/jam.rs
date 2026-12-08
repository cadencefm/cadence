//! Jam: the computer keyboard as an instrument. The number row moves the song to a section,
//! the q row names lanes and the bottom two rows play notes. Jam is the Alt
//! layer locked on: the same section and lane keys work from every mode with Alt.
use super::keyboard::{midi_note, note_key, octave_step, shift_octave, ACCENT_VELOCITY, VELOCITY};
use super::*;

impl App {
    pub fn is_jam(&self) -> bool {
        self.overlays.is_empty() && self.input.workspace_mode == crate::state::WorkspaceMode::Jam
    }

    /// The lane whose layer is open after a lane key.
    pub fn lane_layer(&self) -> Option<Id> {
        self.input.lane_layer
    }

    /// The lane performance keys act on: the last one named with a lane key,
    /// otherwise the selected lane.
    pub fn focused_lane(&self) -> Option<Id> {
        self.input.focused_lane.or(self.selected_lane)
    }

    /// The octave the bottom-row notes play in.
    pub fn note_octave(&self) -> i8 {
        self.input.octave
    }

    pub(crate) fn enter_jam(&mut self) -> Outcome {
        self.dismiss_transient_modals();
        self.input.workspace_mode = crate::state::WorkspaceMode::Jam;
        self.view_state.pattern_compose.active = false;
        self.view_state.pattern_compose.tuplet_split_prompt = false;
        self.input.count = None;
        self.input.lane_layer = None;
        // Notes go to what you are on until a lane key names a lane.
        self.input.focused_lane = None;
        let jam_inst = self.jam_instrument();
        if let Some(layout) =
            jam_inst.and_then(|id| crate::navigation::kit_zone_layout(self.doc.project(), id))
        {
            if !crate::navigation::octave_overlaps_range(
                self.input.octave,
                layout.raw_min_midi,
                layout.raw_max_midi,
            ) {
                self.input.octave = layout.default_octave;
            }
        }
        self.status = match jam_inst.and_then(|id| self.instrument(id)) {
            Some(instrument) => format!("Jam · notes play {}", instrument.name),
            None => "Jam".into(),
        };
        Outcome::default()
    }

    pub(crate) fn leave_jam(&mut self) -> Outcome {
        self.input.workspace_mode = crate::state::WorkspaceMode::Normal;
        self.input.lane_layer = None;
        self.status = "Left Jam".into();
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
        match key.code {
            KeyCode::Esc => Ok(self.leave_jam()),
            KeyCode::Char(' ') => self.toggle_play_or_stop_preview(),
            KeyCode::Backspace => self.apply(Action::CancelPending { all: false }),
            KeyCode::Char('\\') => self.toggle_song_loop(),
            KeyCode::Enter => match self.staging.as_deref() {
                None => Ok(Outcome::default()),
                Some([]) => {
                    let out = self.apply(Action::FinishStaging {
                        choice: StageChoice::Discard,
                    })?;
                    self.status = "Exited staging".into();
                    Ok(out)
                }
                Some(_) => self.apply(Action::FinishStaging {
                    choice: StageChoice::Fire,
                }),
            },
            KeyCode::BackTab => {
                self.input.bank = self.clamped_bank().saturating_sub(1);
                self.status = format!("Bank {}", self.input.bank + 1);
                Ok(Outcome::default())
            }
            KeyCode::Tab => {
                let bank = self.clamped_bank();
                self.input.bank = if bank + 1 < self.jam_bank_count() {
                    bank + 1
                } else {
                    bank
                };
                self.status = format!("Bank {}", self.input.bank + 1);
                Ok(Outcome::default())
            }
            KeyCode::Char(':') => {
                self.open_palette(String::new());
                Ok(Outcome::default())
            }
            KeyCode::Char('?') => {
                self.open_help_overlay();
                Ok(Outcome::default())
            }
            KeyCode::Char(c) if octave_step(c).is_some() => {
                let step = octave_step(c).expect("octave key");
                self.input.octave = shift_octave(self.input.octave, step);
                self.status = format!("Octave {}", self.input.octave);
                Ok(Outcome::default())
            }
            KeyCode::Char(c) if SECTION_KEYS.contains(&c) => self.number_key(c),
            // Uppercase lane keys still name lanes, so Caps Lock only accents.
            KeyCode::Char(c) if LANE_KEYS.contains(&c.to_ascii_lowercase()) => {
                self.open_lane_layer(c.to_ascii_lowercase())
            }
            KeyCode::Char(c) => Ok(self.jam_note(c, sustain_notes)?.unwrap_or_default()),
            _ => Ok(Outcome::default()),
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
        self.input.lane_layer = Some(lane);
        self.input.focused_lane = Some(lane);
        let name = self.lane(lane).map_or("?".into(), |l| l.name.clone());
        self.status = format!(
            "{name} · 1–9 live override · {key} toggle override · Alt+x release · Alt+c keep"
        );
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
            self.input.lane_layer = Some(lane);
            return Some(Ok(Outcome::default()));
        }
        match key.code {
            KeyCode::Esc => {
                self.status = "Lane layer closed".into();
                Some(Ok(Outcome::default()))
            }
            KeyCode::Char(c) if Some(c.to_ascii_lowercase()) == self.lane_key(lane) => {
                Some(self.apply(Action::ToggleLane { lane, at: None }))
            }
            KeyCode::Char(c @ '1'..='9') => {
                let index = c as usize - '1' as usize;
                Some(self.lane_launch_at(lane, index).and_then(|entry| {
                    self.apply(Action::Launch {
                        lane,
                        entry,
                        at: None,
                    })
                }))
            }
            _ => None,
        }
    }

    /// The instrument Jam and MIDI notes play: the named lane's instrument,
    /// otherwise what you are on, otherwise the selected lane's instrument.
    pub(crate) fn jam_instrument(&self) -> Option<Id> {
        let lane_instrument = |lane: Id| self.lane(lane).map(|l| l.instrument);
        self.input
            .focused_lane
            .and_then(lane_instrument)
            .or_else(|| self.active_instrument())
            .or_else(|| self.selected_lane.and_then(lane_instrument))
    }

    /// Play a note key. Without any instrument, the preview patch sounds.
    pub(crate) fn jam_note(&mut self, c: char, sustain_notes: bool) -> Result<Option<Outcome>> {
        let Some((semitone, accent)) = note_key(c) else {
            return Ok(None);
        };
        let held = c.to_ascii_lowercase();
        if self.input.held.iter().any(|&(k, _, _)| k == held) {
            return Ok(Some(Outcome::default()));
        }
        let midi = midi_note(self.input.octave, semitone);
        let velocity = if accent { ACCENT_VELOCITY } else { VELOCITY };
        let Some(instrument) = self.jam_instrument() else {
            let mut out = Outcome::default();
            self.start_transient_note_audition(&mut out, None, midi, velocity);
            return Ok(Some(out));
        };
        self.instrument_samples_ready(instrument)?;
        if sustain_notes {
            self.input.held.push((held, instrument, midi));
        }
        Ok(Some(Outcome {
            live_notes_on: vec![InstrumentNoteOn {
                instrument_id: instrument,
                midi,
                velocity,
                sustain: sustain_notes,
                lane_id: self
                    .focused_lane()
                    .filter(|lane| self.lane(*lane).is_some_and(|l| l.instrument == instrument)),
            }],
            ..Outcome::default()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{InstrumentInstance, Project};
    use cadence_core::mixer::{Channel, ChannelKind};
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
        let ch = 1;
        project
            .mixer
            .channels
            .push(Channel::new(ch, ChannelKind::Audio, "Main"));
        let synth_id = 2;
        let kit_id = 3;
        project.instruments.push(InstrumentInstance {
            id: synth_id,
            name: "Lead".into(),
            channel: ch,
            rack: RackPatch::default_synth(),
        });
        project.instruments.push(InstrumentInstance {
            id: kit_id,
            name: "Drums".into(),
            channel: ch,
            rack: make_kit(&[(36, "Kick"), (38, "Snare"), (42, "Hat"), (51, "Ride")]),
        });

        let mut app = App::new_in_memory(project, "jam-kit-octave.json".into()).unwrap();

        // Single-zone synth keeps current octave untouched.
        app.selected_instrument = Some(synth_id);
        app.input.octave = 4;
        app.enter_jam();
        assert_eq!(app.note_octave(), 4);
        app.leave_jam();

        // Multi-zone kit with out-of-range octave (4 = MIDI 60..71 vs pads 36..51) snaps to 2.
        app.selected_instrument = Some(kit_id);
        app.input.octave = 4;
        app.enter_jam();
        assert_eq!(app.note_octave(), 2);
        app.leave_jam();

        // Multi-zone kit with overlapping octave (3 = MIDI 48..59 overlaps Ride 51) preserves 3.
        app.input.octave = 3;
        app.enter_jam();
        assert_eq!(app.note_octave(), 3);
    }
}
