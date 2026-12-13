//! Capability-scoped operations accepted by [`crate::App`].
//!
//! Every session mutation belongs to one authority domain so non-document
//! operations structurally cannot acquire authored-song commit or preview
//! suspension authority, and only [`SessionOp`] holds persistence/I/O or quit
//! authority. Read-only inspections (`inspect_node`, `inspect_assets`) live on
//! `&App` directly rather than inside a mutation enum.

pub mod hardware;
pub mod live;
pub mod session;
pub mod song;
pub mod view;

pub use hardware::{AudioInputDeviceChoice, HardwareOp};
pub use live::{LiveMixTarget, LiveOp};
pub use session::SessionOp;
pub use song::{MaterialEdit, ParamOp, RackOp, SampleSongOp, ScoreEdit, SongOp};
pub use view::ViewOp;

use crate::{workflow, Id};

/// Offline destructive WAV operations executed on the Sample deck (always writing a new
/// portable WAV under `samples/` and committing via Undo so the source file is never clobbered).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SampleEditOp {
    /// Export the active crop range `[sample_start..sample_end)` to a new WAV with remapped loop & slices.
    Trim,
    /// Stereo-linked peak normalization to `target_dbfs`.
    Normalize { target_dbfs: f32 },
    /// Reverse audio frames along with crop bounds, loop points, and labeled slice regions.
    Reverse,
    /// Smooth half-cosine (Hann) fade-in inside the active crop window.
    FadeIn { duration_ms: Option<f32> },
    /// Smooth half-cosine (Hann) fade-out inside the active crop window.
    FadeOut { duration_ms: Option<f32> },
}

impl SampleEditOp {
    pub(crate) const DEFAULT_NORMALIZE: Self = Self::Normalize {
        target_dbfs: cadence_core::dsp::DEFAULT_NORMALIZE_TARGET_DBFS,
    };

    pub(crate) const MENU: [(char, &'static str, Self); 5] = [
        ('1', "Normalize", Self::DEFAULT_NORMALIZE),
        ('2', "Trim to Crop Range", Self::Trim),
        ('3', "Reverse Sample", Self::Reverse),
        ('4', "Fade In", Self::FadeIn { duration_ms: None }),
        ('5', "Fade Out", Self::FadeOut { duration_ms: None }),
    ];

    pub(crate) fn command_label(self, title: &str) -> String {
        match self {
            Self::Normalize { target_dbfs } => format!("{title} ({target_dbfs} dBFS)"),
            Self::Trim | Self::Reverse | Self::FadeIn { .. } | Self::FadeOut { .. } => title.into(),
        }
    }
}

/// What a placed lane plays: an existing Voice Rack (shared with any lanes already naming it),
/// or a new Voice Rack created directly.
#[derive(Clone, Debug, PartialEq)]
pub enum PlacedSound {
    Rack(Id),
    New(workflow::SoundChoice),
}

/// What reads a chain: a placement on any sheet, the main input of another node, or a lane's
/// launch slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainSite {
    Placement(Id),
    Node(Id),
    Launch { lane: Id, slot: usize },
}
