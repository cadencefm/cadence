//! Section keys: the number row in Jam, and Alt with a digit everywhere, move
//! the song (or its loop) to a section through `Change::Timeline` on `Performance`.
//!
//! Stopped: immediate remap at `now` + Arrange cursor move.
//! Playing: lands at the end of the current section or loop pass (or next launch
//! boundary outside any section); pressing the same key again brings it forward
//! to the next launch boundary; Backspace cancels; Home clears.
use super::*;
use cadence_core::live::Change;
use cadence_core::material::{InstanceAt, Section, SectionInstance, SectionItem};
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
    pub fn bars_label(&self) -> String {
        let start_bar = self.start_step / 16 + 1;
        let end_bar = self.end_step().div_ceil(16).max(start_bar);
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

/// Move kept music that lies under a section's block up into the instance it lies in.
///
/// A keep writes what was heard onto the song's lane. Where a section, or one of its
/// instances, already plays that lane, the song is not heard there, so the kept stretch
/// becomes that instance's own override instead and is taken off the song. `placements`
/// are the lane's placements after the keep wrote `start..end`; `instances` is the working
/// copy the caller commits. Returns how many stretches were lifted.
pub(crate) fn lift_kept_under_sections(
    project: &Project,
    lane: Id,
    placements: &mut Vec<Placement>,
    instances: &mut [SectionInstance],
    (start, end): (u32, u32),
    next_id: &mut Id,
) -> usize {
    let mut lifted = 0;
    for instance in instances.iter_mut() {
        let Some(section) = project.section(instance.section) else {
            continue;
        };
        let origin = instance.start_step;
        let (from, until) = (start.max(origin), end.min(origin + section.length_steps));
        if from >= until {
            continue;
        }
        let covers = |item: &SectionItem| {
            item.lane == lane
                && item.start_step < until - origin
                && item.start_step + item.length_steps > from - origin
        };
        if !section.items.iter().any(covers) && !instance.overrides.iter().any(covers) {
            continue;
        }
        let kept: Vec<Placement> = placements
            .iter()
            .filter_map(|placement| {
                let a = placement.start_step.max(from);
                let b = (placement.start_step + placement.length_steps).min(until);
                (a < b).then(|| placement.trimmed(a - placement.start_step, b - a))
            })
            .collect();
        if kept.is_empty() {
            continue;
        }
        // The instance's overrides that the kept stretch meets, as they lie on the song,
        // so that the kept stretch replaces what it lies over.
        let (met, untouched): (Vec<SectionItem>, Vec<SectionItem>) =
            std::mem::take(&mut instance.overrides)
                .into_iter()
                .partition(|item| covers(item));
        let mut laid: Vec<Placement> = met.iter().map(|item| item.placed(origin)).collect();
        for mut piece in kept {
            piece.id = *next_id;
            *next_id += 1;
            crate::overrides::apply_placement_span_with_id(&mut laid, piece, next_id);
            lifted += 1;
        }
        instance.overrides = untouched;
        instance.overrides.extend(
            laid.iter()
                .map(|placement| SectionItem::from_placed(lane, placement, origin)),
        );
        crate::overrides::clear_placement_range(placements, from, until, next_id);
    }
    lifted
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

impl App {
    /// Active Jam/Alt bank index clamped to the project's current bank count.
    pub(crate) fn clamped_bank(&self) -> usize {
        self.input.bank.min(self.jam_bank_count().saturating_sub(1))
    }

    /// Whether the number row has sections to address.
    pub fn uses_sections(&self) -> bool {
        !self.doc.project().sections.is_empty()
    }

    /// The sections sliced strictly for the current bank (`10` per bank).
    pub fn bank_sections(&self) -> Vec<Id> {
        self.doc
            .project()
            .sections
            .iter()
            .skip(self.clamped_bank() * SECTION_KEYS.len())
            .take(SECTION_KEYS.len())
            .map(|s| s.id)
            .collect()
    }

    /// Sections bound to the number row (`1..0` / `Alt+1..0`) in the active bank.
    ///
    /// When the active bank contains sections, returns strictly that bank's slice
    /// (never leaking Bank 1 slots into a partially populated Bank 2+). When the
    /// user paged to Bank 2+ for lanes (`>10` lanes, `<=10` sections) so the active
    /// bank has no sections of its own, falls back to Bank 1's sections so `1..0`
    /// remain usable.
    pub fn effective_bank_sections(&self) -> Vec<Id> {
        let bank = self.bank_sections();
        if !bank.is_empty() {
            bank
        } else {
            self.doc
                .project()
                .sections
                .iter()
                .take(SECTION_KEYS.len())
                .map(|s| s.id)
                .collect()
        }
    }

    /// Number-row shortcut (`1..0`) currently bound to `section_id`, if active in this bank.
    pub(crate) fn section_key_char(&self, section_id: Id) -> Option<char> {
        self.effective_bank_sections()
            .iter()
            .position(|&id| id == section_id)
            .and_then(|pos| SECTION_KEYS.get(pos).copied())
    }

    fn section(&self, id: Id) -> Option<&Section> {
        self.doc.project().section(id)
    }

    /// The section placed under `song_step`, if any.
    pub(crate) fn placed_section_at(&self, song_step: u32) -> Option<PlacedSection> {
        self.doc
            .project()
            .instance_at(u64::from(song_step))
            .map(PlacedSection::from)
    }

    /// The section placed under the Arrange cursor, if any.
    pub(super) fn section_at_cursor(&self) -> Option<PlacedSection> {
        self.placed_section_at(self.arrange_ui.step)
    }

    /// The section an instance of which covers `song_step`.
    pub(crate) fn section_heard_at(&self, song_step: u64) -> Option<Id> {
        self.doc
            .project()
            .instance_at(song_step)
            .map(|(_, section)| section.id)
    }

    /// The section a jump to `song_step` lands on: the one with an instance starting there.
    pub(crate) fn section_starting_at(&self, song_step: u64) -> Option<Id> {
        self.doc
            .project()
            .instances
            .iter()
            .find(|instance| u64::from(instance.start_step) == song_step)
            .map(|instance| instance.section)
    }

    /// Every placed section in the order the song plays them.
    pub(crate) fn form(&self) -> Vec<PlacedSection> {
        self.doc
            .project()
            .form()
            .into_iter()
            .map(PlacedSection::from)
            .collect()
    }

    /// The song step being heard while playing, otherwise the Arrange cursor.
    fn position_for_sections(&self) -> u64 {
        if self.transport.playing {
            let song_len = self.doc.project().arrangement_steps().max(1) as u64;
            self.live
                .timeline()
                .song_step(self.transport.next_step, song_len)
                .unwrap_or(u64::from(self.arrange_ui.step))
        } else {
            u64::from(self.arrange_ui.step)
        }
    }

    /// Where a jump to section `id` goes: its next instance after the position being
    /// heard (or the cursor when stopped), wrapping round to its first.
    pub(crate) fn next_instance_of(&self, id: Id) -> Option<PlacedSection> {
        let position = self.position_for_sections();
        let instances: Vec<PlacedSection> = self
            .form()
            .into_iter()
            .filter(|placed| placed.section == id)
            .collect();
        instances
            .iter()
            .find(|placed| u64::from(placed.start_step) > position)
            .or_else(|| instances.first())
            .cloned()
    }

    pub(super) fn jump_to_section_id(&mut self, id: Id, key_hint: Option<char>) -> Result<Outcome> {
        ensure!(self.section(id).is_some(), "Section missing");
        let target = self.next_instance_of(id).with_context(|| {
            format!(
                "Section '{}' is not placed on the song · place it via the Palette",
                self.section(id).map_or("", |section| section.name.as_str())
            )
        })?;
        let mut out = Outcome::default();
        if self.is_solo_auditioning() {
            let stopped = self.stop_audition()?;
            out.live_notes_off.extend(stopped.live_notes_off);
            out.changed |= stopped.changed;
        }
        let looping = self.playing_loop().is_some();
        let start = u64::from(target.start_step);
        let len = u64::from(target.length_steps);
        let region = target.region();
        if looping {
            self.transport.loop_region = Some(region);
        }
        let now = self.transport.next_step;
        if !self.transport.playing {
            self.live.cancel_pending_timeline();
            self.arrange_ui.step = target.start_step;
            self.select_at_cursor();
            let segment =
                Segment::new(now, start, looping.then_some((start, len)), self.end_rule());
            self.live.set_segment(segment);
            if let Some(take) = &mut self.takes.active {
                take.record_segment(now, segment, &format!("section {}", target.name));
            }
            self.transport.step = now;
            self.transport.next_step = now;
            self.live.next_step = now;
            self.refresh_audio()?;
            self.status = format!("{} · Space plays it", target.name);
            out.changed = true;
            out.transport.push(TransportIntent::Seek { step: now });
            return Ok(out);
        }

        let song_len = self.doc.project().arrangement_steps().max(1) as u64;
        let launch_at = self
            .live
            .boundary(self.doc.project(), self.doc.project().timing.launch)?
            .max(now);
        let again = self.live.pending_timeline().is_some_and(|(_, seg)| {
            seg.song == start && seg.region == looping.then_some((start, len))
        });
        let at = if again {
            launch_at
        } else if looping {
            self.live
                .timeline()
                .pass_end(now, song_len)
                .filter(|&end| end > now)
                .unwrap_or(launch_at)
        } else {
            self.live
                .timeline()
                .song_step(now, song_len)
                .and_then(|cur| {
                    self.doc
                        .project()
                        .instance_at(cur)
                        .map(PlacedSection::from)
                        .map(|placed| now + (u64::from(placed.end_step()) - cur))
                })
                .filter(|&end| end > now)
                .unwrap_or(launch_at)
        };

        let segment = Segment::new(at, start, looping.then_some((start, len)), self.end_rule());
        self.live.enqueue(
            at,
            Change::Timeline { segment },
            format!("section {}", target.name),
        );
        let landed = self.live.land_due();
        self.record_landed(landed);
        self.refresh_audio()?;
        let bar = self.song_position(at) / 16 + 1;
        let next_bar = self.song_position(launch_at) / 16 + 1;
        self.status = if again {
            format!("{} at bar {bar}", target.name)
        } else {
            match key_hint {
                Some(key) => format!(
                    "{} at bar {bar} · {key} again for bar {next_bar}",
                    target.name,
                ),
                None => format!("{} at bar {bar} · repeat for bar {next_bar}", target.name,),
            }
        };
        out.changed = true;
        Ok(out)
    }

    /// `H`/`L` (and `w`/`b` in Placements) on Arrange: jump to previous or next Section
    /// (falling back to ±1 bar when no sections are defined).
    pub(super) fn jump_section(&mut self, forward: bool, count: usize) {
        self.suspend_follow();
        let starts: Vec<(u32, String)> = self
            .form()
            .into_iter()
            .map(|placed| (placed.start_step, placed.name))
            .collect();

        if starts.is_empty() {
            let max_step = (self.doc.project().bars as u32)
                .saturating_mul(16)
                .saturating_sub(1);
            let stride = (count.max(1).min(u32::MAX as usize / 16) as u32) * 16;
            self.arrange_ui.step = if forward {
                self.arrange_ui.step.saturating_add(stride).min(max_step)
            } else {
                self.arrange_ui.step.saturating_sub(stride)
            };
            self.select_at_cursor();
            self.status = format!("Bar {}", self.arrange_ui.step / 16 + 1);
            return;
        }

        let target = if forward {
            let after = starts.partition_point(|(s, _)| *s <= self.arrange_ui.step);
            if after < starts.len() {
                let idx = (after + count.saturating_sub(1)).min(starts.len() - 1);
                Some(&starts[idx])
            } else {
                starts.last()
            }
        } else {
            let before = starts.partition_point(|(s, _)| *s < self.arrange_ui.step);
            if before > 0 {
                let idx = before.saturating_sub(count.max(1));
                Some(&starts[idx])
            } else {
                starts.first()
            }
        };

        if let Some((step, name)) = target {
            self.arrange_ui.step = *step;
            self.select_at_cursor();
            self.status = format!("Section '{name}' · bar {}", step / 16 + 1);
        }
    }

    pub(crate) fn section_delete_summary(&self, id: Id) -> Result<String> {
        let sec = self.section(id).context("Section missing")?;
        let placed: Vec<PlacedSection> = self
            .form()
            .into_iter()
            .filter(|placed| placed.section == id)
            .collect();
        let range = match placed.as_slice() {
            [] => "not placed".to_string(),
            [only] => only.bars_label(),
            several => format!("placed {} times", several.len()),
        };
        Ok(format!("Delete section '{}' ({range})?", sec.name))
    }

    pub(crate) fn request_delete_section(&mut self, id: Id) -> Result<Outcome> {
        let msg = self.section_delete_summary(id)?;
        self.input.mode = Mode::Confirm(ConfirmAction::DeleteSection(id));
        self.status = format!("{msg} y confirm · Esc cancel");
        Ok(Outcome::default())
    }

    pub(crate) fn delete_section_confirmed(&mut self, id: Id) -> Result<Outcome> {
        let name = self.section(id).context("Section missing")?.name.clone();
        let out = self.apply(Action::Edit {
            edit: Edit::RemoveSection { id },
        })?;
        self.status = format!("Deleted section '{name}' · u restores it");
        Ok(out)
    }

    /// The section's block under the Arrange cursor, with the instance it is seen in.
    pub(crate) fn section_block_at_cursor(&self) -> Option<(Block, InstanceAt)> {
        let block = self.block(self.selected_placement?)?;
        match block.home {
            Home::Section(at) => Some((block, at)),
            Home::Song | Home::Instance(_) => None,
        }
    }

    /// An instance-owned override block under the Arrange cursor, with its instance.
    pub(crate) fn instance_block_at_cursor(&self) -> Option<(Block, InstanceAt)> {
        let block = self.block(self.selected_placement?)?;
        match block.home {
            Home::Instance(at) => Some((block, at)),
            Home::Song | Home::Section(_) => None,
        }
    }

    /// Make a section's block (`placement`, or the selected block) this instance's own: a copy
    /// of it as an override, so that edits change this instance and no other.
    pub(crate) fn own_section_block(&mut self, placement: Option<Id>) -> Result<Outcome> {
        let target_id = placement
            .or(self.selected_placement)
            .context("No section block selected")?;
        let block = self
            .block(target_id)
            .filter(|block| block.home != Home::Song)
            .context("No section block under the cursor")?;
        let placed = self
            .placed_section_of(block.home)
            .context("Section missing")?;
        let Home::Section(at) = block.home else {
            bail!("This block is already this {}'s own", placed.name);
        };
        let detail_focused = self.deck_focused() && self.detail == Detail::Placement(target_id);
        let prev_cursor = self.control_cursor;
        let mut own = block.placement.clone();
        own.id = self.doc.fresh_ids(1)?[0];
        let own_id = own.id;
        let label = format!(
            "{} is this {}'s own here · edits stay on this instance · Scope or x reverts to every {}",
            self.part_name(own.part),
            placed.name,
            placed.name
        );
        let edit = self.put_placement_in(Home::Instance(at), block.lane, own)?;
        let out = self.commit(vec![edit], label)?;
        if detail_focused {
            self.selected_placement = Some(own_id);
            self.show_detail(Detail::Placement(own_id));
            let len = self.control_descriptors().len();
            self.control_cursor = prev_cursor.min(len.saturating_sub(1));
        } else {
            self.select_at_cursor();
        }
        Ok(out)
    }

    /// Remove an instance-owned override block (`placement`) so the section's shared block plays
    /// here again. Keeps the Placement deck focused on the revealed shared block when open.
    pub(crate) fn revert_section_block(&mut self, placement: Id) -> Result<Outcome> {
        let block = self.block(placement).context("Placement missing")?;
        let Home::Instance(at) = block.home else {
            bail!("This block is already shared across the section");
        };
        let placed = self
            .placed_section_of(block.home)
            .context("Section missing")?;
        let detail_focused = self.deck_focused() && self.detail == Detail::Placement(placement);
        let prev_cursor = self.control_cursor;
        let lane = block.lane;
        let start_step = block.placement.start_step;
        let part_name = self.part_name(block.placement.part);
        let status = format!(
            "Reverted this {}'s {} · every {} plays here again · u restores it",
            placed.name, part_name, placed.name
        );
        let out = self.commit(
            vec![Edit::RemovePlacement { id: placement }],
            status.clone(),
        )?;
        // Find the revealed block on this lane at this step (normally the underlying section item).
        let revealed = self
            .doc
            .project()
            .sheets()
            .lane(lane)
            .iter()
            .find(|played| {
                played.from <= start_step
                    && start_step < played.until
                    && played.instance.is_some_and(|inst| inst.id == at.id)
            })
            .map(|played| played.placement.id);
        if detail_focused {
            if let Some(next_id) = revealed {
                self.selected_placement = Some(next_id);
                self.show_detail(Detail::Placement(next_id));
                let len = self.control_descriptors().len();
                self.control_cursor = prev_cursor.min(len.saturating_sub(1));
            } else {
                self.select_at_cursor();
            }
        } else {
            self.select_at_cursor();
        }
        self.status = status;
        Ok(out)
    }

    pub(crate) fn part_name(&self, part: Id) -> String {
        self.part(part)
            .map_or_else(|| "part".to_string(), |part| part.name.clone())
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
            format!("This block is this {name}'s own · changes stay here · Scope or x reverts to every {name}")
        } else {
            format!("This block is {name}'s · changes reach every {name} · Scope row makes it this one's")
        })
    }

    /// What a status line calls a block that plays `part` and is written to `home`:
    /// `placement` on the song, `Lead in every Verse`, `Lead in this Verse`.
    pub(crate) fn block_name(&self, home: Home, part: Id) -> String {
        let Some(placed) = self.placed_section_of(home) else {
            return "placement".into();
        };
        let whose = if matches!(home, Home::Instance(_)) {
            "this"
        } else {
            "every"
        };
        format!("{} in {whose} {}", self.part_name(part), placed.name)
    }

    /// The instance of `section` that a command without a bar means: the one under the
    /// Arrange cursor, otherwise the section's first.
    fn instance_in_view(&self, section: Id) -> Option<PlacedSection> {
        self.section_at_cursor()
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
    pub(crate) fn capture_section(&mut self, section: Id, at: Option<u32>) -> Result<Outcome> {
        let project = self.doc.project();
        let definition = project.section(section).context("Section missing")?.clone();
        let existing = match at {
            Some(step) => self.instance_covering(section, step),
            None => self.instance_in_view(section),
        };
        let start = match (&existing, at) {
            (Some(placed), _) => placed.start_step,
            (None, Some(step)) => step,
            (None, None) => bail!(
                "'{}' is not placed · move to a bar and redefine it from the Palette",
                definition.name,
            ),
        };
        let end = start + definition.length_steps;
        let mut next_id = self.doc.fresh_ids(1)?[0];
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
                let whole = played.placement.as_ref();
                let mut piece = whole.trimmed(from - whole.start_step, until - from);
                piece.id = next_id;
                next_id += 1;
                items.push(SectionItem::from_placed(lane.id, &piece, start));
                crate::overrides::clear_placement_range(&mut placements, from, until, &mut next_id);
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
            self.status = format!(
                "{} already owns everything heard in {}",
                definition.name,
                existing.map_or_else(String::new, |placed| placed.bars_label())
            );
            return Ok(Outcome::default());
        }
        let name = definition.name.clone();
        let instances = project.instances_of(section).len() + usize::from(existing.is_none());
        edits.push(Edit::PutSection {
            section: Section {
                items,
                ..definition
            },
        });
        if existing.is_none() {
            edits.push(Edit::PutInstance {
                instance: SectionInstance {
                    id: next_id,
                    section,
                    start_step: start,
                    overrides: Vec::new(),
                },
            });
        }
        let out = self.apply(Action::Transaction { edits })?;
        self.status = format!(
            "{name} now plays what was at bar {} on {lanes_taken} lane{} · placed {instances} time{}",
            start / 16 + 1,
            if lanes_taken == 1 { "" } else { "s" },
            if instances == 1 { "" } else { "s" },
        );
        Ok(out)
    }

    /// Write one instance of `section` back to the song as ordinary placements and take
    /// the instance off. The bars sound as they did; the section keeps its other instances.
    pub(crate) fn detach_section(&mut self, section: Id, at: Option<u32>) -> Result<Outcome> {
        let project = self.doc.project();
        let definition = project.section(section).context("Section missing")?.clone();
        let placed = match at {
            Some(step) => self.instance_covering(section, step),
            None => self.instance_in_view(section),
        }
        .with_context(|| format!("'{}' is not placed there", definition.name))?;
        let mut next_id = self.doc.fresh_ids(1)?[0];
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
                let whole = played.placement.as_ref();
                let mut placement =
                    whole.trimmed(played.from - whole.start_step, played.until - played.from);
                placement.id = next_id;
                next_id += 1;
                // What the song had under it was not heard; this takes its place.
                crate::overrides::apply_placement_span_with_id(
                    &mut placements,
                    placement,
                    &mut next_id,
                );
                written = true;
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
        let left = project.instances_of(section).len() - 1;
        let out = self.apply(Action::Transaction { edits })?;
        self.status = format!(
            "{} are the song's own again · {} is placed {left} time{}",
            {
                let mut bars = placed.bars_label();
                if let Some(first) = bars.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                bars
            },
            definition.name,
            if left == 1 { "" } else { "s" },
        );
        Ok(out)
    }

    /// `tl`: loop the section under the Arrange cursor.
    pub(super) fn loop_section_at_cursor(&mut self) -> Result<Outcome> {
        let section = self
            .section_at_cursor()
            .context("No section under the cursor · press nt to add one")?;
        let out = self.activate_loop(section.region())?;
        if self.live.pending_timeline().is_none() {
            self.status = format!("Looping {}", section.name);
        }
        Ok(out)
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
        proj.title = "Bank Test".into();
        proj.bars = section_count.max(4) * 2;
        for i in 0..lane_count {
            proj.lanes.push(cadence_core::material::Lane {
                id: 100 + i as Id,
                name: format!("Lane {}", i + 1),
                placements: Vec::new(),
                parts: Vec::new(),
            });
        }
        for i in 0..section_count {
            proj.sections
                .push(Section::new(200 + i as Id, format!("Sec {}", i + 1), 32));
            proj.instances.push(SectionInstance {
                id: 400 + i as Id,
                section: 200 + i as Id,
                start_step: (i as u32) * 32,
                overrides: Vec::new(),
            });
        }
        let io = std::sync::Arc::new(crate::MemoryHostIo::new("/workspace"));
        App::new_with_host_io(proj, PathBuf::from("/workspace/bank-test.json"), io).unwrap()
    }

    #[test]
    fn bank_2_sections_align_badges_keys_and_never_leak_bank_1_slots() {
        let mut app = app_with_sections_and_lanes(12, 2);
        app.press_keys(["z", "2"]).unwrap(); // Arrange + Bank visible
        app.press_keys(["g", "j"]).unwrap(); // Enter Jam mode

        let snap = AudioSnapshot::default();

        // Bank 1: Arrange badges 1..10 with '1'..='0', 11..12 with None; Bank/Jam HUD show 1..10.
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
        assert_eq!(app.clamped_bank(), 1);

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
        assert_eq!(app.arrange_ui.step, 10 * 32);
        app.press_keys(["2"]).unwrap();
        assert_eq!(app.arrange_ui.step, 11 * 32);

        // Pressing '3' on Bank 2 MUST fail cleanly instead of jumping to Sec 3 from Bank 1!
        let err = app
            .number_key('3')
            .expect_err("empty Bank 2 slot must not leak Bank 1 Sec 3");
        assert!(format!("{err:#}").contains("No section on 3"));
        assert_eq!(app.arrange_ui.step, 11 * 32);

        // Absolute MIDI/ProgramChange jump (index 0 = Sec 1, index 11 = Sec 12) stays bank-independent.
        app.trigger_section_jump(0).unwrap();
        assert_eq!(app.arrange_ui.step, 0);
        app.trigger_section_jump(11).unwrap();
        assert_eq!(app.arrange_ui.step, 11 * 32);
    }

    #[test]
    fn bank_2_for_many_lanes_with_few_sections_keeps_bank_1_sections_accessible() {
        let mut app = app_with_sections_and_lanes(4, 12);
        app.press_keys(["g", "j", "Tab"]).unwrap();
        assert_eq!(app.clamped_bank(), 1);
        assert_eq!(app.effective_bank_sections().len(), 4);

        app.press_keys(["4"]).unwrap();
        assert_eq!(app.arrange_ui.step, 3 * 32);

        let err = app
            .number_key('5')
            .expect_err("slot 5 beyond 4 sections must report missing");
        assert!(format!("{err:#}").contains("No section on 5"));
    }

    #[test]
    fn bank_2_for_many_sections_with_few_lanes_keeps_bank_1_lanes_accessible() {
        let mut app = app_with_sections_and_lanes(12, 4);
        app.press_keys(["g", "b"]).unwrap();
        app.press_keys(["g", "j", "Tab"]).unwrap();
        assert_eq!(app.clamped_bank(), 1);
        assert!(app.bank_lanes().is_empty());
        assert_eq!(app.play_bank_lanes().len(), 4);

        let snap = AudioSnapshot::default();
        let frame = app.frame_view(&snap, "");
        let hud = frame.jam_hud.expect("Jam HUD on Bank 2");
        assert_eq!(hud.lanes.len(), 4);
        assert_eq!(hud.lanes[0].0, 'q');
        assert_eq!(hud.lanes[3].0, 'r');

        let bank = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Bank(v) => Some(v),
                _ => None,
            })
            .expect("Bank deck");
        assert_eq!(bank.lanes.len(), 4);
        assert_eq!(bank.lanes[0].key_char, Some('q'));
        assert_eq!(bank.lanes[3].key_char, Some('r'));

        app.open_lane_layer('r').unwrap();
        assert_eq!(app.lane_layer(), Some(app.project().lanes[3].id));
        let err = app
            .open_lane_layer('t')
            .expect_err("slot t beyond 4 lanes must report missing");
        assert!(format!("{err:#}").contains("No lane on t"));
    }

    #[test]
    fn bank_deck_selection_and_badges_stay_aligned_across_bank_2_lanes() {
        let mut app = app_with_sections_and_lanes(4, 12);
        app.press_keys(["g", "b"]).unwrap();
        let snap = AudioSnapshot::default();

        // Jump to the last lane (Lane 12, index 11) in Bank 1 Normal mode.
        app.press_keys(["G"]).unwrap();
        assert_eq!(app.view_state.bank_lane_idx, 11);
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

        // Move up one lane to Lane 11 (index 10) and switch to Bank 2 in Jam Mode.
        app.press_keys(["k"]).unwrap();
        assert_eq!(app.view_state.bank_lane_idx, 10);
        app.press_keys(["g", "j", "Tab"]).unwrap();
        assert_eq!(app.clamped_bank(), 1);
        assert_eq!(app.play_bank_lanes().len(), 2);

        let frame2 = app.frame_view(&snap, "");
        let bank2 = frame2
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Bank(v) => Some(v),
                _ => None,
            })
            .expect("Bank deck on Bank 2");
        assert_eq!(bank2.lanes.len(), 12);
        assert_eq!(bank2.selected_lane_idx, 10);
        assert_eq!(bank2.lanes[0].key_char, None);
        assert_eq!(bank2.lanes[9].key_char, None);
        assert_eq!(bank2.lanes[10].key_char, Some('q'));
        assert_eq!(bank2.lanes[11].key_char, Some('w'));

        let hud2 = frame2.jam_hud.expect("Jam HUD on Bank 2");
        assert_eq!(hud2.lanes.len(), 2);
        assert_eq!(hud2.lanes[0].0, 'q');
        assert_eq!(hud2.lanes[0].1, "Lane 11");
        assert_eq!(hud2.lanes[1].0, 'w');
        assert_eq!(hud2.lanes[1].1, "Lane 12");

        // Bank 2 slot 'q' targets Lane 11; empty Bank 2 slot 'e' must not leak Bank 1 Lane 3!
        app.open_lane_layer('q').unwrap();
        assert_eq!(app.lane_layer(), Some(app.project().lanes[10].id));
        let err = app
            .open_lane_layer('e')
            .expect_err("empty Bank 2 lane slot must not leak Bank 1 Lane 3");
        assert!(format!("{err:#}").contains("No lane on e"));
    }
}
