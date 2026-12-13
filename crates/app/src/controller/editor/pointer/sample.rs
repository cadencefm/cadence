use super::*;
use crate::sample_deck::SampleRegion;

/// Sample commands dispatched through [`App::apply`].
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
    pub(super) fn resolve(
        self,
        playback: &Playback,
        assets: &AssetCatalogs,
        workspace: &mut crate::workspace::Workspace,
        key: cadence_core::rack::ModuleSampleKey,
        drag: PointerDragSession,
    ) -> Result<Reply> {
        use crate::sample_deck::{assign_sample, SampleEdit, SampleLens};
        let document = playback.document();
        let cadence_core::rack::ModuleSampleKey {
            rack_id: rack,
            zone_id: zone,
            module_id: module,
        } = key;
        let lens = |w| SampleLens::new(document, w, assets, key);
        Ok(match self {
            Self::OpenWaveEditor { x, y } => Reply::command(OverlayOp::OpenRadial {
                target: RadialTarget::Sample {
                    rack_id: rack,
                    zone_id: zone,
                    module_id: module,
                    slice_index: None,
                },
                anchor_x: x,
                anchor_y: y,
            }),
            Self::SetSampleCrop { start, end } => {
                lens(workspace)?.adjust_sample_region(SampleRegion::Crop, start, end, drag)
            }
            Self::SetSampleLoop { start, end } => {
                lens(workspace)?.adjust_sample_region(SampleRegion::Loop, start, end, drag)
            }
            Self::MoveSampleSlice { index, frame } => Reply::SampleEdit(SampleEdit::Marker {
                target: key,
                index,
                frame,
                gesture: crate::controller::dispatch::SliceGesture::Pointer,
            }),
            Self::SetSampleCursor { frame } => workspace.seek_media(document, assets, key, frame),
            Self::SelectSampleSlice { index } => {
                let Some(marker) = crate::param_ops::sampler_module(document.project(), key)
                    .and_then(|s| s.slices.get(index))
                else {
                    return Ok(Reply::Done);
                };
                workspace.seek_media(document, assets, key, marker.frame)
            }
            Self::SelectSampleToolbar(index) => workspace
                .select_sample_field(index)
                .map_or(Reply::Done, |field| {
                    Reply::Message(format!("Sample toolbar · {}", field.label()))
                }),
            Self::ResetSampleToolbar { field_idx } => {
                if workspace.select_sample_field(field_idx).is_none() {
                    return Ok(Reply::Done);
                }
                lens(workspace)?.reset()
            }
            Self::NudgeSampleToolbar { field_idx, delta } => {
                if workspace.select_sample_field(field_idx).is_none() {
                    return Ok(Reply::Done);
                }
                lens(workspace)?.nudge(delta, false, drag.is_active())?
            }
            Self::OpenSampleToolbarValueInput { field_idx } => {
                let Some(field) = workspace.select_sample_field(field_idx) else {
                    return Ok(Reply::Done);
                };
                value_editor::Fields::new(playback, workspace, assets)
                    .begin_sample_toolbar_value_input(field)?
            }
            Self::CycleSampleLoopMode => lens(workspace)?.cycle_loop(),
            Self::ToggleSampleSnapZero => Reply::SampleSetting(
                crate::workspace::SampleSetting::SnapZero(!workspace.sample().snap_zero()),
            ),
            Self::WriteSampleRiffMetadata => Reply::command(StudioCommand::Sample {
                target: key,
                command: SampleCommand::WriteMetadata,
            }),
            Self::SampleSliceOrKitAction => {
                let command = if workspace
                    .active_sample_marker(
                        Parameters::for_edit(playback, assets, workspace.arrange().step),
                        key,
                    )
                    .is_some()
                {
                    SampleCommand::BuildKit
                } else {
                    SampleCommand::DetectHits
                };
                Reply::command(StudioCommand::Sample {
                    target: key,
                    command,
                })
            }
            Self::BrowseSamples => assign_sample(key),
        })
    }
}
