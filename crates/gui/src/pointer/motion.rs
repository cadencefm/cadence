//! Each gesture consumes its captured data and the current projection. Only
//! the dispatcher can issue commands to the session.
use super::marquee::step_marquee_drag;
use super::*;
mod control;
pub(super) use control::ControlDrag;
use control::ControlStep;
mod material;
pub(super) use material::MaterialDrag;
use material::MaterialStep;
mod score;
pub(super) use score::ScoreDrag;
use score::ScoreStep;
mod sample;
pub(super) use sample::SampleDrag;
mod workspace;
pub(super) use workspace::WorkspaceDrag;
use workspace::WorkspaceStep;

#[derive(Clone, Debug, PartialEq)]
enum Timeline {
    Score(cadence_app::ArrangeView),
    Material {
        node: Option<u64>,
        output: Option<u64>,
        occurrence: Option<cadence_app::layout::MaterialOccurrence>,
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
                    occurrence: material.and_then(|rack| rack.occurrence),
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

impl Motion<'_> {
    pub(super) fn apply(
        self,
        drag: &mut ActiveDrag,
        app: &mut App,
        outcome: &mut Outcome,
        redraw: &mut bool,
    ) {
        let Self {
            pos, frame, hits, ..
        } = self;
        match drag {
            ActiveDrag::Control(drag) => drag.step(self, &mut |step| match step {
                ControlStep::Drag(op) => {
                    record_outcome(app.pointer_drag(op), outcome, redraw);
                }
                ControlStep::Lens(op) => {
                    record_outcome(app.pointer_lens(op), outcome, redraw);
                }
            }),
            ActiveDrag::Material(_, drag) => drag.step(self, &mut |step| match step {
                MaterialStep::Drag(op) => record_outcome(app.pointer_drag(op), outcome, redraw),
                MaterialStep::Material(op) => {
                    record_outcome(app.pointer_material(op), outcome, redraw)
                }
                MaterialStep::Redraw => {
                    *redraw = true;
                    false
                }
            }),
            ActiveDrag::Score(_, drag) => drag.step(self, &mut |step| match step {
                ScoreStep::Drag(op) => {
                    record_outcome(app.pointer_drag(op), outcome, redraw);
                }
                ScoreStep::Score(op) => {
                    record_outcome(app.pointer_score(op), outcome, redraw);
                }
                ScoreStep::Redraw => *redraw = true,
            }),
            ActiveDrag::Sample(drag) => drag.step(self, &mut |op| {
                record_outcome(app.pointer_lens(op), outcome, redraw);
            }),
            ActiveDrag::Workspace(drag) => drag.step(self, &mut |step| match step {
                WorkspaceStep::View(op) => {
                    record_outcome(app.view(op), outcome, redraw);
                }
                WorkspaceStep::Redraw => *redraw = true,
            }),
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
