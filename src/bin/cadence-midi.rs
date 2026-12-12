//! A duplex MIDI controller that uses OS ports and line-oriented stdin/stdout.
use anyhow::Result;
use clap::Parser;

#[derive(Parser)]
#[command(
    name = env!("CARGO_BIN_NAME"),
    version,
    about = "Play and inspect virtual MIDI ports on macOS or Linux",
    after_help = "\
Wait for READY, then connect Cadence to this port for both MIDI IN and OUT.
Enter one command per line. Channels are 1–16. Other MIDI bytes are 0–127.
  on CHANNEL NOTE VELOCITY    Press a key with velocity 1–127
  off CHANNEL NOTE            Release a key
  cc CHANNEL CONTROL VALUE    Send a control change
  program CHANNEL NUMBER      Send a program change
  bend CHANNEL VALUE          Pitch bend from -8192 to 8191, centered at 0
  mmc COMMAND                 Send an MMC command (1 stop, 2 play)
  wait MILLISECONDS           Pause the script for up to 60,000 ms
  quit                        Release held keys and close both ports

OK acknowledges a command. FEEDBACK lines contain incoming MIDI in hex."
)]
struct Args {
    /// Name of the virtual MIDI source and destination.
    #[arg(long, default_value = "Cadence Virtual")]
    name: String,
}

fn main() -> Result<()> {
    let args = Args::parse();
    #[cfg(unix)]
    return controller::run(&args.name);
    #[cfg(not(unix))]
    {
        let _ = args;
        anyhow::bail!("Virtual MIDI ports require macOS or Linux")
    }
}

#[cfg(unix)]
mod controller {
    use anyhow::{anyhow, bail, ensure, Context, Result};
    use cadence::host::protocol::{read_bounded_line, RequestLine};
    use cadence_engine::midi::{MidiMessage, VirtualController};
    use std::io::{self, IsTerminal, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread;
    use std::time::Duration;

    const MAX_LINE: usize = 256;
    // Includes the longest MiniLab OLED packet emitted by the feedback encoder.
    const MAX_FEEDBACK: usize = 128;
    const QUEUE_DEPTH: usize = 256;

    #[derive(Debug, PartialEq)]
    enum Command {
        Send(MidiMessage),
        Wait(Duration),
        Quit,
    }

    fn channel(token: &str) -> Result<u8> {
        let channel: u8 = token.parse().context("Expected MIDI channel 1–16")?;
        ensure!((1..=16).contains(&channel), "Expected MIDI channel 1–16");
        Ok(channel - 1)
    }

    fn parse(line: &str) -> Result<Command> {
        let words: Vec<_> = line.split_ascii_whitespace().collect();
        let message = match words.as_slice() {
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
            ["wait", ms] => {
                let delay = Duration::from_millis(ms.parse()?);
                ensure!(
                    delay <= Duration::from_secs(60),
                    "Maximum wait is 60,000 ms"
                );
                return Ok(Command::Wait(delay));
            }
            ["quit"] => return Ok(Command::Quit),
            _ => bail!("Invalid command. See cadence-midi --help"),
        };
        Ok(Command::Send(message))
    }

    fn commands(port: &mut VirtualController) -> Result<()> {
        let mut input = io::stdin().lock();
        let mut line = Vec::new();
        loop {
            match read_bounded_line(&mut input, &mut line, MAX_LINE, true)? {
                RequestLine::Eof => return Ok(()),
                RequestLine::Oversized => bail!("Command exceeds {MAX_LINE} bytes"),
                RequestLine::Complete => {}
            }
            let command = std::str::from_utf8(&line)?.trim();
            if command.is_empty() || command.starts_with('#') {
                continue;
            }
            let result = match parse(command) {
                Ok(Command::Send(message)) => port.send(message),
                Ok(Command::Wait(duration)) => {
                    thread::sleep(duration);
                    Ok(())
                }
                Ok(Command::Quit) => {
                    writeln!(io::stdout(), "OK")?;
                    return Ok(());
                }
                Err(err) => Err(err),
            };
            match result {
                Ok(()) => writeln!(io::stdout(), "OK")?,
                Err(err) if input.is_terminal() => eprintln!("{err:#}"),
                Err(err) => return Err(err).context(format!("Command {command:?}")),
            }
        }
    }

    pub(super) fn run(name: &str) -> Result<()> {
        let (tx, rx) = mpsc::sync_channel(QUEUE_DEPTH);
        let dropped = Arc::new(AtomicUsize::new(0));
        let lost = Arc::clone(&dropped);
        let mut port = VirtualController::open(name, move |bytes| {
            let mut packet = [0; MAX_FEEDBACK];
            if let Some(target) = packet.get_mut(..bytes.len()) {
                target.copy_from_slice(bytes);
                if tx.try_send((packet, bytes.len())).is_ok() {
                    return;
                }
            }
            lost.fetch_add(1, Ordering::Relaxed);
        })?;
        writeln!(io::stdout(), "READY {name}")?;
        let feedback = thread::Builder::new().name("midi-feedback".into()).spawn(
            move || -> io::Result<()> {
                for (packet, len) in rx {
                    let mut output = io::stdout().lock();
                    write!(output, "FEEDBACK")?;
                    for byte in &packet[..len] {
                        write!(output, " {byte:02X}")?;
                    }
                    writeln!(output)?;
                }
                Ok(())
            },
        )?;
        let result = commands(&mut port);
        drop(port);
        feedback
            .join()
            .map_err(|_| anyhow!("MIDI feedback worker stopped"))??;
        result?;
        let count = dropped.load(Ordering::Relaxed);
        ensure!(count == 0, "Dropped {count} MIDI feedback packets");
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn commands_use_human_channels_and_signed_bend() {
            assert_eq!(
                parse("on 10 36 100").unwrap(),
                Command::Send(MidiMessage::NoteOn {
                    channel: 9,
                    note: 36,
                    velocity: 100
                })
            );
            assert_eq!(
                parse("bend 16 -128").unwrap(),
                Command::Send(MidiMessage::PitchBend {
                    channel: 15,
                    value: -128
                })
            );
            for invalid in [
                "on 0 60 123",
                "off 17 60",
                "program 2",
                "cc 1 32 -1",
                "wait 60001",
                "quit now",
            ] {
                assert!(parse(invalid).is_err());
            }
        }
    }
}
