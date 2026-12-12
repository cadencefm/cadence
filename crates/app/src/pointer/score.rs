use super::*;

/// Score commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum ScoreOp {
    SeekArrangeStep {
        step: u32,
    },
    SelectArrangeSection {
        instance_id: Id,
    },
    OpenArrangeSection {
        instance_id: Id,
    },
    SelectFormSection {
        section_id: Id,
    },
    QuickAddSection,
    ToggleScoreCompare,
    SetScoreInlineFocus(crate::layout::ScoreInlineFocus),
    CyclePlacementPhase {
        placement_id: Id,
    },
    TogglePlacementOwn {
        placement_id: Id,
    },
    OpenPlacementReplacePicker {
        placement_id: Id,
    },
    OpenPlacementLocalSteps {
        placement_id: Id,
    },
    OpenLaneRack {
        lane_id: Id,
    },
    OpenLaneReplaceRack {
        lane_id: Id,
    },
    LoopSection {
        section_id: Id,
    },
    DuplicateSection {
        section_id: Id,
    },
    EditSection {
        section_id: Id,
    },
    NudgeLaneTranspose {
        lane_id: Id,
        delta: i8,
    },
    SelectArrangeLane {
        lane_id: Id,
    },
    OpenArrangeLane {
        lane_id: Id,
    },
    ToggleLaneMute {
        lane_id: Id,
    },
    ToggleLaneSolo {
        lane_id: Id,
    },
    CreateAndPlacePatternAt {
        lane_id: Id,
        step: u32,
    },
    QuickAddLane,
    SelectArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    OpenArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    DuplicateArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_start_step: u32,
    },
    MarqueeSelectArrange {
        start_row: usize,
        end_row: usize,
        start_step: u32,
        end_step: u32,
    },
    ExtendArrangeSelection {
        lane_id: Id,
        start_step: u32,
        end_step: u32,
    },
    DuplicateArrangePlacementsGroup {
        items: Vec<(Id, usize, u32)>,
        delta_lane: isize,
        delta_steps: i64,
    },
    SelectOrbitPlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
        open: bool,
    },
    OpenOrbitLens {
        instance_id: Option<Id>,
    },
}

impl ScoreOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::SeekArrangeStep { step } => {
                let max_step = app.doc.project().arrangement_steps().saturating_sub(1) as u32;
                let clamped = step.min(max_step);
                app.set_arrange_click_target(None, clamped);
                app.set_arrange_cursor(None, clamped);
                app.cue_song(clamped as usize, app.session.performance().playing)
            }
            Self::SelectArrangeSection { instance_id } => {
                if let Some((start_step, name)) = app
                    .doc
                    .project()
                    .instances
                    .iter()
                    .find(|inst| inst.id == instance_id)
                    .map(|inst| {
                        let name = app
                            .doc
                            .project()
                            .section(inst.section)
                            .map_or_else(|| "Section".to_string(), |s| s.name.clone());
                        (inst.start_step, name)
                    })
                {
                    app.set_arrange_cursor(None, start_step);
                    app.open_section_detail(instance_id, false);
                    let bar = app
                        .doc
                        .project()
                        .bar_map()
                        .bar_at_step(u64::from(start_step))
                        .bar
                        + 1;
                    app.status = format!("Section '{name}' · bar {bar}");
                }
                Ok(Outcome::default())
            }
            Self::OpenArrangeSection { instance_id } => {
                app.open_section_detail(instance_id, true);
                Ok(Outcome::default())
            }
            Self::SelectFormSection { section_id } => {
                let instances: Vec<(Id, u32, u32, String)> = app
                    .doc
                    .project()
                    .form()
                    .into_iter()
                    .filter(|(_, s)| s.id == section_id)
                    .map(|(inst, s)| (inst.id, inst.start_step, s.length_steps, s.name.clone()))
                    .collect();
                if !instances.is_empty() {
                    let cur_step = app.workspace.arrange().step;
                    let cur_idx = instances
                        .iter()
                        .position(|(_, start, len, _)| (*start..*start + *len).contains(&cur_step));
                    let next_idx = match cur_idx {
                        Some(idx) if instances.len() > 1 => (idx + 1) % instances.len(),
                        Some(idx) => idx,
                        None => 0,
                    };
                    let (inst_id, start_step, _, name) = &instances[next_idx];
                    app.set_arrange_cursor(None, *start_step);
                    app.open_section_detail(*inst_id, false);
                    let bar = app
                        .doc
                        .project()
                        .bar_map()
                        .bar_at_step(u64::from(*start_step))
                        .bar
                        + 1;
                    if instances.len() > 1 {
                        app.status = format!(
                            "Section '{name}' pass {}/{} · bar {bar}",
                            next_idx + 1,
                            instances.len()
                        );
                    } else {
                        app.status = format!("Section '{name}' · bar {bar}");
                    }
                }
                Ok(Outcome::default())
            }
            Self::QuickAddSection => {
                let project = app.doc.project();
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
                            .bar_at_step(u64::from(app.workspace.arrange().step));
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
                let out = app.apply_create_section(name, start_step, default_len)?;
                app.set_arrange_cursor(None, start_step);
                app.workspace.reveal_form();
                Ok(out)
            }
            Self::ToggleScoreCompare => {
                let s = app.workspace.score_state_mut();
                s.compare_transform = !s.compare_transform;
                let on = s.compare_transform;
                app.status = if on {
                    "Score Compare ON (input vs output)".into()
                } else {
                    "Score Compare OFF".into()
                };
                Ok(Outcome::default())
            }
            Self::SetScoreInlineFocus(focus) => {
                app.workspace.score_state_mut().inline_focus = focus;
                Ok(Outcome::default())
            }
            Self::CyclePlacementPhase { placement_id } => app.nudge_score_control(
                crate::ScoreControl::PlacementPhase(placement_id),
                1,
                false,
                false,
            ),
            Self::TogglePlacementOwn { placement_id } => app.nudge_score_control(
                crate::ScoreControl::PlacementScope(placement_id),
                1,
                false,
                false,
            ),
            Self::OpenPlacementReplacePicker { placement_id } => {
                app.open_replace(placement_id, crate::verbs::Replace::Node)
            }
            Self::OpenPlacementLocalSteps { placement_id } => {
                app.apply_open_local_scope(Some(placement_id))
            }
            Self::OpenLaneRack { lane_id } => {
                app.open_lane(lane_id)?;
                Ok(Outcome::default())
            }
            Self::OpenLaneReplaceRack { lane_id } => app.open_replace_lane_rack(lane_id),
            Self::LoopSection { section_id } => app.apply_loop_section(section_id),
            Self::DuplicateSection { section_id } => app.nudge_score_control(
                crate::ScoreControl::SectionRepeat(section_id),
                1,
                false,
                false,
            ),
            Self::EditSection { section_id } => {
                app.begin_workflow(WorkflowKind::EditSection(section_id))
            }
            Self::NudgeLaneTranspose { lane_id, delta } => {
                let addr = ParamRef::Lane {
                    lane: lane_id,
                    slot: cadence_core::params::VoiceSlotParam::Transpose,
                };
                app.nudge_param(addr, delta, false, app.input.drag.is_active())
            }
            Self::SelectArrangeLane { lane_id } => {
                if app.lane(lane_id).is_some() {
                    app.seed_cursor_from_playhead_for_deck(DeckKind::Arrange);
                    app.set_arrange_click_target(Some(lane_id), app.workspace.arrange().step);
                    app.workspace.select_lane(Some(lane_id));
                    app.select_at_cursor();
                }
                Ok(Outcome::default())
            }
            Self::OpenArrangeLane { lane_id } => {
                app.open_lane(lane_id)?;
                Ok(Outcome::default())
            }
            Self::ToggleLaneMute { lane_id } => {
                app.set_lane_muted(lane_id, !app.effective_lane_muted(lane_id))
            }
            Self::ToggleLaneSolo { lane_id } => {
                app.set_lane_solo(lane_id, !app.effective_lane_solo(lane_id))
            }
            Self::CreateAndPlacePatternAt { lane_id, step } => {
                app.create_and_place_pattern_on_lane(lane_id, step)
            }
            Self::QuickAddLane => app.quick_add_lane(),
            Self::SelectArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                app.set_arrange_click_target(Some(lane_id), start_step);
                app.select_arrange_placement(lane_id, placement_id, start_step);
                Ok(Outcome::default())
            }
            Self::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                app.select_arrange_placement(lane_id, placement_id, start_step);
                app.open_score_material(lane_id, start_step)?;
                Ok(Outcome::default())
            }
            Self::DuplicateArrangePlacement {
                lane_id,
                placement_id,
                new_start_step,
            } => app.duplicate_placement_to(placement_id, Some(lane_id), Some(new_start_step)),
            Self::MarqueeSelectArrange {
                start_row,
                end_row,
                start_step,
                end_step,
            } => {
                app.suspend_follow();
                app.select_arrange_box(start_row, end_row, start_step, end_step);
                Ok(Outcome::default())
            }
            Self::ExtendArrangeSelection {
                lane_id,
                start_step,
                end_step,
            } => {
                app.suspend_follow();
                app.extend_arrange_selection(lane_id, start_step, end_step);
                Ok(Outcome::default())
            }
            Self::DuplicateArrangePlacementsGroup {
                items,
                delta_lane,
                delta_steps,
            } => app.move_or_duplicate_arrange_group(&items, delta_lane, delta_steps, true, None),
            Self::SelectOrbitPlacement {
                lane_id,
                placement_id,
                start_step,
                open,
            } => {
                app.workspace.select_lane(Some(lane_id));
                app.workspace.select_placement(Some(placement_id));
                app.set_arrange_cursor(Some(lane_id), start_step);
                app.workspace.score_state_mut().inline_focus =
                    crate::layout::ScoreInlineFocus::Placement(placement_id);
                if let Some(block) = app.block(placement_id) {
                    if let Some(play) = block.as_play() {
                        let node_id = play.node;
                        app.workspace.select_node(Some(node_id));
                        if open {
                            app.open_placement(placement_id)?;
                        } else {
                            app.sync_view();
                        }
                    } else {
                        app.sync_view();
                    }
                }
                Ok(Outcome::default())
            }
            Self::OpenOrbitLens { instance_id } => {
                let target_inst = instance_id.or_else(|| app.active_orbit_instance_id());
                if let Some(inst) = target_inst {
                    app.open_section_detail(inst, true);
                } else {
                    app.show_detail(Detail::Orbit(None));
                }
                Ok(Outcome::default())
            }
        }
    }
}
