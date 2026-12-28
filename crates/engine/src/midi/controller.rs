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
        let mut buffer = [0; MidiMessage::MAX_BYTES];
        let packet = message
            .encode(&mut buffer)
            .with_context(|| format!("Invalid MIDI message {message:?}"))?;
        self.source.send(packet).context("Sending virtual MIDI")?;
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
