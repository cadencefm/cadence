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
  play FILE                   Perform a file of the commands above, then release its keys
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
    use cadence::midi_script::{Clock, Command, Performance, MAX_LINE};
    use cadence_engine::midi::VirtualController;
    use std::io::{self, IsTerminal, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread;

    // Includes the longest MiniLab OLED packet emitted by the feedback encoder.
    const MAX_FEEDBACK: usize = 128;
    const QUEUE_DEPTH: usize = 256;

    fn commands(port: &mut VirtualController) -> Result<()> {
        let mut input = io::stdin().lock();
        let mut line = Vec::new();
        let mut clock = Clock::default();
        loop {
            match read_bounded_line(&mut input, &mut line, MAX_LINE, true)? {
                RequestLine::Eof => return Ok(()),
                RequestLine::Oversized => bail!("Command exceeds {MAX_LINE} bytes"),
                RequestLine::Complete => {}
            }
            let text = std::str::from_utf8(&line)?;
            let result = match Command::read(text) {
                Ok(None) => continue,
                Ok(Some(Command::Quit)) => {
                    writeln!(io::stdout(), "OK")?;
                    return Ok(());
                }
                Ok(Some(Command::Play(path))) => Performance::read(&path)
                    .and_then(|performance| performance.play(|message| port.send(message))),
                Ok(Some(Command::Step(step))) => clock.perform(step, |message| port.send(message)),
                Err(err) => Err(err),
            };
            match result {
                Ok(()) => writeln!(io::stdout(), "OK")?,
                Err(err) if io::stdin().is_terminal() => eprintln!("{err:#}"),
                Err(err) => return Err(err).context(format!("Command {:?}", text.trim())),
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
}
