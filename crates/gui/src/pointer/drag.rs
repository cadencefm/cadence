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
            if let Some(spot) = resolve_spot_at(x, y, entry.target, frame, hits) {
                if spot != frame.focused {
                    apply_op(app, PointerOp::FocusSpot(spot), &mut outcome, &mut redraw);
                }
            }
        }

        let draggable = is_target_draggable(entry.target, frame);
        self.active_drag = Some(ActiveDrag::Pending {
            target: entry.target,
            bounds: entry.bounds,
            shape: entry.shape,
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
                origin,
                [x, y],
                effective_press_mods,
                app,
                frame,
                hits,
            ) {
                if promoted.uses_undo_drag_session() {
                    app.begin_pointer_drag();
                }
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
    origin: [f32; 2],
    current: [f32; 2],
    press_mods: PointerMods,
    app: &App,
    frame: &FrameView,
    hits: &HitMap,
) -> Option<ActiveDrag> {
    match target {
        HitTarget::Mixer(MixerHit::Fader(channel)) => {
            let norm = app
                .read_param_normalized(ParamAddress::Channel {
                    channel,
                    param: ChannelParam::Gain,
                })
                .unwrap_or(CHANNEL_GAIN_UNITY_NORM);
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Fader(channel),
                axis: DragAxis::Vertical,
                span_px: bounds.h.clamp(100.0, 240.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Mixer(MixerHit::Pan(channel)) => {
            let norm = app
                .read_param_normalized(ParamAddress::Channel {
                    channel,
                    param: ChannelParam::Pan,
                })
                .unwrap_or(0.5);
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Pan(channel),
                axis: DragAxis::Horizontal,
                span_px: bounds.w.clamp(80.0, 180.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Mixer(MixerHit::DetailRow {
            channel,
            slot: MixerSlot::Send(send_idx),
        }) => {
            let (addr, norm) = resolve_mixer_send_param(channel, send_idx, app, frame)?;
            Some(ActiveDrag::Param1D {
                kind: Param1DKind::Param(addr),
                axis: DragAxis::Horizontal,
                span_px: bounds.w.clamp(100.0, 240.0),
                last_pos: origin,
                norm,
            })
        }
        HitTarget::Macros(MacroHit::Dial(index)) => {
            let norm = app
                .read_param_normalized(ParamAddress::Macro { index })
                .or_else(|| {
                    find_macros_view(frame)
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
            if let Some((kind, norm)) = resolve_control_drag_target(target, app, frame) {
                Some(ActiveDrag::Param1D {
                    kind,
                    axis: DragAxis::Dial,
                    span_px: FADER_VERTICAL_SENSITIVITY_PX,
                    last_pos: origin,
                    norm,
                })
            } else if find_control_view(target, frame)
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
                        effective_norm,
                        disabled: false,
                        ..
                    }) => *effective_norm,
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
            let fx = find_effect_view(frame)?;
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
                span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                last_pos: origin,
                norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                norm_y: app.read_param_normalized(addr_y).unwrap_or(0.2),
            })
        }
        HitTarget::Effect(EffectHit::EqBandHandle(band)) => {
            let fx = find_effect_view(frame)?;
            match band {
                EqBandKind::Hpf => {
                    let addr = ParamAddress::Effect {
                        device: fx.id,
                        param: EffectParam::Hpf,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Horizontal,
                        span_px: HANDLE_2D_X_SENSITIVITY_PX,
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
                        span_px: HANDLE_2D_Y_SENSITIVITY_PX,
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
                        span_px: HANDLE_2D_Y_SENSITIVITY_PX,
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
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                        span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.5),
                    })
                }
            }
        }
        HitTarget::Effect(EffectHit::DynamicsThresholdHandle) => {
            let fx = find_effect_view(frame)?;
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
                        span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                        span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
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
                        span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                        span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.4),
                    })
                }
            }
        }
        HitTarget::Effect(EffectHit::DriveHandle) => {
            let fx = find_effect_view(frame)?;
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
                span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                last_pos: origin,
                norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                norm_y: app.read_param_normalized(addr_y).unwrap_or(0.5),
            })
        }
        HitTarget::Rack(RackHit::FilterHandle) => {
            let inst = find_instrument_view(frame)?;
            let (zone, module) =
                resolve_rack_module_id(inst, ModuleKindTag::Filter, ModuleParam::Cutoff)?;
            let addr_x = ParamAddress::Module {
                instrument: inst.id,
                zone,
                module,
                param: ModuleParam::Cutoff,
            };
            let addr_y = ParamAddress::Module {
                instrument: inst.id,
                zone,
                module,
                param: ModuleParam::Resonance,
            };
            Some(ActiveDrag::Param2D {
                addr_x,
                addr_y,
                span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                last_pos: origin,
                norm_x: app.read_param_normalized(addr_x).unwrap_or(0.5),
                norm_y: app.read_param_normalized(addr_y).unwrap_or(0.2),
            })
        }
        HitTarget::Rack(RackHit::EnvPoint(stage)) => {
            let inst = find_instrument_view(frame)?;
            let (zone, module) =
                resolve_rack_module_id(inst, ModuleKindTag::Env, ModuleParam::Attack)?;
            match stage {
                0 | 1 => {
                    let addr = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Attack,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Horizontal,
                        span_px: HANDLE_2D_X_SENSITIVITY_PX,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.1),
                    })
                }
                2 => {
                    let addr_x = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Decay,
                    };
                    let addr_y = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Sustain,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                        span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.3),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.7),
                    })
                }
                3 => {
                    let addr_x = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Release,
                    };
                    let addr_y = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Sustain,
                    };
                    Some(ActiveDrag::Param2D {
                        addr_x,
                        addr_y,
                        span_x_px: HANDLE_2D_X_SENSITIVITY_PX,
                        span_y_px: HANDLE_2D_Y_SENSITIVITY_PX,
                        last_pos: origin,
                        norm_x: app.read_param_normalized(addr_x).unwrap_or(0.3),
                        norm_y: app.read_param_normalized(addr_y).unwrap_or(0.7),
                    })
                }
                _ => {
                    let addr = ParamAddress::Module {
                        instrument: inst.id,
                        zone,
                        module,
                        param: ModuleParam::Release,
                    };
                    Some(ActiveDrag::Param1D {
                        kind: Param1DKind::Param(addr),
                        axis: DragAxis::Horizontal,
                        span_px: HANDLE_2D_X_SENSITIVITY_PX,
                        last_pos: origin,
                        norm: app.read_param_normalized(addr).unwrap_or(0.3),
                    })
                }
            }
        }
        HitTarget::Rack(RackHit::PatchbayPort {
            module_id,
            is_output: true,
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
        }) => Some(ActiveDrag::ArrangePlacement {
            lane_id,
            placement_id,
            resize: false,
            duplicate_on_drop: press_mods.alt,
            origin_step: start_step,
            px_per_step: arrange_px_per_step(hits, bounds, length_steps, frame),
            last_pos: origin,
            accum_steps: f64::from(start_step),
            last_sent: start_step,
        }),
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
        HitTarget::Pattern(PatternHit::StepRuler) => Some(ActiveDrag::PatternRulerScrub {
            bounds,
            last_step: None,
        }),
        HitTarget::Pattern(PatternHit::NoteBar { step, midi, .. }) => {
            let body_bounds = hits
                .find_target(HitTarget::Pattern(PatternHit::PianoRollBody))
                .map_or(bounds, |e| e.bounds);
            Some(ActiveDrag::PatternNote {
                cur_step: step,
                cur_midi: midi,
                origin_step: step,
                origin_midi: midi,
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
                gate: start_gate,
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
                Param1DKind::Fader(channel) => PointerOp::SetChannelFader {
                    channel,
                    norm: next,
                },
                Param1DKind::Pan(channel) => PointerOp::SetChannelPan {
                    channel,
                    norm: next,
                },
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
                let to_midi = pattern_midi_at_y(
                    *body_bounds,
                    pos[1],
                    pat,
                    frame.deck_zoom.pattern_v,
                    frame.deck_zoom.pattern_pitch_scroll,
                )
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
            gate,
        } => {
            let dx = pos[0] - last_pos[0];
            *last_pos = pos;
            if dx.abs() < 1e-4 {
                return;
            }
            let next = (*gate + (dx * scale) / (*px_per_step).max(1.0)).clamp(0.05, 32.0);
            if (next - *gate).abs() < 1e-4 {
                return;
            }
            *gate = next;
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
        ActiveDrag::Pending { .. } => {}
    }
}
