//! Section keys: the number row in Jam, and Alt with a digit everywhere, move
//! the song (or its loop) to a section through `Change::Timeline` on `Performance`.
//!
//! Stopped: immediate remap at `now` + Arrange cursor move.
//! Playing: lands at the end of the current section or loop pass (or next launch
//! boundary outside any section); pressing the same key again brings it forward
//! to the next launch boundary; Backspace cancels; Home clears.
use super::*;
use crate::document::TransactionIds;
use cadence_core::material::{BlockKind, InstanceAt, Item, PlayedKind, Section, SectionInstance};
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

/// Move kept music (or kept silence on a muted/empty lane) that lies over a section's items
/// up into the covering instance's overrides.
///
/// A keep writes what was heard onto the song's lane. Where a section, or one of its
/// instances, already occupies that lane, the song is not heard there, so kept placements
/// become that instance's own `Item::Play` overrides (taken off the song) and kept gaps
/// over a section's `Item::Play` become `Item::Silence` overrides. Handles signed item
/// starts (pickups and tails). Returns how many overrides were written.
pub(crate) fn lift_kept_under_sections(
    project: &Project,
    lane: Id,
    placements: &mut Vec<Placement>,
    instances: &mut [SectionInstance],
    (start, end): (u32, u32),
    ids: &mut TransactionIds,
) -> Result<usize> {
    let mut lifted = 0;
    let keep_start = i64::from(start);
    let keep_end = i64::from(end);
    for instance in instances.iter_mut() {
        let Some(section) = project.section(instance.section) else {
            continue;
        };
        let origin = i64::from(instance.start_step);
        let item_overlap = |item: &Item| -> Option<(u32, u32)> {
            if item.lane() != lane {
                return None;
            }
            let a = (origin + i64::from(item.start_step())).max(keep_start);
            let b = (origin + i64::from(item.start_step()) + i64::from(item.length_steps()))
                .min(keep_end);
            (a < b).then_some((a as u32, b as u32))
        };
        let mut span_from = u32::MAX;
        let mut span_until = 0u32;
        let mut section_play_spans: Vec<(u32, u32)> = Vec::new();
        for item in &section.items {
            if let Some((a, b)) = item_overlap(item) {
                span_from = span_from.min(a);
                span_until = span_until.max(b);
                if item.as_play().is_some() {
                    section_play_spans.push((a, b));
                }
            }
        }
        for item in &instance.overrides {
            if let Some((a, b)) = item_overlap(item) {
                span_from = span_from.min(a);
                span_until = span_until.max(b);
            }
        }
        if span_from >= span_until {
            continue;
        }
        // Extend to the nominal section intersection whenever the instance already covers
        // part of this kept stretch so partial replacements align cleanly to section bounds.
        let nom_from = start.max(instance.start_step);
        let nom_until = end.min(instance.start_step + section.length_steps);
        let (from, until) = if nom_from < nom_until {
            (span_from.min(nom_from), span_until.max(nom_until))
        } else {
            (span_from, span_until)
        };

        let mut kept: Vec<Placement> = placements
            .iter()
            .filter_map(|placement| {
                let p_start = i64::from(placement.start_step);
                let p_end = p_start + i64::from(placement.length_steps);
                let a = p_start.max(i64::from(from));
                let b = p_end.min(i64::from(until));
                (a < b).then(|| placement.trimmed((a - p_start) as u32, (b - a) as u32))
            })
            .collect();
        kept.sort_by_key(|p| p.start_step);

        // Trim/split any existing overrides of this instance on `lane` in `[from, until)`.
        let rel_from = (i64::from(from) - origin) as i32;
        let rel_until = (i64::from(until) - origin) as i32;
        let before_overrides = instance.overrides.clone();
        clear_item_range(&mut instance.overrides, lane, rel_from, rel_until, ids)?;
        let cleared_existing = instance.overrides != before_overrides;

        // Compute uncovered gaps in `[from, until)` where the kept lane was silent/muted.
        let mut gaps: Vec<(u32, u32)> = Vec::new();
        let mut cursor = from;
        for piece in &kept {
            let p_start = piece.start_step as u32;
            let p_end = p_start + piece.length_steps;
            if p_start > cursor {
                gaps.push((cursor, p_start));
            }
            cursor = cursor.max(p_end);
        }
        if cursor < until {
            gaps.push((cursor, until));
        }

        // Write kept `Play` pieces as instance overrides.
        for mut piece in kept {
            piece.id = ids.allocate()?;
            // Retain the heard conductor, including explicit anchors on unfolded loop passes.
            instance
                .overrides
                .push(Item::from_placed(lane, &piece, instance.start_step));
            lifted += 1;
        }

        // Where a kept gap lies over a section `Play` item on this lane, emit `Item::Silence`
        // so the section's item does not leak through the muted/empty passage.
        section_play_spans.sort_unstable();
        let mut silence_spans: Vec<(u32, u32)> = Vec::new();
        for (g0, g1) in gaps {
            for &(s0, s1) in &section_play_spans {
                let a = g0.max(s0);
                let b = g1.min(s1);
                if a < b {
                    if let Some(last) = silence_spans.last_mut().filter(|last| a <= last.1) {
                        last.1 = last.1.max(b);
                    } else {
                        silence_spans.push((a, b));
                    }
                }
            }
        }
        for (a, b) in silence_spans {
            instance.overrides.push(Item::Silence {
                id: ids.allocate()?,
                lane,
                start_step: (i64::from(a) - origin) as i32,
                length_steps: b - a,
            });
            lifted += 1;
        }
        if cleared_existing && lifted == 0 {
            lifted += 1;
        }

        crate::overrides::clear_placement_range(placements, from, until, ids)?;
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

impl App {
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

    /// Activate/inspect a section: focus it inside Score's inline contextual bar and open
    /// the standalone `Orbit` Lens on that section's polyrhythmic rings (`focus = true`
    /// focuses the `Orbit` Lens).
    pub(crate) fn open_section_detail(&mut self, id: Id, focus: bool) {
        let placed = self.resolve_placed_section_for_id(id);
        let section_id = placed.as_ref().map_or(id, |p| p.section);
        let instance_id = placed.as_ref().map(|p| p.instance);
        if let Some(p) = &placed {
            self.set_arrange_cursor(None, p.start_step);
        }
        self.workspace
            .set_score_inline(crate::layout::ScoreInlineFocus::Section(section_id));
        let detail = Detail::Orbit(instance_id);
        if focus {
            self.show_detail(detail);
        } else {
            let prev_focus = self.layout().focus();
            self.show_detail(detail);
            self.focus_tile(prev_focus);
        }
    }

    /// Active Jam/Alt bank index clamped to the project's current bank count.
    pub(crate) fn clamped_bank(&self) -> usize {
        self.input.bank(self.jam_bank_count())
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
        self.placed_section_at(self.workspace.arrange().step)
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
        if self.session.performance().playing {
            let song_len = self.doc.project().arrangement_steps().max(1) as u64;
            self.session
                .performance()
                .timeline()
                .song_step(self.session.performance().next_step, song_len)
                .unwrap_or(u64::from(self.workspace.arrange().step))
        } else {
            u64::from(self.workspace.arrange().step)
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

    pub(super) fn jump_to_section_id(
        &mut self,
        id: Id,
        key_hint: Option<char>,
        boundary: Option<cadence_core::material::Boundary>,
    ) -> Result<Outcome> {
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
            out.merge(stopped);
        }
        let looping = self.playing_loop().is_some();
        let start = u64::from(target.start_step);
        let len = u64::from(target.length_steps);
        let now = self.session.performance().next_step;
        if !self.session.performance().playing {
            let segment =
                Segment::new(now, start, looping.then_some((start, len)), self.end_rule());
            self.session.replace_timeline(
                &self.doc,
                segment,
                &format!("section {}", target.name),
            )?;
            if looping {
                self.session.remember_loop(Some(target.region()));
            }
            self.move_score_cursor(None, target.start_step);
            self.session.seek(now);
            self.feedback.show(target.name.clone());
            out.changed = true;
            out.transport.push(TransportIntent::Seek { step: now });
            return Ok(out);
        }

        let song_len = self.doc.project().arrangement_steps().max(1) as u64;
        let launch_at = self
            .session
            .performance()
            .boundary(
                self.doc.project(),
                boundary.unwrap_or(self.doc.project().timing.launch),
            )?
            .max(now);
        let again = self
            .session
            .performance()
            .pending_timeline()
            .is_some_and(|(_, seg)| {
                seg.song == start && seg.region == looping.then_some((start, len))
            });
        let at = if boundary.is_some() || again {
            launch_at
        } else if looping {
            self.session
                .performance()
                .timeline()
                .pass_end(now, song_len)
                .filter(|&end| end > now)
                .unwrap_or(launch_at)
        } else {
            self.session
                .performance()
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
        self.session
            .schedule_jump(&mut self.doc, segment, format!("section {}", target.name))?;
        if looping {
            self.session.remember_loop(Some(target.region()));
        }
        let bar_map = self.doc.project().bar_map();
        let bar = bar_map.bar_at_step(self.song_position(at)).bar + 1;
        let next_bar = bar_map.bar_at_step(self.song_position(launch_at)).bar + 1;
        self.feedback.show(if boundary.is_some() || again {
            format!("{} at bar {bar}", target.name)
        } else {
            match key_hint {
                Some(key) => format!(
                    "{} at bar {bar} · {key} again for bar {next_bar}",
                    target.name,
                ),
                None => format!("{} at bar {bar} · repeat for bar {next_bar}", target.name,),
            }
        });
        out.changed = true;
        Ok(out)
    }

    pub(crate) fn section_delete_summary(&self, id: Id) -> Result<String> {
        let sec = self.section(id).context("Section missing")?;
        let bar_map = self.doc.project().bar_map();
        let placed: Vec<PlacedSection> = self
            .form()
            .into_iter()
            .filter(|placed| placed.section == id)
            .collect();
        let range = match placed.as_slice() {
            [] => "not placed".to_string(),
            [only] => only.bars_label(&bar_map),
            several => format!("placed {} times", several.len()),
        };
        Ok(format!("Delete section '{}' ({range})?", sec.name))
    }

    pub(crate) fn request_delete_section(&mut self, id: Id) -> Result<Outcome> {
        let msg = self.section_delete_summary(id)?;
        self.open_confirm_overlay(ConfirmAction::DeleteSection(id));
        self.feedback.show(msg);
        Ok(Outcome::default())
    }

    pub(crate) fn delete_section_confirmed(&mut self, id: Id) -> Result<Outcome> {
        let name = self.section(id).context("Section missing")?.name.clone();
        let out = self.commit_edit(Edit::RemoveSection { id })?;
        self.feedback.show(format!("Deleted section '{name}'"));
        Ok(out)
    }

    /// The section's block under the Arrange cursor, with the instance it is seen in.
    pub(crate) fn section_block_at_cursor(&self) -> Option<(Block, InstanceAt)> {
        let block = self.block(self.selected_placement()?)?;
        match block.home {
            Home::Section(at) => Some((block, at)),
            Home::Song | Home::Instance(_) => None,
        }
    }

    /// An instance-owned override block under the Arrange cursor, with its instance.
    pub(crate) fn instance_block_at_cursor(&self) -> Option<(Block, InstanceAt)> {
        let block = self.block(self.selected_placement()?)?;
        match block.home {
            Home::Instance(at) => Some((block, at)),
            Home::Song | Home::Section(_) => None,
        }
    }

    /// Make a section's block (`placement`, or the selected block) this instance's own: a copy
    /// of it as an override (preserving full relative start including negative pickups, phase,
    /// offset, and exceptions), so that edits change this instance and no other.
    pub(crate) fn own_section_block(&mut self, placement: Option<Id>) -> Result<Outcome> {
        let target_id = placement
            .or(self.selected_placement())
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
        let mut own_item = self
            .doc
            .project()
            .section(at.section)
            .and_then(|s| s.items.iter().find(|i| i.id() == target_id))
            .context("Section item missing")?
            .clone();
        let own_id = self.doc.fresh_ids(1)?[0];
        let subject = match &mut own_item {
            Item::Play { placement, .. } => {
                placement.id = own_id;
                self.node_name(placement.node)
            }
            Item::Silence { id, .. } => {
                *id = own_id;
                "Silence".to_string()
            }
        };
        let mut instance = self
            .doc
            .project()
            .instances
            .iter()
            .find(|i| i.id == at.id)
            .context("Section instance missing")?
            .clone();
        instance.overrides.push(own_item);
        let label = format!(
            "{subject} is this {}'s own here · edits stay on this instance · Revert to share with every {}",
            placed.name, placed.name
        );
        let out = self.commit(vec![Edit::PutInstance { instance }], label)?;
        self.workspace.select_placement(Some(own_id));
        self.workspace
            .set_score_inline(crate::layout::ScoreInlineFocus::Placement(own_id));
        self.select_at_cursor();
        Ok(out)
    }

    /// Remove an instance-owned override block (`placement`) so the section's shared block plays
    /// here again.
    pub(crate) fn revert_section_block(&mut self, placement: Id) -> Result<Outcome> {
        let block = self.block(placement).context("Placement missing")?;
        let Home::Instance(at) = block.home else {
            bail!("This block is already shared across the section");
        };
        let placed = self
            .placed_section_of(block.home)
            .context("Section missing")?;
        let lane = block.lane;
        let start_step = block.start_step().max(0) as u32;
        let subject = match &block.kind {
            BlockKind::Play { placement, .. } => self.node_name(placement.node),
            BlockKind::Silence { .. } => "Silence".to_string(),
        };
        let status = format!(
            "Reverted this {}'s {} · every {} plays here again",
            placed.name, subject, placed.name
        );
        let out = self.commit(
            vec![Edit::RemovePlacement { id: placement }],
            status.clone(),
        )?;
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
            .map(cadence_core::material::Played::id);
        if let Some(next_id) = revealed {
            self.workspace.select_placement(Some(next_id));
            self.workspace
                .set_score_inline(crate::layout::ScoreInlineFocus::Placement(next_id));
        }
        self.select_at_cursor();
        self.feedback.show(status);
        Ok(out)
    }

    pub(crate) fn node_name(&self, node: Id) -> String {
        self.node(node)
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

    /// What a status line calls a block that plays `node` and is written to `home`:
    /// `placement` on the song, `Lead in every Verse`, `Lead in this Verse`.
    pub(crate) fn block_name(&self, home: Home, node: Id) -> String {
        let Some(placed) = self.placed_section_of(home) else {
            return "placement".into();
        };
        let whose = if matches!(home, Home::Instance(_)) {
            "this"
        } else {
            "every"
        };
        format!("{} in {whose} {}", self.node_name(node), placed.name)
    }

    /// What a status line calls any `Block` (placed node or explicit silence).
    pub(crate) fn block_label(&self, block: &Block) -> String {
        match &block.kind {
            BlockKind::Play { placement, .. } => self.block_name(block.home, placement.node),
            BlockKind::Silence { .. } => match self.placed_section_of(block.home) {
                Some(placed) => {
                    let whose = if matches!(block.home, Home::Instance(_)) {
                        "this"
                    } else {
                        "every"
                    };
                    format!("Silence in {whose} {}", placed.name)
                }
                None => "silence".into(),
            },
        }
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
        let mut ids = self.doc.transaction_ids();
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
            self.select_at_cursor();
            self.feedback.show(format!(
                "{} already owns everything heard in {}",
                definition.name,
                existing.map_or_else(String::new, |placed| placed.bars_label(&bar_map))
            ));
            return Ok(Outcome::default());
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
        let out = self.commit_transaction(edits)?;
        self.select_at_cursor();
        self.feedback.show(format!(
            "{name} now plays what was at bar {captured_bar} on {lanes_taken} lane{} · placed {instances} time{}",
            if lanes_taken == 1 { "" } else { "s" },
            if instances == 1 { "" } else { "s" },
        ));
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
        let mut ids = self.doc.transaction_ids();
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
        let out = self.commit_transaction(edits)?;
        self.select_at_cursor();
        self.feedback.show(format!(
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
        ));
        Ok(out)
    }

    /// `tl`: loop the section under the Arrange cursor.
    pub(super) fn loop_section_at_cursor(&mut self) -> Result<Outcome> {
        let section = self
            .section_at_cursor()
            .context("No section under the cursor")?;
        let out = self.activate_loop(section.region())?;
        if self.session.performance().pending_timeline().is_none() {
            self.feedback.show(format!("Looping {}", section.name));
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
        app.open_deck(DeckKind::Bank).unwrap();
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
        assert_eq!(app.workspace.arrange().step, 10 * 32);
        app.press_keys(["2"]).unwrap();
        assert_eq!(app.workspace.arrange().step, 11 * 32);

        // Pressing '3' on Bank 2 MUST fail cleanly instead of jumping to Sec 3 from Bank 1!
        let err = app
            .number_key('3')
            .expect_err("empty Bank 2 slot must not leak Bank 1 Sec 3");
        assert!(format!("{err:#}").contains("No section on 3"));
        assert_eq!(app.workspace.arrange().step, 11 * 32);

        // Absolute MIDI/ProgramChange jump (index 0 = Sec 1, index 11 = Sec 12) stays bank-independent.
        app.trigger_section_jump(0).unwrap();
        assert_eq!(app.workspace.arrange().step, 0);
        app.trigger_section_jump(11).unwrap();
        assert_eq!(app.workspace.arrange().step, 11 * 32);
    }

    #[test]
    fn bank_2_for_many_lanes_with_few_sections_keeps_bank_1_sections_accessible() {
        let mut app = app_with_sections_and_lanes(4, 12);
        app.press_keys(["Ctrl+j", "Tab"]).unwrap();
        assert_eq!(app.clamped_bank(), 1);
        assert_eq!(app.effective_bank_sections().len(), 4);

        app.press_keys(["4"]).unwrap();
        assert_eq!(app.workspace.arrange().step, 3 * 32);

        let err = app
            .number_key('5')
            .expect_err("slot 5 beyond 4 sections must report missing");
        assert!(format!("{err:#}").contains("No section on 5"));
    }

    #[test]
    fn bank_2_for_many_sections_with_few_lanes_keeps_bank_1_lanes_accessible() {
        let mut app = app_with_sections_and_lanes(12, 4);
        app.press_keys(["g", "w"]).unwrap();
        app.press_keys(["Ctrl+j", "Tab"]).unwrap();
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
        assert_eq!(bank.section_bank, 1);
        assert_eq!(bank.section_bank_count, 2);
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
        app.press_keys(["g", "w"]).unwrap();
        let snap = AudioSnapshot::default();

        // Select the last lane (Lane 12, index 11) in Bank 1.
        app.select_bank_slot(11, 0);
        assert_eq!(app.bank_ui().lane_index(), 11);
        // Open Bank deck so Bank 1/2 sections are projected alongside Arrange, then enter Jam.
        app.open_deck(DeckKind::Bank).unwrap();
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
        app.select_bank_slot(10, 0);
        assert_eq!(app.bank_ui().lane_index(), 10);
        app.press_keys(["Ctrl+j", "Tab"]).unwrap();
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
        let silence = |start_step| Action::SilenceLane {
            lane,
            start_step,
            length_steps: 8,
            section: Some(section),
            instance: None,
        };
        let revision = app.revision();
        let error = app.apply(silence(8)).unwrap_err();
        assert!(error.to_string().contains("identity space exhausted"));
        assert_eq!(app.project(), &project);
        assert_eq!(app.revision(), revision);

        app.apply(silence(0)).unwrap();
        assert_eq!(app.project().max_id(), Id::MAX);
        // Removing the exact span needs no ID, and its retired ID stays retired.
        app.apply(silence(0)).unwrap();
        assert_eq!(app.project().sections[0].items.len(), 1);
        assert!(app.apply(silence(0)).is_err());
    }

    #[test]
    fn capture_section_sets_own_context_so_pickups_read_section_conductor() {
        let mut app = App::new_in_memory(Project::empty(), "capture_own.json".into()).unwrap();
        app.apply(Action::SetBars { bars: 16 }).unwrap();
        app.apply(Action::SetKey {
            root_midi: 60,
            scale: vec![0, 2, 4, 5, 7, 9, 11],
        })
        .unwrap();
        app.apply(Action::PlacedLane {
            name: "Lead".into(),
            sound: crate::action::PlacedSound::New(crate::drafts::SoundChoice::Template(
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
        let lead_lane = app.project().lanes[0].id;
        app.apply(Action::CreateSection {
            name: "Chorus".into(),
            start_step: 128,
            length_steps: 128,
        })
        .unwrap();
        let chorus_id = app.project().sections[0].id;
        app.apply(Action::SetSectionKey {
            section: chorus_id,
            key: Some(cadence_core::material::Key {
                root_midi: 65,
                scale: vec![0, 2, 4, 5, 7, 9, 11],
            }),
        })
        .unwrap();

        app.apply(Action::CaptureSection {
            section: chorus_id,
            at_step: Some(128),
        })
        .unwrap();
        let captured = app.project().sections[0].items[0]
            .as_play()
            .expect("captured Play item");
        assert_eq!(captured.context, ContextMode::Own);

        // Slide the captured Chorus block 4 steps earlier into pickup territory (bar 8.4, step 124).
        let sec_item_id = captured.id;
        app.open_deck(DeckKind::Arrange).unwrap();
        app.set_arrange_cursor(Some(lead_lane), 128);
        assert_eq!(app.selected_placement(), Some(sec_item_id));
        app.apply_pointer_op(crate::pointer::DragOp::MoveArrangePlacement {
            lane_id: lead_lane,
            placement_id: sec_item_id,
            new_start_step: 124,
        })
        .unwrap();
        assert_eq!(app.project().sections[0].items[0].start_step(), -4);

        let compiled = app.compiled_project();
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
