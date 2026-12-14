//! MIDI as data: ports found, and messages in and out.

/// A complete scan of one MIDI direction. The previous endpoint may have
/// disappeared even if another device now has the very same display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiPortScan {
    pub names: Vec<String>,
    pub connection_lost: bool,
}

impl From<Vec<String>> for MidiPortScan {
    fn from(names: Vec<String>) -> Self {
        Self {
            names,
            connection_lost: false,
        }
    }
}

/// A transport gap is ordered between accepted events. It also arrives
/// when the lost event was the last key release before the input went idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiInputEvent {
    Message(MidiMessage),
    Lost(std::num::NonZeroU64),
}

impl From<MidiMessage> for MidiInputEvent {
    fn from(message: MidiMessage) -> Self {
        Self::Message(message)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiMessage {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
    },
    ProgramChange {
        channel: u8,
        program: u8,
    },
    Control {
        channel: u8,
        controller: u8,
        value: u8,
    },
    PitchBend {
        channel: u8,
        /// Signed 14-bit pitch bend (`-8192..=8191`, `0` = center).
        value: i16,
    },
    /// Universal MIDI Machine Control SysEx (`F0 7F <dev> 06 <cmd> F7`):
    /// `0x01` Stop, `0x02` Play, `0x06` Record, `0x09` Pause.
    Mmc {
        command: u8,
    },
}

impl MidiMessage {
    /// Parse a channel-voice message or universal MMC transport SysEx.
    /// A Note On with zero velocity is normalized to a Note Off.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (&status, data) = bytes.split_first()?;
        if status == 0xf0 {
            // Standard MMC SysEx: F0 7F <device_id> 06 <command> F7
            if bytes.len() == 6
                && bytes[1] == 0x7f
                && bytes[2] < 0x80
                && bytes[3] == 0x06
                && bytes[4] < 0x80
                && bytes[bytes.len() - 1] == 0xf7
            {
                return Some(Self::Mmc { command: bytes[4] });
            }
            return None;
        }
        let channel = status & 0x0f;
        let byte = |i: usize| data.get(i).copied().filter(|b| *b < 0x80);
        match status & 0xf0 {
            0x80 => Some(Self::NoteOff {
                channel,
                note: byte(0)?,
            }),
            0x90 => {
                let note = byte(0)?;
                match byte(1)? {
                    0 => Some(Self::NoteOff { channel, note }),
                    velocity => Some(Self::NoteOn {
                        channel,
                        note,
                        velocity,
                    }),
                }
            }
            0xb0 => Some(Self::Control {
                channel,
                controller: byte(0)?,
                value: byte(1)?,
            }),
            0xc0 => Some(Self::ProgramChange {
                channel,
                program: byte(0)?,
            }),
            0xe0 => {
                let lsb = i16::from(byte(0)?);
                let msb = i16::from(byte(1)?);
                Some(Self::PitchBend {
                    channel,
                    value: ((msb << 7) | lsb) - 8192,
                })
            }
            _ => None,
        }
    }
}
