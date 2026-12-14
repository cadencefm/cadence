//! Sheets: which item (placed node or explicit silence) occupies a lane at a song step.
//!
//! From lowest to highest:
//!
//! 1. **Song**: the song's own placements.
//! 2. **Section instances** in ascending `start_step` order, with **Instance** overrides
//!    layered over **Section** items within each instance.
//!
//! On a lane, a later section instance wins over an earlier instance across overlaps (such
//! as a later instance's negative pickup meeting an earlier instance's tail or silence
//! override), while within a single instance its `Instance` overrides beat its `Section`
//! items, and all section/instance items beat the `Song` sheet beneath them.
//! Both `Item::Play` and `Item::Silence` cover lower layers, and all spans clip cleanly to
//! `[0, song_steps)`.
//!
//! [`Project::sheets`] is the one place that decides this. The song compiler, the live
//! compiler, playback projection and every view read what it returns.
use super::{Edit, Id, Item, Lane, Placement, Project, Section, SectionInstance};
use crate::material::PhaseMode;
#[cfg(test)]
use cadence_music::event::NoteGate;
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

/// Where an item is written.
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

    /// The song steps a block written here can move across (`(0, song_steps)`).
    /// Section and instance items may extend into pickup or tail territory beyond their
    /// section's nominal span.
    pub fn span(&self, project: &Project) -> (u32, u32) {
        (0, project.arrangement_steps() as u32)
    }

    /// The clocks a placement written here can read, in the order a control steps
    /// through them. The first is the one a new placement gets.
    pub fn phases(&self) -> &'static [PhaseMode] {
        match self {
            Self::Song => &[PhaseMode::Song, PhaseMode::Restart],
            Self::Section(_) | Self::Instance(_) => {
                &[PhaseMode::Section, PhaseMode::Restart, PhaseMode::Song]
            }
        }
    }
}

/// What a block on any sheet carries, laid on the song.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Play {
        /// With `start_step` in song steps (possibly negative for clipped pickups).
        /// A section's item is laid in the instance of `home`.
        placement: Placement,
        /// The clock it reads its node on, as written. `placement` already reads that
        /// clock; this says which one it is.
        phase: PhaseMode,
        /// The offset on that clock, as written.
        offset_steps: i32,
    },
    Silence {
        id: Id,
        /// Start step in song steps (possibly negative for clipped pickups).
        start_step: i32,
        length_steps: u32,
    },
}

/// An item on any sheet, as it lies on the song.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub lane: Id,
    pub kind: BlockKind,
    pub home: Home,
}

impl Block {
    pub fn id(&self) -> Id {
        match &self.kind {
            BlockKind::Play { placement, .. } => placement.id,
            BlockKind::Silence { id, .. } => *id,
        }
    }

    pub fn start_step(&self) -> i32 {
        match &self.kind {
            BlockKind::Play { placement, .. } => placement.start_step,
            BlockKind::Silence { start_step, .. } => *start_step,
        }
    }

    pub fn length_steps(&self) -> u32 {
        match &self.kind {
            BlockKind::Play { placement, .. } => placement.length_steps,
            BlockKind::Silence { length_steps, .. } => *length_steps,
        }
    }

    pub fn as_play(&self) -> Option<&Placement> {
        match &self.kind {
            BlockKind::Play { placement, .. } => Some(placement),
            BlockKind::Silence { .. } => None,
        }
    }

    pub fn phase(&self) -> Option<PhaseMode> {
        match &self.kind {
            BlockKind::Play { phase, .. } => Some(*phase),
            BlockKind::Silence { .. } => None,
        }
    }

    pub fn offset_steps(&self) -> Option<i32> {
        match &self.kind {
            BlockKind::Play { offset_steps, .. } => Some(*offset_steps),
            BlockKind::Silence { .. } => None,
        }
    }

    pub fn is_silence(&self) -> bool {
        matches!(self.kind, BlockKind::Silence { .. })
    }
}

/// What one stretch of a lane carries: either a sounding placement or explicit silence.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayedKind<'a> {
    /// The placement as it lies on the song: its `start_step` is in song steps (possibly
    /// negative when a pickup is clipped at song step `0`). An item or override is given
    /// here as the placement it makes in its instance.
    Play(Cow<'a, Placement>),
    /// Explicit silence covering lower sheets on this lane.
    Silence {
        id: Id,
        /// Start step in song steps (possibly negative when clipped at song step `0`).
        start_step: i32,
        length_steps: u32,
    },
}

/// One stretch of a lane and the item that occupies it.
#[derive(Clone, Debug, PartialEq)]
pub struct Played<'a> {
    pub kind: PlayedKind<'a>,
    /// The first song step of the stretch inside `[0, song_steps)`.
    pub from: u32,
    /// The song step after the last one inside `[0, song_steps)`.
    pub until: u32,
    /// The sheet the item is on.
    pub sheet: Sheet,
    /// The instance it lies in, unless it is a placement of the song.
    pub instance: Option<InstanceAt>,
    /// The clock a section or instance `Play` item was written on. `None` for Song
    /// placements or explicit silence.
    pub item_phase: Option<PhaseMode>,
}

impl Played<'_> {
    /// True when this stretch covers `song_step`.
    pub fn covers(&self, song_step: u64) -> bool {
        (u64::from(self.from)..u64::from(self.until)).contains(&song_step)
    }

    pub fn id(&self) -> Id {
        match &self.kind {
            PlayedKind::Play(p) => p.id,
            PlayedKind::Silence { id, .. } => *id,
        }
    }

    pub fn as_play(&self) -> Option<&Placement> {
        match &self.kind {
            PlayedKind::Play(p) => Some(p.as_ref()),
            PlayedKind::Silence { .. } => None,
        }
    }

    pub fn is_silence(&self) -> bool {
        matches!(self.kind, PlayedKind::Silence { .. })
    }
}

fn block_from_item(item: &Item, instance: &SectionInstance, home: Home) -> Block {
    let kind = match item {
        Item::Play { placement, .. } => BlockKind::Play {
            placement: item
                .placed(instance.start_step)
                .expect("Item::Play always yields a Placement"),
            phase: placement.phase,
            offset_steps: placement.offset_steps,
        },
        Item::Silence {
            id,
            start_step,
            length_steps,
            ..
        } => BlockKind::Silence {
            id: *id,
            start_step: instance.start_step as i32 + *start_step,
            length_steps: *length_steps,
        },
    };
    Block {
        lane: item.lane(),
        kind,
        home,
    }
}

impl Project {
    /// The block (placement or explicit silence) with `id` on whichever sheet holds it.
    ///
    /// A section's item lies in every instance of the section; it is given in `view` when
    /// that is one of them, otherwise in the section's first instance.
    pub fn block(&self, id: Id, view: Option<Id>) -> Option<Block> {
        for lane in &self.lanes {
            if let Some(placement) = lane.placements.iter().find(|p| p.id == id) {
                return Some(Block {
                    lane: lane.id,
                    kind: BlockKind::Play {
                        placement: placement.clone(),
                        phase: placement.phase,
                        offset_steps: placement.offset_steps,
                    },
                    home: Home::Song,
                });
            }
        }
        for instance in &self.instances {
            if let Some(item) = instance.overrides.iter().find(|item| item.id() == id) {
                return Some(block_from_item(
                    item,
                    instance,
                    Home::Instance(instance.into()),
                ));
            }
        }
        let (section, item) = self.sections.iter().find_map(|section| {
            let item = section.items.iter().find(|item| item.id() == id)?;
            Some((section, item))
        })?;
        let instances = self.instances_of(section.id);
        let instance = instances
            .iter()
            .find(|instance| Some(instance.id) == view)
            .or(instances.first())?;
        Some(block_from_item(
            item,
            instance,
            Home::Section((*instance).into()),
        ))
    }

    /// The edit that sets the clock `block` reads its node on and its offset there.
    /// `None` when the block is silence or its home has no such clock.
    pub fn put_block_clock(
        &self,
        block: &Block,
        phase: PhaseMode,
        offset_steps: i32,
    ) -> Option<Edit> {
        if !block.home.phases().contains(&phase) {
            return None;
        }
        let placement = block.as_play()?;
        let id = placement.id;
        let set = |items: &mut Vec<Item>| {
            let item = items.iter_mut().find(|item| item.id() == id)?;
            let target = item.as_play_mut()?;
            target.phase = phase;
            target.offset_steps = offset_steps;
            Some(())
        };
        match block.home {
            Home::Song => Some(Edit::PutPlacement {
                lane: block.lane,
                placement: Placement {
                    phase,
                    offset_steps,
                    ..placement.clone()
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
    /// `lane`: replacing the item with its ID there, or adding it.
    pub fn put_block(&self, home: Home, lane: Id, placement: Placement) -> Option<Edit> {
        let rewrite = |items: &mut Vec<Item>, start: u32| match items
            .iter_mut()
            .find(|item| item.id() == placement.id)
        {
            Some(item) => *item = item.rewritten(lane, &placement, start),
            None => items.push(Item::from_placed(lane, &placement, start)),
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

    /// The edit that writes an explicit silence block (given in song steps) to a section
    /// or instance `home` on `lane`: replacing the item with `id` there, or adding it.
    /// Returns `None` for `Home::Song` (silence on the base sheet removes song placements).
    pub fn put_silence(
        &self,
        home: Home,
        id: Id,
        lane: Id,
        start_step: i32,
        length_steps: u32,
    ) -> Option<Edit> {
        let write = |items: &mut Vec<Item>, origin: u32| {
            let item = Item::Silence {
                id,
                lane,
                start_step: start_step - origin as i32,
                length_steps,
            };
            match items.iter_mut().find(|existing| existing.id() == id) {
                Some(slot) => *slot = item,
                None => items.push(item),
            }
        };
        match home {
            Home::Song => None,
            Home::Section(at) => {
                let mut section = self.section(at.section)?.clone();
                write(&mut section.items, at.start_step);
                Some(Edit::PutSection { section })
            }
            Home::Instance(at) => {
                let mut instance = self.instances.iter().find(|i| i.id == at.id)?.clone();
                write(&mut instance.overrides, at.start_step);
                Some(Edit::PutInstance { instance })
            }
        }
    }
}

/// What every lane of a song plays or silences, sheet over sheet.
#[derive(Clone, Debug, Default)]
pub struct Sheets<'a> {
    lanes: Vec<(Id, Vec<Played<'a>>)>,
}

impl<'a> Sheets<'a> {
    /// What `lane` plays or silences, in song order.
    pub fn lane(&self, lane: Id) -> &[Played<'a>] {
        self.lanes
            .iter()
            .find(|(id, _)| *id == lane)
            .map_or(&[], |(_, played)| played.as_slice())
    }

    /// What `lane` plays or silences at `song_step`, if anything.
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

/// Insert `(from, until)` into sorted, disjoint `covered` spans, merging any overlaps or
/// touching edges so `showing_through` always sees canonical sorted disjoint intervals.
fn add_covered(covered: &mut Vec<(u32, u32)>, from: u32, until: u32) {
    if from >= until {
        return;
    }
    covered.push((from, until));
    covered.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(covered.len());
    for (a, b) in covered.drain(..) {
        if let Some(last) = merged.last_mut().filter(|last| a <= last.1) {
            last.1 = last.1.max(b);
        } else {
            merged.push((a, b));
        }
    }
    *covered = merged;
}

enum LaneSheetEntry<'a> {
    SectionItem {
        sheet: Sheet,
        instance: &'a SectionInstance,
        item: &'a Item,
        abs_start: i32,
    },
    SongPlacement(&'a Placement),
}

impl Project {
    /// What every lane plays or silences once the sheets lie over one another.
    pub fn sheets(&self) -> Sheets<'_> {
        Sheets {
            lanes: self
                .lanes
                .iter()
                .map(|lane| (lane.id, self.played(lane)))
                .collect(),
        }
    }

    /// Every sheet entry for `lane` in exact descending sheet precedence:
    /// later instance (`Instance > Section`) > earlier instance (`Instance > Section`) > `Song`.
    fn lane_sheet_layers<'a>(&'a self, lane: &'a Lane) -> Vec<LaneSheetEntry<'a>> {
        let mut instances_desc: Vec<(&SectionInstance, &Section)> =
            self.placed_sections().collect();
        instances_desc.sort_by_key(|(inst, _)| std::cmp::Reverse(inst.start_step));

        let mut layers = Vec::new();
        for (instance, section) in instances_desc {
            for (sheet, items) in [
                (Sheet::Instance, &instance.overrides),
                (Sheet::Section, &section.items),
            ] {
                for item in items.iter().filter(|item| item.lane() == lane.id) {
                    layers.push(LaneSheetEntry::SectionItem {
                        sheet,
                        instance,
                        item,
                        abs_start: instance.start_step as i32 + item.start_step(),
                    });
                }
            }
        }
        for placement in &lane.placements {
            layers.push(LaneSheetEntry::SongPlacement(placement));
        }
        layers
    }

    /// What one lane plays or silences, in song order.
    fn played<'a>(&'a self, lane: &'a Lane) -> Vec<Played<'a>> {
        let song_steps = self.arrangement_steps() as i64;
        let clip = |abs_start: i32, length: u32| -> Option<(u32, u32)> {
            let raw_from = i64::from(abs_start);
            let raw_until = raw_from + i64::from(length);
            let from = raw_from.max(0);
            let until = raw_until.min(song_steps);
            (from < until).then_some((from as u32, until as u32))
        };

        let mut played: Vec<Played<'a>> = Vec::new();
        let mut covered: Vec<(u32, u32)> = Vec::new();

        for entry in self.lane_sheet_layers(lane) {
            match entry {
                LaneSheetEntry::SectionItem {
                    sheet,
                    instance,
                    item,
                    abs_start,
                } => {
                    let Some((raw_from, raw_until)) = clip(abs_start, item.length_steps()) else {
                        continue;
                    };
                    let visible = showing_through(raw_from, raw_until, &covered);
                    if visible.is_empty() {
                        continue;
                    }
                    let inst_at = InstanceAt::from(instance);
                    let (kind, item_phase) = match item {
                        Item::Play { placement, .. } => (
                            PlayedKind::Play(Cow::Owned(
                                item.placed(instance.start_step)
                                    .expect("Item::Play always yields a Placement"),
                            )),
                            Some(placement.phase),
                        ),
                        Item::Silence {
                            id, length_steps, ..
                        } => (
                            PlayedKind::Silence {
                                id: *id,
                                start_step: abs_start,
                                length_steps: *length_steps,
                            },
                            None,
                        ),
                    };
                    for (from, until) in visible {
                        played.push(Played {
                            kind: kind.clone(),
                            from,
                            until,
                            sheet,
                            instance: Some(inst_at),
                            item_phase,
                        });
                        add_covered(&mut covered, from, until);
                    }
                }
                LaneSheetEntry::SongPlacement(placement) => {
                    let Some((raw_from, raw_until)) =
                        clip(placement.start_step, placement.length_steps)
                    else {
                        continue;
                    };
                    for (from, until) in showing_through(raw_from, raw_until, &covered) {
                        played.push(Played {
                            kind: PlayedKind::Play(Cow::Borrowed(placement)),
                            from,
                            until,
                            sheet: Sheet::Song,
                            instance: None,
                            item_phase: None,
                        });
                    }
                }
            }
        }
        played.sort_by_key(|p| p.from);
        played
    }

    /// Return the placed block directly occluded beneath explicit silence `(silence_id, silence_instance)`
    /// on `lane` at `song_step`, following exact sheet precedence (`descending-start Instance > Section > Song`)
    /// within `[0, arrangement_steps)`. Returns `None` if no lower sheet covers `song_step` or if another
    /// silence lies immediately below.
    pub fn occluded_placement_under_silence(
        &self,
        lane: &Lane,
        silence_id: Id,
        silence_instance: Option<InstanceAt>,
        song_step: u32,
    ) -> Option<Block> {
        let song_steps = self.arrangement_steps() as i64;
        let step_i64 = i64::from(song_step);
        if step_i64 < 0 || step_i64 >= song_steps {
            return None;
        }
        let covers = |abs_start: i32, length: u32| -> bool {
            let from = i64::from(abs_start).max(0);
            let until = (i64::from(abs_start) + i64::from(length)).min(song_steps);
            (from..until).contains(&step_i64)
        };

        let mut passed_silence = false;
        for entry in self.lane_sheet_layers(lane) {
            match entry {
                LaneSheetEntry::SectionItem {
                    sheet,
                    instance,
                    item,
                    abs_start,
                } => {
                    if !covers(abs_start, item.length_steps()) {
                        continue;
                    }
                    let inst_at = InstanceAt::from(instance);
                    if !passed_silence {
                        if item.id() == silence_id && Some(inst_at) == silence_instance {
                            passed_silence = true;
                        }
                        continue;
                    }
                    let home = match sheet {
                        Sheet::Instance => Home::Instance(inst_at),
                        Sheet::Section => Home::Section(inst_at),
                        Sheet::Song => Home::Song,
                    };
                    return item
                        .as_play()
                        .map(|_| block_from_item(item, instance, home));
                }
                LaneSheetEntry::SongPlacement(placement) => {
                    if !passed_silence {
                        return None;
                    }
                    if covers(placement.start_step, placement.length_steps) {
                        return self.block(placement.id, None);
                    }
                }
            }
        }
        None
    }
}

impl Item {
    /// The placement this item makes in an instance that starts at `instance_start`,
    /// or `None` when this item is explicit silence. Preserves `context` and `voice`.
    pub fn placed(&self, instance_start: u32) -> Option<Placement> {
        let Self::Play { placement, .. } = self else {
            return None;
        };
        let origin = instance_start as i32;
        let (phase, offset_steps) = match placement.phase {
            // The section's clock is the song's clock counted from the instance's first
            // step, so the placement keeps its place against the section when it is moved.
            PhaseMode::Section => (PhaseMode::Song, placement.offset_steps - origin),
            PhaseMode::Restart => (PhaseMode::Restart, placement.offset_steps),
            PhaseMode::Song => (PhaseMode::Song, placement.offset_steps),
        };
        Some(Placement {
            id: placement.id,
            node: placement.node,
            start_step: origin + placement.start_step,
            length_steps: placement.length_steps,
            phase,
            offset_steps,
            context: placement.context,
            voice: placement.voice,
            exceptions: placement.exceptions.clone(),
        })
    }

    /// The `Play` item that plays, in an instance starting at `instance_start`, what
    /// `placement` plays on the song there. Preserves `context` and `voice`.
    pub fn from_placed(lane: Id, placement: &Placement, instance_start: u32) -> Self {
        let origin = instance_start as i32;
        let start_step = placement.start_step - origin;
        let (phase, offset_steps) = match placement.phase {
            // The song's clock at the instance's first step, carried in the offset.
            PhaseMode::Song => (PhaseMode::Section, placement.offset_steps + origin),
            PhaseMode::Section => (PhaseMode::Section, placement.offset_steps),
            PhaseMode::Restart => (PhaseMode::Restart, placement.offset_steps),
        };
        Self::Play {
            lane,
            placement: Placement {
                id: placement.id,
                node: placement.node,
                start_step,
                length_steps: placement.length_steps,
                phase,
                offset_steps,
                context: placement.context,
                voice: placement.voice,
                exceptions: placement.exceptions.clone(),
            },
        }
    }

    /// This item changed to be what `placement` is on the song, in an instance starting at
    /// `instance_start`. An item on the song's own clock stays on it.
    pub fn rewritten(&self, lane: Id, placement: &Placement, instance_start: u32) -> Self {
        let mut item = Self::from_placed(lane, placement, instance_start);
        if let (
            Self::Play {
                placement: prev, ..
            },
            Self::Play {
                placement: next, ..
            },
        ) = (self, &mut item)
        {
            if prev.phase == PhaseMode::Song && placement.phase == PhaseMode::Song {
                next.phase = PhaseMode::Song;
                next.offset_steps = placement.offset_steps;
            }
        }
        item
    }
}

impl Placement {
    pub fn pattern_time(&self, song_step: i64) -> i64 {
        let base = match self.phase {
            PhaseMode::Song | PhaseMode::Section => song_step,
            PhaseMode::Restart => song_step - i64::from(self.start_step),
        };
        base + i64::from(self.offset_steps)
    }

    pub fn end_step(&self) -> Option<i32> {
        i32::try_from(self.length_steps)
            .ok()
            .and_then(|len| self.start_step.checked_add(len))
    }

    /// The sub-span of this placement starting `skip` steps in, `length` steps long,
    /// sounding identically to the corresponding portion of the original placement.
    pub fn trimmed(&self, skip: u32, length: u32) -> Placement {
        let mut trimmed = self.clone();
        trimmed.start_step += skip as i32;
        trimmed.length_steps = length;
        if trimmed.phase == PhaseMode::Restart {
            trimmed.offset_steps += skip as i32;
        }
        trimmed.exceptions = self
            .exceptions
            .iter()
            .filter(|o| (skip..skip + length).contains(&o.step))
            .map(|o| {
                let step = o.step - skip;
                StepChange {
                    step,
                    events: o
                        .events
                        .iter()
                        .cloned()
                        .map(|mut ev| {
                            ev.step = step;
                            ev
                        })
                        .collect(),
                }
            })
            .collect();
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{ContextMode, Node, NodeBody, VoiceSlots};
    use cadence_music::event::NoteEvent;
    use cadence_music::event::Velocity;
    use cadence_sound::mixer::Rack;
    use cadence_sound::rack::RackPatch;

    fn two_section_project() -> Project {
        let mut p = Project::empty();
        p.bars = cadence_music::tempo::BarCount::new(12).unwrap(); // 192 steps: Verse at 0..128, Chorus at 128..192
        p.racks
            .push(Rack::voice(10, "Lead", RackPatch::default_synth()));
        for (id, degree) in [(1, 1), (2, 3), (3, 5), (4, 7)] {
            p.nodes.push(Node::named(
                id,
                format!("Node {id}"),
                NodeBody::Notes {
                    length_steps: 1,
                    events: vec![NoteEvent::degree(0, degree)
                        .with_velocity(Velocity::new(0.8).unwrap())
                        .with_gate(NoteGate::new(0.5).unwrap())],
                },
            ));
        }
        p.lanes.push(Lane::new(20, "Lead", 10));
        p.sections = vec![
            Section::new(30, "Verse", 128),
            Section::new(31, "Chorus", 64),
        ];
        p.instances = vec![
            SectionInstance::new(40, 30, 0),
            SectionInstance::new(41, 31, 128),
        ];
        p
    }

    fn play_item(id: Id, node: Id, start_step: i32, length_steps: u32) -> Item {
        Item::Play {
            lane: 20,
            placement: Placement::in_section(id, node, start_step, length_steps),
        }
    }

    fn silence_item(id: Id, start_step: i32, length_steps: u32) -> Item {
        Item::Silence {
            id,
            lane: 20,
            start_step,
            length_steps,
        }
    }

    #[test]
    fn later_instance_pickup_beats_earlier_instance_override() {
        let mut p = two_section_project();
        // Earlier instance (Verse, 0..128) has an instance-level Silence override across its full span.
        p.sections[0].items.push(play_item(50, 1, 0, 128));
        p.instances[0].overrides.push(silence_item(51, 0, 128));
        // Later instance (Chorus, 128..192) has a -4s Section Play pickup (song steps 124..192).
        p.sections[1].items.push(play_item(52, 2, -4, 68));
        p.validate().unwrap();

        let sheets = p.sheets();
        let spans: Vec<_> = sheets
            .lane(20)
            .iter()
            .map(|pl| {
                (
                    pl.from,
                    pl.until,
                    pl.id(),
                    pl.sheet,
                    pl.is_silence(),
                    pl.instance.map(|i| i.id),
                )
            })
            .collect();
        assert_eq!(
            spans,
            [
                (0, 124, 51, Sheet::Instance, true, Some(40)),
                (124, 192, 52, Sheet::Section, false, Some(41)),
            ]
        );

        // Symmetric check: later instance's -4s Section Silence pickup also beats an earlier
        // instance's Instance Play override.
        let mut p_sil = two_section_project();
        p_sil.instances[0].overrides.push(play_item(60, 1, 0, 128));
        p_sil.sections[1].items.push(silence_item(61, -4, 16));
        p_sil.validate().unwrap();

        let spans_sil: Vec<_> = p_sil
            .sheets()
            .lane(20)
            .iter()
            .map(|pl| {
                (
                    pl.from,
                    pl.until,
                    pl.id(),
                    pl.sheet,
                    pl.is_silence(),
                    pl.instance.map(|i| i.id),
                )
            })
            .collect();
        assert_eq!(
            spans_sil,
            [
                (0, 124, 60, Sheet::Instance, false, Some(40)),
                (124, 140, 61, Sheet::Section, true, Some(41)),
            ]
        );
    }

    #[test]
    fn instance_override_beats_section_item_within_same_instance() {
        let mut p = two_section_project();
        // Song placement runs across the full arrangement beneath sections.
        p.lanes[0].placements.push(Placement::new(70, 4, 0, 192));
        // Verse plays on Section sheet across 0..128, with both Play and Silence Instance overrides.
        p.sections[0].items.push(play_item(71, 1, 0, 128));
        p.instances[0].overrides.push(play_item(72, 2, 16, 16));
        p.instances[0].overrides.push(silence_item(73, 48, 16));
        p.validate().unwrap();

        let spans: Vec<_> = p
            .sheets()
            .lane(20)
            .iter()
            .map(|pl| {
                (
                    pl.from,
                    pl.until,
                    pl.id(),
                    pl.sheet,
                    pl.is_silence(),
                    pl.instance.map(|i| i.id),
                )
            })
            .collect();
        assert_eq!(
            spans,
            [
                (0, 16, 71, Sheet::Section, false, Some(40)),
                (16, 32, 72, Sheet::Instance, false, Some(40)),
                (32, 48, 71, Sheet::Section, false, Some(40)),
                (48, 64, 73, Sheet::Instance, true, Some(40)),
                (64, 128, 71, Sheet::Section, false, Some(40)),
                (128, 192, 70, Sheet::Song, false, None),
            ]
        );
    }

    #[test]
    fn earlier_instance_overhang_tail_yields_to_later_instance_section_and_override() {
        let mut p = two_section_project();
        // Verse has a Section item overhanging 16 steps into Chorus (112..144).
        p.sections[0].items.push(play_item(80, 1, 112, 32));
        // Chorus has a Section Play at 0..8 (128..136) and an Instance Silence override at 8..12 (136..140).
        p.sections[1].items.push(play_item(81, 2, 0, 8));
        p.instances[1].overrides.push(silence_item(82, 8, 4));
        p.validate().unwrap();

        let spans: Vec<_> = p
            .sheets()
            .lane(20)
            .iter()
            .map(|pl| {
                (
                    pl.from,
                    pl.until,
                    pl.id(),
                    pl.sheet,
                    pl.is_silence(),
                    pl.instance.map(|i| i.id),
                )
            })
            .collect();
        assert_eq!(
            spans,
            [
                (112, 128, 80, Sheet::Section, false, Some(40)),
                (128, 136, 81, Sheet::Section, false, Some(41)),
                (136, 140, 82, Sheet::Instance, true, Some(41)),
                (140, 144, 80, Sheet::Section, false, Some(40)),
            ]
        );
    }

    #[test]
    fn sheets_and_block_helpers_preserve_context_and_voice_slots() {
        let mut p = two_section_project();
        let mut place = Placement::in_section(90, 2, -4, 36);
        place.context = ContextMode::Own;
        place.voice = VoiceSlots {
            transpose: Some(-12),
            dynamics: Some(0.75),
            feel: Some(0.15),
        };
        p.sections[1].items.push(Item::Play {
            lane: 20,
            placement: place.clone(),
        });
        p.validate().unwrap();

        let block = p.block(90, Some(41)).unwrap();
        let laid = block.as_play().unwrap();
        assert_eq!(laid.start_step, 124);
        assert_eq!(laid.context, ContextMode::Own);
        assert_eq!(laid.voice, place.voice);

        let sheets = p.sheets();
        let at_pickup = sheets.at(20, 124).unwrap().as_play().unwrap();
        assert_eq!(at_pickup.context, ContextMode::Own);
        assert_eq!(at_pickup.voice, place.voice);

        let mut moved = laid.clone();
        moved.start_step = 120;
        let edit = p.put_block(block.home, 20, moved).unwrap();
        p.apply_transaction(&[edit]).unwrap();
        let updated = p.block(90, Some(41)).unwrap();
        assert_eq!(updated.as_play().unwrap().start_step, 120);
        assert_eq!(updated.as_play().unwrap().context, ContextMode::Own);
        assert_eq!(updated.as_play().unwrap().voice, place.voice);
    }

    #[test]
    fn repeated_section_silence_resolves_each_instance_occluded_placement_independently() {
        let mut p = Project::empty();
        p.bars = cadence_music::tempo::BarCount::new(4).unwrap(); // 64 steps
        p.racks
            .push(Rack::voice(10, "Lead", RackPatch::default_synth()));
        p.nodes.push(Node::named(
            1,
            "NoteA",
            NodeBody::Notes {
                length_steps: 1,
                events: vec![NoteEvent::degree(0, 1)],
            },
        ));
        p.nodes.push(Node::named(
            2,
            "NoteB",
            NodeBody::Notes {
                length_steps: 1,
                events: vec![NoteEvent::degree(0, 5)],
            },
        ));
        let mut lane = Lane::new(20, "Lead", 10);
        // Two distinct song placements under the two visits of Section 30:
        lane.placements.push(Placement::new(101, 1, 0, 32)); // under Visit 1 (steps 0..32)
        lane.placements.push(Placement::new(102, 2, 32, 32)); // under Visit 2 (steps 32..64)
        p.lanes.push(lane);

        // One Section (30) containing ONE shared Item::Silence (id = 500) at local 0..16,
        // instantiated TWICE at start 0 (inst 40) and start 32 (inst 41).
        let mut sec = Section::new(30, "Hook", 32);
        sec.items.push(Item::Silence {
            id: 500,
            lane: 20,
            start_step: 0,
            length_steps: 16,
        });
        p.sections.push(sec);
        p.instances.push(SectionInstance::new(40, 30, 0));
        p.instances.push(SectionInstance::new(41, 30, 32));
        p.validate().unwrap();

        let sheets = p.sheets();
        let at_v1 = sheets.at(20, 4).unwrap();
        let at_v2 = sheets.at(20, 36).unwrap();
        assert!(at_v1.is_silence() && at_v2.is_silence());
        assert_eq!(at_v1.id(), 500);
        assert_eq!(at_v2.id(), 500);

        let lane_ref = p.lane(20).unwrap();
        let under_v1 = p
            .occluded_placement_under_silence(lane_ref, 500, at_v1.instance, 4)
            .expect("Visit 1 silence must uncover Song placement 101");
        let under_v2 = p
            .occluded_placement_under_silence(lane_ref, 500, at_v2.instance, 36)
            .expect("Visit 2 silence must uncover Song placement 102");
        assert_eq!(under_v1.id(), 101);
        assert_eq!(under_v2.id(), 102);

        // Out-of-bounds song step beyond arrangement length returns None.
        assert!(p
            .occluded_placement_under_silence(lane_ref, 500, at_v2.instance, 64)
            .is_none());
    }
}
