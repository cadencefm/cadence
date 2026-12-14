//! The program: command line, composition and the one driver.

mod driver;

use std::path::Path;

use cadence_model::{Project, ProjectStore, StoreError};
use cadence_playback::{CommandQueue, MidiFeed, ScoreSink, TelemetryFeed};
use cadence_scene::Viewport;
use cadence_session::{EngineLink, Session};

/// Stands for `cadence-store`.
struct Disk;

impl ProjectStore for Disk {
    fn load(&self, _path: &Path) -> Result<Project, StoreError> {
        Err(StoreError)
    }
    fn save(&self, _path: &Path, _project: &Project) -> Result<(), StoreError> {
        Err(StoreError)
    }
}

/// Composition happens here and only here: the engine's channel ends and the
/// store are made, handed to the session, and never seen again by name.
fn main() {
    let engine = EngineLink {
        scores: ScoreSink,
        commands: CommandQueue,
        telemetry: TelemetryFeed,
        midi: MidiFeed,
    };
    let session = Session::new(Project, engine, Box::new(Disk));
    let mut editor = driver::Editor::new(
        session,
        Viewport {
            width: 1728.0,
            height: 1052.0,
        },
    );
    driver::run(&mut editor, None, None);
}
