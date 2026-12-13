//! Jam keys and MIDI channels can hold the same physical rack gate. Every
//! attack retriggers the engine, but only the final owner closes the gate.
use super::CaptureSession;
use crate::{LiveNoteEvent, Outcome, RackNoteOff, RackNoteOn};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Jam(char),
    Midi { channel: u8, note: u8 },
}

impl Source {
    fn jam(key: char) -> Self {
        Self::Jam(key.to_ascii_lowercase())
    }
}

#[derive(Default)]
pub(super) struct HeldNotes {
    destinations: BTreeMap<Source, RackNoteOff>,
}

impl HeldNotes {
    fn holds(&self, target: RackNoteOff) -> bool {
        self.destinations.values().any(|note| *note == target)
    }

    fn press(&mut self, key: Source, attack: RackNoteOn) -> Outcome {
        // Jam repeats are keyboard auto-repeat. Repeated MIDI Note On messages
        // are deliberate attacks and refresh the destination for that key.
        if matches!(key, Source::Jam(_)) && self.destinations.contains_key(&key) {
            return Outcome::default();
        }
        let mut out = Outcome::default();
        if attack.sustain {
            let target = RackNoteOff {
                rack_id: attack.rack_id,
                midi: attack.midi,
            };
            if let Some(old) = self.destinations.insert(key, target) {
                if old != target && !self.holds(old) {
                    out.live_notes.push(LiveNoteEvent::Off(old));
                }
            }
        }
        out.live_notes.push(LiveNoteEvent::On(attack));
        out
    }

    /// A shared gate consumes the physical release without sending a note-off.
    /// A key we never held can still belong to a controller mapping.
    fn release(&mut self, source: Source) -> Option<Outcome> {
        let target = self.destinations.remove(&source)?;
        Some(Outcome::releasing((!self.holds(target)).then_some(target)))
    }

    fn drain(&mut self, matches: impl Fn(Source) -> bool) -> Vec<RackNoteOff> {
        let mut releases = Vec::new();
        self.destinations.retain(|&key, note| {
            if matches(key) {
                releases.push(*note);
                false
            } else {
                true
            }
        });
        if !releases.is_empty() {
            let mut retained: BTreeSet<_> = self.destinations.values().copied().collect();
            releases.retain(|&note| retained.insert(note));
        }
        releases
    }
}

impl CaptureSession {
    pub(crate) fn held_pitches(&self) -> Vec<u8> {
        let mut notes: Vec<_> = self
            .notes
            .destinations
            .values()
            .map(|note| note.midi)
            .collect();
        notes.sort_unstable();
        notes.dedup();
        notes
    }

    pub(crate) fn midi_holds(&self, pitch: u8) -> bool {
        self.notes
            .destinations
            .keys()
            .any(|key| matches!(key, Source::Midi { note, .. } if *note == pitch))
    }

    pub(crate) fn press_jam_key(&mut self, key: char, attack: RackNoteOn) -> Outcome {
        self.notes.press(Source::jam(key), attack)
    }

    pub(crate) fn release_jam_key(&mut self, key: char) -> Outcome {
        self.notes.release(Source::jam(key)).unwrap_or_default()
    }

    pub(crate) fn press_midi_note(&mut self, channel: u8, attack: RackNoteOn) -> Outcome {
        self.notes.press(
            Source::Midi {
                channel,
                note: attack.midi,
            },
            attack,
        )
    }

    pub(crate) fn release_midi_note(&mut self, channel: u8, note: u8) -> Option<Outcome> {
        self.notes.release(Source::Midi { channel, note })
    }

    pub(crate) fn release_jam_notes(&mut self) -> Outcome {
        Outcome::releasing(self.notes.drain(|source| matches!(source, Source::Jam(_))))
    }

    pub(super) fn release_midi_notes(&mut self) -> Vec<RackNoteOff> {
        self.notes
            .drain(|source| matches!(source, Source::Midi { .. }))
    }

    pub(crate) fn release_all_notes(&mut self) -> Outcome {
        Outcome::releasing(self.notes.drain(|_| true))
    }
}
