//! The arrangement: lanes, and the sheets that say what each lane plays and when. The
//! song has a sheet; a section has one that every instance of it plays; an instance has
//! one of its own. Written over one another, the highest sheet with something on a lane
//! at a step is what the lane plays there.
//!
//! An [`Arrangement`] is always whole. To change one, take a [`Draft`] of it, change the
//! draft, and [`Draft::finish`] it: the only way back to an arrangement.

pub mod context;
pub mod form;
pub mod item;
pub mod laid;
pub mod lane;
pub mod param;
pub mod section;
pub mod sheet;

use crate::address::{Address, Target};
use crate::material::nodes::MAX_NODES;
use cadence_id::{InstanceId, ItemId, LaneId, NodeId, SectionId};
use cadence_music::tempo::MAX_SONG_STEPS;
use cadence_sound::param::ParamError;
use item::{ContextMode, Item, Misplaced, Phase, MAX_OFFSET};
use lane::{Lane, NotLaunched, MAX_LANE_LAUNCHES};
use param::ContextParam;
use section::{Instance, Section, Setting, Settings, SettingsRef};
use sheet::{Clash, Sheet};
use std::collections::{BTreeMap, HashSet};
use std::ops::Deref;

/// A sheet of the arrangement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SheetRef {
    Song,
    Section(SectionId),
    Instance(InstanceId),
}

impl From<SettingsRef> for SheetRef {
    /// The sheet of whatever holds the settings.
    fn from(at: SettingsRef) -> Self {
        match at {
            SettingsRef::Section(section) => Self::Section(section),
            SettingsRef::Instance(instance) => Self::Instance(instance),
        }
    }
}

/// What in an arrangement reads a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reader {
    /// An item that plays it.
    Item(ItemId),
    /// A launch slot of a lane.
    Launch(LaneId),
    /// The harmony a section or an instance sets.
    Harmony(SettingsRef),
    /// A section or an instance that has it stand in for the node `of`.
    StandIn { at: SettingsRef, of: NodeId },
}

/// Something an arrangement holds one of per identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Lane(LaneId),
    Section(SectionId),
    Instance(InstanceId),
    Item(ItemId),
}

impl From<SettingsRef> for Part {
    /// The section or the instance that holds the settings.
    fn from(at: SettingsRef) -> Self {
        match at {
            SettingsRef::Section(section) => Self::Section(section),
            SettingsRef::Instance(instance) => Self::Instance(instance),
        }
    }
}

/// Something an arrangement holds only so many of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Lanes,
    /// Sections. Each that stands some nodes in for others is checked when a project is
    /// made whole, and so is each instance with stand-ins of its own: what it reads in
    /// place of each node is worked out once, following each chain of stand-ins once,
    /// and then what it reads otherwise than the song is read again, at a cost held to
    /// [`Limit::Readings`] over them all.
    Sections,
    /// Instances, each checked as a section is where it stands nodes in of its own.
    Instances,
    /// Items, on every sheet together.
    Items,
    /// Launch slots, on every lane together.
    Launches,
    /// Launch slots on one lane.
    LaneLaunches,
    /// Readings checking the sections and instances spends, between them all. Every
    /// piece of that work is a reading, spent before it is done, and the check stops
    /// where one more would pass the limit; besides them it reads the graph and the
    /// modulations once for the whole song. A reading costs no more however large the
    /// song is, but for the logarithm of a lookup by identity: a node resolved looks up
    /// what it reads, as many as sixteen, and at what it holds of itself, never at each
    /// of its notes, hits or points; a node followed round a modulation looks at what it
    /// reads and at the curve of each modulation that moves it, as many as a song holds
    /// modulations.
    ///
    /// Every stand-in each section and instance holds is looked at first, one reading
    /// each, and refused there where it names a node the song does not hold or one of
    /// another kind, before anything is worked out from any; each node come to in a walk
    /// up from what is stood in for, marking what may read otherwise, is one. Then what
    /// each section, and each instance with stand-ins of its own, reads in place of a node
    /// is followed, one reading for each stand-in asked for, an instance's own and its
    /// section's; looked through once to tell it from what each before it reads, and
    /// again for each that looks the same at a glance; and, where it reads otherwise than
    /// every one before it, looked through once more and each change kept. Below a
    /// stand-in, each node resolved is one; above what is stood in for, each node taken
    /// up again while what it reads comes out otherwise than in the song is one. Where a
    /// modulation moves a node, what each reads in place of a node is looked through
    /// again for a stand-in in for one that a modulation's curve reads; where there is
    /// one, every node built from what any place stands in for is marked, once for the
    /// song, what it reads is looked through once more, and each node followed round from
    /// the stand-in on is one. A stand-in of the same kind, length and period as what it
    /// stands in for, and built no taller, costs what reads it nothing.
    ///
    /// As many as sixty-four sections and instances each reading every node of a graph
    /// as large as one may be otherwise than the song does.
    Readings,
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
            Self::Readings => 64 * MAX_NODES,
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
    /// A change that would leave an item no item.
    Item { item: ItemId, why: Misplaced },
    /// A launch slot to take away that the lane does not have.
    NotLaunched { lane: LaneId, node: NodeId },
    /// A parameter to let go of that a section or an instance does not hold.
    NotPinned { at: SettingsRef, address: Address },
    /// A node to have read as itself that a section or an instance does not stand in for.
    NotStoodIn { at: SettingsRef, node: NodeId },
    /// A node a section or an instance is to stand in for itself.
    StandInForItself { at: SettingsRef, node: NodeId },
    /// No such parameter, or a value it refuses.
    Param {
        param: ContextParam,
        why: ParamError,
    },
}

/// One change to an arrangement.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Adds a lane below the others.
    AddLane(Lane),
    /// Takes a lane away, with everything written for it.
    RemoveLane(LaneId),
    /// Moves a lane to a place in the order, counted from the top.
    MoveLane { lane: LaneId, to: usize },
    /// Changes one lane.
    Lane { lane: LaneId, edit: lane::Edit },
    /// Writes an item on a sheet.
    AddItem { at: SheetRef, item: Item },
    /// Takes an item off whichever sheet it is written on.
    RemoveItem(ItemId),
    /// Changes one item, on the sheet it is written on.
    Item { item: ItemId, edit: item::Edit },
    /// Adds a section.
    AddSection(Section),
    /// Takes a section away, with every instance of it.
    RemoveSection(SectionId),
    /// Changes one section.
    Section {
        section: SectionId,
        edit: section::Edit,
    },
    /// Places a section on the song.
    AddInstance(Instance),
    /// Takes an instance away. Items that read the conductor in it read it where their
    /// notes sound.
    RemoveInstance(InstanceId),
    /// Changes one instance.
    Instance {
        instance: InstanceId,
        edit: section::InstanceEdit,
    },
    /// Changes what a section or an instance sets.
    Setting { at: SettingsRef, setting: Setting },
    /// Sets a parameter to a value its specification accepts, or with `None` leaves it
    /// unset to follow what lies beneath.
    Set {
        param: ContextParam,
        value: Option<f32>,
    },
}

impl From<Clash> for Refused {
    fn from(clash: Clash) -> Self {
        Self::Clash(clash)
    }
}

/// What an arrangement or a draft of one holds, to read. Sections and instances are
/// kept in the order of their identities, so each is found by a binary search of them;
/// a lane is found by its identity through where it is among the lanes, and an item
/// through the sheet it is written on; and the instances are also kept in the order they
/// start, so the one a song step is in is found by a binary search of them.
///
/// Each of those orders and places is made from what it orders, with the contents and
/// again with each change to it, so contents that hold the same parts are equal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    lanes: Vec<Lane>,
    song: Sheet,
    sections: Vec<Section>,
    instances: Vec<Instance>,
    /// Where each lane is among the lanes, by the lane's identity: made again with each
    /// lane added, taken away or moved. No two lanes of a draft share an identity.
    lane_places: BTreeMap<LaneId, usize>,
    /// Where each instance is among the instances, in the order they start, and of
    /// those that start together in the order of their identities: made again with each
    /// instance added, taken away or changed.
    starts: Vec<usize>,
    /// The sheet each item is written on, by the item's identity: made with the
    /// contents, and changed with each item written or taken away. No identity is
    /// written on two sheets of a draft, so it is what the sheets hold.
    item_sheets: BTreeMap<ItemId, SheetRef>,
}

impl Contents {
    /// The lanes, top to bottom.
    pub fn lanes(&self) -> &[Lane] {
        &self.lanes
    }

    pub fn lane(&self, id: LaneId) -> Option<&Lane> {
        let at = *self.lane_places.get(&id)?;
        self.lanes.get(at)
    }

    /// Makes again where each lane is among the lanes.
    fn place_lanes(&mut self) {
        let places = self.lanes.iter().enumerate();
        self.lane_places = places.map(|(at, lane)| (lane.id, at)).collect();
    }

    /// Makes again the order the instances start in.
    fn order_starts(&mut self) {
        let instances = &self.instances;
        let mut starts: Vec<usize> = (0..instances.len()).collect();
        starts.sort_by_key(|&at| instances.get(at).map(|held| (held.start, held.id)));
        self.starts = starts;
    }

    /// The song's own sheet.
    pub fn song(&self) -> &Sheet {
        &self.song
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn section(&self, id: SectionId) -> Option<&Section> {
        let at = self
            .sections
            .binary_search_by_key(&id, |section| section.id);
        at.ok().map(|at| &self.sections[at])
    }

    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    pub fn instance(&self, id: InstanceId) -> Option<&Instance> {
        let at = self
            .instances
            .binary_search_by_key(&id, |instance| instance.id);
        at.ok().map(|at| &self.instances[at])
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
        let at = *self.item_sheets.get(&id)?;
        Some((at, self.sheet(at)?.get(id)?))
    }

    /// Everything in the arrangement that reads a node, with the node, once for each
    /// reading: what its items and launch slots play, the harmony its sections and
    /// instances set, and what stands in for another node. A node only stood in for is
    /// not read here.
    pub fn readers(&self) -> impl Iterator<Item = (Reader, NodeId)> + '_ {
        let played = self.items().filter_map(|(_, item)| {
            let play = item.play()?;
            Some((Reader::Item(item.id()), play.node))
        });
        let launched = self.lanes.iter().flat_map(|lane| {
            let slots = lane.launch.iter();
            slots.map(move |launch| (Reader::Launch(lane.id), launch.node))
        });
        let settings = self.settings();
        let set = settings.flat_map(|(at, settings)| settings.readers(at));
        played.chain(launched).chain(set)
    }

    /// Every node the arrangement reads, once for each reading.
    pub fn reads(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.readers().map(|(_, node)| node)
    }

    /// What each section sets, then what each instance sets, with whose it is.
    pub fn settings(&self) -> impl Iterator<Item = (SettingsRef, &Settings)> + '_ {
        let sections = self.sections.iter();
        let sections = sections.map(|held| (SettingsRef::Section(held.id), &held.settings));
        let instances = self.instances.iter();
        sections.chain(instances.map(|held| (SettingsRef::Instance(held.id), &held.settings)))
    }

    /// What one section or one instance sets.
    pub fn settings_of(&self, at: SettingsRef) -> Option<&Settings> {
        match at {
            SettingsRef::Section(id) => self.section(id).map(|section| &section.settings),
            SettingsRef::Instance(id) => self.instance(id).map(|instance| &instance.settings),
        }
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
        let mut sections = self.sections.windows(2);
        if let Some(pair) = sections.find(|pair| pair[0].id == pair[1].id) {
            return Some(Refused::Twice(Part::Section(pair[0].id)));
        }
        for section in &self.sections {
            if !names.insert(section.name.as_str()) {
                return Some(Refused::NameTaken(section.name.to_string()));
            }
            if !(1..=MAX_SONG_STEPS as u32).contains(&section.length) {
                return Some(Refused::SectionLength(section.id));
            }
        }

        let mut instances = self.instances.windows(2);
        if let Some(pair) = instances.find(|pair| pair[0].id == pair[1].id) {
            return Some(Refused::Twice(Part::Instance(pair[0].id)));
        }
        let mut spans = Vec::with_capacity(self.instances.len());
        for instance in &self.instances {
            let Some(placed) = self.place(instance) else {
                return Some(Refused::Absent(Part::Section(instance.section)));
            };
            if placed.end() > MAX_SONG_STEPS as u64 {
                return Some(Refused::PastEnd(instance.id));
            }
            spans.push((u64::from(placed.start()), placed.end(), instance.id));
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
                if self.instance(read).is_none() {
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
#[derive(Clone, Debug, PartialEq)]
pub struct Arrangement(Contents);

impl Default for Arrangement {
    /// An arrangement with nothing in it.
    fn default() -> Self {
        Self(Contents::default())
    }
}

impl Deref for Arrangement {
    type Target = Contents;

    fn deref(&self) -> &Contents {
        &self.0
    }
}

impl Arrangement {
    /// An arrangement of these parts, the sections and the instances in any order, when
    /// they are whole together.
    pub fn new(
        lanes: Vec<Lane>,
        song: Sheet,
        mut sections: Vec<Section>,
        mut instances: Vec<Instance>,
    ) -> Result<Self, Refused> {
        sections.sort_by_key(|section| section.id);
        instances.sort_by_key(|instance| instance.id);
        let mut contents = Contents {
            lanes,
            song,
            sections,
            instances,
            lane_places: BTreeMap::new(),
            starts: Vec::new(),
            item_sheets: BTreeMap::new(),
        };
        contents.place_lanes();
        contents.order_starts();
        if let Some(refused) = contents.broken() {
            return Err(refused);
        }
        let items = contents.items().map(|(at, item)| (item.id(), at));
        contents.item_sheets = items.collect();
        Ok(Self(contents))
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

impl Draft {
    /// The arrangement this draft has become, when it is whole.
    pub fn finish(self) -> Result<Arrangement, Refused> {
        match self.0.broken() {
            Some(refused) => Err(refused),
            None => Ok(Arrangement(self.0)),
        }
    }

    /// Makes one change, or refuses it and stays as it was. What it leaves need not be
    /// an arrangement: that is for [`Draft::finish`] to say.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Refused> {
        match edit {
            Edit::AddLane(lane) => {
                if self.lane(lane.id).is_some() {
                    return Err(Refused::Twice(Part::Lane(lane.id)));
                }
                self.0.lanes.push(lane);
                self.0.place_lanes();
            }
            Edit::RemoveLane(id) => {
                self.take_lane(id).ok_or(Refused::Absent(Part::Lane(id)))?;
                self.0.place_lanes();
                let mut cleared = Vec::new();
                for sheet in self.sheets_mut() {
                    cleared.extend(sheet.clear_lane(id));
                }
                self.forget_items(cleared);
            }
            Edit::MoveLane { lane, to } => {
                if to >= self.0.lanes.len() {
                    return Err(Refused::NoPosition(to));
                }
                let moved = self.take_lane(lane);
                let moved = moved.ok_or(Refused::Absent(Part::Lane(lane)))?;
                self.0.lanes.insert(to, moved);
                self.0.place_lanes();
            }
            Edit::Lane { lane, edit } => {
                let held = self
                    .lane_mut(lane)
                    .ok_or(Refused::Absent(Part::Lane(lane)))?;
                held.apply(edit)
                    .map_err(|NotLaunched(node)| Refused::NotLaunched { lane, node })?;
            }
            Edit::AddItem { at, item } => {
                let id = item.id();
                if self.0.item_sheets.contains_key(&id) {
                    return Err(Refused::Twice(Part::Item(id)));
                }
                self.sheet_mut(at)?.add(item)?;
                self.0.item_sheets.insert(id, at);
            }
            Edit::RemoveItem(id) => {
                let at = self.0.item_sheets.get(&id).copied();
                let at = at.ok_or(Refused::Absent(Part::Item(id)))?;
                self.sheet_mut(at)?.remove(id);
                self.0.item_sheets.remove(&id);
            }
            Edit::Item { item, edit } => {
                let absent = || Refused::Absent(Part::Item(item));
                let at = *self.0.item_sheets.get(&item).ok_or_else(absent)?;
                let sheet = self.sheet_mut(at)?;
                let mut changed = sheet.get(item).cloned().ok_or_else(absent)?;
                changed
                    .apply(edit)
                    .map_err(|why| Refused::Item { item, why })?;
                sheet.replace(changed)?;
            }
            Edit::AddSection(section) => {
                let id = section.id;
                let at = self.0.sections.binary_search_by_key(&id, |held| held.id);
                let at = at.err().ok_or(Refused::Twice(Part::Section(id)))?;
                self.write_items(SheetRef::Section(id), &section.sheet)?;
                self.0.sections.insert(at, section);
            }
            Edit::RemoveSection(id) => {
                let at = self.0.sections.binary_search_by_key(&id, |held| held.id);
                let at = at.map_err(|_| Refused::Absent(Part::Section(id)))?;
                let section = self.0.sections.remove(at);
                self.forget_items(section.sheet.iter().map(Item::id));
                let instances = std::mem::take(&mut self.0.instances);
                let (gone, kept) = instances.into_iter().partition(|held| held.section == id);
                self.0.instances = kept;
                self.0.order_starts();
                for instance in gone {
                    self.forget_instance(instance);
                }
            }
            Edit::Section { section, edit } => {
                let held = self.section_mut(section);
                held.ok_or(Refused::Absent(Part::Section(section)))?
                    .apply(edit);
            }
            Edit::AddInstance(instance) => {
                let id = instance.id;
                let at = self.0.instances.binary_search_by_key(&id, |held| held.id);
                let at = at.err().ok_or(Refused::Twice(Part::Instance(id)))?;
                self.write_items(SheetRef::Instance(id), &instance.sheet)?;
                self.0.instances.insert(at, instance);
                self.0.order_starts();
            }
            Edit::RemoveInstance(id) => {
                let at = self.0.instances.binary_search_by_key(&id, |held| held.id);
                let at = at.map_err(|_| Refused::Absent(Part::Instance(id)))?;
                let instance = self.0.instances.remove(at);
                self.0.order_starts();
                self.forget_instance(instance);
            }
            Edit::Instance { instance, edit } => {
                let held = self.instance_mut(instance);
                held.ok_or(Refused::Absent(Part::Instance(instance)))?
                    .apply(edit);
                self.0.order_starts();
            }
            Edit::Setting { at, setting } => {
                let settings = self.settings_of_mut(at);
                let settings = settings.ok_or(Refused::Absent(at.into()))?;
                settings.apply(setting).map_err(|why| match why {
                    section::Refused::NotPinned(address) => Refused::NotPinned { at, address },
                    section::Refused::NotStoodIn(node) => Refused::NotStoodIn { at, node },
                    section::Refused::StandInForItself(node) => {
                        Refused::StandInForItself { at, node }
                    }
                })?;
            }
            Edit::Set { param, value } => {
                self.set_param(param, value)
                    .map_err(|why| Refused::Param { param, why })?;
            }
        }
        Ok(())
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

    fn lane_mut(&mut self, id: LaneId) -> Option<&mut Lane> {
        let at = *self.0.lane_places.get(&id)?;
        self.0.lanes.get_mut(at)
    }

    /// Takes a lane out. Where the lanes are is for the caller to make again.
    fn take_lane(&mut self, id: LaneId) -> Option<Lane> {
        let at = *self.0.lane_places.get(&id)?;
        (at < self.0.lanes.len()).then(|| self.0.lanes.remove(at))
    }

    fn section_mut(&mut self, id: SectionId) -> Option<&mut Section> {
        let at = self
            .0
            .sections
            .binary_search_by_key(&id, |section| section.id);
        at.ok().map(|at| &mut self.0.sections[at])
    }

    fn instance_mut(&mut self, id: InstanceId) -> Option<&mut Instance> {
        let at = self
            .0
            .instances
            .binary_search_by_key(&id, |instance| instance.id);
        at.ok().map(|at| &mut self.0.instances[at])
    }

    /// An item to change where it lies, found through the sheet it is written on.
    fn item_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        let at = *self.0.item_sheets.get(&id)?;
        self.sheet_mut(at).ok()?.get_mut(id)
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

    /// Has the items of a sheet that comes in be found on it, unless one of them is
    /// written elsewhere already.
    fn write_items(&mut self, at: SheetRef, sheet: &Sheet) -> Result<(), Refused> {
        let mut ids = sheet.iter().map(Item::id);
        if let Some(id) = ids.find(|id| self.0.item_sheets.contains_key(id)) {
            return Err(Refused::Twice(Part::Item(id)));
        }
        let ids = sheet.iter().map(Item::id);
        self.0.item_sheets.extend(ids.map(|id| (id, at)));
        Ok(())
    }

    /// Has items that are gone be found nowhere.
    fn forget_items(&mut self, gone: impl IntoIterator<Item = ItemId>) {
        for id in gone {
            self.0.item_sheets.remove(&id);
        }
    }

    /// Takes the items of an instance that is gone with it, and has every item that read
    /// the conductor in it read it where its notes sound.
    fn forget_instance(&mut self, instance: Instance) {
        self.forget_items(instance.sheet.iter().map(Item::id));
        self.sheets_mut()
            .for_each(|sheet| sheet.forget_instance(instance.id));
    }

    /// What each section and each instance sets.
    fn settings_mut(&mut self) -> impl Iterator<Item = &mut Settings> + '_ {
        let sections = self.0.sections.iter_mut();
        let sections = sections.map(|section| &mut section.settings);
        let instances = self.0.instances.iter_mut();
        sections.chain(instances.map(|instance| &mut instance.settings))
    }

    fn settings_of_mut(&mut self, at: SettingsRef) -> Option<&mut Settings> {
        match at {
            SettingsRef::Section(id) => self.section_mut(id).map(|section| &mut section.settings),
            SettingsRef::Instance(id) => {
                let instance = self.instance_mut(id);
                instance.map(|instance| &mut instance.settings)
            }
        }
    }

    /// Has no section and no instance hold any of the targets in `gone` at a value.
    pub(crate) fn forget_pinned(&mut self, gone: &HashSet<Target>) {
        self.settings_mut()
            .for_each(|settings| settings.pins.forget(gone));
    }

    /// Has each node in `gone` read as itself wherever another stood in for it.
    pub(crate) fn forget_nodes(&mut self, gone: &HashSet<NodeId>) {
        self.settings_mut()
            .for_each(|settings| settings.stand_ins.forget(gone));
    }

    /// Reads `to` wherever the arrangement read `from`: everywhere
    /// [`Contents::reads`] tells of.
    pub(crate) fn read_instead(&mut self, from: NodeId, to: NodeId) {
        let redirect = |read: &mut NodeId| {
            if *read == from {
                *read = to;
            }
        };
        let items = self.sheets_mut().flat_map(Sheet::iter_mut);
        items.filter_map(Item::node_mut).for_each(redirect);
        let launches = self.0.lanes.iter_mut().flat_map(|lane| &mut lane.launch);
        launches.map(|launch| &mut launch.node).for_each(redirect);
        self.settings_mut()
            .for_each(|settings| settings.read_instead(from, to));
    }
}

#[cfg(test)]
mod tests;
