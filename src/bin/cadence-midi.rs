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
  at MILLISECONDS COMMAND     Send a MIDI command in time with the first one that has a time
  play FILE                   Perform a file of these commands, then release its keys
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
    use anyhow::{anyhow, bail, ensure, Context, Result};
    use cadence::host::protocol::{read_bounded_line, RequestLine};
    use cadence::midi_script::Command;
    use cadence_engine::midi::VirtualController;
    use std::fs::File;
    use std::io::{self, BufRead, BufReader, IsTerminal, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread;
    use std::time::{Duration, Instant};

    const MAX_LINE: usize = 256;
    // Includes the longest MiniLab OLED packet emitted by the feedback encoder.
    const MAX_FEEDBACK: usize = 128;
    const QUEUE_DEPTH: usize = 256;

    /// Keeps timed commands at their distance from the first one, which goes out at once.
    #[derive(Default)]
    struct Clock(Option<(Instant, Duration)>);

    impl Clock {
        fn wait_for(&mut self, at: Duration) {
            // One long sleep can overrun by milliseconds, so approach the deadline in steps.
            const MARGIN: Duration = Duration::from_millis(5);
            const STEP: Duration = Duration::from_micros(200);
            let (start, first) = *self.0.get_or_insert_with(|| (Instant::now(), at));
            let deadline = start + at.saturating_sub(first);
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return;
                }
                thread::sleep(if left > MARGIN {
                    left - MARGIN
                } else {
                    left.min(STEP)
                });
            }
        }
    }

    /// The next line that is neither blank nor a comment.
    fn next_line<'a>(input: &mut impl BufRead, line: &'a mut Vec<u8>) -> Result<Option<&'a str>> {
        loop {
            match read_bounded_line(input, line, MAX_LINE, true)? {
                RequestLine::Eof => return Ok(None),
                RequestLine::Oversized => bail!("Command exceeds {MAX_LINE} bytes"),
                RequestLine::Complete => {}
            }
            let text = std::str::from_utf8(line)?.trim();
            if !text.is_empty() && !text.starts_with('#') {
                break;
            }
        }
        Ok(Some(std::str::from_utf8(line)?.trim()))
    }

    /// Returns false once the script asks to stop.
    fn perform(port: &mut VirtualController, clock: &mut Clock, command: Command) -> Result<bool> {
        match command {
            Command::Send { at, message } => {
                if let Some(at) = at {
                    clock.wait_for(at);
                }
                port.send(message)?;
            }
            Command::Wait(duration) => thread::sleep(duration),
            Command::Quit => return Ok(false),
        }
        Ok(true)
    }

    fn play(port: &mut VirtualController, path: &str) -> Result<()> {
        let file = File::open(path).with_context(|| format!("Opening {path}"))?;
        let mut input = BufReader::new(file);
        let mut line = Vec::new();
        let mut clock = Clock::default();
        let result = (|| {
            while let Some(text) = next_line(&mut input, &mut line)? {
                let command = text.parse().with_context(|| format!("{path}: {text:?}"))?;
                if !perform(port, &mut clock, command)? {
                    break;
                }
            }
            Ok(())
        })();
        port.release_held()?;
        result
    }

    fn commands(port: &mut VirtualController) -> Result<()> {
        let mut input = io::stdin().lock();
        let mut line = Vec::new();
        let mut clock = Clock::default();
        while let Some(text) = next_line(&mut input, &mut line)? {
            let result = match text.strip_prefix("play ") {
                Some(path) => play(port, path.trim()).map(|()| true),
                None => text
                    .parse()
                    .and_then(|command| perform(port, &mut clock, command)),
            };
            match result {
                Ok(more) => {
                    writeln!(io::stdout(), "OK")?;
                    if !more {
                        return Ok(());
                    }
                }
                Err(err) if io::stdin().is_terminal() => eprintln!("{err:#}"),
                Err(err) => return Err(err).context(format!("Command {text:?}")),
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
}
