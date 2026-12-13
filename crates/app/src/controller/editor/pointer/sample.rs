use super::*;
use crate::sample_deck::SampleRegion;

/// Sample commands dispatched through [`App::pointer_lens`].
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
    ) -> Result<crate::sample_deck::SampleOutcome> {
        use crate::sample_deck::{assign_sample, SampleEdit, SampleLens, SampleOutcome};
        let document = playback.document();
        let cadence_core::rack::ModuleSampleKey {
            rack_id: rack,
            zone_id: zone,
            module_id: module,
        } = key;
        let lens = |w| SampleLens::new(document, w, assets, key);
        Ok(match self {
            Self::OpenWaveEditor { x, y } => SampleOutcome::OpenRadial {
                target: RadialTarget::Sample {
                    rack_id: rack,
                    zone_id: zone,
                    module_id: module,
                    slice_index: None,
                },
                origin: RadialOrigin::Pointer { x, y },
            },
            Self::SetSampleCrop { start, end } => SampleOutcome::SampleEdit(
                lens(workspace)?.adjust_sample_region(SampleRegion::Crop, start, end, drag),
            ),
            Self::SetSampleLoop { start, end } => SampleOutcome::SampleEdit(
                lens(workspace)?.adjust_sample_region(SampleRegion::Loop, start, end, drag),
            ),
            Self::MoveSampleSlice { index, frame } => {
                SampleOutcome::SampleEdit(SampleEdit::Marker {
                    target: key,
                    index,
                    frame,
                    gesture: crate::controller::dispatch::SliceGesture::Pointer,
                })
            }
            Self::SetSampleCursor { frame } => workspace
                .seek_media(document, assets, key, frame)
                .map_or(SampleOutcome::Done, SampleOutcome::Message),
            Self::SelectSampleSlice { index } => {
                let Some(marker) = crate::param_ops::sampler_module(document.project(), key)
                    .and_then(|s| s.slices.get(index))
                else {
                    return Ok(SampleOutcome::Done);
                };
                workspace
                    .seek_media(document, assets, key, marker.frame)
                    .map_or(SampleOutcome::Done, SampleOutcome::Message)
            }
            Self::SelectSampleToolbar(index) => workspace
                .select_sample_field(index)
                .map_or(SampleOutcome::Done, |field| {
                    SampleOutcome::Message(format!("Sample toolbar · {}", field.label()))
                }),
            Self::ResetSampleToolbar { field_idx } => {
                if workspace.select_sample_field(field_idx).is_none() {
                    return Ok(SampleOutcome::Done);
                }
                lens(workspace)?.reset()
            }
            Self::NudgeSampleToolbar { field_idx, delta } => {
                if workspace.select_sample_field(field_idx).is_none() {
                    return Ok(SampleOutcome::Done);
                }
                lens(workspace)?.nudge(delta, false, drag.is_active())?
            }
            Self::OpenSampleToolbarValueInput { field_idx } => {
                let Some(field) = workspace.select_sample_field(field_idx) else {
                    return Ok(SampleOutcome::Done);
                };
                match value_editor::Fields::new(playback, workspace, assets)
                    .begin_sample_toolbar_value_input(field)?
                {
                    value_editor::SampleInputStart::Prompt(p) => {
                        SampleOutcome::Prompt(p.input, p.status)
                    }
                    value_editor::SampleInputStart::Browse(target) => SampleOutcome::Browse(target),
                    value_editor::SampleInputStart::SampleSetting(s) => {
                        SampleOutcome::SampleSetting(s)
                    }
                }
            }
            Self::CycleSampleLoopMode => {
                SampleOutcome::Author(Box::new(lens(workspace)?.cycle_loop().into()))
            }
            Self::ToggleSampleSnapZero => SampleOutcome::SampleSetting(
                crate::workspace::SampleSetting::SnapZero(!workspace.sample().snap_zero()),
            ),
            Self::WriteSampleRiffMetadata => {
                SampleOutcome::Command(key, SampleCommand::WriteMetadata)
            }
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
                SampleOutcome::Command(key, command)
            }
            Self::BrowseSamples => SampleOutcome::Browse(assign_sample(key)),
        })
    }
}
