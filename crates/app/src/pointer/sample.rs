use super::*;

/// Sample commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum SampleOp {
    SetSampleCursor { frame: usize },
    SelectSampleSlice { index: usize },
    SelectSampleToolbar(usize),
    ResetSampleToolbar { field_idx: usize },
    OpenSampleToolbarValueInput { field_idx: usize },
    CycleSampleLoopMode,
    ToggleSampleSnapZero,
    WriteSampleRiffMetadata,
    SampleSliceOrKitAction,
    BrowseSamples,
}

impl SampleOp {
    pub(super) fn dispatch(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::SetSampleCursor { frame } => {
                if let Some((inst, zone, module)) = app
                    .focused_sample_target()
                    .or_else(|| app.resolve_sample_deck_target())
                {
                    if let Some(sample) = app.loaded_sample_for(inst, zone, module) {
                        if sample.frames > 0 {
                            let clamped = frame.min(sample.frames - 1);
                            app.workspace.sample_mut().cursor_frame = clamped;
                            let (vs, _) = sample_deck_window(
                                clamped,
                                sample.frames,
                                app.workspace.sample().zoom,
                                app.workspace.sample().view_start_frame,
                            );
                            app.workspace.sample_mut().view_start_frame = vs;
                            app.update_sample_deck_status(inst, zone, module);
                            return Ok(Outcome::default());
                        }
                    }
                }
                app.workspace.sample_mut().cursor_frame = frame;
                Ok(Outcome::default())
            }
            Self::SelectSampleSlice { index } => {
                let Some((inst, zone, module)) = app
                    .focused_sample_target()
                    .or_else(|| app.resolve_sample_deck_target())
                else {
                    return Ok(Outcome::default());
                };
                let Some(slice_frame) = app
                    .sampler_module_at(inst, zone, module)
                    .and_then(|s| s.slices.get(index))
                    .map(|s| s.frame)
                else {
                    return Ok(Outcome::default());
                };
                let frames = app
                    .loaded_sample_for(inst, zone, module)
                    .map_or(0, |s| s.frames);
                let clamped = if frames > 0 {
                    slice_frame.min(frames - 1)
                } else {
                    slice_frame
                };
                app.workspace.sample_mut().cursor_frame = clamped;
                if frames > 0 {
                    let (vs, _) = sample_deck_window(
                        clamped,
                        frames,
                        app.workspace.sample().zoom,
                        app.workspace.sample().view_start_frame,
                    );
                    app.workspace.sample_mut().view_start_frame = vs;
                }
                app.update_sample_deck_status(inst, zone, module);
                Ok(Outcome::default())
            }
            Self::SelectSampleToolbar(index) => {
                if let Some(&field) = SampleToolbarField::ALL.get(index) {
                    app.workspace.sample_mut().toolbar_field = field;
                    app.status = format!("Sample toolbar · {}", field.label());
                }
                Ok(Outcome::default())
            }
            Self::ResetSampleToolbar { field_idx } => {
                if let Some(&field) = SampleToolbarField::ALL.get(field_idx) {
                    app.workspace.sample_mut().toolbar_field = field;
                    return app.reset_sample_deck_focused();
                }
                Ok(Outcome::default())
            }
            Self::OpenSampleToolbarValueInput { field_idx } => {
                if let Some(&field) = SampleToolbarField::ALL.get(field_idx) {
                    app.workspace.sample_mut().toolbar_field = field;
                    return app.begin_sample_toolbar_value_input(field);
                }
                Ok(Outcome::default())
            }
            Self::CycleSampleLoopMode => {
                let Some((rack, zone, module)) = app
                    .focused_sample_target()
                    .or_else(|| app.resolve_sample_deck_target())
                else {
                    return Ok(Outcome::default());
                };
                use cadence_core::sampler::SampleLoopMode;
                let cur = app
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
                app.apply_set_sampler_region(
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
            Self::ToggleSampleSnapZero => {
                app.workspace.sample_mut().snap_zero = !app.workspace.sample().snap_zero;
                app.status = format!(
                    "Sample zero-crossing snap → {}",
                    if app.workspace.sample().snap_zero {
                        "ON"
                    } else {
                        "OFF"
                    }
                );
                Ok(Outcome::default())
            }
            Self::WriteSampleRiffMetadata => {
                let Some((rack, zone, module)) = app
                    .focused_sample_target()
                    .or_else(|| app.resolve_sample_deck_target())
                else {
                    return Ok(Outcome::default());
                };
                app.apply_write_sample_riff_metadata(rack, zone, module)
            }
            Self::SampleSliceOrKitAction => {
                let Some((rack, zone, module)) = app
                    .focused_sample_target()
                    .or_else(|| app.resolve_sample_deck_target())
                else {
                    return Ok(Outcome::default());
                };
                let has_slices = app
                    .voice_patch(rack)
                    .and_then(|p| p.zone(zone))
                    .and_then(|z| z.module(module))
                    .is_some_and(|m| match &m.kind {
                        ModuleKind::Sampler(s) => !s.slices.is_empty(),
                        _ => false,
                    });
                if has_slices {
                    app.open_slice_to_kit_picker(rack, zone, module)
                } else {
                    app.auto_slice_transients(rack, zone, module)
                }
            }
            Self::BrowseSamples => app.browse_samples(),
        }
    }
}
