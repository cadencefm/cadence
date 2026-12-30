//! Resolve a pointer press into a typed gesture using only the rendered tile.
use super::drag::resolve_tile_drop_target;
use super::marquee::promote_marquee_drag;
use super::*;
use crate::decks::pattern::pattern_step_width;

fn pattern_voice(
    view: &PatternDeckView,
    step: usize,
    voice: usize,
) -> Option<&cadence_app::view::PatternVoiceView> {
    let PatternContentView::Notes { steps, .. } = &view.content else {
        return None;
    };
    steps
        .get(step.checked_sub(view.page_start)?)?
        .voices
        .get(voice)
}

pub(super) struct DragStart<'a> {
    pub timeline: Option<&'a TimelineOrigin>,
    pub target: HitTarget,
    pub bounds: Rect,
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
            return Some(ActiveDrag::Workspace(WorkspaceDrag::BindControl {
                source,
                origin: bounds.center(),
                current,
                drop_target: binding::drop_target(source, current, frame, hits),
            }));
        }
        match target {
            HitTarget::Arrange(_) | HitTarget::Orbit(_) => self.score(tile),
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
                Some(ActiveDrag::Workspace(WorkspaceDrag::SplitGutter {
                    split_id,
                    axis: resolved_axis,
                    split_bounds,
                    last_ratio: f32::NAN,
                }))
            }
            HitTarget::Chrome(ChromeHit::TileHeader(src)) => {
                let drop_target = resolve_tile_drop_target(src, current, hits);
                Some(ActiveDrag::Workspace(WorkspaceDrag::TileHeaderDock {
                    src,
                    current_pos: current,
                    drop_target,
                }))
            }
            HitTarget::Mixer(MixerHit::Fader(rack)) => {
                let norm = frame
                    .control_norm(ParamRef::Out {
                        rack,
                        param: OutParam::Gain,
                    })
                    .unwrap_or(CHANNEL_GAIN_UNITY_NORM);
                Some(ActiveDrag::Control(ControlDrag::Param1D {
                    kind: Param1DKind::Fader(rack),
                    axis: DragAxis::Vertical,
                    span_px: control_drag_span(bounds.h, frame.chrome.ui_scale),
                    last_pos: origin,
                    norm,
                }))
            }
            HitTarget::Mixer(MixerHit::Pan(rack)) => {
                let norm = frame
                    .control_norm(ParamRef::Out {
                        rack,
                        param: OutParam::Pan,
                    })
                    .unwrap_or(0.5);
                Some(ActiveDrag::Control(ControlDrag::Param1D {
                    kind: Param1DKind::Pan(rack),
                    axis: DragAxis::Horizontal,
                    span_px: pan_drag_span(bounds.w, frame.chrome.ui_scale),
                    last_pos: origin,
                    norm,
                }))
            }
            HitTarget::Mixer(MixerHit::DetailRow {
                rack,
                slot: MixerSlot::Send(send_idx),
            }) => {
                let (addr, norm) = resolve_mixer_send_param_for_tile(rack, send_idx, tile, frame)?;
                Some(ActiveDrag::Control(ControlDrag::Param1D {
                    kind: Param1DKind::Param(addr),
                    axis: DragAxis::Horizontal,
                    span_px: control_drag_span(bounds.w, frame.chrome.ui_scale),
                    last_pos: origin,
                    norm,
                }))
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
                Some(ActiveDrag::Control(ControlDrag::Param1D {
                    kind: Param1DKind::Macro(index),
                    axis: DragAxis::Dial,
                    span_px: FADER_VERTICAL_SENSITIVITY_PX * frame.chrome.ui_scale,
                    last_pos: origin,
                    norm,
                }))
            }
            HitTarget::Rack(RackHit::ControlRow(row))
            | HitTarget::Effect(EffectHit::ControlRow(row)) => {
                if let Some((kind, norm)) =
                    resolve_control_drag_target_for_tile(target, tile, frame)
                {
                    Some(ActiveDrag::Control(ControlDrag::Param1D {
                        kind,
                        axis: DragAxis::Dial,
                        span_px: FADER_VERTICAL_SENSITIVITY_PX * frame.chrome.ui_scale,
                        last_pos: origin,
                        norm,
                    }))
                } else if find_control_view_for_tile(target, tile, frame)
                    .is_some_and(|c| !c.is_chain_item && c.steppable)
                {
                    Some(ActiveDrag::Control(ControlDrag::SteppedControl {
                        kind: SteppedControlKind::ControlRow(row),
                        last_pos: origin,
                        accum_px: 0.0,
                    }))
                } else {
                    None
                }
            }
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
                Some(ActiveDrag::Control(ControlDrag::Param1D {
                    kind: Param1DKind::RadialPetal {
                        stamp: frame.overlay_stamp.clone()?,
                        index,
                    },
                    axis: DragAxis::Horizontal,
                    span_px: control_drag_span(bounds.w, frame.chrome.ui_scale),
                    last_pos: origin,
                    norm,
                }))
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

        let tile = tile?;
        let source = frame.lens_source(tile)?;
        let HitTarget::Sample(hit) = target else {
            return None;
        };
        let view = find_sample_view_for_tile(frame, Some(tile))?;
        let (kind, start_frame) = match hit {
            SampleHit::ToolbarField(field_idx) => {
                return Some(ActiveDrag::Control(ControlDrag::SteppedControl {
                    kind: SteppedControlKind::SampleToolbar { source, field_idx },
                    last_pos: origin,
                    accum_px: 0.0,
                }))
            }
            SampleHit::WaveformCanvas | SampleHit::MinimapCanvas => {
                return Some(ActiveDrag::Sample(SampleDrag::CursorScrub {
                    source,
                    bounds,
                    full_range: hit == SampleHit::MinimapCanvas,
                    last_frame: None,
                }))
            }
            SampleHit::CropStart => (SampleMarkerKind::CropStart, view.sample_start),
            SampleHit::CropEnd => (SampleMarkerKind::CropEnd, view.sample_end),
            SampleHit::LoopStart => (SampleMarkerKind::LoopStart, view.loop_start),
            SampleHit::LoopEnd => (SampleMarkerKind::LoopEnd, view.loop_end),
            SampleHit::SliceFlag(index) => {
                let marker = view.slices.iter().find(|s| s.marker_index == index)?;
                (SampleMarkerKind::Slice(index), marker.frame)
            }
            _ => return None,
        };
        let axis = WaveformAxis::capture(hits, tile, view)?;
        Some(ActiveDrag::Sample(SampleDrag::Marker {
            source,
            kind,
            frames_per_px: axis.frames_per_px(),
            total_frames: view.total_frames,
            last_pos: origin,
            accum_frame: start_frame as f64,
            last_sent: start_frame,
        }))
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
                Some(ActiveDrag::Control(ControlDrag::Param2D {
                    addr_x,
                    addr_y,
                    span_x_px: plot_span_x,
                    span_y_px: plot_span_y,
                    last_pos: origin,
                    norm_x: frame.control_norm(addr_x)?,
                    norm_y: frame.control_norm(addr_y)?,
                }))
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
                        Some(ActiveDrag::Control(ControlDrag::Param1D {
                            kind: Param1DKind::Param(addr),
                            axis: DragAxis::Horizontal,
                            span_px: span,
                            last_pos: origin,
                            norm: frame.control_norm(addr)?,
                        }))
                    }
                    EqBandKind::Low => {
                        let addr = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::Low,
                        };
                        Some(ActiveDrag::Control(ControlDrag::Param1D {
                            kind: Param1DKind::Param(addr),
                            axis: DragAxis::Vertical,
                            span_px: plot_span_y,
                            last_pos: origin,
                            norm: frame.control_norm(addr)?,
                        }))
                    }
                    EqBandKind::High => {
                        let addr = ParamRef::Effect {
                            device: fx.id,
                            param: EffectParam::High,
                        };
                        Some(ActiveDrag::Control(ControlDrag::Param1D {
                            kind: Param1DKind::Param(addr),
                            axis: DragAxis::Vertical,
                            span_px: plot_span_y,
                            last_pos: origin,
                            norm: frame.control_norm(addr)?,
                        }))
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
                        Some(ActiveDrag::Control(ControlDrag::Param2D {
                            addr_x,
                            addr_y,
                            span_x_px: span,
                            span_y_px: plot_span_y,
                            last_pos: origin,
                            norm_x: frame.control_norm(addr_x)?,
                            norm_y: frame.control_norm(addr_y)?,
                        }))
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
                        Some(ActiveDrag::Control(ControlDrag::Param2D {
                            addr_x,
                            addr_y,
                            span_x_px: plot_span_x,
                            span_y_px: plot_span_y,
                            last_pos: origin,
                            norm_x: frame.control_norm(addr_x)?,
                            norm_y: frame.control_norm(addr_y)?,
                        }))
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
                        Some(ActiveDrag::Control(ControlDrag::Param2D {
                            addr_x,
                            addr_y,
                            span_x_px: plot_span_x,
                            span_y_px: plot_span_y,
                            last_pos: origin,
                            norm_x: frame.control_norm(addr_x)?,
                            norm_y: frame.control_norm(addr_y)?,
                        }))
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
                Some(ActiveDrag::Control(ControlDrag::Param2D {
                    addr_x,
                    addr_y,
                    span_x_px: plot_span_x,
                    span_y_px: plot_span_y,
                    last_pos: origin,
                    norm_x: frame.control_norm(addr_x)?,
                    norm_y: frame.control_norm(addr_y)?,
                }))
            }

            _ => None,
        }
    }
    fn rack(self, tile: Option<TileId>) -> Option<ActiveDrag> {
        let Self {
            target,
            clip,
            origin,
            current,
            frame,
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
                Some(ActiveDrag::Control(ControlDrag::Param2D {
                    addr_x,
                    addr_y,
                    span_x_px: plot_span_x,
                    span_y_px: plot_span_y,
                    last_pos: origin,
                    norm_x: frame.control_norm(addr_x)?,
                    norm_y: frame.control_norm(addr_y)?,
                }))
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
                        Some(ActiveDrag::Control(ControlDrag::Param1D {
                            kind: Param1DKind::Param(addr),
                            axis: DragAxis::Horizontal,
                            span_px: plot_span_x,
                            last_pos: origin,
                            norm: frame.control_norm(addr)?,
                        }))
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
                        Some(ActiveDrag::Control(ControlDrag::Param2D {
                            addr_x,
                            addr_y,
                            span_x_px: plot_span_x,
                            span_y_px: plot_span_y,
                            last_pos: origin,
                            norm_x: frame.control_norm(addr_x)?,
                            norm_y: frame.control_norm(addr_y)?,
                        }))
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
                        Some(ActiveDrag::Control(ControlDrag::Param2D {
                            addr_x,
                            addr_y,
                            span_x_px: plot_span_x,
                            span_y_px: plot_span_y,
                            last_pos: origin,
                            norm_x: frame.control_norm(addr_x)?,
                            norm_y: frame.control_norm(addr_y)?,
                        }))
                    }
                    _ => {
                        let addr = ParamRef::Module {
                            rack: rack_id,
                            zone,
                            module,
                            param: ModuleParam::Release,
                        };
                        Some(ActiveDrag::Control(ControlDrag::Param1D {
                            kind: Param1DKind::Param(addr),
                            axis: DragAxis::Horizontal,
                            span_px: plot_span_x,
                            last_pos: origin,
                            norm: frame.control_norm(addr)?,
                        }))
                    }
                }
            }
            HitTarget::Rack(RackHit::PatchbayPort {
                module_id,
                is_output: true,
                ..
            }) => Some(ActiveDrag::PatchCable(patch::PatchCableDrag::new(
                frame.lens_source(tile?)?,
                module_id,
                current,
            ))),
            HitTarget::Rack(RackHit::ParamDial(address)) => {
                if address.is_discrete() {
                    return None;
                }
                let norm = frame.control_norm(address)?;
                Some(ActiveDrag::Control(ControlDrag::Param1D {
                    kind: Param1DKind::Param(address),
                    axis: DragAxis::Dial,
                    span_px: FADER_VERTICAL_SENSITIVITY_PX * frame.chrome.ui_scale,
                    last_pos: origin,
                    norm,
                }))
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

        let tile = tile?;
        let promote = |drag| Some(ActiveDrag::Score(self.timeline?.clone(), drag));
        match target {
            HitTarget::Orbit(OrbitHit::PhaseHandle {
                placement_id,
                cycle_steps,
                center_x_bits,
                center_y_bits,
            }) => promote(ScoreDrag::OrbitPhase {
                placement_id,
                cycle_steps: cycle_steps.max(1),
                center: [f32::from_bits(center_x_bits), f32::from_bits(center_y_bits)],
                last_sent: None,
            }),
            HitTarget::Arrange(ArrangeHit::Ruler) => promote(ScoreDrag::RulerScrub {
                tile,
                bounds,
                last_step: None,
            }),
            HitTarget::Arrange(ArrangeHit::Placement {
                lane_id,
                placement_id,
                start_step,
                ..
            }) => {
                let px_per_step = arrange_px_per_step(hits, tile, frame)?;
                if let Some(arr) = find_arrange_view_for_tile(frame, Some(tile)) {
                    if let Some(items) = arr.drag_group(placement_id, start_step) {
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
                            .and_then(|r| frame.interaction.lanes.iter().position(|&id| id == r.id))
                            .unwrap_or(0);
                        let origin_row_y = arr
                            .lanes
                            .get(origin_row_idx)
                            .and_then(|r| {
                                score_bounds(
                                    hits,
                                    tile,
                                    ArrangeHit::LaneTimelineRow { lane_id: r.id },
                                )
                            })
                            .map(|bounds| bounds.y);
                        return promote(ScoreDrag::MultiPlacement {
                            tile,
                            items: items.to_vec(),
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
                promote(ScoreDrag::Placement {
                    tile,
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
            }) => promote(ScoreDrag::Placement {
                tile,
                lane_id,
                placement_id,
                resize: true,
                duplicate_on_drop: false,
                origin_step: start_step,
                px_per_step: arrange_px_per_step(hits, tile, frame)?,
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

        let promote = |drag| Some(ActiveDrag::Material(self.timeline?.clone(), drag));
        match target {
            HitTarget::Pattern(PatternHit::TransformDial { node_id, param }) => {
                let address = ParamRef::Node {
                    node: node_id,
                    param,
                };
                let norm = frame.control_norm(address)?;
                Some(ActiveDrag::Control(ControlDrag::Param1D {
                    kind: Param1DKind::Param(address),
                    axis: DragAxis::Dial,
                    span_px: FADER_VERTICAL_SENSITIVITY_PX * frame.chrome.ui_scale,
                    last_pos: origin,
                    norm,
                }))
            }
            HitTarget::Pattern(PatternHit::PianoRollBody) => {
                let pat = find_pattern_view_for_tile(frame, tile)?;
                if !pattern_view_can_edit_notes(pat) {
                    return None;
                }
                let step = pattern_step_at_x(bounds, origin[0], pat);
                let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                let midi = pattern_midi_at_y(bounds, origin[1], pat, v_zoom, pitch_scroll)?;
                promote(MaterialDrag::PaintNote {
                    step,
                    midi,
                    origin_x: origin[0],
                    step_w: pattern_step_width(bounds, pat),
                    last_gate: f32::NAN,
                })
            }
            HitTarget::Pattern(PatternHit::StepRuler) => promote(MaterialDrag::RulerScrub {
                tile,
                bounds,
                last_step: None,
            }),
            HitTarget::Pattern(PatternHit::NoteBar { step, midi, voice }) => {
                let body_bounds = pattern_canvas_at(hits, origin, PatternHit::PianoRollBody)?;
                let pat = find_pattern_view_for_tile(frame, tile)?;
                let (v_zoom, pitch_scroll) = pattern_slot_zoom_scroll(frame, tile);
                let rows = crate::decks::pattern::PianoRollPitchLayout::from_view(
                    body_bounds,
                    pat,
                    v_zoom,
                    pitch_scroll,
                )?;
                let grip = |held: &dyn Fn(usize, u8, usize) -> bool| {
                    let notes = hits.entries().iter().filter(|entry| {
                        matches!(entry.target, HitTarget::Pattern(PatternHit::NoteBar { step, midi, voice })
                            if held(step, midi, voice))
                            && !HitShape::Rect(entry.bounds.intersect(body_bounds)).is_empty()
                    });
                    RollGrip::new(
                        body_bounds,
                        pat,
                        &rows,
                        notes.map(|entry| entry.bounds).collect(),
                    )
                };
                let grab_step = pattern_unclamped_step_at_x(body_bounds, origin[0], pat);
                if pat.selected_notes.len() > 1
                    && pat.selected_notes.binary_search(&(step, midi)).is_ok()
                {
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
                    return promote(MaterialDrag::MultiNote {
                        tile,
                        origin_step: grab_step,
                        origin_midi: midi,
                        bounds_step: (min_s, max_s),
                        bounds_midi: (min_m, max_m),
                        period: pat.period.max(1),
                        applied_delta: (0, 0),
                        duplicate_on_drop: press_mods.alt,
                        grip: grip(&|step, midi, _| {
                            pat.selected_notes.binary_search(&(step, midi)).is_ok()
                        }),
                    });
                }
                promote(MaterialDrag::Note {
                    tile,
                    source: PatternNoteSource::Hit { step, midi, voice },
                    grab_step,
                    cur_step: step,
                    cur_midi: midi,
                    origin_step: step,
                    origin_midi: midi,
                    duplicate_on_drop: press_mods.alt,
                    grip: grip(&|s, m, v| (s, m, v) == (step, midi, voice)),
                })
            }
            HitTarget::Pattern(PatternHit::NoteResizeRight { step, voice, .. }) => {
                let pattern = find_pattern_view_for_tile(frame, tile)?;
                let start_gate = pattern_voice(pattern, step, voice)?.gate;
                let body = pattern_canvas_at(hits, origin, PatternHit::PianoRollBody)?;
                promote(MaterialDrag::NoteGate {
                    step,
                    voice,
                    px_per_step: pattern_step_width(body, pattern),
                    last_pos: origin,
                    raw_gate: start_gate,
                    last_emitted_gate: start_gate,
                })
            }
            HitTarget::Pattern(PatternHit::VelocityStem { step, voice }) => {
                let pattern = find_pattern_view_for_tile(frame, tile)?;
                let start_vel = pattern_voice(pattern, step, voice)?.velocity;
                promote(MaterialDrag::Velocity {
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
                    ..
                } = &pat.content
                else {
                    return None;
                };
                let relative = index.checked_sub(pat.page_start)? as f64;
                let point = points
                    .binary_search_by(|(step, _)| step.total_cmp(&relative))
                    .ok()?;
                let canvas = pattern_canvas_at(hits, bounds.center(), PatternHit::ValueCanvas)?;
                promote(MaterialDrag::ValuePoint {
                    index,
                    unit: *unit,
                    range: *range,
                    span_px: canvas.h,
                    last_pos: origin,
                    value: points[point].1,
                })
            }
            HitTarget::Pattern(PatternHit::ValueCanvas) => promote(MaterialDrag::ValueCanvas {
                tile,
                bounds,
                last_painted: None,
            }),

            _ => None,
        }
    }
}
