//! Sheets: which placement plays on a lane at a song step.
//!
//! From lowest to highest:
//!
//! 1. **Song**: the song's own placements.
//! 2. **Section**: the items of each section, laid down by each of its instances.
//! 3. **Instance**: what one instance plays differently from its section.
//!
//! On a lane, the highest sheet with something at a step plays there and the sheets
//! under it do not. A lane a sheet has nothing for shows the sheet beneath, so a placement
//! of the song runs straight through a section that does not mention its lane.
//!
//! [`Project::sheets`] is the one place that decides this. The song compiler, the live
//! compiler, playback projection and every view read what it returns.
use super::{
    Edit, Id, ItemPhase, Lane, PhaseMode, Placement, Project, Section, SectionInstance, SectionItem,
};
use std::borrow::Cow;

/// The sheet a stretch of a lane comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    /// A placement of the song.
    Song,
    /// An item of a section, the same in every instance.
    Section,
    /// An override of one instance.
    Instance,
}

/// The instance a section's item or an instance's override lies in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceAt {
    pub id: Id,
    pub section: Id,
    pub start_step: u32,
}

impl From<&SectionInstance> for InstanceAt {
    fn from(instance: &SectionInstance) -> Self {
        Self {
            id: instance.id,
            section: instance.section,
            start_step: instance.start_step,
        }
    }
}

/// Where a placement is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
    /// On the song.
    Song,
    /// In a section, for every instance of it. Seen here in one instance.
    Section(InstanceAt),
    /// In one instance, as its own.
    Instance(InstanceAt),
}

impl Home {
    /// The sheet this home is.
    pub fn sheet(&self) -> Sheet {
        match self {
            Self::Song => Sheet::Song,
            Self::Section(_) => Sheet::Section,
            Self::Instance(_) => Sheet::Instance,
        }
    }

    /// The instance a block is seen in, unless it is on the song.
    pub fn instance(&self) -> Option<InstanceAt> {
        match self {
            Self::Song => None,
            Self::Section(instance) | Self::Instance(instance) => Some(*instance),
        }
    }

    /// The song steps a block written here has to stay inside.
    pub fn span(&self, project: &Project) -> (u32, u32) {
        let whole = (0, project.arrangement_steps() as u32);
        match self.instance() {
            None => whole,
            Some(instance) => project.section(instance.section).map_or(whole, |section| {
                (
                    instance.start_step,
                    instance.start_step + section.length_steps,
                )
            }),
        }
    }
}

/// A placement on any sheet, as it lies on the song.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub lane: Id,
    /// With `start_step` a song step. A section's item is laid in the instance of `home`.
    pub placement: Placement,
    pub home: Home,
    /// The clock it reads its pattern on, as written. `placement` already reads that
    /// clock; this says which one it is.
    pub phase: ItemPhase,
    /// The offset on that clock, as written.
    pub offset_steps: i32,
}

impl Home {
    /// The clocks a placement written here can read, in the order a control steps
    /// through them. The first is the one a new placement gets.
    pub fn phases(&self) -> &'static [ItemPhase] {
        match self {
            Self::Song => &[ItemPhase::Song, ItemPhase::Restart],
            Self::Section(_) | Self::Instance(_) => {
                &[ItemPhase::Section, ItemPhase::Restart, ItemPhase::Song]
            }
        }
    }
}

impl ItemPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Section => "Section",
            Self::Restart => "Restart",
            Self::Song => "Song",
        }
    }
}

/// One stretch of a lane and the placement that plays it.
#[derive(Clone, Debug, PartialEq)]
pub struct Played<'a> {
    /// The placement as it lies on the song: its `start_step` is a song step. An item or
    /// an override is given here as the placement it makes in its instance.
    pub placement: Cow<'a, Placement>,
    /// The first song step of the placement that is heard.
    pub from: u32,
    /// The song step after the last one that is heard.
    pub until: u32,
    /// The sheet the placement is on.
    pub sheet: Sheet,
    /// The instance it lies in, unless it is a placement of the song.
    pub instance: Option<InstanceAt>,
    /// The clock an item or override was written on. The placement above already reads
    /// that clock; this says which one it is.
    pub item_phase: Option<ItemPhase>,
}

impl Played<'_> {
    /// True when this stretch covers `song_step`.
    pub fn covers(&self, song_step: u64) -> bool {
        (u64::from(self.from)..u64::from(self.until)).contains(&song_step)
    }
}

impl Project {
    /// The placement with `id` on whichever sheet holds it.
    ///
    /// A section's item lies in every instance of the section; it is given in `view` when
    /// that is one of them, otherwise in the section's first instance.
    pub fn block(&self, id: Id, view: Option<Id>) -> Option<Block> {
        for lane in &self.lanes {
            if let Some(placement) = lane.placements.iter().find(|p| p.id == id) {
                return Some(Block {
                    lane: lane.id,
                    placement: placement.clone(),
                    home: Home::Song,
                    phase: match placement.phase {
                        PhaseMode::Song => ItemPhase::Song,
                        PhaseMode::Restart => ItemPhase::Restart,
                    },
                    offset_steps: placement.offset_steps,
                });
            }
        }
        for instance in &self.instances {
            if let Some(item) = instance.overrides.iter().find(|item| item.id == id) {
                return Some(Block {
                    lane: item.lane,
                    placement: item.placed(instance.start_step),
                    home: Home::Instance(instance.into()),
                    phase: item.phase,
                    offset_steps: item.offset_steps,
                });
            }
        }
        let (section, item) = self.sections.iter().find_map(|section| {
            let item = section.items.iter().find(|item| item.id == id)?;
            Some((section, item))
        })?;
        let instances = self.instances_of(section.id);
        let instance = instances
            .iter()
            .find(|instance| Some(instance.id) == view)
            .or(instances.first())?;
        Some(Block {
            lane: item.lane,
            placement: item.placed(instance.start_step),
            home: Home::Section((*instance).into()),
            phase: item.phase,
            offset_steps: item.offset_steps,
        })
    }

    /// The edit that sets the clock `block` reads its pattern on and its offset there.
    /// `None` when the block's home has no such clock.
    pub fn put_block_clock(
        &self,
        block: &Block,
        phase: ItemPhase,
        offset_steps: i32,
    ) -> Option<Edit> {
        if !block.home.phases().contains(&phase) {
            return None;
        }
        let id = block.placement.id;
        let set = |items: &mut Vec<SectionItem>| {
            let item = items.iter_mut().find(|item| item.id == id)?;
            item.phase = phase;
            item.offset_steps = offset_steps;
            Some(())
        };
        match block.home {
            Home::Song => Some(Edit::PutPlacement {
                lane: block.lane,
                placement: Placement {
                    phase: if phase == ItemPhase::Restart {
                        PhaseMode::Restart
                    } else {
                        PhaseMode::Song
                    },
                    offset_steps,
                    ..block.placement.clone()
                },
            }),
            Home::Section(at) => {
                let mut section = self.section(at.section)?.clone();
                set(&mut section.items)?;
                Some(Edit::PutSection { section })
            }
            Home::Instance(at) => {
                let mut instance = self.instances.iter().find(|i| i.id == at.id)?.clone();
                set(&mut instance.overrides)?;
                Some(Edit::PutInstance { instance })
            }
        }
    }

    /// The edit that writes `placement`, given as it lies on the song, to `home` on
    /// `lane`: replacing the placement with its ID there, or adding it.
    pub fn put_block(&self, home: Home, lane: Id, placement: Placement) -> Option<Edit> {
        let rewrite = |items: &mut Vec<SectionItem>, start: u32| match items
            .iter_mut()
            .find(|item| item.id == placement.id)
        {
            Some(item) => *item = item.rewritten(lane, &placement, start),
            None => items.push(SectionItem::from_placed(lane, &placement, start)),
        };
        match home {
            Home::Song => Some(Edit::PutPlacement { lane, placement }),
            Home::Section(at) => {
                let mut section = self.section(at.section)?.clone();
                rewrite(&mut section.items, at.start_step);
                Some(Edit::PutSection { section })
            }
            Home::Instance(at) => {
                let mut instance = self.instances.iter().find(|i| i.id == at.id)?.clone();
                rewrite(&mut instance.overrides, at.start_step);
                Some(Edit::PutInstance { instance })
            }
        }
    }
}

/// What every lane of a song plays, sheet over sheet.
#[derive(Clone, Debug, Default)]
pub struct Sheets<'a> {
    lanes: Vec<(Id, Vec<Played<'a>>)>,
}

impl<'a> Sheets<'a> {
    /// What `lane` plays, in song order.
    pub fn lane(&self, lane: Id) -> &[Played<'a>] {
        self.lanes
            .iter()
            .find(|(id, _)| *id == lane)
            .map_or(&[], |(_, played)| played.as_slice())
    }

    /// What `lane` plays at `song_step`, if anything.
    pub fn at(&self, lane: Id, song_step: u64) -> Option<&Played<'a>> {
        let played = self.lane(lane);
        let index = played.partition_point(|p| u64::from(p.until) <= song_step);
        played.get(index).filter(|p| p.covers(song_step))
    }
}

/// The parts of `from..until` that none of the sorted, disjoint `covered` spans lies over.
fn showing_through(from: u32, until: u32, covered: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut shown = Vec::new();
    let mut from = from;
    for &(cover_from, cover_until) in covered {
        if cover_until <= from {
            continue;
        }
        if cover_from >= until {
            break;
        }
        if cover_from > from {
            shown.push((from, cover_from));
        }
        from = from.max(cover_until);
    }
    if from < until {
        shown.push((from, until));
    }
    shown
}

impl Project {
    /// What every lane plays once the sheets lie over one another.
    pub fn sheets(&self) -> Sheets<'_> {
        Sheets {
            lanes: self
                .lanes
                .iter()
                .map(|lane| (lane.id, self.played(lane)))
                .collect(),
        }
    }

    /// What one lane plays, in song order.
    fn played<'a>(&'a self, lane: &'a Lane) -> Vec<Played<'a>> {
        // One sheet's items on this lane, as the placements they make in their instances.
        let laid = |sheet: Sheet,
                    items_of: &dyn Fn(&'a SectionInstance, &'a Section) -> &'a [SectionItem]|
         -> Vec<Played<'a>> {
            let mut laid: Vec<Played<'a>> = self
                .placed_sections()
                .flat_map(|(instance, section)| {
                    items_of(instance, section)
                        .iter()
                        .filter(|item| item.lane == lane.id)
                        .map(move |item| {
                            let placement = item.placed(instance.start_step);
                            Played {
                                from: placement.start_step,
                                until: placement.start_step + placement.length_steps,
                                placement: Cow::Owned(placement),
                                sheet,
                                instance: Some(InstanceAt::from(instance)),
                                item_phase: Some(item.phase),
                            }
                        })
                })
                .collect();
            laid.sort_by_key(|p| p.from);
            laid
        };
        // Each sheet shows only where the sheets above it have nothing.
        let mut played = laid(Sheet::Instance, &|instance, _| &instance.overrides);
        let mut covered: Vec<(u32, u32)> = played.iter().map(|p| (p.from, p.until)).collect();

        for item in laid(Sheet::Section, &|_, section| &section.items) {
            for (from, until) in showing_through(item.from, item.until, &covered) {
                played.push(Played {
                    from,
                    until,
                    ..item.clone()
                });
            }
        }
        covered = played.iter().map(|p| (p.from, p.until)).collect();
        covered.sort_unstable();

        for placement in &lane.placements {
            let end = placement.start_step + placement.length_steps;
            for (from, until) in showing_through(placement.start_step, end, &covered) {
                played.push(Played {
                    placement: Cow::Borrowed(placement),
                    from,
                    until,
                    sheet: Sheet::Song,
                    instance: None,
                    item_phase: None,
                });
            }
        }
        played.sort_by_key(|p| p.from);
        played
    }
}
