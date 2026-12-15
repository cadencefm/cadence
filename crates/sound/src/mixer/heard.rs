//! What of a mixer is heard while racks are muted and soloed by hand.

use super::{LiveFlags, Mixer, Rack, StripRef};
use cadence_id::RackId;
use std::collections::BTreeSet;

/// What is heard of a mixer under a set of flags.
///
/// A muted rack passes nothing on. What feeds it is not muted with it: a rack that
/// outputs into a muted bus still sounds in whatever it sends to. Soloing a rack solos
/// the racks that output into it. While anything is soloed, an instrument sounds only
/// on a rack that leads to a soloed one, and sound passes from a rack into what it
/// feeds only on the way to a soloed rack or on the way out of one, so two solos add.
/// A rack soloed by hand is heard though it is muted, as a muted track is when its solo
/// is pressed. A rack that is in a solo only because it outputs into a soloed one stays
/// muted if it is muted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    master: bool,
    /// Racks that pass nothing on.
    muted: BTreeSet<RackId>,
    solo: Option<Solo>,
}

/// Where sound may go while something is soloed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Solo {
    /// Racks that lead to a soloed one.
    toward: BTreeSet<RackId>,
    /// Racks a soloed one leads to.
    beyond: BTreeSet<RackId>,
}

/// Which way along the routing to look.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// At what a rack feeds.
    Onward,
    /// At what feeds a rack.
    Back,
}

impl Heard {
    /// Whether anything leaves the master.
    pub fn master(&self) -> bool {
        self.master
    }

    /// Whether the instrument of a rack sounds.
    pub fn plays(&self, rack: RackId) -> bool {
        let toward = |solo: &Solo| solo.toward.contains(&rack);
        !self.muted.contains(&rack) && self.solo.as_ref().is_none_or(toward)
    }

    /// Whether sound passes from a rack into something it feeds, by its output or by
    /// a send.
    pub fn carries(&self, from: RackId, to: StripRef) -> bool {
        if self.muted.contains(&from) {
            return false;
        }
        let Some(solo) = &self.solo else {
            return true;
        };
        let toward = |to: RackId| solo.toward.contains(&to);
        solo.beyond.contains(&from) || to.rack().is_some_and(toward)
    }
}

impl Mixer {
    /// What is heard of this mixer under `flags`. A flag for a rack that is not here
    /// mutes nothing and solos nothing.
    pub fn heard(&self, flags: &LiveFlags) -> Heard {
        let flagged = |flag: &dyn Fn(RackId) -> bool| -> BTreeSet<RackId> {
            let racks = self.racks().iter().map(Rack::id);
            racks.filter(|&id| flag(id)).collect()
        };
        let by_hand = flagged(&|id| flags.rack_solo(id));
        let muted = flagged(&|id| flags.strip_muted(StripRef::Rack(id)));
        let muted: BTreeSet<RackId> = muted.difference(&by_hand).copied().collect();
        let soloed = self.with_members(by_hand);
        let solo = (!soloed.is_empty()).then(|| {
            let sounding: BTreeSet<RackId> = soloed.difference(&muted).copied().collect();
            Solo {
                toward: self.spread(&sounding, &muted, Way::Back),
                beyond: self.spread(&sounding, &muted, Way::Onward),
            }
        });
        Heard {
            master: !flags.strip_muted(StripRef::Master),
            muted,
            solo,
        }
    }

    /// These racks and every rack whose output leads into one of them.
    fn with_members(&self, mut racks: BTreeSet<RackId>) -> BTreeSet<RackId> {
        let mut found = usize::MAX;
        while racks.len() != found {
            found = racks.len();
            let members = self.racks().iter().filter(|rack| {
                let into = |output: RackId| racks.contains(&output);
                rack.output().rack().is_some_and(into)
            });
            let members: Vec<RackId> = members.map(Rack::id).collect();
            racks.extend(members);
        }
        racks
    }

    /// The racks reached from `from` one way along the routing, by outputs and by
    /// sends, through racks that pass sound on. Each rack reaches itself.
    fn spread(
        &self,
        from: &BTreeSet<RackId>,
        muted: &BTreeSet<RackId>,
        way: Way,
    ) -> BTreeSet<RackId> {
        let mut reached = from.clone();
        let mut ahead: Vec<RackId> = from.iter().copied().collect();
        while let Some(at) = ahead.pop() {
            let next: Vec<RackId> = match way {
                Way::Onward => self.rack(at).into_iter().flat_map(Rack::feeds).collect(),
                Way::Back => {
                    let feeding = |rack: &&Rack| rack.feeds().any(|to| to == at);
                    self.racks().iter().filter(feeding).map(Rack::id).collect()
                }
            };
            for rack in next {
                if !muted.contains(&rack) && reached.insert(rack) {
                    ahead.push(rack);
                }
            }
        }
        reached
    }
}
