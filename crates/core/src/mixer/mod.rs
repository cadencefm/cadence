//! Portable Sound Rack, studio effect, routing, and runtime mixer state definitions.
//! No UI, filesystem, or audio backend dependencies.

mod effect_params;
mod effects;
mod flags;
mod rack;
mod validate;

#[cfg(test)]
mod tests;

pub use crate::dispatch_effect_kind;
pub use crate::dsp::gain::{
    channel_gain_to_norm, norm_to_channel_gain, nudge_channel_gain_db, CHANNEL_GAIN_UNITY_NORM,
    MAX_CHANNEL_GAIN, MAX_CHANNEL_GAIN_DB,
};
pub use effect_params::{EffectParam, EffectParamDescriptor, ParameterUnit};
pub use effects::{
    ChorusPatch, CompressorPatch, DelayMode, DelayPatch, DriveMode, DrivePatch, EffectDevice,
    EffectKind, EffectKindTag, EqPatch, FilterPatch, LimiterPatch, ReverbPatch,
};
pub use flags::LiveFlags;
pub use rack::{
    normalize_duck_recovery_ms, CompiledMixerTarget, Duck, MixerAutomation, MixerBreakpoint,
    MixerParamTarget, OutParam, OutStrip, Rack, RackModKind, RackModKindTag, RackModLink,
    RackModTarget, RackModulator, RackRef, RackRole, RackSend, DUCK_RECOVERY_MAX_MS,
    DUCK_RECOVERY_MIN_MS,
};
pub use validate::{valid_output_targets, validate_mixer_automations, validate_rack_graph};

use crate::filter_patterns::CompiledFilterPattern;
use crate::params::ValueMode;
use std::sync::Arc;

pub const MAX_MIXER_NAME_LEN: usize = 80;
pub const MAX_VOICE_RACKS: usize = 16;
pub const MAX_BUS_RACKS: usize = 4;
pub const MAX_RETURN_RACKS: usize = 4;
pub const MAX_RACKS: usize = MAX_VOICE_RACKS + MAX_BUS_RACKS + MAX_RETURN_RACKS;
/// Fixed runtime router slot capacity: `MAX_RACKS` user Racks plus the singular `Master` Rack.
pub const MAX_RACK_SLOTS: usize = MAX_RACKS + 1;
pub const MAX_DUCKS: usize = 16;
pub const MAX_CHAIN_EFFECTS: usize = 4;
pub const MAX_EFFECT_DEVICES: usize = 24;
pub const MAX_RACK_MODULATORS: usize = 8;
pub const MAX_RACK_MOD_LINKS: usize = 16;
pub const MAX_SENDS: usize = 4;
pub const MAX_MIXER_AUTOMATIONS: usize = 256;
pub const MAX_DELAY_SECONDS: f64 = 12.0;

/// Compiled runtime mixer state carried alongside [`crate::score::ScoreWindow::racks`] and
/// [`crate::score::ScoreWindow::master`] (zero duplicate Rack copies).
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

/// Cyclic song automation; the final Ramp point interpolates to the first.
pub fn resolve_automation(lane: &MixerAutomation, song_step: f64, song_steps: u32) -> f32 {
    let Some(first) = lane.points.first() else {
        return 0.0;
    };
    if lane.points.len() == 1 {
        return first.value;
    }
    let length = f64::from(song_steps.max(1));
    let position = if song_step.is_finite() {
        song_step.rem_euclid(length)
    } else {
        0.0
    };
    let next = lane
        .points
        .partition_point(|p| f64::from(p.step) <= position);
    let next = if next == lane.points.len() { 0 } else { next };
    let previous = if next == 0 {
        lane.points.len() - 1
    } else {
        next - 1
    };
    let a = lane.points[previous];
    if lane.mode == ValueMode::Hold {
        return a.value;
    }
    let b = lane.points[next];
    let span = (f64::from(b.step) - f64::from(a.step)).rem_euclid(length);
    if span == 0.0 {
        return a.value;
    }
    let elapsed = (position - f64::from(a.step)).rem_euclid(length);
    a.value + (b.value - a.value) * (elapsed / span) as f32
}
