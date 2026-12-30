//! Each gesture consumes its captured data and the current projection. Only
//! the dispatcher can issue commands to the session.
use super::marquee::step_marquee_drag;
use super::*;
mod control;
pub(super) use control::ControlDrag;
mod material;
pub(super) use material::{MaterialDrag, RollGrip};
mod score;
pub(super) use score::ScoreDrag;
mod sample;
pub(super) use sample::SampleDrag;
mod workspace;
pub(super) use workspace::WorkspaceDrag;

#[derive(Clone, Debug, PartialEq)]
enum Timeline {
    Score(cadence_app::ArrangeView),
    Material {
        node: Option<u64>,
        output: Option<u64>,
        placement: Option<u64>,
        scope: Option<cadence_app::MaterialEditScope>,
        tab: Option<cadence_app::layout::MaterialRackTab>,
    },
    Orbit(Option<u64>),
}

/// A time drag retains its original axis even when a sibling shows the
/// same notes. Cancel if the tile moves or the user changes its subject.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TimelineOrigin {
    tile: TileId,
    bounds: Rect,
    timeline: Timeline,
    stamp: cadence_app::view::TimelineStamp,
}

impl TimelineOrigin {
    fn resolve(tile: TileId, frame: &FrameView, hits: &HitMap) -> Option<(Rect, Timeline)> {
        let slot = frame.decks.iter().find(|slot| slot.id == tile)?;
        let bounds = hits
            .find_target(HitTarget::Chrome(ChromeHit::DeckBody {
                tile,
                kind: slot.kind,
            }))?
            .bounds;
        let timeline = match &slot.view {
            DeckView::Arrange(view) => Timeline::Score(view.mode),
            DeckView::Pattern(view) => {
                let material = view.material_rack.as_deref();
                Timeline::Material {
                    node: view.node_id,
                    output: material.map(|rack| rack.output_node_id),
                    placement: material.and_then(|rack| rack.available_placement),
                    scope: material.map(|rack| rack.edit_scope),
                    tab: material.map(|rack| rack.tab),
                }
            }
            DeckView::Orbit(view) => Timeline::Orbit(view.section_instance_id),
            _ => return None,
        };
        Some((bounds, timeline))
    }

    pub(super) fn capture(tile: TileId, frame: &FrameView, hits: &HitMap) -> Option<Self> {
        let (bounds, timeline) = Self::resolve(tile, frame, hits)?;
        Some(Self {
            tile,
            bounds,
            timeline,
            stamp: frame.timeline_stamp(),
        })
    }

    pub(super) fn is_current(&self, frame: &FrameView, hits: &HitMap) -> bool {
        frame.continues_timeline(&self.stamp, self.tile)
            && Self::resolve(self.tile, frame, hits).is_some_and(|(bounds, timeline)| {
                timeline == self.timeline && bounds == self.bounds
            })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Motion<'a> {
    pub pos: [f32; 2],
    pub mods: PointerMods,
    pub frame: &'a FrameView,
    pub hits: &'a HitMap,
}

mod output {
    use super::*;
    pub(super) struct Output<'a> {
        app: &'a mut App,
        result: &'a mut Outcome,
        redraw: &'a mut bool,
    }

    impl<'a> Output<'a> {
        pub(super) fn new(app: &'a mut App, result: &'a mut Outcome, redraw: &'a mut bool) -> Self {
            Self {
                app,
                result,
                redraw,
            }
        }

        pub(super) fn emit(&mut self, op: impl Into<PointerOp>) {
            apply_op(self.app, op, self.result, self.redraw);
        }

        pub(super) fn pitch_scroll(&self) -> isize {
            self.app.pattern_pitch_scroll()
        }

        pub(super) fn pitches_held(&self) -> bool {
            self.app.pitches_held()
        }

        pub(super) fn changed(&self) -> bool {
            self.result.changed
        }

        pub(super) fn redraw(&mut self) {
            *self.redraw = true;
        }
    }
}
use output::Output;

impl Motion<'_> {
    pub(super) fn apply(
        self,
        drag: &mut ActiveDrag,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) {
        let mut out = Output::new(app, outcome, redraw);
        let Self {
            pos, frame, hits, ..
        } = self;
        match drag {
            ActiveDrag::Control(drag) => drag.step(self, &mut out),
            ActiveDrag::Material(_, drag) => drag.step(self, &mut out),
            ActiveDrag::Score(_, drag) => drag.step(self, &mut out),
            ActiveDrag::Sample(drag) => drag.step(self, &mut out),
            ActiveDrag::Workspace(drag) => drag.step(self, &mut out),
            ActiveDrag::PatchCable(cable) => {
                cable.move_to(pos);
                *redraw = true;
            }
            ActiveDrag::MarqueeSelect {
                kind,
                canvas_bounds,
                origin,
                current,
                last_box,
            } => {
                *current = pos;
                *redraw = true;
                step_marquee_drag(
                    *kind,
                    *canvas_bounds,
                    *origin,
                    pos,
                    last_box,
                    app,
                    frame,
                    hits,
                    outcome,
                    redraw,
                );
            }
            ActiveDrag::Pending { .. } => {}
        }
    }
}
