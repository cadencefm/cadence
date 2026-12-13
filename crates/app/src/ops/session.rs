//! Session persistence, asset catalog I/O, export, bounce, recovery, and lifecycle operations.
//!
//! Only `SessionOp` holds [`crate::HostIo`], document-replacement, file-dialog,
//! confirmation, and quit authority.

use crate::{
    BounceScope, BounceTarget, ConfirmVerb, FileDialogRequest, Id, LiveFlags, PresetCatalog,
    Project,
};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub enum SessionOp {
    New {
        title: Option<String>,
    },
    Open {
        path: PathBuf,
    },
    /// Import a supported external song format via `cadence-formats`.
    ImportExternal {
        path: PathBuf,
    },
    Save {
        path: PathBuf,
    },
    /// Write the authored project without changing the session destination or a sounding trial.
    WriteProjectCopy(PathBuf),
    /// Sample locators in a recovery checkpoint are relative to its file.
    Recover {
        checkpoint: PathBuf,
        project: Box<Project>,
        flags: LiveFlags,
    },
    SaveBundle {
        dir: PathBuf,
    },
    SavePreset {
        rack: Id,
        path: PathBuf,
    },
    Export {
        path: PathBuf,
        bars: Option<u32>,
    },
    /// Resample / bounce a lane, node, or bar range to a portable WAV + playable `Sampler`
    /// or directly into a Rack zone.
    Bounce {
        scope: Option<BounceScope>,
        name: Option<String>,
        create_lane: bool,
        target: Option<BounceTarget>,
    },
    /// Load a saved `.take.jsonl` performance file into the Take deck via `HostIo`.
    LoadTake {
        path: PathBuf,
    },
    /// Save the active (or most recently sealed) take to a file.
    SaveTake {
        path: Option<PathBuf>,
    },
    /// Request discard of the displayed take. Unsaved work requires confirmation.
    DiscardTake,
    ReloadSamples,
    ReloadPresets,
    LoadGrooveBank {
        path: PathBuf,
    },
    ReloadGrooveBank,
    SupplyPresets(PresetCatalog),
    /// Losslessly write a Sampler module's loop/root/cue slice markers into its RIFF WAV file on disk.
    WriteSampleRiffMetadata {
        rack: Id,
        zone: u16,
        module: u16,
    },
    FileSelection {
        request: FileDialogRequest,
        path: Option<PathBuf>,
    },
    Confirm(ConfirmVerb),
    Quit,
}
