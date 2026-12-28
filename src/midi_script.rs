//! The text form of a controller performance. `cadence-midi-log` writes it from a
//! physical controller and `cadence-midi` plays it through a virtual one.
use anyhow::{bail, ensure, Context, Result};
use cadence_engine::midi::{MidiMessage, ReceivedMidi};
use std::fmt;
use std::io::{self, Write};
use std::str::FromStr;
use std::time::Duration;

const MAX_WAIT: Duration = Duration::from_secs(60);
const MAX_TIME: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Send {
        /// Position in the performance. Without one, the message goes out immediately.
        at: Option<Duration>,
        message: MidiMessage,
    },
    Wait(Duration),
    Quit,
}

fn channel(token: &str) -> Result<u8> {
    let channel: u8 = token.parse().context("Expected MIDI channel 1–16")?;
    ensure!((1..=16).contains(&channel), "Expected MIDI channel 1–16");
    Ok(channel - 1)
}

fn position(token: &str) -> Result<Duration> {
    let ms: f64 = token.parse().context("Expected a time in milliseconds")?;
    ensure!(
        (0.0..=MAX_TIME.as_secs_f64() * 1e3).contains(&ms),
        "Expected a time from 0 ms to 24 hours"
    );
    Ok(Duration::from_micros((ms * 1e3).round() as u64))
}

fn message(words: &[&str]) -> Result<MidiMessage> {
    Ok(match words {
        ["on", ch, note, velocity] => MidiMessage::NoteOn {
            channel: channel(ch)?,
            note: note.parse()?,
            velocity: velocity.parse()?,
        },
        ["off", ch, note] => MidiMessage::NoteOff {
            channel: channel(ch)?,
            note: note.parse()?,
        },
        ["cc", ch, number, value] => MidiMessage::Control {
            channel: channel(ch)?,
            controller: number.parse()?,
            value: value.parse()?,
        },
        ["program", ch, number] => MidiMessage::ProgramChange {
            channel: channel(ch)?,
            program: number.parse()?,
        },
        ["bend", ch, value] => MidiMessage::PitchBend {
            channel: channel(ch)?,
            value: value.parse()?,
        },
        ["mmc", command] => MidiMessage::Mmc {
            command: command.parse()?,
        },
        _ => bail!("Invalid command. See cadence-midi --help"),
    })
}

impl FromStr for Command {
    type Err = anyhow::Error;

    fn from_str(line: &str) -> Result<Self> {
        let words: Vec<_> = line.split_ascii_whitespace().collect();
        Ok(match words.as_slice() {
            ["quit"] => Self::Quit,
            ["wait", ms] => {
                let delay = Duration::from_millis(ms.parse()?);
                ensure!(delay <= MAX_WAIT, "Maximum wait is 60,000 ms");
                Self::Wait(delay)
            }
            ["at", ms, words @ ..] => Self::Send {
                at: Some(position(ms)?),
                message: message(words)?,
            },
            words => Self::Send {
                at: None,
                message: message(words)?,
            },
        })
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (at, message) = match *self {
            Self::Quit => return f.write_str("quit"),
            Self::Wait(delay) => return write!(f, "wait {}", delay.as_millis()),
            Self::Send { at, message } => (at, message),
        };
        if let Some(at) = at {
            let micros = at.as_micros();
            write!(f, "at {}.{:03} ", micros / 1000, micros % 1000)?;
        }
        match message {
            MidiMessage::NoteOn {
                channel,
                note,
                velocity,
            } => write!(f, "on {} {note} {velocity}", channel + 1),
            MidiMessage::NoteOff { channel, note } => write!(f, "off {} {note}", channel + 1),
            MidiMessage::Control {
                channel,
                controller,
                value,
            } => write!(f, "cc {} {controller} {value}", channel + 1),
            MidiMessage::ProgramChange { channel, program } => {
                write!(f, "program {} {program}", channel + 1)
            }
            MidiMessage::PitchBend { channel, value } => {
                write!(f, "bend {} {value}", channel + 1)
            }
            MidiMessage::Mmc { command } => write!(f, "mmc {command}"),
        }
    }
}

/// Writes a performance as it arrives, timed from its first message.
pub struct Log<W> {
    out: W,
    start: Option<Duration>,
    length: Duration,
    messages: usize,
    lost: u64,
}

impl<W: Write> Log<W> {
    pub fn new(out: W) -> Self {
        Self {
            out,
            start: None,
            length: Duration::ZERO,
            messages: 0,
            lost: 0,
        }
    }

    /// Everything passed here has reached the writer when this returns.
    pub fn record(&mut self, received: Vec<ReceivedMidi>) -> io::Result<()> {
        if received.is_empty() {
            return Ok(());
        }
        for event in received {
            match event {
                ReceivedMidi::Message { at, message } => {
                    let at = at.saturating_sub(*self.start.get_or_insert(at));
                    let command = Command::Send {
                        at: Some(at),
                        message,
                    };
                    writeln!(self.out, "{command}")?;
                    self.length = self.length.max(at);
                    self.messages += 1;
                }
                ReceivedMidi::Lost(count) => {
                    writeln!(self.out, "# {count} messages lost here")?;
                    self.lost += count.get();
                }
            }
        }
        self.out.flush()
    }

    pub fn messages(&self) -> usize {
        self.messages
    }

    pub fn length(&self) -> Duration {
        self.length
    }

    /// Messages the performance is missing.
    pub fn lost(&self) -> u64 {
        self.lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;

    fn send(at: Option<Duration>, message: MidiMessage) -> Command {
        Command::Send { at, message }
    }

    #[test]
    fn commands_use_human_channels_signed_bend_and_performance_time() {
        let key = MidiMessage::NoteOn {
            channel: 9,
            note: 36,
            velocity: 100,
        };
        let bend = MidiMessage::PitchBend {
            channel: 15,
            value: -128,
        };
        assert_eq!("on 10 36 100".parse::<Command>().unwrap(), send(None, key));
        assert_eq!("bend 16 -128".parse::<Command>().unwrap(), send(None, bend));
        assert_eq!(
            "at 1250.5 on 10 36 100".parse::<Command>().unwrap(),
            send(Some(Duration::from_micros(1_250_500)), key)
        );
        for invalid in [
            "on 0 60 123",
            "off 17 60",
            "program 2",
            "cc 1 32 -1",
            "wait 60001",
            "quit now",
            "at",
            "at 10",
            "at -1 off 1 60",
            "at NaN off 1 60",
            "at inf off 1 60",
            "at 86400001 off 1 60",
            "at 10 wait 10",
            "at 10 at 20 off 1 60",
        ] {
            assert!(invalid.parse::<Command>().is_err(), "{invalid}");
        }
    }

    #[test]
    fn a_logged_performance_reads_back_with_its_timing_and_gaps() {
        let channel = 2;
        let messages = [
            MidiMessage::NoteOn {
                channel,
                note: 60,
                velocity: 1,
            },
            MidiMessage::Control {
                channel,
                controller: 64,
                value: 127,
            },
            MidiMessage::PitchBend {
                channel,
                value: -8192,
            },
            MidiMessage::ProgramChange {
                channel,
                program: 7,
            },
            MidiMessage::Mmc { command: 2 },
            MidiMessage::NoteOff { channel, note: 60 },
        ];
        let origin = Duration::from_secs(812_345);
        let time = |index: usize| Duration::from_micros(index as u64 * 333_333);
        let mut played: Vec<_> = messages
            .iter()
            .enumerate()
            .map(|(index, &message)| ReceivedMidi::Message {
                at: origin + time(index),
                message,
            })
            .collect();
        played.insert(3, ReceivedMidi::Lost(NonZeroU64::new(4).unwrap()));

        let mut text = Vec::new();
        let mut log = Log::new(&mut text);
        let later = played.split_off(2);
        log.record(played).unwrap();
        log.record(later).unwrap();
        assert_eq!((log.messages(), log.lost()), (messages.len(), 4));
        assert_eq!(log.length(), time(messages.len() - 1));

        let text = String::from_utf8(text).unwrap();
        assert_eq!(text.lines().nth(3), Some("# 4 messages lost here"));
        let read: Vec<Command> = text
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| line.parse().unwrap())
            .collect();
        let expected: Vec<_> = messages
            .iter()
            .enumerate()
            .map(|(index, &message)| send(Some(time(index)), message))
            .collect();
        assert_eq!(read, expected);
    }
}
