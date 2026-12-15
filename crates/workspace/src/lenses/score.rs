//! The Score lens: the song laid out in time.

use crate::command::Command;
use crate::event::{Event, Response};
use crate::lens::{Lens, Subject};
use crate::responder::{Responder, Ui};
use cadence_id::{ItemId, LaneId};
use cadence_model::address::Address;
use cadence_model::arrangement::laid::Shown;
use cadence_model::arrangement::lane::{Lane, Launch};
use cadence_model::arrangement::{self, item};
use cadence_model::project::Project;
use cadence_session::capability::{Audition, Author, Conduct, Perform, Read};
use cadence_session::song::document::{Change, Trial};
use cadence_view::hit::{HitMap, ScoreHit, Target, TimeAxis};
use cadence_view::input::{Key, Phase, PointerEvent};
use cadence_view::layout::{
    blank, column, dock, docked, lane, layers, place, row, ruler, scroll, stripe, text, timeline,
    Align, Axis, Edge, Extent, Node, ScrollKey, Share, Space, TextSize,
};
use cadence_view::leaf::{Hue, Ink, Label};
use cadence_view::score::{Bar, ItemView, LaneView, Ruler, Time, Timeline, Window};
use std::num::NonZeroU32;

crate::authority! {
    /// The Score edits the song, launches items, sounds them and moves the playhead.
    /// It cannot open or save a song, step through history or touch a device.
    pub ScoreSession: Author + Perform + Audition + Conduct
}

/// Tells the Score's lanes from any other scroll.
const LANES: ScrollKey = ScrollKey(0);

#[derive(Default)]
pub struct ScoreLens {
    /// The step of the song at the left edge.
    first_step: u32,
    /// How many steps there is room for across, or none to show the whole song.
    zoom: Option<NonZeroU32>,
    /// The lane shown first.
    first_lane: u32,
    drag: Option<Drag>,
}

/// An item being dragged along its lane. The move is a trial until the button comes
/// up.
struct Drag {
    trial: Trial,
    item: ItemId,
    lane: LaneId,
    length: u32,
    origin_step: i32,
    pressed_x: f32,
    axis: TimeAxis,
}

impl Drag {
    /// The change that has the item start where the pointer has carried it.
    fn moved(&self, pointer: &PointerEvent) -> Change {
        let travelled = self.axis.steps(pointer.at.x - self.pressed_x).round();
        let place = item::Edit::Place {
            lane: self.lane,
            start: self.origin_step.saturating_add(travelled as i32),
            length: self.length,
        };
        let edit = arrangement::Edit::Item {
            item: self.item,
            edit: place,
        };
        Change::of([edit.into()])
    }
}

impl Responder for ScoreLens {
    type Session = dyn ScoreSession;

    fn respond(
        &mut self,
        event: &Event<'_>,
        session: &mut Self::Session,
        ui: &mut Ui<'_>,
    ) -> Response {
        match self.drag.take() {
            Some(drag) => self.dragging(drag, event, session, ui),
            None => self.resting(event, session, ui),
        }
    }
}

impl ScoreLens {
    fn resting(
        &mut self,
        event: &Event<'_>,
        session: &mut dyn ScoreSession,
        ui: &mut Ui<'_>,
    ) -> Response {
        match (*event, ui.subject.item) {
            (Event::Pointer(pointer, hits), _) if pointer.phase == Phase::Press => {
                self.press(pointer, hits, session, ui)
            }
            (Event::Scroll(..), _) => {
                todo!("the Score scrolled: its lanes up and down, its timeline along")
            }
            (Event::Pinch(..), _) => {
                todo!("the Score pinched: its timeline zoomed about the step under the fingers")
            }
            (Event::Command(Command::Launch), Some(item)) => {
                let arrangement = session.document().project().arrangement();
                let launch = arrangement.item(item).and_then(|(_, item)| {
                    let play = item.play()?;
                    Some((item.lane(), Launch::of(play.node)))
                });
                match launch {
                    Some((lane, launch)) => session.launch(lane, launch),
                    None => ui.status.say("Nothing there to launch"),
                }
                Response::Consumed
            }
            _ => Response::Pass,
        }
    }

    fn press(
        &mut self,
        pointer: &PointerEvent,
        hits: &HitMap,
        session: &mut dyn ScoreSession,
        ui: &mut Ui<'_>,
    ) -> Response {
        let Some(Target::Score(_, hit)) = hits.at(pointer.at).map(|entry| entry.target) else {
            return Response::Pass;
        };
        match hit {
            ScoreHit::Item { item, axis } => {
                let arrangement = session.document().project().arrangement();
                let Some((_, written)) = arrangement.item(item) else {
                    return Response::Pass;
                };
                let (lane, length, origin_step) =
                    (written.lane(), written.length(), written.start());
                ui.subject.item = Some(item);
                self.drag = Some(Drag {
                    trial: session.open_trial(),
                    item,
                    lane,
                    length,
                    origin_step,
                    pressed_x: pointer.at.x,
                    axis,
                });
                ui.hold();
            }
            ScoreHit::Lane { .. } => ui.subject.item = None,
            ScoreHit::Ruler(axis) => {
                let step = axis.step(pointer.at.x).max(0.0).floor();
                session.seek(step.min(f64::from(u32::MAX)) as u32);
            }
        }
        Response::Consumed
    }

    /// In the middle of a drag this lens is at the head of the chain. It keeps the
    /// pointer and `Esc`. Everything else carries on as if no drag were in flight: the
    /// song takes it beneath the trial.
    fn dragging(
        &mut self,
        drag: Drag,
        event: &Event<'_>,
        session: &mut dyn ScoreSession,
        ui: &mut Ui<'_>,
    ) -> Response {
        match *event {
            Event::Pointer(pointer, _) => match pointer.phase {
                Phase::Move => match session.propose(&drag.trial, drag.moved(pointer)) {
                    Ok(()) => self.drag = Some(drag),
                    Err(why) => {
                        ui.status.refuse(&why);
                        session.cancel(drag.trial);
                        ui.release();
                    }
                },
                Phase::Release => {
                    match session.keep(drag.trial) {
                        Ok(Some(_)) => ui.status.say("Moved item"),
                        Ok(None) => {}
                        Err(why) => ui.status.refuse(&why),
                    }
                    ui.release();
                }
                Phase::Cancel => {
                    session.cancel(drag.trial);
                    ui.release();
                }
                Phase::Press => self.drag = Some(drag),
            },
            Event::Key(key) if key.key == Key::Escape => {
                session.cancel(drag.trial);
                ui.release();
            }
            Event::Key(_)
            | Event::Scroll(..)
            | Event::Pinch(..)
            | Event::Controller(_)
            | Event::Command(_)
            | Event::Change(_) => {
                self.drag = Some(drag);
                return self.resting(event, session, ui);
            }
        }
        Response::Consumed
    }
}

impl ScoreLens {
    /// The stretch of the song shown across: from the first step, as many steps as
    /// the zoom has room for, or the whole song of `end` steps and its last bar again,
    /// `bar` steps, beyond its end.
    fn window(&self, end: u32, bar: u32) -> Window {
        let whole = end.saturating_add(bar);
        let steps = self.zoom.map_or(whole, NonZeroU32::get);
        Window {
            first_step: self.first_step,
            steps: NonZeroU32::new(steps).unwrap_or(NonZeroU32::MIN),
        }
    }
}

/// What shows on a lane in a window, by the song's one lay.
fn items(
    shown: &[Shown<'_>],
    project: &Project,
    window: Window,
    subject: &Subject,
) -> Vec<ItemView> {
    let inside = |shown: &&Shown<'_>| {
        u64::from(shown.until) > u64::from(window.first_step)
            && u64::from(shown.from) < window.until()
    };
    let view = |shown: &Shown<'_>| {
        let item = shown.laid.item();
        let silence = item.is_silence();
        let name = match item.play() {
            Some(play) => {
                let node = project.nodes().get(play.node);
                let name = node.and_then(|node| node.name());
                name.map_or_else(String::new, ToString::to_string)
            }
            None => "Silence".to_owned(),
        };
        ItemView {
            item: item.id(),
            from: shown.from,
            until: shown.until,
            name,
            selected: subject.item == Some(item.id()),
            silence,
        }
    };
    shown.iter().filter(inside).map(view).collect()
}

/// A lane's header in the gutter: its colour, its name, and the rack it plays.
fn header(lane: &Lane, project: &Project, hue: Hue) -> Node {
    let rack = project.mixer().rack(lane.rack);
    let rack = rack.map_or_else(String::new, |rack| rack.name().to_string());
    let names = column(
        Space::None,
        vec![
            text(Label::new(lane.name.as_str()).strong()),
            text(Label::new(rack).size(TextSize::Caption).ink(Ink::Muted)),
        ],
    );
    let names = place(Align::Start, Align::Centre, names);
    gutter(row(Space::Sm, vec![stripe(hue), names]).padded_down(Space::Xs))
}

/// The rail beside the timeline that lanes are named in.
fn gutter(node: Node) -> Node {
    let rail = node.share(Share::Rail);
    rail.within(Extent::RailLeast, Extent::RailMost)
}

impl Lens for ScoreLens {
    fn view(&self, session: &dyn Read, subject: &Subject) -> Node {
        let project = session.document().project();
        let parts = project.parts();
        let bar_map = parts.bar_map();
        let end = u32::try_from(parts.steps()).unwrap_or(u32::MAX);
        let last = bar_map.bar_at_step(u64::from(end).saturating_sub(1));
        let window = self.window(end, last.length_steps);
        let first = u64::from(window.first_step);
        let spans = bar_map.spans_in_step_range(first, window.until());
        let bars = spans.into_iter().map_while(|span| {
            Some(Bar {
                number: u32::try_from(span.bar).ok()?.checked_add(1)?,
                start: u32::try_from(span.start_step).ok()?,
                steps: span.length_steps,
                beat: u32::try_from(span.meter.steps_per_beat()).ok()?,
            })
        });
        let time = Time {
            window,
            bars: bars.collect(),
            end,
            playhead: session.playhead(),
        };
        let lay = parts.lay();
        let lane = |lane: &Lane| {
            let hue = Hue(lane.id.get() - 1);
            let view = LaneView {
                lane: lane.id,
                hue,
                window,
                items: items(lay.lane(lane.id), project, window, subject),
            };
            let row = row(
                Space::None,
                vec![header(lane, project, hue), self::lane(view)],
            );
            row.fixed(Extent::Lane)
        };
        let lanes = project.arrangement().lanes().iter().map(lane).collect();
        let ruler = row(
            Space::None,
            vec![gutter(blank()), ruler(Ruler(time.clone()))],
        );
        let ground = row(Space::None, vec![gutter(blank()), timeline(Timeline(time))]);
        let lanes = scroll(LANES, Axis::Down, self.first_lane, Space::None, lanes);
        let top = docked(Edge::Top, ruler.fixed(Extent::Ruler));
        dock(vec![top], layers(vec![ground, lanes]))
    }

    fn controls(&self, _subject: &Subject) -> Vec<Address> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::ItemId;
    use cadence_playback::link;
    use cadence_session::Session;
    use cadence_sound::filter_grooves::GrooveBank;
    use cadence_testkit::{arranged, Nowhere};
    use cadence_view::layout::{Content, Leaf};

    fn session() -> Session {
        let (near, _far) = link::open();
        Session::new(arranged(), GrooveBank::empty(), near, Box::new(Nowhere))
    }

    fn item(number: u64) -> ItemId {
        ItemId::new(number).expect("items are numbered from one")
    }

    /// Every leaf of a view, in painter's order.
    fn leaves(node: &Node) -> Vec<&Leaf> {
        let children: Vec<&Node> = match &node.content {
            Content::Row(stack) | Content::Column(stack) => stack.children.iter().collect(),
            Content::Scroll(scroll) => scroll.stack.children.iter().collect(),
            Content::Dock(dock) => {
                let edges = dock.edges.iter().map(|docked| &docked.node);
                edges.chain([&*dock.centre]).collect()
            }
            Content::Grid(grid) => grid.cells.iter().map(|cell| &cell.node).collect(),
            Content::Layers(children) => children.iter().collect(),
            Content::Place(place) => vec![&*place.child],
            Content::Tile(tile) => vec![&*tile.header, &*tile.body],
            Content::Leaf(leaf) => return vec![leaf],
        };
        children.into_iter().flat_map(leaves).collect()
    }

    fn lanes(view: &Node) -> Vec<&LaneView> {
        let lanes = leaves(view).into_iter().filter_map(|leaf| match leaf {
            Leaf::Lane(lane) => Some(lane),
            _ => None,
        });
        lanes.collect()
    }

    fn shown(view: &LaneView) -> Vec<(u64, u32, u32, &str, bool)> {
        let items = view.items.iter();
        let items = items.map(|item| {
            (
                item.item.get(),
                item.from,
                item.until,
                item.name.as_str(),
                item.silence,
            )
        });
        items.collect()
    }

    #[test]
    fn the_score_shows_each_lane_with_what_shows_on_it_where_it_shows() {
        let session = session();
        let view = ScoreLens::default().view(&session, &Subject::default());
        let lanes = lanes(&view);
        let ids: Vec<(u64, Hue)> = lanes
            .iter()
            .map(|lane| (lane.lane.get(), lane.hue))
            .collect();
        assert_eq!(ids, [(1, Hue(0)), (2, Hue(1)), (3, Hue(2))]);
        assert_eq!(
            shown(lanes[0]),
            [
                (1, 0, 16, "Beat", false),
                (2, 16, 32, "Beat", false),
                (3, 32, 48, "Beat", false),
                (4, 48, 64, "Beat", false),
            ]
        );
        assert_eq!(
            shown(lanes[1]),
            [(5, 0, 32, "Line", false), (6, 32, 64, "Line", false)]
        );
        assert_eq!(
            shown(lanes[2]),
            [(7, 16, 32, "Chords", false), (8, 32, 48, "Silence", true)]
        );
    }

    #[test]
    fn the_score_opens_on_the_whole_song_and_a_bar_beyond_its_end() {
        let session = session();
        let view = ScoreLens::default().view(&session, &Subject::default());
        let time = leaves(&view).into_iter().find_map(|leaf| match leaf {
            Leaf::Ruler(Ruler(time)) => Some(time.clone()),
            _ => None,
        });
        let time = time.expect("a ruler");
        assert_eq!((time.window.first_step, time.window.steps.get()), (0, 80));
        assert_eq!((time.end, time.playhead), (64, None));
        let bar = |number: u32| Bar {
            number,
            start: (number - 1) * 16,
            steps: 16,
            beat: 4,
        };
        assert_eq!(time.bars, (1..=5).map(bar).collect::<Vec<_>>());
    }

    #[test]
    fn a_zoomed_score_shows_only_what_lies_in_its_window() {
        let session = session();
        let lens = ScoreLens {
            first_step: 24,
            zoom: NonZeroU32::new(16),
            ..ScoreLens::default()
        };
        let view = lens.view(&session, &Subject::default());
        let lanes = lanes(&view);
        let first = |lane: &LaneView| {
            lane.items
                .iter()
                .map(|item| item.item.get())
                .collect::<Vec<_>>()
        };
        assert_eq!(first(lanes[0]), [2, 3]);
        assert_eq!(first(lanes[1]), [5, 6]);
        assert_eq!(first(lanes[2]), [7, 8]);
    }

    #[test]
    fn the_selected_item_is_shown_selected() {
        let session = session();
        let subject = Subject {
            item: Some(item(6)),
            rack: None,
        };
        let view = ScoreLens::default().view(&session, &subject);
        let selected: Vec<u64> = lanes(&view)
            .into_iter()
            .flat_map(|lane| lane.items.iter())
            .filter(|item| item.selected)
            .map(|item| item.item.get())
            .collect();
        assert_eq!(selected, [6]);
    }

    #[test]
    fn each_lanes_header_names_the_lane_and_the_rack_it_plays() {
        let session = session();
        let view = ScoreLens::default().view(&session, &Subject::default());
        let labels: Vec<(&str, TextSize, Ink, bool)> = leaves(&view)
            .into_iter()
            .filter_map(|leaf| match leaf {
                Leaf::Label(label) => {
                    Some((label.text.as_str(), label.size, label.ink, label.strong))
                }
                _ => None,
            })
            .collect();
        let name = |text| (text, TextSize::Body, Ink::Primary, true);
        let rack = |text| (text, TextSize::Caption, Ink::Muted, false);
        assert_eq!(
            labels,
            [
                name("Drums"),
                rack("Kit"),
                name("Bass"),
                rack("Sub"),
                name("Keys"),
                rack("Rhodes")
            ]
        );
    }
}
