//! Song-time event inspection and navigation; no authored material is created.
use super::*;
use cadence_core::arrangement_view::{
    self, ArrangementInspection, ArrangementNote, ArrangementProjection, ArrangementRequest,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArrangeView {
    #[default]
    Placements,
    Overview,
    Roll,
}
impl ArrangeView {
    pub fn label(self) -> &'static str {
        match self {
            Self::Placements => "Placements",
            Self::Overview => "Evaluated overview",
            Self::Roll => "Lane roll",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventSourceView {
    pub node: Id,
    pub name: String,
    pub kind: String,
    pub step: usize,
    pub period: usize,
    pub role: String,
    pub value: String,
    pub depth: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct EventInspectionView {
    pub event: Option<ArrangementNote>,
    pub event_note_name: Option<String>,
    pub sources: Vec<EventSourceView>,
    pub selected: usize,
    pub scroll_offset: Option<usize>,
    pub summary: Vec<String>,
    pub error: Option<String>,
    pub hints: Vec<(String, String)>,
}

/// A visible row in Arrange after collapsing any folded shared-rack lane groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArrangeVisibleGroup {
    pub primary_lane_id: Id,
    pub primary_lane_index: usize,
    pub lane_ids: Vec<Id>,
    pub folded_rack: Option<Id>,
}

impl crate::workspace::Workspace {
    pub(in crate::controller::editor) fn toggle_fold_shared_lanes(
        &mut self,
        project: &Project,
    ) -> String {
        let (message, changed_lane) = self.toggle_score_fold(project);
        if changed_lane {
            self.select_at_cursor(project);
        }
        message
    }

    pub(in crate::controller) fn silence_lane_at_cursor(
        &self,
        doc: &Document,
    ) -> Result<ScoreEdit> {
        let lane = self.selection().lane().context("Create a lane first")?;
        let step = self.arrange().step;
        let project = doc.project();
        let sheets = project.sheets();
        let (start_step, length_steps) = if let Some(played) = sheets.at(lane, u64::from(step)) {
            match &played.kind {
                cadence_core::material::PlayedKind::Silence {
                    id,
                    start_step,
                    length_steps,
                } => {
                    if *start_step < 0 {
                        return Ok(ScoreEdit::DeletePlacement { placement: *id });
                    }
                    (*start_step as u32, *length_steps)
                }
                cadence_core::material::PlayedKind::Play(_) => {
                    if played.instance.is_some() {
                        (played.from, (played.until - played.from).max(1))
                    } else if let Some(sec) = doc.placed_section_at(step) {
                        let from = played.from.max(sec.start_step);
                        let until = played.until.min(sec.end_step());
                        if until > from {
                            (from, until - from)
                        } else {
                            (sec.start_step, sec.length_steps)
                        }
                    } else {
                        (played.from, (played.until - played.from).max(1))
                    }
                }
            }
        } else if let Some(sec) = doc.placed_section_at(step) {
            (sec.start_step, sec.length_steps)
        } else {
            let span = project.bar_map().bar_at_step(u64::from(step));
            (span.start_step as u32, span.length_steps)
        };
        Ok(ScoreEdit::SilenceLane {
            lane,
            start_step,
            length_steps,
            section: None,
            instance: None,
        })
    }

    /// Resolve the active [`ChainSite`] (if any) from the currently focused deck/selection.
    pub(crate) fn active_chain_site(&self, doc: &Document) -> Option<ChainSite> {
        let project = doc.project();
        if self.arrange_canvas_focused() {
            if let Some(id) = self.selection().placement() {
                if project.any_placement(id).is_some() {
                    return Some(ChainSite::Placement(id));
                }
            }
        }
        if self.bank_focused() && !self.bank_target_is_material() {
            if let Some(crate::workspace::BankSlot {
                entry: Some(_),
                lane,
                slot_index,
                ..
            }) = self.bank_slot(project)
            {
                return Some(ChainSite::Launch {
                    lane,
                    slot: slot_index,
                });
            }
        }
        if let Some(node_id) = self.selection().node() {
            if let Some(pid) = self.selection().placement().filter(|&pid| {
                project
                    .any_placement(pid)
                    .is_some_and(|(_, p)| p.node == node_id)
            }) {
                return Some(ChainSite::Placement(pid));
            }
            if let Ok(site) = doc.sole_reader_site(node_id) {
                return Some(site);
            }
        }
        None
    }

    /// Resolve the active node targeted by Rhythm/Contour extraction or Vary/Detach from the current deck.
    pub(crate) fn active_node_for_extract(&self, project: &Project) -> Option<Id> {
        if self.bank_focused() && !self.bank_target_is_material() {
            if let Some(entry) = self.bank_slot(project).and_then(|slot| slot.entry) {
                return Some(entry.node);
            }
        }
        self.selection().node()
    }

    pub fn evaluated_arrange_canvas(&self) -> bool {
        self.arrange_canvas_focused() && self.arrange().view != ArrangeView::Placements
    }
    pub(crate) fn arrange_page_steps(&self, project: &Project) -> usize {
        let score = self.score_state();
        if let Some(steps) = score.page_steps {
            return steps.clamp(1, arrangement_view::MAX_VISIBLE_STEPS);
        }
        let visible_bars = score.visible_bars(project);
        let bar_map = project.bar_map();
        let cur_bar = bar_map.bar_at_step(u64::from(self.arrange().step)).bar;
        let start_bar = cur_bar.min(project.bars.get().saturating_sub(visible_bars));
        let end_bar = (start_bar + visible_bars).min(project.bars.get());
        let span = bar_map
            .bar_start(end_bar)
            .saturating_sub(bar_map.bar_start(start_bar)) as usize;
        span.clamp(1, arrangement_view::MAX_VISIBLE_STEPS)
    }
}

impl Document {
    pub(crate) fn arrangement_projection(
        &self,
        start: u32,
        count: usize,
        lane: Option<Id>,
    ) -> Result<ArrangementProjection> {
        arrangement_view::arrangement_notes(
            self.project(),
            self.compiled(),
            self.flags(),
            ArrangementRequest {
                start_step: start,
                step_count: count,
                lane,
            },
        )
    }
}

impl crate::workspace::Workspace {
    pub(crate) fn inspected_event(&self, document: &Document) -> Result<ArrangementInspection> {
        let key = self
            .arrange()
            .event
            .context("Selected event is no longer present in this revision")?;
        self.inspect_arrangement_key(document, key)
    }

    pub(in crate::controller::editor) fn scroll_sources(
        &mut self,
        document: &Document,
        delta: isize,
    ) {
        let count = self
            .inspected_event(document)
            .map_or(0, |v| v.sources.len());
        let score = self.arrange();
        const LEADING_ROWS: usize = 3;
        let current = score
            .inspect_scroll_offset
            .unwrap_or_else(|| score.source_cursor.saturating_sub(LEADING_ROWS));
        self.scroll_inspection(Some(
            current
                .saturating_add_signed(delta)
                .min(count.saturating_sub(1)),
        ));
    }
}
