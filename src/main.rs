//! Composition: the link, the store and whatever plays are made here, handed over, and
//! never seen again by name.

use cadence::driver::{self, Editor};
use cadence_model::project::Project;
use cadence_notation::name;
use cadence_playback::link::{self, Far};
use cadence_scene::Viewport;
use cadence_session::Session;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_store::Disk;

fn main() {
    let (near, far) = link::open();
    play(far);
    let project = Project::titled(name!("Untitled"));
    let session = Session::new(project, GrooveBank::empty(), near, Box::new(Disk));
    let viewport = Viewport {
        width: 1728.0,
        height: 1052.0,
    };
    let mut editor = Editor::new(session, viewport);
    driver::run(&mut editor, None, None, None);
}

/// Puts whatever plays on the far end of the link.
fn play(far: Far) {
    let _ = far;
    todo!("the command line: an engine on a device, or an offline render, on the far end")
}
