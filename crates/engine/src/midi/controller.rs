//! Paired virtual MIDI endpoints for driving a workstation through its OS ports.
use super::{HeldKeys, MidiMessage};
use anyhow::{anyhow, ensure, Context, Result};
use midir::os::unix::{VirtualInput, VirtualOutput};

/// A virtual MIDI source for notes and controls, and a destination for feedback.
/// The two ports exist only while this controller is alive.
pub struct VirtualController {
    source: midir::MidiOutputConnection,
    _destination: midir::MidiInputConnection<()>,
    held: HeldKeys,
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
            held: HeldKeys::default(),
        })
    }

    pub fn send(&mut self, message: MidiMessage) -> Result<()> {
        let mut buffer = [0; MidiMessage::MAX_BYTES];
        let packet = message
            .encode(&mut buffer)
            .with_context(|| format!("Invalid MIDI message {message:?}"))?;
        self.source.send(packet).context("Sending virtual MIDI")?;
        self.held.observe(message);
        Ok(())
    }
}

impl Drop for VirtualController {
    fn drop(&mut self) {
        for release in self.held.release() {
            let _ = self.send(release);
        }
    }
}
