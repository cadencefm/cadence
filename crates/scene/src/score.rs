//! The Score's timeline: the bar ruler, the ground under the lanes, and each lane with
//! what shows on it.
//!
//! Each maps the song's steps to the room it is given through one [`TimeAxis`], and
//! hands the same axis to what a pointer there touches, so that a step drawn at a
//! point is the step pointed at there.

use crate::display::{Border, Color, Corners, Hatch, Quad};
use crate::label::{set, Set};
use crate::leaf::Shown;
use crate::metrics::{Length, Metrics, Radius, Stroke};
use crate::paint::Pen;
use cadence_view::hit::{Rect, ScoreHit, Target, TimeAxis};
use cadence_view::layout::{Axis, Space, TextSize};
use cadence_view::score::{Bar, ItemView, LaneView, Ruler, Time, Timeline, Window};

/// How the window lies across `rect`.
fn axis(window: Window, rect: Rect, metrics: &Metrics) -> TimeAxis {
    TimeAxis {
        left: rect.x,
        width: rect.w,
        window,
        zoom_travel: metrics.length(Length::ZoomTravel),
    }
}

/// A line straight down `rect` at `x`, `width` wide.
fn upright(rect: Rect, x: f32, width: f32, color: Color) -> Quad {
    let line = Rect {
        x,
        w: width,
        ..rect
    };
    Quad::solid(line, color)
}

/// The lines a silence and the time past the song's end are hatched with.
fn hatch(pen: &Pen<'_>) -> Hatch {
    Hatch {
        spacing: pen.length(Length::Hatch),
        width: pen.length(Length::HatchLine),
    }
}

/// Draws a line straight down `rect` at `x`, where `x` lies across `rect`.
fn rule(pen: &mut Pen<'_>, rect: Rect, x: f32, color: Color) {
    let width = pen.length(Stroke::Hairline);
    if x >= rect.x && x + width <= rect.x + rect.w {
        pen.draw(upright(rect, x, width, color));
    }
}

/// Where a step of a bar, counted from the bar's first, starts.
fn step_of(bar: &Bar, at: u32) -> f64 {
    bar.start as f64 + f64::from(at)
}
/// How many bars apart the bars that are marked lie: the fewest, a power of two, for
/// which a mark has `room`.
fn marked_every(time: &Time, axis: &TimeAxis, room: f32) -> u32 {
    let shortest = time.bars.iter().map(|bar| bar.steps).min().unwrap_or(1);
    let bar = shortest as f32 * axis.points_per_step();
    let mut every = 1u32;
    while bar * (every as f32) < room && every < u32::MAX / 2 {
        every *= 2;
    }
    every
}

/// Whether a bar is marked, when every so many are.
fn marked(bar: &Bar, every: u32) -> bool {
    bar.number
        .saturating_sub(1)
        .is_multiple_of(u64::from(every))
}

/// The playhead, over every tile, where it lies in the window.
fn playhead(pen: &mut Pen<'_>, time: &Time, axis: &TimeAxis, rect: Rect) {
    let Some(step) = time.playhead else {
        return;
    };
    let width = pen.length(Stroke::Accent);
    let half = width / 2.0;
    let x = axis.x(f64::from(step));
    if x + half <= rect.x || x - half >= rect.x + rect.w {
        return;
    }
    let quad = Quad {
        glow: pen.theme.glow.playhead,
        ..upright(rect, x - half, width, pen.theme.accent.playhead)
    };
    pen.floating(|pen| pen.draw(quad));
}

/// What lies past the song's end in `rect`, if any of it does.
fn past_end(time: &Time, axis: &TimeAxis, rect: Rect) -> Option<Rect> {
    let x = axis.x(time.end as f64).max(rect.x);
    let right = rect.x + rect.w;
    (x < right).then_some(Rect {
        x,
        w: right - x,
        ..rect
    })
}

impl Shown for Ruler {
    fn content(&self, _axis: Axis, _metrics: &Metrics) -> f32 {
        0.0
    }

    fn pointed(&self) -> bool {
        true
    }

    fn paint(&self, pen: &mut Pen<'_>, rect: Rect) {
        pen.clipped(rect, |pen| ruler(pen, &self.0, rect));
    }
}

/// The bar ruler: bars numbered where there is room for their numbers, the rest
/// ticked, and each beat ticked where every bar is numbered.
fn ruler(pen: &mut Pen<'_>, time: &Time, rect: Rect) {
    let theme = pen.theme;
    let axis = axis(time.window, rect, pen.metrics);
    let hairline = pen.length(Stroke::Hairline);
    if let Some(past) = past_end(time, &axis, rect) {
        pen.draw(Quad::solid(past, theme.surface.recessed));
    }

    let size = TextSize::Caption;
    let font = pen.metrics.font(false);
    let digits = time
        .bars
        .last()
        .map_or(1, |bar| bar.number.to_string().len());
    let number = font.width(&"0".repeat(digits), pen.length(size));
    let pad = pen.length(Space::Xs);
    let every = marked_every(time, &axis, number + 2.0 * pad);
    let tick = pen.length(Length::Tick).min(rect.h);
    let ticks = Rect {
        y: rect.y + rect.h - tick,
        h: tick,
        ..rect
    };
    for bar in &time.bars {
        let x = axis.x(bar.start as f64);
        if marked(bar, every) {
            rule(pen, rect, x, theme.border.bar);
            let room = Rect {
                x: x + pad,
                w: number + pad,
                h: rect.h - tick,
                ..rect
            };
            let how = Set::of(size, theme.ink.secondary);
            set(pen, &bar.number.to_string(), room, how);
        } else {
            rule(pen, ticks, x, theme.border.bar);
        }
        let beat = bar.beat as f32 * axis.points_per_step();
        if every == 1 && bar.beat > 0 && beat >= pen.length(Length::GridLeast) {
            let beats = (bar.beat..bar.steps).step_by(bar.beat as usize);
            for at in beats {
                let x = axis.x(step_of(bar, at));
                rule(pen, ticks, x, theme.border.beat);
            }
        }
    }
    let edge = Rect {
        y: rect.y + rect.h - hairline,
        h: hairline,
        ..rect
    };
    pen.draw(Quad::solid(edge, theme.border.hairline));
    playhead(pen, time, &axis, rect);
    pen.hit(rect, |tile| Target::Score(tile, ScoreHit::Ruler(axis)));
}

impl Shown for Timeline {
    fn content(&self, _axis: Axis, _metrics: &Metrics) -> f32 {
        0.0
    }

    fn pointed(&self) -> bool {
        true
    }

    fn paint(&self, pen: &mut Pen<'_>, rect: Rect) {
        pen.clipped(rect, |pen| ground(pen, &self.0, rect));
    }
}

/// The ground under the lanes: its step, beat and bar lines as close as the table
/// lets them lie, and the time past the song's end hatched.
fn ground(pen: &mut Pen<'_>, time: &Time, rect: Rect) {
    let theme = pen.theme;
    let axis = axis(time.window, rect, pen.metrics);
    let least = pen.length(Length::GridLeast);
    let room = |steps: u32| steps as f32 * axis.points_per_step() >= least;
    let every = marked_every(time, &axis, least);
    for bar in &time.bars {
        if room(1) {
            for at in 1..bar.steps {
                rule(pen, rect, axis.x(step_of(bar, at)), theme.border.step);
            }
        }
        if bar.beat > 0 && room(bar.beat) {
            for at in (bar.beat..bar.steps).step_by(bar.beat as usize) {
                rule(pen, rect, axis.x(step_of(bar, at)), theme.border.beat);
            }
        }
        if marked(bar, every) {
            rule(pen, rect, axis.x(bar.start as f64), theme.border.bar);
        }
    }
    if let Some(past) = past_end(time, &axis, rect) {
        let hatch = Quad {
            hatch: Some(hatch(pen)),
            ..Quad::solid(past, theme.border.hatch)
        };
        pen.draw(Quad::solid(past, theme.surface.recessed));
        pen.draw(hatch);
        rule(pen, rect, past.x, theme.border.bar);
    }
    playhead(pen, time, &axis, rect);
    pen.hit(rect, |tile| Target::Score(tile, ScoreHit::Timeline(axis)));
}

impl Shown for LaneView {
    fn content(&self, _axis: Axis, _metrics: &Metrics) -> f32 {
        0.0
    }

    fn pointed(&self) -> bool {
        true
    }

    fn paint(&self, pen: &mut Pen<'_>, rect: Rect) {
        let axis = axis(self.window, rect, pen.metrics);
        let hairline = pen.length(Stroke::Hairline);
        let edge = Rect {
            y: rect.y + rect.h - hairline,
            h: hairline,
            ..rect
        };
        pen.draw(Quad::solid(edge, pen.theme.border.subtle));
        let lane = self.lane;
        pen.hit(rect, |tile| {
            Target::Score(tile, ScoreHit::Lane { lane, axis })
        });
        pen.clipped(rect, |pen| {
            for item in &self.items {
                clip(pen, item, self, &axis, rect);
            }
        });
    }
}

/// One stretch where an item shows: a tinted body with an accent bar along its top
/// and its name, or a hatched body for a silence.
fn clip(pen: &mut Pen<'_>, item: &ItemView, lane: &LaneView, axis: &TimeAxis, rect: Rect) {
    let theme = pen.theme;
    let inset = pen.length(Space::Xs);
    let left = axis.x(f64::from(item.from));
    let body = Rect {
        x: left,
        y: rect.y + inset,
        w: axis.x(f64::from(item.until)) - left,
        h: (rect.h - 2.0 * inset).max(0.0),
    };
    let hue = theme.lane(lane.hue.0);
    let radius = pen.length(Radius::Clip).min(body.w / 2.0).max(0.0);
    let border = if item.selected {
        Border {
            color: theme.border.focus,
            width: pen.length(Stroke::Focus),
        }
    } else {
        Border {
            color: theme.border.hairline,
            width: pen.length(Stroke::Hairline),
        }
    };
    if item.silence {
        pen.draw(Quad {
            corners: Corners::all(radius),
            border: Some(border),
            hatch: Some(hatch(pen)),
            ..Quad::solid(body, theme.border.hatch)
        });
    } else {
        pen.draw(Quad {
            corners: Corners::all(radius),
            border: Some(border),
            ..Quad::solid(body, theme.clip(lane.hue.0, item.selected))
        });
        let accent = pen.length(Stroke::Accent);
        let bar = Rect {
            x: body.x + radius,
            w: (body.w - 2.0 * radius).max(0.0),
            h: accent,
            ..body
        };
        pen.draw(Quad {
            corners: Corners::all(accent / 2.0),
            ..Quad::solid(bar, hue)
        });
    }
    let pad = pen.length(Space::Sm);
    let size = TextSize::Caption;
    let line = pen.metrics.font(false).line(pen.length(size));
    let title = Rect {
        x: body.x + pad,
        y: body.y + pen.length(Stroke::Accent) + inset,
        w: body.w - 2.0 * pad,
        h: line,
    };
    let ink = if item.silence {
        theme.ink.muted
    } else {
        theme.ink.primary
    };
    pen.clipped(body, |pen| set(pen, &item.name, title, Set::of(size, ink)));
    let (id, axis) = (item.item, *axis);
    pen.hit(body, |tile| {
        Target::Score(tile, ScoreHit::Item { item: id, axis })
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose;
    use crate::display::{Fill, Layer, Shape};
    use crate::testing::{frame, quads, texts, SCREEN};
    use crate::theme::Theme;
    use crate::{Scene, Viewport};
    use cadence_id::{ItemId, LaneId};
    use cadence_view::hit::Entry;
    use cadence_view::input::Point;
    use cadence_view::layout::{column, lane, layers, ruler, timeline, Extent, Node};
    use cadence_view::leaf::Hue;
    use cadence_view::score::Bar;

    const LANE: LaneId = match LaneId::new(4) {
        Some(lane) => lane,
        None => LaneId::FIRST,
    };

    fn id(number: u64) -> ItemId {
        ItemId::new(number).unwrap_or(ItemId::FIRST)
    }

    fn window() -> Window {
        Window::new(16.0, 64.0).expect("a window in the song")
    }

    /// Steps 16 to 80 across 800 points: 12.5 points a step, the song ending at 72
    /// and playing step 24.
    fn time() -> Time {
        let bar = |number: u64| Bar {
            number,
            start: (number - 1) * 16,
            steps: 16,
            beat: 4,
        };
        Time {
            window: window(),
            bars: (2..=5).map(bar).collect(),
            end: 72,
            playhead: Some(24),
        }
    }

    fn item(id: u64, from: u32, until: u32, silence: bool) -> ItemView {
        ItemView {
            item: self::id(id),
            from,
            until,
            name: format!("Item {id}"),
            selected: id == 2,
            silence,
        }
    }

    /// A ruler over a lane, both over the timeline's ground.
    fn score() -> Node {
        let view = LaneView {
            lane: LANE,
            hue: Hue(1),
            window: window(),
            items: vec![
                item(1, 16, 32, false),
                item(2, 40, 48, false),
                item(3, 60, 90, true),
            ],
        };
        let rows = column(
            cadence_view::layout::Space::None,
            vec![
                ruler(Ruler(time())).fixed(Extent::Ruler),
                lane(view).fixed(Extent::Lane),
            ],
        );
        layers(vec![timeline(Timeline(time())), rows])
    }

    fn axis() -> TimeAxis {
        TimeAxis {
            left: 0.0,
            width: 800.0,
            window: window(),
            zoom_travel: 120.0,
        }
    }

    fn at(x: f32, y: f32) -> Option<Target> {
        let scene = compose(&frame(score(), 1.0), SCREEN);
        scene
            .hits
            .at(Point { x, y })
            .map(|entry: &Entry| entry.target)
    }

    #[test]
    fn an_item_is_drawn_from_its_first_step_to_its_last_inset_in_its_lane_and_clipped_to_it() {
        let scene = compose(&frame(score(), 1.0), SCREEN);
        let lane = Rect {
            x: 0.0,
            y: 22.0,
            w: 800.0,
            h: 36.0,
        };
        let bodies: Vec<(Rect, Rect)> = quads(&scene, Layer::Base)
            .into_iter()
            .filter(|(quad, _)| quad.border.is_some() && quad.rect.y == 24.0)
            .map(|(quad, clip)| (quad.rect, clip))
            .collect();
        let body = |x: f32, w: f32| Rect {
            x,
            y: 24.0,
            w,
            h: 32.0,
        };
        assert_eq!(
            bodies,
            [
                (body(0.0, 200.0), lane),
                (body(300.0, 100.0), lane),
                (body(550.0, 375.0), lane),
            ]
        );
        let tinted = quads(&scene, Layer::Base).into_iter().find(|(quad, _)| {
            quad.rect == body(0.0, 200.0)
                && quad.fill == Fill::Solid(Theme::CADENCE_DARK.clip(1, false))
        });
        assert!(tinted.is_some());
    }

    #[test]
    fn a_silence_is_hatched_and_a_selected_item_wears_the_focus_rim() {
        let scene = compose(&frame(score(), 1.0), SCREEN);
        let quads = quads(&scene, Layer::Base);
        let find = |x: f32| {
            quads
                .iter()
                .find(|(quad, _)| quad.rect.x == x && quad.rect.y == 24.0)
        };
        let silence = find(550.0).map(|(quad, _)| quad.hatch.is_some());
        let selected = find(300.0)
            .and_then(|(quad, _)| quad.border)
            .map(|border| border.color);
        assert_eq!(silence, Some(true));
        assert_eq!(selected, Some(Theme::CADENCE_DARK.border.focus));
    }

    #[test]
    fn a_pointer_on_an_item_touches_it_on_the_lane_the_lane_and_under_the_lanes_the_ground() {
        let item = ScoreHit::Item {
            item: id(2),
            axis: axis(),
        };
        let empty = ScoreHit::Lane {
            lane: LANE,
            axis: axis(),
        };
        let ground = ScoreHit::Timeline(axis());
        assert_eq!(at(350.0, 40.0), Some(Target::Score(None, item)));
        assert_eq!(at(450.0, 40.0), Some(Target::Score(None, empty)));
        assert_eq!(at(450.0, 300.0), Some(Target::Score(None, ground)));
    }

    #[test]
    fn the_ruler_turns_a_point_across_it_into_the_step_there() {
        let Some(Target::Score(None, ScoreHit::Ruler(axis))) = at(100.0, 10.0) else {
            panic!("the ruler is not there");
        };
        assert_eq!(axis, self::axis());
        assert_eq!(axis.step(100.0), 24.0);
        assert_eq!(axis.x(24.0), 100.0);
    }

    #[test]
    fn the_ruler_numbers_each_bar_from_its_line() {
        let scene = compose(&frame(score(), 1.0), SCREEN);
        let numbers: Vec<(String, f32)> = texts(&scene, Layer::Base)
            .into_iter()
            .filter(|text| text.at.y < 22.0)
            .map(|text| (text.text, text.at.x))
            .collect();
        assert_eq!(
            numbers,
            [
                ("2".to_owned(), 2.0),
                ("3".to_owned(), 202.0),
                ("4".to_owned(), 402.0),
                ("5".to_owned(), 602.0),
            ]
        );
    }

    #[test]
    fn the_playhead_is_drawn_over_every_tile_on_its_step() {
        let scene = compose(&frame(score(), 1.0), SCREEN);
        let lines: Vec<Rect> = quads(&scene, Layer::Float)
            .into_iter()
            .map(|(quad, _)| quad.rect)
            .collect();
        let line = |y: f32, h: f32| Rect {
            x: 99.0,
            y,
            w: 2.0,
            h,
        };
        assert_eq!(lines, [line(0.0, 600.0), line(0.0, 22.0)]);
    }

    #[test]
    fn what_lies_past_the_songs_end_is_hatched() {
        let scene = compose(&frame(score(), 1.0), SCREEN);
        let past = Rect {
            x: 700.0,
            y: 0.0,
            w: 100.0,
            h: 600.0,
        };
        let hatched = quads(&scene, Layer::Base)
            .into_iter()
            .any(|(quad, _)| quad.rect == past && quad.hatch.is_some());
        assert!(hatched);
    }

    #[test]
    fn nothing_a_score_painter_draws_shows_outside_its_room() {
        // The window starts at step 8, so the first bar's line and number lie left of
        // the timeline, over the gutter, as does the start of an item from step 0.
        let window = Window::new(8.0, 64.0).expect("a window in the song");
        let bar = |number: u64| Bar {
            number,
            start: (number - 1) * 16,
            steps: 16,
            beat: 4,
        };
        let time = Time {
            window,
            bars: (1..=5).map(bar).collect(),
            end: 72,
            playhead: Some(8),
        };
        let view = LaneView {
            lane: LANE,
            hue: Hue(1),
            window,
            items: vec![item(1, 0, 16, false), item(2, 60, 90, true)],
        };
        let rows = column(
            cadence_view::layout::Space::None,
            vec![
                ruler(Ruler(time.clone())).fixed(Extent::Ruler),
                lane(view).fixed(Extent::Lane),
            ],
        );
        let gutter = cadence_view::layout::label("Lanes").fixed(Extent::Strip);
        let score = layers(vec![timeline(Timeline(time)), rows]);
        let root =
            cadence_view::layout::row(cadence_view::layout::Space::None, vec![gutter, score]);
        let scene = compose(&frame(root, 1.0), SCREEN);
        // Beside the gutter, what the backdrop covers.
        let left = 64.0;
        for layer in Layer::ALL {
            for drawn in scene.display.layer(layer) {
                match &drawn.shape {
                    Shape::Quad(quad) if quad.rect == SCREEN.rect() => {}
                    Shape::Quad(quad) => {
                        let shown = quad.rect.meet(drawn.clip);
                        let empty = shown.w <= 0.0 || shown.h <= 0.0;
                        assert!(empty || shown.x >= left, "{quad:?} shows at {shown:?}");
                    }
                    Shape::Text(text) if text.text == "Lanes" => {}
                    Shape::Text(text) => {
                        assert!(
                            drawn.clip.x >= left,
                            "{text:?} is clipped to {:?}",
                            drawn.clip
                        );
                    }
                    Shape::Stroke(stroke) => panic!("{stroke:?}"),
                }
            }
        }
    }

    #[test]
    fn a_press_inside_an_items_body_names_that_item_though_a_narrow_neighbours_halo_reaches_it() {
        // 99 steps across 800 points: about 8.08 points a step. Item 3 is one step
        // long, narrower than a pointer's target, so its halo reaches 6 points into
        // item 2, which keeps every point it draws, and 6 points past its end over the
        // lane, which gives them to it.
        let window = Window::new(0.0, 99.0).expect("a window in the song");
        let view = LaneView {
            lane: LANE,
            hue: Hue(1),
            window,
            items: vec![item(2, 4, 12, false), item(3, 12, 13, false)],
        };
        let root = column(
            cadence_view::layout::Space::None,
            vec![lane(view).fixed(Extent::Lane)],
        );
        let scene = compose(&frame(root, 1.0), SCREEN);
        let named = |x: f32| match scene.hits.at(Point { x, y: 18.0 }) {
            Some(Entry {
                target: Target::Score(_, ScoreHit::Item { item, .. }),
                ..
            }) => Some(item.get()),
            _ => None,
        };
        let step = 800.0 / 99.0;
        assert_eq!(named(12.0 * step - 3.0), Some(2));
        assert_eq!(named(12.0 * step + 1.0), Some(3));
        // Beside both bodies, on the lane, the narrow item's halo is nearer.
        assert_eq!(named(13.0 * step + 3.0), Some(3));
        assert_eq!(named(20.0 * step), None);
    }

    #[test]
    fn a_selected_item_is_tinted_more_strongly_and_an_accent_bar_runs_between_its_corners() {
        let scene = compose(&frame(score(), 1.0), SCREEN);
        let theme = Theme::CADENCE_DARK;
        let quads = quads(&scene, Layer::Base);
        let fill = |x: f32| {
            let body = quads
                .iter()
                .find(|(quad, _)| quad.rect.x == x && quad.rect.y == 24.0);
            body.map(|(quad, _)| quad.fill)
        };
        assert_eq!(fill(0.0), Some(Fill::Solid(theme.clip(1, false))));
        assert_eq!(fill(300.0), Some(Fill::Solid(theme.clip(1, true))));
        let bars: Vec<Rect> = quads
            .iter()
            .filter(|(quad, _)| quad.fill == Fill::Solid(theme.lane(1)))
            .map(|(quad, _)| quad.rect)
            .collect();
        // Item 1 lies from 0 for 200 points, its corners 4 points round.
        let accent = Rect {
            x: 4.0,
            y: 24.0,
            w: 192.0,
            h: 2.0,
        };
        assert_eq!(bars.first(), Some(&accent));
    }

    fn bars(count: u64, steps: u32, beat: u32) -> Vec<Bar> {
        let bar = |number: u64| Bar {
            number,
            start: (number - 1) * u64::from(steps),
            steps,
            beat,
        };
        (1..=count).map(bar).collect()
    }

    /// Forty bars of sixteen steps in a ruler `width` points wide.
    fn ruled(width: f32, beat: u32) -> Scene {
        let time = Time {
            window: Window::new(0.0, 640.0).expect("a window in the song"),
            bars: bars(40, 16, beat),
            end: 640,
            playhead: None,
        };
        let viewport = Viewport {
            width,
            height: 22.0,
        };
        compose(&frame(ruler(Ruler(time)), 1.0), viewport)
    }

    /// The room a ruler's number of two figures takes, with its padding.
    fn numbered() -> f32 {
        let metrics = crate::testing::metrics(1.0);
        let figures = metrics
            .font(false)
            .width("00", metrics.length(TextSize::Caption));
        figures + 2.0 * metrics.length(Space::Xs)
    }

    fn quads_in(scene: &Scene, color: crate::display::Color) -> usize {
        let quads = quads(scene, Layer::Base).into_iter();
        quads
            .filter(|(quad, _)| quad.fill == Fill::Solid(color))
            .count()
    }

    #[test]
    fn bars_are_numbered_from_the_first_every_power_of_two_that_leaves_room_for_a_number() {
        let numbers = |scene: &Scene| -> Vec<String> {
            let texts = texts(scene, Layer::Base).into_iter();
            texts.map(|text| text.text).collect()
        };
        let every = |step: usize| -> Vec<String> {
            (1..=40)
                .step_by(step)
                .map(|bar: u32| bar.to_string())
                .collect()
        };
        // A bar three quarters as wide as a number: every other bar.
        assert_eq!(numbers(&ruled(40.0 * 0.75 * numbered(), 4)), every(2));
        // A bar two-fifths as wide: three bars would fit a number, yet power-of-two
        // thinning jumps from every second to every fourth, not every third.
        assert_eq!(numbers(&ruled(40.0 * 0.4 * numbered(), 4)), every(4));
    }

    #[test]
    fn a_ruler_ticks_beats_only_where_it_numbers_every_bar() {
        let theme = Theme::CADENCE_DARK;
        // Two beats a bar, each wider than the grid's least, in bars too narrow for a
        // number each: no beat is ticked.
        let least = crate::testing::metrics(1.0).length(Length::GridLeast);
        let skipped = ruled(40.0 * (numbered() - 1.0), 8);
        assert!((numbered() - 1.0) / 2.0 >= least);
        assert_eq!(quads_in(&skipped, theme.border.beat), 0);
        let every = ruled(40.0 * (numbered() + 1.0), 8);
        assert_eq!(quads_in(&every, theme.border.beat), 40);
    }

    /// Four bars of sixteen steps on the ground, `width` points wide.
    fn ground(width: f32) -> Scene {
        let time = Time {
            window: Window::new(0.0, 64.0).expect("a window in the song"),
            bars: bars(4, 16, 4),
            end: 64,
            playhead: None,
        };
        let viewport = Viewport {
            width,
            height: 100.0,
        };
        compose(&frame(timeline(Timeline(time)), 1.0), viewport)
    }

    #[test]
    fn the_ground_draws_no_line_closer_to_the_next_than_the_tables_least() {
        let theme = Theme::CADENCE_DARK;
        let lines = |scene: &Scene| {
            [theme.border.step, theme.border.beat, theme.border.bar]
                .map(|color| quads_in(scene, color))
        };
        let least = crate::testing::metrics(1.0).length(Length::GridLeast);
        // Steps under the least apart, beats over it: the bar at 0 and each beat
        // after it in a bar.
        assert_eq!(lines(&ground(64.0 * (least - 1.0))), [0, 12, 4]);
        // Beats under it too: bars alone.
        assert_eq!(lines(&ground(16.0 * (least - 1.0))), [0, 0, 4]);
        // Every step: fifteen in each bar.
        assert_eq!(lines(&ground(64.0 * (least + 1.0))), [60, 12, 4]);
    }

    #[test]
    fn what_lies_past_the_songs_end_is_held_to_the_room_where_the_window_starts_after_it() {
        let time = Time {
            window: Window::new(80.0, 64.0).expect("a window in the song"),
            bars: bars(10, 16, 4),
            end: 72,
            playhead: None,
        };
        let root = column(
            cadence_view::layout::Space::None,
            vec![ruler(Ruler(time)).fixed(Extent::Ruler)],
        );
        let scene = compose(&frame(root, 1.0), SCREEN);
        let recessed = Theme::CADENCE_DARK.surface.recessed;
        let quads = quads(&scene, Layer::Base).into_iter();
        let past: Vec<Rect> = quads
            .filter(|(quad, _)| quad.fill == Fill::Solid(recessed) && quad.rect != SCREEN.rect())
            .map(|(quad, _)| quad.rect)
            .collect();
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: 800.0,
            h: 22.0,
        };
        assert_eq!(past, [whole]);
    }
}
