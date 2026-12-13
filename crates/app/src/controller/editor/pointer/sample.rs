use super::*;
use crate::sample_deck::SampleRegion;

/// Sample commands dispatched through [`App::apply_pointer_op`].
#[derive(Clone, Debug, PartialEq)]
pub enum SampleOp {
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
    SetSampleCursor {
        frame: usize,
    },
    SelectSampleSlice {
        index: usize,
    },
    SelectSampleToolbar(usize),
    ResetSampleToolbar {
        field_idx: usize,
    },
    OpenSampleToolbarValueInput {
        field_idx: usize,
    },
    CycleSampleLoopMode,
    ToggleSampleSnapZero,
    WriteSampleRiffMetadata,
    SampleSliceOrKitAction,
    BrowseSamples,
    OpenWaveEditor {
        x: f32,
        y: f32,
    },
}

impl SampleOp {
    pub(super) fn dispatch(
        self,
        app: &mut App,
        rack: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let target = (rack, zone, module);
        match self {
            Self::OpenWaveEditor { x, y } => {
                app.open_radial(
                    RadialTarget::Sample {
                        rack_id: rack,
                        zone_id: zone,
                        module_id: module,
                        slice_index: None,
                    },
                    RadialOrigin::Pointer { x, y },
                );
                Ok(Outcome::default())
            }
            Self::SetSampleCrop { start, end } => {
                Self::drag_sample_region(app, target, SampleRegion::Crop, start, end)
            }
            Self::SetSampleLoop { start, end } => {
                Self::drag_sample_region(app, target, SampleRegion::Loop, start, end)
            }
            Self::MoveSampleSlice { index, frame } => {
                Self::move_sample_slice(app, target, index, frame)
            }
            Self::NudgeSampleToolbar { field_idx, delta } => {
                if app
                    .editor
                    .workspace
                    .select_sample_field(field_idx)
                    .is_some()
                {
                    return app.nudge_sample_deck(
                        target,
                        delta,
                        false,
                        app.input().drag().is_active(),
                    );
                }
                Ok(Outcome::default())
            }
            Self::SetSampleCursor { frame } => {
                app.seek_sample_frame(target, frame);
                Ok(Outcome::default())
            }
            Self::SelectSampleSlice { index } => {
                app.seek_sample_slice(target, index);
                Ok(Outcome::default())
            }
            Self::SelectSampleToolbar(index) => {
                if let Some(field) = app.editor.workspace.select_sample_field(index) {
                    app.set_status(format!("Sample toolbar · {}", field.label()));
                }
                Ok(Outcome::default())
            }
            Self::ResetSampleToolbar { field_idx } => {
                if app
                    .editor
                    .workspace
                    .select_sample_field(field_idx)
                    .is_some()
                {
                    return app.reset_sample_deck(target);
                }
                Ok(Outcome::default())
            }
            Self::OpenSampleToolbarValueInput { field_idx } => {
                if let Some(field) = app.editor.workspace.select_sample_field(field_idx) {
                    return app.begin_sample_toolbar_value_input(field);
                }
                Ok(Outcome::default())
            }
            Self::CycleSampleLoopMode => {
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
                app.apply_write_sample_riff_metadata(rack, zone, module)
            }
            Self::SampleSliceOrKitAction => {
                if app.active_sample_marker(rack, zone, module).is_some() {
                    app.open_slice_to_kit_picker(rack, zone, module)
                } else {
                    app.auto_slice_transients(rack, zone, module)
                }
            }
            Self::BrowseSamples => app.sample_deck_browse_assign(target),
        }
    }

    fn drag_sample_region(
        app: &mut App,
        (rack, zone, module): (Id, u16, u16),
        region: SampleRegion,
        start: Option<usize>,
        end: Option<usize>,
    ) -> Result<Outcome> {
        let key = app
            .input()
            .drag()
            .key(CoalesceKey::SampleRegion { rack, zone, module });
        app.adjust_sample_region((rack, zone, module), region, start, end, key)
    }

    fn move_sample_slice(
        app: &mut App,
        (rack, zone, module): (Id, u16, u16),
        index: usize,
        frame: usize,
    ) -> Result<Outcome> {
        let snap_zero = !app.input().drag().is_active();
        let key = app.input().drag().key(CoalesceKey::SampleSliceMove {
            rack,
            zone,
            module,
            index,
        });
        app.move_sample_slice_to_frame(
            rack,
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
