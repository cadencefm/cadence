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
                app.seek_sample_frame(frame);
                Ok(Outcome::default())
            }
            Self::SelectSampleSlice { index } => {
                app.seek_sample_slice(index);
                Ok(Outcome::default())
            }
            Self::SelectSampleToolbar(index) => {
                if let Some(field) = app.workspace.select_sample_field(index) {
                    app.feedback
                        .show(format!("Sample toolbar · {}", field.label()));
                }
                Ok(Outcome::default())
            }
            Self::ResetSampleToolbar { field_idx } => {
                if app.workspace.select_sample_field(field_idx).is_some() {
                    return app.reset_sample_deck_focused();
                }
                Ok(Outcome::default())
            }
            Self::OpenSampleToolbarValueInput { field_idx } => {
                if let Some(field) = app.workspace.select_sample_field(field_idx) {
                    return app.begin_sample_toolbar_value_input(field);
                }
                Ok(Outcome::default())
            }
            Self::CycleSampleLoopMode => {
                let Some((rack, zone, module)) = app.focused_sample_target() else {
                    return Ok(Outcome::default());
                };
                let Some(sampler) = app.sampler_module_at(rack, zone, module) else {
                    return Ok(Outcome::default());
                };
                let next = sampler.loop_mode.cycle(1);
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
            Self::ToggleSampleSnapZero => Ok(app.toggle_sample_snap()),
            Self::WriteSampleRiffMetadata => {
                let Some((rack, zone, module)) = app.focused_sample_target() else {
                    return Ok(Outcome::default());
                };
                app.apply_write_sample_riff_metadata(rack, zone, module)
            }
            Self::SampleSliceOrKitAction => {
                let Some((rack, zone, module)) = app.focused_sample_target() else {
                    return Ok(Outcome::default());
                };
                let has_slices = app
                    .sampler_module_at(rack, zone, module)
                    .is_some_and(|s| !s.slices.is_empty());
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
