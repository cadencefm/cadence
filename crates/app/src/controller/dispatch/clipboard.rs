//! Clipboard operations on authored placements, notes, rhythm hits and values.
//! A paste is one undoable edit. At an occupied cell it can advance or overwrite.
use super::group::SelectionPlan;
use super::EditDecision;
use crate::controller::dispatch::SelectionEdit;
use crate::document::SongEdit;
use crate::selection::{CopiedNoteVoice, CopiedPlacementItem};
use crate::workspace::EditFocus;
use crate::*;
use cadence_core::material::MAX_BARS;
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub(crate) enum Clip {
    /// A placement, pasted with a fresh identity and its local exceptions.
    Placement(Placement),
    /// Multi-lane placement group relative to `(anchor_lane_idx, anchor_step)`.
    Placements {
        span_steps: u32,
        items: Vec<CopiedPlacementItem>,
    },
    /// One or more note steps, each holding sparse `NoteEvent`s.
    Notes(Vec<Vec<NoteEvent>>),
    /// 2D Pitch × Step box of selected note voices with `anchor_midi` for transposing pastes.
    NotesBox {
        span: usize,
        anchor_midi: u8,
        voices: Vec<CopiedNoteVoice>,
    },
    /// One or more rhythm hit states.
    Rhythm(Vec<bool>),
    /// One or more value breakpoints across `span` steps (`points` use relative offsets `0..span`).
    Values {
        unit: ValueUnit,
        span: u32,
        points: Vec<ValuePoint>,
    },
}

fn format_notes_yank_status(start: usize, take: usize) -> String {
    if take == 1 {
        format!("Copied step {}", start + 1)
    } else {
        format!("Copied {take} note steps ({}–{})", start + 1, start + take)
    }
}

pub(in crate::controller) enum ClipboardOp {
    Copy,
    Cut,
    Paste { after: bool },
    CopySelection,
}

pub(super) struct Copied {
    pub(super) clip: Clip,
    pub(super) label: String,
}

enum Destination {
    Paste { after: bool },
    Duplicate(usize),
}

impl Destination {
    fn start(
        &self,
        cursor: usize,
        len: usize,
        occupied: impl FnOnce(usize) -> Result<bool>,
    ) -> Result<usize> {
        ensure!(len != 0, "Empty material");
        let step = cursor.min(len - 1);
        match self {
            Self::Paste { after: true } if occupied(step)? => Ok((step + 1) % len),
            Self::Paste { .. } => Ok(step),
            Self::Duplicate(start) => {
                ensure!(
                    *start < len,
                    "Selection reaches the end of the {len}-step pattern"
                );
                Ok(*start)
            }
        }
    }

    fn write(
        &self,
        edits: Vec<Edit>,
        start: usize,
        span: usize,
        label: String,
    ) -> Result<EditDecision> {
        ensure!(!edits.is_empty(), "Nothing fits at the current step");
        let focus = match self {
            Self::Paste { .. } => EditFocus::Step(start),
            Self::Duplicate(_) => EditFocus::Steps(start, start + span - 1),
        };
        Ok(EditDecision::Write(
            SongEdit::new(edits, label).material().focus(focus),
        ))
    }

    fn verb(&self) -> &'static str {
        match self {
            Self::Paste { .. } => "Pasted",
            Self::Duplicate(_) => "Duplicated",
        }
    }
}

impl SelectionPlan<'_> {
    fn node(&self) -> Result<&Node> {
        self.workspace
            .selection()
            .node()
            .and_then(|id| self.document.authored_project().node(id))
            .context("Select material")
    }

    pub(super) fn copy(&self) -> Result<Copied> {
        let project = self.document.authored_project();
        let w = self.workspace;
        if w.on_placements() {
            if w.arrange_selection().has_placements() {
                let (span_steps, items) = w.build_selected_placements_clip(project)?;
                let count = items.len();
                return Ok(Copied {
                    clip: Clip::Placements { span_steps, items },
                    label: format!(
                        "Copied {count} placement{}",
                        if count == 1 { "" } else { "s" }
                    ),
                });
            }
            let block = w
                .selection()
                .placement()
                .and_then(|id| w.arrange().block(project, id))
                .context("Move onto a placement to copy it")?;
            let placement = block
                .as_play()
                .context("Select a playable placement to copy")?;
            let name = project
                .node(placement.node)
                .context("Material missing")?
                .display_name();
            return Ok(Copied {
                clip: Clip::Placement(placement.clone()),
                label: format!("Copied {name}"),
            });
        }
        ensure!(
            w.pattern_canvas_focused(),
            "Select a placement in Score or steps in the Material Rack to copy"
        );
        if w.has_pattern_notes_multi_selection() {
            let (span, anchor_midi, voices) = w.build_selected_notes_box_clip(project)?;
            let count = voices.len();
            ensure!(count != 0, "Select notes first");
            return Ok(Copied {
                clip: Clip::NotesBox {
                    span,
                    anchor_midi,
                    voices,
                },
                label: format!(
                    "Copied {count} note{} ({span} step{})",
                    if count == 1 { "" } else { "s" },
                    if span == 1 { "" } else { "s" }
                ),
            });
        }
        let (start, end) = self.step_range();
        let take = end - start + 1;
        let node = self.node()?;
        let scope = w.pattern_scope();
        let read = |step| self.material.value_of(Some(node.id), scope, step);
        let ty = match scope {
            EditScope::Definition => project.node_type(node.id)?,
            EditScope::Placement(_) => NodeType::Notes,
        };
        let (clip, label) = match ty {
            NodeType::Notes => {
                let steps = (start..=end)
                    .map(|step| match read(step)? {
                        NodeValue::Notes(events) => Ok(events),
                        _ => bail!("Expected note step"),
                    })
                    .collect::<Result<_>>()?;
                (Clip::Notes(steps), format_notes_yank_status(start, take))
            }
            NodeType::Rhythm => {
                let hits = (start..=end)
                    .map(|step| match read(step)? {
                        NodeValue::Rhythm(active) => Ok(active),
                        _ => bail!("Expected rhythm hit"),
                    })
                    .collect::<Result<Vec<_>>>()?;
                let count = hits.iter().filter(|&&v| v).count();
                let label = if take == 1 {
                    format!(
                        "Copied rhythm step {} ({})",
                        start + 1,
                        if count > 0 { "hit" } else { "rest" }
                    )
                } else {
                    format!("Copied {take} rhythm steps ({count} hits)")
                };
                (Clip::Rhythm(hits), label)
            }
            NodeType::Values(unit) => {
                let sample = |step| match read(step)? {
                    NodeValue::Value(value) => Ok(ValuePoint {
                        step: (step - start) as u32,
                        value,
                    }),
                    _ => bail!("Expected scalar value"),
                };
                let points = if let NodeBody::Values { points, .. } = &node.body {
                    let mut copied = points
                        .iter()
                        .filter(|p| (start..=end).contains(&(p.step as usize)))
                        .map(|p| ValuePoint {
                            step: p.step - start as u32,
                            value: p.value,
                        })
                        .collect::<Vec<_>>();
                    if copied.is_empty() {
                        copied.push(sample(start)?);
                    }
                    copied
                } else {
                    (start..=end).map(sample).collect::<Result<_>>()?
                };
                let count = points.len();
                let label = if take == 1 {
                    format!("Copied value at step {}", start + 1)
                } else {
                    format!(
                        "Copied {count} value point{} ({take} steps)",
                        if count == 1 { "" } else { "s" }
                    )
                };
                (
                    Clip::Values {
                        unit,
                        span: take as u32,
                        points,
                    },
                    label,
                )
            }
        };
        Ok(Copied { clip, label })
    }

    fn step_range(&self) -> (usize, usize) {
        let w = self.workspace;
        let cursor = w.pattern_state().position.step();
        let selection = w.pattern_selection();
        let (start, end) = if w.has_pattern_multi_selection() {
            selection
                .note_box
                .map(|(steps, _)| steps)
                .or(selection.step_range)
        } else {
            None
        }
        .unwrap_or((cursor, cursor));
        let last = self.material.length().saturating_sub(1);
        (start.min(last), end.max(start).min(last))
    }

    pub(super) fn cut(&self, clip: &Clip) -> Result<EditDecision> {
        match clip {
            Clip::Placement(p) => self
                .document
                .apply_delete_placement(self.workspace.arrange(), p.id)
                .map(EditDecision::Write),
            Clip::Placements { .. } => self.plan(SelectionEdit::DeletePlacements),
            Clip::Notes(_) => {
                let (start, end) = self.step_range();
                let edits = (start..=end)
                    .map(|s| self.material.edits_for_notes_at_step(s, Vec::new()))
                    .collect::<Result<_>>()?;
                Ok(EditDecision::Write(
                    SongEdit::new(edits, format!("Cut note steps {}–{}", start + 1, end + 1))
                        .material()
                        .focus(EditFocus::ClearMaterial),
                ))
            }
            Clip::NotesBox { .. } | Clip::Rhythm(_) | Clip::Values { .. } => {
                self.plan(SelectionEdit::DeleteMaterial)
            }
        }
    }

    pub(super) fn duplicate_material(&self) -> Result<EditDecision> {
        let start = self.step_range().1 + 1;
        let clip = self.copy()?.clip;
        self.write(clip, Destination::Duplicate(start))
    }

    pub(super) fn paste(&self, after: bool) -> Result<EditDecision> {
        let clip = self
            .workspace
            .copied_material()
            .context("Nothing copied · copy a placement or material steps first")?;
        self.write(clip, Destination::Paste { after })
    }

    pub(super) fn place_copy(
        &self,
        mut placement: Placement,
        home: Home,
        lane: Id,
        step: u32,
        verb: &str,
    ) -> Result<EditDecision> {
        let project = self.document.authored_project();
        let id = self.document.fresh_ids(1)?[0];
        let end = step
            .checked_add(placement.length_steps)
            .context("Placement extends past arrangement bounds")?;
        let map = project.bar_map();
        let bars = map.bars_covering(u64::from(end));
        ensure!(
            bars <= MAX_BARS,
            "Placement extends past the {MAX_BARS}-bar limit"
        );
        placement.id = id;
        placement.start_step = i32::try_from(step).context("Placement start out of bounds")?;
        let label = if home.instance().is_some() {
            format!(
                "{verb} {}",
                super::material::block_label(project, home, Some(placement.node))
            )
        } else {
            let name = project
                .node(placement.node)
                .context("Material missing")?
                .display_name();
            let span = map.bar_at_step(u64::from(step));
            let mut label = format!("{verb} '{name}' at bar {}", span.bar + 1);
            let rel = u64::from(step) - span.start_step;
            if rel != 0 {
                label.push_str(&format!(" · step {}", rel + 1));
            }
            label
        };
        let mut edits = Vec::new();
        if bars > project.bars.get() {
            edits.push(Edit::SetBars { bars });
        }
        edits.push(
            project
                .put_block(home, lane, placement)
                .context("Destination section missing")?,
        );
        Ok(EditDecision::Write(SongEdit::new(edits, label).focus(
            EditFocus::Position {
                placement: id,
                step,
            },
        )))
    }

    fn write(&self, clip: Clip, destination: Destination) -> Result<EditDecision> {
        let project = self.document.authored_project();
        let w = self.workspace;
        let after = matches!(destination, Destination::Paste { after: true });
        let cursor = w.pattern_state().position.step();
        let verb = destination.verb();
        match clip {
            Clip::Placement(placement) => {
                ensure!(w.on_placements(), "Paste placements in Arrange");
                let lane = w.selection().lane().context("Select a lane")?;
                let under = w
                    .selection()
                    .placement()
                    .and_then(|id| w.arrange().block(project, id))
                    .filter(|b| b.lane == lane);
                let start = match (after, &under) {
                    (true, Some(block)) => u32::try_from(
                        i64::from(block.start_step()) + i64::from(block.length_steps()),
                    )
                    .context("Paste target is before bar 1")?,
                    _ => project.bar_map().snap_bar_down(u64::from(w.arrange().step)) as u32,
                };
                self.place_copy(
                    placement,
                    under.map_or(Home::Song, |b| b.home),
                    lane,
                    start,
                    verb,
                )
            }
            Clip::Placements { span_steps, items } => {
                ensure!(w.on_placements(), "Paste placements in Arrange");
                let lane = w
                    .selection()
                    .lane()
                    .and_then(|id| project.lanes.iter().position(|lane| lane.id == id))
                    .context("Select a lane")?;
                let step = if after && w.has_arrange_multi_selection() {
                    w.arrange_selection()
                        .bounds()
                        .map_or(w.arrange().step, |(_, steps)| steps.0)
                        .saturating_add(span_steps)
                } else {
                    w.arrange().step
                };
                self.paste_placements_group_at(lane, step, &items, verb)
            }
            Clip::NotesBox {
                span,
                anchor_midi,
                voices,
            } => {
                ensure!(w.pattern_canvas_focused(), "Paste notes in Pattern");
                let start = destination.start(cursor, self.material.length(), |_| Ok(false))?;
                let delta = match destination {
                    Destination::Duplicate(_) => 0,
                    Destination::Paste { .. } => {
                        i16::from(w.pattern_selection().target_midi.unwrap_or(anchor_midi))
                            - i16::from(anchor_midi)
                    }
                };
                self.paste_notes_box_at(start, delta, span, &voices, verb)
            }
            Clip::Notes(steps) => {
                ensure!(w.pattern_canvas_focused(), "Paste notes in Pattern");
                let len = self.material.length();
                let start = destination.start(cursor, len, |step| {
                    Ok(!self.material.notes_at(step)?.is_empty())
                })?;
                let edits = steps
                    .into_iter()
                    .take(len - start)
                    .enumerate()
                    .map(|(offset, events)| {
                        self.material
                            .edits_for_notes_at_step(start + offset, events)
                    })
                    .collect::<Result<Vec<_>>>()?;
                let n = edits.len();
                let label = if n == 1 {
                    format!("{verb} note step at step {}", start + 1)
                } else {
                    format!("{verb} {n} note steps at step {}", start + 1)
                };
                destination.write(edits, start, n, label)
            }
            Clip::Rhythm(hits) => {
                ensure!(
                    w.pattern_canvas_focused() && w.pattern_scope() == EditScope::Definition,
                    "Paste rhythm hits in Definition scope"
                );
                let node = self.node()?;
                let NodeBody::Rhythm { steps } = &node.body else {
                    bail!("Select a literal Rhythm node to paste rhythm hits");
                };
                let start = destination.start(cursor, steps.len(), |step| Ok(steps[step]))?;
                let first = if hits.first() == Some(&true) {
                    "hit"
                } else {
                    "rest"
                };
                let edits = hits
                    .into_iter()
                    .take(steps.len() - start)
                    .enumerate()
                    .map(|(i, active)| Edit::SetRhythm {
                        node: node.id,
                        step: start + i,
                        active,
                    })
                    .collect::<Vec<_>>();
                let n = edits.len();
                let label = if n == 1 {
                    format!("{verb} rhythm {first} at step {}", start + 1)
                } else {
                    format!("{verb} {n} rhythm steps at step {}", start + 1)
                };
                destination.write(edits, start, n, label)
            }
            Clip::Values { unit, span, points } => {
                ensure!(
                    w.pattern_canvas_focused() && w.pattern_scope() == EditScope::Definition,
                    "Paste values in Definition scope"
                );
                let node = self.node()?;
                let NodeBody::Values {
                    unit: dest_unit,
                    period,
                    points: existing,
                    ..
                } = &node.body
                else {
                    bail!("Select a literal Values or Degrees node to paste values");
                };
                ensure!(
                    unit == *dest_unit,
                    "Clipboard holds {} values, target node is {}",
                    unit_label(unit),
                    unit_label(*dest_unit)
                );
                let start = destination.start(cursor, *period as usize, |step| {
                    Ok(existing.iter().any(|p| p.step as usize == step))
                })? as u32;
                let end = start.saturating_add(span).min(*period);
                let mut edits = Vec::new();
                let mut written = HashSet::new();
                for p in points {
                    let step = start.saturating_add(p.step);
                    if step < end {
                        written.insert(step);
                        edits.push(Edit::SetValue {
                            node: node.id,
                            step,
                            value: Some(p.value),
                        });
                    }
                }
                ensure!(
                    !written.is_empty(),
                    "No clipboard value points fit within this node's period"
                );
                for old in existing {
                    if (start..end).contains(&old.step) && !written.contains(&old.step) {
                        edits.push(Edit::SetValue {
                            node: node.id,
                            step: old.step,
                            value: None,
                        });
                    }
                }
                let n = written.len();
                let label = if n == 1 {
                    format!("{verb} value point at step {}", start + 1)
                } else {
                    format!("{verb} {n} value points at step {}", start + 1)
                };
                destination.write(edits, start as usize, (end - start) as usize, label)
            }
        }
    }
}

fn unit_label(unit: ValueUnit) -> &'static str {
    match unit {
        ValueUnit::Normalized => "normalized",
        ValueUnit::Degrees => "degree",
    }
}
