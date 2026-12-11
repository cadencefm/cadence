//! Pointer drag promotion and continuous 1D/2D/timeline/waveform/patchbay drag stepping.
use super::*;

impl PointerController {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_left_down(
        &mut self,
        x: f32,
        y: f32,
        mods: PointerMods,
        hover_changed: bool,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        // Cancel any lingering drag session before starting a fresh press.
        self.cancel_active_drag(app);

        let Some(entry) = hits.hit_test(x, y).copied() else {
            return self.idle_result(frame, hover_changed);
        };

        let mut outcome = Outcome::default();
        let mut redraw = hover_changed;

        // Focus the clicked deck before dispatching any deck-local controls.
        if !matches!(
            entry.target,
            HitTarget::Overlay(_) | HitTarget::Radial(_) | HitTarget::Chrome(_)
        ) {
            if let Some(tile) = resolve_tile_at(x, y, entry.target, frame, hits) {
                if tile != frame.focused {
                    apply_op(app, PointerOp::FocusTile(tile), &mut outcome, &mut redraw);
                }
            }
        }

        let press_tile = resolve_tile_at(x, y, entry.target, frame, hits);
        let draggable = match entry.target {
            HitTarget::Pattern(PatternHit::PianoRollBody) => {
                find_pattern_view_for_tile(frame, press_tile)
                    .is_some_and(pattern_view_can_edit_notes)
            }
            _ => is_target_draggable_for_tile(entry.target, press_tile, frame),
        } || (mods.shift && is_marquee_selectable_target(entry.target));
        self.active_drag = Some(ActiveDrag::Pending {
            target: entry.target,
            bounds: entry.bounds,
            shape: entry.shape,
            clip: entry.clip,
            origin: [x, y],
            press_mods: mods,
            draggable,
        });

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }

    pub(super) fn handle_drag_move(
        &mut self,
        x: f32,
        y: f32,
        mods: PointerMods,
        app: &mut App,
        frame: &FrameView,
        hits: &HitMap,
    ) -> PointerResult {
        let mut outcome = Outcome::default();
        let mut redraw = false;

        // Promote a pending draggable press once travel exceeds `DRAG_START_SLOP_PX`.
        if let Some(ActiveDrag::Pending {
            target,
            bounds,
            shape,
            clip,
            origin,
            press_mods,
            draggable,
        }) = self.active_drag
        {
            if !draggable {
                return self.idle_result(frame, false);
            }
            let dist = (x - origin[0]).hypot(y - origin[1]);
            if dist < DRAG_START_SLOP_PX {
                return self.idle_result(frame, false);
            }
            // Select the row/entity before starting a stepped or continuous control drag.
            if let HitTarget::Rack(RackHit::ControlRow(row))
            | HitTarget::Effect(EffectHit::ControlRow(row))
            | HitTarget::Object(ObjectHit::ControlRow(row)) = target
            {
                apply_op(
                    app,
                    PointerOp::SelectControlRow(row),
                    &mut outcome,
                    &mut redraw,
                );
            }
            let effective_press_mods = PointerMods {
                alt: press_mods.alt || mods.alt,
                ..press_mods
            };
            if let Some(promoted) = promote_drag(
                target,
                bounds,
                shape,
                clip,
                origin,
                [x, y],
                effective_press_mods,
                app,
                frame,
                hits,
            ) {
                self.last_click = None;
                if promoted.uses_undo_drag_session() {
                    app.begin_pointer_drag();
                }
                self.drag_highlight_target = (!matches!(
                    promoted,
                    ActiveDrag::MarqueeSelect { .. }
                        | ActiveDrag::PatchCable { .. }
                        | ActiveDrag::ArrangeRulerScrub { .. }
                        | ActiveDrag::PatternRulerScrub { .. }
                        | ActiveDrag::SampleCursorScrub { .. }
                        | ActiveDrag::PatternValueCanvas { .. }
                        | ActiveDrag::ArrangeMultiPlacement { .. }
                        | ActiveDrag::PatternMultiNote { .. }
                        | ActiveDrag::PatternPaintNote { .. }
                        | ActiveDrag::TileHeaderDock { .. }
                ))
                .then_some(target);
                self.active_drag = Some(promoted);
                redraw = true;
            } else {
                // Target could not resolve a valid drag (e.g. non-parameter control row).
                return self.idle_result(frame, false);
            }
        }

        if let Some(drag) = self.active_drag.as_mut() {
            step_active_drag(
                drag,
                [x, y],
                mods,
                app,
                frame,
                hits,
                &mut outcome,
                &mut redraw,
            );
        }

        PointerResult {
            outcome,
            redraw,
            cursor: self.current_cursor(frame),
            radial: None,
            hovered: self.hovered.map(|h| h.target),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn promote_drag(
    target: HitTarget,
    bounds: Rect,
    shape: HitShape,
    clip: Rect,
    origin: [f32; 2],
    current: [f32; 2],
    press_mods: PointerMods,
    app: &App,
    frame: &FrameView,
    hits: &HitMap,
) -> Option<ActiveDrag> {
    if press_mods.shift && is_marquee_selectable_target(target) {
        return promote_marquee_drag(target, bounds, origin, current, frame, hits);
    }
    let tile = resolve_tile_at(origin[0], origin[1], target, frame, hits);
    let plot_span_x = if clip.w > 1.0 && clip.w < 1200.0 {
        clip.w.max(60.0)
    } else {
        HANDLE_2D_X_SENSITIVITY_PX
    };
    let plot_span_y = if clip.h > 1.0 && clip.h < 900.0 {
        clip.h.max(60.0)
    } else {
        HANDLE_2D_Y_SENSITIVITY_PX
    };

    match target {
        HitTarget::Chrome(ChromeHit::SplitGutter { split_id, axis }) => {
            let (resolved_axis, split_bounds) =
                crate::layout::split_bounds_in_viewport(frame, hits.viewport(), split_id)
                    .unwrap_or((axis, bounds));
            Some(ActiveDrag::SplitGutter {
                split_id,
                axis: resolved_axis,
                split_bounds,
                last_ratio: f32::NAN,
            })
        }
        HitTarget::Chrome(ChromeHit::TileHeader(src)) => {
            let drop_target = resolve_tile_drop_target(src, current, hits);
            Some(ActiveDrag::TileHeaderDock {
                src,
                current_pos: current,
                drop_target,
            })
        }
        HitTarget::Mixer(MixerHit::Fader(rack)) => {
            let norm = app
                .read_param_normalized(ParamAddress::Out {
                    rack,
                    param: OutParam::Gain,
                })
                .unwrap_or(CHANNEL_GAIN_UNITY_NORM);
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Fader(rack),
                axis: DragAxis::Vertical,
                span_px: bounds.h.clamp(100.0, 240.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Mixer(MixerHit::Pan(rack)) => {
            let norm = app
                .read_param_normalized(ParamAddress::Out {
                    rack,
                    param: OutParam::Pan,
                })
                .unwrap_or(0.5);
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Pan(rack),
                axis: DragAxis::Horizontal,
                span_px: bounds.w.clamp(80.0, 180.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Mixer(MixerHit::DetailRow {
            rack,
            slot: MixerSlot::Send(send_idx),
        }) => {
            let (addr, norm) = resolve_mixer_send_param_for_tile(rack, send_idx, tile, app, frame)?;
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Param(addr),
                axis: DragAxis::Horizontal,
                span_px: bounds.w.clamp(100.0, 240.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Macros(MacroHit::AssignHandle(index)) => Some(ActiveDrag::MacroAssign {
            macro_index: index,
            origin: bounds.center(),
            current,
            drop_target: resolve_macro_assign_drop_target(current[0], current[1], app, frame, hits),
        }),
        HitTarget::Macros(MacroHit::Dial(index)) => {
            if press_mods.alt {
                return Some(ActiveDrag::MacroAssign {
                    macro_index: index,
                    origin: bounds.center(),
                    current,
                    drop_target: resolve_macro_assign_drop_target(
                        current[0], current[1], app, frame, hits,
                    ),
                });
            }
            let norm = app
                .read_param_normalized(ParamAddress::Macro { index })
                .or_else(|| {
                    find_macros_view_for_tile(frame, tile)
                        .and_then(|m| m.slots.iter().find(|s| s.index == index))
                        .map(|s| s.value)
                })
                .unwrap_or(0.0);
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Macro(index),
                axis: DragAxis::Dial,
                span_px: FADER_VERTICAL_SENSITIVITY_PX,
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Rack(RackHit::ControlRow(row))
        | HitTarget::Effect(EffectHit::ControlRow(row))
        | HitTarget::Object(ObjectHit::ControlRow(row)) => {
            if let Some((kind, norm)) =
                resolve_control_drag_target_for_tile(target, tile, app, frame)
            {
                Some(ActiveDrag::Param1D {
                    kind,
                    axis: DragAxis::Dial,
                    span_px: FADER_VERTICAL_SENSITIVITY_PX,
                    last_pos: origin,
                    norm,
                })
            } else if find_control_view_for_tile(target, tile, frame)
                .is_some_and(|c| !c.is_chain_item && c.steppable)
            {
                Some(ActiveDrag::SteppedControl {
                    kind: SteppedControlKind::ControlRow(row),
                    last_pos: origin,
                    accum_px: 0.0,
                })
            } else {
                None
            }
        }
        HitTarget::Sample(SampleHit::ToolbarField(field_idx)) => Some(ActiveDrag::SteppedControl {
            kind: SteppedControlKind::SampleToolbar(field_idx),
            last_pos: origin,
            accum_px: 0.0,
        }),
        HitTarget::Object(ObjectHit::OrbitPhaseHandle {
            placement_id,
            cycle_steps,
            center_x_bits,
            center_y_bits,
        }) => Some(ActiveDrag::OrbitPhase {
            placement_id,
            cycle_steps: cycle_steps.max(1),
            center: [f32::from_bits(center_x_bits), f32::from_bits(center_y_bits)],
            last_sent: None,
        }),
        HitTarget::Radial(RadialHit::Petal(index)) => {
            let norm = match frame.overlay.as_ref() {
                Some(OverlayView::Radial(rad)) => match rad.petals.get(index).map(|p| &p.kind) {
                    Some(RadialPetalKindView::Sculpt {
                        base_norm,
                        disabled: false,
                        ..
                    }) => app.radial_petal_scrub_norm(index).unwrap_or(*base_norm),
                    _ => return None,
                },
                _ => return None,
            };
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::RadialPetal(index),
                axis: DragAxis::Horizontal,
                span_px: bounds.w.clamp(90.0, 240.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Effect(EffectHit::FilterCutoffHandle) => {
            let fx = find_effect_view_for_tile(frame, tile)?;
            let addr_x = ParamAddress::Effect {
                device: fx.id,
                param: EffectParam::Cutoff,
            };
            let addr_y = ParamAddress::Effect {
                device: fx.id,
                param: EffectParam::Resonance,
            };
            Some(ActiveDrag::Param2D {
                addr_x,
                addr_y,
                span_x_px: plot_span_x,
                span_y_px: plot_span_y,
                last_pos: origin,
                norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                norm_y: app.read_param_normalized(addr_y).unwrap_or(0.2),
            })
        }
        HitTarget::Effect(EffectHit::EqBandHandle(band)) => {
            let fx = find_effect_view_for_tile(frame, tile)?;
            match band {
                EqBandKind::Hpf => {
                    let addr = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Hpf,
                    };
                    let (lo, hi) = EffectParam::Hpf.range();
                    let ratio =
                        ((hi / lo).log10() / (20_000.0_f32 / 20.0).log10()).clamp(0.15, 1.0);
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Horizontal,
                        span_px: (plot_span_x * ratio).max(60.0),
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.0),
                    })
                }
                EqBandKind::Low => {
                    let addr = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Low,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Vertical,
                        span_px: plot_span_y,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.5),
                    })
                }
                EqBandKind::High => {
                    let addr = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::High,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Vertical,
                        span_px: plot_span_y,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.5),
                    })
                }
                EqBandKind::Mid => {
                    let addr_x = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::MidFreq,
                    };
                    let addr_y = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Mid,
                    };
                    let (lo, hi) = EffectParam::MidFreq.range();
                    let ratio =
                        ((hi / lo).log10() / (20_000.0_f32 / 20.0).log10()).clamp(0.15, 1.0);
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: (plot_span_x * ratio).max(60.0),
                        span_y_px: plot_span_y,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.5),
                    })
                }
            }
        }
        HitTarget::Effect(EffectHit::DynamicsThresholdHandle) => {
            let fx = find_effect_view_for_tile(frame, tile)?;
            match &fx.visual {
                EffectVisualView::Limiter { .. } => {
                    let addr_x = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::InputDrive,
                    };
                    let addr_y = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Ceiling,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: plot_span_x,
                        span_y_px: plot_span_y,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.25),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.9),
                    })
                }
                _ => {
                    let addr_x = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Threshold,
                    };
                    let addr_y = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Ratio,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: plot_span_x,
                        span_y_px: plot_span_y,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.4),
                    })
                }
            }
        }
        HitTarget::Effect(EffectHit::DriveHandle) => {
            let fx = find_effect_view_for_tile(frame, tile)?;
            let addr_x = ParamAddress::Effect {
                device: fx.id,
                param: EffectParam::Drive,
            };
            let addr_y = ParamAddress::Effect {
                device: fx.id,
                param: EffectParam::Tone,
            };
            Some(ActiveDrag::Param2D {
                addr_x,
                addr_y,
                span_x_px: plot_span_x,
                span_y_px: plot_span_y,
                last_pos: origin,
                norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                norm_y: app.read_param_normalized(addr_y).unwrap_or(0.5),
            })
        }
        HitTarget::Rack(RackHit::FilterHandle { module_id }) => {
            let inst = find_rack_view_for_tile(frame, tile)?;
            let rack_id = inst.rack_ref.id()?;
            let (zone, module) = resolve_rack_module_id(
                inst,
                module_id,
                ModuleKindTag::Filter,
                ModuleParam::Cutoff,
            )?;
            let addr_x = ParamAddress::Module {
                rack: rack_id,
                zone,
                module,
                param: ModuleParam::Cutoff,
            };
            let addr_y = ParamAddress::Module {
                rack: rack_id,
                zone,
                module,
                param: ModuleParam::Resonance,
            };
            Some(ActiveDrag::Param2D {
                addr_x,
                addr_y,
                span_x_px: plot_span_x,
                span_y_px: plot_span_y,
                last_pos: origin,
                norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                norm_y: app.read_param_normalized(addr_y).unwrap_or(0.2),
            })
        }
        HitTarget::Rack(RackHit::EnvPoint { module_id, stage }) => {
            let inst = find_rack_view_for_tile(frame, tile)?;
            let rack_id = inst.rack_ref.id()?;
            let (zone, module) =
                resolve_rack_module_id(inst, module_id, ModuleKindTag::Env, ModuleParam::Attack)?;
            match stage {
                0 | 1 => {
                    let addr = ParamAddress::Module {
                        rack: rack_id,
                        zone,
                        module,
                        param: ModuleParam::Attack,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Horizontal,
                        span_px: plot_span_x,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.1),
                    })
                }
                2 => {
                    let addr_x = ParamAddress::Module {
                        rack: rack_id,
                        zone,
                        module,
                        param: ModuleParam::Decay,
                    };
                    let addr_y = ParamAddress::Module {
                        rack: rack_id,
                        zone,
                        module,
                        param: ModuleParam::Sustain,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: plot_span_x,
                        span_y_px: plot_span_y,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.3),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.7),
                    })
                }
                3 => {
                    let addr_x = ParamAddress::Module {
                        rack: rack_id,
                        zone,
                        module,
                        param: ModuleParam::Release,
                    };
                    let addr_y = ParamAddress::Module {
                        rack: rack_id,
                        zone,
                        module,
                        param: ModuleParam::Sustain,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: plot_span_x,
                        span_y_px: plot_span_y,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.3),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.7),
                    })
                }
                _ => {
                    let addr = ParamAddress::Module {
                        rack: rack_id,
                        zone,
                        module,
                        param: ModuleParam::Release,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Horizontal,
                        span_px: plot_span_x,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.3),
                    })
                }
            }
        }
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id,
            is_output: true,
            ..
        }) => {
            let source_pos = shape.anchor_point();
            let snap_target = find_nearest_input_port(module_id, current, hits);
            Some(ActiveDrag::PatchCable {
                from_module: module_id,
                source_pos,
                current_pos: current,
                snap_target,
            })
        }
        HitTarget::Arrange(ArrangeHit::Ruler) => Some(ActiveDrag::ArrangeRulerScrub {
            bounds,
            last_step: None,
        }),
        HitTarget::Arrange(ArrangeHit::Placement {
            lane_id,
            placement_id,
            start_step,
            length_steps,
        }) => {
            let px_per_step = arrange_px_per_step(hits, bounds, length_steps, frame);
            if let Some(arr) = find_arrange_view(frame) {
                if arr.selected_placements.len() > 1
                    && arr.selected_placements.binary_search(&placement_id).is_ok()
                {
                    let project = app.project();
                    let mut items = Vec::with_capacity(arr.selected_placements.len());
                    for &pid in &arr.selected_placements {
                        if let Some(block) = app.block(pid) {
                            if let Some(lane_idx) =
                                project.lanes.iter().position(|l| l.id == block.lane)
                            {
                                items.push((pid, lane_idx, block.start_step().max(0) as u32));
                            }
                        }
                    }
                    if items.len() > 1 {
                        let origin_row_idx = arr
                            .lanes
                            .iter()
                            .position(|l| {
                                l.id == lane_id || l.placements.iter().any(|p| p.id == placement_id)
                            })
                            .unwrap_or(0);
                        let origin_primary_lane_idx = arr
                            .lanes
                            .get(origin_row_idx)
                            .and_then(|r| project.lanes.iter().position(|l| l.id == r.id))
                            .unwrap_or(0);
                        let origin_row_y = arr
                            .lanes
                            .get(origin_row_idx)
                            .and_then(|r| {
                                hits.find_target(HitTarget::Arrange(ArrangeHit::LaneTimelineRow {
                                    lane_id: r.id,
                                }))
                            })
                            .map(|e| e.bounds.y);
                        return Some(ActiveDrag::ArrangeMultiPlacement {
                            items,
                            origin_row_idx,
                            origin_primary_lane_idx,
                            origin_row_y,
                            cur_row_y: origin_row_y,
                            px_per_step,
                            last_pos: origin,
                            accum_steps: 0.0,
                            last_delta: (0, 0),
                            duplicate_on_drop: press_mods.alt,
                        });
                    }
                }
            }
            Some(ActiveDrag::ArrangePlacement {
                lane_id,
                placement_id,
                resize: false,
                duplicate_on_drop: press_mods.alt,
                origin_step: start_step,
                px_per_step,
                last_pos: origin,
                accum_steps: f64::from(start_step),
                last_sent: start_step,
            })
        }
        HitTarget::Arrange(ArrangeHit::PlacementResizeRight {
            lane_id,
            placement_id,
            start_step,
            length_steps,
        }) => Some(ActiveDrag::ArrangePlacement {
            lane_id,
            placement_id,
            resize: true,
            duplicate_on_drop: false,
            origin_step: start_step,
            px_per_step: arrange_px_per_step(hits, bounds, length_steps, frame),
            last_pos: origin,
            accum_steps: f64::from(length_steps),
            last_sent: length_steps,
        }),
        HitTarget::Rack(RackHit::ParamDial(address)) => {
            if address.is_discrete() {
                return None;
            }
            let norm = app.read_param_normalized(address).unwrap_or(0.5);
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Param(address),
                axis: DragAxis::Dial,
                span_px: FADER_VERTICAL_SENSITIVITY_PX,
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
            let address = ParamAddress::Node {
                node: node_id,
                param,
            };
            let norm = app.read_param_normalized(address).unwrap_or(0.5);
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Param(address),
                axis: DragAxis::Dial,
                span_px: FADER_VERTICAL_SENSITIVITY_PX,
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Pattern(PatternHit::PianoRollBody) => {
            let tile = resolve_tile_at(origin[0], origin[1], target, frame, hits);
            let pat = find_pattern_view_for_tile(frame, tile)?;
            if !pattern_view_can_edit_notes(pat) {
                return None;
            }
            let step = pattern_step_at_x(bounds, origin[0], pat);
            let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
            let midi = pattern_midi_at_y(bounds, origin[1], pat, v_zoom, pitch_scroll)?;
            let step_w = (bounds.w / pat.page_steps.max(1) as f32).max(2.0);
            Some(ActiveDrag::PatternPaintNote {
                step,
                midi,
                origin_x: origin[0],
                step_w,
                last_gate: f32::NAN,
            })
        }
        HitTarget::Pattern(PatternHit::StepRuler) => Some(ActiveDrag::PatternRulerScrub {
            bounds,
            last_step: None,
        }),
        HitTarget::Pattern(PatternHit::NoteBar { step, midi, .. }) => {
            let body_bounds = hits
                .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
                .map_or(bounds, |e| e.bounds);
            let pat_opt = find_pattern_view_for_tile(frame, tile);
            let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
            let step_w = pat_opt.map_or(bounds.w.max(4.0), |p| {
                (body_bounds.w / p.page_steps.max(1) as f32).max(2.0)
            });
            let row_h = pat_opt
                .and_then(|p| {
                    crate::decks::pattern::PianoRollPitchLayout::from_view(
                        body_bounds,
                        p,
                        v_zoom,
                        pitch_scroll,
                    )
                })
                .map_or(bounds.h.max(8.0), |l| l.row_h);
            if let Some(pat) = pat_opt.filter(|p| {
                p.selected_notes.len() > 1 && p.selected_notes.binary_search(&(step, midi)).is_ok()
            }) {
                let grab_step = pattern_unclamped_step_at_x(body_bounds, origin[0], pat);
                let min_s = pat
                    .selected_notes
                    .iter()
                    .map(|&(s, _)| s)
                    .min()
                    .unwrap_or(step);
                let max_s = pat
                    .selected_notes
                    .iter()
                    .map(|&(s, _)| s)
                    .max()
                    .unwrap_or(step);
                let min_m = pat
                    .selected_notes
                    .iter()
                    .map(|&(_, m)| m)
                    .min()
                    .unwrap_or(midi);
                let max_m = pat
                    .selected_notes
                    .iter()
                    .map(|&(_, m)| m)
                    .max()
                    .unwrap_or(midi);
                return Some(ActiveDrag::PatternMultiNote {
                    selected_notes: pat.selected_notes.clone(),
                    origin_step: grab_step,
                    origin_midi: midi,
                    bounds_step: (min_s, max_s),
                    bounds_midi: (min_m, max_m),
                    period: pat.period.max(1),
                    applied_delta: (0, 0),
                    step_w,
                    row_h,
                    duplicate_on_drop: press_mods.alt,
                    body_bounds,
                });
            }
            Some(ActiveDrag::PatternNote {
                cur_step: step,
                cur_midi: midi,
                origin_step: step,
                origin_midi: midi,
                step_w,
                row_h,
                duplicate_on_drop: press_mods.alt,
                body_bounds,
            })
        }
        HitTarget::Pattern(PatternHit::NoteResizeRight { step, voice, .. }) => {
            let start_gate = find_pattern_view(frame)
                .and_then(|p| match &p.content {
                    PatternContentView::Notes { steps, .. } => steps
                        .iter()
                        .find(|s| s.step_index == step)
                        .and_then(|s| s.voices.get(voice).map(|v| v.gate).or(Some(s.gate))),
                    _ => None,
                })
                .unwrap_or(0.8);
            Some(ActiveDrag::PatternNoteGate {
                step,
                voice,
                px_per_step: pattern_px_per_step(hits, frame),
                last_pos: origin,
                raw_gate: start_gate,
                last_emitted_gate: start_gate,
            })
        }
        HitTarget::Pattern(PatternHit::VelocityStem { step, voice }) => {
            let start_vel = find_pattern_view(frame)
                .and_then(|p| match &p.content {
                    PatternContentView::Notes { steps, .. } => steps
                        .iter()
                        .find(|s| s.step_index == step)
                        .and_then(|s| s.voices.get(voice).map(|v| v.velocity).or(Some(s.velocity))),
                    _ => None,
                })
                .unwrap_or(0.8);
            Some(ActiveDrag::PatternVelocity {
                step,
                voice,
                span_px: bounds.h.max(96.0),
                last_pos: origin,
                velocity: start_vel,
            })
        }
        HitTarget::Pattern(PatternHit::ValuePoint { index }) => {
            let pat = find_pattern_view(frame)?;
            let PatternContentView::Values {
                unit,
                range,
                points,
                cursor_value,
                ..
            } = &pat.content
            else {
                return None;
            };
            let start_val = points
                .iter()
                .find(|(rel, _)| (pat.page_start as f64 + *rel).round() as usize == index)
                .map_or(*cursor_value, |(_, v)| *v);
            let canvas_h = hits
                .find_target(HitTarget::Pattern(PatternHit::ValueCanvas))
                .map_or(140.0, |e| e.bounds.h.max(100.0));
            Some(ActiveDrag::PatternValuePoint {
                index,
                unit: *unit,
                range: *range,
                span_px: canvas_h,
                last_pos: origin,
                value: start_val,
            })
        }
        HitTarget::Pattern(PatternHit::ValueCanvas) => Some(ActiveDrag::PatternValueCanvas {
            bounds,
            last_painted: None,
        }),
        HitTarget::Sample(SampleHit::WaveformCanvas) => Some(ActiveDrag::SampleCursorScrub {
            bounds,
            full_range: false,
            last_frame: None,
        }),
        HitTarget::Sample(SampleHit::MinimapCanvas) => Some(ActiveDrag::SampleCursorScrub {
            bounds,
            full_range: true,
            last_frame: None,
        }),
        HitTarget::Sample(
            kind_hit @ (SampleHit::CropStart
            | SampleHit::CropEnd
            | SampleHit::LoopStart
            | SampleHit::LoopEnd
            | SampleHit::SliceFlag(_)),
        ) => {
            let smp = find_sample_view(frame)?;
            if smp.total_frames == 0 {
                return None;
            }
            let wave_w = hits
                .find_target(HitTarget::Sample(SampleHit::WaveformCanvas))
                .map_or(bounds.w.max(240.0), |e| e.bounds.w.max(1.0));
            let vis_span = smp
                .view_end_frame
                .saturating_sub(smp.view_start_frame)
                .max(1);
            let frames_per_px = vis_span as f64 / f64::from(wave_w);
            let (kind, start_frame) = match kind_hit {
                SampleHit::CropStart => (SampleMarkerKind::CropStart, smp.sample_start),
                SampleHit::CropEnd => {
                    let end = if smp.sample_end == 0 {
                        smp.total_frames
                    } else {
                        smp.sample_end
                    };
                    (SampleMarkerKind::CropEnd, end)
                }
                SampleHit::LoopStart => (SampleMarkerKind::LoopStart, smp.loop_start),
                SampleHit::LoopEnd => {
                    let end = if smp.loop_end == 0 {
                        if smp.sample_end == 0 {
                            smp.total_frames
                        } else {
                            smp.sample_end
                        }
                    } else {
                        smp.loop_end
                    };
                    (SampleMarkerKind::LoopEnd, end)
                }
                SampleHit::SliceFlag(idx) => {
                    let f = smp.slices.get(idx)?.frame;
                    (SampleMarkerKind::Slice(idx), f)
                }
                _ => return None,
            };
            Some(ActiveDrag::SampleMarker {
                kind,
                frames_per_px,
                total_frames: smp.total_frames,
                last_pos: origin,
                accum_frame: start_frame as f64,
                last_sent: start_frame,
            })
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn step_active_drag(
    drag: &mut ActiveDrag,
    pos: [f32; 2],
    mods: PointerMods,
    app: &mut App,
    frame: &FrameView,
    hits: &HitMap,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    let scale = mods.precision_scale();
    match drag {
        ActiveDrag::SteppedControl {
            kind,
            last_pos,
            accum_px,
        } => {
            let dx = pos[0] - last_pos[0];
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            *accum_px += (dx + dy) * scale;
            let steps = (*accum_px / STEPPED_CONTROL_PX_PER_STEP).trunc();
            if steps.abs() >= 1.0 {
                *accum_px -= steps * STEPPED_CONTROL_PX_PER_STEP;
                let dir: i8 = if steps > 0.0 { 1 } else { -1 };
                let count = (steps.abs() as usize).min(12);
                for _ in 0..count {
                    let op = match *kind {
                        SteppedControlKind::ControlRow(row) => {
                            PointerOp::NudgeControlRow { row, delta: dir }
                        }
                        SteppedControlKind::SampleToolbar(field_idx) => {
                            PointerOp::NudgeSampleToolbar {
                                field_idx,
                                delta: dir,
                            }
                        }
                    };
                    apply_op(app, op, outcome, redraw);
                }
            }
        }
        ActiveDrag::Param1D {
            kind,
            axis,
            span_px,
            last_pos,
            norm,
        } => {
            let dx = pos[0] - last_pos[0];
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            let travel = match axis {
                DragAxis::Horizontal => dx,
                DragAxis::Vertical => dy,
                DragAxis::Dial => dy + dx * DIAL_HORIZ_WEIGHT,
            };
            if travel.abs() < 1e-4 {
                return;
            }
            let next = (*norm + (travel * scale) / (*span_px).max(1.0)).clamp(0.0, 1.0);
            if (next - *norm).abs() < 1e-5 {
                return;
            }
            *norm = next;
            let op = match *kind {
                Param1DKind::Fader(rack) => PointerOp::SetRackFader { rack, norm: next },
                Param1DKind::Pan(rack) => PointerOp::SetRackPan { rack, norm: next },
                Param1DKind::Macro(index) => PointerOp::SetMacroValue { index, value: next },
                Param1DKind::Param(address) => PointerOp::SetParamNormalized {
                    address,
                    norm: next,
                },
                Param1DKind::RadialPetal(index) => {
                    PointerOp::ScrubRadialPetal { index, norm: next }
                }
            };
            apply_op(app, op, outcome, redraw);
        }
        ActiveDrag::Param2D {
            addr_x,
            addr_y,
            span_x_px,
            span_y_px,
            last_pos,
            norm_x,
            norm_y,
        } => {
            let dx = pos[0] - last_pos[0];
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
                return;
            }
            let next_x = (*norm_x + (dx * scale) / (*span_x_px).max(1.0)).clamp(0.0, 1.0);
            let next_y = (*norm_y + (dy * scale) / (*span_y_px).max(1.0)).clamp(0.0, 1.0);
            if (next_x - *norm_x).abs() < 1e-5 && (next_y - *norm_y).abs() < 1e-5 {
                return;
            }
            *norm_x = next_x;
            *norm_y = next_y;
            apply_op(
                app,
                PointerOp::SetParamPairNormalized {
                    a: (*addr_x, next_x),
                    b: (*addr_y, next_y),
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::ArrangeRulerScrub { bounds, last_step } => {
            if let Some(arrange) = find_arrange_view(frame) {
                let step = arrange_step_at_x(*bounds, pos[0], arrange);
                if *last_step != Some(step) {
                    *last_step = Some(step);
                    apply_op(app, PointerOp::SeekArrangeStep { step }, outcome, redraw);
                }
            }
        }
        ActiveDrag::ArrangePlacement {
            lane_id,
            placement_id,
            resize,
            duplicate_on_drop,
            px_per_step,
            last_pos,
            accum_steps,
            last_sent,
            ..
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            if dx.abs() < 1e-4 {
                return;
            }
            *accum_steps += f64::from(dx * scale / (*px_per_step).max(1.0));
            let next = if *resize {
                accum_steps.round().max(4.0) as u32
            } else if *duplicate_on_drop {
                // Snap Alt+Drag placement duplication cleanly to bar boundaries (or beats when
                // Shift is held) via `project.bar_map()` so duplicated clips match their bar readout.
                let raw = accum_steps.max(0.0);
                let bar_map = app.project().bar_map();
                let span = bar_map.bar_at_step(raw.round() as u64);
                let bar_start = span.start_step as f64;
                let bar_len = f64::from(span.length_steps.max(1));
                if mods.shift {
                    let sp_beat = span.meter.steps_per_beat().max(1) as f64;
                    let rel = (raw - bar_start).max(0.0);
                    let snapped = bar_start + (rel / sp_beat).round() * sp_beat;
                    snapped.round().max(0.0) as u32
                } else if raw >= bar_start + bar_len * 0.5 {
                    (span.start_step + u64::from(span.length_steps)) as u32
                } else {
                    span.start_step as u32
                }
            } else {
                accum_steps.round().max(0.0) as u32
            };
            if next != *last_sent {
                *last_sent = next;
                if *duplicate_on_drop && !*resize {
                    *redraw = true;
                    return;
                }
                let op = if *resize {
                    PointerOp::ResizeArrangePlacement {
                        lane_id: *lane_id,
                        placement_id: *placement_id,
                        new_length_steps: next,
                    }
                } else {
                    PointerOp::MoveArrangePlacement {
                        lane_id: *lane_id,
                        placement_id: *placement_id,
                        new_start_step: next,
                    }
                };
                apply_op(app, op, outcome, redraw);
            }
        }
        ActiveDrag::PatternNote {
            cur_step,
            cur_midi,
            duplicate_on_drop,
            body_bounds,
            ..
        } => {
            if let Some(pat) = find_pattern_view(frame) {
                let to_step = pattern_step_at_x(*body_bounds, pos[0], pat);
                let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, None);
                let to_midi = pattern_midi_at_y(*body_bounds, pos[1], pat, v_zoom, pitch_scroll)
                    .unwrap_or(*cur_midi);
                if (to_step, to_midi) != (*cur_step, *cur_midi) {
                    if *duplicate_on_drop {
                        *cur_step = to_step;
                        *cur_midi = to_midi;
                        *redraw = true;
                    } else {
                        let from_step = *cur_step;
                        let from_midi = *cur_midi;
                        *cur_step = to_step;
                        *cur_midi = to_midi;
                        apply_op(
                            app,
                            PointerOp::MovePatternNote {
                                from_step,
                                from_midi,
                                to_step,
                                to_midi,
                            },
                            outcome,
                            redraw,
                        );
                    }
                }
            }
        }
        ActiveDrag::PatternRulerScrub { bounds, last_step } => {
            if let Some(pat) = find_pattern_view(frame) {
                let step = pattern_step_at_x(*bounds, pos[0], pat);
                if *last_step != Some(step) {
                    *last_step = Some(step);
                    apply_op(app, PointerOp::SelectPatternStep { step }, outcome, redraw);
                }
            }
        }
        ActiveDrag::PatternNoteGate {
            step,
            voice,
            px_per_step,
            last_pos,
            raw_gate,
            last_emitted_gate,
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            if dx.abs() < 1e-4 {
                return;
            }
            *raw_gate = (*raw_gate + (dx * scale) / (*px_per_step).max(1.0)).clamp(0.05, 64.0);
            let next = if mods.alt || mods.shift {
                *raw_gate
            } else {
                cadence_app::snap_note_gate(*raw_gate)
            };
            if (next - *last_emitted_gate).abs() < 1e-4 {
                return;
            }
            *last_emitted_gate = next;
            apply_op(
                app,
                PointerOp::SetPatternNoteGate {
                    step: *step,
                    voice: *voice,
                    gate: next,
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternVelocity {
            step,
            voice,
            span_px,
            last_pos,
            velocity,
        } => {
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            if dy.abs() < 1e-4 {
                return;
            }
            let next = (*velocity + (dy * scale) / (*span_px).max(1.0)).clamp(0.05, 1.0);
            if (next - *velocity).abs() < 1e-4 {
                return;
            }
            *velocity = next;
            apply_op(
                app,
                PointerOp::SetPatternNoteVelocity {
                    step: *step,
                    voice: *voice,
                    velocity: next,
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternValuePoint {
            index,
            unit,
            range,
            span_px,
            last_pos,
            value,
        } => {
            let dy = last_pos[1] - pos[1];
            *last_pos = pos;
            if dy.abs() < 1e-4 {
                return;
            }
            let span_val = match unit {
                ValueUnit::Normalized => 1.0,
                ValueUnit::Degrees => (range.1 - range.0).max(1.0),
            };
            let delta = (dy * scale / (*span_px).max(1.0)) * span_val;
            let next = match unit {
                ValueUnit::Normalized => (*value + delta).clamp(0.0, 1.0),
                ValueUnit::Degrees => (*value + delta).clamp(range.0, range.1),
            };
            if (next - *value).abs() < 1e-5 {
                return;
            }
            *value = next;
            let quantized = match unit {
                ValueUnit::Normalized => next,
                ValueUnit::Degrees => next.round(),
            };
            apply_op(
                app,
                PointerOp::SetValuePoint {
                    index: *index,
                    value: quantized,
                },
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternValueCanvas {
            bounds,
            last_painted,
        } => {
            if let Some(pat) = find_pattern_view(frame) {
                if let PatternContentView::Values { unit, range, .. } = &pat.content {
                    let step = pattern_step_at_x(*bounds, pos[0], pat);
                    let value = pattern_value_at_y(*bounds, pos[1], *unit, *range);
                    let key = (step, value.to_bits());
                    if *last_painted != Some(key) {
                        *last_painted = Some(key);
                        apply_op(
                            app,
                            PointerOp::SetValuePoint { index: step, value },
                            outcome,
                            redraw,
                        );
                    }
                }
            }
        }
        ActiveDrag::SampleCursorScrub {
            bounds,
            full_range,
            last_frame,
        } => {
            if let Some(smp) = find_sample_view(frame) {
                let f = sample_frame_at_x(*bounds, pos[0], smp, *full_range);
                if *last_frame != Some(f) {
                    *last_frame = Some(f);
                    apply_op(
                        app,
                        PointerOp::SetSampleCursor { frame: f },
                        outcome,
                        redraw,
                    );
                }
            }
        }
        ActiveDrag::SampleMarker {
            kind,
            frames_per_px,
            total_frames,
            last_pos,
            accum_frame,
            last_sent,
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            if dx.abs() < 1e-4 {
                return;
            }
            *accum_frame = (*accum_frame + f64::from(dx * scale) * *frames_per_px)
                .clamp(0.0, *total_frames as f64);
            let next = accum_frame.round() as usize;
            if next == *last_sent {
                return;
            }
            *last_sent = next;
            let op = match *kind {
                SampleMarkerKind::CropStart => PointerOp::SetSampleCrop {
                    start: Some(next),
                    end: None,
                },
                SampleMarkerKind::CropEnd => PointerOp::SetSampleCrop {
                    start: None,
                    end: Some(next),
                },
                SampleMarkerKind::LoopStart => PointerOp::SetSampleLoop {
                    start: Some(next),
                    end: None,
                },
                SampleMarkerKind::LoopEnd => PointerOp::SetSampleLoop {
                    start: None,
                    end: Some(next),
                },
                SampleMarkerKind::Slice(index) => PointerOp::MoveSampleSlice { index, frame: next },
            };
            apply_op(app, op, outcome, redraw);
        }
        ActiveDrag::PatchCable {
            from_module,
            current_pos,
            snap_target,
            ..
        } => {
            *current_pos = pos;
            *snap_target = find_nearest_input_port(*from_module, pos, hits);
            *redraw = true;
        }
        ActiveDrag::OrbitPhase {
            placement_id,
            cycle_steps,
            center,
            last_sent,
        } => {
            let dx = pos[0] - center[0];
            let dy = pos[1] - center[1];
            if dx.hypot(dy) < 4.0 {
                return;
            }
            let angle_norm = (dy.atan2(dx) + std::f32::consts::FRAC_PI_2)
                .rem_euclid(std::f32::consts::TAU)
                / std::f32::consts::TAU;
            let cyc = (*cycle_steps).max(1) as i32;
            let raw = (angle_norm * cyc as f32).round() as i32;
            let mut offset_steps = raw.rem_euclid(cyc);
            if offset_steps > cyc / 2 {
                offset_steps -= cyc;
            }
            if *last_sent != Some(offset_steps) {
                *last_sent = Some(offset_steps);
                apply_op(
                    app,
                    PointerOp::SetPlacementOffset {
                        placement_id: *placement_id,
                        offset_steps,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        ActiveDrag::MarqueeSelect {
            kind,
            canvas_bounds,
            origin,
            current,
            last_box,
        } => {
            *current = pos;
            *redraw = true;
            step_marquee_drag(
                *kind,
                *canvas_bounds,
                *origin,
                pos,
                last_box,
                app,
                frame,
                hits,
                outcome,
                redraw,
            );
        }
        ActiveDrag::PatternMultiNote {
            origin_step,
            origin_midi,
            bounds_step: (min_s, max_s),
            bounds_midi: (min_m, max_m),
            period,
            applied_delta,
            duplicate_on_drop,
            body_bounds,
            ..
        } => {
            if let Some(pat) = find_pattern_view(frame) {
                let raw_step = pattern_unclamped_step_at_x(*body_bounds, pos[0], pat);
                let cur_eff_midi = (i16::from(*origin_midi) + applied_delta.1).clamp(0, 127) as u8;
                let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, None);
                let to_midi = pattern_midi_at_y(*body_bounds, pos[1], pat, v_zoom, pitch_scroll)
                    .unwrap_or(cur_eff_midi);
                let raw_ds = raw_step - *origin_step;
                let min_ds = -(*min_s as isize);
                let max_ds = (*period).saturating_sub(1) as isize - *max_s as isize;
                let target_ds = raw_ds.clamp(min_ds, max_ds.max(min_ds));

                let raw_dm = i16::from(to_midi) - i16::from(*origin_midi);
                let min_dm = -i16::from(*min_m);
                let max_dm = 127_i16 - i16::from(*max_m);
                let target_dm = raw_dm.clamp(min_dm, max_dm.max(min_dm));

                if (target_ds, target_dm) != *applied_delta {
                    let inc_ds = target_ds - applied_delta.0;
                    let inc_dm = target_dm - applied_delta.1;
                    *applied_delta = (target_ds, target_dm);
                    if *duplicate_on_drop {
                        *redraw = true;
                    } else {
                        apply_op(
                            app,
                            PointerOp::MovePatternMultiNotes {
                                delta_step: inc_ds,
                                delta_midi: inc_dm,
                            },
                            outcome,
                            redraw,
                        );
                    }
                }
            }
        }
        ActiveDrag::ArrangeMultiPlacement {
            items,
            origin_row_idx,
            origin_primary_lane_idx,
            cur_row_y,
            px_per_step,
            last_pos,
            accum_steps,
            last_delta,
            duplicate_on_drop,
            ..
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            *accum_steps += f64::from(dx * scale / (*px_per_step).max(1.0));
            let next_ds = if *duplicate_on_drop {
                let ts = app.project().time_signature;
                let snap = if mods.shift {
                    ts.steps_per_beat().max(1) as f64
                } else {
                    ts.steps_per_bar().max(1) as f64
                };
                ((*accum_steps / snap).round() * snap) as i64
            } else {
                accum_steps.round() as i64
            };
            let cur_row = resolve_arrange_row_at_y(pos[1], frame, hits).unwrap_or(*origin_row_idx);
            let next_row_y = find_arrange_view(frame)
                .and_then(|arr| arr.lanes.get(cur_row))
                .and_then(|r| {
                    hits.find_target(HitTarget::Arrange(ArrangeHit::LaneTimelineRow {
                        lane_id: r.id,
                    }))
                })
                .map(|e| e.bounds.y);
            let next_dl = if cur_row == *origin_row_idx {
                0
            } else {
                find_arrange_view(frame)
                    .and_then(|arr| arr.lanes.get(cur_row))
                    .and_then(|r| app.project().lanes.iter().position(|l| l.id == r.id))
                    .map_or(cur_row as isize - *origin_row_idx as isize, |target_idx| {
                        target_idx as isize - *origin_primary_lane_idx as isize
                    })
            };
            if (next_dl, next_ds) != *last_delta || next_row_y != *cur_row_y {
                let delta_changed = (next_dl, next_ds) != *last_delta;
                *last_delta = (next_dl, next_ds);
                *cur_row_y = next_row_y;
                if *duplicate_on_drop {
                    *redraw = true;
                } else if delta_changed {
                    apply_op(
                        app,
                        PointerOp::MoveArrangePlacementsGroup {
                            items: items.clone(),
                            delta_lane: next_dl,
                            delta_steps: next_ds,
                        },
                        outcome,
                        redraw,
                    );
                }
            }
        }
        ActiveDrag::PatternPaintNote {
            step,
            midi,
            origin_x,
            step_w,
            last_gate,
        } => {
            let raw_steps = ((pos[0] - *origin_x) / (*step_w).max(2.0)).max(0.0) + 1.0;
            let gate = if mods.shift {
                ((raw_steps * 20.0).round() / 20.0).clamp(0.25, 64.0)
            } else if raw_steps <= 1.15 {
                0.75
            } else {
                ((raw_steps * 2.0).round() * 0.5).clamp(0.5, 64.0)
            };
            if !last_gate.is_finite() || (gate - *last_gate).abs() >= 0.01 {
                *last_gate = gate;
                apply_op(
                    app,
                    PointerOp::PaintPatternNote {
                        step: *step,
                        midi: *midi,
                        gate,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        ActiveDrag::SplitGutter {
            split_id,
            axis,
            split_bounds,
            last_ratio,
        } => {
            let raw = match axis {
                SplitAxis::Horizontal => {
                    if split_bounds.w > 1.0 {
                        (pos[0] - split_bounds.x) / split_bounds.w
                    } else {
                        0.5
                    }
                }
                SplitAxis::Vertical => {
                    if split_bounds.h > 1.0 {
                        (pos[1] - split_bounds.y) / split_bounds.h
                    } else {
                        0.5
                    }
                }
            };
            let clamped = cadence_app::layout::sanitize_ratio(raw);
            if !last_ratio.is_finite() || (clamped - *last_ratio).abs() >= 0.002 {
                *last_ratio = clamped;
                apply_op(
                    app,
                    PointerOp::ResizeSplit {
                        split: *split_id,
                        ratio: clamped,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        ActiveDrag::TileHeaderDock {
            src,
            current_pos,
            drop_target,
        } => {
            *current_pos = pos;
            let next = resolve_tile_drop_target(*src, pos, hits);
            if *drop_target != next {
                *drop_target = next;
                *redraw = true;
            }
        }
        ActiveDrag::MacroAssign {
            current,
            drop_target,
            ..
        } => {
            *current = pos;
            *drop_target = resolve_macro_assign_drop_target(pos[0], pos[1], app, frame, hits);
            *redraw = true;
        }
        ActiveDrag::Pending { .. } => {}
    }
}

fn resolve_tile_drop_target(
    src: TileId,
    pos: [f32; 2],
    hits: &HitMap,
) -> Option<(TileId, Rect, DropZone)> {
    for entry in hits.entries().iter().rev() {
        if let HitTarget::Chrome(ChromeHit::DeckBody { tile, .. }) = entry.target {
            if tile != src && entry.contains(pos[0], pos[1]) {
                let zone = crate::layout::drop_zone_for_point(entry.bounds, pos[0], pos[1]);
                return Some((tile, entry.bounds, zone));
            }
        }
    }
    None
}

fn union_rect_opt(acc: Option<Rect>, r: Rect) -> Option<Rect> {
    if r.is_empty() {
        return acc;
    }
    match acc {
        None => Some(r),
        Some(a) => {
            let x0 = a.x.min(r.x);
            let y0 = a.y.min(r.y);
            let x1 = a.right().max(r.right());
            let y1 = a.bottom().max(r.bottom());
            Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
        }
    }
}

fn promote_marquee_drag(
    target: HitTarget,
    bounds: Rect,
    origin: [f32; 2],
    current: [f32; 2],
    frame: &FrameView,
    hits: &HitMap,
) -> Option<ActiveDrag> {
    match target {
        HitTarget::Pattern(_) => {
            let pat = find_pattern_view(frame)?;
            let (kind, canvas_bounds) = match &pat.content {
                PatternContentView::Notes { .. } => {
                    let b = hits
                        .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
                        .map_or(bounds, |e| e.bounds);
                    (MarqueeKind::PatternNotes, b)
                }
                PatternContentView::Rhythm { .. } => {
                    let mut union = None;
                    for entry in hits.entries() {
                        if matches!(
                            entry.target,
                            HitTarget::Pattern(PatternHit::RhythmPad { .. })
                        ) {
                            union = union_rect_opt(union, entry.bounds);
                        }
                    }
                    (
                        MarqueeKind::PatternRhythm,
                        union.unwrap_or(bounds).expand(6.0),
                    )
                }
                PatternContentView::Values { .. } => {
                    let b = hits
                        .find_target(HitTarget::Pattern(PatternHit::ValueCanvas))
                        .map_or(bounds, |e| e.bounds);
                    (MarqueeKind::PatternValues, b)
                }
                PatternContentView::Empty => return None,
            };
            Some(ActiveDrag::MarqueeSelect {
                kind,
                canvas_bounds,
                origin,
                current,
                last_box: None,
            })
        }
        HitTarget::Arrange(_) => {
            let b = hits
                .find_target(HitTarget::Arrange(ArrangeHit::TimelineBody))
                .map_or(bounds, |e| e.bounds);
            Some(ActiveDrag::MarqueeSelect {
                kind: MarqueeKind::Arrange,
                canvas_bounds: b,
                origin,
                current,
                last_box: None,
            })
        }
        HitTarget::Take(_) => {
            let mut union = None;
            for entry in hits.entries() {
                if matches!(entry.target, HitTarget::Take(TakeHit::BarCard(_))) {
                    union = union_rect_opt(union, entry.bounds);
                }
            }
            Some(ActiveDrag::MarqueeSelect {
                kind: MarqueeKind::Take,
                canvas_bounds: union.unwrap_or(bounds).expand(6.0),
                origin,
                current,
                last_box: None,
            })
        }
        _ => None,
    }
}

fn resolve_arrange_row_at_y(y: f32, frame: &FrameView, hits: &HitMap) -> Option<usize> {
    let arr = find_arrange_view(frame)?;
    let mut rows: Vec<(usize, Rect)> = Vec::new();
    for entry in hits.entries() {
        if let HitTarget::Arrange(ArrangeHit::LaneTimelineRow { lane_id }) = entry.target {
            if let Some(idx) = arr.lanes.iter().position(|l| l.id == lane_id) {
                rows.push((idx, entry.bounds));
            }
        }
    }
    if rows.is_empty() {
        return (!arr.lanes.is_empty()).then_some(0);
    }
    rows.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    if y <= rows[0].1.y {
        return Some(rows[0].0);
    }
    for &(idx, r) in &rows {
        if y >= r.y && y <= r.bottom() {
            return Some(idx);
        }
    }
    rows.last().map(|&(idx, _)| idx)
}

#[allow(clippy::too_many_arguments)]
fn step_marquee_drag(
    kind: MarqueeKind,
    canvas_bounds: Rect,
    origin: [f32; 2],
    pos: [f32; 2],
    last_box: &mut Option<(usize, usize, usize, usize)>,
    app: &mut App,
    frame: &FrameView,
    hits: &HitMap,
    outcome: &mut Outcome,
    redraw: &mut bool,
) {
    let min_x = origin[0].min(pos[0]);
    let max_x = origin[0].max(pos[0]);
    let min_y = origin[1].min(pos[1]);
    let max_y = origin[1].max(pos[1]);
    let box_rect = Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(1.0),
        (max_y - min_y).max(1.0),
    );

    match kind {
        MarqueeKind::PatternNotes => {
            let Some(pat) = find_pattern_view(frame) else {
                return;
            };
            let s0 = pattern_step_at_x(canvas_bounds, min_x, pat);
            let s1 = pattern_step_at_x(canvas_bounds, max_x, pat);
            let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, None);
            let m_top =
                pattern_midi_at_y(canvas_bounds, min_y, pat, v_zoom, pitch_scroll).unwrap_or(127);
            let m_bot =
                pattern_midi_at_y(canvas_bounds, max_y, pat, v_zoom, pitch_scroll).unwrap_or(0);
            let m0 = m_top.min(m_bot);
            let m1 = m_top.max(m_bot);
            let key = (s0.min(s1), s0.max(s1), usize::from(m0), usize::from(m1));
            if *last_box != Some(key) {
                *last_box = Some(key);
                apply_op(
                    app,
                    PointerOp::MarqueeSelectPatternNotes {
                        start_step: key.0,
                        end_step: key.1,
                        min_midi: m0,
                        max_midi: m1,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        MarqueeKind::PatternValues => {
            let Some(pat) = find_pattern_view(frame) else {
                return;
            };
            let s0 = pattern_step_at_x(canvas_bounds, min_x, pat);
            let s1 = pattern_step_at_x(canvas_bounds, max_x, pat);
            let key = (s0.min(s1), s0.max(s1), 0, 0);
            if *last_box != Some(key) {
                *last_box = Some(key);
                apply_op(
                    app,
                    PointerOp::MarqueeSelectPatternSteps {
                        start_step: key.0,
                        end_step: key.1,
                    },
                    outcome,
                    redraw,
                );
            }
        }
        MarqueeKind::PatternRhythm => {
            let mut min_step = usize::MAX;
            let mut max_step = 0usize;
            let mut nearest_origin = (f32::INFINITY, 0usize);
            let mut nearest_pos = (f32::INFINITY, 0usize);
            for entry in hits.entries() {
                if let HitTarget::Pattern(PatternHit::RhythmPad { step }) = entry.target {
                    if !entry.bounds.intersect(box_rect).is_empty() {
                        min_step = min_step.min(step);
                        max_step = max_step.max(step);
                    }
                    let c = entry.bounds.center();
                    let d0 = (c[0] - origin[0]).hypot(c[1] - origin[1]);
                    if d0 < nearest_origin.0 {
                        nearest_origin = (d0, step);
                    }
                    let d1 = (c[0] - pos[0]).hypot(c[1] - pos[1]);
                    if d1 < nearest_pos.0 {
                        nearest_pos = (d1, step);
                    }
                }
            }
            if min_step == usize::MAX && nearest_origin.0.is_finite() {
                min_step = nearest_origin.1.min(nearest_pos.1);
                max_step = nearest_origin.1.max(nearest_pos.1);
            }
            if min_step <= max_step {
                let key = (min_step, max_step, 0, 0);
                if *last_box != Some(key) {
                    *last_box = Some(key);
                    apply_op(
                        app,
                        PointerOp::MarqueeSelectPatternSteps {
                            start_step: min_step,
                            end_step: max_step,
                        },
                        outcome,
                        redraw,
                    );
                }
            }
        }
        MarqueeKind::Arrange => {
            let Some(arr) = find_arrange_view(frame) else {
                return;
            };
            let s0 = arrange_step_at_x(canvas_bounds, min_x, arr);
            let s1 = arrange_step_at_x(canvas_bounds, max_x, arr);
            let r0 = resolve_arrange_row_at_y(min_y, frame, hits).unwrap_or(0);
            let r1 = resolve_arrange_row_at_y(max_y, frame, hits).unwrap_or(r0);
            let key = (
                r0.min(r1),
                r0.max(r1),
                s0.min(s1) as usize,
                s0.max(s1) as usize,
            );
            if *last_box != Some(key) {
                *last_box = Some(key);
                apply_op(
                    app,
                    PointerOp::MarqueeSelectArrange {
                        start_row: key.0,
                        end_row: key.1,
                        start_step: s0.min(s1),
                        end_step: s0.max(s1),
                    },
                    outcome,
                    redraw,
                );
            }
        }
        MarqueeKind::Take => {
            let mut min_bar = usize::MAX;
            let mut max_bar = 0usize;
            for entry in hits.entries() {
                if let HitTarget::Take(TakeHit::BarCard(idx)) = entry.target {
                    if !entry.bounds.intersect(box_rect).is_empty() {
                        min_bar = min_bar.min(idx);
                        max_bar = max_bar.max(idx);
                    }
                }
            }
            if min_bar <= max_bar {
                let key = (min_bar, max_bar, 0, 0);
                if *last_box != Some(key) {
                    *last_box = Some(key);
                    apply_op(
                        app,
                        PointerOp::MarqueeSelectTakeBars {
                            start_bar: min_bar,
                            end_bar: max_bar,
                        },
                        outcome,
                        redraw,
                    );
                }
            }
        }
    }
}

pub(super) fn resolve_macro_assign_drop_target(
    x: f32,
    y: f32,
    app: &App,
    frame: &FrameView,
    hits: &HitMap,
) -> Option<(ParamAddress, Rect, String)> {
    for entry in hits.hit_test_all(x, y) {
        if matches!(
            entry.target,
            HitTarget::Chrome(_)
                | HitTarget::Overlay(_)
                | HitTarget::Radial(_)
                | HitTarget::Macros(_)
        ) {
            continue;
        }
        let tile = resolve_tile_at(x, y, entry.target, frame, hits);
        if let Some(addr) = primary_param_for_hit_for_tile(entry.target, tile, app, frame) {
            if addr.is_automatable() && !matches!(addr, ParamAddress::Macro { .. }) {
                return Some((addr, entry.bounds, app.param_label(addr)));
            }
        }
    }
    None
}
