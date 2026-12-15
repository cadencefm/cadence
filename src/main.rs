//! Composition: the command line is read, and the store, the link and whatever plays
//! are made here, handed over, and never seen again by name.

use cadence::cli::{self, Asked, Cli};
use cadence::driver::{self, Editor};
use cadence::render;
use cadence_model::project::Project;
use cadence_notation::name;
use cadence_playback::link::{self, Far};
use cadence_scene::Viewport;
use cadence_session::Session;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_store::Disk;
use clap::Parser;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let disk = Disk::new(cli.data);
    match cli.asked {
        Some(Asked::Render(asked)) => rendered(&disk, &asked),
        None => edit(disk, cli.headless),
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

/// Opens the editor on a new song, in a window unless it was asked for without one
/// or was built without one.
fn edit(disk: Disk, headless: bool) -> ExitCode {
    let (near, far) = link::open();
    play(far);
    let project = Project::titled(name!("Untitled"));
    let session = Session::new(project, GrooveBank::empty(), near, Box::new(disk));
    let viewport = Viewport {
        width: 1728.0,
        height: 1052.0,
    };
    let mut editor = Editor::new(session, viewport);
    if cfg!(feature = "gui") && !headless {
        #[cfg(feature = "gui")]
        if let Err(why) = cadence::shell::run(&mut editor, None) {
            eprintln!("cadence: {why}");
            return ExitCode::FAILURE;
        }
    } else {
        driver::run(&mut editor, None, None);
    }
    ExitCode::SUCCESS
}

/// Puts whatever plays on the far end of the link.
fn play(far: Far) {
    let _ = far;
    todo!("an engine on a device on the far end of the link")
}
