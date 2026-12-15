//! Ducking: a lane's notes pressing a strip's level down.

use super::{MixerName, StripRef};
use crate::param::Unfit;
use cadence_id::{DuckId, LaneId};
use cadence_notation::spec::{Param, Refusal, Spec, Step};
use cadence_notation::unit;

cadence_notation::define_choice_enum! {
    /// A parameter of a sidechain [`Duck`].
    pub enum DuckParam {
        Depth => ("depth", "Depth"),
        Recovery => ("recovery", "Recovery", ["recovery_ms", "release"]),
    }
}

impl Param for DuckParam {
    fn spec(self) -> &'static Spec<'static> {
        DuckParam::spec(self)
    }
}

impl DuckParam {
    /// What this parameter of a duck may be.
    pub const fn spec(self) -> &'static Spec<'static> {
        match self {
            Self::Depth => {
                const {
                    &Spec::linear(
                        0.0,
                        1.0,
                        &unit::Percent::PLAIN,
                        Step::quanta(100.0, 1.0, 10.0),
                    )
                }
            }
            Self::Recovery => {
                const {
                    &Spec::linear(
                        10.0,
                        2_000.0,
                        &unit::Milliseconds,
                        Step::quanta(1.0, 5.0, 50.0),
                    )
                    .resting_at(120.0)
                }
            }
        }
    }
}

/// A strip's level pulled down whenever a lane plays. Its ID is
/// never zero, its name is a valid mixer name, and its depth and recovery
/// are always values [`DuckParam::spec`] accepts.
#[derive(Clone, Debug, PartialEq)]
pub struct Duck {
    id: DuckId,
    name: MixerName,
    source_lane: LaneId,
    target: StripRef,
    depth: f32,
    recovery_ms: f32,
}

impl Duck {
    pub fn new(
        id: DuckId,
        name: MixerName,
        source_lane: LaneId,
        target: StripRef,
        depth: f32,
        recovery_ms: f32,
    ) -> Result<Self, Unfit<DuckParam>> {
        let mut duck = Self {
            id,
            name,
            source_lane,
            target,
            depth,
            recovery_ms,
        };
        for &param in DuckParam::ALL {
            let held = param.spec().check(duck.param(param));
            let held = held.map_err(|refusal| Unfit { param, refusal })?;
            duck.store(param, held);
        }
        Ok(duck)
    }

    #[inline]
    pub const fn id(&self) -> DuckId {
        self.id
    }

    #[inline]
    pub fn name(&self) -> &MixerName {
        &self.name
    }

    #[inline]
    pub const fn source_lane(&self) -> LaneId {
        self.source_lane
    }

    #[inline]
    pub const fn target(&self) -> StripRef {
        self.target
    }

    #[inline]
    pub const fn depth(&self) -> f32 {
        self.depth
    }

    #[inline]
    pub const fn recovery_ms(&self) -> f32 {
        self.recovery_ms
    }

    pub fn set_name(&mut self, name: MixerName) {
        self.name = name;
    }

    pub fn set_source_lane(&mut self, source_lane: LaneId) {
        self.source_lane = source_lane;
    }

    pub fn set_target(&mut self, target: StripRef) {
        self.target = target;
    }

    /// The value of one of the duck's parameters.
    pub const fn param(&self, param: DuckParam) -> f32 {
        match param {
            DuckParam::Depth => self.depth,
            DuckParam::Recovery => self.recovery_ms,
        }
    }

    /// Sets one of the duck's parameters to the value its specification holds for
    /// `value`.
    pub fn set_param(&mut self, param: DuckParam, value: f32) -> Result<(), Refusal> {
        let held = param.spec().check(value)?;
        self.store(param, held);
        Ok(())
    }

    fn store(&mut self, param: DuckParam, value: f32) {
        match param {
            DuckParam::Depth => self.depth = value,
            DuckParam::Recovery => self.recovery_ms = value,
        }
    }
}
