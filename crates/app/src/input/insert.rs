//! Step Insert mode (`i` on editable Pattern Notes): piano-keyboard and scale-degree step entry.
use super::keyboard::{midi_note, note_key, octave_step, shift_octave, ACCENT_VELOCITY};
use super::*;
use crate::editing::{step_voices_sorted_in_key, StepVoiceSlot};
use cadence_core::music::{Pitch, DEFAULT_VELOCITY};

impl App {
    pub(crate) fn handle_insert(&mut self, key: KeyEvent) -> Result<Outcome> {
        if key.kind == KeyEventKind::Repeat {
            return Ok(Outcome::default());
        }
        if let KeyCode::Char(c) = key.code {
            if let Some(step) = octave_step(c) {
                self.input.octave = shift_octave(self.input.octave, step);
                self.status = format!("Octave {}", self.input.octave);
                return Ok(Outcome::default());
            }
        }
        let mut events = self.current_notes()?;
        let (root, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root, scale, &events);
        let multi_voice = voices.len() > 1;
        let selected_slot = voices
            .get(self.note_voice.min(voices.len().saturating_sub(1)))
            .map_or(StepVoiceSlot::Event(0), |v| v.slot);
        let (mut audition, mut audition_vel) = (
            false,
            events.first().map_or(DEFAULT_VELOCITY, |ev| ev.velocity),
        );
        let midi = match key.code {
            KeyCode::Char('.') => {
                events.clear();
                0
            }
            KeyCode::Char(c @ '1'..='8') => {
                let pitch = Pitch::degree(i16::from(c as u8 - b'0'));
                if multi_voice {
                    match selected_slot {
                        StepVoiceSlot::Event(ev_idx) if ev_idx < events.len() => {
                            events[ev_idx].pitch = pitch;
                            audition_vel = events[ev_idx].velocity;
                        }
                        StepVoiceSlot::Chord { event, tone }
                            if event < events.len() && tone < events[event].chord.len() =>
                        {
                            events[event].chord[tone].pitch = pitch;
                            audition_vel = events[event].chord[tone].velocity;
                        }
                        _ => {}
                    }
                } else if let Some(ev) = events.first_mut() {
                    ev.pitch = pitch;
                    ev.chord.clear();
                    audition_vel = ev.velocity;
                } else {
                    let ev = NoteEvent::note(self.cursor as u32, pitch);
                    audition_vel = ev.velocity;
                    events.push(ev);
                }
                audition = true;
                self.editing_midi_of(pitch)
            }
            KeyCode::Char(c) => {
                let Some((semitone, accent)) = note_key(c) else {
                    return Ok(Outcome::default());
                };
                let midi = midi_note(self.input.octave, semitone);
                // A piano key writes the note it sounds: fixed for a kit, a degree in the active
                // placement/section/song key otherwise.
                let pitch = self.pitch_for_midi(midi);
                if multi_voice {
                    match selected_slot {
                        StepVoiceSlot::Event(ev_idx) if ev_idx < events.len() => {
                            events[ev_idx].pitch = pitch;
                            if accent {
                                events[ev_idx].velocity = ACCENT_VELOCITY;
                            }
                            audition_vel = events[ev_idx].velocity;
                        }
                        StepVoiceSlot::Chord { event, tone }
                            if event < events.len() && tone < events[event].chord.len() =>
                        {
                            events[event].chord[tone].pitch = pitch;
                            if accent {
                                events[event].chord[tone].velocity = ACCENT_VELOCITY;
                            }
                            audition_vel = events[event].chord[tone].velocity;
                        }
                        _ => {}
                    }
                } else if let Some(ev) = events.first_mut() {
                    ev.pitch = pitch;
                    if accent {
                        ev.velocity = ACCENT_VELOCITY;
                    }
                    ev.chord.clear();
                    audition_vel = ev.velocity;
                } else {
                    let mut ev = NoteEvent::note(self.cursor as u32, pitch);
                    if accent {
                        ev.velocity = ACCENT_VELOCITY;
                    }
                    audition_vel = ev.velocity;
                    events.push(ev);
                }
                audition = true;
                midi
            }
            KeyCode::Left => {
                self.cursor = self.cursor.saturating_sub(1);
                self.clamp_note_voice();
                return Ok(Outcome::default());
            }
            KeyCode::Right => {
                self.cursor = (self.cursor + 1).min(self.current_length().saturating_sub(1));
                self.clamp_note_voice();
                return Ok(Outcome::default());
            }
            _ => return Ok(Outcome::default()),
        };
        let edit = self.edits_for_current_notes(events)?;
        let mut out = self.apply(Action::Edit { edit })?;
        if audition {
            self.attach_note_audition(&mut out, midi, audition_vel);
        }
        self.cursor = (self.cursor + 1) % self.current_length().max(1);
        self.clamp_note_voice();
        self.input.workspace_mode = crate::state::WorkspaceMode::Insert;
        Ok(out)
    }
}
