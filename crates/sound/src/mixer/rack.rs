//! A rack: something to play notes with, or nothing, and the strip its sound leaves by.

use super::{MixerName, Strip, StripRef, MAX_SENDS};
use crate::control::{Control, Undrivable};
use crate::rack::RackPatch;
use crate::steps::HUNDREDTHS;
use anyhow::{ensure, Context, Result};
use cadence_id::RackId;
use cadence_notation::spec::{Refusal, Spec};
use cadence_notation::unit;
use std::collections::HashSet;

/// A share of a rack's sound sent to another rack beside its output.
///
/// Its level is always one [`RackSend::LEVEL`] accepts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackSend {
    target: RackId,
    amount: f32,
}

impl RackSend {
    /// What a send's level may be.
    pub const LEVEL: Spec<'static> = Spec::linear(0.0, 1.0, &unit::Percent::PLAIN, HUNDREDTHS);

    pub fn new(target: RackId, amount: f32) -> Result<Self> {
        Self::LEVEL.check(amount).context("Send level")?;
        Ok(Self { target, amount })
    }

    /// A send nothing passes through yet.
    pub(super) const fn silent(target: RackId) -> Self {
        Self {
            target,
            amount: 0.0,
        }
    }

    #[inline]
    pub const fn target(&self) -> RackId {
        self.target
    }

    #[inline]
    pub const fn amount(&self) -> f32 {
        self.amount
    }

    pub(super) fn set_amount(&mut self, amount: f32) -> Result<(), Refusal> {
        Self::LEVEL.check(amount)?;
        self.amount = amount;
        Ok(())
    }

    /// Moves the level to a place along its dial, from `0.0` to `1.0`.
    pub(super) fn set_position(&mut self, position: f32) {
        self.amount = Self::LEVEL.denormalize(position);
    }
}

/// One rack of a song. There is one kind.
///
/// What it has to play notes with is its instrument, and it may have none. Whatever
/// arrives is summed with what the instrument plays and leaves through the strip: the
/// notes and audio its lanes play, the output of racks that feed it, the shares other
/// racks send it. A rack is called a bus or a return for what feeds it, which
/// [`super::Mixer::fed_by`] reports; it is not made as one.
///
/// Its strip is whole, its instrument is valid, and it holds at
/// most [`MAX_SENDS`] sends, no two to one rack and none to itself. Whether the racks
/// it feeds are there, and whether feeding them closes a loop, is for the
/// [`super::Mixer`] that holds it to say.
#[derive(Clone, Debug, PartialEq)]
pub struct Rack {
    pub(super) id: RackId,
    pub(super) strip: Strip,
    pub(super) instrument: Option<RackPatch>,
    pub(super) output: StripRef,
    pub(super) sends: Vec<RackSend>,
}

impl Rack {
    /// A rack that sounds only what arrives at it, feeding the master.
    pub fn empty(id: RackId, name: MixerName) -> Self {
        Self {
            id,
            strip: Strip::named(name),
            instrument: None,
            output: StripRef::Master,
            sends: Vec::new(),
        }
    }

    /// A rack that plays notes with `instrument`, feeding the master.
    pub fn playing(id: RackId, name: MixerName, instrument: RackPatch) -> Result<Self> {
        let strip = Strip::named(name);
        Self::new(id, strip, Some(instrument), StripRef::Master, Vec::new())
    }

    pub fn new(
        id: RackId,
        strip: Strip,
        instrument: Option<RackPatch>,
        output: StripRef,
        sends: Vec<RackSend>,
    ) -> Result<Self> {
        let rack = Self {
            id,
            strip,
            instrument,
            output,
            sends,
        };
        rack.check()?;
        Ok(rack)
    }

    #[inline]
    pub const fn id(&self) -> RackId {
        self.id
    }

    #[inline]
    pub fn name(&self) -> &str {
        self.strip.name()
    }

    #[inline]
    pub const fn strip(&self) -> &Strip {
        &self.strip
    }

    #[inline]
    pub const fn strip_ref(&self) -> StripRef {
        StripRef::Rack(self.id)
    }

    /// What the rack plays notes with, if anything.
    #[inline]
    pub const fn instrument(&self) -> Option<&RackPatch> {
        self.instrument.as_ref()
    }

    /// Where the rack's sound goes after its strip.
    #[inline]
    pub const fn output(&self) -> StripRef {
        self.output
    }

    #[inline]
    pub fn sends(&self) -> &[RackSend] {
        &self.sends
    }

    pub fn send(&self, target: RackId) -> Option<&RackSend> {
        self.sends.iter().find(|send| send.target() == target)
    }

    /// Every rack this one feeds, by its output or by a send.
    pub(super) fn feeds(&self) -> impl Iterator<Item = RackId> + '_ {
        let sends = self.sends.iter().map(RackSend::target);
        self.output.rack().into_iter().chain(sends)
    }

    pub(super) fn send_mut(&mut self, target: RackId) -> Option<&mut RackSend> {
        self.sends.iter_mut().find(|send| send.target() == target)
    }

    /// Whether a macro, a modulation or a note's control may drive `control` on this
    /// rack's instrument. A rack without one has nothing to drive.
    pub fn drivable(&self, control: Control) -> Result<(), Undrivable> {
        self.instrument
            .as_ref()
            .ok_or(Undrivable::Absent)?
            .drivable(control)
    }

    /// Whether the rack is whole in itself.
    pub(super) fn check(&self) -> Result<()> {
        self.strip.check()?;
        if let Some(instrument) = &self.instrument {
            instrument
                .validate()
                .with_context(|| format!("Rack '{}'", self.name()))?;
        }
        ensure!(
            self.output != self.strip_ref(),
            "Rack '{}' cannot feed itself",
            self.name()
        );
        ensure!(
            self.sends.len() <= MAX_SENDS,
            "At most {MAX_SENDS} sends per rack are supported"
        );
        let mut targets = HashSet::with_capacity(self.sends.len());
        for send in &self.sends {
            ensure!(
                send.target() != self.id,
                "Rack '{}' cannot send to itself",
                self.name()
            );
            ensure!(
                targets.insert(send.target()),
                "Rack '{}' sends to rack:{} twice",
                self.name(),
                send.target()
            );
        }
        self.strip.check_send_links(&self.sends)
    }
}
