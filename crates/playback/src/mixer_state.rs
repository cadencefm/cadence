//! The compiled mixer state a score window carries.

use cadence_dsp::env::CompiledFilterPattern;
use cadence_sound::mixer::{Duck, LiveFlags, MixerAutomation};
use std::sync::Arc;

/// The mixer as compiled for playback: automation lanes, ducks, live flags and
/// the trigger grids filters read, carried beside the racks of a score window.
#[derive(Clone, Debug, PartialEq)]
pub struct MixerState {
    pub automations: Vec<MixerAutomation>,
    pub ducks: Vec<Duck>,
    pub flags: LiveFlags,
    /// Compiled custom project-node trigger grids for `Filter` effects with `env_node_id: Some(..)`.
    pub filter_env_triggers: Vec<(u64, CompiledFilterPattern)>,
    /// Lock-free snapshot of external rhythmic filter grooves prepared off the audio thread.
    pub filter_grooves: Arc<[CompiledFilterPattern]>,
}

impl Default for MixerState {
    fn default() -> Self {
        Self {
            automations: Vec::new(),
            ducks: Vec::new(),
            flags: LiveFlags::default(),
            filter_env_triggers: Vec::new(),
            filter_grooves: Arc::from([]),
        }
    }
}

impl MixerState {
    /// Return the pre-compiled custom rhythmic trigger pattern for `device_id`, if bound.
    pub fn filter_env_trigger(&self, device_id: u64) -> Option<CompiledFilterPattern> {
        self.filter_env_triggers
            .iter()
            .find_map(|&(id, pat)| (id == device_id).then_some(pat))
    }

    /// Wait-free, allocation-free O(1) lookup of a rhythmic filter groove by ID from the
    /// sparse-safe compiled bank snapshot. Missing IDs or absent banks fall back cleanly to
    /// [`CompiledFilterPattern::neutral`] without aliasing onto another groove.
    #[inline]
    pub fn resolve_filter_groove(&self, id: u8) -> CompiledFilterPattern {
        self.filter_grooves
            .get(usize::from(id))
            .copied()
            .unwrap_or_else(CompiledFilterPattern::neutral)
    }
}
