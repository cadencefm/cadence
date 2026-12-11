//! Resolve a pointer press into a typed gesture using only the rendered tile.
use super::drag::resolve_tile_drop_target;
use super::marquee::promote_marquee_drag;
use super::*;
pub(super) struct DragStart<'a> {
    pub target: HitTarget,
    pub bounds: Rect,
    pub shape: HitShape,
    pub clip: Rect,
    pub origin: [f32; 2],
    pub current: [f32; 2],
    pub press_mods: PointerMods,
    pub frame: &'a FrameView,
    pub hits: &'a HitMap,
}

impl DragStart<'_> {
    pub(super) fn resolve(self) -> Option<ActiveDrag> {
        let Self {
            target,
            bounds,
            origin,
            current,
            press_mods,
            frame,
            hits,
            ..
        } = self;
        if press_mods.shift && is_marquee_selectable_target(target) {
            return promote_marquee_drag(target, bounds, origin, current, frame, hits);
        }
        let tile = resolve_tile_at(origin[0], origin[1], target, frame, hits);
        let source = match target {
            HitTarget::Macros(MacroHit::Dial(index)) if press_mods.alt => {
                Some(BindingSource::Macro(index))
            }
            _ => binding::source_for_hit(target, tile, frame),
        };
        if let Some(source) = source {
            return Some(ActiveDrag::BindControl {
                source,
                origin: bounds.center(),
                current,
                drop_target: binding::drop_target(source, current, frame, hits),
            });
        }
        match target {
            HitTarget::Arrange(_) => self.score(tile),
            HitTarget::Pattern(_) => self.material(tile),
            HitTarget::Sample(_) => self.sample(tile),
            HitTarget::Effect(EffectHit::ControlRow(_))
            | HitTarget::Rack(RackHit::ControlRow(_)) => self.control(tile),
            HitTarget::Effect(_) => self.effect(tile),
            HitTarget::Rack(_) => self.rack(tile),
            _ => self.control(tile),
        }
    }
    fn control(self, tile: Option<TileId>) -> Option<ActiveDrag> {
        let Self {
            target,
            bounds,
            origin,
            current,
            frame,
            hits,
            ..
        } = self;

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
                let norm = frame
                    .control_norm(ParamRef::Out {
                        rack,
                        param: OutParam::Gain,
                    })
                    .unwrap_or(CHANNEL_GAIN_UNITY_NORM);
                Some(ActiveDrag::Param1D {
                    kind: Param1DKind::Fader(rack),
                    axis: DragAxis::Vertical,
                    span_px: control_drag_span(bounds.h, frame.chrome.ui_scale),
                    last_pos: origin,
                    norm,
                })
            }
            HitTarget::Mixer(MixerHit::Pan(rack)) => {
                let norm = frame
                    .control_norm(ParamRef::Out {
                        rack,
                        param: OutParam::Pan,
                    })
                    .unwrap_or(0.5);
                Some(ActiveDrag::Param1D {
                    kind: Param1DKind::Pan(rack),
                    axis: DragAxis::Horizontal,
                    span_px: pan_drag_span(bounds.w, frame.chrome.ui_scale),
                    last_pos: origin,
                    norm,
                })
            }
            HitTarget::Mixer(MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Send(send_idx),
            }) => {
                let (addr, norm) = resolve_mixer_send_param_for_tile(rack, send_idx, tile, frame)?;
                Some(ActiveDrag::Param1D {
                    kind: Param1DKind::Param(addr),
                    axis: DragAxis::Horizontal,
                    span_px: control_drag_span(bounds.w, frame.chrome.ui_scale),
                    last_pos: origin,
                    norm,
                })
            }
            HitTarget::Macros(MacroHit::Dial(index)) => {
                let norm = frame
                    .control_norm(ParamRef::Macro { index })
                    .or_else(|| {
                        find_macros_view_for_tile(frame, tile)
                            .and_then(|m| m.slots.iter().find(|s| s.index == index))
                            .map(|s| s.value)
                    })
                    .unwrap_or(0.0);
                Some(ActiveDrag::Param1D {
                    kind: Param1DKind::Macro(index),
                    axis: DragAxis::Dial,
                    span_px: FADER_VERTICAL_SENSITIVITY_PX * frame.chrome.ui_scale,
                    last_pos: origin,
                    norm,
                })
            }
            HitTarget::Rack(RackHit::ControlRow(row))
            | HitTarget::Effect(EffectHit::ControlRow(row)) => {
                if let Some((kind, norm)) =
                    resolve_control_drag_target_for_tile(target, tile, frame)
                {
                    Some(ActiveDrag::Param1D {
                        kind,
                        axis: DragAxis::Dial,
                        span_px: FADER_VERTICAL_SENSITIVITY_PX * frame.chrome.ui_scale,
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
            HitTarget::Orbit(OrbitHit::PhaseHandle {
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
                    Some(OverlayView::Radial(rad)) => {
                        match rad.petals.get(index).map(|p| &p.kind) {
                            Some(RadialPetalKindView::Sculpt {
                                base_norm,
                                disabled: false,
                                ..
                            }) => *base_norm,
                            _ => return None,
                        }
                    }
                    _ => return None,
                };
                Some(ActiveDrag::Param1D {
                    kind: Param1DKind::RadialPetal(index),
                    axis: DragAxis::Horizontal,
                    span_px: control_drag_span(bounds.w, frame.chrome.ui_scale),
                    last_pos: origin,
                    norm,
                })
            }

            _ => None,
        }
    }
    fn sample(self, tile: Option<TileId>) -> Option<ActiveDrag> {
        let Self {
            target,
            bounds,
            origin,
            frame,
            hits,
            ..
        } = self;

        match target {
            HitTarget::Sample(SampleHit::ToolbarField(field_idx)) => {
                Some(ActiveDrag::SteppedControl {
                    kind: SteppedControlKind::SampleToolbar(field_idx),
                    last_pos: origin,
                    accum_px: 0.0,
                })
            }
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
                let smp = find_sample_view_for_tile(frame, tile)?;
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
    fn effect(self, tile: Option<TileId>) -> Option<ActiveDrag> {
        let Self {
            target,
            clip,
            origin,
            frame,
            ..
        } = self;
        let plot_span_x = plot_span(clip.w, HANDLE_2D_X_SENSITIVITY_PX);
        let plot_span_y = plot_span(clip.h, HANDLE_2D_Y_SENSITIVITY_PX);

        match target {
            HitTarget::Effect(EffectHit::FilterCutoffHandle) => {
                let fx = find_effect_view_for_tile(frame, tile)?;
                let addr_x = ParamRef::Effect {
                    device: fx.id,
                    param: EffectParam::Cutoff,
                };
                let addr_y = ParamRef::Effect {
                    device: fx.id,
                    param: EffectParam::Resonance,
                };
                Some(ActiveDrag::Param2D {
                    addr_x,
                    addr_y,
                    span_x_px: plot_span_x,
                    span_y_px: plot_span_y,
                    last_pos: origin,
                    norm_x: frame.control_norm(addr_x)?,
                    norm_y: frame.control_norm(addr_y)?,
                })
            }
            HitTarget::Effect(EffectHit::EqBandHandle(band)) => {
                let fx = find_effect_view_for_tile(frame, tile)?;
                let EffectVisualView::Eq { freq_high_hz, .. } = fx.visual else {
                    return None;
                };
                match band {
                    EqBandKind::Hpf => {
                        let addr = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::Hpf,
                        };
                        let span = frequency_drag_span(EffectParam::Hpf, plot_span_x, freq_high_hz);
                        Some(ActiveDrag::Param1D {
                            kind: Param1DKind::Param(addr),
                            axis: DragAxis::Horizontal,
                            span_px: span,
                            last_pos: origin,
                            norm: frame.control_norm(addr)?,
                        })
                    }
                    EqBandKind::Low => {
                        let addr = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::Low,
                        };
                        Some(ActiveDrag::Param1D {
                            kind: Param1DKind::Param(addr),
                            axis: DragAxis::Vertical,
                            span_px: plot_span_y,
                            last_pos: origin,
                            norm: frame.control_norm(addr)?,
                        })
                    }
                    EqBandKind::High => {
                        let addr = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::High,
                        };
                        Some(ActiveDrag::Param1D {
                            kind: Param1DKind::Param(addr),
                            axis: DragAxis::Vertical,
                            span_px: plot_span_y,
                            last_pos: origin,
                            norm: frame.control_norm(addr)?,
                        })
                    }
                    EqBandKind::Mid => {
                        let addr_x = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::MidFreq,
                        };
                        let addr_y = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::Mid,
                        };
                        let span =
                            frequency_drag_span(EffectParam::MidFreq, plot_span_x, freq_high_hz);
                        Some(ActiveDrag::Param2D {
                            addr_x,
                            addr_y,
                            span_x_px: span,
                            span_y_px: plot_span_y,
                            last_pos: origin,
                            norm_x: frame.control_norm(addr_x)?,
                            norm_y: frame.control_norm(addr_y)?,
                        })
                    }
                }
            }
            HitTarget::Effect(EffectHit::DynamicsThresholdHandle) => {
                let fx = find_effect_view_for_tile(frame, tile)?;
                match &fx.visual {
                    EffectVisualView::Limiter { .. } => {
                        let addr_x = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::InputDrive,
                        };
                        let addr_y = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::Ceiling,
                        };
                        Some(ActiveDrag::Param2D {
                            addr_x,
                            addr_y,
                            span_x_px: plot_span_x,
                            span_y_px: plot_span_y,
                            last_pos: origin,
                            norm_x: frame.control_norm(addr_x)?,
                            norm_y: frame.control_norm(addr_y)?,
                        })
                    }
                    _ => {
                        let addr_x = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::Threshold,
                        };
                        let addr_y = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::Ratio,
                        };
                        Some(ActiveDrag::Param2D {
                            addr_x,
                            addr_y,
                            span_x_px: plot_span_x,
                            span_y_px: plot_span_y,
                            last_pos: origin,
                            norm_x: frame.control_norm(addr_x)?,
                            norm_y: frame.control_norm(addr_y)?,
                        })
                    }
                }
            }
            HitTarget::Effect(EffectHit::DriveHandle) => {
                let fx = find_effect_view_for_tile(frame, tile)?;
                let addr_x = ParamRef::Effect {
                    device: fx.id,
                    param: EffectParam::Drive,
                };
                let addr_y = ParamRef::Effect {
                    device: fx.id,
                    param: EffectParam::Tone,
                };
                Some(ActiveDrag::Param2D {
                    addr_x,
                    addr_y,
                    span_x_px: plot_span_x,
                    span_y_px: plot_span_y,
                    last_pos: origin,
                    norm_x: frame.control_norm(addr_x)?,
                    norm_y: frame.control_norm(addr_y)?,
                })
            }

            _ => None,
        }
    }
    fn rack(self, tile: Option<TileId>) -> Option<ActiveDrag> {
        let Self {
            target,
            shape,
            clip,
            origin,
            current,
            frame,
            hits,
            ..
        } = self;
        let plot_span_x = plot_span(clip.w, HANDLE_2D_X_SENSITIVITY_PX);
        let plot_span_y = plot_span(clip.h, HANDLE_2D_Y_SENSITIVITY_PX);

        match target {
            HitTarget::Rack(RackHit::FilterHandle { module_id }) => {
                let inst = find_rack_view_for_tile(frame, tile)?;
                let rack_id = inst.rack_ref.id()?;
                let (zone, module) = resolve_rack_module_id(
                    inst,
                    module_id,
                    ModuleKindTag::Filter,
                    ModuleParam::Cutoff,
                )?;
                let addr_x = ParamRef::Module {
                    rack: rack_id,
                    zone,
                    module,
                    param: ModuleParam::Cutoff,
                };
                let addr_y = ParamRef::Module {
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
                    norm_x: frame.control_norm(addr_x)?,
                    norm_y: frame.control_norm(addr_y)?,
                })
            }
            HitTarget::Rack(RackHit::EnvPoint { module_id, stage }) => {
                let inst = find_rack_view_for_tile(frame, tile)?;
                let rack_id = inst.rack_ref.id()?;
                let (zone, module) = resolve_rack_module_id(
                    inst,
                    module_id,
                    ModuleKindTag::Env,
                    ModuleParam::Attack,
                )?;
                match stage {
                    0 | 1 => {
                        let addr = ParamRef::Module {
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
                            norm: frame.control_norm(addr)?,
                        })
                    }
                    2 => {
                        let addr_x = ParamRef::Module {
                            rack: rack_id,
                            zone,
                            module,
                            param: ModuleParam::Decay,
                        };
                        let addr_y = ParamRef::Module {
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
                            norm_x: frame.control_norm(addr_x)?,
                            norm_y: frame.control_norm(addr_y)?,
                        })
                    }
                    3 => {
                        let addr_x = ParamRef::Module {
                            rack: rack_id,
                            zone,
                            module,
                            param: ModuleParam::Release,
                        };
                        let addr_y = ParamRef::Module {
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
                            norm_x: frame.control_norm(addr_x)?,
                            norm_y: frame.control_norm(addr_y)?,
                        })
                    }
                    _ => {
                        let addr = ParamRef::Module {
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
                            norm: frame.control_norm(addr)?,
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
                let snap_target =
                    find_nearest_input_port(module_id, current, hits, frame.chrome.ui_scale);
                Some(ActiveDrag::PatchCable {
                    from_module: module_id,
                    source_pos,
                    current_pos: current,
                    snap_target,
                })
            }
            HitTarget::Rack(RackHit::ParamDial(address)) => {
                if address.is_discrete() {
                    return None;
                }
                let norm = frame.control_norm(address)?;
                Some(ActiveDrag::Param1D {
                    kind: Param1DKind::Param(address),
                    axis: DragAxis::Dial,
                    span_px: FADER_VERTICAL_SENSITIVITY_PX * frame.chrome.ui_scale,
                    last_pos: origin,
                    norm,
                })
            }

            _ => None,
        }
    }
    fn score(self, tile: Option<TileId>) -> Option<ActiveDrag> {
        let Self {
            target,
            bounds,
            origin,
            press_mods,
            frame,
            hits,
            ..
        } = self;

        match target {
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
                if let Some(arr) = find_arrange_view_for_tile(frame, tile) {
                    if arr.selected_placements.len() > 1
                        && arr.selected_placements.binary_search(&placement_id).is_ok()
                    {
                        let items = frame.interaction.selected_placements.clone();
                        if items.len() > 1 {
                            let origin_row_idx = arr
                                .lanes
                                .iter()
                                .position(|l| {
                                    l.id == lane_id
                                        || l.placements.iter().any(|p| p.id == placement_id)
                                })
                                .unwrap_or(0);
                            let origin_primary_lane_idx = arr
                                .lanes
                                .get(origin_row_idx)
                                .and_then(|r| {
                                    frame.interaction.lanes.iter().position(|&id| id == r.id)
                                })
                                .unwrap_or(0);
                            let origin_row_y = arr
                                .lanes
                                .get(origin_row_idx)
                                .and_then(|r| {
                                    hits.find_target(HitTarget::Arrange(
                                        ArrangeHit::LaneTimelineRow { lane_id: r.id },
                                    ))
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

            _ => None,
        }
    }
    fn material(self, tile: Option<TileId>) -> Option<ActiveDrag> {
        let Self {
            target,
            bounds,
            origin,
            press_mods,
            frame,
            hits,
            ..
        } = self;

        match target {
            HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
                let address = ParamRef::Node {
                    node: node_id,
                    param,
                };
                let norm = frame.control_norm(address)?;
                Some(ActiveDrag::Param1D {
                    kind: Param1DKind::Param(address),
                    axis: DragAxis::Dial,
                    span_px: FADER_VERTICAL_SENSITIVITY_PX * frame.chrome.ui_scale,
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
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, voice }) => {
                let body_bounds =
                    pattern_canvas_at(hits, origin, PatternHit::PianoRollBody).unwrap_or(bounds);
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
                    p.selected_notes.len() > 1
                        && p.selected_notes.binary_search(&(step, midi)).is_ok()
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
                        tile,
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
                    tile,
                    source: PatternNoteSource::Hit { step, midi, voice },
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
                let pattern = find_pattern_view_for_tile(frame, tile)?;
                let start_gate = match &pattern.content {
                    PatternContentView::Notes { steps, .. } => steps
                        .iter()
                        .find(|s| s.step_index == step)
                        .and_then(|s| s.voices.get(voice).map(|v| v.gate).or(Some(s.gate))),
                    _ => None,
                }
                .unwrap_or(cadence_app::view::NoteGate::DEFAULT.as_f32());
                let body = pattern_canvas_at(hits, origin, PatternHit::PianoRollBody)?;
                Some(ActiveDrag::PatternNoteGate {
                    step,
                    voice,
                    px_per_step: (body.w / pattern.page_steps.max(1) as f32).max(2.0),
                    last_pos: origin,
                    raw_gate: start_gate,
                    last_emitted_gate: start_gate,
                })
            }
            HitTarget::Pattern(PatternHit::VelocityStem { step, voice }) => {
                let start_vel = find_pattern_view_for_tile(frame, tile)
                    .and_then(|p| match &p.content {
                        PatternContentView::Notes { steps, .. } => {
                            steps.iter().find(|s| s.step_index == step).and_then(|s| {
                                s.voices.get(voice).map(|v| v.velocity).or(Some(s.velocity))
                            })
                        }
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
                let pat = find_pattern_view_for_tile(frame, tile)?;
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
                let canvas_h = pattern_canvas_at(hits, origin, PatternHit::ValueCanvas)
                    .map_or(140.0, |canvas| canvas.h.max(100.0));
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

            _ => None,
        }
    }
}
