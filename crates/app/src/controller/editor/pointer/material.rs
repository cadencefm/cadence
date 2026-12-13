use super::*;
use crate::controller::dispatch::SelectionEdit;
use crate::workspace::{MaterialPick, MaterialRange};

/// Material commands dispatched through [`App::pointer_material`].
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

/// Material Rack pointer gestures can only adjust material view/selection/pickers,
/// audition an edited note, toggle a stage bypass, dismiss an overlay, or author a material edit.
pub(in crate::controller) enum MaterialOutcome {
    Message(String),
    LeaveFollow(Option<String>),
    Visit(crate::workspace::Visit),
    Audition(AuditionRequest),
    Select(SelectionEdit),
    ToggleBypass(Id),
    Dismiss,
}

impl From<crate::phrase_bloom::BloomOutcome> for MaterialOutcome {
    fn from(value: crate::phrase_bloom::BloomOutcome) -> Self {
        match value {
            crate::phrase_bloom::BloomOutcome::Message(msg) => Self::Message(msg),
            crate::phrase_bloom::BloomOutcome::Select(edit) => Self::Select(edit),
        }
    }
}

impl MaterialOp {
    pub(in crate::controller) fn resolve(
        self,
        playback: &Playback,
        workspace: &mut crate::workspace::Workspace,
        overlays: &mut OverlayStack,
    ) -> Result<MaterialOutcome> {
        use crate::commands::BloomAction;
        use crate::editing::{RhythmChange, StageEdit, StepEdit};
        use crate::picker::Picker;
        use crate::workspace::Visit;
        let project = playback.document().project();
        let stage = |op| MaterialOutcome::Select(SelectionEdit::Stage(op));
        let range = |w: &mut crate::workspace::Workspace, span| {
            MaterialOutcome::LeaveFollow(w.select_material_range(project, span))
        };
        let pick = |w: &mut crate::workspace::Workspace, step, what| {
            w.pick_material(project, step, what);
            MaterialOutcome::LeaveFollow(None)
        };
        Ok(match self {
            Self::SelectPatternStep { step } => pick(workspace, step, MaterialPick::Step),
            Self::SelectPatternNote { step, voice } => {
                pick(workspace, step, MaterialPick::Voice(voice))
            }
            Self::ClickPatternNoteCell { step, midi, voice } => {
                pick(workspace, step, MaterialPick::Cell { midi, voice })
            }
            Self::MarqueeSelectPatternNotes {
                start_step,
                end_step,
                min_midi,
                max_midi,
            } => range(
                workspace,
                MaterialRange::Notes {
                    start: (start_step, min_midi),
                    end: (end_step, max_midi),
                },
            ),
            Self::MarqueeSelectPatternSteps {
                start_step,
                end_step,
            } => range(workspace, MaterialRange::Steps(start_step, end_step)),
            Self::ExtendPatternNoteSelection { step, midi } => {
                range(workspace, MaterialRange::ExtendNotes(step, midi))
            }
            Self::ExtendPatternStepSelection { step } => {
                range(workspace, MaterialRange::ExtendSteps(step))
            }
            Self::DuplicatePatternMultiNotes {
                delta_step,
                delta_midi,
            } => {
                workspace.lock_pattern_pitch_viewport_for_edit(playback, None);
                MaterialOutcome::Select(SelectionEdit::Notes {
                    delta_step,
                    delta_midi,
                    operation: GroupOperation::Duplicate,
                })
            }
            Self::TogglePatternNote { step, midi } => {
                let context = workspace.material_context(project);
                if !context.can_edit_current_node_notes() {
                    return Ok(MaterialOutcome::Message(
                        "Derived material is read-only · open a source or freeze to edit".into(),
                    ));
                }
                let voices = context.checked_voices_at(step)?;
                workspace.lock_pattern_pitch_viewport_for_edit(playback, Some(midi));
                if let Some((voice, note)) = voices.iter().enumerate().find(|(_, v)| v.midi == midi)
                {
                    workspace.pick_material(project, step, MaterialPick::Voice(voice));
                    MaterialOutcome::Audition(AuditionRequest::EditedNote {
                        midi,
                        velocity: note.properties.velocity.as_f32(),
                    })
                } else {
                    MaterialOutcome::Select(SelectionEdit::PaintNote {
                        step,
                        midi,
                        gate: None,
                    })
                }
            }
            Self::DeletePatternNote { step, voice, midi } => {
                workspace.lock_pattern_pitch_viewport_for_edit(playback, Some(midi));
                MaterialOutcome::Select(SelectionEdit::DeleteVoice {
                    step,
                    voice,
                    midi: Some(midi),
                })
            }
            Self::DuplicatePatternNote {
                from,
                to_step,
                to_midi,
            } => {
                workspace.lock_pattern_pitch_viewport_for_edit(playback, Some(to_midi));
                MaterialOutcome::Select(SelectionEdit::MoveNote {
                    from,
                    to_step,
                    to_midi,
                    operation: GroupOperation::Duplicate,
                })
            }
            Self::ToggleRhythmStep { step } => MaterialOutcome::Select(SelectionEdit::Step {
                node: workspace.selection().node().context("Select material")?,
                step,
                change: StepEdit::Rhythm(RhythmChange::Toggle),
            }),
            Self::OpenSourceNode { node_id } => MaterialOutcome::Visit(Visit::Node(node_id)),
            Self::SelectPatternNodeInTile { tile, node_id } => {
                MaterialOutcome::Visit(Visit::Stage {
                    tile,
                    node: node_id,
                    step: None,
                    promote_output: false,
                })
            }
            Self::SelectMaterialStage {
                tile,
                node_id,
                step,
            } => MaterialOutcome::Visit(Visit::Stage {
                tile,
                node: node_id,
                step,
                promote_output: false,
            }),
            Self::SetMaterialRackTab { tile, tab } => {
                workspace.focus_material(project, tile)?;
                workspace.set_material_tab(tab);
                MaterialOutcome::Message(format!("Material Rack → {}", tab.label()))
            }
            Self::ToggleMaterialStageMonitorPin { tile, node_id } => {
                workspace.focus_material(project, tile)?;
                MaterialOutcome::Message(workspace.toggle_material_monitor(project, node_id)?)
            }
            Self::SetMaterialEditScope { tile, scope } => {
                use crate::layout::MaterialEditScope::*;
                workspace.change_material_scope(project, tile, scope)?;
                workspace.focus_material(project, tile)?;
                MaterialOutcome::Message(
                    match scope {
                        SharedSource => "Scope → Shared source",
                        SharedSection(_) => "Scope → Shared section",
                        ThisVisit(_) => "Scope → This visit",
                        PlacementLocal(_) => "Scope → Local steps",
                    }
                    .into(),
                )
            }
            Self::ToggleMaterialTrace { tile } => {
                workspace.focus_material(project, tile)?;
                MaterialOutcome::Message(
                    if workspace.toggle_material_trace() {
                        "Trace step ribbon shown"
                    } else {
                        "Trace step ribbon hidden"
                    }
                    .into(),
                )
            }
            Self::ForkMaterialNode { tile, node_id } => stage(StageEdit::Fork {
                tile,
                node: node_id,
            }),
            Self::ClearMaterialScopeOverride {
                tile,
                authored_node,
            } => stage(StageEdit::Inherit {
                tile,
                node: authored_node,
            }),
            Self::OpenMaterialAddStagePicker { tile, anchor_node } => {
                workspace.focus_material(project, tile)?;
                MaterialOutcome::Message(Picker::material_add_stage_picker(
                    project,
                    workspace,
                    overlays,
                    tile,
                    anchor_node,
                )?)
            }
            Self::OpenMaterialSideInputPicker {
                tile,
                target_node,
                side_index,
            } => {
                workspace.focus_material(project, tile)?;
                MaterialOutcome::Message(Picker::material_side_input_picker(
                    project,
                    workspace,
                    overlays,
                    tile,
                    target_node,
                    side_index,
                )?)
            }
            Self::OpenMaterialUsesPicker { node_id } => {
                MaterialOutcome::Message(Picker::material_uses_picker(project, overlays, node_id)?)
            }
            Self::BranchPatternNode {
                tile,
                node_id,
                preset,
            } => stage(StageEdit::Branch {
                tile,
                node: node_id,
                preset,
            }),
            Self::ToggleTransformBypass { node_id } => MaterialOutcome::ToggleBypass(node_id),
            Self::CycleTransformMode { node_id } => stage(StageEdit::Mode(node_id)),
            Self::ClearPattern { node_id } => stage(StageEdit::Clear(node_id)),
            Self::ClearPatternPitchRow { node_id, midi } => stage(StageEdit::ClearPitch {
                node: node_id,
                midi,
            }),
            Self::ActivatePatternComposePetal { index } => {
                workspace.bloom_action(BloomAction::Petal(index)).into()
            }
            Self::TogglePatternGhosts => MaterialOutcome::Message(
                if workspace.toggle_ghosts() {
                    "Sibling Ghost Notes: ON"
                } else {
                    "Sibling Ghost Notes: OFF"
                }
                .into(),
            ),
            Self::ApplyPatternTonnetz { op } => {
                workspace.bloom_action(BloomAction::Triad(op)).into()
            }
            Self::SelectPatternTupletOption { divisor } => workspace
                .bloom_action(divisor.map_or(BloomAction::CancelTuplet, BloomAction::Split))
                .into(),
            Self::TogglePhraseBloom { tile } => {
                if !overlays.is_empty() {
                    return Ok(MaterialOutcome::Dismiss);
                }
                if let Some(tile) = tile {
                    workspace.focus_material(project, tile)?;
                }
                MaterialOutcome::Message(workspace.toggle_phrase_bloom(project))
            }
        })
    }
}
