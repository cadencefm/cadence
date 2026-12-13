use super::*;

#[derive(Clone, Debug)]
pub(in crate::pointer) enum SampleDrag {
    /// Sample waveform / minimap cursor scrub.
    CursorScrub {
        source: cadence_app::pointer::LensSource,
        bounds: Rect,
        full_range: bool,
        last_frame: Option<usize>,
    },
    /// Sample crop / loop / slice marker horizontal drag.
    Marker {
        source: cadence_app::pointer::LensSource,
        kind: SampleMarkerKind,
        frames_per_px: f64,
        total_frames: usize,
        last_pos: [f32; 2],
        accum_frame: f64,
        last_sent: usize,
    },
}

impl SampleDrag {
    pub(super) fn step(&mut self, motion: Motion, emit_lens: &mut impl FnMut(LensOp)) {
        let Motion {
            pos, frame, mods, ..
        } = motion;
        let scale = mods.precision_scale();
        match self {
            Self::CursorScrub {
                source,
                bounds,
                full_range,
                last_frame,
            } => {
                if let Some(smp) = find_sample_view_for_tile(frame, Some(source.tile())) {
                    let f = sample_frame_at_x(*bounds, pos[0], smp, *full_range);
                    if *last_frame != Some(f) {
                        *last_frame = Some(f);
                        emit_lens(
                            source
                                .clone()
                                .sample(SampleOp::SetSampleCursor { frame: f }),
                        );
                    }
                }
            }
            Self::Marker {
                source,
                kind,
                frames_per_px,
                total_frames,
                last_pos,
                accum_frame,
                last_sent,
            } => {
                let dx = pos[0] - last_pos[0];
                *last_pos = pos;
                if dx.abs() < MOTION_EPSILON {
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
                    SampleMarkerKind::CropStart => SampleOp::SetSampleCrop {
                        start: Some(next),
                        end: None,
                    },
                    SampleMarkerKind::CropEnd => SampleOp::SetSampleCrop {
                        start: None,
                        end: Some(next),
                    },
                    SampleMarkerKind::LoopStart => SampleOp::SetSampleLoop {
                        start: Some(next),
                        end: None,
                    },
                    SampleMarkerKind::LoopEnd => SampleOp::SetSampleLoop {
                        start: None,
                        end: Some(next),
                    },
                    SampleMarkerKind::Slice(index) => {
                        SampleOp::MoveSampleSlice { index, frame: next }
                    }
                };
                emit_lens(source.clone().sample(op));
            }
        }
    }
}
