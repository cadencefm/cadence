//! Composition: the command line is read, and the store, the link, the connection to
//! control clients and whatever plays are made here, handed over, and never seen
//! again by name.

use cadence::cli::{self, Asked, Cli, Edit, Listen};
use cadence::control::{self, ctl, Connection, Limits, Stdio};
use cadence::driver::{self, Draw, Editor};
use cadence::render;
use cadence_model::project::Project;
use cadence_notation::name;
use cadence_playback::link::{self, Far};
use cadence_scene::Viewport;
use cadence_session::Session;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_store::Disk;
use clap::Parser;
use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let disk = Disk::new(cli.data.clone());
    match &cli.asked {
        Some(Asked::Render(asked)) => rendered(&disk, asked),
        Some(Asked::Ctl(asked)) => controlled(&disk, asked),
        Some(Asked::Mcp(asked)) => served(asked),
        None => match cli.edit() {
            Ok(how) => edit(disk, how),
            Err(refused) => refused.exit(),
        },
    }
}

/// Renders a song as the command line asked, and says what it came to.
fn rendered(disk: &Disk, asked: &cli::Render) -> ExitCode {
    let (song, out) = (asked.song.display(), asked.out.display());
    match render::render(disk, &asked.song, &asked.out, asked.rate) {
        Ok(rendered) => {
            println!("{out}: {rendered}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("cadence: {song} was not rendered: {why:?}");
            ExitCode::FAILURE
        }
    }
}

/// Asks an editor one thing from the command line.
fn controlled(disk: &Disk, asked: &cli::Ctl) -> ExitCode {
    let folder = asked
        .session_dir
        .clone()
        .unwrap_or_else(control::default_folder);
    #[cfg(unix)]
    return ExitCode::from(ctl::ask(disk, &folder, asked).code());
    #[cfg(not(unix))]
    {
        let _ = (disk, ctl::Outcome::Unasked);
        eprintln!(
            "cadence ctl: this system has no sockets to reach {} by",
            folder.display()
        );
        ExitCode::from(ctl::Outcome::Unasked.code())
    }
}

/// Serves an editor to an agent until the agent closes standard input.
fn served(asked: &cli::Mcp) -> ExitCode {
    let folder = asked
        .session_dir
        .clone()
        .unwrap_or_else(control::default_folder);
    let mut session = control::mcp::Session::new(folder);
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    match control::mcp::serve(&mut input, &mut output, &mut session) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("cadence mcp: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Opens the editor on a new song, reachable as the command line asked. The
/// connection is made first, so that an editor that cannot be reached as asked is
/// refused before anything else is made.
fn edit(disk: Disk, how: Edit) -> ExitCode {
    match how {
        #[cfg(feature = "gui")]
        Edit::Windowed(listen) => {
            let mut connection = match listen.as_ref().map(connect).transpose() {
                Ok(connection) => connection,
                Err(refused) => return refused,
            };
            let mut editor = editor(disk);
            let control = connection
                .as_mut()
                .map(|connection| connection as &mut dyn driver::Control);
            if let Err(why) = cadence::shell::run(&mut editor, control) {
                eprintln!("cadence: {why}");
                return ExitCode::FAILURE;
            }
        }
        Edit::Headless(listen) => {
            let mut connection = match connect(&listen) {
                Ok(connection) => connection,
                Err(refused) => return refused,
            };
            let mut editor = editor(disk);
            #[cfg(feature = "gui")]
            let mut renderer = offscreen();
            #[cfg(feature = "gui")]
            let draw = renderer.as_mut().map(|renderer| renderer as &mut dyn Draw);
            #[cfg(not(feature = "gui"))]
            let draw: Option<&mut dyn Draw> = None;
            driver::run(&mut editor, draw, &mut connection);
        }
    }
    ExitCode::SUCCESS
}

/// The connection clients reach the editor by, or the status to exit with when it
/// cannot be made, having said why.
fn connect(listen: &Listen) -> Result<Connection, ExitCode> {
    let folder = listen
        .socket()
        .map(|named| named.map_or_else(control::default_folder, ToOwned::to_owned));
    let stdio = listen.stdio().then(Stdio::standard);
    match Connection::open(Limits::DEFAULT, folder.as_deref(), stdio) {
        Ok(connection) => {
            connection.guard();
            if let Some(socket) = connection.socket() {
                eprintln!("cadence: listening on {}", socket.display());
            }
            Ok(connection)
        }
        Err(why) => {
            eprintln!("cadence: the editor cannot be reached as asked: {why}");
            Err(ExitCode::FAILURE)
        }
    }
}

/// The editor on a new song, with whatever plays it.
fn editor(disk: Disk) -> Editor {
    let (near, far) = link::open();
    play(far);
    let project = Project::titled(name!("Untitled"));
    let session = Session::new(project, GrooveBank::empty(), near, Box::new(disk));
    let viewport = Viewport {
        width: 1728.0,
        height: 1052.0,
    };
    Editor::new(session, viewport)
}

/// What draws screenshots with no window: a renderer with no surface, where the
/// system has a graphics device. Without one, a screenshot is answered as one that
/// nothing can draw.
#[cfg(feature = "gui")]
fn offscreen() -> Option<cadence_gpu::Renderer> {
    match cadence_gpu::Renderer::offscreen(cadence_gpu::Scale::ONE) {
        Ok(renderer) => Some(renderer),
        Err(why) => {
            eprintln!("cadence: screenshots cannot be taken: {why}");
            None
        }
    }
}

/// Puts whatever plays on the far end of the link.
fn play(far: Far) {
    let _ = far;
    todo!("an engine on a device on the far end of the link")
}
