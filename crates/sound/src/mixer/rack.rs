//! A rack: something to play notes with, or nothing, and the strip its sound leaves by.

use super::{Limit, MixerName, ModLink, Refused, Strip, StripRef, MAX_SENDS};
use crate::control::{Control, Undrivable};
use crate::instrument::Instrument;
use cadence_id::RackId;
use cadence_notation::spec::{Refusal, Spec};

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
    pub const LEVEL: Spec<'static> = Spec::SHARE;

    pub fn new(target: RackId, amount: f32) -> Result<Self, Refusal> {
        Self::LEVEL.check(amount)?;
        Ok(Self { target, amount })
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
/// It feeds the master or another rack, never itself. It holds at most [`MAX_SENDS`]
/// sends, no two to one rack and none to itself, and every link on its strip that
/// moves a send moves one of these. Whether the racks it feeds are there, and whether
/// feeding them closes a loop, is for the [`super::Mixer`] that holds it to say.
#[derive(Clone, Debug, PartialEq)]
pub struct Rack {
    id: RackId,
    strip: Strip,
    instrument: Option<Instrument>,
    output: StripRef,
    sends: Vec<RackSend>,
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
    pub fn playing(id: RackId, name: MixerName, instrument: Instrument) -> Self {
        Self {
            instrument: Some(instrument),
            ..Self::empty(id, name)
        }
    }

    /// A rack of these parts, when they are one: what routing it and raising each send
    /// in turn would have made.
    pub fn new(
        id: RackId,
        strip: Strip,
        instrument: Option<Instrument>,
        output: StripRef,
        sends: Vec<RackSend>,
    ) -> Result<Self, Refused> {
        let mut rack = Self {
            id,
            strip,
            instrument,
            output: StripRef::Master,
            sends: Vec::new(),
        };
        rack.route(output)?;
        for send in sends {
            rack.takes_send(send.target())?;
            rack.sends.push(send);
        }
        rack.strip.moves_only(&rack.sends)?;
        Ok(rack)
    }

    #[inline]
    pub const fn id(&self) -> RackId {
        self.id
    }

    #[inline]
    pub fn name(&self) -> &MixerName {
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
    pub const fn instrument(&self) -> Option<&Instrument> {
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

    /// Whether a macro, a modulation or a note's control may drive `control` on this
    /// rack's instrument. A rack without one has nothing to drive.
    pub fn drivable(&self, control: Control) -> Result<(), Undrivable> {
        self.instrument
            .as_ref()
            .ok_or(Undrivable::Absent)?
            .drivable(control)
    }

    /// Every rack this one feeds, by its output or by a send.
    pub(super) fn feeds(&self) -> impl Iterator<Item = RackId> + '_ {
        let sends = self.sends.iter().map(RackSend::target);
        self.output.rack().into_iter().chain(sends)
    }

    /// The strip, to change. A strip keeps itself whole. What it cannot see is the
    /// rack's sends, so a link goes on through [`Self::add_link`], which tells it.
    pub(super) fn strip_mut(&mut self) -> &mut Strip {
        &mut self.strip
    }

    /// The instrument, to change. An instrument keeps itself whole.
    pub(super) fn instrument_mut(&mut self) -> Option<&mut Instrument> {
        self.instrument.as_mut()
    }

    /// Gives the rack something to play notes with, or takes it away. Returns what it
    /// had.
    pub(super) fn set_instrument(&mut self, instrument: Option<Instrument>) -> Option<Instrument> {
        std::mem::replace(&mut self.instrument, instrument)
    }

    /// Sends the rack's sound to `output`, which is not the rack itself.
    pub(super) fn route(&mut self, output: StripRef) -> Result<(), Refused> {
        if output == self.strip_ref() {
            return Err(self.round(self.id));
        }
        self.output = output;
        Ok(())
    }

    /// Why this rack may not feed `target`: its sound would come back round.
    const fn round(&self, target: RackId) -> Refused {
        Refused::ComesBackRound {
            rack: self.id,
            target,
        }
    }

    /// Whether the rack may take a send to `target`: another rack, one it does not
    /// send to yet, while it has room.
    pub(super) fn takes_send(&self, target: RackId) -> Result<(), Refused> {
        if target == self.id {
            return Err(self.round(target));
        }
        if self.send(target).is_some() {
            let rack = self.id;
            return Err(Refused::SendTwice { rack, target });
        }
        if self.sends.len() >= MAX_SENDS {
            return Err(Refused::Full(Limit::Sends));
        }
        Ok(())
    }

    /// The send to `target`, raised silent if it never was.
    pub(super) fn raise(&mut self, target: RackId) -> Result<&mut RackSend, Refused> {
        let held = self.sends.iter().position(|send| send.target() == target);
        let at = match held {
            Some(at) => at,
            None => {
                self.takes_send(target)?;
                self.sends.push(RackSend {
                    target,
                    amount: 0.0,
                });
                self.sends.len() - 1
            }
        };
        Ok(&mut self.sends[at])
    }

    pub(super) fn send_mut(&mut self, target: RackId) -> Option<&mut RackSend> {
        self.sends.iter_mut().find(|send| send.target() == target)
    }

    /// Ends the send to `target`, with the links that moved it.
    pub(super) fn drop_send(&mut self, target: RackId) -> Option<RackSend> {
        let at = self.sends.iter().position(|send| send.target() == target)?;
        self.strip.forget_send(target);
        Some(self.sends.remove(at))
    }

    /// Adds a link to the strip, which may move a send this rack holds.
    pub(super) fn add_link(&mut self, link: ModLink) -> Result<(), Refused> {
        self.strip.add_link(link, &self.sends)
    }

    /// The rack `gone` has left the mixer, and its sound went to `went`. What this
    /// rack sent it by output goes there now, or to the master were that this rack
    /// itself, and a send to it ends.
    pub(super) fn forget_rack(&mut self, gone: RackId, went: StripRef) {
        if self.output == StripRef::Rack(gone) {
            let itself = went == self.strip_ref();
            self.output = if itself { StripRef::Master } else { went };
        }
        self.drop_send(gone);
    }
}
