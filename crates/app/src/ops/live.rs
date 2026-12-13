//! Live performance, transport, audition, loop, mix-flag, and take-cursor operations.
//!
//! `LiveOp` targets [`crate::Playback`]'s live layer without mutating the authored
//! document or cancelling an active browser preview trial.

use crate::{
    Id, Launchable, LoopChange, MixFlag, ParamRef, StageChoice, SwitchIntent, TakeGesture,
};
use cadence_core::material::Boundary;
use cadence_core::mixer::RackRef;

/// Live mix targets owned by `LiveFlags` (never an authored document commit).
/// Zone mute/solo is stored on authored `RackZone`s and belongs to [`crate::RackOp`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveMixTarget {
    Lane(Id),
    Rack(RackRef),
}

#[derive(Clone, Debug, PartialEq)]
pub enum LiveOp {
    Play {
        playing: bool,
    },
    Stop,
    StopAudition,
    /// Silence all ringing voices & FX tails immediately at the current step and clear overload latches.
    AudioPanic,
    /// Headless transport: advance the transport as if it played `steps`.
    Advance {
        steps: u64,
    },
    CueSelection {
        play: bool,
    },
    CueSong {
        step: usize,
        play: bool,
    },
    CueBar {
        bar: usize,
    },
    Follow(SwitchIntent),
    Mix {
        target: LiveMixTarget,
        flag: MixFlag,
        intent: SwitchIntent,
    },
    ClearMeters {
        rack: Option<RackRef>,
    },
    Loop(LoopChange),
    RestartLoop,
    /// Jump song or loop playback to the next placed instance of `section`.
    JumpSection {
        section: Id,
        at: Option<Boundary>,
    },
    /// Launch a node on `lane` at the launch boundary, or at `at`.
    Launch {
        lane: Id,
        entry: Launchable,
        at: Option<Boundary>,
    },
    Release {
        lane: Id,
        at: Option<Boundary>,
    },
    ReleaseAll {
        at: Option<Boundary>,
    },
    /// Release a playing lane, or relaunch its last node.
    ToggleLane {
        lane: Id,
        at: Option<Boundary>,
    },
    CancelPending {
        all: bool,
    },
    /// Collect live gestures without letting them land.
    Stage,
    FinishStaging {
        choice: StageChoice,
    },
    Audition {
        node: Id,
        length: Option<usize>,
    },
    /// Give any valid parameter address a live value (`0.0..=1.0`), or release it when `None`.
    LiveValue {
        target: ParamRef,
        value: Option<f32>,
    },
    /// Release every live value, returning each parameter to its written or driven value.
    ReleaseLiveValues,
    ArmFromHere,
    TakeArmed(SwitchIntent),
    Take(TakeGesture),
}

impl LiveOp {
    pub fn set_lane_muted(lane: Id, muted: bool) -> Self {
        Self::Mix {
            target: LiveMixTarget::Lane(lane),
            flag: MixFlag::Mute,
            intent: SwitchIntent::Set(muted),
        }
    }

    pub fn set_lane_solo(lane: Id, solo: bool) -> Self {
        Self::Mix {
            target: LiveMixTarget::Lane(lane),
            flag: MixFlag::Solo,
            intent: SwitchIntent::Set(solo),
        }
    }

    pub fn set_rack_muted(rack: RackRef, muted: bool) -> Self {
        Self::Mix {
            target: LiveMixTarget::Rack(rack),
            flag: MixFlag::Mute,
            intent: SwitchIntent::Set(muted),
        }
    }

    pub fn set_rack_solo(rack: RackRef, solo: bool) -> Self {
        Self::Mix {
            target: LiveMixTarget::Rack(rack),
            flag: MixFlag::Solo,
            intent: SwitchIntent::Set(solo),
        }
    }

    pub fn toggle_mix(target: LiveMixTarget, flag: MixFlag) -> Self {
        Self::Mix {
            target,
            flag,
            intent: SwitchIntent::Toggle,
        }
    }

    pub fn set_follow(enabled: bool) -> Self {
        Self::Follow(SwitchIntent::Set(enabled))
    }

    pub fn toggle_follow() -> Self {
        Self::Follow(SwitchIntent::Toggle)
    }

    pub fn set_take_armed(armed: bool) -> Self {
        Self::TakeArmed(SwitchIntent::Set(armed))
    }

    pub fn toggle_take_armed() -> Self {
        Self::TakeArmed(SwitchIntent::Toggle)
    }
}

impl From<LoopChange> for LiveOp {
    fn from(value: LoopChange) -> Self {
        Self::Loop(value)
    }
}

impl From<TakeGesture> for LiveOp {
    fn from(value: TakeGesture) -> Self {
        Self::Take(value)
    }
}
