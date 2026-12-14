//! The racks of a song, the strips their sound leaves by, and how they feed one another.
//! No UI, filesystem, or audio backend dependencies.

mod automation;
mod duck;
mod effect_params;
mod effects;
mod flags;
mod modulation;
mod rack;
mod racks;
mod routing;
mod strip;
mod structure;
mod validate;

#[cfg(test)]
mod tests;

pub use automation::{
    resolve_automation, CompiledMixerTarget, MixerAutomation, MixerBreakpoint, MixerParam,
    ValueMode,
};
pub use duck::{Duck, DuckParam};
pub use effect_params::EffectParam;
pub use effects::{EffectDevice, EffectKind, EffectKindTag, FilterEffect};
pub use flags::LiveFlags;
pub use modulation::{ModKind, ModKindTag, ModLink, ModTarget, Modulator};
pub use rack::{Rack, RackSend};
pub use racks::Mixer;
pub use routing::FedBy;
pub use strip::{Strip, StripParam, StripRef};

pub const MAX_MIXER_NAME_LEN: usize = 80;

/// What a strip, an effect, a modulator or a duck is called.
pub type MixerName = cadence_notation::name::Name<MAX_MIXER_NAME_LEN>;
/// How many racks a song may hold.
pub const MAX_RACKS: usize = 24;
/// How many of a song's racks may have an instrument.
pub const MAX_INSTRUMENTS: usize = 16;
/// Every strip a song can have: one for each rack, and the master.
pub const MAX_STRIPS: usize = MAX_RACKS + 1;
pub const MAX_DUCKS: usize = 16;
pub const MAX_CHAIN_EFFECTS: usize = 4;
pub const MAX_EFFECT_DEVICES: usize = 24;
pub const MAX_MODULATORS: usize = 8;
pub const MAX_MOD_LINKS: usize = 16;
pub const MAX_SENDS: usize = 4;
pub const MAX_MIXER_AUTOMATIONS: usize = 256;
