use super::*;

/// Material commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum MaterialOp {
    SelectPatternStep {
        step: usize,
    },
    SelectPatternNote {
        step: usize,
        voice: usize,
    },
    ClickPatternNoteCell {
        step: usize,
        midi: u8,
        voice: Option<usize>,
    },
    MarqueeSelectPatternNotes {
        start_step: usize,
        end_step: usize,
        min_midi: u8,
        max_midi: u8,
    },
    MarqueeSelectPatternSteps {
        start_step: usize,
        end_step: usize,
    },
    ExtendPatternNoteSelection {
        step: usize,
        midi: u8,
    },
    ExtendPatternStepSelection {
        step: usize,
    },
    DuplicatePatternMultiNotes {
        delta_step: isize,
        delta_midi: i16,
    },
    TogglePatternNote {
        step: usize,
        midi: u8,
    },
    DeletePatternNote {
        step: usize,
        voice: usize,
        midi: u8,
    },
    DuplicatePatternNote {
        from: PatternNoteSource,
        to_step: usize,
        to_midi: u8,
    },
    ToggleRhythmStep {
        step: usize,
    },
    OpenSourceNode {
        node_id: Id,
    },
    SelectPatternNodeInTile {
        tile: TileId,
        node_id: Id,
    },
    SetMaterialRackTab {
        tile: TileId,
        tab: crate::layout::MaterialRackTab,
    },
    SelectMaterialStage {
        tile: TileId,
        node_id: Id,
        step: Option<usize>,
    },
    ToggleMaterialStageMonitorPin {
        tile: TileId,
        node_id: Id,
    },
    SetMaterialEditScope {
        tile: TileId,
        scope: crate::layout::MaterialEditScope,
    },
    ToggleMaterialTrace {
        tile: TileId,
    },
    ForkMaterialNode {
        tile: TileId,
        node_id: Id,
    },
    ClearMaterialScopeOverride {
        tile: TileId,
        authored_node: Id,
    },
    OpenMaterialAddStagePicker {
        tile: TileId,
        anchor_node: Id,
    },
    OpenMaterialSideInputPicker {
        tile: TileId,
        target_node: Id,
        side_index: usize,
    },
    OpenMaterialUsesPicker {
        node_id: Id,
    },
    BranchPatternNode {
        tile: Option<TileId>,
        node_id: Id,
        preset: crate::radial::BranchPatternPreset,
    },
    ToggleTransformBypass {
        node_id: Id,
    },
    CycleTransformMode {
        node_id: Id,
    },
    ClearPattern {
        node_id: Id,
    },
    ClearPatternPitchRow {
        node_id: Id,
        midi: u8,
    },
    ActivatePatternComposePetal {
        index: usize,
    },
    TogglePatternGhosts,
    ApplyPatternTonnetz {
        op: cadence_core::music::NeoRiemannianOp,
    },
    SelectPatternTupletOption {
        divisor: Option<u8>,
    },
    TogglePhraseBloom {
        tile: Option<TileId>,
    },
}

impl MaterialOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::SelectPatternStep { step } => {
                app.suspend_follow();
                let max_step = app.current_length().saturating_sub(1);
                let clamped = step.min(max_step);
                app.set_pattern_step_click_target(clamped);
                app.workspace.pattern_state_mut().cursor = clamped;
                app.clamp_note_voice();
                Ok(Outcome::default())
            }
            Self::SelectPatternNote { step, voice } => {
                app.suspend_follow();
                let max_step = app.current_length().saturating_sub(1);
                let clamped = step.min(max_step);
                app.workspace.pattern_state_mut().cursor = clamped;
                app.workspace.select_voice(voice);
                app.clamp_note_voice();
                if let Ok(events) = app.current_notes() {
                    let (r, s) = app.editing_key();
                    let voices = editing::step_voices_sorted_in_key(r, s, &events);
                    if let Some(v) = voices.get(app.note_voice()).or_else(|| voices.first()) {
                        app.set_pattern_note_click_target(clamped, v.midi);
                    } else {
                        app.set_pattern_step_click_target(clamped);
                    }
                }
                Ok(Outcome::default())
            }
            Self::ClickPatternNoteCell { step, midi, voice } => {
                app.suspend_follow();
                let max_step = app.current_length().saturating_sub(1);
                let clamped = step.min(max_step);
                app.set_pattern_note_click_target(clamped, midi);
                app.workspace.pattern_state_mut().cursor = clamped;
                if let Some(v) = voice {
                    app.workspace.select_voice(v);
                }
                app.clamp_note_voice();
                Ok(Outcome::default())
            }
            Self::MarqueeSelectPatternNotes {
                start_step,
                end_step,
                min_midi,
                max_midi,
            } => {
                app.suspend_follow();
                app.select_pattern_notes_box(start_step, end_step, min_midi, max_midi);
                Ok(Outcome::default())
            }
            Self::MarqueeSelectPatternSteps {
                start_step,
                end_step,
            } => {
                app.suspend_follow();
                app.select_pattern_step_range(start_step, end_step);
                Ok(Outcome::default())
            }
            Self::ExtendPatternNoteSelection { step, midi } => {
                app.suspend_follow();
                app.extend_pattern_note_selection(step, midi);
                Ok(Outcome::default())
            }
            Self::ExtendPatternStepSelection { step } => {
                app.suspend_follow();
                app.extend_pattern_step_selection(step);
                Ok(Outcome::default())
            }
            Self::DuplicatePatternMultiNotes {
                delta_step,
                delta_midi,
            } => {
                app.lock_pattern_pitch_viewport_for_edit(None);
                app.move_or_duplicate_selected_pattern_notes(delta_step, delta_midi, true, None)
            }
            Self::TogglePatternNote { step, midi } => {
                app.lock_pattern_pitch_viewport_for_edit(Some(midi));
                Self::toggle_pattern_note(app, step, midi)
            }
            Self::DeletePatternNote { step, voice, midi } => {
                app.lock_pattern_pitch_viewport_for_edit(Some(midi));
                app.delete_step_note_voice(step, voice, midi)
            }
            Self::DuplicatePatternNote {
                from,
                to_step,
                to_midi,
            } => {
                app.lock_pattern_pitch_viewport_for_edit(Some(to_midi));
                app.move_or_duplicate_step_note(from, to_step, to_midi, true, None)
            }
            Self::ToggleRhythmStep { step } => {
                app.suspend_follow();
                app.set_pattern_step_click_target(step);
                let Some(id) = app.selected_node() else {
                    return Ok(Outcome::default());
                };
                if let Some(NodeBody::Rhythm { steps }) = app.node(id).map(|n| &n.body).cloned() {
                    if steps.is_empty() {
                        return Ok(Outcome::default());
                    }
                    let idx = step % steps.len();
                    app.workspace.pattern_state_mut().cursor = idx;
                    return app.commit_material_edit(Edit::SetRhythm {
                        node: id,
                        step: idx,
                        active: !steps[idx],
                    });
                }
                let max_step = app.current_length().saturating_sub(1);
                app.workspace.pattern_state_mut().cursor = step.min(max_step);
                Ok(Outcome::default())
            }
            Self::OpenSourceNode { node_id } => {
                if app.node(node_id).is_some() {
                    app.select_node(node_id)?;
                }
                Ok(Outcome::default())
            }
            Self::SelectPatternNodeInTile { tile, node_id } => {
                app.select_pattern_node_in_tile(tile, node_id)?;
                Ok(Outcome::default())
            }
            Self::SetMaterialRackTab { tile, tab } => {
                app.focus_material_tile(tile)?;
                app.workspace.material_state_mut().tab = tab;
                app.status = format!("Material Rack → {}", tab.label());
                Ok(Outcome::default())
            }
            Self::SelectMaterialStage {
                tile,
                node_id,
                step,
            } => {
                app.select_material_stage_in_tile(tile, node_id, step, false)?;
                Ok(Outcome::default())
            }
            Self::ToggleMaterialStageMonitorPin { tile, node_id } => {
                app.toggle_material_monitor(tile, node_id)?;
                Ok(Outcome::default())
            }
            Self::SetMaterialEditScope { tile, scope } => {
                app.select_material_scope(tile, scope)?;
                app.status = match scope {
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
            Self::ToggleMaterialTrace { tile } => {
                app.focus_material_tile(tile)?;
                let material = app.workspace.material_state_mut();
                material.trace_open = !material.trace_open;
                app.status = if material.trace_open {
                    "Trace step ribbon shown".into()
                } else {
                    "Trace step ribbon hidden".into()
                };
                Ok(Outcome::default())
            }
            Self::ForkMaterialNode { tile, node_id } => {
                app.fork_material_node_in_scope(tile, node_id)
            }
            Self::ClearMaterialScopeOverride {
                tile,
                authored_node,
            } => app.clear_material_scope_override(tile, authored_node),
            Self::OpenMaterialAddStagePicker { tile, anchor_node } => {
                app.focus_material_tile(tile)?;
                app.open_material_add_stage_picker(tile, anchor_node)
            }
            Self::OpenMaterialSideInputPicker {
                tile,
                target_node,
                side_index,
            } => {
                app.focus_material_tile(tile)?;
                app.open_material_side_input_picker(tile, target_node, side_index)
            }
            Self::OpenMaterialUsesPicker { node_id } => app.open_material_uses_picker(node_id),
            Self::BranchPatternNode {
                tile,
                node_id,
                preset,
            } => app.branch_pattern_node(tile, node_id, preset),
            Self::ToggleTransformBypass { node_id } => app.toggle_transform_bypass(node_id),
            Self::CycleTransformMode { node_id } => app.cycle_transform_mode(node_id),
            Self::ClearPattern { node_id } => app.clear_pattern_node(node_id),
            Self::ClearPatternPitchRow { node_id, midi } => {
                app.clear_pattern_pitch_row(node_id, midi)
            }
            Self::ActivatePatternComposePetal { index } => {
                app.suspend_follow();
                app.apply_compose_petal_by_index(index)
            }
            Self::TogglePatternGhosts => Ok(app.toggle_pattern_ghosts()),
            Self::ApplyPatternTonnetz { op } => {
                app.suspend_follow();
                app.apply_phrase_plr(op)
            }
            Self::SelectPatternTupletOption { divisor } => {
                app.suspend_follow();
                match divisor {
                    Some(d @ 2..=5) => app.apply_phrase_tuplet_split(d),
                    _ => {
                        app.workspace.view_mut().pattern_compose.tuplet_split_prompt = false;
                        app.status = "Cancelled tuplet split".into();
                        Ok(Outcome::default())
                    }
                }
            }
            Self::TogglePhraseBloom { tile } => {
                if !app.overlays.is_empty() {
                    return app.dismiss_active_overlay();
                }
                if let Some(target_tile) = tile {
                    app.focus_tile(target_tile);
                }
                app.toggle_phrase_bloom_halo(None)
            }
        }
    }
    fn toggle_pattern_note(app: &mut App, step: usize, midi: u8) -> Result<Outcome> {
        app.select_or_insert_step_note(step, midi)
    }
}
