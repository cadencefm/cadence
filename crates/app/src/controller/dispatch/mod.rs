//! Operations on the authored document and its live performance.
use crate::*;

mod app;
pub(in crate::controller) mod authoring;
pub(crate) mod bounce;
pub use app::App;
mod group;
pub(crate) use group::GroupOperation;
pub(in crate::controller) use group::SelectionEdit;
pub(crate) mod clipboard;
mod macros;
mod material;
mod menu;
mod midi_recording;
mod mixer;
mod parameters;
pub use mixer::{BypassTarget, MixTarget};
pub use parameters::HandGesture;
pub(crate) mod playback;
mod rack;
pub(crate) mod recording;
mod sample;
mod score;
pub(super) use score::MIN_PLACEMENT_STEPS;
pub use score::{ScoreGesture, SpanEdge};
mod session;
mod studio;
pub(crate) mod zones;

pub(crate) use material::{push_modulation, TimingChange, TimingField};
pub(crate) use mixer::push_rack_send;
pub(crate) use playback::assets::publication::AssetSave;
pub(crate) use sample::{RegionChange, SliceGesture};

#[cfg(test)]
mod tests;

/// Only the dispatcher may combine publication with navigation or transport.
enum EditDecision {
    Unchanged,
    Focus(workspace::EditFocus, String),
    WriteAndCue(document::SongEdit, u32),
    WriteAndHear(document::SongEdit, AuditionRequest),
    Write(document::SongEdit),
    Notice(String),
}

/// Only a typed host request can supply an explicit take output.
pub(crate) struct ExplicitTake(PathBuf);

impl ExplicitTake {
    pub(crate) fn into_path(self) -> PathBuf {
        self.0
    }
}
