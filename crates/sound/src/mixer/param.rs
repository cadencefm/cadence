//! The address of a parameter a mixer holds.

use super::{EffectParam, StripParam, StripRef};
use crate::instrument::ModuleParam;
use cadence_id::{EffectId, LinkId, ModulatorId, RackId};

/// One parameter somewhere in a [`super::Mixer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MixerParam {
    /// The fader or pan of a strip.
    Strip { strip: StripRef, param: StripParam },
    /// How much of `rack`'s sound is sent to `target`.
    Send { rack: RackId, target: RackId },
    /// A parameter of an effect, wherever its strip is.
    Effect {
        device: EffectId,
        param: EffectParam,
    },
    /// A parameter of one of a strip's modulators.
    Modulator {
        strip: StripRef,
        modulator: ModulatorId,
        param: ModuleParam,
    },
    /// The depth of one of a strip's modulation links.
    ModLink { strip: StripRef, link: LinkId },
}
