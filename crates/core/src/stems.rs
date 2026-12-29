//! Which files a stem export writes. The export and the question about replacing them share this.

use crate::material::Id;
use crate::material::Project;
use crate::mixer::{LiveFlags, RackRef, RackRole, MAX_RACKS};
use std::path::{Path, PathBuf};

/// One Voice Rack heard alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stem {
    pub rack: Id,
    pub path: PathBuf,
}

/// The whole mix, then every Voice Rack that isn't muted, in rack order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StemFiles {
    pub master: PathBuf,
    pub stems: Vec<Stem>,
}

impl StemFiles {
    pub fn new(project: &Project, flags: &LiveFlags, folder: &Path) -> Self {
        let heard = project.voice_racks().filter(|rack| {
            !flags.rack_muted(RackRef::Rack(rack.id))
                && !passes_a_muted_bus(project, flags, rack.out.output)
        });
        let stems = heard.enumerate().map(|(index, rack)| Stem {
            rack: rack.id,
            path: folder.join(format!("{:02}-{}.wav", index + 1, file_stem(&rack.name))),
        });
        Self {
            master: folder.join("00-Master.wav"),
            stems: stems.collect(),
        }
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        let stems = self.stems.iter().map(|stem| stem.path.as_path());
        std::iter::once(self.master.as_path()).chain(stems)
    }
}

fn passes_a_muted_bus(project: &Project, flags: &LiveFlags, mut output: RackRef) -> bool {
    for _ in 0..MAX_RACKS {
        let RackRef::Rack(id) = output else {
            return false;
        };
        if flags.rack_muted(output) {
            return true;
        }
        match project.rack(id) {
            Some(bus) if bus.role() == RackRole::Bus => output = bus.out.output,
            _ => return false,
        }
    }
    false
}

fn file_stem(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if (ch.is_whitespace() || ch == '-' || ch == '_')
            && !out.ends_with('-')
            && !out.is_empty()
        {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "Rack".into()
    } else {
        trimmed.to_string()
    }
}
