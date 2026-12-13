//! Transcribe selected take intervals against a candidate Score.
use super::{apply_placement_span, clear_placement_range};
use crate::document::TransactionIds;
use crate::Document;
use anyhow::{ensure, Context, Result};
use cadence_core::live::PerformanceState;
use cadence_core::material::{
    ConductorAnchor, ContextMode, Edit, Id, Lane, Node, NodeOverrideScope, Override, PhaseMode,
    Placement, Played, Project, SectionInstance, Sheets, SoundingNote, MAX_BARS, MAX_NAME_LEN,
    MAX_NODES, MAX_PLACEMENTS,
};
use cadence_core::music::EndRule;
use cadence_core::params::{ParamRef, VoiceSlotParam};
use cadence_core::take::TakeReview;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

/// A stretch on which the transport, heard song and destination advance together.
#[derive(Clone, Copy)]
struct Passage {
    transport: u64,
    song: u32,
    dest: u32,
    len: u32,
}

impl Passage {
    fn head(&self, len: u32) -> Self {
        Self { len, ..*self }
    }

    fn advance(&mut self, len: u32) {
        self.transport += u64::from(len);
        self.song += len;
        self.dest += len;
        self.len -= len;
    }

    fn destination(&self) -> Range<u32> {
        self.dest..self.dest + self.len
    }
}

/// Sheet and conductor changes persist across launches and controller events.
/// Rebuild this projection only when the recorded project itself changes.
struct HeardScore<'a> {
    sheets: Sheets<'a>,
    edges: Vec<u32>,
    song_len: u64,
}

impl<'a> HeardScore<'a> {
    fn new(project: &'a Project) -> Self {
        let mut edges: Vec<_> = project
            .placed_sections()
            .flat_map(|(instance, section)| {
                [
                    instance.start_step,
                    instance.start_step + section.length_steps,
                ]
            })
            .collect();
        edges.sort_unstable();
        edges.dedup();
        Self {
            sheets: project.sheets(),
            edges,
            song_len: project.arrangement_steps() as u64,
        }
    }

    fn record(
        &self,
        state: &PerformanceState,
        passage: Passage,
        targets: &mut [KeptLane<'_>],
        resolver: &mut KeepResolver<'_>,
    ) -> Result<()> {
        for lane in &state.project.lanes {
            let heard = self.sheets.lane(lane.id);
            if let Some(target) = targets
                .iter_mut()
                .find(|target| target.source.id == lane.id)
            {
                target.record(state, heard, passage, resolver)?;
            } else {
                let active = state.active.iter().any(|entry| entry.lane == lane.id);
                let placed = heard.iter().any(|piece| {
                    piece.from < passage.song + passage.len
                        && piece.until > passage.song
                        && piece.as_play().is_some()
                });
                ensure!(
                    !state.flags.lane_enabled(lane.id) || !(active || placed),
                    "Cannot keep take because its sounding lane '{}' is missing",
                    lane.name
                );
            }
        }
        Ok(())
    }

    fn next_boundary(&self, song: u64) -> Option<u64> {
        self.edges
            .get(self.edges.partition_point(|&edge| u64::from(edge) <= song))
            .copied()
            .map(u64::from)
    }
}

/// A loop unfolds sequentially at the edit cursor. Ordinary playback returns
/// to the source song position, even across an end-of-song wrap.
struct Destination {
    loop_cursor: u64,
    limit: u64,
}

impl Destination {
    fn next(
        &mut self,
        state: &PerformanceState,
        heard: &HeardScore<'_>,
        transport: Range<u64>,
    ) -> Result<Option<Passage>> {
        // Without a recorded segment only live launches sounded. There is no
        // Score position at which to restore the other lanes' silence.
        let seg = state.timeline.context(
            "Cannot keep this passage without a recorded Score timeline. Render the take as audio.",
        )?;
        let song_len = heard.song_len;
        let from = transport.start;
        let song = match seg.song_step(from, song_len) {
            Some(song) => song,
            None if seg.end == EndRule::Continue => seg
                .song_step_unbounded(from)
                .context("Invalid take timeline")?,
            None => return Ok(None),
        };
        let until = seg
            .pass_end(from, song_len)
            .map_or(transport.end, |end| end.min(transport.end));
        let dest = if seg.region.is_some() {
            self.loop_cursor
        } else {
            song
        };
        // A section-relative clock can restart in the middle of a held launch.
        let len = heard
            .next_boundary(song)
            .map_or(until - from, |edge| (until - from).min(edge - song));
        ensure!(
            len > 0 && dest.saturating_add(len) <= self.limit,
            "Kept range exceeds the {MAX_BARS}-bar arrangement limit"
        );
        if seg.region.is_some() {
            self.loop_cursor += len;
        }
        Ok(Some(Passage {
            transport: from,
            song: u32::try_from(song).context("Take song step out of range")?,
            dest: dest as u32,
            len: len as u32,
        }))
    }
}

/// An instance anchor selects a conductor, but a harmony curve still advances
/// at the destination step. Check only moved or musically changed passages.
/// A repeated write to a song position supersedes its earlier reading.
#[derive(Default)]
struct ConductorCheck {
    // Indexed by destination step, bounded by the same song limit as Destination.
    readings: Vec<Option<(u64, u32)>>,
}

impl ConductorCheck {
    fn observe(&mut self, passage: Passage, material_changed: bool) {
        let start = passage.dest as usize;
        let end = start + passage.len as usize;
        if !material_changed && passage.song == passage.dest {
            if let Some(tail) = self.readings.get_mut(start..) {
                tail.iter_mut()
                    .take(passage.len as usize)
                    .for_each(|r| *r = None);
            }
            return;
        }
        if end > self.readings.len() {
            self.readings.resize(end, None);
        }
        for (i, reading) in self.readings[start..end].iter_mut().enumerate() {
            *reading = Some((passage.transport + i as u64, passage.song + i as u32));
        }
    }

    fn verify(self, project: &Project, edits: &[Edit], review: &TakeReview) -> Result<()> {
        if self.readings.iter().all(Option::is_none) {
            return Ok(());
        }
        let mut candidate = Cow::Borrowed(project);
        if !edits.is_empty() {
            candidate.to_mut().apply_transaction_validated(edits)?;
        }
        let destination = candidate.sheets();
        let mut source: Option<(&Project, Sheets<'_>)> = None;
        let mut heard = Vec::new();
        let mut kept = Vec::new();
        for (dest, reading) in self.readings.into_iter().enumerate() {
            let Some((transport, song)) = reading else {
                continue;
            };
            let state = review.state_at(transport);
            let recorded = state.project.as_ref();
            if source
                .as_ref()
                .is_some_and(|(owner, _)| !std::ptr::eq(*owner, recorded))
            {
                source = None;
            }
            let (_, sheets) = source.get_or_insert_with(|| (recorded, recorded.sheets()));
            for lane in &recorded.lanes {
                if !state.flags.lane_enabled(lane.id) {
                    continue;
                }
                // Live rides stay in the take. Compare the placement content
                // that Keep can actually author, using the compiler's note queries.
                if let Some(active) = state.active.iter().find(|o| o.lane == lane.id) {
                    let clock = |at| active.pattern_time_in(recorded, at, state.timeline);
                    heard = recorded.node_notes_at(
                        lane,
                        active.entry.node,
                        &Default::default(),
                        ContextMode::Follow,
                        None,
                        u64::from(song),
                        clock(transport).context("Missing take launch clock")?,
                        transport.checked_sub(1).and_then(clock),
                        &[],
                    )?;
                } else {
                    placement_notes(recorded, sheets, lane, song, &mut heard)?;
                }
                let Some(target) = candidate.lane(lane.id) else {
                    continue;
                };
                placement_notes(&candidate, &destination, target, dest as u32, &mut kept)?;
                ensure!(heard == kept,
                    "Cannot keep '{}' at step {} with the destination conductor. Choose a matching passage or render the take as audio.",
                    lane.name, dest + 1);
            }
        }
        Ok(())
    }
}

fn placement_notes(
    project: &Project,
    sheets: &Sheets<'_>,
    lane: &Lane,
    step: u32,
    out: &mut Vec<SoundingNote>,
) -> Result<()> {
    out.clear();
    if let Some(piece) = sheets.at(lane.id, u64::from(step)) {
        if let Some(placement) = piece.as_play() {
            project.placement_notes_at(
                lane,
                placement,
                piece.instance,
                piece.from,
                step,
                &[],
                out,
            )?;
        }
    }
    Ok(())
}

pub(super) fn plan(
    doc: &Document,
    cursor: u32,
    review: &TakeReview,
    range: Range<u64>,
) -> Result<Vec<Edit>> {
    let project = doc.authored_project();
    let meter = project.bar_map();
    let mut destination = Destination {
        loop_cursor: meter.snap_bar_down(u64::from(cursor)),
        limit: meter.bar_start(MAX_BARS),
    };
    let mut resolver = KeepResolver::new(project, doc.transaction_ids());
    let original = project.sheets();
    let mut lanes: Vec<_> = project
        .lanes
        .iter()
        .map(|lane| KeptLane::new(lane, &original))
        .collect();
    let mut max_end = meter.bar_start(project.bars.get());
    let mut conductor = ConductorCheck::default();
    let states = review.states();
    let mut at = range.start;
    let mut state_index = states
        .partition_point(|(step, _)| *step <= at)
        .saturating_sub(1);
    let mut score = HeardScore::new(&states[state_index].1.project);
    let mut material_changed =
        crate::follow::material_changed(&states[state_index].1.project, project);
    while at < range.end {
        let state = &states[state_index].1;
        // Live rides are journal data. A ride point alone does not split
        // every audible placement or trigger another sheet projection.
        let mut next_index = state_index + 1;
        while let Some((_, next)) = states.get(next_index) {
            if !std::sync::Arc::ptr_eq(&state.project, &next.project)
                || state.timeline != next.timeline
                || state.active != next.active
                || state.flags != next.flags
            {
                break;
            }
            next_index += 1;
        }
        let stop = states
            .get(next_index)
            .map_or(range.end, |(step, _)| range.end.min(*step));
        while at < stop {
            let Some(passage) = destination.next(state, &score, at..stop)? else {
                break;
            };
            score.record(state, passage, &mut lanes, &mut resolver)?;
            conductor.observe(passage, material_changed);
            max_end = max_end.max(u64::from(passage.dest + passage.len));
            at += u64::from(passage.len);
        }
        at = stop;
        if at < range.end {
            state_index = next_index;
            let next = &states[state_index].1;
            if !std::sync::Arc::ptr_eq(&state.project, &next.project) {
                score = HeardScore::new(&next.project);
                material_changed = crate::follow::material_changed(&next.project, project);
                resolver.resolved.clear();
            }
        }
    }

    let mut edits = Vec::new();
    if max_end > meter.bar_start(project.bars.get()) {
        edits.push(Edit::SetBars {
            bars: meter.bars_covering(max_end),
        });
    }
    edits.extend(
        resolver
            .created_nodes
            .into_iter()
            .map(|(_, node)| Edit::PutNode { node }),
    );
    let mut instances = project.instances.clone();
    for lane in lanes {
        if let Some(edit) = lane.finish(project, &mut instances, &mut resolver.ids)? {
            edits.push(edit);
        }
    }
    edits.extend(crate::sections::changed_instances(project, instances));
    conductor.verify(project, &edits, review)?;
    Ok(edits)
}

struct KeptLane<'a> {
    source: &'a Lane,
    original: &'a Sheets<'a>,
    placements: Vec<Placement>,
    lift_ranges: Vec<Range<u32>>,
}

impl<'a> KeptLane<'a> {
    fn new(source: &'a Lane, original: &'a Sheets<'a>) -> Self {
        Self {
            source,
            original,
            placements: source.placements.clone(),
            lift_ranges: Vec::new(),
        }
    }

    fn finish(
        mut self,
        project: &Project,
        instances: &mut [SectionInstance],
        ids: &mut TransactionIds,
    ) -> Result<Option<Edit>> {
        // Merge touching writes before lifting them into the destination visits.
        self.lift_ranges.sort_unstable_by_key(|span| span.start);
        self.lift_ranges.dedup_by(|next, previous| {
            if next.start <= previous.end {
                previous.end = previous.end.max(next.end);
                return true;
            }
            false
        });
        for span in self.lift_ranges {
            crate::sections::lift_kept_under_sections(
                project,
                self.source.id,
                &mut self.placements,
                instances,
                (span.start, span.end),
                ids,
            )?;
        }
        Ok(
            (self.placements != self.source.placements).then(|| Edit::PutLane {
                lane: Lane {
                    placements: self.placements,
                    ..self.source.clone()
                },
            }),
        )
    }

    fn record(
        &mut self,
        state: &PerformanceState,
        played: &[Played<'_>],
        mut passage: Passage,
        resolver: &mut KeepResolver<'_>,
    ) -> Result<()> {
        let id = self.source.id;
        if !state.flags.lane_enabled(id) {
            return self.silence(passage, resolver);
        }
        if let Some(active) = state.active.iter().find(|entry| entry.lane == id) {
            return self.launch(state, active, passage, resolver);
        }
        // A journal interval can contain any number of changes on this lane.
        // Read the exact audible stretches, including holes between them.
        let first = played.partition_point(|piece| piece.until <= passage.song);
        for piece in &played[first..] {
            if piece.from >= passage.song + passage.len {
                break;
            }
            if piece.from > passage.song {
                let gap = piece.from - passage.song;
                self.silence(passage.head(gap), resolver)?;
                passage.advance(gap);
            }
            let len = passage.len.min(piece.until - passage.song);
            let span = passage.head(len);
            self.authored(state, piece, span, resolver)?;
            passage.advance(len);
        }
        if passage.len > 0 {
            self.silence(passage, resolver)?;
        }
        Ok(())
    }

    fn authored(
        &mut self,
        state: &PerformanceState,
        piece: &Played<'_>,
        span: Passage,
        resolver: &mut KeepResolver<'_>,
    ) -> Result<()> {
        let original = self.original.at(self.source.id, u64::from(span.dest));
        let untouched = !self
            .lift_ranges
            .iter()
            .any(|range| range.start < span.dest + span.len && span.dest < range.end);
        let same = span.dest == span.song
            && untouched
            && original.is_some_and(|old| {
                old.covers(u64::from(span.dest + span.len - 1))
                    && old.kind == piece.kind
                    && old.instance == piece.instance
            });
        let Some(placement) = piece.as_play() else {
            return if same {
                Ok(())
            } else {
                self.silence(span, resolver)
            };
        };
        let anchor =
            state
                .project
                .conductor_owner(u64::from(span.song), placement.context, piece.instance);
        let scope = state.project.override_scope_for(anchor);
        let resolved = resolver.resolve_node(placement.node, &state.project, scope)?;
        if same && resolved == placement.node {
            // Preserving identity also preserves pins, automation and macro bindings.
            return Ok(());
        }
        ensure_unbound(&state.project, placement.id)?;
        let skip = (i64::from(span.song) - i64::from(placement.start_step)) as u32;
        let mut kept = placement.trimmed(skip, span.len);
        kept.id = resolver.ids.allocate()?;
        kept.node = resolved;
        kept.start_step = span.dest as i32;
        if kept.phase == PhaseMode::Song {
            kept.offset_steps += span.song as i32 - span.dest as i32;
        }
        if let ConductorAnchor::Instance(owner) = anchor {
            if kept.context == ContextMode::Own || span.song != span.dest {
                kept.context = ContextMode::Instance(owner.id);
            }
        }
        self.write(kept, resolver)
    }

    fn launch(
        &mut self,
        state: &PerformanceState,
        active: &Override,
        span: Passage,
        resolver: &mut KeepResolver<'_>,
    ) -> Result<()> {
        let anchor = state.project.conductor_at(u64::from(span.song));
        let node = resolver.resolve_node(
            active.entry.node,
            &state.project,
            state.project.override_scope_for(anchor),
        )?;
        let time = active
            .pattern_time_in(&state.project, span.transport, state.timeline)
            .context("Take override has no clock at the selected position")?;
        let mut kept = Placement::new(resolver.ids.allocate()?, node, span.dest as i32, span.len);
        if let ConductorAnchor::Instance(owner) = anchor {
            if span.song != span.dest {
                kept.context = ContextMode::Instance(owner.id);
            }
        }
        if active.entry.phase == PhaseMode::Restart {
            kept.phase = PhaseMode::Restart;
        }
        let origin = kept.pattern_time(i64::from(span.dest));
        kept.offset_steps =
            i32::try_from(time - origin).context("Take override phase offset out of range")?;
        self.write(kept, resolver)
    }

    fn replace(&mut self, range: Range<u32>, project: &Project) -> Result<()> {
        // Splitting an automated destination would detach its bindings.
        for placement in &self.source.placements {
            if placement.start_step < range.end as i32
                && placement
                    .end_step()
                    .is_some_and(|end| end > range.start as i32)
            {
                ensure_unbound(project, placement.id)?;
            }
        }
        for instance in &project.instances {
            for item in instance
                .overrides
                .iter()
                .filter(|item| item.lane() == self.source.id)
            {
                let from = i64::from(instance.start_step) + i64::from(item.start_step());
                if from < i64::from(range.end)
                    && from + i64::from(item.length_steps()) > i64::from(range.start)
                {
                    ensure_unbound(project, item.id())?;
                }
            }
        }
        self.lift_ranges.push(range);
        Ok(())
    }

    fn silence(&mut self, passage: Passage, resolver: &mut KeepResolver<'_>) -> Result<()> {
        let range = passage.destination();
        self.replace(range.clone(), resolver.base_project)?;
        clear_placement_range(
            &mut self.placements,
            range.start,
            range.end,
            &mut resolver.ids,
        )
    }

    fn write(&mut self, kept: Placement, resolver: &mut KeepResolver<'_>) -> Result<()> {
        let start = kept.start_step as u32;
        self.replace(start..start + kept.length_steps, resolver.base_project)?;
        apply_placement_span(&mut self.placements, kept, &mut resolver.ids)?;
        ensure!(
            self.placements.len() <= MAX_PLACEMENTS,
            "Too many kept placements on this lane"
        );
        Ok(())
    }
}

fn ensure_unbound(project: &Project, placement: Id) -> Result<()> {
    ensure!(
        !VoiceSlotParam::ALL
            .iter()
            .any(|&slot| project.is_driven(ParamRef::Placement { placement, slot })),
        "Keeping this range would detach a pin, curve or macro from placement {placement}"
    );
    Ok(())
}

struct KeepResolver<'a> {
    base_project: &'a Project,
    ids: TransactionIds,
    created_nodes: Vec<(Id, Node)>,
    resolved: HashMap<(Id, Option<NodeOverrideScope>), Id>,
}

impl<'a> KeepResolver<'a> {
    fn new(base_project: &'a Project, ids: TransactionIds) -> Self {
        Self {
            base_project,
            ids,
            created_nodes: Vec::new(),
            resolved: HashMap::new(),
        }
    }

    fn resolve_node(
        &mut self,
        orig_id: Id,
        state_project: &Project,
        scope: Option<NodeOverrideScope>,
    ) -> Result<Id> {
        if let Some(id) = self.resolved.get(&(orig_id, scope)) {
            return Ok(*id);
        }
        let (source, _) = state_project.resolve_node_override(scope, orig_id);
        let state_node = state_project
            .node(source)
            .with_context(|| format!("Take references missing node {orig_id}"))?;
        for src in state_node.body.source_ids() {
            self.resolve_node(src, state_project, scope)?;
        }
        let body = state_node
            .body
            .remap_sources(|id| self.resolved[&(id, scope)]);
        let (current, _) = self.base_project.resolve_node_override(scope, orig_id);
        let resolved = if current == source
            && self
                .base_project
                .node(current)
                .is_some_and(|n| n.body == body)
        {
            orig_id
        } else if let Some((_, node)) = self
            .created_nodes
            .iter()
            .find(|(id, node)| *id == source && node.body == body)
        {
            node.id
        } else {
            ensure!(
                self.created_nodes.len() < MAX_NODES,
                "Too many distinct material definitions in the kept range"
            );
            let id = self.ids.allocate()?;
            let name = state_node.name_str().map(|orig_name| {
                let base_name = format!("{orig_name} take");
                crate::unique_name(
                    &base_name,
                    self.base_project
                        .nodes
                        .iter()
                        .chain(self.created_nodes.iter().map(|(_, node)| node))
                        .filter_map(|n| n.name_str()),
                    Some(MAX_NAME_LEN),
                )
            });
            self.created_nodes.push((source, Node { id, name, body }));
            id
        };
        self.resolved.insert((orig_id, scope), resolved);
        Ok(resolved)
    }
}
