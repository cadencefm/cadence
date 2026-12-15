//! The command line as a value. Nothing here does anything: `main` reads what was
//! asked and composes the parts that do it.

use cadence_playback::link::U7;
use cadence_view::input::{Modifiers, Phase};
use cadence_wire::{keys, reply, Fault};
use cadence_workspace::command::{Chord, Command};
use clap::error::ErrorKind;
use clap::{Args, CommandFactory, Parser, Subcommand};
use std::path::{Path, PathBuf};

/// What the program was started to do.
#[derive(Debug, Parser)]
#[command(
    name = "cadence",
    version,
    about,
    args_conflicts_with_subcommands = true
)]
pub struct Cli {
    /// The folder the editor's own presets, kits and examples are in. What a song
    /// names and does not have beside itself is looked for there.
    #[arg(long, global = true, value_name = "FOLDER")]
    pub data: Option<PathBuf>,

    /// Open no window: the same editor, with nothing attached that draws to a screen.
    /// It is driven by control clients, so --ctl or --stdio is needed with it.
    #[arg(long)]
    pub headless: bool,

    /// Listen for control clients (`cadence ctl`, `cadence mcp`, scripts) on a socket
    /// in the session's folder.
    #[arg(long)]
    pub ctl: bool,

    /// Take control requests on standard input and answer them on standard output.
    #[arg(long)]
    pub stdio: bool,

    /// The session's folder, where the control socket is. Without it, the folder is
    /// the user's own in the runtime folder or among temporary files.
    #[arg(long, value_name = "FOLDER", requires = "ctl")]
    pub session_dir: Option<PathBuf>,

    /// With nothing asked for, the editor opens.
    #[command(subcommand)]
    pub asked: Option<Asked>,
}

#[derive(Debug, Subcommand)]
pub enum Asked {
    /// Render a song to a WAV and leave, with no window and no device.
    Render(Render),
    /// Ask an editor started with --ctl one thing, and print its reply as JSON.
    Ctl(Ctl),
    /// Serve the editor started with --ctl to an agent, as a Model Context Protocol
    /// server on standard input and output.
    Mcp(Mcp),
}

#[derive(Debug, Args)]
pub struct Render {
    /// The song's file.
    pub song: PathBuf,

    /// The WAV to write the whole song to, in the place of anything already there.
    pub out: PathBuf,

    /// The sample rate of the WAV.
    #[arg(long, value_name = "HZ", default_value_t = 48_000)]
    pub rate: u32,
}

#[derive(Debug, Args)]
pub struct Ctl {
    /// The folder of the session the editor was started with.
    #[arg(long, value_name = "FOLDER")]
    pub session_dir: Option<PathBuf>,

    #[command(subcommand)]
    pub request: CtlRequest,
}

/// One thing to ask the editor. A point is in points from the editor's top left
/// corner, x to the right and y down.
#[derive(Debug, Subcommand)]
pub enum CtlRequest {
    /// What the editor shows.
    State,
    /// Press keys in order, as "g f f", "Cmd+Shift+z" or "Space".
    Keys {
        #[arg(allow_hyphen_values = true, value_parser = chords)]
        keys: Chords,
    },
    /// One step of a pointer's gesture at a point.
    #[command(allow_negative_numbers = true)]
    Pointer {
        #[arg(value_parser = phase)]
        phase: Phase,
        #[arg(value_parser = finite)]
        x: f32,
        #[arg(value_parser = finite)]
        y: f32,
        #[command(flatten)]
        held: Held,
    },
    /// Press and release at a point.
    #[command(allow_negative_numbers = true)]
    Click {
        #[arg(value_parser = finite)]
        x: f32,
        #[arg(value_parser = finite)]
        y: f32,
        #[command(flatten)]
        held: Held,
    },
    /// Press at a point, move to another in even steps, and release there.
    #[command(allow_negative_numbers = true)]
    Drag {
        #[arg(value_parser = finite)]
        x: f32,
        #[arg(value_parser = finite)]
        y: f32,
        /// Where the drag ends.
        #[arg(long, num_args = 2, value_names = ["X", "Y"], required = true, value_parser = finite)]
        to: Vec<f32>,
        /// How many moves it takes to get there.
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u16).range(1..=1000))]
        steps: u16,
        #[command(flatten)]
        held: Held,
    },
    /// Scroll what is under a point by dx and dy points.
    #[command(allow_negative_numbers = true)]
    Scroll {
        #[arg(value_parser = finite)]
        x: f32,
        #[arg(value_parser = finite)]
        y: f32,
        #[arg(value_parser = finite)]
        dx: f32,
        #[arg(value_parser = finite)]
        dy: f32,
        #[command(flatten)]
        held: Held,
    },
    /// Grow what is under a point by a ratio: above 1 zooms in.
    #[command(allow_negative_numbers = true)]
    Pinch {
        #[arg(value_parser = finite)]
        x: f32,
        #[arg(value_parser = finite)]
        y: f32,
        #[arg(value_parser = ratio)]
        by: f32,
        #[command(flatten)]
        held: Held,
    },
    /// Send a MIDI message, as a controller would.
    #[command(subcommand)]
    Controller(Midi),
    /// Run a command by its name.
    Run {
        #[arg(value_parser = command)]
        command: Command,
    },
    /// Take a picture of the editor as drawn.
    Screenshot {
        /// Where to keep the PNG, in the place of anything already there. Without it
        /// the reply is printed with the PNG in Base64.
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
}

/// Modifiers held through a gesture.
#[derive(Debug, Args)]
pub struct Held {
    /// The modifiers held, joined by '+', as "Shift" or "Cmd+Alt".
    #[arg(long, value_parser = modifiers, default_value = "")]
    pub modifiers: Modifiers,
}

/// A MIDI message, each number from 0 to 127.
#[derive(Debug, Subcommand)]
pub enum Midi {
    NoteOn {
        #[arg(value_parser = data_byte)]
        note: U7,
        #[arg(value_parser = data_byte)]
        velocity: U7,
    },
    NoteOff {
        #[arg(value_parser = data_byte)]
        note: U7,
    },
    Control {
        #[arg(value_parser = data_byte)]
        number: U7,
        #[arg(value_parser = data_byte)]
        value: U7,
    },
}

#[derive(Debug, Args)]
pub struct Mcp {
    /// The folder of the session the editor was started with.
    #[arg(long, value_name = "FOLDER")]
    pub session_dir: Option<PathBuf>,
}

/// Presses, read as the protocol reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct Chords(pub Vec<Chord>);

fn chords(text: &str) -> Result<Chords, String> {
    keys::read(text, "keys").map(Chords).map_err(refused)
}

fn modifiers(text: &str) -> Result<Modifiers, String> {
    keys::read_modifiers(text, "modifiers").map_err(refused)
}

/// A fault in an argument, as the editor would have told it.
fn refused(fault: Fault) -> String {
    reply::encode(None, &cadence_wire::Reply::Fault(fault))
}

fn phase(text: &str) -> Result<Phase, String> {
    let phases = [Phase::Press, Phase::Move, Phase::Release, Phase::Cancel];
    let found = phases
        .into_iter()
        .find(|&phase| cadence_wire::request::phase_name(phase) == text);
    found.ok_or_else(|| "one of press, move, release and cancel".to_owned())
}

fn finite(text: &str) -> Result<f32, String> {
    match text.parse::<f32>() {
        Ok(number) if number.is_finite() => Ok(number),
        _ => Err("a finite number".to_owned()),
    }
}

fn ratio(text: &str) -> Result<f32, String> {
    finite(text).and_then(|ratio| match ratio > 0.0 {
        true => Ok(ratio),
        false => Err("a ratio above 0".to_owned()),
    })
}

fn data_byte(text: &str) -> Result<U7, String> {
    text.parse::<u8>()
        .ok()
        .and_then(U7::new)
        .ok_or_else(|| "a whole number from 0 to 127".to_owned())
}

fn command(name: &str) -> Result<Command, String> {
    Command::named(name).ok_or_else(|| {
        let names: Vec<&str> = Command::ALL
            .iter()
            .map(|command| command.spec().name)
            .collect();
        format!("one of {}", names.join(", "))
    })
}

/// How the editor is opened.
#[derive(Debug, PartialEq, Eq)]
pub enum Edit {
    /// In a window, and reachable by clients where they were asked for.
    #[cfg(feature = "gui")]
    Windowed(Option<Listen>),
    /// With no window, so reachable by clients.
    Headless(Listen),
}

/// How control clients reach the editor: always at least one way.
#[derive(Debug, PartialEq, Eq)]
pub enum Listen {
    /// On the socket in the session's folder: the one named, else the user's own.
    Socket {
        folder: Option<PathBuf>,
    },
    /// On standard input and output.
    Stdio,
    Both {
        folder: Option<PathBuf>,
    },
}

impl Listen {
    /// The session's folder named, inside `Some` when a socket is listened on.
    pub fn socket(&self) -> Option<Option<&Path>> {
        match self {
            Self::Socket { folder } | Self::Both { folder } => Some(folder.as_deref()),
            Self::Stdio => None,
        }
    }

    /// Whether standard input and output are a client.
    pub fn stdio(&self) -> bool {
        matches!(self, Self::Stdio | Self::Both { .. })
    }
}

impl Cli {
    /// How the editor opens, when nothing else is asked. An editor with no window and
    /// no way for a client to reach it could never be used, and is refused.
    pub fn edit(&self) -> Result<Edit, clap::Error> {
        let folder = self.session_dir.clone();
        let listen = match (self.ctl, self.stdio) {
            (true, true) => Some(Listen::Both { folder }),
            (true, false) => Some(Listen::Socket { folder }),
            (false, true) => Some(Listen::Stdio),
            (false, false) => None,
        };
        #[cfg(feature = "gui")]
        if !self.headless {
            return Ok(Edit::Windowed(listen));
        }
        listen.map(Edit::Headless).ok_or_else(|| {
            Self::command().error(
                ErrorKind::MissingRequiredArgument,
                "with no window, the editor can only be reached by a control client: add --ctl, --stdio or both",
            )
        })
    }
}

#[cfg(test)]
mod tests;
