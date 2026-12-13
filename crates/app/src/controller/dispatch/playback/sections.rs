//! Resolve section occurrences, plan jumps and materialize section edits.
use super::super::EditDecision;
use super::*;
use crate::document::TransactionIds;
use cadence_core::material::{InstanceAt, Item, PlayedKind, Section, SectionInstance};
use cadence_core::timeline::Segment;

/// A section as it lies on the song: one instance with what its definition gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlacedSection {
    pub instance: Id,
    pub section: Id,
    pub name: String,
    pub start_step: u32,
    pub length_steps: u32,
}

impl PlacedSection {
    /// The step after the last one this instance covers.
    pub fn end_step(&self) -> u32 {
        self.start_step + self.length_steps
    }

    /// The instance's span as a loop region.
    pub fn region(&self) -> (u32, u32) {
        (self.start_step, self.end_step())
    }

    /// The instance's span in bars, as `bar 3` or `bars 3–6`.
    pub fn bars_label(&self, bar_map: &cadence_core::material::BarMap) -> String {
        let start_bar = bar_map.bar_at_step(u64::from(self.start_step)).bar + 1;
        let end_bar = bar_map
            .bars_covering(u64::from(self.end_step()))
            .max(start_bar);
        if start_bar == end_bar {
            format!("bar {start_bar}")
        } else {
            format!("bars {start_bar}–{end_bar}")
        }
    }
}

impl From<(&cadence_core::material::InstanceAt, &Section)> for PlacedSection {
    fn from((instance, section): (&cadence_core::material::InstanceAt, &Section)) -> Self {
        Self {
            instance: instance.id,
            section: section.id,
            name: section.name.clone(),
            start_step: instance.start_step,
            length_steps: section.length_steps,
        }
    }
}

impl From<(&SectionInstance, &Section)> for PlacedSection {
    fn from((instance, section): (&SectionInstance, &Section)) -> Self {
        Self {
            instance: instance.id,
            section: section.id,
            name: section.name.clone(),
            start_step: instance.start_step,
            length_steps: section.length_steps,
        }
    }
}

/// Remove or trim/split any existing items on `lane` overlapping signed relative range
/// `[from, until)` inside a section's items or an instance's overrides.
pub(crate) fn clear_item_range(
    items: &mut Vec<Item>,
    lane: Id,
    from: i32,
    until: i32,
    ids: &mut TransactionIds,
) -> Result<()> {
    if from >= until {
        return Ok(());
    }
    let existing = std::mem::take(items);
    for item in existing {
        if item.lane() != lane {
            items.push(item);
            continue;
        }
        let a = item.start_step();
        let b = a + item.length_steps() as i32;
        if b <= from || a >= until {
            items.push(item);
            continue;
        }
        if a < from {
            let head_len = (from - a) as u32;
            match &item {
                Item::Play { lane, placement } => items.push(Item::Play {
                    lane: *lane,
                    placement: placement.trimmed(0, head_len),
                }),
                Item::Silence {
                    id,
                    lane,
                    start_step,
                    ..
                } => items.push(Item::Silence {
                    id: *id,
                    lane: *lane,
                    start_step: *start_step,
                    length_steps: head_len,
                }),
            }
        }
        if b > until {
            let tail_skip = (until - a) as u32;
            let tail_len = (b - until) as u32;
            let tail_id = if a < from { ids.allocate()? } else { item.id() };
            match &item {
                Item::Play { lane, placement } => {
                    let mut tail = placement.trimmed(tail_skip, tail_len);
                    tail.id = tail_id;
                    items.push(Item::Play {
                        lane: *lane,
                        placement: tail,
                    });
                }
                Item::Silence { lane, .. } => items.push(Item::Silence {
                    id: tail_id,
                    lane: *lane,
                    start_step: until,
                    length_steps: tail_len,
                }),
            }
        }
    }
    Ok(())
}

/// One contiguous stretch on which the same visit owns the lane. An existing
/// override and its shared section item may form a single growing keep.
struct VisitSpan {
    owner: InstanceAt,
    from: u32,
    until: u32,
    silent: bool,
}

impl VisitSpan {
    fn covering(project: &Project, lane: Id, start: u32, end: u32) -> Vec<Self> {
        let sheets = project.sheets();
        let mut spans: Vec<Self> = Vec::new();
        for played in sheets.lane(lane) {
            let Some(owner) = played.instance else {
                continue;
            };
            let from = start.max(played.from);
            let until = end.min(played.until);
            if from >= until {
                continue;
            }
            if let Some(previous) = spans
                .last_mut()
                .filter(|span| span.owner == owner && span.until == from)
            {
                previous.until = until;
                previous.silent &= played.is_silence();
            } else {
                spans.push(Self {
                    owner,
                    from,
                    until,
                    silent: played.is_silence(),
                });
            }
        }
        spans
    }

    fn relative(&self, step: u32) -> i32 {
        step as i32 - self.owner.start_step as i32
    }

    /// Convert the heard intervals to the visit's signed clock. Keep silence
    /// explicit wherever clearing an override could expose a lower sheet.
    fn overrides(
        &self,
        lane: Id,
        placements: &[Placement],
        ids: &mut TransactionIds,
    ) -> Result<Vec<Item>> {
        let mut overrides = Vec::new();
        let mut cursor = self.from;
        let silence = |id, from, until| Item::Silence {
            id,
            lane,
            start_step: self.relative(from),
            length_steps: until - from,
        };
        for placement in placements {
            let start = placement.start_step as u32;
            if start >= self.until {
                break;
            }
            let from = self.from.max(start);
            let until = self.until.min(start + placement.length_steps);
            if from >= until {
                continue;
            }
            if cursor < from {
                overrides.push(silence(ids.allocate()?, cursor, from));
            }
            let mut piece = placement.trimmed(from - start, until - from);
            piece.id = ids.allocate()?;
            overrides.push(Item::from_placed(lane, &piece, self.owner.start_step));
            cursor = until;
        }
        if cursor < self.until && !(self.silent && overrides.is_empty()) {
            overrides.push(silence(ids.allocate()?, cursor, self.until));
        }
        Ok(overrides)
    }
}

/// Resolve every winning interval before cutting the kept material so a later
/// pickup beats an earlier tail and uncovered gaps retain their lower sheet.
pub(crate) fn lift_kept_under_sections(
    project: &Project,
    lane: Id,
    placements: &mut Vec<Placement>,
    instances: &mut [SectionInstance],
    (start, end): (u32, u32),
    ids: &mut TransactionIds,
) -> Result<usize> {
    if project.instances.is_empty() || start >= end {
        return Ok(0);
    }
    // Keep may extend the song, revealing a tail clipped by the old end.
    let spans = if end as usize > project.arrangement_steps() {
        let mut candidate = project.clone();
        let bars = project.bar_map().bars_covering(u64::from(end));
        candidate.bars = cadence_core::domain::BarCount::new(bars)?;
        VisitSpan::covering(&candidate, lane, start, end)
    } else {
        VisitSpan::covering(project, lane, start, end)
    };
    if spans.is_empty() {
        return Ok(0);
    }
    let mut lifted = 0;
    placements.sort_by_key(|p| p.start_step);
    for span in spans {
        let overrides = span.overrides(lane, placements, ids)?;
        if overrides.is_empty() {
            continue;
        }
        let instance = instances
            .iter_mut()
            .find(|instance| instance.id == span.owner.id)
            .context("The kept section visit is missing")?;
        clear_item_range(
            &mut instance.overrides,
            lane,
            span.relative(span.from),
            span.relative(span.until),
            ids,
        )?;
        lifted += overrides.len();
        instance.overrides.extend(overrides);
        crate::overrides::clear_placement_range(placements, span.from, span.until, ids)?;
    }
    Ok(lifted)
}

/// The edits that write back every instance that differs from the project's.
pub(crate) fn changed_instances(project: &Project, instances: Vec<SectionInstance>) -> Vec<Edit> {
    instances
        .into_iter()
        .filter(|instance| {
            project
                .instances
                .iter()
                .find(|existing| existing.id == instance.id)
                != Some(instance)
        })
        .map(|instance| Edit::PutInstance { instance })
        .collect()
}

impl Document {
    /// A visit is numbered in musical order, independent of storage order.
    pub(crate) fn visit_label(&self, id: Id) -> Option<String> {
        let project = self.project();
        let visit = project.instance(id)?;
        let name = &project.section(visit.section)?.name;
        let mut count = 0;
        let mut earlier = 0;
        for sibling in project
            .instances
            .iter()
            .filter(|s| s.section == visit.section)
        {
            count += 1;
            earlier += usize::from(sibling.start_step < visit.start_step);
        }
        Some(if count > 1 {
            format!("{name} #{}", earlier + 1)
        } else {
            name.clone()
        })
    }

    /// A definition opens at its first visit. An instance opens at that exact visit.
    pub(crate) fn resolve_placed_section_for_id(&self, id: Id) -> Option<PlacedSection> {
        let placed = self.form();
        placed
            .iter()
            .find(|p| p.instance == id)
            .or_else(|| placed.iter().find(|p| p.section == id))
            .cloned()
    }

    fn section(&self, id: Id) -> Option<&Section> {
        self.project().section(id)
    }

    /// The section placed under `song_step`, if any.
    pub(crate) fn placed_section_at(&self, song_step: u32) -> Option<PlacedSection> {
        self.project()
            .instance_at(u64::from(song_step))
            .map(PlacedSection::from)
    }

    /// The section an instance of which covers `song_step`.
    pub(crate) fn section_heard_at(&self, song_step: u64) -> Option<Id> {
        self.project()
            .instance_at(song_step)
            .map(|(_, section)| section.id)
    }

    /// The section a jump to `song_step` lands on: the one with an instance starting there.
    pub(crate) fn section_starting_at(&self, song_step: u64) -> Option<Id> {
        self.project()
            .instances
            .iter()
            .find(|instance| u64::from(instance.start_step) == song_step)
            .map(|instance| instance.section)
    }

    /// Every placed section in the order the song plays them.
    pub(crate) fn form(&self) -> Vec<PlacedSection> {
        self.project()
            .form()
            .into_iter()
            .map(PlacedSection::from)
            .collect()
    }

    pub(crate) fn node_name(&self, node: Id) -> String {
        self.project()
            .node(node)
            .map_or_else(|| "node".to_string(), |n| n.display_name())
    }

    /// The instance a block written to `home` is seen in, with its section.
    pub(crate) fn placed_section_of(&self, home: Home) -> Option<PlacedSection> {
        let instance = home.instance()?;
        Some(PlacedSection::from((
            &instance,
            self.section(instance.section)?,
        )))
    }

    /// Who a change to the block written to `home` reaches, said when the block is opened.
    /// Nothing for a placement of the song.
    pub(crate) fn block_reach(&self, home: Home) -> Option<String> {
        let name = self.placed_section_of(home)?.name;
        Some(if matches!(home, Home::Instance(_)) {
            format!("This block is this {name}'s own · changes stay here · Revert to share with every {name}")
        } else {
            format!("This block is {name}'s · changes reach every {name} · Scope row makes it this one's")
        })
    }

    /// The instance of `section` that a command without a bar means: the one under the
    /// Arrange cursor, otherwise the section's first.
    fn instance_in_view(&self, section: Id, cursor: u32) -> Option<PlacedSection> {
        self.placed_section_at(cursor)
            .filter(|placed| placed.section == section)
            .or_else(|| {
                self.form()
                    .into_iter()
                    .find(|placed| placed.section == section)
            })
    }

    /// The instance of `section` that covers `song_step`.
    fn instance_covering(&self, section: Id, song_step: u32) -> Option<PlacedSection> {
        self.form().into_iter().find(|placed| {
            placed.section == section && (placed.start_step..placed.end_step()).contains(&song_step)
        })
    }

    /// Make `section` be exactly what is heard in the bars at `at`, and make those bars an
    /// instance of it.
    ///
    /// Under an instance of the section, the song's placements that show through it are
    /// taken into the section. Anywhere else, the section's items become what the song
    /// plays there and the section is placed there. Either way the bars sound as they did,
    /// and every other instance now plays the same.
    pub(in crate::controller::dispatch) fn capture_section(
        &self,
        cursor: u32,
        section: Id,
        at: Option<u32>,
    ) -> Result<EditDecision> {
        let project = self.authored_project();
        let definition = project.section(section).context("Section missing")?.clone();
        let existing = match at {
            Some(step) => self.instance_covering(section, step),
            None => self.instance_in_view(section, cursor),
        };
        let start = match (&existing, at) {
            (Some(placed), _) => placed.start_step,
            (None, Some(step)) => step,
            (None, None) => bail!(
                "'{}' is not placed · move to a bar and redefine it from the Palette",
                definition.name,
            ),
        };
        let end = start
            .checked_add(definition.length_steps)
            .context("Section exceeds the song horizon")?;
        let mut ids = self.transaction_ids();
        let mut items = if existing.is_some() {
            definition.items.clone()
        } else {
            Vec::new()
        };
        let mut edits = self.grow_song_to(end);
        let sheets = project.sheets();
        let (mut taken, mut lanes_taken) = (0usize, 0usize);
        for lane in &project.lanes {
            let mut placements = lane.placements.clone();
            let before = taken;
            for played in sheets.lane(lane.id) {
                let (from, until) = (played.from.max(start), played.until.min(end));
                if played.instance.is_some() || from >= until {
                    continue;
                }
                let Some(whole) = played.as_play() else {
                    continue;
                };
                let skip = (i64::from(from) - i64::from(whole.start_step)) as u32;
                let mut piece = whole.trimmed(skip, until - from);
                piece.id = ids.allocate()?;
                let mut captured = Item::from_placed(lane.id, &piece, start);
                if let Item::Play { placement, .. } = &mut captured {
                    placement.context = ContextMode::Own;
                    if placement.phase == PhaseMode::Section {
                        if let Some(period) = project.strictly_periodic_period(placement.node) {
                            placement.offset_steps =
                                i64::from(placement.offset_steps).rem_euclid(period as i64) as i32;
                        }
                    }
                }
                items.push(captured);
                crate::overrides::clear_placement_range(&mut placements, from, until, &mut ids)?;
                taken += 1;
            }
            if taken > before {
                lanes_taken += 1;
                edits.push(Edit::PutLane {
                    lane: Lane {
                        placements,
                        ..lane.clone()
                    },
                });
            }
        }
        if taken == 0 && existing.is_some() {
            let bar_map = project.bar_map();
            return Ok(EditDecision::Notice(format!(
                "{} already owns everything heard in {}",
                definition.name,
                existing.map_or_else(String::new, |placed| placed.bars_label(&bar_map))
            )));
        }
        let name = definition.name.clone();
        let instances = project.instances_of(section).len() + usize::from(existing.is_none());
        let captured_bar = project.bar_map().bar_at_step(u64::from(start)).bar + 1;
        edits.push(Edit::PutSection {
            section: Section {
                items,
                ..definition
            },
        });
        if existing.is_none() {
            edits.push(Edit::PutInstance {
                instance: SectionInstance::new(ids.allocate()?, section, start),
            });
        }
        let label = format!(
            "{name} now plays what was at bar {captured_bar} on {lanes_taken} lane{} · placed {instances} time{}",
            if lanes_taken == 1 { "" } else { "s" },
            if instances == 1 { "" } else { "s" },
        );
        Ok(EditDecision::Write(
            document::SongEdit::new(edits, label).focus(workspace::EditFocus::Reselect),
        ))
    }

    /// Write one instance of `section` back to the song as ordinary placements and take
    /// the instance off. The bars sound as they did; the section keeps its other instances.
    pub(in crate::controller::dispatch) fn detach_section(
        &self,
        cursor: u32,
        section: Id,
        at: Option<u32>,
    ) -> Result<EditDecision> {
        let project = self.authored_project();
        let definition = project.section(section).context("Section missing")?.clone();
        let placed = match at {
            Some(step) => self.instance_covering(section, step),
            None => self.instance_in_view(section, cursor),
        }
        .with_context(|| format!("'{}' is not placed there", definition.name))?;
        let mut ids = self.transaction_ids();
        let mut edits = Vec::new();
        let sheets = project.sheets();
        for lane in &project.lanes {
            let mut placements = lane.placements.clone();
            let mut written = false;
            // Every stretch this instance plays on the lane, the section's blocks and the
            // instance's own alike, exactly as it is heard.
            for played in sheets
                .lane(lane.id)
                .iter()
                .filter(|played| played.instance.is_some_and(|at| at.id == placed.instance))
            {
                match &played.kind {
                    PlayedKind::Play(whole) => {
                        let skip = (i64::from(played.from) - i64::from(whole.start_step)) as u32;
                        let mut placement = whole.trimmed(skip, played.until - played.from);
                        placement.id = ids.allocate()?;
                        // What the song had under it was not heard; this takes its place.
                        crate::overrides::apply_placement_span(
                            &mut placements,
                            placement,
                            &mut ids,
                        )?;
                        written = true;
                    }
                    PlayedKind::Silence { .. } => {
                        // Explicit silence over the song removes whatever the song had beneath it.
                        crate::overrides::clear_placement_range(
                            &mut placements,
                            played.from,
                            played.until,
                            &mut ids,
                        )?;
                        written = true;
                    }
                }
            }
            if written {
                edits.push(Edit::PutLane {
                    lane: Lane {
                        placements,
                        ..lane.clone()
                    },
                });
            }
        }
        edits.push(Edit::RemoveInstance {
            id: placed.instance,
        });
        let bar_map = project.bar_map();
        let left = project.instances_of(section).len() - 1;
        let label = format!(
            "{} are the song's own again · {} is placed {left} time{}",
            {
                let mut bars = placed.bars_label(&bar_map);
                if let Some(first) = bars.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                bars
            },
            definition.name,
            if left == 1 { "" } else { "s" },
        );
        Ok(EditDecision::Write(
            document::SongEdit::new(edits, label).focus(workspace::EditFocus::Reselect),
        ))
    }
}

#[derive(Clone, Copy)]
pub(in crate::controller::dispatch) enum Jump {
    Immediate(Segment),
    Queued {
        segment: Segment,
        sooner: Option<u64>,
    },
}

impl Jump {
    pub(super) fn looping(self) -> bool {
        match self {
            Self::Immediate(segment) | Self::Queued { segment, .. } => segment.region.is_some(),
        }
    }
}

impl Playback {
    /// A second press of the same destination shortens the wait to the
    /// launch boundary. Otherwise finish the current section or loop first.
    pub(super) fn plan_jump(
        &self,
        target: &PlacedSection,
        boundary: Option<Boundary>,
    ) -> Result<Jump> {
        let looping = self.playing_loop().is_some();
        let start = u64::from(target.start_step);
        let len = u64::from(target.length_steps);
        let now = self.performance().next_step;
        if !self.performance().playing {
            let segment =
                Segment::new(now, start, looping.then_some((start, len)), self.end_rule());
            return Ok(Jump::Immediate(segment));
        }

        let song_len = self.document().project().arrangement_steps().max(1) as u64;
        let launch_at = self
            .performance()
            .boundary(
                self.document().project(),
                boundary.unwrap_or(self.document().project().timing.launch),
            )?
            .max(now);
        let again = self
            .performance()
            .pending_timeline()
            .is_some_and(|(_, seg)| {
                seg.song == start && seg.region == looping.then_some((start, len))
            });
        let at = if boundary.is_some() || again {
            launch_at
        } else if looping {
            self.performance()
                .timeline()
                .pass_end(now, song_len)
                .filter(|&end| end > now)
                .unwrap_or(launch_at)
        } else {
            self.performance()
                .timeline()
                .song_step(now, song_len)
                .and_then(|cur| {
                    self.document()
                        .project()
                        .instance_at(cur)
                        .map(PlacedSection::from)
                        .map(|placed| {
                            now.saturating_add(u64::from(placed.end_step()).saturating_sub(cur))
                        })
                })
                .filter(|&end| end > now)
                .unwrap_or(launch_at)
        };

        let segment = Segment::new(at, start, looping.then_some((start, len)), self.end_rule());
        Ok(Jump::Queued {
            segment,
            sooner: (boundary.is_none() && !again).then_some(launch_at),
        })
    }
}

impl Document {
    pub(crate) fn section_delete_summary(&self, id: Id) -> Result<String> {
        let sec = self
            .authored_project()
            .section(id)
            .context("Section missing")?;
        let bar_map = self.authored_project().bar_map();
        let placed: Vec<PlacedSection> = self
            .authored_project()
            .form()
            .into_iter()
            .map(PlacedSection::from)
            .filter(|placed| placed.section == id)
            .collect();
        let range = match placed.as_slice() {
            [] => "not placed".to_string(),
            [only] => only.bars_label(&bar_map),
            several => format!("placed {} times", several.len()),
        };
        Ok(format!("Delete section '{}' ({range})?", sec.name))
    }

    pub(in crate::controller::dispatch) fn delete_section(
        &self,
        id: Id,
    ) -> Result<document::SongEdit> {
        let name = &self
            .authored_project()
            .section(id)
            .context("Section missing")?
            .name;
        Ok(document::SongEdit::new(
            vec![Edit::RemoveSection { id }],
            format!("Deleted section '{name}'"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::DeckView;
    use cadence_core::material::Project;
    use cadence_core::runtime::AudioSnapshot;

    fn app_with_sections_and_lanes(section_count: usize, lane_count: usize) -> App {
        let mut proj = Project::empty();
        proj.title = cadence_core::domain::SongName::parse("Bank Test").unwrap();
        proj.bars = (section_count.max(4) * 2).try_into().unwrap();
        proj.racks.push(cadence_core::mixer::Rack::voice(
            51,
            "Synth",
            RackPatch::default_synth(),
        ));
        for i in 0..lane_count {
            proj.lanes.push(cadence_core::material::Lane {
                id: 100 + i as Id,
                name: format!("Lane {}", i + 1),
                rack: 51,
                voice: cadence_core::material::VoiceSlots::default(),
                launch: Vec::new(),
                placements: Vec::new(),
            });
        }
        for i in 0..section_count {
            proj.sections
                .push(Section::new(200 + i as Id, format!("Sec {}", i + 1), 32));
            proj.instances.push(SectionInstance::new(
                400 + i as Id,
                200 + i as Id,
                (i as u32) * 32,
            ));
        }
        let io = std::sync::Arc::new(crate::MemoryHostIo::new("/workspace"));
        App::new_with_host_io(proj, PathBuf::from("/workspace/bank-test.json"), io).unwrap()
    }

    #[test]
    fn bank_2_sections_align_badges_keys_and_never_leak_bank_1_slots() {
        let mut app = app_with_sections_and_lanes(12, 2);
        app.press_keys(["Ctrl+j"]).unwrap(); // Enter Jam mode

        let snap = AudioSnapshot::default();

        // Bank 1: Arrange badges 1..10 with '1'..='0', 11..12 with None; Bank/Jam HUD show 1..10.
        // Open Bank deck so Bank 1/2 sections are projected alongside Arrange, then enter Jam.
        app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
        let frame1 = app.frame_view(&snap, "");
        let arr1 = frame1
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(v) => Some(v),
                _ => None,
            })
            .expect("Arrange deck");
        assert_eq!(arr1.sections.len(), 12);
        for (i, sec) in arr1.sections.iter().enumerate() {
            let expected = SECTION_KEYS.get(i).copied();
            assert_eq!(sec.key_char, expected, "Bank 1 Arrange badge at {i}");
        }
        let bank1 = frame1
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Bank(v) => Some(v),
                _ => None,
            })
            .expect("Bank deck");
        assert_eq!(bank1.sections.len(), 10);
        assert_eq!(bank1.sections[0].name, "Sec 1");
        assert_eq!(bank1.sections[0].key_char, Some('1'));

        // Page to Bank 2 (`Tab` in Jam).
        app.press_keys(["Tab"]).unwrap();
        assert_eq!(
            crate::commands::performance::PerformanceBank::new(
                app.document().project(),
                app.editor().input()
            )
            .index(),
            1
        );

        let frame2 = app.frame_view(&snap, "");
        let arr2 = frame2
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(v) => Some(v),
                _ => None,
            })
            .expect("Arrange deck");
        for (i, sec) in arr2.sections.iter().enumerate() {
            let expected = match i {
                10 => Some('1'),
                11 => Some('2'),
                _ => None,
            };
            assert_eq!(sec.key_char, expected, "Bank 2 Arrange badge at {i}");
        }
        let bank2 = frame2
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Bank(v) => Some(v),
                _ => None,
            })
            .expect("Bank deck");
        assert_eq!(bank2.sections.len(), 2);
        assert_eq!(bank2.sections[0].name, "Sec 11");
        assert_eq!(bank2.sections[0].key_char, Some('1'));
        assert_eq!(bank2.sections[1].name, "Sec 12");
        assert_eq!(bank2.sections[1].key_char, Some('2'));

        let hud2 = frame2.jam_hud.expect("Jam HUD on Bank 2");
        assert_eq!(hud2.bank, 1);
        assert_eq!(hud2.bank_count, 2);
        assert_eq!(hud2.sections.len(), 2);
        assert_eq!(hud2.sections[0].0, '1');
        assert_eq!(hud2.sections[0].1, "Sec 11");
        assert_eq!(hud2.sections[1].0, '2');
        assert_eq!(hud2.sections[1].1, "Sec 12");

        // Pressing '1' on Bank 2 jumps to Sec 11 (step 320); pressing '2' jumps to Sec 12 (step 352).
        app.press_keys(["1"]).unwrap();
        assert_eq!(app.editor().workspace().arrange().step, 10 * 32);
        app.press_keys(["2"]).unwrap();
        assert_eq!(app.editor().workspace().arrange().step, 11 * 32);

        // Pressing '3' on Bank 2 MUST fail cleanly instead of jumping to Sec 3 from Bank 1!
        let err = app
            .press_key("Alt+3")
            .expect_err("empty Bank 2 slot must not leak Bank 1 Sec 3");
        assert!(format!("{err:#}").contains("No section on 3"));
        assert_eq!(app.editor().workspace().arrange().step, 11 * 32);

        // Absolute MIDI/ProgramChange jump (index 0 = Sec 1, index 11 = Sec 12) stays bank-independent.
        app.hardware(cadence_core::runtime::MidiMessage::ProgramChange {
            channel: 0,
            program: 0,
        })
        .unwrap();
        assert_eq!(app.editor().workspace().arrange().step, 0);
        app.hardware(cadence_core::runtime::MidiMessage::ProgramChange {
            channel: 0,
            program: 11,
        })
        .unwrap();
        assert_eq!(app.editor().workspace().arrange().step, 11 * 32);
    }

    #[test]
    fn bank_2_for_many_lanes_with_few_sections_keeps_bank_1_sections_accessible() {
        let mut app = app_with_sections_and_lanes(4, 12);
        app.press_keys(["Ctrl+j", "Tab"]).unwrap();
        assert_eq!(
            crate::commands::performance::PerformanceBank::new(
                app.document().project(),
                app.editor().input()
            )
            .index(),
            1
        );
        assert_eq!(
            crate::commands::performance::PerformanceBank::new(
                app.document().project(),
                app.editor().input()
            )
            .sections()
            .len(),
            4
        );

        app.press_keys(["4"]).unwrap();
        assert_eq!(app.editor().workspace().arrange().step, 3 * 32);

        let err = app
            .press_key("Alt+5")
            .expect_err("slot 5 beyond 4 sections must report missing");
        assert!(format!("{err:#}").contains("No section on 5"));
    }

    #[test]
    fn bank_2_for_many_sections_with_few_lanes_keeps_bank_1_lanes_accessible() {
        let mut app = app_with_sections_and_lanes(12, 4);
        app.press_keys(["g", "w"]).unwrap();
        app.press_keys(["Ctrl+j", "Tab"]).unwrap();
        assert_eq!(
            crate::commands::performance::PerformanceBank::new(
                app.document().project(),
                app.editor().input()
            )
            .index(),
            1
        );
        assert!(app.document().project().lanes.len() < crate::LANE_KEYS.len());
        assert_eq!(
            crate::commands::performance::PerformanceBank::new(
                app.document().project(),
                app.editor().input()
            )
            .lanes()
            .len(),
            4
        );

        let snap = AudioSnapshot::default();
        let frame = app.frame_view(&snap, "");
        let hud = frame.jam_hud.expect("Jam HUD on Bank 2");
        assert_eq!(hud.lanes.len(), 4);
        assert_eq!(hud.lanes[0].key, 'q');
        assert_eq!(hud.lanes[0].lane_index, 0);
        assert_eq!(hud.lanes[3].key, 'r');
        assert_eq!(hud.lanes[3].lane_index, 3);

        let bank = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Bank(v) => Some(v),
                _ => None,
            })
            .expect("Bank deck");
        assert_eq!(bank.section_bank, 1);
        assert_eq!(bank.section_bank_count, 2);
        assert_eq!(bank.lanes.len(), 4);
        assert_eq!(bank.lanes[0].key_char, Some('q'));
        assert_eq!(bank.lanes[3].key_char, Some('r'));

        app.press_key("Alt+r").unwrap();
        assert_eq!(
            app.editor().lane_layer(),
            Some(app.document().project().lanes[3].id)
        );
        let err = app
            .press_key("Alt+t")
            .expect_err("slot t beyond 4 lanes must report missing");
        assert!(format!("{err:#}").contains("No lane on t"));
    }

    #[test]
    fn bank_deck_selection_and_badges_stay_aligned_across_bank_2_lanes() {
        let mut app = app_with_sections_and_lanes(4, 12);
        app.press_keys(["g", "w"]).unwrap();
        let snap = AudioSnapshot::default();

        // Select the last lane (Lane 12, index 11) in Bank 1.
        app.view(crate::Cursor::BankSlot { lane: 11, slot: 0 })
            .unwrap();
        assert_eq!(app.editor().workspace().bank().lane_index(), 11);
        // Open Bank deck so Bank 1/2 sections are projected alongside Arrange, then enter Jam.
        app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
        let frame1 = app.frame_view(&snap, "");
        let bank1 = frame1
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Bank(v) => Some(v),
                _ => None,
            })
            .expect("Bank deck");
        assert_eq!(bank1.lanes.len(), 12);
        assert_eq!(bank1.selected_lane_idx, 11);
        assert_eq!(bank1.lanes[0].key_char, Some('q'));
        assert_eq!(bank1.lanes[9].key_char, Some('p'));
        assert_eq!(bank1.lanes[10].key_char, None);
        assert_eq!(bank1.lanes[11].key_char, None);

        // Select Lane 11 (index 10) and switch to Bank 2 in Jam Mode.
        app.view(crate::Cursor::BankSlot { lane: 10, slot: 0 })
            .unwrap();
        assert_eq!(app.editor().workspace().bank().lane_index(), 10);
        app.press_keys(["Ctrl+j", "Tab"]).unwrap();
        assert_eq!(
            crate::commands::performance::PerformanceBank::new(
                app.document().project(),
                app.editor().input()
            )
            .index(),
            1
        );
        assert_eq!(
            crate::commands::performance::PerformanceBank::new(
                app.document().project(),
                app.editor().input()
            )
            .lanes()
            .len(),
            2
        );

        let frame2 = app.frame_view(&snap, "");
        let bank2 = frame2
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Bank(v) => Some(v),
                _ => None,
            })
            .expect("Bank deck on Bank 2");
        assert_eq!(bank2.section_bank, 0);
        assert_eq!(bank2.section_bank_count, 1);
        assert_eq!(bank2.lanes.len(), 12);
        assert_eq!(bank2.selected_lane_idx, 10);
        assert_eq!(bank2.lanes[0].key_char, None);
        assert_eq!(bank2.lanes[9].key_char, None);
        assert_eq!(bank2.lanes[10].key_char, Some('q'));
        assert_eq!(bank2.lanes[11].key_char, Some('w'));

        let hud2 = frame2.jam_hud.expect("Jam HUD on Bank 2");
        assert_eq!(hud2.lanes.len(), 2);
        assert_eq!(hud2.lanes[0].key, 'q');
        assert_eq!(hud2.lanes[0].name, "Lane 11");
        assert_eq!(hud2.lanes[0].lane_index, 10);
        assert_eq!(hud2.lanes[1].key, 'w');
        assert_eq!(hud2.lanes[1].name, "Lane 12");
        assert_eq!(hud2.lanes[1].lane_index, 11);

        // Bank 2 slot 'q' targets Lane 11; empty Bank 2 slot 'e' must not leak Bank 1 Lane 3!
        app.press_key("Alt+q").unwrap();
        assert_eq!(
            app.editor().lane_layer(),
            Some(app.document().project().lanes[10].id)
        );
        let err = app
            .press_key("Alt+e")
            .expect_err("empty Bank 2 lane slot must not leak Bank 1 Lane 3");
        assert!(format!("{err:#}").contains("No lane on e"));
    }

    #[test]
    fn silence_split_exhaustion_keeps_the_last_identity_available_for_a_single_insert() {
        let mut project = Project::demo();
        let lane = project.lanes[0].id;
        let section = project.sections[0].id;
        project.sections[0].items.push(Item::Silence {
            id: Id::MAX - 1,
            lane,
            start_step: 0,
            length_steps: 32,
        });
        let mut app = App::new_in_memory(project.clone(), "silence.json".into()).unwrap();
        let silence = |start_step| crate::ScoreEdit::SilenceLane {
            lane,
            start_step,
            length_steps: 8,
            section: Some(section),
            instance: None,
        };
        let revision = app.document().revision();
        let error = app.author(silence(8)).unwrap_err();
        assert!(error.to_string().contains("identity space exhausted"));
        assert_eq!(app.document().project(), &project);
        assert_eq!(app.document().revision(), revision);

        app.author(silence(0)).unwrap();
        assert_eq!(app.document().project().max_id(), Id::MAX);
        // Removing the exact span needs no ID, and its retired ID stays retired.
        app.author(silence(0)).unwrap();
        assert_eq!(app.document().project().sections[0].items.len(), 1);
        assert!(app.author(silence(0)).is_err());
    }

    #[test]
    fn capture_section_sets_own_context_so_pickups_read_section_conductor() {
        let mut app = App::new_in_memory(Project::empty(), "capture_own.json".into()).unwrap();
        app.author(crate::ScoreEdit::SetBars { bars: 16 }).unwrap();
        app.author(crate::ScoreEdit::SetKey {
            root_midi: 60,
            scale: vec![0, 2, 4, 5, 7, 9, 11],
        })
        .unwrap();
        app.author(crate::ScoreEdit::PlacedLane {
            name: "Lead".into(),
            sound: crate::PlacedSound::New(crate::drafts::SoundChoice::Template(
                cadence_core::rack::RackTemplate::Synth,
            )),
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 1)],
            start_step: 0,
            duration_steps: Some(256),
            phase: PhaseMode::Song,
            voice: Default::default(),
        })
        .unwrap();
        let lead_lane = app.document().project().lanes[0].id;
        app.author(crate::ScoreEdit::CreateSection {
            name: "Chorus".into(),
            start_step: 128,
            length_steps: 128,
        })
        .unwrap();
        let chorus_id = app.document().project().sections[0].id;
        app.author(crate::ScoreEdit::SetSectionKey {
            section: chorus_id,
            key: Some(cadence_core::material::Key {
                root_midi: 65,
                scale: vec![0, 2, 4, 5, 7, 9, 11],
            }),
        })
        .unwrap();

        app.author(crate::ScoreEdit::CaptureSection {
            section: chorus_id,
            at_step: Some(128),
        })
        .unwrap();
        let captured = app.document().project().sections[0].items[0]
            .as_play()
            .expect("captured Play item");
        assert_eq!(captured.context, ContextMode::Own);

        // Slide the captured Chorus block 4 steps earlier into pickup territory (bar 8.4, step 124).
        let sec_item_id = captured.id;
        app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        app.view(crate::Cursor::Score(Some(lead_lane), 128))
            .unwrap();
        assert_eq!(
            app.editor().workspace().selection().placement(),
            Some(sec_item_id)
        );
        app.pointer_drag(crate::pointer::DragOp::MoveArrangePlacement {
            lane_id: lead_lane,
            placement_id: sec_item_id,
            new_start_step: 124,
        })
        .unwrap();
        assert_eq!(
            app.document().project().sections[0].items[0].start_step(),
            -4
        );

        let compiled = app.document().compiled();
        let pickup_ev = compiled
            .step_events(124)
            .iter()
            .find(|ev| ev.lane_id == Some(lead_lane))
            .expect("pickup note at step 124");
        assert_eq!(
            pickup_ev.midi, 65,
            "captured pickup with ContextMode::Own must sound in Chorus's key (F4 = 65)"
        );
    }
}
