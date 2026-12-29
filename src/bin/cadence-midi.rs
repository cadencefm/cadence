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
  at MILLISECONDS COMMAND     Send a MIDI command in time with the first one that has a time.
                              A time that goes back starts a new count
  play FILE                   Perform a file of the commands above, then release its keys.
                              In a terminal, any new line stops it
  unplug                      Pull the cable out without releasing any keys
  plug MILLISECONDS           Plug it back in. It ignores everything while it starts, which
                              takes this long. A MiniLab 3 needs about 3000
  quit                        Release held keys and close both ports

Record a file from a real controller with cadence-midi-log.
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
    use anyhow::{anyhow, ensure, Context, Result};
    use cadence::host::protocol::{read_bounded_line, RequestLine};
    use cadence::midi_script::{Clock, Command, Performance, MAX_LINE};
    use cadence_engine::midi::{MidiMessage, VirtualController};
    use std::io::{self, IsTerminal, Write};
    use std::mem;
    use std::ops::ControlFlow;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    // Includes the longest MiniLab OLED packet emitted by the feedback encoder.
    const MAX_FEEDBACK: usize = 128;
    const QUEUE_DEPTH: usize = 256;

    /// Standard input, read on its own thread so that a replay can notice a new line.
    struct Lines {
        received: mpsc::Receiver<Result<String>>,
        next: Option<Result<String>>,
        /// Someone at a terminal can end a replay. A script's next command waits its turn.
        typed: bool,
    }

    impl Lines {
        fn from_stdin() -> Self {
            let (lines, received) = mpsc::sync_channel(QUEUE_DEPTH);
            thread::spawn(move || {
                if let Err(err) = read_stdin(&lines) {
                    let _ = lines.send(Err(err));
                }
            });
            Self {
                received,
                next: None,
                typed: io::stdin().is_terminal(),
            }
        }

        fn next(&mut self) -> Option<Result<String>> {
            self.next.take().or_else(|| self.received.recv().ok())
        }

        /// Lets time pass during a replay until a typed line, or the end of input, ends it.
        fn pause(&mut self, time: Duration) -> ControlFlow<()> {
            if !self.typed {
                return sleep(time);
            }
            match self.received.recv_timeout(time) {
                Err(RecvTimeoutError::Timeout) => return ControlFlow::Continue(()),
                Err(RecvTimeoutError::Disconnected) => {}
                Ok(line) => self.next = Some(line),
            }
            ControlFlow::Break(())
        }
    }

    fn read_stdin(lines: &mpsc::SyncSender<Result<String>>) -> Result<()> {
        let mut input = io::stdin().lock();
        let mut line = Vec::new();
        loop {
            let text = match read_bounded_line(&mut input, &mut line, MAX_LINE, true)? {
                RequestLine::Eof => return Ok(()),
                RequestLine::Oversized => Err(anyhow!("Command exceeds {MAX_LINE} bytes")),
                RequestLine::Complete => {
                    String::from_utf8(mem::take(&mut line)).context("Expected text")
                }
            };
            if lines.send(text).is_err() {
                return Ok(());
            }
        }
    }

    fn sleep(time: Duration) -> ControlFlow<()> {
        thread::sleep(time);
        ControlFlow::Continue(())
    }

    #[derive(Debug, PartialEq)]
    enum Act {
        Send(MidiMessage),
        Unplug,
        Plug(Duration),
    }

    /// Runs one command after another until `quit` or the end of input.
    fn session(
        mut lines: Lines,
        mut out: impl Write,
        mut act: impl FnMut(Act) -> Result<()>,
    ) -> Result<()> {
        let mut clock = Clock::default();
        while let Some(line) = lines.next() {
            let command = line.and_then(|line| {
                Command::read(&line).with_context(|| format!("Command {:?}", line.trim()))
            });
            let result = match command {
                Ok(None) => continue,
                Ok(Some(Command::Quit)) => {
                    writeln!(out, "OK")?;
                    break;
                }
                Ok(Some(Command::Play(path))) => match Performance::read(&path) {
                    Ok(performance) => {
                        if lines.typed {
                            writeln!(out, "PLAYING {} · press Enter to stop", path.display())?;
                        }
                        performance.play(|time| lines.pause(time), |m| act(Act::Send(m)))
                    }
                    Err(err) => Err(err),
                },
                Ok(Some(Command::Step(step))) => clock
                    .perform(step, sleep, |message| act(Act::Send(message)))
                    .map(drop),
                Ok(Some(Command::Unplug)) => act(Act::Unplug),
                Ok(Some(Command::Plug(starting))) => act(Act::Plug(starting)),
                Err(err) => Err(err),
            };
            match result {
                Ok(()) => writeln!(out, "OK")?,
                Err(err) if lines.typed => eprintln!("{err:#}"),
                Err(err) => return Err(err),
            }
        }
        Ok(())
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
        let result = session(Lines::from_stdin(), io::stdout(), |act| match act {
            Act::Send(message) => port.send(message),
            Act::Unplug => port.unplug(),
            Act::Plug(starting) => port.plug(starting),
        });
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

        const PRESS: Act = Act::Send(MidiMessage::NoteOn {
            channel: 0,
            note: 60,
            velocity: 96,
        });
        const RELEASE: Act = Act::Send(MidiMessage::NoteOff {
            channel: 0,
            note: 60,
        });

        /// The outcome, what was printed and what was sent when `input` arrives at once.
        fn run(input: &[&str], typed: bool) -> (Result<()>, String, Vec<Act>) {
            let (lines, received) = mpsc::sync_channel(QUEUE_DEPTH);
            for &line in input {
                lines.send(Ok(line.to_owned())).unwrap();
            }
            drop(lines);
            let next = None;
            let (mut out, mut acts) = (Vec::new(), Vec::new());
            let lines = Lines {
                received,
                next,
                typed,
            };
            let result = session(lines, &mut out, |act| {
                acts.push(act);
                Ok(())
            });
            (result, String::from_utf8(out).unwrap(), acts)
        }

        #[test]
        fn a_typed_line_stops_a_replay_and_still_takes_effect() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("long.txt");
            std::fs::write(&file, "at 0 on 1 60 96\nat 3600000 cc 1 1 1\n").unwrap();
            let play = format!("play {}", file.display());
            let (result, out, sent) = run(&[&play, "on 1 60 96", "off 1 60"], true);
            result.unwrap();
            assert_eq!(sent, [PRESS, RELEASE, PRESS, RELEASE]);
            assert!(
                out.starts_with("PLAYING") && out.ends_with("OK\nOK\nOK\n"),
                "{out}"
            );
        }

        #[test]
        fn a_script_waits_for_its_replay_and_stops_at_a_mistake() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("short.txt");
            std::fs::write(&file, "at 0 on 1 60 96\nat 20 off 1 60\n").unwrap();
            let play = format!("play {}", file.display());
            let (result, out, sent) = run(&[&play, "", "on 1 60 96", "on 1 60 200", "quit"], false);
            assert!(result.is_err());
            assert_eq!(sent, [PRESS, RELEASE, PRESS]);
            assert_eq!(out, "OK\nOK\n");
        }

        #[test]
        fn a_script_pulls_the_cable_and_plugs_it_back_in() {
            let (result, _, acts) = run(&["on 1 60 96", "unplug", "plug 3000"], false);
            result.unwrap();
            let starting = Duration::from_secs(3);
            assert_eq!(acts, [PRESS, Act::Unplug, Act::Plug(starting)]);
            assert!(run(&["plug"], false).0.is_err());
        }

        #[test]
        fn a_typed_mistake_leaves_the_session_open() {
            let (result, out, sent) = run(&["on 1 60 0", "off 1 60", "quit", "on 1 60 96"], true);
            result.unwrap();
            assert_eq!(
                (out.as_str(), sent.as_slice()),
                ("OK\nOK\n", &[RELEASE][..])
            );
        }
    }
}
