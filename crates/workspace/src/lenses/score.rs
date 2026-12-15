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
use cadence_view::frame::Scrolled;
use cadence_view::hit::{HitMap, ScoreHit, ScrollHit, ScrollPart, Target, TimeAxis, Toward};
use cadence_view::input::{Key, KeyPress, Phase, Pinch, PointerEvent, Scroll};
use cadence_view::layout::{
    blank, column, dock, docked, lane, layers, place, row, ruler, scroll, stripe, text, timeline,
    Align, Axis, Edge, Extent, Node, ScrollKey, Share, Space, TextSize,
};
use cadence_view::leaf::{Hue, Ink, Label};
use cadence_view::score::{Bar, ItemView, LaneView, Ruler, Time, Timeline, Window};
use std::num::NonZeroU64;
use std::ops::Range;

crate::authority! {
    /// The Score edits the song, launches items, sounds them and moves the playhead.
    /// It cannot open or save a song, step through history or touch a device.
    pub ScoreSession: Author + Perform + Audition + Conduct
}

/// Tells the Score's lanes from any other scroll.
const LANES: ScrollKey = ScrollKey(0);
/// How many lanes beyond those the scroll last showed are still built, above and below.
const LANE_MARGIN: usize = 2;
/// The narrowest stretch of the song the timeline zooms in to, in steps.
const LEAST_STEPS: f64 = 1.0;
/// How much one keyboard zoom step grows or shrinks the visible stretch.
const ZOOM_STEP: f64 = 2.0;
/// The share of the visible stretch an arrow key pans by.
const PAN_SHARE: f64 = 0.25;

#[derive(Default)]
pub struct ScoreLens {
    /// The stretch of the song shown across, or none to show the whole song.
    shown: Option<Window>,
    /// The lane shown first.
    first_lane: u32,
    /// What the lane scroll last reported room for.
    lanes_fit: Option<Scrolled>,
    /// Fractional lane travel carried between consecutive wheel or trackpad events.
    lane_carry: f32,
    drag: Option<Drag>,
}

/// A pointer gesture in flight on the Score.
enum Drag {
    Item(ItemDrag),
    Thumb(ThumbDrag),
}

/// An item being dragged along its lane. The move is a trial until the button comes
/// up.
struct ItemDrag {
    trial: Trial,
    item: ItemId,
    lane: LaneId,
    length: u32,
    origin_step: i32,
    pressed_x: f32,
    axis: TimeAxis,
}

impl ItemDrag {
    /// The change that has the item start where the pointer has carried it.
    fn moved(&self, pointer: &PointerEvent) -> Change {
        let travelled = self.axis.steps(pointer.at.x - self.pressed_x).round();
        let travelled = travelled.clamp(f64::from(i32::MIN), f64::from(i32::MAX));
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

/// The lane scrollbar's thumb being dragged down or up its track.
struct ThumbDrag {
    origin_first: u32,
    pressed_y: f32,
    travel: f32,
    furthest: u32,
}

impl ThumbDrag {
    fn first_at(&self, y: f32) -> u32 {
        if !y.is_finite()
            || !self.pressed_y.is_finite()
            || !self.travel.is_finite()
            || self.travel <= 0.0
            || self.furthest == 0
        {
            return self.origin_first;
        }
        let share = f64::from(y - self.pressed_y) / f64::from(self.travel);
        let moved = (f64::from(self.origin_first) + share * f64::from(self.furthest)).round();
        moved.clamp(0.0, f64::from(self.furthest)) as u32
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
            Some(Drag::Item(drag)) => self.dragging_item(drag, event, session, ui),
            Some(Drag::Thumb(drag)) => self.dragging_thumb(drag, event, session, ui),
            None => self.resting(event, session, ui),
        }
    }
}

/// The song's length in steps and the length of its last bar.
fn song_extent(session: &dyn Read) -> (u64, u32) {
    let project = session.document().project();
    let bar_map = project.parts().bar_map();
    let end = bar_map.bar_start(project.song().bars.get());
    let last = bar_map.bar_at_step(end.saturating_sub(1));
    (end, last.length_steps)
}

/// The whole song of `end` steps and its last bar again beyond its end, never zero.
fn full_span(end: u64, bar: u32) -> NonZeroU64 {
    NonZeroU64::MIN.saturating_add(end + u64::from(bar.saturating_sub(1)))
}

/// The timeline axis under `point`, from any Score target there.
fn axis_under(hits: &HitMap, point: cadence_view::input::Point) -> Option<TimeAxis> {
    hits.under(point).find_map(|entry| match entry.target {
        Target::Score(_, hit) => Some(hit.axis()),
        _ => None,
    })
}

/// How far one lane spans in the Score's vertical scroll, if `point` lies over it.
fn lane_step_under(hits: &HitMap, point: cadence_view::input::Point) -> Option<f32> {
    hits.under(point).find_map(|entry| match entry.target {
        Target::Scroll(
            _,
            ScrollHit {
                key,
                along: Axis::Down,
                part: ScrollPart::Room { child },
            },
        ) if key == LANES => Some(child),
        _ => None,
    })
}

/// Whether a key press navigates the Score's lanes or timeline with plain modifiers.
fn is_navigation(press: &KeyPress) -> bool {
    !press.modifiers.command
        && !press.modifiers.alt
        && !press.modifiers.shift
        && matches!(
            press.key,
            Key::Up
                | Key::Down
                | Key::PageUp
                | Key::PageDown
                | Key::Home
                | Key::End
                | Key::Left
                | Key::Right
        )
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
            (Event::Scroll(scroll, hits), _) => self.scrolled(scroll, hits, session),
            (Event::Pinch(pinch, hits), _) => self.pinched(pinch, hits, session),
            (Event::Command(Command::ZoomIn), _) => {
                self.lane_carry = 0.0;
                let (end, bar) = song_extent(session);
                self.zoom_centre(ZOOM_STEP, end, bar);
                Response::Consumed
            }
            (Event::Command(Command::ZoomOut), _) => {
                self.lane_carry = 0.0;
                let (end, bar) = song_extent(session);
                self.zoom_centre(1.0 / ZOOM_STEP, end, bar);
                Response::Consumed
            }
            (Event::Command(Command::ZoomFit), _) => {
                self.lane_carry = 0.0;
                self.shown = None;
                Response::Consumed
            }
            (Event::Key(press), _)
                if !press.modifiers.command && !press.modifiers.alt && !press.modifiers.shift =>
            {
                self.key(press.key, session)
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
        self.lane_carry = 0.0;
        let Some(target) = hits.at(pointer.at).map(|entry| entry.target) else {
            return Response::Pass;
        };
        match target {
            Target::Score(_, hit) => match hit {
                ScoreHit::Item { item, axis } => {
                    let arrangement = session.document().project().arrangement();
                    let Some((_, written)) = arrangement.item(item) else {
                        return Response::Pass;
                    };
                    let (lane, length, origin_step) =
                        (written.lane(), written.length(), written.start());
                    ui.subject.item = Some(item);
                    self.drag = Some(Drag::Item(ItemDrag {
                        trial: session.open_trial(),
                        item,
                        lane,
                        length,
                        origin_step,
                        pressed_x: pointer.at.x,
                        axis,
                    }));
                    ui.hold();
                }
                ScoreHit::Lane { .. } | ScoreHit::Timeline(_) => ui.subject.item = None,
                ScoreHit::Ruler(axis) => session.seek(axis.step_at(pointer.at.x)),
            },
            Target::Scroll(_, ScrollHit { key, part, .. }) if key == LANES => {
                let count = session.document().project().arrangement().lanes().len();
                let furthest = self.furthest_lane(count);
                match part {
                    ScrollPart::Track(Toward::Start) => {
                        self.first_lane = self.first_lane.saturating_sub(self.page_lanes());
                    }
                    ScrollPart::Track(Toward::End) => {
                        self.first_lane = self
                            .first_lane
                            .saturating_add(self.page_lanes())
                            .min(furthest);
                    }
                    ScrollPart::Thumb { travel } => {
                        self.drag = Some(Drag::Thumb(ThumbDrag {
                            origin_first: self.first_lane,
                            pressed_y: pointer.at.y,
                            travel,
                            furthest,
                        }));
                        ui.hold();
                    }
                    ScrollPart::Room { .. } => return Response::Pass,
                }
            }
            _ => return Response::Pass,
        }
        Response::Consumed
    }

    fn scrolled(&mut self, scroll: &Scroll, hits: &HitMap, session: &dyn ScoreSession) -> Response {
        let axis = axis_under(hits, scroll.at);
        let child = lane_step_under(hits, scroll.at);
        if axis.is_none() && child.is_none() {
            return Response::Pass;
        }
        if scroll.modifiers.command {
            self.lane_carry = 0.0;
            if let Some(axis) = axis {
                let delta = if scroll.by.y != 0.0 {
                    scroll.by.y
                } else {
                    scroll.by.x
                };
                if delta.is_finite() && delta != 0.0 && axis.zoom_travel > 0.0 {
                    let (end, bar) = song_extent(session);
                    let power = (f64::from(delta) / f64::from(axis.zoom_travel)).clamp(-64.0, 64.0);
                    let factor = 2.0_f64.powf(power);
                    self.zoom_about(axis, scroll.at.x, factor, full_span(end, bar).get() as f64);
                }
            }
            return Response::Consumed;
        }
        let pan_x = if scroll.modifiers.shift && scroll.by.x == 0.0 {
            scroll.by.y
        } else {
            scroll.by.x
        };
        let scroll_y = if scroll.modifiers.shift {
            0.0
        } else {
            scroll.by.y
        };
        if pan_x.is_finite() && pan_x != 0.0 {
            if let Some(axis) = axis {
                let (end, bar) = song_extent(session);
                self.pan_by(
                    axis.window,
                    -axis.steps(pan_x),
                    full_span(end, bar).get() as f64,
                );
            }
        }
        if scroll_y.is_finite() && scroll_y != 0.0 {
            if let Some(child) = child.filter(|&child| child > 0.0) {
                let count = session.document().project().arrangement().lanes().len();
                self.scroll_lanes_by(-scroll_y / child, count);
            }
        }
        Response::Consumed
    }

    fn pinched(&mut self, pinch: &Pinch, hits: &HitMap, session: &dyn ScoreSession) -> Response {
        self.lane_carry = 0.0;
        let Some(axis) = axis_under(hits, pinch.at) else {
            return Response::Pass;
        };
        let (end, bar) = song_extent(session);
        let whole = full_span(end, bar).get() as f64;
        self.zoom_about(axis, pinch.at.x, f64::from(pinch.by), whole);
        Response::Consumed
    }

    fn key(&mut self, key: Key, session: &dyn ScoreSession) -> Response {
        let count = session.document().project().arrangement().lanes().len();
        let furthest = self.furthest_lane(count);
        match key {
            Key::Up => {
                self.lane_carry = 0.0;
                self.first_lane = self.first_lane.saturating_sub(1);
            }
            Key::Down => {
                self.lane_carry = 0.0;
                self.first_lane = self.first_lane.saturating_add(1).min(furthest);
            }
            Key::PageUp => {
                self.lane_carry = 0.0;
                self.first_lane = self.first_lane.saturating_sub(self.page_lanes());
            }
            Key::PageDown => {
                self.lane_carry = 0.0;
                self.first_lane = self
                    .first_lane
                    .saturating_add(self.page_lanes())
                    .min(furthest);
            }
            Key::Home => {
                self.lane_carry = 0.0;
                self.first_lane = 0;
                if let Some(shown) = self.shown {
                    let (end, bar) = song_extent(session);
                    self.set_window(0.0, shown.steps(), full_span(end, bar).get() as f64);
                }
            }
            Key::End => {
                self.lane_carry = 0.0;
                self.first_lane = furthest;
            }
            Key::Left => {
                self.lane_carry = 0.0;
                let (end, bar) = song_extent(session);
                let current = self.window(end, bar);
                self.pan_by(
                    current,
                    -current.steps() * PAN_SHARE,
                    full_span(end, bar).get() as f64,
                );
            }
            Key::Right => {
                self.lane_carry = 0.0;
                let (end, bar) = song_extent(session);
                let current = self.window(end, bar);
                self.pan_by(
                    current,
                    current.steps() * PAN_SHARE,
                    full_span(end, bar).get() as f64,
                );
            }
            _ => return Response::Pass,
        }
        Response::Consumed
    }

    /// In the middle of an item drag this lens is at the head of the chain. It keeps
    /// the pointer, scroll, pinch, navigation keys, zoom commands and `Esc`. Everything
    /// else carries on as if no drag were in flight: the song takes it beneath the trial.
    fn dragging_item(
        &mut self,
        drag: ItemDrag,
        event: &Event<'_>,
        session: &mut dyn ScoreSession,
        ui: &mut Ui<'_>,
    ) -> Response {
        match *event {
            Event::Pointer(pointer, _) => match pointer.phase {
                Phase::Move => match session.propose(&drag.trial, drag.moved(pointer)) {
                    Ok(()) => self.drag = Some(Drag::Item(drag)),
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
                Phase::Press => self.drag = Some(Drag::Item(drag)),
            },
            Event::Key(key) if key.key == Key::Escape => {
                session.cancel(drag.trial);
                ui.release();
            }
            Event::Key(press) if is_navigation(press) => {
                self.drag = Some(Drag::Item(drag));
            }
            Event::Scroll(..)
            | Event::Pinch(..)
            | Event::Command(Command::ZoomIn | Command::ZoomOut | Command::ZoomFit) => {
                self.drag = Some(Drag::Item(drag));
            }
            Event::Key(_) | Event::Controller(_) | Event::Command(_) | Event::Change(_) => {
                self.drag = Some(Drag::Item(drag));
                return self.resting(event, session, ui);
            }
        }
        Response::Consumed
    }

    /// Dragging the lane scrollbar's thumb keeps the pointer, scroll, pinch, navigation
    /// keys and `Esc`.
    fn dragging_thumb(
        &mut self,
        drag: ThumbDrag,
        event: &Event<'_>,
        session: &mut dyn ScoreSession,
        ui: &mut Ui<'_>,
    ) -> Response {
        match *event {
            Event::Pointer(pointer, _) => match pointer.phase {
                Phase::Move => {
                    self.first_lane = drag.first_at(pointer.at.y);
                    self.drag = Some(Drag::Thumb(drag));
                }
                Phase::Release => ui.release(),
                Phase::Cancel => {
                    self.first_lane = drag.origin_first;
                    ui.release();
                }
                Phase::Press => self.drag = Some(Drag::Thumb(drag)),
            },
            Event::Key(key) if key.key == Key::Escape => {
                self.first_lane = drag.origin_first;
                ui.release();
            }
            Event::Key(press) if is_navigation(press) => {
                self.drag = Some(Drag::Thumb(drag));
            }
            Event::Scroll(..) | Event::Pinch(..) => {
                self.drag = Some(Drag::Thumb(drag));
            }
            Event::Key(_) | Event::Controller(_) | Event::Command(_) | Event::Change(_) => {
                self.drag = Some(Drag::Thumb(drag));
                return self.resting(event, session, ui);
            }
        }
        Response::Consumed
    }

    /// The stretch of the song shown across: the one the lens was moved to, or the
    /// whole song of `end` steps and its last bar again, `bar` steps, beyond its end.
    fn window(&self, end: u64, bar: u32) -> Window {
        let fitted = || Window::from_start(full_span(end, bar));
        self.shown.unwrap_or_else(fitted)
    }

    fn set_window(&mut self, first: f64, steps: f64, whole: f64) {
        if !first.is_finite() || !steps.is_finite() || !whole.is_finite() {
            return;
        }
        let least = LEAST_STEPS.min(whole);
        let steps = steps.clamp(least, whole);
        if (whole - steps).abs() <= 1e-6 {
            self.shown = None;
        } else {
            let first = first.clamp(0.0, (whole - steps).max(0.0));
            self.shown = Window::new(first, steps);
        }
    }

    fn zoom_about(&mut self, axis: TimeAxis, anchor_x: f32, factor: f64, whole: f64) {
        if !anchor_x.is_finite() || !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let current = axis.window;
        let anchor = axis.step(anchor_x);
        let share = if axis.width > 0.0 {
            (f64::from(anchor_x) - f64::from(axis.left)) / f64::from(axis.width)
        } else {
            0.5
        };
        let next_steps = (current.steps() / factor).clamp(LEAST_STEPS.min(whole), whole);
        let next_first = anchor - share * next_steps;
        self.set_window(next_first, next_steps, whole);
    }

    fn zoom_centre(&mut self, factor: f64, end: u64, bar: u32) {
        let whole = full_span(end, bar).get() as f64;
        let current = self.window(end, bar);
        let centre = current.first() + current.steps() / 2.0;
        let next_steps = (current.steps() / factor).clamp(LEAST_STEPS.min(whole), whole);
        let next_first = centre - next_steps / 2.0;
        self.set_window(next_first, next_steps, whole);
    }

    fn pan_by(&mut self, current: Window, delta_steps: f64, whole: f64) {
        if !delta_steps.is_finite() {
            return;
        }
        self.set_window(current.first() + delta_steps, current.steps(), whole);
    }

    fn furthest_lane(&self, count: usize) -> u32 {
        if let Some(fit) = self.lanes_fit {
            if usize::try_from(fit.total) == Ok(count) {
                return fit.furthest;
            }
        }
        let whole = self.lanes_fit.map_or(1, |fit| fit.whole.max(1));
        u32::try_from(count)
            .unwrap_or(u32::MAX)
            .saturating_sub(whole)
    }

    fn page_lanes(&self) -> u32 {
        self.lanes_fit.map_or(1, |fit| fit.whole.max(1))
    }

    fn scroll_lanes_by(&mut self, delta: f32, count: usize) {
        if !delta.is_finite() || delta == 0.0 {
            return;
        }
        let furthest = self.furthest_lane(count);
        self.lane_carry += delta;
        let steps = self.lane_carry.trunc();
        if steps != 0.0 {
            self.lane_carry -= steps;
            let next =
                (i64::from(self.first_lane) + steps as i64).clamp(0, i64::from(furthest)) as u32;
            self.first_lane = next;
        }
        if (self.first_lane == 0 && self.lane_carry < 0.0)
            || (self.first_lane == furthest && self.lane_carry > 0.0)
        {
            self.lane_carry = 0.0;
        }
    }

    /// Which lanes to build in full: those the scroll last reported as shown (plus one
    /// cut lane) and [`LANE_MARGIN`] either side, or all of them before the first lay or
    /// when more lanes arrive after every lane fit without scrolling.
    fn built_range(&self, count: usize) -> Range<usize> {
        let Some(fit) = self.lanes_fit else {
            return 0..count;
        };
        if (fit.total as usize) < count && fit.furthest == 0 {
            return 0..count;
        }
        let whole = (fit.whole as usize).max(1);
        let max_first = count.saturating_sub(whole);
        let start = (self.first_lane as usize).min(max_first);
        let shown = whole + 1;
        let from = start.saturating_sub(LANE_MARGIN);
        let until = start
            .saturating_add(shown)
            .saturating_add(LANE_MARGIN)
            .min(count);
        from..until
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
        f64::from(shown.until) > window.first() && f64::from(shown.from) < window.until()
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
        let end = bar_map.bar_start(project.song().bars.get());
        let last = bar_map.bar_at_step(end.saturating_sub(1));
        let window = self.window(end, last.length_steps);
        let first = window.first().floor() as u64;
        let spans = bar_map.spans_in_step_range(first, window.until().ceil() as u64);
        let bars = spans
            .into_iter()
            .map(|span| Bar {
                number: span.bar as u64 + 1,
                start: span.start_step,
                steps: span.length_steps,
                beat: span.meter.steps_per_beat() as u32,
            })
            .collect();
        let time = Time {
            window,
            bars,
            end,
            playhead: session.playhead(),
        };
        let lay = project.arrangement().lay(end);
        let all_lanes = project.arrangement().lanes();
        let built = self.built_range(all_lanes.len());
        let lanes = all_lanes
            .iter()
            .enumerate()
            .map(|(at, lane)| {
                if !built.contains(&at) {
                    return blank().fixed(Extent::Lane);
                }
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
            })
            .collect();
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

    fn fit(&mut self, scrolled: &[Scrolled]) -> bool {
        let Some(lanes) = scrolled.iter().copied().find(|report| report.key == LANES) else {
            return false;
        };
        let total = lanes.total as usize;
        let built = self.built_range(total);
        let shown_start = lanes.first as usize;
        let shown_end = shown_start
            .saturating_add(lanes.whole as usize)
            .saturating_add(1)
            .min(total);
        let refill = shown_start < built.start || shown_end > built.end;
        self.first_lane = lanes.first;
        self.lanes_fit = Some(lanes);
        refill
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
        assert_eq!((time.window.first(), time.window.steps()), (0.0, 80.0));
        assert_eq!((time.end, time.playhead), (64, None));
        let bar = |number: u64| Bar {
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
            shown: Window::new(24.0, 16.0),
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

    /// A session wrapped so tests can drive live playheads, seeks and trial drags
    /// without stepping into the unbuilt timeline mapping or score compile.
    struct Probe {
        inner: Session,
        proposed: Option<(Session, Vec<cadence_model::project::Edit>)>,
        playhead: Option<u32>,
        seeked: Vec<u32>,
    }

    impl Probe {
        fn new(inner: Session) -> Self {
            Self {
                inner,
                proposed: None,
                playhead: None,
                seeked: Vec::new(),
            }
        }
    }

    fn session_of(project: Project) -> Session {
        let (near, _far) = link::open();
        Session::new(project, GrooveBank::empty(), near, Box::new(Nowhere))
    }

    impl Read for Probe {
        fn document(&self) -> &cadence_session::song::document::Document {
            self.proposed
                .as_ref()
                .map_or_else(|| self.inner.document(), |(preview, _)| preview.document())
        }

        fn path(&self) -> Option<&std::path::Path> {
            self.inner.path()
        }

        fn value(&self, address: Address) -> f32 {
            self.inner.value(address)
        }

        fn spec(&self, address: Address) -> Option<cadence_notation::spec::Spec<'_>> {
            self.inner.spec(address)
        }

        fn dirty(&self) -> bool {
            self.inner.dirty()
        }

        fn telemetry(&self) -> &cadence_playback::link::Telemetry {
            self.inner.telemetry()
        }

        fn awaiting(&self) -> bool {
            self.inner.awaiting()
        }

        fn playhead(&self) -> Option<u32> {
            self.playhead
        }

        fn flags(&self) -> &cadence_sound::mixer::LiveFlags {
            self.inner.flags()
        }

        fn unread(&self) -> &[cadence_model::store::Unread] {
            self.inner.unread()
        }
    }

    impl Author for Probe {
        fn commit(
            &mut self,
            change: Change,
        ) -> Result<
            cadence_session::song::document::Committed,
            cadence_session::song::document::Rejected,
        > {
            self.inner.commit(change)
        }

        fn open_trial(&mut self) -> Trial {
            self.inner.open_trial()
        }

        fn propose(
            &mut self,
            _trial: &Trial,
            change: Change,
        ) -> Result<(), cadence_session::song::document::Rejected> {
            let next = self
                .inner
                .document()
                .project()
                .edited(change.edits.clone())
                .map_err(cadence_session::song::document::Rejected::Refused)?;
            self.proposed = Some((session_of(next), change.edits));
            Ok(())
        }

        fn keep(
            &mut self,
            _trial: Trial,
        ) -> Result<
            Option<cadence_session::song::document::Committed>,
            cadence_session::song::document::Rejected,
        > {
            let Some((next, edits)) = self.proposed.take() else {
                return Ok(None);
            };
            let revision = next.document().revision();
            self.inner = next;
            Ok(Some(cadence_session::song::document::Committed {
                revision,
                edits,
                replaced: Vec::new(),
            }))
        }

        fn cancel(&mut self, _trial: Trial) {
            self.proposed = None;
        }
    }

    impl Perform for Probe {
        fn launch(&mut self, lane: LaneId, launch: Launch) {
            self.inner.launch(lane, launch);
        }

        fn mute(&mut self, strip: cadence_sound::mixer::StripRef, muted: bool) {
            self.inner.mute(strip, muted);
        }

        fn solo(&mut self, rack: cadence_id::RackId, soloed: bool) {
            self.inner.solo(rack, soloed);
        }
    }

    impl Audition for Probe {
        fn press(
            &mut self,
            rack: cadence_id::RackId,
            note: cadence_notation::note::MidiNote,
            velocity: cadence_playback::link::U7,
        ) {
            self.inner.press(rack, note, velocity);
        }

        fn release(&mut self, rack: cadence_id::RackId, note: cadence_notation::note::MidiNote) {
            self.inner.release(rack, note);
        }

        fn silence(&mut self) {
            self.inner.silence();
        }
    }

    impl Conduct for Probe {
        fn play(&mut self) {
            self.inner.play();
        }

        fn stop(&mut self) {
            self.inner.stop();
        }

        fn seek(&mut self, song_step: u32) {
            self.seeked.push(song_step);
        }
    }

    fn many_lanes(total: usize) -> Session {
        let base = arranged();
        let template = base.arrangement().lanes()[0].clone();
        let existing = base.arrangement().lanes().len();
        let edits = ((existing + 1)..=total).map(|number| {
            let id = LaneId::new(number as u64).expect("lane ids start at one");
            let name = cadence_model::arrangement::lane::LaneName::new(&format!("Lane {number}"))
                .expect("a unique lane name");
            arrangement::Edit::AddLane(Lane {
                id,
                name,
                ..template.clone()
            })
            .into()
        });
        session_of(base.edited(edits).expect("valid arrangement"))
    }

    fn test_axis(window: Window) -> TimeAxis {
        TimeAxis {
            left: 100.0,
            width: 800.0,
            window,
            zoom_travel: 120.0,
        }
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> cadence_view::hit::Rect {
        cadence_view::hit::Rect { x, y, w, h }
    }

    fn point(x: f32, y: f32) -> cadence_view::input::Point {
        cadence_view::input::Point { x, y }
    }

    fn pointer(phase: Phase, x: f32, y: f32) -> PointerEvent {
        PointerEvent {
            phase,
            at: point(x, y),
            modifiers: cadence_view::input::Modifiers::default(),
        }
    }

    #[test]
    fn an_item_ending_at_the_windows_start_is_omitted_and_one_crossing_it_keeps_its_real_start() {
        let session = session();
        // On lane 0 (Drums): item 1 is [0, 16), item 2 is [16, 32).
        // On lane 1 (Bass): item 5 is [0, 32).
        let lens = ScoreLens {
            shown: Window::new(16.0, 16.0),
            ..ScoreLens::default()
        };
        let view = lens.view(&session, &Subject::default());
        let lanes = lanes(&view);
        assert_eq!(shown(lanes[0]), [(2, 16, 32, "Beat", false)]);
        // Item 5 began at step 0, before the window's start at 16, and keeps from = 0.
        assert_eq!(shown(lanes[1]), [(5, 0, 32, "Line", false)]);
    }

    #[test]
    fn the_playhead_is_carried_into_the_timeline_while_playing() {
        let mut probe = Probe::new(session());
        probe.playhead = Some(24);
        let view = ScoreLens::default().view(&probe, &Subject::default());
        let time = leaves(&view).into_iter().find_map(|leaf| match leaf {
            Leaf::Ruler(Ruler(time)) => Some(time.clone()),
            _ => None,
        });
        assert_eq!(time.and_then(|time| time.playhead), Some(24));
    }

    #[test]
    fn a_press_on_the_ruler_seeks_the_step_the_point_lies_in() {
        let mut lens = ScoreLens::default();
        let mut probe = Probe::new(session());
        let mut subject = Subject::default();
        let mut status = crate::status::Status::default();
        let mut holding = false;
        let axis = test_axis(Window::new(0.0, 80.0).expect("window"));
        let mut hits = HitMap::default();
        let ruler = rect(100.0, 0.0, 800.0, 22.0);
        hits.push(cadence_view::hit::Entry {
            shape: ruler,
            halo: ruler,
            target: Target::Score(None, ScoreHit::Ruler(axis)),
        });
        // 10 points per step: x = 100 + 24.8 * 10 = 348.0 lies in step 24, not 25.
        let press = pointer(Phase::Press, 348.0, 10.0);
        let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
        assert_eq!(
            lens.respond(&Event::Pointer(&press, &hits), &mut probe, &mut ui),
            Response::Consumed
        );
        assert_eq!(probe.seeked, [24]);
    }

    #[test]
    fn dragging_an_item_rounds_travelled_steps_commits_on_release_and_cancels_on_escape() {
        let mut lens = ScoreLens::default();
        let mut probe = Probe::new(session());
        let mut subject = Subject::default();
        let mut status = crate::status::Status::default();
        let mut holding = false;
        // 10 points per step across [0, 80). Item 7 on Keys starts at step 16.
        let axis = test_axis(Window::new(0.0, 80.0).expect("window"));
        let mut hits = HitMap::default();
        let body = rect(260.0, 80.0, 160.0, 32.0);
        hits.push(cadence_view::hit::Entry {
            shape: body,
            halo: body,
            target: Target::Score(
                None,
                ScoreHit::Item {
                    item: item(7),
                    axis,
                },
            ),
        });
        let press = pointer(Phase::Press, 300.0, 96.0);
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            assert_eq!(
                lens.respond(&Event::Pointer(&press, &hits), &mut probe, &mut ui),
                Response::Consumed
            );
        }
        assert!(holding);
        assert_eq!(subject.item, Some(item(7)));

        // Drag +16 points (+1.6 steps -> rounds to +2, not +1): start becomes 18.
        let moved = pointer(Phase::Move, 316.0, 96.0);
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Pointer(&moved, &hits), &mut probe, &mut ui);
        }
        let start = |probe: &Probe| {
            probe
                .document()
                .project()
                .arrangement()
                .item(item(7))
                .map(|(_, item)| item.start())
        };
        assert_eq!(start(&probe), Some(18));

        let release = pointer(Phase::Release, 316.0, 96.0);
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Pointer(&release, &hits), &mut probe, &mut ui);
        }
        assert!(!holding);
        assert_eq!(start(&probe), Some(18));
        assert_eq!(status.line(), Some("Moved item"));

        // A second drag cancelled with Escape leaves the item at 18.
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Pointer(&press, &hits), &mut probe, &mut ui);
            let moved = pointer(Phase::Move, 340.0, 96.0);
            lens.respond(&Event::Pointer(&moved, &hits), &mut probe, &mut ui);
        }
        assert_eq!(start(&probe), Some(22));
        let esc = cadence_view::input::KeyPress {
            key: Key::Escape,
            modifiers: cadence_view::input::Modifiers::default(),
            repeat: false,
        };
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Key(&esc), &mut probe, &mut ui);
        }
        assert!(!holding);
        assert_eq!(start(&probe), Some(18));
    }

    #[test]
    fn only_the_lanes_in_view_plus_the_margin_are_built_once_the_scroll_reports() {
        let session = many_lanes(16);
        let mut lens = ScoreLens::default();
        // Before any scroll report, all sixteen lanes are built.
        let initial = lens.view(&session, &Subject::default());
        assert_eq!(lanes(&initial).len(), 16);

        // Once the scroll reports showing 3 whole lanes from index 6, only 4..12 are
        // built in full (6 - 2 through 6 + 3 + 1 + 2), while the scroll still holds 16.
        lens.fit(&[Scrolled {
            tile: None,
            key: LANES,
            first: 6,
            whole: 3,
            total: 16,
            furthest: 13,
        }]);
        let view = lens.view(&session, &Subject::default());
        let built_ids: Vec<u64> = lanes(&view).iter().map(|lane| lane.lane.get()).collect();
        // Lane IDs are 1-based, so indices 4..12 are IDs 5..=12.
        assert_eq!(built_ids, [5, 6, 7, 8, 9, 10, 11, 12]);
        let scroll_children = match &view.content {
            Content::Dock(dock) => match &dock.centre.content {
                Content::Layers(children) => match &children[1].content {
                    Content::Scroll(scroll) => scroll.stack.children.len(),
                    _ => panic!("expected scroll"),
                },
                _ => panic!("expected layers"),
            },
            _ => panic!("expected dock"),
        };
        assert_eq!(scroll_children, 16);
    }

    #[test]
    fn wheel_pinch_scrollbar_and_keys_scroll_lanes_and_zoom_about_the_cursor() {
        let mut probe = Probe::new(many_lanes(12));
        let mut lens = ScoreLens::default();
        lens.fit(&[Scrolled {
            tile: None,
            key: LANES,
            first: 0,
            whole: 4,
            total: 12,
            furthest: 8,
        }]);
        let mut subject = Subject::default();
        let mut status = crate::status::Status::default();
        let mut holding = false;

        let make_hits = |window: Window| {
            let axis = test_axis(window);
            let mut hits = HitMap::default();
            let room = rect(0.0, 22.0, 900.0, 144.0);
            hits.push(cadence_view::hit::Entry {
                shape: room,
                halo: room,
                target: Target::Scroll(
                    None,
                    ScrollHit {
                        key: LANES,
                        along: Axis::Down,
                        part: ScrollPart::Room { child: 36.0 },
                    },
                ),
            });
            let ground = rect(100.0, 22.0, 800.0, 144.0);
            hits.push(cadence_view::hit::Entry {
                shape: ground,
                halo: ground,
                target: Target::Score(None, ScoreHit::Timeline(axis)),
            });
            let track = rect(894.0, 60.0, 4.0, 100.0);
            hits.push(cadence_view::hit::Entry {
                shape: track,
                halo: track,
                target: Target::Scroll(
                    None,
                    ScrollHit {
                        key: LANES,
                        along: Axis::Down,
                        part: ScrollPart::Track(Toward::End),
                    },
                ),
            });
            let thumb = rect(894.0, 24.0, 4.0, 36.0);
            hits.push(cadence_view::hit::Entry {
                shape: thumb,
                halo: thumb,
                target: Target::Scroll(
                    None,
                    ScrollHit {
                        key: LANES,
                        along: Axis::Down,
                        part: ScrollPart::Thumb { travel: 80.0 },
                    },
                ),
            });
            (axis, hits)
        };

        // Pinch 2x at x = 300 (quarter across 100..900 -> step 20 of 0..80):
        // window becomes [10, 50) so step 20 stays at x = 300.
        let (axis, hits) = make_hits(Window::new(0.0, 80.0).expect("window"));
        let pinch = Pinch {
            at: point(300.0, 80.0),
            by: 2.0,
            modifiers: cadence_view::input::Modifiers::default(),
        };
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            assert_eq!(
                lens.respond(&Event::Pinch(&pinch, &hits), &mut probe, &mut ui),
                Response::Consumed
            );
        }
        let zoomed = lens.shown.expect("zoomed window");
        assert!((zoomed.first() - 10.0).abs() < 1e-6);
        assert!((zoomed.steps() - 40.0).abs() < 1e-6);
        assert!((axis.showing(zoomed).x(20.0) - 300.0).abs() < 1e-3);

        // Horizontal wheel left by -40 points (2 steps at 20 pts/step) advances first to 12.
        let (_, hits) = make_hits(zoomed);
        let pan = Scroll {
            at: point(300.0, 80.0),
            by: cadence_view::input::Offset { x: -40.0, y: 0.0 },
            modifiers: cadence_view::input::Modifiers::default(),
        };
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Scroll(&pan, &hits), &mut probe, &mut ui);
        }
        assert!((lens.shown.expect("panned").first() - 12.0).abs() < 1e-6);

        // Three small vertical trackpad events of -12 points accumulate to 1 lane (36 pts).
        let step_down = Scroll {
            at: point(300.0, 80.0),
            by: cadence_view::input::Offset { x: 0.0, y: -12.0 },
            modifiers: cadence_view::input::Modifiers::default(),
        };
        for expected in [0, 0, 1] {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Scroll(&step_down, &hits), &mut probe, &mut ui);
            assert_eq!(lens.first_lane, expected);
        }

        // Clicking the track below the thumb pages by `whole` (4): 1 -> 5.
        let track_press = pointer(Phase::Press, 896.0, 100.0);
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Pointer(&track_press, &hits), &mut probe, &mut ui);
        }
        assert_eq!(lens.first_lane, 5);

        // Dragging the thumb down 30 of 80 travel moves +3 lanes (5 -> 8), Escape restores 5.
        let thumb_press = pointer(Phase::Press, 896.0, 30.0);
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Pointer(&thumb_press, &hits), &mut probe, &mut ui);
            let drag = pointer(Phase::Move, 896.0, 60.0);
            lens.respond(&Event::Pointer(&drag, &hits), &mut probe, &mut ui);
        }
        assert!(holding);
        assert_eq!(lens.first_lane, 8);
        let esc = cadence_view::input::KeyPress {
            key: Key::Escape,
            modifiers: cadence_view::input::Modifiers::default(),
            repeat: false,
        };
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Key(&esc), &mut probe, &mut ui);
        }
        assert!(!holding);
        assert_eq!(lens.first_lane, 5);

        // Command-wheel zoom out by -120 points (1 zoom_travel) doubles span (40 -> 80 -> fit).
        let zoom_out = Scroll {
            at: point(300.0, 80.0),
            by: cadence_view::input::Offset { x: 0.0, y: -120.0 },
            modifiers: cadence_view::input::Modifiers {
                command: true,
                ..cadence_view::input::Modifiers::default()
            },
        };
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Scroll(&zoom_out, &hits), &mut probe, &mut ui);
        }
        assert_eq!(lens.shown, None);

        // ZoomIn / ZoomOut / ZoomFit commands and PageUp/End/Home keys.
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Command(Command::ZoomIn), &mut probe, &mut ui);
            assert_eq!(lens.shown.map(|w| w.steps()), Some(40.0));
            lens.respond(&Event::Command(Command::ZoomFit), &mut probe, &mut ui);
            assert_eq!(lens.shown, None);
            let press = |key| cadence_view::input::KeyPress {
                key,
                modifiers: cadence_view::input::Modifiers::default(),
                repeat: false,
            };
            lens.respond(&Event::Key(&press(Key::PageUp)), &mut probe, &mut ui);
            assert_eq!(lens.first_lane, 1);
            lens.respond(&Event::Key(&press(Key::End)), &mut probe, &mut ui);
            assert_eq!(lens.first_lane, 8);
            lens.respond(&Event::Key(&press(Key::Home)), &mut probe, &mut ui);
            assert_eq!(lens.first_lane, 0);
        }
    }

    #[test]
    fn shift_wheel_track_start_thumb_cancel_arrow_keys_and_zoom_out_move_the_score() {
        let mut probe = Probe::new(many_lanes(12));
        let mut lens = ScoreLens::default();
        lens.fit(&[Scrolled {
            tile: None,
            key: LANES,
            first: 5,
            whole: 4,
            total: 12,
            furthest: 8,
        }]);
        let mut subject = Subject::default();
        let mut status = crate::status::Status::default();
        let mut holding = false;

        let make_hits = |window: Window| {
            let axis = test_axis(window);
            let mut hits = HitMap::default();
            let room = rect(0.0, 22.0, 900.0, 144.0);
            hits.push(cadence_view::hit::Entry {
                shape: room,
                halo: room,
                target: Target::Scroll(
                    None,
                    ScrollHit {
                        key: LANES,
                        along: Axis::Down,
                        part: ScrollPart::Room { child: 36.0 },
                    },
                ),
            });
            let ground = rect(100.0, 22.0, 800.0, 144.0);
            hits.push(cadence_view::hit::Entry {
                shape: ground,
                halo: ground,
                target: Target::Score(None, ScoreHit::Timeline(axis)),
            });
            let track_start = rect(894.0, 24.0, 4.0, 36.0);
            hits.push(cadence_view::hit::Entry {
                shape: track_start,
                halo: track_start,
                target: Target::Scroll(
                    None,
                    ScrollHit {
                        key: LANES,
                        along: Axis::Down,
                        part: ScrollPart::Track(Toward::Start),
                    },
                ),
            });
            let thumb = rect(894.0, 60.0, 4.0, 36.0);
            hits.push(cadence_view::hit::Entry {
                shape: thumb,
                halo: thumb,
                target: Target::Scroll(
                    None,
                    ScrollHit {
                        key: LANES,
                        along: Axis::Down,
                        part: ScrollPart::Thumb { travel: 80.0 },
                    },
                ),
            });
            hits
        };

        let press_key = |key| KeyPress {
            key,
            modifiers: cadence_view::input::Modifiers::default(),
            repeat: false,
        };

        // Zoom in twice (80 -> 40 -> 20) then ZoomOut back to 40, keeping centre at 40.
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Command(Command::ZoomIn), &mut probe, &mut ui);
            lens.respond(&Event::Command(Command::ZoomIn), &mut probe, &mut ui);
            assert_eq!(
                lens.shown.map(|w| (w.first(), w.steps())),
                Some((30.0, 20.0))
            );
            lens.respond(&Event::Command(Command::ZoomOut), &mut probe, &mut ui);
            assert_eq!(
                lens.shown.map(|w| (w.first(), w.steps())),
                Some((20.0, 40.0))
            );
        }

        // Shift+vertical-wheel pans horizontally without scrolling lanes vertically.
        let hits = make_hits(lens.shown.expect("zoomed"));
        let shift_wheel = Scroll {
            at: point(300.0, 80.0),
            by: cadence_view::input::Offset { x: 0.0, y: -40.0 },
            modifiers: cadence_view::input::Modifiers {
                shift: true,
                ..cadence_view::input::Modifiers::default()
            },
        };
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Scroll(&shift_wheel, &hits), &mut probe, &mut ui);
        }
        assert!((lens.shown.expect("panned").first() - 22.0).abs() < 1e-6);
        assert_eq!(lens.first_lane, 5);

        // Left and Right keys pan by a quarter of the visible span (10 steps).
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Key(&press_key(Key::Right)), &mut probe, &mut ui);
            assert!((lens.shown.expect("right").first() - 32.0).abs() < 1e-6);
            lens.respond(&Event::Key(&press_key(Key::Left)), &mut probe, &mut ui);
            assert!((lens.shown.expect("left").first() - 22.0).abs() < 1e-6);
        }

        // Up and Down keys move one lane at a time.
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Key(&press_key(Key::Up)), &mut probe, &mut ui);
            assert_eq!(lens.first_lane, 4);
            lens.respond(&Event::Key(&press_key(Key::Down)), &mut probe, &mut ui);
            assert_eq!(lens.first_lane, 5);
        }

        // Clicking Track(Toward::Start) pages up by `whole` (4): 5 -> 1.
        let track_press = pointer(Phase::Press, 896.0, 40.0);
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Pointer(&track_press, &hits), &mut probe, &mut ui);
        }
        assert_eq!(lens.first_lane, 1);

        // ThumbDrag Phase::Cancel restores `origin_first` and releases the hold.
        let thumb_press = pointer(Phase::Press, 896.0, 70.0);
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Pointer(&thumb_press, &hits), &mut probe, &mut ui);
            let drag = pointer(Phase::Move, 896.0, 110.0);
            lens.respond(&Event::Pointer(&drag, &hits), &mut probe, &mut ui);
        }
        assert!(holding);
        assert_eq!(lens.first_lane, 5);
        let cancel = pointer(Phase::Cancel, 896.0, 110.0);
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Pointer(&cancel, &hits), &mut probe, &mut ui);
        }
        assert!(!holding);
        assert_eq!(lens.first_lane, 1);
    }

    #[test]
    fn navigation_keys_do_not_leak_during_drags_and_non_finite_or_extreme_inputs_stay_sane() {
        let mut probe = Probe::new(many_lanes(12));
        let mut lens = ScoreLens {
            shown: Window::new(20.0, 40.0),
            ..ScoreLens::default()
        };
        lens.fit(&[Scrolled {
            tile: None,
            key: LANES,
            first: 4,
            whole: 4,
            total: 12,
            furthest: 8,
        }]);
        let mut subject = Subject::default();
        let mut status = crate::status::Status::default();
        let mut holding = false;

        let axis = test_axis(lens.shown.expect("zoomed"));
        let mut hits = HitMap::default();
        let body = rect(200.0, 80.0, 160.0, 32.0);
        hits.push(cadence_view::hit::Entry {
            shape: body,
            halo: body,
            target: Target::Score(
                None,
                ScoreHit::Item {
                    item: item(7),
                    axis,
                },
            ),
        });
        let thumb = rect(894.0, 60.0, 4.0, 36.0);
        hits.push(cadence_view::hit::Entry {
            shape: thumb,
            halo: thumb,
            target: Target::Scroll(
                None,
                ScrollHit {
                    key: LANES,
                    along: Axis::Down,
                    part: ScrollPart::Thumb { travel: 80.0 },
                },
            ),
        });

        let press_key = |key| KeyPress {
            key,
            modifiers: cadence_view::input::Modifiers::default(),
            repeat: false,
        };

        // During an item drag, navigation keys leave window and first_lane untouched.
        let item_press = pointer(Phase::Press, 240.0, 96.0);
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Pointer(&item_press, &hits), &mut probe, &mut ui);
            for key in [
                Key::Right,
                Key::Left,
                Key::Home,
                Key::Up,
                Key::Down,
                Key::PageUp,
                Key::PageDown,
                Key::End,
            ] {
                assert_eq!(
                    lens.respond(&Event::Key(&press_key(key)), &mut probe, &mut ui),
                    Response::Consumed
                );
            }
            assert_eq!(lens.shown, Window::new(20.0, 40.0));
            assert_eq!(lens.first_lane, 4);
            let cancel = pointer(Phase::Cancel, 240.0, 96.0);
            lens.respond(&Event::Pointer(&cancel, &hits), &mut probe, &mut ui);
        }
        assert!(!holding);

        // During a thumb drag, navigation keys and NaN pointer y leave first_lane intact.
        let thumb_press = pointer(Phase::Press, 896.0, 70.0);
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Pointer(&thumb_press, &hits), &mut probe, &mut ui);
            assert_eq!(
                lens.respond(&Event::Key(&press_key(Key::Up)), &mut probe, &mut ui),
                Response::Consumed
            );
            assert_eq!(lens.first_lane, 4);
            let nan_move = pointer(Phase::Move, 896.0, f32::NAN);
            lens.respond(&Event::Pointer(&nan_move, &hits), &mut probe, &mut ui);
            assert_eq!(lens.first_lane, 4);
            let release = pointer(Phase::Release, 896.0, 70.0);
            lens.respond(&Event::Pointer(&release, &hits), &mut probe, &mut ui);
        }
        assert!(!holding);

        // Non-finite anchor_x leaves the zoomed window intact instead of resetting to None.
        let before = lens.shown;
        lens.zoom_about(axis, f32::NAN, 2.0, 80.0);
        assert_eq!(lens.shown, before);

        // Huge finite Cmd+wheel deltas clamp to LEAST_STEPS and full fit instead of
        // overflowing to infinity or zero and turning into a no-op.
        let huge_in = Scroll {
            at: point(240.0, 96.0),
            by: cadence_view::input::Offset { x: 0.0, y: 1.0e6 },
            modifiers: cadence_view::input::Modifiers {
                command: true,
                ..cadence_view::input::Modifiers::default()
            },
        };
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Scroll(&huge_in, &hits), &mut probe, &mut ui);
        }
        assert_eq!(lens.shown.map(|w| w.steps()), Some(LEAST_STEPS));

        let huge_out = Scroll {
            at: point(240.0, 96.0),
            by: cadence_view::input::Offset { x: 0.0, y: -1.0e6 },
            modifiers: cadence_view::input::Modifiers {
                command: true,
                ..cadence_view::input::Modifiers::default()
            },
        };
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            lens.respond(&Event::Scroll(&huge_out, &hits), &mut probe, &mut ui);
        }
        assert_eq!(lens.shown, None);
    }

    #[test]
    fn growing_the_viewport_or_adding_lanes_never_leaves_visible_lanes_unbuilt() {
        // Growing from a 6-lane viewport to show all 20 lanes exposes unbuilt lanes.
        let twenty = many_lanes(20);
        let mut lens = ScoreLens::default();
        assert!(!lens.fit(&[Scrolled {
            tile: None,
            key: LANES,
            first: 0,
            whole: 6,
            total: 20,
            furthest: 14,
        }]));
        assert_eq!(lanes(&lens.view(&twenty, &Subject::default())).len(), 9);
        // Steady fit needs no refill.
        assert!(!lens.fit(&[Scrolled {
            tile: None,
            key: LANES,
            first: 0,
            whole: 6,
            total: 20,
            furthest: 14,
        }]));
        // Growing the viewport to show all 20 exposes lanes past 0..9, so fit asks for
        // one refill, after which all 20 lanes are built and the follow-up fit is steady.
        assert!(lens.fit(&[Scrolled {
            tile: None,
            key: LANES,
            first: 0,
            whole: 20,
            total: 20,
            furthest: 0,
        }]));
        assert_eq!(lanes(&lens.view(&twenty, &Subject::default())).len(), 20);
        assert!(!lens.fit(&[Scrolled {
            tile: None,
            key: LANES,
            first: 0,
            whole: 20,
            total: 20,
            furthest: 0,
        }]));

        // When 3 lanes fit without scrolling and the song grows to 16 lanes (even with End
        // pressed before the next fit), built_range builds all 16 lanes.
        let mut grown = ScoreLens::default();
        assert!(!grown.fit(&[Scrolled {
            tile: None,
            key: LANES,
            first: 0,
            whole: 3,
            total: 3,
            furthest: 0,
        }]));
        let sixteen = many_lanes(16);
        assert_eq!(lanes(&grown.view(&sixteen, &Subject::default())).len(), 16);

        let mut probe = Probe::new(many_lanes(16));
        let mut subject = Subject::default();
        let mut status = crate::status::Status::default();
        let mut holding = false;
        let end = KeyPress {
            key: Key::End,
            modifiers: cadence_view::input::Modifiers::default(),
            repeat: false,
        };
        {
            let mut ui = Ui::new(&mut subject, &mut status, &mut holding);
            grown.respond(&Event::Key(&end), &mut probe, &mut ui);
        }
        assert_eq!(lanes(&grown.view(&sixteen, &Subject::default())).len(), 16);
    }
}
