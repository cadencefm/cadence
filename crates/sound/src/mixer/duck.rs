//! Ducking: a lane's notes pressing a strip's level down.

use super::validate::validate_name;
use super::StripRef;
use anyhow::{ensure, Context, Result};
use cadence_notation::spec::{Refusal, Spec, Step};
use cadence_notation::unit;

cadence_notation::define_choice_enum! {
    /// A parameter of a sidechain [`Duck`].
    pub enum DuckParam {
        Depth => ("depth", "Depth"),
        Recovery => ("recovery", "Recovery", ["recovery_ms", "release"]),
    }
}

impl DuckParam {
    /// What this parameter of a duck may be.
    pub const fn spec(self) -> Spec<'static> {
        match self {
            Self::Depth => Spec::linear(
                0.0,
                1.0,
                &unit::Percent::PLAIN,
                Step::quanta(100.0, 1.0, 10.0),
            ),
            Self::Recovery => Spec::linear(
                10.0,
                2_000.0,
                &unit::Milliseconds,
                Step::quanta(1.0, 5.0, 50.0),
            )
            .resting_at(120.0),
        }
    }
}

/// A strip's level pulled down whenever a lane plays. Its ID is
/// never zero, its name is a valid mixer name, and its depth and recovery
/// are always values [`DuckParam::spec`] accepts.
#[derive(Clone, Debug, PartialEq)]
pub struct Duck {
    id: u64,
    name: String,
    source_lane: u64,
    target: StripRef,
    depth: f32,
    recovery_ms: f32,
}

impl Duck {
    pub fn new(
        id: u64,
        name: impl Into<String>,
        source_lane: u64,
        target: StripRef,
        depth: f32,
        recovery_ms: f32,
    ) -> Result<Self> {
        let duck = Self {
            id,
            name: name.into(),
            source_lane,
            target,
            depth,
            recovery_ms,
        };
        duck.validate()?;
        Ok(duck)
    }

    #[inline]
    pub const fn id(&self) -> u64 {
        self.id
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[inline]
    pub const fn source_lane(&self) -> u64 {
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

    pub fn set_name(&mut self, name: impl Into<String>) -> Result<()> {
        let next = name.into();
        validate_name(&next, "Duck")?;
        self.name = next;
        Ok(())
    }

    pub fn set_source_lane(&mut self, source_lane: u64) {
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

    /// Sets one of the duck's parameters to a value its specification accepts.
    pub fn set_param(&mut self, param: DuckParam, value: f32) -> Result<(), Refusal> {
        param.spec().check(value)?;
        match param {
            DuckParam::Depth => self.depth = value,
            DuckParam::Recovery => self.recovery_ms = value,
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(self.id > 0, "Duck ID must be nonzero");
        validate_name(&self.name, "Duck")?;
        for &param in DuckParam::ALL {
            param
                .spec()
                .check(self.param(param))
                .with_context(|| format!("Duck {}", param.label()))?;
        }
        Ok(())
    }
}
