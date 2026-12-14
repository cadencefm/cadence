//! The arrangement: lanes, and the sheets that say what each lane plays and when. The
//! song has a sheet; a section has one that every instance of it plays; an instance has
//! one of its own. Written over one another, the highest sheet with something on a lane
//! at a step is what the lane plays there.
//!
//! An [`Arrangement`] is always whole. To change one, take a [`Draft`] of it, change the
//! draft, and [`Draft::finish`] it: the only way back to an arrangement.

pub mod context;
pub mod item;
pub mod lane;
pub mod param;
pub mod section;
pub mod sheet;

use cadence_id::{InstanceId, ItemId, LaneId, NodeId, SectionId};
use cadence_music::tempo::MAX_SONG_STEPS;
use item::{ContextMode, Item, Phase, MAX_OFFSET};
use lane::{Lane, MAX_LANE_LAUNCHES};
use section::{Instance, Section};
use sheet::{Clash, Sheet};
use std::collections::HashSet;
use std::ops::Deref;

/// A sheet of the arrangement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SheetRef {
    Song,
    Section(SectionId),
    Instance(InstanceId),
}

/// Something an arrangement holds one of per identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Lane(LaneId),
    Section(SectionId),
    Instance(InstanceId),
    Item(ItemId),
}

/// Something an arrangement holds only so many of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Lanes,
    Sections,
    Instances,
    /// Items, on every sheet together.
    Items,
    /// Launch slots, on every lane together.
    Launches,
    /// Launch slots on one lane.
    LaneLaunches,
}

impl Limit {
    pub const fn most(self) -> usize {
        match self {
            Self::Lanes => 32,
            Self::LaneLaunches => MAX_LANE_LAUNCHES,
            Self::Sections => 256,
            Self::Instances => 1024,
            Self::Items => 4096,
            Self::Launches => 512,
        }
    }
}

/// What a song's own sheet does not hold: each says nothing there that is not said
/// more plainly another way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnSong {
    /// A silence. Nothing is written beneath the song for it to cover.
    Silence,
    /// The section clock. On the song it is the song's own.
    SectionClock,
    /// A start before the song's first step.
    BeforeStart,
}

/// Why a draft is not an arrangement, or a change to one cannot be made.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// More of something than an arrangement holds.
    Full(Limit),
    /// Two parts with one identity.
    Twice(Part),
    /// A part that is named and is not there.
    Absent(Part),
    /// Two lanes or two sections with one name.
    NameTaken(String),
    /// A place in the order of lanes past its end.
    NoPosition(usize),
    /// A section with no steps, or more than a song has.
    SectionLength(SectionId),
    /// An instance ending past the last step a song could have.
    PastEnd(InstanceId),
    /// Two instances over each other.
    InstancesOverlap {
        instance: InstanceId,
        with: InstanceId,
    },
    /// An item the song's own sheet does not hold.
    OnSong { item: ItemId, why: OnSong },
    /// A lane with two launch slots for one node.
    LaunchTwice { lane: LaneId, node: NodeId },
    /// A launch slot read further from its clock than [`MAX_OFFSET`].
    LaunchOffset { lane: LaneId, node: NodeId },
    /// Items that do not make a sheet.
    Clash(Clash),
}

impl From<Clash> for Refused {
    fn from(clash: Clash) -> Self {
        Self::Clash(clash)
    }
}

/// What an arrangement or a draft of one holds, to read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    lanes: Vec<Lane>,
    song: Sheet,
    sections: Vec<Section>,
    instances: Vec<Instance>,
}

impl Contents {
    /// The lanes, top to bottom.
    pub fn lanes(&self) -> &[Lane] {
        &self.lanes
    }

    pub fn lane(&self, id: LaneId) -> Option<&Lane> {
        self.lanes.iter().find(|lane| lane.id == id)
    }

    /// The song's own sheet.
    pub fn song(&self) -> &Sheet {
        &self.song
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn section(&self, id: SectionId) -> Option<&Section> {
        self.sections.iter().find(|section| section.id == id)
    }

    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    pub fn instance(&self, id: InstanceId) -> Option<&Instance> {
        self.instances.iter().find(|instance| instance.id == id)
    }

    pub fn sheet(&self, at: SheetRef) -> Option<&Sheet> {
        match at {
            SheetRef::Song => Some(&self.song),
            SheetRef::Section(id) => self.section(id).map(|section| &section.sheet),
            SheetRef::Instance(id) => self.instance(id).map(|instance| &instance.sheet),
        }
    }

    /// Every sheet: the song's, then each section's, then each instance's.
    pub fn sheets(&self) -> impl Iterator<Item = (SheetRef, &Sheet)> + '_ {
        let sections = self
            .sections
            .iter()
            .map(|section| (SheetRef::Section(section.id), &section.sheet));
        let instances = self
            .instances
            .iter()
            .map(|instance| (SheetRef::Instance(instance.id), &instance.sheet));
        std::iter::once((SheetRef::Song, &self.song))
            .chain(sections)
            .chain(instances)
    }

    /// Every item, with the sheet it is written on.
    pub fn items(&self) -> impl Iterator<Item = (SheetRef, &Item)> + '_ {
        self.sheets()
            .flat_map(|(at, sheet)| sheet.iter().map(move |item| (at, item)))
    }

    /// An item and the sheet it is written on.
    pub fn item(&self, id: ItemId) -> Option<(SheetRef, &Item)> {
        self.sheets()
            .find_map(|(at, sheet)| sheet.get(id).map(|item| (at, item)))
    }

    /// The song steps an instance takes: its first, and the one after its last.
    pub fn span(&self, instance: &Instance) -> Option<(u32, u32)> {
        let length = self.section(instance.section)?.length;
        Some((instance.start, instance.start.checked_add(length)?))
    }

    /// The lowest identity no lane has had the chance to take.
    pub fn next_lane_id(&self) -> Option<LaneId> {
        LaneId::after(self.lanes.iter().map(|lane| lane.id))
    }

    pub fn next_section_id(&self) -> Option<SectionId> {
        SectionId::after(self.sections.iter().map(|section| section.id))
    }

    pub fn next_instance_id(&self) -> Option<InstanceId> {
        InstanceId::after(self.instances.iter().map(|instance| instance.id))
    }

    pub fn next_item_id(&self) -> Option<ItemId> {
        ItemId::after(self.items().map(|(_, item)| item.id()))
    }

    /// The first thing that keeps this from being an arrangement.
    fn broken(&self) -> Option<Refused> {
        let full =
            |count: usize, limit: Limit| (count > limit.most()).then_some(Refused::Full(limit));
        if let Some(full) = full(self.lanes.len(), Limit::Lanes)
            .or_else(|| full(self.sections.len(), Limit::Sections))
            .or_else(|| full(self.instances.len(), Limit::Instances))
            .or_else(|| full(self.items().count(), Limit::Items))
        {
            return Some(full);
        }

        let mut names = HashSet::new();
        let mut lanes = HashSet::new();
        let mut launches = 0;
        for lane in &self.lanes {
            if !lanes.insert(lane.id) {
                return Some(Refused::Twice(Part::Lane(lane.id)));
            }
            if !names.insert(lane.name.as_str()) {
                return Some(Refused::NameTaken(lane.name.to_string()));
            }
            if lane.launch.len() > MAX_LANE_LAUNCHES {
                return Some(Refused::Full(Limit::LaneLaunches));
            }
            let mut launched = HashSet::with_capacity(lane.launch.len());
            for launch in &lane.launch {
                let (lane, node) = (lane.id, launch.node);
                if !launched.insert(node) {
                    return Some(Refused::LaunchTwice { lane, node });
                }
                if launch.offset.unsigned_abs() > MAX_OFFSET {
                    return Some(Refused::LaunchOffset { lane, node });
                }
            }
            launches += lane.launch.len();
        }
        if let Some(full) = full(launches, Limit::Launches) {
            return Some(full);
        }

        names.clear();
        let mut sections = HashSet::new();
        for section in &self.sections {
            if !sections.insert(section.id) {
                return Some(Refused::Twice(Part::Section(section.id)));
            }
            if !names.insert(section.name.as_str()) {
                return Some(Refused::NameTaken(section.name.to_string()));
            }
            if !(1..=MAX_SONG_STEPS as u32).contains(&section.length) {
                return Some(Refused::SectionLength(section.id));
            }
        }

        let mut instances = HashSet::new();
        let mut spans = Vec::with_capacity(self.instances.len());
        for instance in &self.instances {
            if !instances.insert(instance.id) {
                return Some(Refused::Twice(Part::Instance(instance.id)));
            }
            if self.section(instance.section).is_none() {
                return Some(Refused::Absent(Part::Section(instance.section)));
            }
            match self.span(instance) {
                Some((from, until)) if until <= MAX_SONG_STEPS as u32 => {
                    spans.push((from, until, instance.id));
                }
                _ => return Some(Refused::PastEnd(instance.id)),
            }
        }
        spans.sort_unstable();
        if let Some(pair) = spans.windows(2).find(|pair| pair[1].0 < pair[0].1) {
            return Some(Refused::InstancesOverlap {
                instance: pair[1].2,
                with: pair[0].2,
            });
        }

        let mut items = HashSet::new();
        for (at, item) in self.items() {
            if !items.insert(item.id()) {
                return Some(Refused::Twice(Part::Item(item.id())));
            }
            if !lanes.contains(&item.lane()) {
                return Some(Refused::Absent(Part::Lane(item.lane())));
            }
            let play = item.play();
            if let Some(ContextMode::Instance(read)) = play.map(|play| play.context) {
                if !instances.contains(&read) {
                    return Some(Refused::Absent(Part::Instance(read)));
                }
            }
            if at == SheetRef::Song {
                let why = match play {
                    None => Some(OnSong::Silence),
                    Some(play) if play.phase == Phase::Section => Some(OnSong::SectionClock),
                    Some(_) if item.start() < 0 => Some(OnSong::BeforeStart),
                    Some(_) => None,
                };
                if let Some(why) = why {
                    return Some(Refused::OnSong {
                        item: item.id(),
                        why,
                    });
                }
            }
        }
        None
    }
}

/// The lanes of a song and everything written for them, whole: every part that is named
/// is there, and nothing lies over anything it may not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arrangement(Contents);

impl Deref for Arrangement {
    type Target = Contents;

    fn deref(&self) -> &Contents {
        &self.0
    }
}

impl Arrangement {
    /// An arrangement of these parts, when they are whole together.
    pub fn new(
        lanes: Vec<Lane>,
        song: Sheet,
        sections: Vec<Section>,
        instances: Vec<Instance>,
    ) -> Result<Self, Refused> {
        let draft = Draft(Contents {
            lanes,
            song,
            sections,
            instances,
        });
        draft.finish()
    }

    /// A copy to change.
    pub fn draft(&self) -> Draft {
        Draft(self.0.clone())
    }
}

/// An arrangement being changed. It need not be whole until it is finished.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft(Contents);

impl Deref for Draft {
    type Target = Contents;

    fn deref(&self) -> &Contents {
        &self.0
    }
}

/// Puts a part in place of the one with its identity, or after the others.
fn put<T, I: PartialEq>(parts: &mut Vec<T>, part: T, id: impl Fn(&T) -> I) {
    match parts.iter().position(|held| id(held) == id(&part)) {
        Some(at) => parts[at] = part,
        None => parts.push(part),
    }
}

/// Takes the part with an identity out.
fn take<T, I: PartialEq>(parts: &mut Vec<T>, wanted: I, id: impl Fn(&T) -> I) -> Option<T> {
    let at = parts.iter().position(|held| id(held) == wanted)?;
    Some(parts.remove(at))
}

impl Draft {
    /// The arrangement this draft has become, when it is whole.
    pub fn finish(self) -> Result<Arrangement, Refused> {
        match self.0.broken() {
            Some(refused) => Err(refused),
            None => Ok(Arrangement(self.0)),
        }
    }

    fn sheets_mut(&mut self) -> impl Iterator<Item = &mut Sheet> + '_ {
        let sections = self.0.sections.iter_mut().map(|section| &mut section.sheet);
        let instances = self
            .0
            .instances
            .iter_mut()
            .map(|instance| &mut instance.sheet);
        std::iter::once(&mut self.0.song)
            .chain(sections)
            .chain(instances)
    }

    /// A lane, to change where it stands.
    pub fn lane_mut(&mut self, id: LaneId) -> Option<&mut Lane> {
        self.0.lanes.iter_mut().find(|lane| lane.id == id)
    }

    /// A section, to change where it stands.
    pub fn section_mut(&mut self, id: SectionId) -> Option<&mut Section> {
        self.0.sections.iter_mut().find(|section| section.id == id)
    }

    /// An instance, to change where it stands.
    pub fn instance_mut(&mut self, id: InstanceId) -> Option<&mut Instance> {
        let mut instances = self.0.instances.iter_mut();
        instances.find(|instance| instance.id == id)
    }

    /// Adds a lane below the others, or puts it in place of the one with its identity.
    pub fn put_lane(&mut self, lane: Lane) {
        put(&mut self.0.lanes, lane, |lane| lane.id);
    }

    /// Takes a lane away, with everything written for it.
    pub fn remove_lane(&mut self, id: LaneId) -> Result<Lane, Refused> {
        let lane = take(&mut self.0.lanes, id, |lane| lane.id);
        self.sheets_mut().for_each(|sheet| sheet.clear_lane(id));
        lane.ok_or(Refused::Absent(Part::Lane(id)))
    }

    /// Moves a lane to a place in the order, counted from the top.
    pub fn reorder_lane(&mut self, id: LaneId, position: usize) -> Result<(), Refused> {
        if position >= self.0.lanes.len() {
            return Err(Refused::NoPosition(position));
        }
        let lane = take(&mut self.0.lanes, id, |lane| lane.id);
        self.0
            .lanes
            .insert(position, lane.ok_or(Refused::Absent(Part::Lane(id)))?);
        Ok(())
    }

    fn sheet_mut(&mut self, at: SheetRef) -> Result<&mut Sheet, Refused> {
        match at {
            SheetRef::Song => Ok(&mut self.0.song),
            SheetRef::Section(id) => {
                let sheet = self.section_mut(id).map(|section| &mut section.sheet);
                sheet.ok_or(Refused::Absent(Part::Section(id)))
            }
            SheetRef::Instance(id) => {
                let sheet = self.instance_mut(id).map(|instance| &mut instance.sheet);
                sheet.ok_or(Refused::Absent(Part::Instance(id)))
            }
        }
    }

    /// Writes an item on a sheet, in place of the one with its identity if that sheet
    /// has it.
    pub fn put_item(&mut self, at: SheetRef, item: Item) -> Result<(), Refused> {
        Ok(self.sheet_mut(at)?.put(item)?)
    }

    /// Takes an item off whichever sheet it is written on.
    pub fn remove_item(&mut self, id: ItemId) -> Result<Item, Refused> {
        self.sheets_mut()
            .find_map(|sheet| sheet.remove(id))
            .ok_or(Refused::Absent(Part::Item(id)))
    }

    /// Adds a section, or puts it in place of the one with its identity.
    pub fn put_section(&mut self, section: Section) {
        put(&mut self.0.sections, section, |section| section.id);
    }

    /// Takes a section away, with every instance of it.
    pub fn remove_section(&mut self, id: SectionId) -> Result<Section, Refused> {
        let section = take(&mut self.0.sections, id, |section| section.id)
            .ok_or(Refused::Absent(Part::Section(id)))?;
        let of_it = |instance: &Instance| instance.section == id;
        let gone: Vec<_> = self
            .0
            .instances
            .iter()
            .filter(|i| of_it(i))
            .map(|i| i.id)
            .collect();
        self.0.instances.retain(|instance| !of_it(instance));
        for instance in gone {
            self.sheets_mut()
                .for_each(|sheet| sheet.forget_instance(instance));
        }
        Ok(section)
    }

    /// Places a section on the song, or puts an instance in place of the one with its
    /// identity.
    pub fn put_instance(&mut self, instance: Instance) {
        put(&mut self.0.instances, instance, |instance| instance.id);
    }

    /// Takes an instance away. Items that read the conductor in it read it where their
    /// notes sound.
    pub fn remove_instance(&mut self, id: InstanceId) -> Result<Instance, Refused> {
        let instance = take(&mut self.0.instances, id, |instance| instance.id)
            .ok_or(Refused::Absent(Part::Instance(id)))?;
        self.sheets_mut()
            .for_each(|sheet| sheet.forget_instance(id));
        Ok(instance)
    }

    /// Has a node read as itself wherever another stood in for it.
    pub fn forget_node(&mut self, node: NodeId) {
        let sections = self
            .0
            .sections
            .iter_mut()
            .map(|section| &mut section.stand_ins);
        let instances = self
            .0
            .instances
            .iter_mut()
            .map(|instance| &mut instance.stand_ins);
        sections
            .chain(instances)
            .for_each(|stand_ins| stand_ins.set(node, None));
    }
}

#[cfg(test)]
mod tests;
