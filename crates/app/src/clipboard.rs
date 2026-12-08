//! Yank and paste: placements in Arrange; note steps, rhythm hits, and value
//! breakpoints in Pattern (`[count]y` copies a span). `p` pastes at an empty
//! cursor cell or after an occupied one; `P` overwrites at the cursor.
//! Pasting is an ordinary atomic undoable edit.
use super::*;
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub(super) enum Clip {
    /// A placement, pasted with a fresh identity and its local exceptions.
    Placement(Placement),
    /// One or more note steps (single step via `y`, span via `[count]y`), each holding sparse `NoteEvent`s.
    Notes(Vec<Vec<NoteEvent>>),
    /// One or more rhythm hit states (single step via `y`, span via `[count]y`).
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
        format!("Copied step {} · Cmd/Ctrl+V pastes", start + 1)
    } else {
        format!(
            "Copied {take} note steps ({}–{}) · Cmd/Ctrl+V pastes",
            start + 1,
            start + take
        )
    }
}

impl App {
    pub(crate) fn cut_selection(&mut self) -> Result<Outcome> {
        self.sync_hovered_selection_for_action();
        self.yank(1)?;
        let scope = self.normal_scope();
        self.execute_delete_or_unlink(scope)
            .unwrap_or_else(|| Ok(Outcome::default()))
    }

    pub fn copy_span(&mut self, count: usize) -> Result<Outcome> {
        self.sync_hovered_selection_for_action();
        self.yank(count.max(1))
    }

    pub(crate) fn copy_selection(&mut self) -> Result<Outcome> {
        self.sync_hovered_selection_for_action();
        let count = self.input.count.take().unwrap_or(1);
        self.yank(count)
    }

    pub(crate) fn paste_selection(&mut self) -> Result<Outcome> {
        self.sync_hovered_selection_for_action();
        self.paste(true)
    }

    pub(crate) fn paste_in_place(&mut self) -> Result<Outcome> {
        self.sync_hovered_selection_for_action();
        self.paste(false)
    }

    pub(crate) fn select_all_context(&mut self) -> Result<Outcome> {
        self.sync_hovered_selection_for_action();
        if self.take_focused() {
            let total = self.current_take().map_or(0, |t| t.bars() as usize);
            if total > 0 {
                self.takes.mark_start = Some(0);
                self.takes.mark_end = Some(total - 1);
                self.status = format!("Selected all {total} take bars");
            }
            return Ok(Outcome::default());
        }
        if self.pattern_canvas_focused() {
            let len = self.current_length().max(1);
            let saved = self.cursor;
            self.cursor = 0;
            let res = self.yank(len);
            self.cursor = saved.min(len - 1);
            return res;
        }
        if self.on_placements() && self.selected_placement.is_some() {
            return self.yank(1);
        }
        self.open_radial_from_focus()
    }
    fn on_placements(&self) -> bool {
        self.arrange_canvas_focused() && self.arrange_ui.view == ArrangeView::Placements
    }

    fn on_steps(&self) -> bool {
        self.pattern_canvas_focused()
    }

    pub(super) fn yank(&mut self, count: usize) -> Result<Outcome> {
        let span = count.max(1);
        if self.on_placements() {
            let (_, placement) = self
                .selected_placement
                .and_then(|id| self.placement(id))
                .context("Move onto a placement to yank it")?;
            let name = self
                .node(placement.node)
                .map_or_else(|| "placement".into(), Node::display_name);
            self.clipboard = Some(Clip::Placement(placement.clone()));
            self.status = format!("Copied {name} · Cmd/Ctrl+V pastes");
            return Ok(Outcome::default());
        }
        ensure!(
            self.on_steps(),
            "Cmd/Ctrl+C copies a placement in Arrange or steps/hits/values in Pattern"
        );
        let len = self.current_length().max(1);
        let start = self.cursor.min(len - 1);
        let take = span.min(len.saturating_sub(start)).max(1);

        if matches!(self.scope, EditScope::Placement(_)) {
            let mut steps = Vec::with_capacity(take);
            for offset in 0..take {
                match self.value_of(self.selected_node, self.scope, start + offset)? {
                    NodeValue::Notes(events) => steps.push(events),
                    _ => bail!("Expected note step in placement scope"),
                }
            }
            self.clipboard = Some(Clip::Notes(steps));
            self.status = format_notes_yank_status(start, take);
            return Ok(Outcome::default());
        }

        let node = self
            .selected_node_object()
            .context("Select a node")?
            .clone();
        let ty = self.doc.project().node_type(node.id)?;
        match ty {
            NodeType::Notes => {
                let mut steps = Vec::with_capacity(take);
                for offset in 0..take {
                    match self.value_of(Some(node.id), EditScope::Definition, start + offset)? {
                        NodeValue::Notes(events) => steps.push(events),
                        _ => bail!("Expected note step"),
                    }
                }
                self.clipboard = Some(Clip::Notes(steps));
                self.status = format_notes_yank_status(start, take);
            }
            NodeType::Rhythm => {
                let mut hits = Vec::with_capacity(take);
                for offset in 0..take {
                    match self.value_of(Some(node.id), EditScope::Definition, start + offset)? {
                        NodeValue::Rhythm(active) => hits.push(active),
                        _ => bail!("Expected rhythm hit"),
                    }
                }
                let active_count = hits.iter().filter(|&&on| on).count();
                self.clipboard = Some(Clip::Rhythm(hits));
                self.status = if take == 1 {
                    format!(
                        "Copied rhythm step {} ({}) · Cmd/Ctrl+V pastes",
                        start + 1,
                        if active_count > 0 { "hit" } else { "rest" }
                    )
                } else {
                    format!("Copied {take} rhythm steps ({active_count} hits) · Cmd/Ctrl+V pastes")
                };
            }
            NodeType::Values(unit) => {
                let span_u32 = take as u32;
                let points = if take == 1 {
                    let NodeValue::Value(value) = self.resolve_node(node.id, start as i64)? else {
                        bail!("Expected scalar value");
                    };
                    vec![ValuePoint { step: 0, value }]
                } else if let NodeBody::Values { points, .. } = &node.body {
                    let start_u32 = start as u32;
                    let end_u32 = start_u32 + span_u32;
                    let mut span_pts: Vec<ValuePoint> = points
                        .iter()
                        .filter(|p| p.step >= start_u32 && p.step < end_u32)
                        .map(|p| ValuePoint {
                            step: p.step - start_u32,
                            value: p.value,
                        })
                        .collect();
                    if span_pts.is_empty() {
                        let NodeValue::Value(value) = self.resolve_node(node.id, start as i64)?
                        else {
                            bail!("Expected scalar value");
                        };
                        span_pts.push(ValuePoint { step: 0, value });
                    }
                    span_pts
                } else {
                    let mut sampled = Vec::with_capacity(take);
                    for offset in 0..take {
                        let NodeValue::Value(value) =
                            self.resolve_node(node.id, (start + offset) as i64)?
                        else {
                            bail!("Expected scalar value");
                        };
                        sampled.push(ValuePoint {
                            step: offset as u32,
                            value,
                        });
                    }
                    sampled
                };
                let count_pts = points.len();
                self.clipboard = Some(Clip::Values {
                    unit,
                    span: span_u32,
                    points,
                });
                self.status = if take == 1 {
                    format!("Copied value at step {} · Cmd/Ctrl+V pastes", start + 1)
                } else {
                    format!(
                        "Copied {count_pts} value point{} ({take} steps) · Cmd/Ctrl+V pastes",
                        if count_pts == 1 { "" } else { "s" }
                    )
                };
            }
        }
        Ok(Outcome::default())
    }

    pub(super) fn paste(&mut self, after: bool) -> Result<Outcome> {
        let clip = self
            .clipboard
            .clone()
            .context("Nothing copied · Cmd/Ctrl+C copies a placement or steps/hits/values")?;
        match clip {
            Clip::Placement(mut placement) => {
                ensure!(self.on_placements(), "Paste placements in Arrange");
                let lane = self.selected_lane.context("Select a lane")?;
                let under = self
                    .selected_placement
                    .and_then(|id| self.block(id))
                    .filter(|block| block.lane == lane);
                let bar_map = self.doc.project().bar_map();
                let start_i64 = match (after, &under) {
                    (true, Some(block)) => {
                        i64::from(block.start_step()) + i64::from(block.length_steps())
                    }
                    _ => bar_map.snap_bar_down(u64::from(self.arrange_ui.step)) as i64,
                };
                let start = u32::try_from(start_i64)
                    .ok()
                    .context("Paste target is before bar 1")?;
                let end_step = start
                    .checked_add(placement.length_steps)
                    .context("Pasted placement extends past arrangement bounds")?;
                let end_bar = bar_map.bars_covering(u64::from(end_step));
                ensure!(
                    end_bar <= cadence_core::material::MAX_BARS,
                    "Cannot paste placement past the {}-bar arrangement limit",
                    cadence_core::material::MAX_BARS
                );
                let node_name = self
                    .node(placement.node)
                    .map_or_else(|| "placement".into(), Node::display_name);
                placement.start_step = start as i32;
                placement.id = self.doc.fresh_ids(1)?[0];
                // It is written where the block under the cursor is, so that it is heard
                // there: under a section's block a placement of the song would not be.
                let home = under.map_or(Home::Song, |block| block.home);
                // Pasting past the end lengthens the song in the same edit.
                let mut edits = Vec::new();
                if end_bar > self.doc.project().bars {
                    edits.push(Edit::SetBars { bars: end_bar });
                }
                edits.push(self.put_placement_in(home, lane, placement)?);
                let span = bar_map.bar_at_step(u64::from(start));
                let label = if u64::from(start) == span.start_step {
                    format!("Pasted '{node_name}' at bar {}", span.bar + 1)
                } else {
                    format!(
                        "Pasted '{node_name}' at bar {} · step {}",
                        span.bar + 1,
                        u64::from(start) - span.start_step + 1
                    )
                };
                let out = self.commit(edits, label)?;
                self.arrange_ui.step = start;
                self.select_at_cursor();
                Ok(out)
            }
            Clip::Notes(steps) => {
                ensure!(self.on_steps(), "Paste notes in Pattern");
                let len = self.current_length().max(1);
                self.cursor = self.cursor.min(len - 1);
                if after {
                    let occupied = matches!(
                        self.value_of(self.selected_node, self.scope, self.cursor),
                        Ok(NodeValue::Notes(events)) if !events.is_empty()
                    );
                    if occupied {
                        self.cursor = (self.cursor + 1) % len;
                    }
                }
                let start = self.cursor;
                let mut edits = Vec::new();
                let build_result: Result<()> = (|| {
                    for (offset, step_events) in steps.into_iter().enumerate() {
                        if start + offset >= len {
                            break;
                        }
                        self.cursor = start + offset;
                        edits.push(self.edits_for_current_notes(step_events)?);
                    }
                    Ok(())
                })();
                self.cursor = start;
                build_result?;
                ensure!(!edits.is_empty(), "Nothing fits at the current step");
                let pasted = edits.len();
                let label = if pasted == 1 {
                    format!("Pasted note step at step {}", start + 1)
                } else {
                    format!("Pasted {pasted} note steps at step {}", start + 1)
                };
                let out = self.commit(edits, label)?;
                self.clamp_note_voice();
                Ok(out)
            }
            Clip::Rhythm(hits) => {
                ensure!(self.on_steps(), "Paste rhythm in Pattern");
                ensure!(
                    self.scope == EditScope::Definition,
                    "Switch to Definition scope to paste rhythm hits"
                );
                let node = self
                    .selected_node_object()
                    .context("Select a literal rhythm node")?;
                let NodeBody::Rhythm { steps } = &node.body else {
                    bail!("Select a literal Rhythm node to paste rhythm hits");
                };
                let node_id = node.id;
                let len = steps.len().max(1);
                let cur = self.cursor.min(len - 1);
                let occupied = steps.get(cur).copied().unwrap_or(false);
                self.cursor = if after && occupied {
                    (cur + 1) % len
                } else {
                    cur
                };
                let start = self.cursor;
                let first_active = hits.first().copied().unwrap_or(false);
                let edits: Vec<Edit> = hits
                    .into_iter()
                    .enumerate()
                    .take_while(|(offset, _)| start + offset < len)
                    .map(|(offset, active)| Edit::SetRhythm {
                        node: node_id,
                        step: start + offset,
                        active,
                    })
                    .collect();
                ensure!(!edits.is_empty(), "Nothing fits at the current step");
                let pasted = edits.len();
                let label = if pasted == 1 {
                    format!(
                        "Pasted rhythm {} at step {}",
                        if first_active { "hit" } else { "rest" },
                        start + 1
                    )
                } else {
                    format!("Pasted {pasted} rhythm steps at step {}", start + 1)
                };
                let out = self.commit(edits, label)?;
                self.clamp_note_voice();
                Ok(out)
            }
            Clip::Values { unit, span, points } => {
                ensure!(self.on_steps(), "Paste values in Pattern");
                ensure!(
                    self.scope == EditScope::Definition,
                    "Switch to Definition scope to paste values"
                );
                let node = self
                    .selected_node_object()
                    .context("Select a literal value node")?;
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
                    *dest_unit == unit,
                    "Clipboard holds {} values, target node is {}",
                    unit_label(unit),
                    unit_label(*dest_unit)
                );
                let node_id = node.id;
                let period = *period;
                let existing = existing.clone();
                let len = (period as usize).max(1);
                self.cursor = self.cursor.min(len - 1);
                if after && existing.iter().any(|p| p.step == self.cursor as u32) {
                    self.cursor = (self.cursor + 1) % len;
                }
                let dest_start = self.cursor as u32;
                let dest_end = dest_start.saturating_add(span).min(period);
                let mut edits = Vec::new();
                let mut written_steps = HashSet::new();
                for pt in &points {
                    let target_step = dest_start.saturating_add(pt.step);
                    if target_step < period {
                        written_steps.insert(target_step);
                        edits.push(Edit::SetValue {
                            node: node_id,
                            step: target_step,
                            value: Some(pt.value),
                        });
                    }
                }
                ensure!(
                    !written_steps.is_empty(),
                    "No clipboard value points fit within this node's period"
                );
                if span > 1 {
                    for old in &existing {
                        if old.step >= dest_start
                            && old.step < dest_end
                            && !written_steps.contains(&old.step)
                        {
                            edits.push(Edit::SetValue {
                                node: node_id,
                                step: old.step,
                                value: None,
                            });
                        }
                    }
                }
                let written = written_steps.len();
                let label = if written == 1 {
                    format!("Pasted value point at step {}", dest_start + 1)
                } else {
                    format!("Pasted {written} value points at step {}", dest_start + 1)
                };
                let out = self.commit(edits, label)?;
                self.clamp_note_voice();
                Ok(out)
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
