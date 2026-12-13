//! Selection addresses the original block and the visit where the gesture began.
use super::{block_at, Workspace};
use crate::{Id, Project};
use cadence_core::material::Block;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Active multi-placement / cell box selection state on the Arrange deck.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArrangeSelection {
    /// First selected visit per authored block, including explicit silence.
    /// A split or repeated item receives one edit, at the selected occurrence.
    selected_placements: BTreeMap<Id, Option<Id>>,
    bounds: Option<MarqueeBounds>,
    /// The initiating lane stays stable when rows are folded or reordered.
    anchor: Option<(Id, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MarqueeBounds {
    rows: (usize, usize),
    steps: (u32, u32),
}

impl ArrangeSelection {
    pub fn bounds(&self) -> Option<((usize, usize), (u32, u32))> {
        self.bounds.map(|b| (b.rows, b.steps))
    }
    pub fn has_placements(&self) -> bool {
        !self.selected_placements.is_empty()
    }
    pub(super) fn repair(&mut self, project: &Project, rows: usize, last: u32) {
        if self
            .anchor
            .is_some_and(|(lane, at)| project.lane(lane).is_none() || at > last)
        {
            self.anchor = None;
        }
        self.selected_placements
            .retain(|&id, visit| Self::resolve(project, id, *visit).is_some());
        if self
            .bounds
            .is_some_and(|b| b.rows.1 >= rows || b.steps.1 > last)
        {
            self.clear_multi();
        }
    }
    fn resolve(project: &Project, id: Id, visit: Option<Id>) -> Option<Block> {
        project
            .block(id, visit)
            .filter(|b| b.home.instance().map(|at| at.id) == visit)
    }

    pub fn ids(&self) -> impl ExactSizeIterator<Item = Id> + '_ {
        self.selected_placements.keys().copied()
    }

    pub(crate) fn contains(&self, id: Id, visit: Option<Id>) -> bool {
        self.selected_placements.get(&id) == Some(&visit)
    }

    pub(crate) fn block_at(&self, project: &Project, id: Id, step: u32) -> Option<Block> {
        if let Some(&visit) = self.selected_placements.get(&id) {
            return Self::resolve(project, id, visit);
        }
        project.block(
            id,
            project
                .instance_at(u64::from(step))
                .map(|(inst, _)| inst.id),
        )
    }

    pub(crate) fn blocks<'a>(&'a self, project: &'a Project) -> impl Iterator<Item = Block> + 'a {
        self.selected_placements
            .iter()
            .filter_map(move |(&id, &visit)| Self::resolve(project, id, visit))
    }

    #[inline]
    pub fn has_multi_selection(&self) -> bool {
        self.has_placements() || self.bounds.is_some()
    }

    fn clear_multi(&mut self) {
        self.selected_placements.clear();
        self.bounds = None;
    }
}

pub(crate) enum ScoreRange {
    Box {
        rows: (usize, usize),
        steps: (u32, u32),
    },
    Extend {
        lane: Id,
        steps: (u32, u32),
    },
    All,
}

impl Workspace {
    pub(crate) fn anchor_score_selection(
        &mut self,
        project: &Project,
        lane: Option<Id>,
        step: u32,
    ) {
        let position = self.position_mut();
        let Some(lane) = lane
            .or(position.lane)
            .filter(|&id| project.lane(id).is_some())
        else {
            return;
        };
        let selection = Arc::make_mut(&mut position.selection);
        selection.clear_multi();
        selection.anchor = Some((
            lane,
            step.min(project.arrangement_steps().saturating_sub(1) as u32),
        ));
    }

    pub(crate) fn clear_score_range(&mut self) {
        Arc::make_mut(&mut self.position_mut().selection).clear_multi();
    }

    pub(crate) fn select_score_range(
        &mut self,
        project: &Project,
        range: ScoreRange,
    ) -> Option<usize> {
        let groups = self.arrange().visible_groups(project);
        let last_row = groups.len().checked_sub(1)?;
        let last_step = project.arrangement_steps().saturating_sub(1) as u32;
        let index = |lane| groups.iter().position(|g| g.lane_ids.contains(&lane));
        let position = self.position_mut();
        let selection = Arc::make_mut(&mut position.selection);
        let ((a, b), (start, end)) = match range {
            ScoreRange::All => ((0, last_row), (0, last_step)),
            ScoreRange::Box { rows, steps } => (rows, steps),
            ScoreRange::Extend {
                lane,
                steps: (start, end),
            } => {
                let row = index(lane)?;
                let (anchor, at) = *selection
                    .anchor
                    .get_or_insert((position.lane.unwrap_or(lane), position.step));
                (
                    (index(anchor)?, row),
                    (at.min(start).min(end), at.max(start).max(end)),
                )
            }
        };
        let rows = (a.min(b).min(last_row), a.max(b).min(last_row));
        let steps = (start.min(end).min(last_step), start.max(end).min(last_step));
        let sheets = project.sheets();
        let mut first = None;
        selection.clear_multi();
        for group in &groups[rows.0..=rows.1] {
            for &lane in &group.lane_ids {
                for played in sheets.lane(lane) {
                    if played.from <= steps.1 && played.until > steps.0 {
                        selection
                            .selected_placements
                            .entry(played.id())
                            .or_insert(played.instance.map(|at| at.id));
                        first.get_or_insert((lane, played.from));
                    }
                }
            }
        }
        selection.bounds = Some(MarqueeBounds { rows, steps });
        let count = selection.selected_placements.len();
        let (lane, step) = first.unwrap_or((groups[rows.0].primary_lane_id, steps.0));
        self.set_score_cursor(project, Some(lane), step);
        Some(count)
    }

    pub(crate) fn focus_written_range(
        &mut self,
        project: &Project,
        ids: Option<BTreeSet<Id>>,
        steps: (u32, u32),
        first: Option<(Id, Id, u32)>,
    ) {
        let Some((lane, placement, start)) = first else {
            return;
        };
        let groups = self.arrange().visible_groups(project);
        let position = self.position_mut();
        let selection = Arc::make_mut(&mut position.selection);
        if let Some(ids) = ids {
            selection.selected_placements = ids
                .into_iter()
                .filter_map(|id| {
                    let block = block_at(project, Some(lane), start, id)?;
                    Some((id, block.home.instance().map(|at| at.id)))
                })
                .collect();
        }
        selection.bounds = {
            let mut rows = selection.blocks(project).filter_map(|block| {
                groups
                    .iter()
                    .position(|row| row.lane_ids.contains(&block.lane))
            });
            rows.next()
                .map(|row| rows.fold((row, row), |(lo, hi), r| (lo.min(r), hi.max(r))))
                .map(|rows| MarqueeBounds {
                    rows,
                    steps: (steps.0, steps.1.saturating_sub(1)),
                })
        };
        selection.anchor = Some((lane, start));
        position.step = start;
        self.focus_block(lane, placement, None);
        self.reconcile_focus(project);
    }
}
