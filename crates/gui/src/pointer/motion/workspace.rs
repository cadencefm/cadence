use super::*;
use crate::pointer::drag::resolve_tile_drop_target;

#[derive(Clone, Debug)]
pub(in crate::pointer) enum WorkspaceDrag {
    /// Mutual-edge BSP split gutter resize drag (`ResizeSplit`).
    SplitGutter {
        split_id: SplitId,
        axis: SplitAxis,
        split_bounds: Rect,
        last_ratio: f32,
    },
    /// Tile header drag-to-dock auto-snap (`DockTile` on release).
    TileHeaderDock {
        src: TileId,
        current_pos: [f32; 2],
        drop_target: Option<(TileId, Rect, DropZone)>,
    },
    /// An uncommitted wire from a Macro, Values source or Sound Rack modulator.
    BindControl {
        source: BindingSource,
        origin: [f32; 2],
        current: [f32; 2],
        drop_target: Option<(ParamRef, Rect, String)>,
    },
}

pub(super) enum WorkspaceStep {
    View(WorkspaceOp),
    Redraw,
}

impl WorkspaceDrag {
    pub(super) fn step(&mut self, motion: Motion, emit: &mut impl FnMut(WorkspaceStep)) {
        let Motion {
            pos, frame, hits, ..
        } = motion;

        match self {
            Self::SplitGutter {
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
                    emit(WorkspaceStep::View(WorkspaceOp::ResizeSplit {
                        split: *split_id,
                        ratio: clamped,
                    }));
                }
            }
            Self::TileHeaderDock {
                src,
                current_pos,
                drop_target,
            } => {
                *current_pos = pos;
                let next = resolve_tile_drop_target(*src, pos, hits);
                if *drop_target != next {
                    *drop_target = next;
                    emit(WorkspaceStep::Redraw);
                }
            }
            Self::BindControl {
                source,
                current,
                drop_target,
                ..
            } => {
                *current = pos;
                *drop_target = binding::drop_target(*source, pos, frame, hits);
                emit(WorkspaceStep::Redraw);
            }
        }
    }
}
