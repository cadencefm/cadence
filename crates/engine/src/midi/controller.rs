//! Paired virtual MIDI endpoints for driving a workstation through its OS ports.
use super::MidiMessage;
use anyhow::{anyhow, ensure, Context, Result};
use midir::os::unix::{VirtualInput, VirtualOutput};

/// A virtual MIDI source for notes and controls, and a destination for feedback.
/// The two ports exist only while this controller is alive.
pub struct VirtualController {
    source: midir::MidiOutputConnection,
    _destination: midir::MidiInputConnection<()>,
    held: [u128; 16],
}

impl VirtualController {
    /// Feedback runs on the MIDI callback thread. Copy the packet into a bounded
    /// queue there and perform any decoding or I/O on a separate thread.
    pub fn open(name: &str, mut feedback: impl FnMut(&[u8]) + Send + 'static) -> Result<Self> {
        ensure!(
            !name.trim().is_empty() && !name.chars().any(char::is_control),
            "Choose a printable, nonempty MIDI port name"
        );
        let source = midir::MidiOutput::new(name)
            .context("Opening virtual MIDI source")?
            .create_virtual(name)
            .map_err(|error| anyhow!("Creating MIDI source {name}: {error}"))?;
        let mut input = midir::MidiInput::new(name).context("Opening virtual MIDI destination")?;
        input.ignore(midir::Ignore::Time | midir::Ignore::ActiveSense);
        let destination = input
            .create_virtual(name, move |_, packet, _| feedback(packet), ())
            .map_err(|error| anyhow!("Creating MIDI destination {name}: {error}"))?;
        Ok(Self {
            source,
            _destination: destination,
            held: [0; 16],
        })
    }

    pub fn send(&mut self, message: MidiMessage) -> Result<()> {
        transmit(message, |packet| {
            self.source.send(packet).context("Sending virtual MIDI")
        })?;
        match message {
            MidiMessage::NoteOn { channel, note, .. } => {
                self.held[usize::from(channel)] |= 1u128 << note;
            }
            MidiMessage::NoteOff { channel, note } => {
                self.held[usize::from(channel)] &= !(1u128 << note);
            }
            MidiMessage::Control { .. }
            | MidiMessage::ProgramChange { .. }
            | MidiMessage::PitchBend { .. }
            | MidiMessage::Mmc { .. } => {}
        }
        Ok(())
    }

    /// Release every key that is still down. Reports the first failure after trying them all.
    pub fn release_held(&mut self) -> Result<()> {
        let mut result = Ok(());
        for (channel, mut notes) in self.held.into_iter().enumerate() {
            while notes != 0 {
                let released = self.send(MidiMessage::NoteOff {
                    channel: channel as u8,
                    note: notes.trailing_zeros() as u8,
                });
                result = result.and(released);
                notes &= notes - 1;
            }
        }
        result
    }
}

impl Drop for VirtualController {
    fn drop(&mut self) {
        let _ = self.release_held();
    }
}

/// Send only canonical messages. The receiver's parser enforces the same
/// channel, data-byte and bend limits before any packet reaches a port.
fn transmit(message: MidiMessage, send: impl FnOnce(&[u8]) -> Result<()>) -> Result<()> {
    let raw;
    let packet: &[u8] = match message {
        MidiMessage::NoteOn {
            channel,
            note,
            velocity,
        } => &[0x90 | channel, note, velocity],
        MidiMessage::NoteOff { channel, note } => &[0x80 | channel, note, 0],
        MidiMessage::Control {
            channel,
            controller,
            value,
        } => &[0xb0 | channel, controller, value],
        MidiMessage::ProgramChange { channel, program } => &[0xc0 | channel, program],
        MidiMessage::PitchBend { channel, value } => {
            raw = i32::from(value) + 8192;
            &[0xe0 | channel, (raw & 0x7f) as u8, (raw >> 7) as u8]
        }
        MidiMessage::Mmc { command } => &[0xf0, 0x7f, 0x7f, 0x06, command, 0xf7],
    };
    ensure!(
        MidiMessage::parse(packet) == Some(message),
        "Invalid MIDI message {message:?}"
    );
    send(packet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use MidiMessage::*;

    #[test]
    fn virtual_controls_emit_channel_voice_and_transport_packets() {
        let cases: &[(MidiMessage, &[u8])] = &[
            (
                NoteOn {
                    channel: 15,
                    note: 127,
                    velocity: 1,
                },
                &[0x9f, 127, 1],
            ),
            (
                NoteOff {
                    channel: 9,
                    note: 36,
                },
                &[0x89, 36, 0],
            ),
            (
                Control {
                    channel: 0,
                    controller: 86,
                    value: 100,
                },
                &[0xb0, 86, 100],
            ),
            (
                ProgramChange {
                    channel: 3,
                    program: 10,
                },
                &[0xc3, 10],
            ),
            (
                PitchBend {
                    channel: 2,
                    value: -8192,
                },
                &[0xe2, 0, 0],
            ),
            (
                PitchBend {
                    channel: 2,
                    value: 8191,
                },
                &[0xe2, 127, 127],
            ),
            (Mmc { command: 2 }, &[0xf0, 0x7f, 0x7f, 0x06, 2, 0xf7]),
        ];
        for &(message, expected) in cases {
            let mut bytes = Vec::new();
            transmit(message, |packet| {
                bytes.extend_from_slice(packet);
                Ok(())
            })
            .unwrap();
            assert_eq!(bytes, expected);
        }
        for invalid in [
            NoteOn {
                channel: 16,
                note: 60,
                velocity: 1,
            },
            NoteOn {
                channel: 0,
                note: 60,
                velocity: 0,
            },
            NoteOff {
                channel: 0,
                note: 128,
            },
            PitchBend {
                channel: 0,
                value: -8193,
            },
            PitchBend {
                channel: 0,
                value: 8192,
            },
        ] {
            assert!(transmit(invalid, |_| panic!("invalid message reached output")).is_err());
        }
    }
}
