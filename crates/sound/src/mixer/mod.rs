//! The racks of a song, the strips their sound leaves by, and how they feed one another.
//! No UI, filesystem, or audio backend dependencies.

mod duck;
mod edit;
mod effect_params;
mod effects;
mod flags;
mod heard;
mod modulation;
mod param;
mod rack;
mod racks;
mod routing;
mod strip;

#[cfg(test)]
mod tests;

pub use duck::{Duck, DuckParam};
pub use edit::{Edit, EffectEdit, ModulatorEdit};
pub use effect_params::EffectParam;
pub use effects::{EffectDevice, EffectKind, EffectKindTag, FilterEffect};
pub use flags::LiveFlags;
pub use heard::Heard;
pub use modulation::{ModKind, ModKindTag, ModLink, ModTarget, Modulator};
pub use param::MixerParam;
pub use rack::{Rack, RackSend};
pub use racks::Mixer;
pub use routing::FedBy;
pub use strip::{Strip, StripParam, StripRef};

use crate::instrument;
use crate::param::{ParamError, Unfit};
use cadence_id::{DuckId, EffectId, LinkId, ModulatorId, RackId};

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

/// What a mixer holds so many of and no more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// [`MAX_RACKS`].
    Racks,
    /// [`MAX_INSTRUMENTS`].
    Instruments,
    /// [`MAX_EFFECT_DEVICES`], on every strip together.
    Effects,
    /// [`MAX_CHAIN_EFFECTS`], on one strip.
    ChainEffects,
    /// [`MAX_MODULATORS`], on one strip.
    Modulators,
    /// [`MAX_MOD_LINKS`], on one strip.
    Links,
    /// [`MAX_SENDS`], from one rack.
    Sends,
    /// [`MAX_DUCKS`].
    Ducks,
}

/// Why parts are not a strip, a rack or a mixer, or why a mixer did not take a change.
///
/// A modulator and a link are numbered on their strip, and a refusal that names one is
/// about the strip that was being made or changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// More of something than a mixer holds.
    Full(Limit),
    /// Two racks with one identity.
    RackTwice(RackId),
    /// Two effects with one identity, on one strip or on two.
    EffectTwice(EffectId),
    /// Two modulators on a strip with one identity.
    ModulatorTwice(ModulatorId),
    /// Two links on a strip with one identity.
    LinkTwice(LinkId),
    /// Two ducks with one identity.
    DuckTwice(DuckId),
    /// A rack that is named and is not there.
    NoRack(RackId),
    /// An effect that is named and is not there.
    NoEffect(EffectId),
    /// A modulator that is named and is not on the strip.
    NoModulator(ModulatorId),
    /// A link that is named and is not on the strip.
    NoLink(LinkId),
    /// A duck that is named and is not there.
    NoDuck(DuckId),
    /// A send that is named and was never raised.
    NoSend { rack: RackId, target: RackId },
    /// A place in a chain past its end.
    NoSlot(usize),
    /// A fader or a pan at a value its specification refuses.
    Strip(Unfit<StripParam>),
    /// Settings an effect cannot hold.
    Settings(EffectId, Unfit<EffectParam>),
    /// Settings of another kind than the effect they were offered to.
    OtherKind {
        device: EffectId,
        is: EffectKindTag,
        offered: EffectKindTag,
    },
    /// Two sends from one rack to one rack.
    SendTwice { rack: RackId, target: RackId },
    /// A rack feeding one that is not there, by its output or by a send.
    FeedsNothing { rack: RackId, target: RackId },
    /// A rack feeding one whose sound comes back round to it. A rack that feeds itself
    /// is the shortest way round.
    ComesBackRound { rack: RackId, target: RackId },
    /// A link from a modulator its strip does not have.
    LinkFromNothing {
        link: LinkId,
        modulator: ModulatorId,
    },
    /// A link moving an effect, a parameter or a send that is not there to move.
    LinkMovesNothing { link: LinkId, target: ModTarget },
    /// A link moving what `with` already moves from the same modulator.
    MovedTwice { link: LinkId, with: LinkId },
    /// A duck pressing on a rack that is not there.
    DuckOnNothing { duck: DuckId, rack: RackId },
    /// A rack that has nothing to play notes with, asked to change it.
    PlaysNothing(RackId),
    /// A change a rack's instrument refused.
    Instrument {
        rack: RackId,
        why: instrument::Refused,
    },
    /// A parameter that is not there, or a value its specification refuses.
    Param { param: MixerParam, why: ParamError },
}
