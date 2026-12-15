//! The sheets as they lie over one another on the song.
//!
//! Topmost is the instance that starts last: its own sheet, then its section's. Each
//! earlier instance lies beneath it the same way, and the song's sheet lies at the
//! bottom. On a lane an item shows wherever nothing above it lies, and a silence lies
//! over what is beneath it as a playing item does. An item may start before its
//! instance or end after it, as a pickup or a tail. Nothing shows outside the song.
//!
//! [`Contents::lay`] is the one place that decides this.

use super::form::Placed;
use super::item::Item;
use super::section::Instance;
use super::{Contents, SheetRef};
use cadence_id::{InstanceId, ItemId, LaneId};

/// An item where it lies on the song: on the song's own sheet, or in one instance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laid<'a> {
    item: &'a Item,
    sheet: SheetRef,
    within: Option<Placed<'a>>,
}

impl<'a> Laid<'a> {
    pub fn item(&self) -> &'a Item {
        self.item
    }

    /// The sheet it is written on.
    pub fn sheet(&self) -> SheetRef {
        self.sheet
    }

    /// The instance it lies in, with its section, unless it is on the song's sheet.
    pub fn within(&self) -> Option<Placed<'a>> {
        self.within
    }

    /// The song step its sheet counts from.
    pub fn origin(&self) -> u32 {
        self.within.map_or(0, |placed| placed.start())
    }

    /// Its first step on the song. A pickup starts before its instance, and may start
    /// before the song.
    pub fn start(&self) -> i64 {
        i64::from(self.origin()) + i64::from(self.item.start())
    }

    /// The song step after its last.
    pub fn end(&self) -> i64 {
        self.start() + i64::from(self.item.length())
    }

    /// Whether it lies over a song step.
    pub fn covers(&self, song_step: i64) -> bool {
        (self.start()..self.end()).contains(&song_step)
    }

    /// Which of its own steps a song step is, when it lies over it. Its exceptions are
    /// counted in these.
    pub fn step_at(&self, song_step: i64) -> Option<u32> {
        let covered = self.covers(song_step);
        covered.then(|| (song_step - self.start()) as u32)
    }

    /// Where its node is read at a song step, on the clock it reads. A silence reads
    /// none.
    pub fn node_time(&self, song_step: i64) -> Option<i64> {
        let play = self.item.play()?;
        let played = song_step - self.start();
        let on_clock = play
            .phase
            .reads(song_step, i64::from(self.origin()), played);
        Some(on_clock + i64::from(play.offset))
    }

    /// The edit that has it lie on a lane from a song step, for so many steps.
    pub fn placing(&self, lane: LaneId, song_step: i64, length: u32) -> Option<super::item::Edit> {
        let start = i32::try_from(song_step - i64::from(self.origin())).ok()?;
        Some(super::item::Edit::Place {
            lane,
            start,
            length,
        })
    }
}

/// A stretch of a lane and the item that shows there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown<'a> {
    pub laid: Laid<'a>,
    /// The first song step of the stretch.
    pub from: u32,
    /// The song step after its last.
    pub until: u32,
}

impl Shown<'_> {
    pub fn covers(&self, song_step: u64) -> bool {
        (u64::from(self.from)..u64::from(self.until)).contains(&song_step)
    }
}

/// The song steps of one lane that something already lies over: spans in order, no two
/// touching.
#[derive(Default)]
struct Covered(Vec<(u32, u32)>);

impl Covered {
    /// The parts of a span nothing lies over yet. The whole span is lain over after.
    fn take(&mut self, from: u32, until: u32) -> Vec<(u32, u32)> {
        let mut free = Vec::new();
        let mut at = from;
        for &(covered_from, covered_until) in &self.0 {
            if covered_until <= at {
                continue;
            }
            if covered_from >= until {
                break;
            }
            if covered_from > at {
                free.push((at, covered_from));
            }
            at = at.max(covered_until);
        }
        if at < until {
            free.push((at, until));
        }
        let first = self.0.partition_point(|span| span.1 < from);
        let last = self.0.partition_point(|span| span.0 <= until);
        let merged = self.0[first..last].iter().fold((from, until), |all, span| {
            (all.0.min(span.0), all.1.max(span.1))
        });
        self.0.splice(first..last, [merged]);
        free
    }
}

/// What one lane has written over it, and what of that shows.
#[derive(Clone, Debug, PartialEq)]
struct LaneLay<'a> {
    lane: LaneId,
    /// Every item on the lane, topmost first.
    layers: Vec<Laid<'a>>,
    /// What shows, in song order.
    shown: Vec<Shown<'a>>,
}

/// What every lane of a song plays or is silent for, sheet over sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Lay<'a> {
    steps: u64,
    /// Each lane's, in the order of the lanes' identities.
    lanes: Vec<LaneLay<'a>>,
}

impl<'a> Lay<'a> {
    fn of(&self, lane: LaneId) -> Option<&LaneLay<'a>> {
        let at = self.lanes.binary_search_by_key(&lane, |lay| lay.lane);
        at.ok().and_then(|at| self.lanes.get(at))
    }

    /// What shows on a lane, in song order.
    pub fn lane(&self, lane: LaneId) -> &[Shown<'a>] {
        self.of(lane).map_or(&[], |lay| lay.shown.as_slice())
    }

    /// What shows on a lane at a song step.
    pub fn at(&self, lane: LaneId, song_step: u64) -> Option<&Shown<'a>> {
        let shown = self.lane(lane);
        let index = shown.partition_point(|shown| u64::from(shown.until) <= song_step);
        shown.get(index).filter(|shown| shown.covers(song_step))
    }

    /// Everything written over a song step of a lane, topmost first. The first is what
    /// shows there, and the next is what would show were the first taken away.
    pub fn over(&self, lane: LaneId, song_step: u64) -> impl Iterator<Item = Laid<'a>> + '_ {
        let inside = song_step < self.steps;
        let layers = self.of(lane).map_or(&[][..], |lay| lay.layers.as_slice());
        let layers = layers.iter().copied();
        layers.filter(move |laid| inside && laid.covers(song_step as i64))
    }
}

impl Contents {
    /// Every item where it lies, topmost first: a section's item once in each instance
    /// of the section.
    fn layers(&self) -> impl Iterator<Item = Laid<'_>> + '_ {
        let form = self.in_order().rev();
        let form = form.filter_map(|instance| self.place(instance));
        let placed = form.flat_map(|placed| {
            let own = (
                SheetRef::Instance(placed.instance.id),
                &placed.instance.sheet,
            );
            let shared = (SheetRef::Section(placed.section.id), &placed.section.sheet);
            [own, shared].into_iter().flat_map(move |(sheet, items)| {
                items.iter().map(move |item| Laid {
                    item,
                    sheet,
                    within: Some(placed),
                })
            })
        });
        let on_song = self.song.iter().map(|item| Laid {
            item,
            sheet: SheetRef::Song,
            within: None,
        });
        placed.chain(on_song)
    }

    /// What every lane plays or is silent for once the sheets lie over one another, in
    /// a song of so many steps.
    pub fn lay(&self, steps: u64) -> Lay<'_> {
        let lanes = self.lane_places.keys().map(|&lane| LaneLay {
            lane,
            layers: Vec::new(),
            shown: Vec::new(),
        });
        let mut lanes: Vec<_> = lanes.collect();
        for laid in self.layers() {
            let at = lanes.binary_search_by_key(&laid.item.lane(), |lay| lay.lane);
            if let Some(lay) = at.ok().and_then(|at| lanes.get_mut(at)) {
                lay.layers.push(laid);
            }
        }
        let end = i64::try_from(steps)
            .unwrap_or(i64::MAX)
            .min(i64::from(u32::MAX));
        for lay in &mut lanes {
            let mut covered = Covered::default();
            for &laid in &lay.layers {
                let (from, until) = (laid.start().max(0), laid.end().min(end));
                if from >= until {
                    continue;
                }
                let free = covered.take(from as u32, until as u32);
                let shown = free.into_iter();
                lay.shown
                    .extend(shown.map(|(from, until)| Shown { laid, from, until }));
            }
            lay.shown.sort_by_key(|shown| shown.from);
        }
        Lay { steps, lanes }
    }

    /// An item where it lies. A section's item lies in every instance of the section:
    /// it is given in `seen_in` when that is one of them, and in the first to play
    /// otherwise. An item of a section no instance places lies nowhere.
    pub fn laid(&self, item: ItemId, seen_in: Option<InstanceId>) -> Option<Laid<'_>> {
        let (sheet, item) = self.item(item)?;
        let within = match sheet {
            SheetRef::Song => None,
            SheetRef::Instance(instance) => Some(self.placed(instance)?),
            SheetRef::Section(section) => {
                let of_section = |instance: &&Instance| instance.section == section;
                let seen = seen_in
                    .and_then(|seen| self.instance(seen))
                    .filter(of_section);
                let first = || self.in_order().find(of_section);
                Some(self.place(seen.or_else(first)?)?)
            }
        };
        Some(Laid {
            item,
            sheet,
            within,
        })
    }
}
