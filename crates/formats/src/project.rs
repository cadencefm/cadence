//! The project file: one song whole, as JSON.
//!
//! A file says which format it is written in, and only the current one is read. What
//! it holds is the project's own parts, each written as its owner has it.

mod address;
mod arrangement;
mod drivers;
mod instrument;
mod material;
mod mixer;
mod notes;
mod song;

use crate::layout;
use crate::place::{At, Placed};
use arrangement::ArrangementDto;
use cadence_model::project::{Parts, Project};
use cadence_model::store::{Fault, Why};
use drivers::{MacroDto, ModulationDto};
use material::NodeDto;
use mixer::MixerDto;
use serde::{Deserialize, Serialize};
use song::SongDto;

/// The format a project file is written in. A file in another is not read.
pub const FORMAT: u32 = 4;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    song: SongDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    nodes: Vec<NodeDto>,
    mixer: MixerDto,
    arrangement: ArrangementDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    modulations: Vec<ModulationDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    macros: Vec<MacroDto>,
}

/// What every format's file says first.
#[derive(Deserialize)]
struct Versioned {
    format: u32,
}

/// The project the bytes of a project file hold.
pub fn decode(bytes: &[u8]) -> Result<Project, Fault> {
    let root = At::ROOT;
    let versioned: Versioned = serde_json::from_slice(bytes).map_err(|error| shape(&error))?;
    if versioned.format != FORMAT {
        return Err(root.key("format").fault(Why::Version(versioned.format)));
    }
    let file: File = serde_json::from_slice(bytes).map_err(|error| shape(&error))?;

    let song = file.song.read(&root.key("song"))?;
    let nodes = material::read(&file.nodes, &root.key("nodes"))?;
    let mixer = file.mixer.read(&root.key("mixer"))?;
    let modulations = drivers::read_modulations(&file.modulations, &root.key("modulations"))?;
    let macros = drivers::read_macros(&file.macros, &root.key("macros"))?;

    let written = root.key("arrangement");
    let unpinned = file.arrangement.read(&written, None)?;
    let parts = Parts {
        song: &song,
        nodes: &nodes,
        mixer: &mixer,
        arrangement: &unpinned,
        modulations: &modulations,
        macros: &macros,
    };
    let arrangement = file.arrangement.read(&written, Some(&parts))?;
    Project::new(song, nodes, mixer, arrangement, modulations, macros).at(&root)
}

/// A project as the bytes of a project file.
pub fn encode(project: &Project) -> Vec<u8> {
    let file = File {
        format: FORMAT,
        song: SongDto::from(project.song()),
        nodes: material::write(project.nodes()),
        mixer: MixerDto::from(project.mixer()),
        arrangement: ArrangementDto::write(project.arrangement(), &project.parts()),
        modulations: drivers::write_modulations(project.modulations()),
        macros: drivers::write_macros(project.macros()),
    };
    let compact = serde_json::to_vec(&file)
        .expect("a project file is made of text, numbers and lists, which JSON holds");
    layout::lay_out(&compact)
}

/// What is wrong with a file that is not JSON, or not JSON in a project file's shape.
fn shape(error: &serde_json::Error) -> Fault {
    At::ROOT.fault(Why::Shape {
        line: error.line(),
        column: error.column(),
        detail: error.to_string(),
    })
}

#[cfg(test)]
mod tests;
