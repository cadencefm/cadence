//! A Score lens owns a song position, an occurrence and a marquee. Caches
//! follow the document revision and stay out of layout and navigation copies.
use super::{DeckKind, ScoreLensState, Target, TileId, Workspace};
use crate::arrangement::ArrangeVisibleGroup;
use crate::layout::{MaterialOccurrence, ScoreInlineFocus};
mod marquee;
use crate::view::{compute_placement_density_bins, PlacementDensityBins};
use crate::{ArrangeView, Document, Id, LiveFlags, Project, RackRef};
use anyhow::{Context, Result};
use cadence_core::arrangement_view::{self, ArrangementInspection, ArrangementNote, EventKey};
use cadence_core::material::{Block, Lane, Section, SectionInstance};
use cadence_core::params::EntityRef;
pub use marquee::ArrangeSelection;
pub(crate) use marquee::ScoreRange;
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct ScoreCache {
    density: RefCell<Density>,
    inspection: RefCell<Option<CachedArrangementInspection>>,
}

#[derive(Default)]
struct Density {
    revision: Option<u64>,
    entries: HashMap<(Id, u32), PlacementDensityBins>,
}

struct CachedArrangementInspection {
    revision: u64,
    key: EventKey,
    flags: LiveFlags,
    result: std::result::Result<ArrangementInspection, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArrangeUiState {
    pub view: ArrangeView,
    pub step: u32,
    pub event: Option<EventKey>,
    pub pitch_anchor: Option<u8>,
    pub folded_racks: BTreeSet<Id>,
    pub(crate) inspect_scroll_offset: Option<usize>,
    pub(crate) source_cursor: usize,
    pub(super) lane: Option<Id>,
    pub(super) placement: Option<Id>,
    selection: Arc<ArrangeSelection>,
}

pub(super) fn block_at(project: &Project, lane: Option<Id>, step: u32, id: Id) -> Option<Block> {
    let view = lane
        .and_then(|lane| {
            project
                .sheets()
                .at(lane, u64::from(step))
                .filter(|p| p.id() == id)
                .and_then(|p| p.instance.map(|i| i.id))
        })
        .or_else(|| {
            project
                .instance_at(u64::from(step))
                .map(|(instance, _)| instance.id)
        });
    project.block(id, view)
}

impl crate::App {
    pub(crate) fn active_orbit_instance_id(&self) -> Option<Id> {
        self.workspace().score_state().orbit_visit(self.project())
    }
}

impl ScoreLensState {
    /// The clip, lane or section this Score addresses. Its bar describes this object and
    /// its verbs act on it.
    pub(crate) fn addressed(&self, project: &Project) -> Option<EntityRef> {
        let clip = || {
            self.block_in_view(project)
                .map(|b| EntityRef::Placement(b.id()))
        };
        let lane = || self.lane_in_view(project).map(|l| EntityRef::Lane(l.id));
        let section = || {
            self.visit_in_view(project)
                .map(|(_, section)| EntityRef::Section(section.id))
        };
        match self.inline_focus {
            ScoreInlineFocus::Section(_) => section(),
            ScoreInlineFocus::Lane(_) => lane(),
            ScoreInlineFocus::Placement(_) | ScoreInlineFocus::Auto => None,
        }
        .or_else(clip)
        .or_else(lane)
        .or_else(section)
    }

    pub(crate) fn lane_in_view<'a>(&self, project: &'a Project) -> Option<&'a Lane> {
        self.position
            .lane
            .and_then(|id| project.lane(id))
            .or_else(|| project.lanes.first())
    }

    pub(crate) fn block_in_view(&self, project: &Project) -> Option<Block> {
        let position = &self.position;
        position
            .placement
            .and_then(|id| position.block(project, id))
            .or_else(|| {
                let lane = self.lane_in_view(project)?.id;
                let sheets = project.sheets();
                let id = sheets.at(lane, u64::from(position.step))?.id();
                position.block(project, id)
            })
    }

    /// The visit under the cursor. Elsewhere, the first visit of the section last chosen,
    /// or of the song.
    pub(crate) fn visit_in_view<'a>(
        &self,
        project: &'a Project,
    ) -> Option<(&'a SectionInstance, &'a Section)> {
        let first = |chosen: Option<Id>| {
            project
                .placed_sections()
                .filter(|(_, section)| chosen.is_none_or(|id| section.id == id))
                .min_by_key(|(visit, _)| visit.start_step)
        };
        let chosen = match self.inline_focus {
            ScoreInlineFocus::Section(id) => Some(id),
            _ => None,
        };
        project
            .instance_at(u64::from(self.position.step))
            .or_else(|| first(chosen))
            .or_else(|| first(None))
    }

    fn repair(&mut self, project: &Project, last: u32) {
        self.position.repair(project, last);
        let exists = match self.inline_focus {
            ScoreInlineFocus::Auto => true,
            ScoreInlineFocus::Placement(id) => project.block(id, None).is_some(),
            ScoreInlineFocus::Section(id) => project.section(id).is_some(),
            ScoreInlineFocus::Lane(id) => project.lane(id).is_some(),
        };
        if !exists {
            self.inline_focus = ScoreInlineFocus::Auto;
        }
    }

    /// Section focus follows its visit. A pickup belongs to the placement's
    /// visit even when the cursor is still inside the preceding section.
    pub(super) fn orbit_visit(&self, project: &Project) -> Option<Id> {
        let here = project.instance_at(u64::from(self.position.step));
        if let ScoreInlineFocus::Section(id) = self.inline_focus {
            if let Some((instance, _)) =
                here.filter(|(_, section)| section.id == id).or_else(|| {
                    project
                        .placed_sections()
                        .filter(|(_, section)| section.id == id)
                        .min_by_key(|(instance, _)| instance.start_step)
                })
            {
                return Some(instance.id);
            }
        }
        if let Some(block) = self
            .position
            .placement
            .and_then(|id| self.position.block(project, id))
        {
            return block.home.instance().map(|instance| instance.id);
        }
        here.or_else(|| {
            project
                .placed_sections()
                .min_by_key(|(instance, _)| instance.start_step)
        })
        .map(|(instance, _)| instance.id)
    }

    pub(crate) fn page(
        &self,
        project: &Project,
        mode: cadence_core::follow::FollowMode,
        clock: cadence_core::playback::PlaybackClock,
        visible_bars: usize,
    ) -> cadence_core::follow::FollowPage {
        use cadence_core::follow::{arrange_page, FollowMode, FollowPage, PageOrigin};
        use cadence_core::material::MAX_BARS;
        let prev = self.viewport_start_step;
        let bar_map = project.bar_map();
        if mode != FollowMode::Active && !self.viewport_follow_cursor {
            let song_bars = project.bars.get();
            let vis_bars = visible_bars.clamp(1, MAX_BARS).min(song_bars);
            let song_steps = project.arrangement_steps().max(1);
            if self.position.view == crate::ArrangeView::Placements {
                let start_bar = bar_map
                    .bar_at_step(prev as u64)
                    .bar
                    .min(song_bars.saturating_sub(vis_bars));
                let start_step = bar_map.bar_start(start_bar) as usize;
                let end_bar = (start_bar + vis_bars).min(song_bars);
                let end_step = if end_bar >= song_bars {
                    song_steps
                } else {
                    bar_map.bar_start(end_bar) as usize
                };
                return FollowPage {
                    start: start_step.min(song_steps.saturating_sub(1)),
                    count: end_step.saturating_sub(start_step).max(1),
                    anchor: None,
                    origin: PageOrigin::Editing,
                };
            }
            let default_spb = project.time_signature.steps_per_bar().max(1);
            let approx_count = (vis_bars * default_spb).min(song_steps).max(1);
            let max_start = song_steps.saturating_sub(approx_count);
            let start = prev.min(max_start);
            return FollowPage {
                start,
                count: approx_count,
                anchor: None,
                origin: PageOrigin::Editing,
            };
        }
        arrange_page(
            mode,
            clock,
            self.position.step as usize,
            Some(prev),
            visible_bars.clamp(1, MAX_BARS),
            project.bars.get(),
            &bar_map,
        )
        .expect("validated project and observed integer transport")
    }
}

impl ArrangeUiState {
    pub(super) fn fork(&self) -> Self {
        Self {
            lane: self.lane,
            placement: self.placement,
            step: self.step,
            view: self.view,
            pitch_anchor: self.pitch_anchor,
            event: self.event,
            ..Self::default()
        }
    }

    pub(super) fn new(lane: Option<Id>) -> Self {
        Self {
            lane,
            ..Self::default()
        }
    }

    pub(crate) fn lane(&self) -> Option<Id> {
        self.lane
    }
    pub(crate) fn placement(&self) -> Option<Id> {
        self.placement
    }
    pub fn selection(&self) -> &ArrangeSelection {
        &self.selection
    }

    pub(crate) fn block(&self, project: &Project, id: Id) -> Option<Block> {
        block_at(project, self.lane, self.step, id)
    }

    fn set_event(&mut self, key: Option<EventKey>) {
        if self.event != key {
            self.event = key;
            self.source_cursor = 0;
            self.inspect_scroll_offset = None;
        }
    }

    fn select_lane(&mut self, lane: Option<Id>) {
        if self.lane != lane {
            self.lane = lane;
            self.pitch_anchor = None;
            self.placement = None;
            self.set_event(None);
        }
    }

    fn explicit_event(&self, doc: &Document) -> Option<ArrangementNote> {
        let note =
            arrangement_view::event_by_key(doc.project(), doc.compiled(), doc.flags(), self.event?)
                .ok()??;
        (Some(note.lane) == self.lane).then_some(note)
    }

    pub(crate) fn selected_event(&self, doc: &Document) -> Option<ArrangementNote> {
        self.explicit_event(doc).or_else(|| {
            arrangement_view::event_at(
                doc.project(),
                doc.compiled(),
                doc.flags(),
                self.lane?,
                self.step,
                None,
            )
            .ok()
            .flatten()
        })
    }

    fn repair(&mut self, project: &Project, last: u32) {
        if self.lane.is_none_or(|id| project.lane(id).is_none()) {
            self.select_lane(project.lanes.first().map(|l| l.id));
        }
        self.step = self.step.min(last);
        if self.placement.is_some_and(|id| {
            project
                .block(id, None)
                .is_none_or(|b| Some(b.lane) != self.lane)
        }) {
            self.placement = None;
            self.set_event(None);
        }
        self.folded_racks.retain(|&rack| {
            project
                .lanes
                .iter()
                .filter(|l| l.rack == rack)
                .nth(1)
                .is_some()
        });
        if self.selection.has_multi_selection() {
            let rows = self.visible_groups(project).len();
            Arc::make_mut(&mut self.selection).repair(project, rows, last);
        }
    }

    /// Visible Arrange lane rows after collapsing any folded shared-rack groups.
    pub(crate) fn visible_groups(&self, project: &Project) -> Vec<ArrangeVisibleGroup> {
        let mut groups: Vec<ArrangeVisibleGroup> = Vec::with_capacity(project.lanes.len());
        for (index, lane) in project.lanes.iter().enumerate() {
            let rack_id = lane.rack;
            let folded = self.folded_racks.contains(&rack_id);
            if let Some(existing) = groups
                .iter_mut()
                .find(|g| folded && g.folded_rack == Some(rack_id))
            {
                existing.lane_ids.push(lane.id);
                continue;
            }
            groups.push(ArrangeVisibleGroup {
                primary_lane_id: lane.id,
                primary_lane_index: index,
                lane_ids: vec![lane.id],
                folded_rack: folded.then_some(rack_id),
            });
        }
        for group in &mut groups {
            if group.lane_ids.len() < 2 {
                group.folded_rack = None;
            }
        }
        groups
    }

    pub(crate) fn shared_lanes(&self, project: &Project) -> Option<(Id, Vec<Id>)> {
        let rack = project.lane(self.lane?)?.rack;
        let lanes: Vec<_> = project
            .lanes
            .iter()
            .filter(|l| l.rack == rack)
            .map(|l| l.id)
            .collect();
        (lanes.len() >= 2).then_some((rack, lanes))
    }
}

impl Workspace {
    pub(crate) fn inspect_arrangement_key(
        &self,
        doc: &Document,
        key: EventKey,
    ) -> Result<ArrangementInspection> {
        let mut cached = self.score_cache.inspection.borrow_mut();
        if let Some(entry) = cached.as_ref().filter(|entry| {
            entry.revision == doc.revision() && entry.key == key && entry.flags == *doc.flags()
        }) {
            return entry.result.clone().map_err(anyhow::Error::msg);
        }
        let result =
            arrangement_view::inspect_event(doc.project(), doc.compiled(), doc.flags(), key)
                .map_err(|error| format!("{error:#}"));
        *cached = Some(CachedArrangementInspection {
            revision: doc.revision(),
            key,
            flags: doc.flags().clone(),
            result: result.clone(),
        });
        result.map_err(anyhow::Error::msg)
    }
    pub(crate) fn cached_placement_density_bins(
        &self,
        doc: &Document,
        node_id: Id,
        length_steps: u32,
    ) -> PlacementDensityBins {
        let rev = doc.revision();
        if let Ok(mut cache) = self.score_cache.density.try_borrow_mut() {
            if cache.revision != Some(rev) {
                cache.entries.clear();
                cache.revision = Some(rev);
            }
            *cache
                .entries
                .entry((node_id, length_steps))
                .or_insert_with(|| {
                    compute_placement_density_bins(doc.project(), node_id, length_steps)
                })
        } else {
            compute_placement_density_bins(doc.project(), node_id, length_steps)
        }
    }
    /// Keep the addressed Score as the context of editors opened from it.
    pub(super) fn active_score_tile(&self) -> Option<TileId> {
        if self
            .layout
            .focused()
            .is_some_and(|d| d.kind == DeckKind::Arrange)
        {
            Some(self.layout.focus())
        } else {
            self.score_tile
                .filter(|&id| {
                    self.layout
                        .deck(id)
                        .is_some_and(|d| d.kind == DeckKind::Arrange)
                })
                .or_else(|| self.layout.active_tile_id_for_kind(DeckKind::Arrange))
        }
    }

    pub(crate) fn score_state(&self) -> &ScoreLensState {
        self.active_score_tile()
            .and_then(|id| self.layout.deck(id))
            .map_or(&self.fallback_score_state, |d| &d.state.score)
    }

    pub(super) fn score_state_mut(&mut self) -> &mut ScoreLensState {
        self.active_score_tile()
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_score_state, |d| &mut d.state.score)
    }

    pub(crate) fn score_at(&self, tile: Option<TileId>) -> Option<&ScoreLensState> {
        match tile {
            Some(id) => self
                .lens_at(DeckKind::Arrange, Some(id))
                .map(|d| &d.state.score),
            None => Some(self.score_state()),
        }
    }

    pub(super) fn score_at_mut(&mut self, tile: Option<TileId>) -> Option<&mut ScoreLensState> {
        match tile {
            Some(id) => self
                .layout
                .deck_mut(id)
                .filter(|d| d.kind == DeckKind::Arrange)
                .map(|d| &mut d.state.score),
            None => Some(self.score_state_mut()),
        }
    }

    pub(crate) fn arrange(&self) -> &ArrangeUiState {
        &self.score_state().position
    }

    fn position_mut(&mut self) -> &mut ArrangeUiState {
        &mut self.score_state_mut().position
    }

    pub(super) fn repair_scores(&mut self, project: &Project) {
        let last = project.arrangement_steps().saturating_sub(1) as u32;
        self.fallback_score_state.repair(project, last);
        self.layout
            .for_each_score_mut(|score| score.repair(project, last));
    }

    pub(super) fn activate_score(&mut self, project: &Project) {
        let tile = self.layout.focus();
        if self.score_tile == Some(tile)
            || !self
                .layout
                .focused()
                .is_some_and(|deck| deck.kind == DeckKind::Arrange)
        {
            return;
        }
        self.score_tile = Some(tile);
        let position = self.arrange();
        let lane = position.lane.and_then(|id| project.lane(id));
        let anchor = lane.and_then(|lane| Self::score_material_at(project, lane.id, position.step));
        if let Some(lane) = lane {
            self.select_rack(RackRef::Rack(lane.rack));
        }
        self.follow_placement(project, anchor);
    }

    pub(crate) fn set_score_inline(&mut self, target: ScoreInlineFocus) {
        self.score_state_mut().inline_focus = target;
    }

    pub(crate) fn toggle_score_compare(&mut self) -> bool {
        let state = self.score_state_mut();
        state.compare_transform = !state.compare_transform;
        state.compare_transform
    }

    pub(crate) fn set_score_page_steps(&mut self, steps: usize) {
        self.score_state_mut().page_steps =
            Some(steps.clamp(1, arrangement_view::MAX_VISIBLE_STEPS));
    }

    pub(crate) fn align_score_page(&mut self, start: usize) {
        self.score_state_mut().viewport_start_step = start;
    }

    pub(crate) fn select_lane(&mut self, lane: Option<Id>) {
        self.position_mut().select_lane(lane)
    }

    pub(crate) fn select_placement(&mut self, placement: Option<Id>) {
        let position = self.position_mut();
        if position.placement != placement {
            position.placement = placement;
            position.set_event(None);
        }
    }

    pub(crate) fn focus_block(&mut self, lane: Id, placement: Id, node: Option<Id>) {
        self.select_lane(Some(lane));
        self.select_placement(Some(placement));
        if let Some(node) = node {
            self.select_node(Some(node));
        }
    }

    pub(crate) fn focus_score_block(&mut self, project: &Project, id: Id, step: u32) -> Result<()> {
        let block =
            block_at(project, self.arrange().lane, step, id).context("Placement missing")?;
        let lane = project.lane(block.lane).context("Lane missing")?;
        self.position_mut().step = step.min(project.arrangement_steps().saturating_sub(1) as u32);
        self.position_mut().set_event(None);
        self.focus_block(block.lane, id, block.as_play().map(|p| p.node));
        self.select_rack(RackRef::Rack(lane.rack));
        Ok(())
    }

    pub(crate) fn set_score_cursor(&mut self, project: &Project, lane: Option<Id>, step: u32) {
        if let Some(id) = lane.filter(|&id| project.lane(id).is_some()) {
            self.select_lane(Some(id));
        }
        self.position_mut().step = step.min(project.arrangement_steps().saturating_sub(1) as u32);
        self.select_at_cursor(project);
    }

    pub(crate) fn select_at_cursor(&mut self, project: &Project) {
        let position = self.position_mut();
        position.set_event(None);
        let step = position.step;
        let lane = position.lane;
        let sheets = project.sheets();
        let played = lane.and_then(|id| sheets.at(id, u64::from(step)));
        position.placement = played.map(|p| p.id());
        if let Some(lane) = lane.and_then(|id| project.lane(id)) {
            self.select_rack(RackRef::Rack(lane.rack));
        }
        let anchor = self
            .layout
            .focused()
            .and_then(|deck| match (deck.kind, deck.target) {
                (DeckKind::Pattern, Target::Node(id)) if project.node(id).is_some() => Some(id),
                _ => None,
            });
        if let Some(id) = anchor.or_else(|| played.and_then(|p| p.as_play()).map(|p| p.node)) {
            self.select_node(Some(id));
        }
        if self
            .layout
            .focused()
            .is_some_and(|d| d.kind == DeckKind::Arrange)
        {
            let anchor = lane.and_then(|id| Self::score_material_at(project, id, step));
            self.follow_placement(project, anchor);
        }
    }

    /// Opening a Material Rack from Score keeps the chosen use even when
    /// there was no following tile to receive the selection.
    pub(super) fn material_from_score(
        &self,
        project: &Project,
    ) -> Option<(MaterialOccurrence, Id, usize)> {
        if self.layout.focused()?.kind != DeckKind::Arrange {
            return None;
        }
        let score = self.arrange();
        let anchor = Self::score_material_at(project, score.lane?, score.step)?;
        (Some(anchor.1) == self.subject.node()).then_some(anchor)
    }

    /// Resolve an occurrence against the winning sheet, retaining the prior
    /// material for inspection when explicit Silence masks a lower placement.
    pub(crate) fn score_material_at(
        project: &Project,
        lane: Id,
        step: u32,
    ) -> Option<(MaterialOccurrence, Id, usize)> {
        let sheets = project.sheets();
        let at = sheets.at(lane, u64::from(step))?;
        let hidden = if at.is_silence() {
            project.occluded_placement_under_silence(project.lane(lane)?, at.id(), step)
        } else {
            None
        };
        let (place, owner) = match hidden.as_ref() {
            Some(block) => (block.as_play()?, block.home.instance()),
            None => (at.as_play()?, at.instance),
        };
        let visit = owner
            .map(|v| v.id)
            .or_else(|| project.instance_at(u64::from(step)).map(|(i, _)| i.id));
        let occurrence = MaterialOccurrence {
            visit,
            lane,
            placement: place.id,
            song_step: step,
        };
        let time = place.pattern_time(i64::from(step));
        Some((
            occurrence,
            place.node,
            project.editor_step(place.node, time).ok()?,
        ))
    }

    pub(crate) fn set_score_view(&mut self, view: ArrangeView, event: Option<EventKey>) {
        let state = self.position_mut();
        state.view = view;
        state.set_event(event);
    }

    pub(crate) fn select_event(&mut self, note: &ArrangementNote) {
        self.focus_block(note.lane, note.key.placement, Some(note.node));
        self.select_rack(RackRef::Rack(note.rack));
        let position = self.position_mut();
        position.set_event(Some(note.key));
        position.pitch_anchor = Some(note.midi);
    }

    pub(crate) fn jump_to_event(&mut self, note: &ArrangementNote) {
        let state = self.position_mut();
        if state.view == ArrangeView::Placements {
            state.view = ArrangeView::Overview;
        }
        state.step = note.key.song_step;
        self.select_event(note);
        self.begin_inspection(note.key);
    }

    pub(crate) fn repair_score_event(&mut self, doc: &Document) {
        let state = self.position_mut();
        let selected = state.selected_event(doc);
        if state.event != selected.as_ref().map(|n| n.key) {
            state.set_event(None);
        }
        if let Some(note) = selected {
            state.pitch_anchor = Some(note.midi);
        }
    }

    pub(crate) fn begin_inspection(&mut self, key: EventKey) {
        let position = self.position_mut();
        position.set_event(Some(key));
        position.source_cursor = 0;
        position.inspect_scroll_offset = None;
    }

    pub(crate) fn select_source_row(&mut self, row: usize, count: usize) -> bool {
        if row >= count {
            return false;
        }
        self.position_mut().source_cursor = row;
        true
    }

    pub(crate) fn scroll_inspection(&mut self, offset: Option<usize>) {
        self.position_mut().inspect_scroll_offset = offset;
    }

    pub(crate) fn toggle_score_fold(&mut self, project: &Project) -> (String, bool) {
        let Some(lane) = self.arrange().lane.and_then(|id| project.lane(id)) else {
            return ("Create a lane first".into(), false);
        };
        let name = project.rack(lane.rack).map_or("Rack", |r| r.name.as_str());
        let Some((rack, lanes)) = self.arrange().shared_lanes(project) else {
            return (
                format!(
                    "'{name}' is only played by '{}' · fold requires 2+ lanes sharing a rack",
                    lane.name
                ),
                false,
            );
        };
        let position = self.position_mut();
        position.selection = Arc::default();
        let n = lanes.len();
        if position.folded_racks.remove(&rack) {
            return (format!("Unfolded {name} ({n} lanes)"), false);
        }
        position.folded_racks.insert(rack);
        self.select_lane(Some(lanes[0]));
        (format!("Folded {n} lanes sharing {name}"), true)
    }
}

impl Workspace {
    pub(crate) fn pick_placement(
        &mut self,
        project: &Project,
        lane: Id,
        id: Id,
        step: u32,
    ) -> bool {
        if !self.score_hit(project, lane, id, step) {
            return false;
        }
        self.anchor_score_selection(project, Some(lane), step);
        self.set_score_inline(ScoreInlineFocus::Placement(id));
        self.set_score_cursor(project, Some(lane), step);
        true
    }

    pub(crate) fn score_hit(&self, project: &Project, lane: Id, id: Id, step: u32) -> bool {
        project
            .sheets()
            .at(lane, u64::from(step))
            .is_some_and(|p| p.id() == id)
    }

    pub(crate) fn pan_score(
        &mut self,
        project: &Project,
        tile: Option<TileId>,
        page: cadence_core::follow::FollowPage,
        visible_bars: usize,
        dx: isize,
        dy: isize,
    ) {
        let Some(score) = self.score_at_mut(tile) else {
            return;
        };
        let position = &score.position;
        score.viewport_start_step = page.start;
        score.viewport_follow_cursor = false;
        if dx != 0 {
            score.viewport_start_step = if position.view == ArrangeView::Placements {
                let map = project.bar_map();
                let max = project.bars.get().saturating_sub(visible_bars);
                let bar = map.bar_at_step(page.start as u64).bar.min(max);
                map.bar_start(bar.saturating_add_signed(dx).min(max)) as usize
            } else {
                const PAN_STEPS: isize = 4;
                page.start
                    .saturating_add_signed(dx.saturating_mul(PAN_STEPS))
                    .min(project.arrangement_steps().saturating_sub(page.count))
            };
        }
        if dy != 0 {
            let groups = position.visible_groups(project);
            let row = if score.lane_follow_cursor {
                position
                    .lane
                    .and_then(|id| groups.iter().position(|g| g.lane_ids.contains(&id)))
                    .unwrap_or(0)
            } else {
                score.lane_scroll
            };
            score.lane_follow_cursor = false;
            score.lane_scroll = row
                .saturating_add_signed(dy)
                .min(groups.len().saturating_sub(1));
        }
    }
}
