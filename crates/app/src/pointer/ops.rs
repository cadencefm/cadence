//! Typed [`PointerOp`] execution across workspace chrome, decks, and overlays.
use super::*;

impl App {
    ///Apply one typed [`PointerOp`] through the session's authoritative controller paths.
    pub fn apply_pointer_op(&mut self, op: PointerOp) -> Result<Outcome> {
        let is_scroll = matches!(op, PointerOp::ScrollDeck { .. });
        let before = (!is_scroll).then(|| self.capture_cursor_follow_snapshot());
        let res = self.apply_pointer_op_inner(op);
        if let Some(snap) = before.as_ref() {
            self.sync_follow_after_cursor_change(snap);
        }
        self.sync_viewports();
        res
    }

    pub(crate) fn focus_tile_if_focusable(&mut self, tile_id: TileId) {
        if self
            .workspace
            .layout
            .deck(tile_id)
            .is_some_and(|d| d.kind.focusable())
        {
            let prev = self.workspace.layout.focus();
            if self.workspace.layout.set_focus(tile_id) {
                self.sync_selection_from_focused_tile();
                if tile_id != prev {
                    self.reset_midi_pickup();
                }
                self.sync_view();
            }
        }
    }

    fn apply_pointer_op_inner(&mut self, op: PointerOp) -> Result<Outcome> {
        if !is_coalesced_drag_op(&op) && !self.pointer_drag.active {
            self.doc.break_coalesce();
        }
        match op {
            // ── Chrome, Focus & BSP Tiling ──
            PointerOp::TogglePlay => self.toggle_play_or_stop_preview(),
            PointerOp::ClearClips => Ok(self.clear_meters(None)),
            PointerOp::CycleFollow => Ok(self.toggle_follow()),
            PointerOp::FocusTile(tile_id) => {
                self.focus_tile_if_focusable(tile_id);
                Ok(Outcome::default())
            }
            PointerOp::OpenDeck(kind) => self.pointer_open_deck(kind),
            PointerOp::ApplyWorkspacePreset(preset) => {
                self.apply_workspace_preset(preset);
                Ok(Outcome::default())
            }
            PointerOp::ResizeSplit { split, ratio } => {
                self.resize_split(split, ratio);
                Ok(Outcome::default())
            }
            PointerOp::DockTile { src, dst, zone } => {
                self.dock_tile(src, dst, zone);
                Ok(Outcome::default())
            }
            PointerOp::SplitTile { tile, axis, kind } => {
                let _ = self.split_tile(tile, axis, kind);
                Ok(Outcome::default())
            }
            PointerOp::CloseTile(tile) => {
                let _ = self.close_tile(tile);
                Ok(Outcome::default())
            }
            PointerOp::ToggleTilePin(tile) => {
                let _ = self.toggle_tile_pin(tile);
                Ok(Outcome::default())
            }
            PointerOp::SetTileKind { tile, kind } => {
                self.set_tile_kind(tile, kind);
                Ok(Outcome::default())
            }
            PointerOp::CycleTileKind(tile) => {
                self.cycle_tile_kind(tile);
                Ok(Outcome::default())
            }
            PointerOp::ToggleTileForm(tile) => {
                self.toggle_tile_form(tile);
                Ok(Outcome::default())
            }
            PointerOp::ToggleTileZoom(tile) => {
                self.focus_tile_if_focusable(tile);
                self.zoom_active();
                Ok(Outcome::default())
            }
            PointerOp::ActivateTrailCrumb(index) => {
                self.activate_trail_crumb(index);
                Ok(Outcome::default())
            }
            PointerOp::DismissOverlay => self.dismiss_active_overlay(),

            // ── Arrange ──
            PointerOp::SeekArrangeStep { step } => {
                let max_step = self.doc.project().arrangement_steps().saturating_sub(1) as u32;
                let clamped = step.min(max_step);
                self.set_arrange_click_target(None, clamped);
                self.set_arrange_cursor(None, clamped);
                self.cue_song(clamped as usize, self.session.perf.playing)
            }
            PointerOp::SelectArrangeSection { instance_id } => {
                if let Some((start_step, name)) = self
                    .doc
                    .project()
                    .instances
                    .iter()
                    .find(|inst| inst.id == instance_id)
                    .map(|inst| {
                        let name = self
                            .doc
                            .project()
                            .section(inst.section)
                            .map_or_else(|| "Section".to_string(), |s| s.name.clone());
                        (inst.start_step, name)
                    })
                {
                    self.set_arrange_cursor(None, start_step);
                    self.open_section_detail(instance_id, false);
                    let bar = self
                        .doc
                        .project()
                        .bar_map()
                        .bar_at_step(u64::from(start_step))
                        .bar
                        + 1;
                    self.status = format!("Section '{name}' · bar {bar}");
                }
                Ok(Outcome::default())
            }
            PointerOp::OpenArrangeSection { instance_id } => {
                self.open_section_detail(instance_id, true);
                Ok(Outcome::default())
            }
            PointerOp::SelectFormSection { section_id } => {
                let instances: Vec<(Id, u32, u32, String)> = self
                    .doc
                    .project()
                    .form()
                    .into_iter()
                    .filter(|(_, s)| s.id == section_id)
                    .map(|(inst, s)| (inst.id, inst.start_step, s.length_steps, s.name.clone()))
                    .collect();
                if !instances.is_empty() {
                    let cur_step = self.arrange_ui.step;
                    let cur_idx = instances
                        .iter()
                        .position(|(_, start, len, _)| (*start..*start + *len).contains(&cur_step));
                    let next_idx = match cur_idx {
                        Some(idx) if instances.len() > 1 => (idx + 1) % instances.len(),
                        Some(idx) => idx,
                        None => 0,
                    };
                    let (inst_id, start_step, _, name) = &instances[next_idx];
                    self.set_arrange_cursor(None, *start_step);
                    self.open_section_detail(*inst_id, false);
                    let bar = self
                        .doc
                        .project()
                        .bar_map()
                        .bar_at_step(u64::from(*start_step))
                        .bar
                        + 1;
                    if instances.len() > 1 {
                        self.status = format!(
                            "Section '{name}' pass {}/{} · bar {bar}",
                            next_idx + 1,
                            instances.len()
                        );
                    } else {
                        self.status = format!("Section '{name}' · bar {bar}");
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::QuickAddSection => {
                let project = self.doc.project();
                let sp_bar = (project.time_signature.steps_per_bar() as u32).max(1);
                let default_len = sp_bar.saturating_mul(4);
                let start_step = project
                    .form()
                    .into_iter()
                    .map(|(inst, s)| inst.start_step.saturating_add(s.length_steps))
                    .max()
                    .unwrap_or_else(|| {
                        let bar = project
                            .bar_map()
                            .bar_at_step(u64::from(self.arrange_ui.step));
                        bar.start_step as u32
                    });
                let mut n = project.sections.len().saturating_add(1);
                let name = loop {
                    let candidate = format!("Section {n}");
                    if !project
                        .sections
                        .iter()
                        .any(|s| s.name.eq_ignore_ascii_case(&candidate))
                    {
                        break candidate;
                    }
                    n += 1;
                };
                let out = self.apply_create_section(name, start_step, default_len)?;
                self.set_arrange_cursor(None, start_step);
                if let Some(arrange_tile) = self.workspace.layout.find_kind(DeckKind::Arrange) {
                    if let Some(tile) = self.workspace.layout.tile_mut(arrange_tile) {
                        tile.show_form = true;
                    }
                }
                Ok(out)
            }
            PointerOp::ToggleScoreCompare => {
                let s = self.workspace.score_state_mut();
                s.compare_transform = !s.compare_transform;
                let on = s.compare_transform;
                self.status = if on {
                    "Score Compare ON (input vs output)".into()
                } else {
                    "Score Compare OFF".into()
                };
                Ok(Outcome::default())
            }
            PointerOp::SetScoreInlineFocus(focus) => {
                self.workspace.score_state_mut().inline_focus = focus;
                Ok(Outcome::default())
            }
            PointerOp::CyclePlacementPhase { placement_id } => self.nudge_control_target(
                crate::controls::ControlTarget::PlacementPhase(placement_id),
                1,
                false,
                false,
            ),
            PointerOp::TogglePlacementOwn { placement_id } => self.nudge_control_target(
                crate::controls::ControlTarget::PlacementScope(placement_id),
                1,
                false,
                false,
            ),
            PointerOp::OpenPlacementReplacePicker { placement_id } => {
                self.open_replace(placement_id, crate::verbs::Replace::Node)
            }
            PointerOp::OpenPlacementLocalSteps { placement_id } => {
                self.apply_open_local_scope(Some(placement_id))
            }
            PointerOp::OpenLaneReplaceRack { lane_id } => self.open_replace_lane_rack(lane_id),
            PointerOp::OpenLaneRack { lane_id } => {
                if let Some(rack_id) = self.lane(lane_id).map(|l| l.rack) {
                    self.selected_lane = Some(lane_id);
                    self.set_selected_rack(RackRef::Rack(rack_id));
                    if let Some(rack_tile) = self.workspace.layout.find_kind(DeckKind::Rack) {
                        if let Some(t) = self.workspace.layout.tile_mut(rack_tile) {
                            t.deck.target = crate::layout::Target::Rack(RackRef::Rack(rack_id));
                        }
                        self.workspace.layout.set_focus(rack_tile);
                        self.sync_selection_from_focused_tile();
                    } else {
                        self.show_detail(Detail::Rack(RackRef::Rack(rack_id)));
                    }
                    self.sync_view();
                }
                Ok(Outcome::default())
            }
            PointerOp::LoopSection { section_id } => self.apply_loop_section(section_id),
            PointerOp::DuplicateSection { section_id } => {
                let end_step = self
                    .doc
                    .project()
                    .instances
                    .iter()
                    .filter_map(|i| {
                        self.doc
                            .project()
                            .section(i.section)
                            .map(|s| i.start_step.saturating_add(s.length_steps))
                    })
                    .max()
                    .unwrap_or(0);
                self.apply_place_section(section_id, end_step)
            }
            PointerOp::EditSection { section_id } => {
                self.begin_workflow(WorkflowKind::EditSection(section_id))
            }
            PointerOp::NudgeLaneTranspose { lane_id, delta } => {
                let addr = ParamRef::Lane {
                    lane: lane_id,
                    slot: cadence_core::params::VoiceSlotParam::Transpose,
                };
                let out = self.nudge_param(addr, delta, false, self.pointer_drag.active)?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::SelectArrangeLane { lane_id } => {
                if self.lane(lane_id).is_some() {
                    self.seed_cursor_from_playhead_for_deck(DeckKind::Arrange);
                    self.set_arrange_click_target(Some(lane_id), self.arrange_ui.step);
                    self.selected_lane = Some(lane_id);
                    self.select_at_cursor();
                }
                Ok(Outcome::default())
            }
            PointerOp::ToggleLaneMute { lane_id } => {
                self.set_lane_muted(lane_id, !self.effective_lane_muted(lane_id))
            }
            PointerOp::OpenArrangeLane { lane_id } => {
                self.open_lane(lane_id)?;
                Ok(Outcome::default())
            }
            PointerOp::ToggleLaneSolo { lane_id } => {
                self.set_lane_solo(lane_id, !self.effective_lane_solo(lane_id))
            }
            PointerOp::CreateAndPlacePatternAt { lane_id, step } => {
                self.create_and_place_pattern_on_lane(lane_id, step)
            }
            PointerOp::QuickAddLane => self.quick_add_lane(),
            PointerOp::SelectArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                self.set_arrange_click_target(Some(lane_id), start_step);
                self.select_arrange_placement(lane_id, placement_id, start_step);
                Ok(Outcome::default())
            }
            PointerOp::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                self.select_arrange_placement(lane_id, placement_id, start_step);
                let visit_inst = self
                    .block(placement_id)
                    .and_then(|b| b.home.instance())
                    .map(|ia| ia.id)
                    .or_else(|| self.placed_section_at(start_step).map(|s| s.instance));
                if let Some(block) = self.block(placement_id) {
                    match block.kind {
                        BlockKind::Play { placement, .. } => {
                            self.select_node(placement.node)?;
                            let mat = self.workspace.material_state_mut();
                            mat.output_node = Some(placement.node);
                            mat.placement = Some(placement_id);
                            mat.lane = Some(lane_id);
                            mat.visit_instance = visit_inst;
                            mat.trace_song_step = Some(start_step);
                            mat.edit_scope = crate::layout::MaterialEditScope::SharedSource;
                        }
                        BlockKind::Silence { .. } => {
                            self.select_placement(placement_id)?;
                        }
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::MoveArrangePlacement {
                lane_id,
                placement_id,
                new_start_step,
            } => {
                let block = self.block(placement_id).context("Placement missing")?;
                let key = self.pointer_coalesce_key(CoalesceKey::PlacementShape(placement_id));
                let out = self.set_placement_span_with_lane_and_key(
                    placement_id,
                    Some(lane_id),
                    i64::from(new_start_step),
                    i64::from(block.length_steps()),
                    true,
                    false,
                    key,
                    true,
                )?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::DuplicateArrangePlacement {
                lane_id,
                placement_id,
                new_start_step,
            } => self.duplicate_placement_to(placement_id, Some(lane_id), Some(new_start_step)),
            PointerOp::ResizeArrangePlacement {
                lane_id,
                placement_id,
                new_length_steps,
            } => {
                let block = self.block(placement_id).context("Placement missing")?;
                let min_len = block
                    .as_play()
                    .and_then(|p| p.exceptions.iter().map(|e| e.step.saturating_add(1)).max())
                    .unwrap_or(4)
                    .max(4);
                let length = new_length_steps.max(min_len);
                let key = self.pointer_coalesce_key(CoalesceKey::PlacementShape(placement_id));
                let out = self.set_placement_span_with_lane_and_key(
                    placement_id,
                    Some(lane_id),
                    i64::from(block.start_step()),
                    i64::from(length),
                    false,
                    false,
                    key,
                    true,
                )?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::MarqueeSelectArrange {
                start_row,
                end_row,
                start_step,
                end_step,
            } => {
                self.suspend_follow();
                self.select_arrange_box(start_row, end_row, start_step, end_step);
                Ok(Outcome::default())
            }
            PointerOp::ExtendArrangeSelection {
                lane_id,
                start_step,
                end_step,
            } => {
                self.suspend_follow();
                self.extend_arrange_selection(lane_id, start_step, end_step);
                Ok(Outcome::default())
            }
            PointerOp::MoveArrangePlacementsGroup {
                items,
                delta_lane,
                delta_steps,
            } => {
                let key = self.pointer_coalesce_key(CoalesceKey::PointerDrag(
                    self.pointer_drag.gesture_id.max(1),
                ));
                let out = self.move_or_duplicate_arrange_group(
                    &items,
                    delta_lane,
                    delta_steps,
                    false,
                    Some(key),
                )?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::DuplicateArrangePlacementsGroup {
                items,
                delta_lane,
                delta_steps,
            } => self.move_or_duplicate_arrange_group(&items, delta_lane, delta_steps, true, None),

            // ── Pattern ──
            PointerOp::SelectPatternStep { step } => {
                self.suspend_follow();
                let max_step = self.current_length().saturating_sub(1);
                let clamped = step.min(max_step);
                self.set_pattern_step_click_target(clamped);
                self.workspace.pattern_state_mut().cursor = clamped;
                self.clamp_note_voice();
                Ok(Outcome::default())
            }
            PointerOp::SelectPatternNote { step, voice } => {
                self.suspend_follow();
                let max_step = self.current_length().saturating_sub(1);
                let clamped = step.min(max_step);
                self.workspace.pattern_state_mut().cursor = clamped;
                self.note_voice = voice;
                self.clamp_note_voice();
                if let Ok(events) = self.current_notes() {
                    let (r, s) = self.editing_key();
                    let voices = editing::step_voices_sorted_in_key(r, s, &events);
                    if let Some(v) = voices.get(self.note_voice).or_else(|| voices.first()) {
                        self.set_pattern_note_click_target(clamped, v.midi);
                    } else {
                        self.set_pattern_step_click_target(clamped);
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::ClickPatternNoteCell { step, midi, voice } => {
                self.suspend_follow();
                let max_step = self.current_length().saturating_sub(1);
                let clamped = step.min(max_step);
                self.set_pattern_note_click_target(clamped, midi);
                self.workspace.pattern_state_mut().cursor = clamped;
                if let Some(v) = voice {
                    self.note_voice = v;
                }
                self.clamp_note_voice();
                Ok(Outcome::default())
            }
            PointerOp::MarqueeSelectPatternNotes {
                start_step,
                end_step,
                min_midi,
                max_midi,
            } => {
                self.suspend_follow();
                self.select_pattern_notes_box(start_step, end_step, min_midi, max_midi);
                Ok(Outcome::default())
            }
            PointerOp::MarqueeSelectPatternSteps {
                start_step,
                end_step,
            } => {
                self.suspend_follow();
                self.select_pattern_step_range(start_step, end_step);
                Ok(Outcome::default())
            }
            PointerOp::ExtendPatternNoteSelection { step, midi } => {
                self.suspend_follow();
                self.extend_pattern_note_selection(step, midi);
                Ok(Outcome::default())
            }
            PointerOp::ExtendPatternStepSelection { step } => {
                self.suspend_follow();
                self.extend_pattern_step_selection(step);
                Ok(Outcome::default())
            }
            PointerOp::MovePatternMultiNotes {
                delta_step,
                delta_midi,
            } => {
                self.lock_pattern_pitch_viewport_for_edit(None);
                let key = self.pointer_coalesce_key(CoalesceKey::PointerDrag(
                    self.pointer_drag.gesture_id.max(1),
                ));
                let out = self.move_or_duplicate_selected_pattern_notes(
                    delta_step,
                    delta_midi,
                    false,
                    Some(key),
                )?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::DuplicatePatternMultiNotes {
                delta_step,
                delta_midi,
            } => {
                self.lock_pattern_pitch_viewport_for_edit(None);
                self.move_or_duplicate_selected_pattern_notes(delta_step, delta_midi, true, None)
            }
            PointerOp::TogglePatternNote { step, midi } => {
                self.lock_pattern_pitch_viewport_for_edit(Some(midi));
                self.pointer_toggle_pattern_note(step, midi)
            }
            PointerOp::PaintPatternNote { step, midi, gate } => {
                self.lock_pattern_pitch_viewport_for_edit(Some(midi));
                let node = self.selected_node.unwrap_or(0);
                let max_step = self.current_length().saturating_sub(1);
                let key = self.pointer_coalesce_key(CoalesceKey::NodeStep {
                    node,
                    scope: self.workspace.pattern_scope(),
                    step: step.min(max_step),
                });
                let out = self.paint_step_note_with_gate_and_key(step, midi, gate, key)?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::DeletePatternNote { step, midi } => {
                self.lock_pattern_pitch_viewport_for_edit(Some(midi));
                self.delete_step_note_midi(step, midi)
            }
            PointerOp::MovePatternNote {
                from_step,
                from_midi,
                to_step,
                to_midi,
            } => {
                self.lock_pattern_pitch_viewport_for_edit(Some(to_midi));
                let node = self.selected_node.unwrap_or(0);
                let key = self.pointer_coalesce_key(CoalesceKey::NodeStep {
                    node,
                    scope: self.workspace.pattern_scope(),
                    step: to_step,
                });
                let out = self.move_or_duplicate_step_note(
                    from_step,
                    from_midi,
                    to_step,
                    to_midi,
                    false,
                    Some(key),
                )?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::DuplicatePatternNote {
                from_step,
                from_midi,
                to_step,
                to_midi,
            } => {
                self.lock_pattern_pitch_viewport_for_edit(Some(to_midi));
                self.move_or_duplicate_step_note(from_step, from_midi, to_step, to_midi, true, None)
            }
            PointerOp::SetPatternNoteGate { step, voice, gate } => {
                self.pointer_set_pattern_note_gate(step, voice, gate)
            }
            PointerOp::SetPatternNoteVelocity {
                step,
                voice,
                velocity,
            } => self.pointer_set_pattern_note_velocity(step, voice, velocity),
            PointerOp::ToggleRhythmStep { step } => {
                self.suspend_follow();
                self.set_pattern_step_click_target(step);
                let Some(id) = self.selected_node else {
                    return Ok(Outcome::default());
                };
                if let Some(NodeBody::Rhythm { steps }) = self.node(id).map(|n| &n.body).cloned() {
                    if steps.is_empty() {
                        return Ok(Outcome::default());
                    }
                    let idx = step % steps.len();
                    self.workspace.pattern_state_mut().cursor = idx;
                    return self.commit_edit(Edit::SetRhythm {
                        node: id,
                        step: idx,
                        active: !steps[idx],
                    });
                }
                let max_step = self.current_length().saturating_sub(1);
                self.workspace.pattern_state_mut().cursor = step.min(max_step);
                Ok(Outcome::default())
            }
            PointerOp::SetValuePoint { index, value } => self.pointer_set_value_point(index, value),
            PointerOp::OpenSourceNode { node_id } => {
                if self.node(node_id).is_some() {
                    self.select_node(node_id)?;
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectPatternNodeInTile { tile, node_id } => {
                self.select_pattern_node_in_tile(tile, node_id)?;
                Ok(Outcome::default())
            }
            PointerOp::SetMaterialRackTab { tile, tab } => {
                self.workspace.layout.set_focus(tile);
                if let Some(mat) = self.workspace.material_state_for_tile_mut(tile) {
                    mat.tab = tab;
                }
                self.sync_selection_from_focused_tile();
                self.status = format!("Material Rack → {}", tab.label());
                Ok(Outcome::default())
            }
            PointerOp::SelectMaterialStage {
                tile,
                node_id,
                step,
            } => {
                self.select_material_stage_in_tile(tile, node_id, step, false)?;
                Ok(Outcome::default())
            }
            PointerOp::ToggleMaterialStageMonitorPin { tile, node_id } => {
                self.workspace.layout.set_focus(tile);
                if let Some(mat) = self.workspace.material_state_for_tile_mut(tile) {
                    let is_out = mat.output_node == Some(node_id);
                    if is_out {
                        mat.pin_output_monitor = !mat.pin_output_monitor;
                        let on = mat.pin_output_monitor;
                        self.status = if on {
                            "Pinned Placement Out live monitor".into()
                        } else {
                            "Unpinned Placement Out live monitor".into()
                        };
                    } else if let Some(slot) =
                        mat.pinned_stages.iter_mut().find(|s| **s == Some(node_id))
                    {
                        *slot = None;
                        self.status = "Unpinned stage monitor".into();
                    } else if let Some(empty) = mat.pinned_stages.iter_mut().find(|s| s.is_none()) {
                        *empty = Some(node_id);
                        self.status = "Pinned stage live monitor".into();
                    } else {
                        mat.pinned_stages[0] = mat.pinned_stages[1];
                        mat.pinned_stages[1] = Some(node_id);
                        self.status = "Pinned stage live monitor".into();
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SetMaterialEditScope { tile, scope } => {
                self.workspace.layout.set_focus(tile);
                let local_pid = match scope {
                    crate::layout::MaterialEditScope::PlacementLocal(pid)
                        if self.placement(pid).is_some() =>
                    {
                        Some(pid)
                    }
                    _ => None,
                };
                if let Some(deck) = self.workspace.layout.deck_mut(tile) {
                    deck.state.material.edit_scope = scope;
                    deck.state.local = local_pid;
                    if let Some(pid) = local_pid {
                        deck.state.material.placement = Some(pid);
                    }
                }
                self.sync_selection_from_focused_tile();
                self.status = match scope {
                    crate::layout::MaterialEditScope::SharedSource => {
                        "Scope → Shared source".into()
                    }
                    crate::layout::MaterialEditScope::SharedSection(_) => {
                        "Scope → Shared section".into()
                    }
                    crate::layout::MaterialEditScope::ThisVisit(_) => "Scope → This visit".into(),
                    crate::layout::MaterialEditScope::PlacementLocal(_) => {
                        "Scope → Local steps".into()
                    }
                };
                Ok(Outcome::default())
            }
            PointerOp::ToggleMaterialTrace { tile } => {
                self.workspace.layout.set_focus(tile);
                if let Some(mat) = self.workspace.material_state_for_tile_mut(tile) {
                    mat.trace_open = !mat.trace_open;
                    let on = mat.trace_open;
                    self.status = if on {
                        "Trace step ribbon shown".into()
                    } else {
                        "Trace step ribbon hidden".into()
                    };
                }
                Ok(Outcome::default())
            }
            PointerOp::ForkMaterialNode { tile, node_id } => {
                self.fork_material_node_in_scope(tile, node_id)
            }
            PointerOp::ClearMaterialScopeOverride {
                tile,
                authored_node,
            } => self.clear_material_scope_override(tile, authored_node),
            PointerOp::OpenMaterialAddStagePicker { tile, anchor_node } => {
                self.workspace.layout.set_focus(tile);
                self.open_material_add_stage_picker(tile, anchor_node)
            }
            PointerOp::OpenMaterialSideInputPicker {
                tile,
                target_node,
                side_index,
            } => {
                self.workspace.layout.set_focus(tile);
                self.open_material_side_input_picker(tile, target_node, side_index)
            }
            PointerOp::OpenMaterialUsesPicker { node_id } => {
                self.open_material_uses_picker(node_id)
            }
            PointerOp::BranchPatternNode {
                tile,
                node_id,
                preset,
            } => self.branch_pattern_node(tile, node_id, preset),
            PointerOp::ToggleTransformBypass { node_id } => self.toggle_transform_bypass(node_id),
            PointerOp::CycleTransformMode { node_id } => self.cycle_transform_mode(node_id),
            PointerOp::ClearPattern { node_id } => self.clear_pattern_node(node_id),
            PointerOp::ClearPatternPitchRow { node_id, midi } => {
                self.clear_pattern_pitch_row(node_id, midi)
            }
            PointerOp::ActivatePatternComposePetal { index } => {
                self.suspend_follow();
                self.apply_compose_petal_by_index(index)
            }
            PointerOp::TogglePatternGhosts => Ok(self.toggle_pattern_ghosts()),
            PointerOp::ApplyPatternTonnetz { op } => {
                self.suspend_follow();
                self.apply_phrase_plr(op)
            }
            PointerOp::SelectPatternTupletOption { divisor } => {
                self.suspend_follow();
                match divisor {
                    Some(d @ 2..=5) => self.apply_phrase_tuplet_split(d),
                    _ => {
                        self.view_state.pattern_compose.tuplet_split_prompt = false;
                        self.status = "Cancelled tuplet split".into();
                        Ok(Outcome::default())
                    }
                }
            }

            // ── Rack & Effect ──
            PointerOp::SelectRackTab(tab) => {
                if let Some(rack_id) = self.active_voice_rack_id() {
                    self.set_rack_chain_focus(RackRef::Rack(rack_id), RackChainFocus::Overview);
                }
                self.set_rack_tab(tab);
                self.workspace.rack_ui_mut().patchbay_cable_id = None;
                if tab == RackTab::Patchbay {
                    if let Some(rack_id) = self.active_voice_rack_id() {
                        if let Some(zone) = self.active_rack_zone(rack_id).cloned() {
                            self.clamp_patchbay_state(&zone);
                        }
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectRackModule(slot) => {
                if let Some(rack_id) = self.active_voice_rack_id() {
                    self.set_rack_chain_focus(RackRef::Rack(rack_id), RackChainFocus::Overview);
                }
                self.workspace.rack_ui_mut().kit_grid = false;
                self.set_rack_panel_slot(slot);
                Ok(Outcome::default())
            }
            PointerOp::SelectRackZone(index) => {
                if let Some(rack_id) = self.active_voice_rack_id() {
                    self.set_rack_chain_focus(RackRef::Rack(rack_id), RackChainFocus::Overview);
                    if let Some(patch) = self.voice_patch(rack_id).cloned() {
                        self.workspace.rack_ui_mut().zone_cursor = patch.clamp_zone_index(index);
                        self.workspace.rack_ui_mut().kit_grid = false;
                        self.workspace.rack_ui_mut().panel_slot = 0;
                        self.workspace.rack_ui_mut().patchbay_cable_id = None;
                        self.clamp_rack_state(&patch);
                        let len = self.control_descriptors().len();
                        self.workspace.set_control_cursor(
                            self.workspace.control_cursor().min(len.saturating_sub(1)),
                        );
                        self.update_zone_tab_status(rack_id);
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::ToggleRackModuleBypass { module_id } => {
                let Some(rack_id) = self.active_voice_rack_id() else {
                    return Ok(Outcome::default());
                };
                let target = self.voice_patch(rack_id).and_then(|patch| {
                    let z_idx = patch.clamp_zone_index(self.workspace.rack_ui().zone_cursor);
                    let z = patch.zones.get(z_idx)?;
                    let m = z.module(module_id)?;
                    Some((z.id, m.bypassed, m.kind.tag().is_bypassable()))
                });
                let Some((zone_id, bypassed, bypassable)) = target else {
                    return Ok(Outcome::default());
                };
                if !bypassable {
                    let rack = RackRef::Rack(rack_id);
                    return self.set_rack_muted(rack, !self.doc.flags().rack_muted(rack));
                }
                self.apply_rack_set_module_bypass(rack_id, zone_id, module_id, !bypassed)
            }
            PointerOp::ToggleRackZoneMuted { zone_index } => {
                let Some(rack_id) = self.active_voice_rack_id() else {
                    return Ok(Outcome::default());
                };
                let target = self
                    .voice_patch(rack_id)
                    .and_then(|patch| patch.zones.get(zone_index))
                    .map(|z| (z.id, z.muted));
                let Some((zone_id, muted)) = target else {
                    return Ok(Outcome::default());
                };
                self.apply_rack_set_zone_muted(rack_id, zone_id, !muted)
            }
            PointerOp::ToggleRackZoneSolo { zone_index } => {
                let Some(rack_id) = self.active_voice_rack_id() else {
                    return Ok(Outcome::default());
                };
                let target = self
                    .voice_patch(rack_id)
                    .and_then(|patch| patch.zones.get(zone_index))
                    .map(|z| (z.id, z.solo));
                let Some((zone_id, solo)) = target else {
                    return Ok(Outcome::default());
                };
                self.apply_rack_set_zone_solo(rack_id, zone_id, !solo)
            }
            PointerOp::ToggleRackKitGrid => {
                self.workspace.rack_ui_mut().kit_grid = !self.workspace.rack_ui().kit_grid;
                if self.workspace.rack_ui().kit_grid {
                    self.workspace.rack_ui_mut().tab = RackTab::Panel;
                    self.workspace.rack_ui_mut().panel_slot = 0;
                    self.status = "Kit Zone Grid · click any voice to inspect its circuit".into();
                } else {
                    self.status = "Rack Macro Circuit".into();
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectRackKitZone(index) => {
                if let Some(rack_id) = self.active_voice_rack_id() {
                    if let Some(patch) = self.voice_patch(rack_id).cloned() {
                        self.workspace.rack_ui_mut().zone_cursor = patch.clamp_zone_index(index);
                        self.workspace.rack_ui_mut().tab = RackTab::Panel;
                        self.workspace.rack_ui_mut().panel_slot = 0;
                        self.workspace.rack_ui_mut().kit_grid = false;
                        self.workspace.rack_ui_mut().patchbay_cable_id = None;
                        self.clamp_rack_state(&patch);
                        let len = self.control_descriptors().len();
                        self.workspace.set_control_cursor(
                            self.workspace.control_cursor().min(len.saturating_sub(1)),
                        );
                        self.update_zone_tab_status(rack_id);
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::FocusRackChain { rack, focus } => {
                self.set_selected_rack(rack);
                self.set_rack_chain_focus(rack, focus);
                self.status = match focus {
                    RackChainFocus::Overview => {
                        format!("{} · Chain Overview", self.rack_name(rack))
                    }
                    RackChainFocus::Out => format!("{} · Out Strip", self.rack_name(rack)),
                    RackChainFocus::Effect(id) => self.effect(id).map_or_else(
                        || format!("{} · Effect #{id}", self.rack_name(rack)),
                        |(_, d)| format!("{} · {}", self.rack_name(rack), d.name),
                    ),
                    RackChainFocus::Modulator(mid) => self
                        .rack_ref(rack)
                        .and_then(|r| r.modulator(mid))
                        .map_or_else(
                            || format!("{} · Modulator #{mid}", self.rack_name(rack)),
                            |m| format!("{} · {}", self.rack_name(rack), m.name),
                        ),
                };
                Ok(Outcome::default())
            }
            PointerOp::ToggleRackModulatorBypass { rack, modulator } => {
                self.toggle_entity_bypass(EntityRef::RackMod { rack, modulator })
            }
            PointerOp::CycleRackModulatorTriggerLane { rack, modulator } => {
                let Some(cur_lane) = self
                    .rack_ref(rack)
                    .and_then(|r| r.modulator(modulator))
                    .map(|m| m.trigger_lane)
                else {
                    return Ok(Outcome::default());
                };
                let lane_ids: Vec<Id> = self.doc.project().lanes.iter().map(|l| l.id).collect();
                let next_lane = match cur_lane {
                    None => lane_ids.first().copied(),
                    Some(lid) => lane_ids
                        .iter()
                        .position(|&x| x == lid)
                        .and_then(|idx| lane_ids.get(idx + 1).copied()),
                };
                self.apply_rack_set_modulator_trigger_lane(rack, modulator, next_lane)
            }
            PointerOp::RemoveRackModulator { rack, modulator } => {
                self.apply_rack_remove_modulator(rack, modulator)
            }
            PointerOp::RemoveRackModLink { rack, link } => {
                self.apply_rack_remove_mod_link(rack, link)
            }
            PointerOp::ToggleEffectBypass { device_id } => self.toggle_effect_bypass(device_id),
            PointerOp::OpenEffectDevice(device_id) => {
                if self.effect(device_id).is_some() {
                    self.open_effect(device_id)?;
                }
                Ok(Outcome::default())
            }
            PointerOp::OpenRackSampleDeck { module_id } => {
                if let Some(rack_id) = self.active_voice_rack_id() {
                    if let Some(zone_id) = self.active_rack_zone(rack_id).map(|z| z.id) {
                        return self.open_sample_deck_for(rack_id, zone_id, module_id);
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SetRackStripScroll(first) => {
                self.workspace.rack_ui_mut().strip_scroll = first;
                Ok(Outcome::default())
            }
            PointerOp::SelectRackCable(cable_id) => {
                if let Some(rack_id) = self.active_voice_rack_id() {
                    if let Some(zone) = self.active_rack_zone(rack_id).cloned() {
                        if zone.cable(cable_id).is_some() {
                            self.workspace.rack_ui_mut().patchbay_cable_id = Some(cable_id);
                            self.status = self.describe_patchbay_cable(&zone, cable_id);
                        }
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectPatchbayNode { col, row, open } => {
                let c = col.min(3);
                if !open {
                    if (self.workspace.rack_ui().patchbay_zoom - 1.0).abs() > 1e-4 {
                        let fallback_col = self.workspace.rack_ui().patchbay_col;
                        self.workspace
                            .rack_ui_mut()
                            .patchbay_col_scroll
                            .get_or_insert(fallback_col);
                    }
                    if c != self.workspace.rack_ui().patchbay_col
                        || self.workspace.rack_ui().patchbay_row == 0
                    {
                        self.workspace
                            .rack_ui_mut()
                            .patchbay_row_scroll
                            .get_or_insert(0);
                    }
                }
                self.workspace.rack_ui_mut().patchbay_col = c;
                self.workspace.rack_ui_mut().patchbay_row = row;
                self.workspace.rack_ui_mut().patchbay_cable_id = None;
                if let Some(rack_id) = self.active_voice_rack_id() {
                    if let Some(zone) = self.active_rack_zone(rack_id).cloned() {
                        let focused_mod = self.clamp_patchbay_state(&zone);
                        if open {
                            if let Some(mod_id) = focused_mod {
                                self.focus_rack_module_panel(rack_id, mod_id);
                            }
                        } else {
                            self.update_patchbay_status(&zone);
                        }
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::ConnectRackCable {
                from_module,
                to_module,
                to_port_index,
            } => self.pointer_connect_rack_cable(from_module, to_module, to_port_index),
            PointerOp::DisconnectRackCable { cable_id } => {
                let rack_id = self.active_voice_rack_id().context("Select a Voice Rack")?;
                let zone_id = self
                    .active_rack_zone(rack_id)
                    .context("Active rack zone missing")?
                    .id;
                if self.workspace.rack_ui().patchbay_cable_id == Some(cable_id) {
                    self.workspace.rack_ui_mut().patchbay_cable_id = None;
                }
                self.apply_rack_disconnect_cable(rack_id, zone_id, cable_id)
            }
            PointerOp::SelectControlRow(row) => {
                self.select_control(row);
                Ok(Outcome::default())
            }
            PointerOp::NudgeControlRow { row, delta } => {
                self.select_control(row);
                let out = self.nudge_control(delta, false, self.pointer_drag.active)?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::OpenFocusedControl => self.open_current(),
            PointerOp::ResetFocusedControl => self.reset_focused_control(),
            PointerOp::ResetParam { address } => self.reset_param_default(address),
            PointerOp::OpenParamValueInput { address } => {
                self.begin_param_value_input(address, String::new())
            }
            PointerOp::SetParamNormalized { address, norm } => {
                self.pointer_set_param_normalized(address, norm)
            }
            PointerOp::SetParamPairNormalized { a, b } => {
                self.pointer_set_param_pair_normalized(a, b)
            }
            PointerOp::ToggleFocusedEffectBypass => {
                if let Detail::Effect(device) = self.detail {
                    return self.toggle_effect_bypass(device);
                }
                if let Detail::Rack(rack) = self.detail {
                    if let RackChainFocus::Effect(device) = self.rack_chain_focus(rack) {
                        return self.toggle_effect_bypass(device);
                    }
                }
                if self.mixer_canvas_focused() {
                    self.clamp_mixer_slot();
                    if let MixerSlot::Insert(idx) = self.view_state.mixer_slot {
                        if let Some(device) = self.mixer_focused_insert(idx) {
                            return self.toggle_effect_bypass(device);
                        }
                    }
                }
                Ok(Outcome::default())
            }

            // ── Mixer ──
            PointerOp::SelectMixerRack(rack) => {
                if self.out_strip(rack).is_some() {
                    self.set_selected_rack(rack);
                    self.clamp_mixer_slot();
                    self.follow_deck();
                    self.status = self.mixer_slot_status();
                }
                Ok(Outcome::default())
            }
            PointerOp::OpenRack(rack) => {
                if self.rack_ref(rack).is_some() {
                    self.open_rack(rack)?;
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectMixerSlot(slot) => {
                self.view_state.mixer_detail_follow_selection = true;
                self.set_mixer_slot(slot);
                self.status = self.mixer_slot_status();
                Ok(Outcome::default())
            }
            PointerOp::SetRackFader { rack, norm } => {
                if self.out_strip(rack).is_some() {
                    self.set_selected_rack(rack);
                    self.clamp_mixer_slot();
                }
                self.pointer_set_param_normalized(
                    ParamRef::Out {
                        rack,
                        param: OutParam::Gain,
                    },
                    norm,
                )
            }
            PointerOp::SetRackPan { rack, norm } => {
                if self.out_strip(rack).is_some() {
                    self.set_selected_rack(rack);
                    self.clamp_mixer_slot();
                }
                self.pointer_set_param_normalized(
                    ParamRef::Out {
                        rack,
                        param: OutParam::Pan,
                    },
                    norm,
                )
            }
            PointerOp::ToggleRackMute(rack) => {
                self.set_rack_muted(rack, !self.doc.flags().rack_muted(rack))
            }
            PointerOp::ToggleRackSolo(rack) => {
                if rack == RackRef::Master {
                    self.status = "Master cannot be soloed".into();
                    return Ok(Outcome::default());
                }
                self.set_rack_solo(rack, !self.doc.flags().rack_solo(rack))
            }
            PointerOp::OpenRackEffect { rack, slot } => {
                if let Some(device) = self.rack_chain(rack).get(slot).map(|d| d.id) {
                    self.open_effect(device)?;
                }
                Ok(Outcome::default())
            }

            // ── Sample ──
            PointerOp::SetSampleCursor { frame } => {
                if let Some((inst, zone, module)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                {
                    if let Some(sample) = self.loaded_sample_for(inst, zone, module) {
                        if sample.frames > 0 {
                            let clamped = frame.min(sample.frames - 1);
                            self.sample_ui.cursor_frame = clamped;
                            let (vs, _) = sample_deck_window(
                                clamped,
                                sample.frames,
                                self.sample_ui.zoom,
                                self.sample_ui.view_start_frame,
                            );
                            self.sample_ui.view_start_frame = vs;
                            self.update_sample_deck_status(inst, zone, module);
                            return Ok(Outcome::default());
                        }
                    }
                }
                self.sample_ui.cursor_frame = frame;
                Ok(Outcome::default())
            }
            PointerOp::SetSampleCrop { start, end } => self.pointer_set_sample_crop(start, end),
            PointerOp::SetSampleLoop { start, end } => self.pointer_set_sample_loop(start, end),
            PointerOp::SelectSampleSlice { index } => {
                let Some((inst, zone, module)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                else {
                    return Ok(Outcome::default());
                };
                let Some(slice_frame) = self
                    .sampler_module_at(inst, zone, module)
                    .and_then(|s| s.slices.get(index))
                    .map(|s| s.frame)
                else {
                    return Ok(Outcome::default());
                };
                let frames = self
                    .loaded_sample_for(inst, zone, module)
                    .map_or(0, |s| s.frames);
                let clamped = if frames > 0 {
                    slice_frame.min(frames - 1)
                } else {
                    slice_frame
                };
                self.sample_ui.cursor_frame = clamped;
                if frames > 0 {
                    let (vs, _) = sample_deck_window(
                        clamped,
                        frames,
                        self.sample_ui.zoom,
                        self.sample_ui.view_start_frame,
                    );
                    self.sample_ui.view_start_frame = vs;
                }
                self.update_sample_deck_status(inst, zone, module);
                Ok(Outcome::default())
            }
            PointerOp::MoveSampleSlice { index, frame } => {
                self.pointer_move_sample_slice(index, frame)
            }
            PointerOp::SelectSampleToolbar(index) => {
                if let Some(&field) = SampleToolbarField::ALL.get(index) {
                    self.sample_ui.toolbar_field = field;
                    self.status = format!("Sample toolbar · {}", field.label());
                }
                Ok(Outcome::default())
            }
            PointerOp::NudgeSampleToolbar { field_idx, delta } => {
                if let Some(&field) = SampleToolbarField::ALL.get(field_idx) {
                    self.sample_ui.toolbar_field = field;
                    let out = self.nudge_sample_deck(delta, false, self.pointer_drag.active)?;
                    self.record_pointer_drag_edit(&out);
                    return Ok(out);
                }
                Ok(Outcome::default())
            }
            PointerOp::ResetSampleToolbar { field_idx } => {
                if let Some(&field) = SampleToolbarField::ALL.get(field_idx) {
                    self.sample_ui.toolbar_field = field;
                    return self.reset_sample_deck_focused();
                }
                Ok(Outcome::default())
            }
            PointerOp::OpenSampleToolbarValueInput { field_idx } => {
                if let Some(&field) = SampleToolbarField::ALL.get(field_idx) {
                    self.sample_ui.toolbar_field = field;
                    return self.begin_sample_toolbar_value_input(field);
                }
                Ok(Outcome::default())
            }
            PointerOp::CycleSampleLoopMode => {
                let Some((rack, zone, module)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                else {
                    return Ok(Outcome::default());
                };
                use cadence_core::sampler::SampleLoopMode;
                let cur = self
                    .voice_patch(rack)
                    .and_then(|p| p.zone(zone))
                    .and_then(|z| z.module(module))
                    .and_then(|m| match &m.kind {
                        ModuleKind::Sampler(s) => Some(s.loop_mode),
                        _ => None,
                    })
                    .unwrap_or(SampleLoopMode::Off);
                let next = match cur {
                    SampleLoopMode::Off => SampleLoopMode::Forward,
                    SampleLoopMode::Forward => SampleLoopMode::PingPong,
                    SampleLoopMode::PingPong => SampleLoopMode::Off,
                };
                self.apply_set_sampler_region(
                    rack,
                    zone,
                    module,
                    None,
                    None,
                    Some(next),
                    None,
                    None,
                    None,
                )
            }
            PointerOp::ToggleSampleSnapZero => {
                self.sample_ui.snap_zero = !self.sample_ui.snap_zero;
                self.status = format!(
                    "Sample zero-crossing snap → {}",
                    if self.sample_ui.snap_zero {
                        "ON"
                    } else {
                        "OFF"
                    }
                );
                Ok(Outcome::default())
            }
            PointerOp::WriteSampleRiffMetadata => {
                let Some((rack, zone, module)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                else {
                    return Ok(Outcome::default());
                };
                self.apply_write_sample_riff_metadata(rack, zone, module)
            }
            PointerOp::SampleSliceOrKitAction => {
                let Some((rack, zone, module)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                else {
                    return Ok(Outcome::default());
                };
                let has_slices = self
                    .voice_patch(rack)
                    .and_then(|p| p.zone(zone))
                    .and_then(|z| z.module(module))
                    .is_some_and(|m| match &m.kind {
                        ModuleKind::Sampler(s) => !s.slices.is_empty(),
                        _ => false,
                    });
                if has_slices {
                    self.open_slice_to_kit_picker(rack, zone, module)
                } else {
                    self.auto_slice_transients(rack, zone, module)
                }
            }
            PointerOp::BrowseSamples => self.browse_samples(),

            // ── Bank, Macros, Graphs, Devices, Overlays ──
            PointerOp::LaunchBankSection { index } => {
                if let Some(section_id) = self.effective_bank_sections().get(index).copied() {
                    self.open_section_detail(section_id, false);
                    let key_hint = self.section_key_char(section_id);
                    return self.trigger_section_jump_by_id(section_id, key_hint);
                }
                Ok(Outcome::default())
            }
            PointerOp::OpenBankSectionDetail { index } => {
                if let Some(section_id) = self.effective_bank_sections().get(index).copied() {
                    self.open_section_detail(section_id, true);
                }
                Ok(Outcome::default())
            }
            PointerOp::LaunchBankSlot { lane_idx, slot_idx } => {
                let Some((lane_id, entry)) = self
                    .doc
                    .project()
                    .lanes
                    .get(lane_idx)
                    .map(|lane| (lane.id, lane.launch.get(slot_idx).copied()))
                else {
                    return Ok(Outcome::default());
                };
                self.view_state.bank_material_active = false;
                self.view_state.bank_lane_follow_selection = false;
                self.view_state.bank_lane_idx = lane_idx;
                self.view_state.bank_launch_idx = slot_idx;
                self.sync_bank_part_selection();
                if let Some(entry) = entry {
                    return self.launch(lane_id, entry, None);
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectBankMaterial { index, open } => {
                self.view_state.bank_material_active = true;
                self.view_state.bank_material_follow_selection = false;
                if let Some(node_id) = self.visible_nodes().get(index).map(|n| n.id) {
                    if open {
                        self.select_node(node_id)?;
                    } else {
                        self.select_library_node(Some(node_id));
                        self.follow_deck();
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectMacro { index } => {
                self.set_macro_slot(usize::from(index));
                Ok(Outcome::default())
            }
            PointerOp::SetMacroValue { index, value } => {
                self.view_state.macro_cursor = usize::from(index).min(MAX_PROJECT_MACROS - 1);
                let target = ParamRef::Macro { index };
                let key = self.pointer_param_coalesce_key(target);
                let out = self.set_macro_normalized_with_key(index, value, Some(key))?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::SelectMacroBinding { index, binding } => {
                let slot = usize::from(index).min(MAX_PROJECT_MACROS - 1);
                self.view_state.macro_cursor = slot;
                let count = self
                    .doc
                    .project()
                    .macro_control(slot as u8)
                    .map_or(0, |m| m.bindings.len());
                self.view_state.macro_binding_cursor = (count > 0).then(|| binding.min(count - 1));
                Ok(Outcome::default())
            }
            PointerOp::BindMacroToParam { index, address } => {
                ensure!(
                    address.is_automatable() && !matches!(address, ParamRef::Macro { .. }),
                    "Target parameter cannot be assigned to a Macro"
                );
                self.view_state.macro_cursor = usize::from(index).min(MAX_PROJECT_MACROS - 1);
                self.apply_bind_macro(index, address, 0.0, 1.0)
            }
            PointerOp::ActivateMacroFocused => self.activate_macro_focused(),
            PointerOp::SetMacroStripScroll(first) => {
                self.view_state.macro_strip_scroll =
                    Some(first.min(cadence_core::macros::MAX_PROJECT_MACROS.saturating_sub(1)));
                Ok(Outcome::default())
            }
            PointerOp::SelectTakeBar {
                bar_index,
                extend_mark,
            } => {
                let total_bars = self.current_take().map_or(0, |t| t.bars() as usize);
                if total_bars > 0 {
                    let clamped = bar_index.min(total_bars - 1);
                    if extend_mark {
                        let anchor = self
                            .session
                            .takes
                            .visual_anchor
                            .or(self.session.takes.mark_start)
                            .unwrap_or(self.session.takes.cursor_bar.min(total_bars - 1));
                        self.session.takes.cursor_bar = clamped;
                        self.session.takes.mark_start = Some(anchor.min(clamped));
                        self.session.takes.mark_end = Some(anchor.max(clamped));
                    } else {
                        self.session.takes.cursor_bar = clamped;
                        if self.session.takes.visual_anchor.is_none() {
                            self.session.takes.mark_start = None;
                            self.session.takes.mark_end = None;
                        } else {
                            self.sync_take_visual_marks();
                        }
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::MarqueeSelectTakeBars { start_bar, end_bar } => {
                let total_bars = self.current_take().map_or(0, |t| t.bars() as usize);
                if total_bars > 0 {
                    let b0 = start_bar.min(end_bar).min(total_bars - 1);
                    let b1 = start_bar.max(end_bar).min(total_bars - 1);
                    self.session.takes.cursor_bar = b1;
                    self.session.takes.mark_start = Some(b0);
                    self.session.takes.mark_end = Some(b1);
                    let count = b1 - b0 + 1;
                    self.status = format!(
                        "Selected {count} take bar{} ({}–{})",
                        if count == 1 { "" } else { "s" },
                        b0 + 1,
                        b1 + 1
                    );
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectOrbitPlacement {
                lane_id,
                placement_id,
                start_step,
                open,
            } => {
                self.selected_lane = Some(lane_id);
                self.selected_placement = Some(placement_id);
                self.set_arrange_cursor(Some(lane_id), start_step);
                self.workspace.score_state_mut().inline_focus =
                    crate::layout::ScoreInlineFocus::Placement(placement_id);
                if let Some(block) = self.block(placement_id) {
                    if let Some(play) = block.as_play() {
                        let node_id = play.node;
                        self.selected_node = Some(node_id);
                        if open {
                            self.open_placement(placement_id)?;
                        } else {
                            self.sync_view();
                        }
                    } else {
                        self.sync_view();
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::OpenOrbitLens { instance_id } => {
                let target_inst = instance_id.or_else(|| self.active_orbit_instance_id());
                if let Some(inst) = target_inst {
                    self.open_section_detail(inst, true);
                } else {
                    self.show_detail(Detail::Orbit(None));
                }
                Ok(Outcome::default())
            }
            PointerOp::KeepTakeSelection => self.keep_take_selection(),
            PointerOp::ToggleTakeArmed => self.toggle_take_armed(),
            PointerOp::SelectGraphNode { col, row, open } => {
                self.view_state.graph_mode = GraphMode::Signal;
                let cols = self.graph_target_columns();
                if !cols.is_empty() {
                    let c = col.min(cols.len() - 1);
                    let r = row.min(cols[c].len().saturating_sub(1));
                    if !open {
                        if (self.view_state.graph_zoom - 1.0).abs() > 1e-4 {
                            self.view_state
                                .graph_col_scroll
                                .get_or_insert(self.view_state.graph_col);
                        }
                        if c != self.view_state.graph_col || self.view_state.graph_row == 0 {
                            self.view_state.graph_row_scroll.get_or_insert(0);
                        }
                    }
                    self.view_state.graph_col = c;
                    self.view_state.graph_row = r;
                    if open {
                        return self
                            .signal_graph_open_target()
                            .unwrap_or_else(|| Ok(Outcome::default()));
                    }
                    if let Some(&target) = cols[c].get(r) {
                        self.sync_selection_from_signal_graph_target(target);
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectSignalCable { index } => {
                self.select_signal_graph_cable(index);
                Ok(Outcome::default())
            }
            PointerOp::SelectCompositionNode { col, row, open } => {
                self.view_state.graph_mode = GraphMode::Composition;
                let cols = self.composition_columns();
                if !cols.is_empty() {
                    let c = col.min(cols.len() - 1);
                    let r = row.min(cols[c].len().saturating_sub(1));
                    if !open {
                        if (self.view_state.graph_zoom - 1.0).abs() > 1e-4 {
                            self.view_state
                                .graph_col_scroll
                                .get_or_insert(self.view_state.composition_col);
                        }
                        if c != self.view_state.composition_col
                            || self.view_state.composition_row == 0
                        {
                            self.view_state.graph_row_scroll.get_or_insert(0);
                        }
                    }
                    self.view_state.composition_col = c;
                    self.view_state.composition_row = r;
                    if open {
                        return self
                            .comp_graph_open_target()
                            .unwrap_or_else(|| Ok(Outcome::default()));
                    }
                    if let Some(&target) = cols[c].get(r) {
                        self.sync_selection_from_composition_graph_target(target);
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SetGraphMode(mode) => {
                self.set_graph_mode(mode);
                Ok(Outcome::default())
            }
            PointerOp::SelectDevicesTab(tab) => {
                self.capture.devices.tab = tab;
                self.status = match tab {
                    DevicesTab::Audio => {
                        "Devices · Audio · click row to pick/run · R rescan".into()
                    }
                    DevicesTab::Midi => {
                        "Devices · MIDI · click row to pick/learn · C add · R rescan".into()
                    }
                };
                Ok(Outcome::default())
            }
            PointerOp::SelectDevicesRow { row, activate } => match self.capture.devices.tab {
                DevicesTab::Audio => {
                    let total = AudioDeckRow::ALL.len();
                    self.capture.devices.cursor = row.min(total.saturating_sub(1));
                    if activate {
                        self.activate_audio_deck_row()
                    } else {
                        Ok(Outcome::default())
                    }
                }
                DevicesTab::Midi => {
                    let total =
                        crate::midi::MidiDeckRow::COUNT + self.effective_midi_mappings().len();
                    self.capture.midi.cursor = row.min(total.saturating_sub(1));
                    if activate {
                        self.activate_midi_deck_row()
                    } else {
                        Ok(Outcome::default())
                    }
                }
            },
            PointerOp::SelectOverlayRow { row, activate } => {
                self.pointer_select_overlay_row(row, activate)
            }
            PointerOp::SelectOverlayFieldRow { field_index } => {
                let project = self.doc.project().clone();
                let changed = match self.overlays.top() {
                    Some(ActiveOverlay::Workflow { .. }) => self
                        .overlays
                        .workflow_mut()
                        .is_some_and(|draft| draft.select_field_index(&project, field_index)),
                    Some(ActiveOverlay::Authoring { .. }) => self
                        .overlays
                        .authoring_mut()
                        .is_some_and(|draft| draft.select_field_index(&project, field_index)),
                    _ => false,
                };
                if changed {
                    self.help_ui.draft_scroll_offset = None;
                }
                Ok(Outcome::default())
            }
            PointerOp::OpenCreateMenu { bank_material } => {
                if bank_material {
                    self.view_state.bank_material_active = true;
                }
                self.begin_create()
            }
            PointerOp::ResetOverlayRow { row } => self.pointer_reset_overlay_row(row),
            PointerOp::SelectOverlayTab(tab) => self.pointer_select_overlay_tab(tab),
            PointerOp::ActivateOverlayButton { index } => {
                self.pointer_activate_overlay_button(index)
            }
            PointerOp::FocusOverlaySearch => self.pointer_focus_overlay_search(),

            // ── Capsule Radial & In-Place Stage Mode ──
            PointerOp::OpenRadial {
                target,
                anchor_x,
                anchor_y,
            } => {
                self.open_radial(
                    target,
                    RadialOrigin::Pointer {
                        x: anchor_x,
                        y: anchor_y,
                    },
                );
                Ok(Outcome::default())
            }
            PointerOp::HoverRadialPetal { index } => {
                self.radial_hover_petal(index);
                Ok(Outcome::default())
            }
            PointerOp::ClearRadialHover => {
                self.radial_clear_hover();
                Ok(Outcome::default())
            }
            PointerOp::ActivateRadialPetal { index } => self.activate_radial_petal(index),
            PointerOp::OpenRadialPetalBind { index } => self.radial_open_petal_bind(index),
            PointerOp::ResetRadialPetal { index } => self.radial_reset_petal_param(index),
            PointerOp::ScrubRadialPetal { index, norm } => {
                let kind = self
                    .radial()
                    .and_then(crate::radial::RadialMenuState::active_ring)
                    .and_then(|r| r.petals.get(index))
                    .map(|p| p.kind.clone());
                let key = match kind {
                    Some(crate::radial::RadialPetalKind::Sculpt { address, .. }) => {
                        self.pointer_param_coalesce_key(address)
                    }
                    Some(crate::radial::RadialPetalKind::NoteSculpt {
                        node_id,
                        step,
                        field,
                    }) => self.pointer_coalesce_key(CoalesceKey::NoteSculpt {
                        node: node_id,
                        scope: self.workspace.pattern_scope(),
                        step,
                        field,
                    }),
                    _ => self.pointer_coalesce_key(CoalesceKey::PointerDrag(
                        self.pointer_drag.gesture_id.max(1),
                    )),
                };
                let out = self.scrub_radial_petal_norm(index, norm, key)?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::PopRadial => {
                self.radial_pop_or_close();
                Ok(Outcome::default())
            }
            PointerOp::CloseRadial => {
                self.close_radial();
                Ok(Outcome::default())
            }
            PointerOp::TogglePhraseBloom { tile } => {
                if !self.overlays.is_empty() {
                    return self.dismiss_active_overlay();
                }
                if let Some(target_tile) = tile {
                    self.focus_tile_if_focusable(target_tile);
                }
                self.toggle_phrase_bloom_halo(None)
            }

            PointerOp::SetPlacementOffset {
                placement_id,
                offset_steps,
            } => {
                let block = self.block(placement_id).context("Placement missing")?;
                let cur_phase = block.phase().context("Silence block has no offset")?;
                let offset = offset_steps.clamp(-1_048_576, 1_048_576);
                let key = self.pointer_coalesce_key(CoalesceKey::PlacementOffset(placement_id));
                let out = self.commit_coalesced(
                    vec![self.put_placement_clock(placement_id, cur_phase, offset)?],
                    format!("Placement offset → {offset:+} steps"),
                    key,
                    true,
                )?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }

            // ── Scroll & Zoom ──
            PointerOp::ScrollDeck {
                deck,
                delta_x,
                delta_y,
            } => {
                self.scroll_deck(deck, delta_x, delta_y);
                Ok(Outcome::default())
            }
            PointerOp::ZoomDeckHorizontal { deck, factor } => {
                if !self.has_blocking_overlay() {
                    self.zoom_deck_horizontal(deck, factor);
                }
                Ok(Outcome::default())
            }
            PointerOp::ZoomDeckVertical { deck, factor } => {
                if !self.has_blocking_overlay() {
                    self.zoom_deck_vertical(deck, factor);
                }
                Ok(Outcome::default())
            }
            PointerOp::ResetDeckZoom { deck } => {
                self.reset_deck_zoom(deck);
                Ok(Outcome::default())
            }
        }
    }

    // ── Private PointerOp Helpers ──

    fn pointer_open_deck(&mut self, kind: DeckKind) -> Result<Outcome> {
        match kind {
            DeckKind::Rack => {
                self.open_rack(self.selected_rack)?;
                Ok(Outcome::default())
            }
            DeckKind::Effect => {
                let device = match self.detail {
                    Detail::Effect(id) => Some(id),
                    _ => self.rack_chain(self.selected_rack).first().map(|d| d.id),
                };
                if let Some(id) = device {
                    self.open_effect(id)?;
                }
                Ok(Outcome::default())
            }
            DeckKind::Sample => {
                if let Some((instrument, zone, module)) = self.resolve_sample_deck_target() {
                    self.open_sample_deck_for(instrument, zone, module)
                } else {
                    self.go_to_deck(layout::Deck::song(DeckKind::Sample));
                    self.normalize_focus();
                    self.status = "Sample deck · live recording monitor".into();
                    Ok(Outcome::default())
                }
            }
            other => self.open_deck(other),
        }
    }

    fn activate_trail_crumb(&mut self, index: usize) {
        let entries = self.trail_entries();
        let Some(back_idx) = entries.get(index).and_then(|(_, idx)| *idx) else {
            return;
        };
        if let Some(nav) = self.workspace.back.get(back_idx).cloned() {
            self.workspace.back.truncate(back_idx);
            self.restore_navigation(nav);
        }
    }

    pub(crate) fn dismiss_active_overlay(&mut self) -> Result<Outcome> {
        let Some(top) = self.overlays.top() else {
            return Ok(Outcome::default());
        };
        match top {
            ActiveOverlay::PresetBrowser(_) | ActiveOverlay::GrooveBrowser(_) => {
                self.cancel_active_preview_browser()
            }
            ActiveOverlay::Browser(_) => Ok(self.close_browser()),
            ActiveOverlay::Create { .. }
            | ActiveOverlay::Workflow { .. }
            | ActiveOverlay::Authoring { .. } => {
                self.cancel_workflow_origin();
                Ok(self.stop_preview_audition_silent())
            }
            ActiveOverlay::Search { .. } => {
                if let Some((_, Some(origin))) = self.overlays.take_search() {
                    self.restore_navigation(origin);
                } else {
                    self.overlays.take_search();
                    self.query.clear();
                }
                Ok(Outcome::default())
            }
            ActiveOverlay::ValueInput(_) => {
                self.overlays.take_value_input();
                Ok(Outcome::default())
            }
            ActiveOverlay::Picker(_) => {
                self.overlays.take_picker();
                if self.is_any_auditioning() {
                    self.stop_audition()
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Palette(_) => {
                self.overlays.take_palette();
                Ok(Outcome::default())
            }
            ActiveOverlay::Radial(_) => {
                self.close_radial();
                Ok(Outcome::default())
            }
            ActiveOverlay::FileHub(_) => {
                self.overlays.clear_pending_confirm();
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::SongProperties(_) => {
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::Help | ActiveOverlay::Inspect | ActiveOverlay::Assets => {
                self.help_ui.searching = false;
                self.help_ui.query.clear();
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::Settings => {
                self.settings_ui.editing = None;
                self.settings_ui.editing_values = false;
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::Confirm(_) | ActiveOverlay::ArrangementInspect => {
                self.overlays.pop();
                Ok(self.release_held())
            }
        }
    }

    pub(crate) fn select_arrange_placement(
        &mut self,
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    ) {
        let prev_node = self.selected_node;
        self.suspend_follow();
        if self.lane(lane_id).is_some() {
            self.selected_lane = Some(lane_id);
        }
        let max_step = self.doc.project().arrangement_steps().saturating_sub(1) as u32;
        self.arrange_ui.step = start_step.min(max_step);
        self.select_at_cursor();
        if let Some(block) = self.block(placement_id) {
            self.selected_placement = Some(placement_id);
            if let Some(lane) = self.lane(block.lane) {
                self.set_selected_rack(RackRef::Rack(lane.rack));
            }
            if let Some(play) = block.as_play() {
                self.selected_node = Some(play.node);
            }
            self.sync_pattern_pitch_for_switched_node(prev_node, self.workspace.pattern_scope());
            self.follow_deck();
        }
    }

    fn pointer_toggle_pattern_note(&mut self, step: usize, midi: u8) -> Result<Outcome> {
        self.select_or_insert_step_note(step, midi)
    }

    fn pointer_set_pattern_note_gate(
        &mut self,
        step: usize,
        voice: usize,
        gate: f32,
    ) -> Result<Outcome> {
        let max_step = self.current_length().saturating_sub(1);
        let clamped_step = step.min(max_step);
        let node = self.selected_node.unwrap_or(0);
        let key = self.pointer_coalesce_key(CoalesceKey::NodeStep {
            node,
            scope: self.workspace.pattern_scope(),
            step: clamped_step,
        });
        let out = self.set_step_voice_gate_with_key(step, voice, gate, key)?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_set_pattern_note_velocity(
        &mut self,
        step: usize,
        voice: usize,
        velocity: f32,
    ) -> Result<Outcome> {
        let max_step = self.current_length().saturating_sub(1);
        let clamped_step = step.min(max_step);
        let node = self.selected_node.unwrap_or(0);
        let key = self.pointer_coalesce_key(CoalesceKey::NodeStep {
            node,
            scope: self.workspace.pattern_scope(),
            step: clamped_step,
        });
        let out = self.set_step_voice_velocity_with_key(step, voice, velocity, key)?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_set_value_point(&mut self, index: usize, value: f32) -> Result<Outcome> {
        let Some(node_id) = self.selected_node else {
            ensure!(value.is_finite(), "Value must be finite");
            return Ok(Outcome::default());
        };
        let period = self
            .node(node_id)
            .and_then(|n| match &n.body {
                NodeBody::Values { period, .. } => Some(*period as usize),
                _ => None,
            })
            .unwrap_or(1);
        let step = index.min(period.saturating_sub(1));
        let key = self.pointer_coalesce_key(CoalesceKey::NodeValue {
            node: node_id,
            step,
        });
        let out = self.set_value_point_with_key(index, value, key)?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_connect_rack_cable(
        &mut self,
        from_module: u16,
        to_module: u16,
        to_port_index: Option<u8>,
    ) -> Result<Outcome> {
        ensure!(from_module != to_module, "Cannot patch a module to itself");
        let rack_id = self.active_voice_rack_id().context("Select a Voice Rack")?;
        let zone = self
            .active_rack_zone(rack_id)
            .context("Active rack zone missing")?
            .clone();
        let from_kind = zone
            .module(from_module)
            .with_context(|| format!("Source module m{from_module} missing"))?
            .kind
            .tag();
        let to_kind = zone
            .module(to_module)
            .with_context(|| format!("Target module m{to_module} missing"))?
            .kind
            .tag();
        ensure!(
            from_kind.has_output(),
            "Module '{}' has no patchable output",
            from_kind.label()
        );
        let to_port = to_port_index
            .and_then(|idx| to_kind.in_ports().get(usize::from(idx)).copied())
            .or_else(|| to_kind.default_in_port(from_kind))
            .with_context(|| {
                format!("Module '{}' has no patchable input ports", to_kind.label())
            })?;
        let amount = cable_default_amount(to_kind, to_port);
        self.apply_rack_connect_cable(rack_id, zone.id, from_module, to_module, to_port, amount)
    }

    fn pointer_set_param_normalized(&mut self, address: ParamRef, norm: f32) -> Result<Outcome> {
        let key = self.pointer_param_coalesce_key(address);
        let out = self.set_param_normalized_with_key(address, norm, Some(key))?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_set_param_pair_normalized(
        &mut self,
        a: (ParamRef, f32),
        b: (ParamRef, f32),
    ) -> Result<Outcome> {
        let key = self.pointer_param_pair_coalesce_key(a.0, b.0);
        let out = self.set_param_pair_normalized_with_key(a, b, key)?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_set_sample_crop(
        &mut self,
        start: Option<usize>,
        end: Option<usize>,
    ) -> Result<Outcome> {
        let (inst, zone, module) = self
            .focused_sample_target()
            .or_else(|| self.resolve_sample_deck_target())
            .context("No active Sampler target")?;
        let snap_zero = !self.pointer_drag.active;
        let key = self.pointer_coalesce_key(CoalesceKey::SampleRegion {
            rack: inst,
            zone,
            module,
        });
        let out = self.set_sample_crop_bounds(
            inst,
            zone,
            module,
            start,
            end,
            snap_zero,
            false,
            Some((key, true)),
        )?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_set_sample_loop(
        &mut self,
        start: Option<usize>,
        end: Option<usize>,
    ) -> Result<Outcome> {
        let (inst, zone, module) = self
            .focused_sample_target()
            .or_else(|| self.resolve_sample_deck_target())
            .context("No active Sampler target")?;
        let snap_zero = !self.pointer_drag.active;
        let key = self.pointer_coalesce_key(CoalesceKey::SampleRegion {
            rack: inst,
            zone,
            module,
        });
        let out = self.set_sample_loop_bounds(
            inst,
            zone,
            module,
            start,
            end,
            snap_zero,
            false,
            Some((key, true)),
        )?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_move_sample_slice(&mut self, index: usize, frame: usize) -> Result<Outcome> {
        let (inst, zone, module) = self
            .focused_sample_target()
            .or_else(|| self.resolve_sample_deck_target())
            .context("No active Sampler target")?;
        let snap_zero = !self.pointer_drag.active;
        let key = self.pointer_coalesce_key(CoalesceKey::SampleSliceMove {
            rack: inst,
            zone,
            module,
            index,
        });
        let out = self.move_sample_slice_to_frame(
            inst,
            zone,
            module,
            index,
            frame,
            snap_zero,
            false,
            Some((key, true)),
        )?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_select_overlay_row(&mut self, row: usize, activate: bool) -> Result<Outcome> {
        let Some(top) = self.overlays.top() else {
            return Ok(Outcome::default());
        };
        match top {
            ActiveOverlay::Picker(_) => {
                if let Some(picker) = self.overlays.picker_mut() {
                    picker.set_cursor(row);
                }
                if activate {
                    self.choose_picked(None)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Palette(_) => {
                let count = self
                    .overlays
                    .palette()
                    .map_or(0, |p| self.filtered_palette_count(p));
                if let Some(p) = self.overlays.palette_mut() {
                    p.cursor = row.min(count.saturating_sub(1));
                }
                if activate {
                    self.activate_palette_selection()
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Browser(_) => {
                let count = self.assets.library.filtered_count();
                self.assets.library.cursor = row.min(count.saturating_sub(1));
                self.refresh_browser_selection(false)?;
                if activate {
                    self.accept_browser_selection()
                } else {
                    Ok(self.stop_preview_audition_silent())
                }
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    let count = pb.visible_indices().len();
                    pb.list.select_row(row, count);
                }
                if activate {
                    self.commit_preset_browser()
                } else {
                    self.apply_preset_browser_preview()
                }
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = self.overlays.groove_browser_mut() {
                    let count = gb.visible_indices().len();
                    gb.list.select_row(row, count);
                }
                if activate {
                    self.commit_groove_browser()
                } else {
                    self.apply_groove_browser_preview()
                }
            }
            ActiveOverlay::Settings => {
                let targets = self.settings_row_targets();
                if targets.is_empty() {
                    return Ok(Outcome::default());
                }
                let clamped = row.min(targets.len() - 1);
                self.settings_ui.cursor = clamped;
                if activate {
                    self.activate_settings_row(targets[clamped])
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::SongProperties(_) => {
                let clamped = row.min(SongPropRow::ALL.len() - 1);
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = clamped;
                }
                if activate {
                    self.activate_song_property(SongPropRow::from_index(clamped))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::FileHub(_) => {
                if let Some(mut hub) = self.overlays.take_file_hub() {
                    let max_row = hub.row_count().saturating_sub(1);
                    let next_row = row.min(max_row);
                    if hub.cursor != next_row {
                        hub.editing_field = None;
                    }
                    hub.searching = false;
                    hub.cursor = next_row;
                    if hub.tab.is_list_tab() {
                        self.warm_file_hub_preview(&mut hub);
                    }
                    self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
                }
                if activate {
                    self.handle_file_hub(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Create { .. } => {
                let max = drafts::CREATE_CHOICES.len().saturating_sub(1);
                if let Some(c) = self.overlays.create_cursor_mut() {
                    *c = row.min(max);
                }
                if activate {
                    self.handle_create(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Help => {
                let max = self.help_entry_count().saturating_sub(1);
                self.help_ui.overlay_scroll = row.min(max);
                Ok(Outcome::default())
            }
            ActiveOverlay::Inspect | ActiveOverlay::Assets => {
                let max = self.inspect_overlay_lines().len().saturating_sub(1);
                self.help_ui.overlay_scroll = row.min(max);
                Ok(Outcome::default())
            }
            ActiveOverlay::ArrangementInspect => {
                let count = self
                    .arrangement_inspection()
                    .map_or(0, |view| view.sources.len());
                if count > 0 {
                    self.arrange_ui.source_cursor = row.min(count - 1);
                    if activate {
                        return self.handle_arrangement_inspection(KeyEvent::new(
                            KeyCode::Enter,
                            KeyModifiers::NONE,
                        ));
                    }
                }
                Ok(Outcome::default())
            }
            ActiveOverlay::Authoring { .. } => {
                let project = self.doc.project().clone();
                let selected = self
                    .overlays
                    .authoring_mut()
                    .is_some_and(|draft| draft.select_candidate_row(&project, row));
                if selected && activate {
                    self.handle_authoring(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Workflow { .. } => {
                let project = self.doc.project().clone();
                let selected = self
                    .overlays
                    .workflow_mut()
                    .is_some_and(|draft| draft.select_candidate_row(&project, row));
                if selected && activate {
                    self.handle_workflow(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Radial(_) => {
                self.radial_hover_petal(row);
                if activate {
                    self.activate_radial_petal(row)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Confirm(_) => {
                if activate {
                    self.pointer_activate_overlay_button(row)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::ValueInput(_) | ActiveOverlay::Search { .. } => Ok(Outcome::default()),
        }
    }

    fn pointer_reset_overlay_row(&mut self, row: usize) -> Result<Outcome> {
        let Some(top) = self.overlays.top() else {
            return Ok(Outcome::default());
        };
        match top {
            ActiveOverlay::Settings => {
                let targets = self.settings_row_targets();
                if targets.is_empty() {
                    return Ok(Outcome::default());
                }
                let clamped = row.min(targets.len() - 1);
                self.settings_ui.cursor = clamped;
                if matches!(targets[clamped], crate::SettingsRowTarget::Core(_)) {
                    self.reset_focused_setting()
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::SongProperties(_) => {
                let clamped = row.min(SongPropRow::ALL.len() - 1);
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = clamped;
                }
                self.reset_song_property()
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn pointer_focus_overlay_search(&mut self) -> Result<Outcome> {
        let Some(top) = self.overlays.top() else {
            return Ok(Outcome::default());
        };
        match top {
            ActiveOverlay::Browser(_) => {
                if let Some(b) = self.overlays.browser_mut() {
                    b.searching = true;
                }
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    pb.list.begin_search();
                }
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = self.overlays.groove_browser_mut() {
                    gb.list.begin_search();
                }
            }
            ActiveOverlay::Picker(_) => {
                let _ = self.handle_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
            }
            ActiveOverlay::Help => {
                self.help_ui.searching = true;
            }
            ActiveOverlay::FileHub(_) => {
                if let Some(hub) = self.overlays.file_hub_mut() {
                    if hub.tab.is_list_tab() {
                        hub.searching = true;
                    }
                }
            }
            ActiveOverlay::Authoring { .. } => {
                if let Some(draft) = self.overlays.authoring_mut() {
                    let _ = draft.focus_search();
                }
            }
            ActiveOverlay::Workflow { .. } => {
                if let Some(draft) = self.overlays.workflow_mut() {
                    let _ = draft.focus_search();
                }
            }
            _ => {}
        }
        Ok(Outcome::default())
    }

    fn pointer_activate_overlay_button(&mut self, index: usize) -> Result<Outcome> {
        match self.overlays.top() {
            Some(ActiveOverlay::Confirm(action)) => {
                let act = action.clone();
                match index {
                    0 => self.handle_confirm_overlay(
                        act,
                        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                    ),
                    2 => self.handle_confirm_overlay(
                        act,
                        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
                    ),
                    _ => self.dismiss_active_overlay(),
                }
            }
            Some(ActiveOverlay::Workflow { .. }) => {
                if index == 0 {
                    self.handle_workflow(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL))
                } else {
                    self.dismiss_active_overlay()
                }
            }
            Some(ActiveOverlay::Authoring { .. }) => {
                if index == 0 {
                    self.handle_authoring(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL))
                } else {
                    self.dismiss_active_overlay()
                }
            }
            Some(ActiveOverlay::Create { .. }) => {
                if index == 0 {
                    self.handle_create(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    self.dismiss_active_overlay()
                }
            }
            Some(ActiveOverlay::ValueInput(_)) => {
                if index == 0 {
                    self.handle_value_input(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    self.dismiss_active_overlay()
                }
            }
            Some(ActiveOverlay::FileHub(_)) if index == 0 => {
                if let Some(hub) = self.overlays.take_file_hub() {
                    let out = self.request_file_hub_dialog(&hub);
                    self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
                    return Ok(out);
                }
                Ok(Outcome::default())
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn pointer_select_overlay_tab(&mut self, tab: usize) -> Result<Outcome> {
        match self.overlays.top() {
            Some(ActiveOverlay::Help) => {
                let max = crate::view::HelpTab::ALL.len().saturating_sub(1);
                self.help_ui.tab = tab.min(max);
                self.help_ui.overlay_scroll = 0;
                Ok(Outcome::default())
            }
            Some(ActiveOverlay::FileHub(_)) => {
                if let Some(&target_tab) = FileHubTab::ALL.get(tab) {
                    if let Some(mut hub) = self.overlays.take_file_hub() {
                        self.switch_file_hub_tab(&mut hub, target_tab);
                        self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
                    }
                }
                Ok(Outcome::default())
            }
            Some(ActiveOverlay::PresetBrowser(_)) => {
                let max = preset_browser::PRESET_CATEGORIES.len().saturating_sub(1);
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    pb.category_idx = tab.min(max);
                    pb.list.cursor = 0;
                    pb.clamp_cursor();
                }
                self.apply_preset_browser_preview()
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn sync_selection_from_signal_graph_target(&mut self, target: crate::view::GraphTarget) {
        use crate::view::GraphTarget;
        match target {
            GraphTarget::Node(id) => {
                if self.node(id).is_some() {
                    self.selected_node = Some(id);
                }
            }
            GraphTarget::Lane(id) => {
                if let Some(rack_id) = self.lane(id).map(|l| l.rack) {
                    self.selected_lane = Some(id);
                    self.set_selected_rack(RackRef::Rack(rack_id));
                }
            }
            GraphTarget::Rack(rack) => {
                if self.rack_ref(rack).is_some() {
                    self.set_selected_rack(rack);
                }
            }
            GraphTarget::Effect(dev_id) => {
                if let Some((rack, _)) = self.effect(dev_id) {
                    self.set_selected_rack(rack);
                }
            }
            GraphTarget::Macro(index) => {
                self.view_state.macro_cursor = usize::from(index).min(MAX_PROJECT_MACROS - 1);
            }
        }
        self.sync_view();
    }

    fn sync_selection_from_composition_graph_target(
        &mut self,
        target: crate::view::CompositionTarget,
    ) {
        use crate::view::CompositionTarget;
        match target {
            CompositionTarget::Node(id) => {
                if self.node(id).is_some() {
                    self.selected_node = Some(id);
                }
            }
            CompositionTarget::Lane(id) => {
                if let Some(rack_id) = self.lane(id).map(|l| l.rack) {
                    self.selected_lane = Some(id);
                    self.set_selected_rack(RackRef::Rack(rack_id));
                }
            }
            CompositionTarget::Rack(id) => {
                if self.rack(id).is_some() {
                    self.set_selected_rack(RackRef::Rack(id));
                }
            }
        }
        self.sync_view();
    }
}
