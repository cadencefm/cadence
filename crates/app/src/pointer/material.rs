use super::*;
use crate::verbs::ObjectVerb;
use crate::workspace::{MaterialPick, MaterialRange};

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
                app.click_notes(|app| app.pick_material(step, MaterialPick::Step))
            }
            Self::SelectPatternNote { step, voice } => {
                app.click_notes(|app| app.pick_material(step, MaterialPick::Voice(voice)))
            }
            Self::ClickPatternNoteCell { step, midi, voice } => {
                app.click_notes(|app| app.pick_material(step, MaterialPick::Cell { midi, voice }))
            }
            Self::MarqueeSelectPatternNotes {
                start_step,
                end_step,
                min_midi,
                max_midi,
            } => {
                app.suspend_follow();
                app.click_notes(|app| {
                    app.select_material_range(MaterialRange::Notes {
                        start: (start_step, min_midi),
                        end: (end_step, max_midi),
                    })
                });
                Ok(Outcome::default())
            }
            Self::MarqueeSelectPatternSteps {
                start_step,
                end_step,
            } => {
                app.suspend_follow();
                app.click_notes(|app| {
                    app.select_material_range(MaterialRange::Steps(start_step, end_step))
                });
                Ok(Outcome::default())
            }
            Self::ExtendPatternNoteSelection { step, midi } => {
                app.suspend_follow();
                app.click_notes(|app| {
                    app.select_material_range(MaterialRange::ExtendNotes(step, midi))
                });
                Ok(Outcome::default())
            }
            Self::ExtendPatternStepSelection { step } => {
                app.suspend_follow();
                app.click_notes(|app| app.select_material_range(MaterialRange::ExtendSteps(step)));
                Ok(Outcome::default())
            }
            Self::DuplicatePatternMultiNotes {
                delta_step,
                delta_midi,
            } => {
                app.hold_shown_pitches();
                app.move_or_duplicate_selected_pattern_notes(delta_step, delta_midi, true, None)
            }
            Self::TogglePatternNote { step, midi } => {
                app.hold_shown_pitches();
                Self::toggle_pattern_note(app, step, midi)
            }
            Self::DeletePatternNote { step, voice, midi } => {
                app.hold_shown_pitches();
                app.delete_step_note_voice(step, voice, midi)
            }
            Self::DuplicatePatternNote {
                from,
                to_step,
                to_midi,
            } => {
                app.hold_shown_pitches();
                app.move_or_duplicate_step_note(from, to_step, to_midi, true, None)
            }
            Self::ToggleRhythmStep { step } => {
                let node = app.selected_node().context("Select material")?;
                app.edit_rhythm_step(node, step, crate::editing::RhythmChange::Toggle)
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
                app.workspace_mut().set_material_tab(tab);
                app.set_status(format!("Material Rack → {}", tab.label()));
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
                app.set_status(match scope {
                    crate::layout::MaterialEditScope::SharedSource => "Scope → Shared source",
                    crate::layout::MaterialEditScope::SharedSection(_) => "Scope → Shared section",
                    crate::layout::MaterialEditScope::ThisVisit(_) => "Scope → This visit",
                    crate::layout::MaterialEditScope::PlacementLocal(_) => "Scope → Local steps",
                });
                Ok(Outcome::default())
            }
            Self::ToggleMaterialTrace { tile } => {
                app.focus_material_tile(tile)?;
                let shown = app.workspace_mut().toggle_material_trace();
                app.set_status(if shown {
                    "Trace step ribbon shown"
                } else {
                    "Trace step ribbon hidden"
                });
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
            Self::ToggleTransformBypass { node_id } => {
                app.run_object_command(ObjectVerb::Switch.on(EntityRef::Node(node_id)))
            }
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
                        app.workspace_mut().cancel_tuplet();
                        app.set_status("Cancelled tuplet split");
                        Ok(Outcome::default())
                    }
                }
            }
            Self::TogglePhraseBloom { tile } => {
                if !app.overlays().is_empty() {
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
