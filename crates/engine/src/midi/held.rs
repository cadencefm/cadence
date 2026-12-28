use super::MidiMessage;

/// The keys that are down on each channel, learned from the messages that move them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldKeys {
    channels: [u128; 16],
}

impl HeldKeys {
    /// Follows a message on its way past. One that no port could carry moves no key.
    pub fn observe(&mut self, message: MidiMessage) {
        let (channel, note, down) = match message {
            MidiMessage::NoteOn { channel, note, .. } => (channel, note, true),
            MidiMessage::NoteOff { channel, note } => (channel, note, false),
            MidiMessage::Control { .. }
            | MidiMessage::ProgramChange { .. }
            | MidiMessage::PitchBend { .. }
            | MidiMessage::Mmc { .. } => return,
        };
        let keys = self.channels.get_mut(usize::from(channel));
        if let (Some(keys), Some(key)) = (keys, 1u128.checked_shl(note.into())) {
            if down {
                *keys |= key;
            } else {
                *keys &= !key;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Lets go of every key and returns the messages that say so.
    pub fn release(&mut self) -> impl Iterator<Item = MidiMessage> {
        let channels = std::mem::take(self).channels;
        (0..).zip(channels).flat_map(|(channel, keys)| {
            (0..128)
                .filter(move |note| keys >> note & 1 == 1)
                .map(move |note| MidiMessage::NoteOff { channel, note })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_still_down_is_released_once_on_its_own_channel() {
        let press = |channel, note| MidiMessage::NoteOn {
            channel,
            note,
            velocity: 90,
        };
        let release = |channel, note| MidiMessage::NoteOff { channel, note };
        let mut held = HeldKeys::default();
        for message in [
            press(15, 127),
            press(0, 60),
            press(0, 60),
            press(0, 0),
            press(2, 64),
            release(2, 64),
            release(1, 60),
            press(16, 60),
            press(0, 128),
        ] {
            held.observe(message);
        }
        assert!(!held.is_empty());
        let released: Vec<_> = held.release().collect();
        assert_eq!(released, [release(0, 0), release(0, 60), release(15, 127)]);
        assert!(held.is_empty());
        assert_eq!(held.release().count(), 0);
    }
}
