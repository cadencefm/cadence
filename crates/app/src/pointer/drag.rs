use super::*;

/// Drag commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum DragOp {
    MoveArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_start_step: u32,
    },
    ResizeArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_length_steps: u32,
    },
    MoveArrangePlacementsGroup {
        items: Vec<(Id, usize, u32)>,
        delta_lane: isize,
        delta_steps: i64,
    },
    MovePatternMultiNotes {
        delta_step: isize,
        delta_midi: i16,
    },
    PaintPatternNote {
        step: usize,
        midi: u8,
        gate: f32,
    },
    MovePatternNote {
        from: PatternNoteSource,
        to_step: usize,
        to_midi: u8,
    },
    SetPatternNoteGate {
        step: usize,
        voice: usize,
        gate: f32,
    },
    SetPatternNoteVelocity {
        step: usize,
        voice: usize,
        velocity: f32,
    },
    SetValuePoint {
        index: usize,
        value: f32,
    },
    NudgeControlRow {
        row: usize,
        delta: i8,
    },
    SetParamNormalized {
        address: ParamRef,
        norm: f32,
    },
    SetParamPairNormalized {
        a: (ParamRef, f32),
        b: (ParamRef, f32),
    },
    SetRackFader {
        rack: RackRef,
        norm: f32,
    },
    SetRackPan {
        rack: RackRef,
        norm: f32,
    },
    SetSampleCrop {
        start: Option<usize>,
        end: Option<usize>,
    },
    SetSampleLoop {
        start: Option<usize>,
        end: Option<usize>,
    },
    MoveSampleSlice {
        index: usize,
        frame: usize,
    },
    NudgeSampleToolbar {
        field_idx: usize,
        delta: i8,
    },
    SetMacroValue {
        index: u8,
        value: f32,
    },
    ScrubRadialPetal {
        index: usize,
        norm: f32,
    },
    SetPlacementOffset {
        placement_id: Id,
        offset_steps: i32,
    },
}

impl DragOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::MoveArrangePlacement {
                lane_id,
                placement_id,
                new_start_step,
            } => {
                let block = app.block(placement_id).context("Placement missing")?;
                let key = app
                    .input
                    .drag
                    .key(CoalesceKey::PlacementShape(placement_id));
                app.set_placement_span_with_lane_and_key(
                    placement_id,
                    Some(lane_id),
                    i64::from(new_start_step),
                    i64::from(block.length_steps()),
                    true,
                    false,
                    key,
                    true,
                )
            }
            Self::ResizeArrangePlacement {
                lane_id,
                placement_id,
                new_length_steps,
            } => {
                let block = app.block(placement_id).context("Placement missing")?;
                let min_len = block
                    .as_play()
                    .and_then(|p| p.exceptions.iter().map(|e| e.step.saturating_add(1)).max())
                    .unwrap_or(4)
                    .max(4);
                let length = new_length_steps.max(min_len);
                let key = app
                    .input
                    .drag
                    .key(CoalesceKey::PlacementShape(placement_id));
                app.set_placement_span_with_lane_and_key(
                    placement_id,
                    Some(lane_id),
                    i64::from(block.start_step()),
                    i64::from(length),
                    false,
                    false,
                    key,
                    true,
                )
            }
            Self::MoveArrangePlacementsGroup {
                items,
                delta_lane,
                delta_steps,
            } => {
                let key = app.input.drag.group_key();
                app.move_or_duplicate_arrange_group(
                    &items,
                    delta_lane,
                    delta_steps,
                    false,
                    Some(key),
                )
            }
            Self::MovePatternMultiNotes {
                delta_step,
                delta_midi,
            } => {
                app.lock_pattern_pitch_viewport_for_edit(None);
                let key = app.input.drag.group_key();
                app.move_or_duplicate_selected_pattern_notes(
                    delta_step,
                    delta_midi,
                    false,
                    Some(key),
                )
            }
            Self::PaintPatternNote { step, midi, gate } => {
                app.lock_pattern_pitch_viewport_for_edit(Some(midi));
                let node = app.selected_node().unwrap_or(0);
                let max_step = app.current_length().saturating_sub(1);
                let key = app.input.drag.key(CoalesceKey::NodeStep {
                    node,
                    scope: app.workspace.pattern_scope(),
                    step: step.min(max_step),
                });
                app.paint_step_note_with_gate_and_key(step, midi, gate, key)
            }
            Self::MovePatternNote {
                from,
                to_step,
                to_midi,
            } => {
                app.lock_pattern_pitch_viewport_for_edit(Some(to_midi));
                let node = app.selected_node().unwrap_or(0);
                let key = app.input.drag.key(CoalesceKey::NodeStep {
                    node,
                    scope: app.workspace.pattern_scope(),
                    step: to_step,
                });
                app.move_or_duplicate_step_note(from, to_step, to_midi, false, Some(key))
            }
            Self::SetPatternNoteGate { step, voice, gate } => Self::adjust_voice(
                app,
                step,
                voice,
                crate::editing::VoiceAdjustment::Gate(gate),
            ),
            Self::SetPatternNoteVelocity {
                step,
                voice,
                velocity,
            } => Self::adjust_voice(
                app,
                step,
                voice,
                crate::editing::VoiceAdjustment::Velocity(velocity),
            ),
            Self::SetValuePoint { index, value } => Self::set_value_point(app, index, value),
            Self::NudgeControlRow { row, delta } => {
                app.select_control(row);
                app.nudge_control(delta, false, app.input.drag.is_active())
            }
            Self::SetParamNormalized { address, norm } => {
                app.pointer_set_param_normalized(address, norm)
            }
            Self::SetParamPairNormalized { a, b } => Self::set_param_pair_normalized(app, a, b),
            Self::SetRackFader { rack, norm } => {
                if app.out_strip(rack).is_some() {
                    app.set_selected_rack(rack);
                    app.clamp_mixer_slot();
                }
                app.pointer_set_param_normalized(
                    ParamRef::Out {
                        rack,
                        param: OutParam::Gain,
                    },
                    norm,
                )
            }
            Self::SetRackPan { rack, norm } => {
                if app.out_strip(rack).is_some() {
                    app.set_selected_rack(rack);
                    app.clamp_mixer_slot();
                }
                app.pointer_set_param_normalized(
                    ParamRef::Out {
                        rack,
                        param: OutParam::Pan,
                    },
                    norm,
                )
            }
            Self::SetSampleCrop { start, end } => Self::set_sample_crop(app, start, end),
            Self::SetSampleLoop { start, end } => Self::set_sample_loop(app, start, end),
            Self::MoveSampleSlice { index, frame } => Self::move_sample_slice(app, index, frame),
            Self::NudgeSampleToolbar { field_idx, delta } => {
                if let Some(&field) = SampleToolbarField::ALL.get(field_idx) {
                    app.workspace.sample_mut().toolbar_field = field;
                    return app.nudge_sample_deck(delta, false, app.input.drag.is_active());
                }
                Ok(Outcome::default())
            }
            Self::SetMacroValue { index, value } => {
                app.workspace.view_mut().macro_cursor =
                    usize::from(index).min(MAX_PROJECT_MACROS - 1);
                let target = ParamRef::Macro { index };
                let key = app.input.drag.param_key(target);
                app.set_macro_normalized_with_key(index, value, Some(key))
            }
            Self::ScrubRadialPetal { index, norm } => {
                let kind = app
                    .radial()
                    .and_then(crate::radial::RadialMenuState::active_ring)
                    .and_then(|r| r.petals.get(index))
                    .map(|p| p.kind.clone());
                let key = match kind {
                    Some(crate::radial::RadialPetalKind::Sculpt { address, .. }) => {
                        app.input.drag.param_key(address)
                    }
                    Some(crate::radial::RadialPetalKind::NoteSculpt {
                        node_id,
                        step,
                        field,
                    }) => app.input.drag.key(CoalesceKey::NoteSculpt {
                        node: node_id,
                        scope: app.workspace.pattern_scope(),
                        step,
                        field,
                    }),
                    _ => app.input.drag.group_key(),
                };
                app.scrub_radial_petal_norm(index, norm, key)
            }
            Self::SetPlacementOffset {
                placement_id,
                offset_steps,
            } => {
                let key = app
                    .input
                    .drag
                    .key(CoalesceKey::PlacementOffset(placement_id));
                app.set_score_offset(placement_id, offset_steps, Some((key, true)))
            }
        }
    }
    fn adjust_voice(
        app: &mut App,
        step: usize,
        voice: usize,
        adjustment: crate::editing::VoiceAdjustment,
    ) -> Result<Outcome> {
        let Some(node) = app.selected_node() else {
            return Ok(Outcome::default());
        };
        let key = app.input.drag.key(CoalesceKey::NodeStep {
            node,
            scope: app.workspace.pattern_scope(),
            step,
        });
        app.adjust_pattern_voices(step, voice, adjustment, key)
    }

    fn set_value_point(app: &mut App, index: usize, value: f32) -> Result<Outcome> {
        let Some(node_id) = app.selected_node() else {
            ensure!(value.is_finite(), "Value must be finite");
            return Ok(Outcome::default());
        };
        let period = app
            .node(node_id)
            .and_then(|n| match &n.body {
                NodeBody::Values { period, .. } => Some(*period as usize),
                _ => None,
            })
            .unwrap_or(1);
        let step = index.min(period.saturating_sub(1));
        let key = app.input.drag.key(CoalesceKey::NodeValue {
            node: node_id,
            step,
        });
        app.set_value_point_with_key(index, value, key)
    }

    fn set_param_pair_normalized(
        app: &mut App,
        a: (ParamRef, f32),
        b: (ParamRef, f32),
    ) -> Result<Outcome> {
        let key = app.input.drag.pair_key(a.0, b.0);
        app.set_param_pair_normalized_with_key(a, b, key)
    }

    fn set_sample_crop(app: &mut App, start: Option<usize>, end: Option<usize>) -> Result<Outcome> {
        let (inst, zone, module) = app
            .focused_sample_target()
            .or_else(|| app.resolve_sample_deck_target())
            .context("No active Sampler target")?;
        let snap_zero = !app.input.drag.is_active();
        let key = app.input.drag.key(CoalesceKey::SampleRegion {
            rack: inst,
            zone,
            module,
        });
        app.set_sample_crop_bounds(
            inst,
            zone,
            module,
            start,
            end,
            snap_zero,
            false,
            Some((key, true)),
        )
    }

    fn set_sample_loop(app: &mut App, start: Option<usize>, end: Option<usize>) -> Result<Outcome> {
        let (inst, zone, module) = app
            .focused_sample_target()
            .or_else(|| app.resolve_sample_deck_target())
            .context("No active Sampler target")?;
        let snap_zero = !app.input.drag.is_active();
        let key = app.input.drag.key(CoalesceKey::SampleRegion {
            rack: inst,
            zone,
            module,
        });
        app.set_sample_loop_bounds(
            inst,
            zone,
            module,
            start,
            end,
            snap_zero,
            false,
            Some((key, true)),
        )
    }

    fn move_sample_slice(app: &mut App, index: usize, frame: usize) -> Result<Outcome> {
        let (inst, zone, module) = app
            .focused_sample_target()
            .or_else(|| app.resolve_sample_deck_target())
            .context("No active Sampler target")?;
        let snap_zero = !app.input.drag.is_active();
        let key = app.input.drag.key(CoalesceKey::SampleSliceMove {
            rack: inst,
            zone,
            module,
            index,
        });
        app.move_sample_slice_to_frame(
            inst,
            zone,
            module,
            index,
            frame,
            snap_zero,
            false,
            Some((key, true)),
        )
    }
}
