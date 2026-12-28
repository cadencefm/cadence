//! Save what a MIDI controller plays as commands that `cadence-midi` can replay.
use anyhow::{ensure, Context, Result};
use cadence::midi_script::Log;
use cadence_engine::midi::{self, ReceivedMidi};
use clap::Parser;
use std::fs::{self, File, Metadata};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(5);
const PORT_CHECK: Duration = Duration::from_secs(1);

#[derive(Parser)]
#[command(
    name = env!("CARGO_BIN_NAME"),
    version,
    about = "Save what a MIDI controller plays, with its original timing",
    after_help = "\
On macOS and Linux, Cadence can stay connected to the same controller while this runs.
Run cadence --list-midi to see the available inputs.
Each line holds a time in milliseconds from the first message, then a command:
  at 0.000 on 1 60 96
  at 512.250 off 1 60
Replay it by typing play FILE in cadence-midi, on macOS or Linux."
)]
struct Args {
    /// New file for the performance. An existing file is left alone.
    file: PathBuf,
    /// Input port whose name contains PORT (the first port if omitted).
    #[arg(
        long,
        value_name = "PORT",
        default_value = "",
        hide_default_value = true
    )]
    midi_in: String,
}

/// Whether `path` still leads to the empty file this recorder created. Someone may have
/// replaced it or written to it.
fn is_untouched(path: &Path, created: &Metadata) -> bool {
    fs::metadata(path).is_ok_and(|now| now.len() == 0 && is_same_file(&now, created))
}

#[cfg(unix)]
fn is_same_file(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

#[cfg(not(unix))]
fn is_same_file(_: &Metadata, _: &Metadata) -> bool {
    true
}

fn main() -> Result<()> {
    let args = Args::parse();
    let mut input = midi::connect(&args.midi_in)?;
    let file = File::create_new(&args.file)
        .with_context(|| format!("Creating {}", args.file.display()))?;
    let created = file
        .metadata()
        .with_context(|| format!("Reading {}", args.file.display()))?;
    let mut log = Log::new(io::BufWriter::new(file));
    let writing = || format!("Writing {}", args.file.display());
    writeln!(
        io::stdout(),
        "RECORDING {} · press Enter to stop",
        input.port
    )?;

    let (stop, stopped) = mpsc::channel();
    thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let _ = stop.send(());
    });
    let mut checked = Instant::now();
    let mut heard = checked;
    let mut record = |received: Vec<ReceivedMidi>| {
        if !received.is_empty() {
            heard = Instant::now();
        }
        log.record(received).with_context(writing)
    };
    let mut connected = true;
    while connected && stopped.recv_timeout(POLL) == Err(RecvTimeoutError::Timeout) {
        record(input.drain())?;
        if checked.elapsed() >= PORT_CHECK {
            connected = input.is_connected();
            checked = Instant::now();
        }
    }
    let unsupported = input.unsupported();
    record(input.close_and_drain())?;
    let recording = log.finish(heard.elapsed()).with_context(writing)?;

    if recording.is_empty() {
        if is_untouched(&args.file, &created) {
            let removing = || format!("Removing {}", args.file.display());
            fs::remove_file(&args.file).with_context(removing)?;
        }
        writeln!(io::stdout(), "Nothing was played, so no file was saved")?;
    } else {
        writeln!(
            io::stdout(),
            "SAVED {} · {:.1} s · messages: {}",
            args.file.display(),
            recording.length.as_secs_f64(),
            recording.messages
        )?;
    }
    if unsupported > 0 {
        writeln!(
            io::stdout(),
            "Left out messages Cadence does not use, such as aftertouch: {unsupported}"
        )?;
    }
    let mut problems = Vec::new();
    if !connected {
        problems.push("The MIDI input was disconnected".to_owned());
    }
    if recording.lost > 0 {
        problems.push(format!(
            "Messages lost: {}. Their places are marked in the file",
            recording.lost
        ));
    }
    ensure!(problems.is_empty(), problems.join(". "));
    Ok(())
}
