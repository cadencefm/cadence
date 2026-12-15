//! Painting a laid-out frame: every node in the rectangle it was given, on its layer,
//! clipped as what holds it is, and what a pointer there would touch.
//!
//! A container paints its surface: a tile's frame and header, a raised bar, a glass
//! sheet, a selection. A tile's header is pointed at as the tile's own, under whatever
//! its header holds. A leaf is painted by its own painter ([`crate::leaf`]), and
//! nothing it paints shows outside its room. Each
//! painter reads only the theme and the table of lengths, and says what it shows can
//! be pointed at where it shows it, so that what is seen is what is pointed at.

use crate::display::{Border, Color, Corners, DisplayList, Layer, Quad, Shape};
use crate::layout::{Bar, Placed, TileParts};
use crate::leaf::shown;
use crate::metrics::{Length, Metrics, Radius, Stroke};
use crate::theme::Theme;
use cadence_view::frame::TileId;
use cadence_view::hit::{ChromeHit, Entry, HitMap, Rect, ScrollHit, ScrollPart, Target, Toward};
use cadence_view::layout::{Axis, Content, ScrollKey, Tone};

/// What a pointer touches, kept by layer so that whatever is painted higher is found
/// first.
#[derive(Default)]
pub(crate) struct Hits {
    base: Vec<Entry>,
    float: Vec<Entry>,
    overlay: Vec<Entry>,
}

impl Hits {
    fn on(&mut self, layer: Layer) -> &mut Vec<Entry> {
        match layer {
            Layer::Base => &mut self.base,
            Layer::Float => &mut self.float,
            Layer::Overlay => &mut self.overlay,
        }
    }

    /// Leaves nothing painted so far to be pointed at.
    pub(crate) fn cover(&mut self) {
        self.base.clear();
        self.float.clear();
        self.overlay.clear();
    }

    pub(crate) fn into_map(self) -> HitMap {
        let mut map = HitMap::default();
        let entries = self.base.into_iter().chain(self.float).chain(self.overlay);
        for entry in entries {
            map.push(entry);
        }
        map
    }
}

/// What everything in one frame is painted with.
pub(crate) struct Studio<'s> {
    pub theme: &'s Theme,
    pub metrics: &'s Metrics,
    /// The tile with the keyboard's focus.
    pub focused: TileId,
}

/// What a painter draws with: the display list where it is, the theme, the table of
/// lengths, and the hit map.
pub(crate) struct Pen<'p> {
    display: &'p mut DisplayList,
    hits: &'p mut Hits,
    layer: Layer,
    clip: Rect,
    /// Nothing is pointed at outside this.
    bound: Rect,
    tile: Option<TileId>,
    pub theme: &'p Theme,
    pub metrics: &'p Metrics,
}

impl Pen<'_> {
    pub fn length(&self, length: impl Into<Length>) -> f32 {
        self.metrics.length(length)
    }

    pub fn draw(&mut self, shape: impl Into<Shape>) {
        self.display.draw(shape);
    }

    /// Paints with nothing showing, nor pointed at, outside `rect`.
    pub fn clipped(&mut self, rect: Rect, paint: impl FnOnce(&mut Pen<'_>)) {
        let clip = self.clip.meet(rect);
        let bound = self.bound.meet(rect);
        let (hits, layer, tile) = (&mut *self.hits, self.layer, self.tile);
        let (theme, metrics) = (self.theme, self.metrics);
        self.display.clipped(rect, |display| {
            let mut pen = Pen {
                display,
                hits,
                layer,
                clip,
                bound,
                tile,
                theme,
                metrics,
            };
            paint(&mut pen);
        });
    }

    /// Paints over every tile, as a playhead is.
    pub fn floating(&mut self, paint: impl FnOnce(&mut Pen<'_>)) {
        let layer = match self.layer {
            Layer::Base | Layer::Float => Layer::Float,
            Layer::Overlay => Layer::Overlay,
        };
        let (hits, clip, bound, tile) = (&mut *self.hits, self.clip, self.bound, self.tile);
        let (theme, metrics) = (self.theme, self.metrics);
        self.display.on(layer, |display| {
            let mut pen = Pen {
                display,
                hits,
                layer,
                clip,
                bound,
                tile,
                theme,
                metrics,
            };
            paint(&mut pen);
        });
    }

    /// Says what a pointer at `shape` touches. A shape smaller than a pointer's target
    /// is pointed at over a target's room around its centre; nothing outside what
    /// shows is.
    pub fn hit(&mut self, shape: Rect, target: impl FnOnce(Option<TileId>) -> Target) {
        let least = self.length(Length::Target);
        let grown = |at: f32, length: f32| {
            let more = (least - length).max(0.0);
            (at - more / 2.0, length + more)
        };
        let (x, w) = grown(shape.x, shape.w);
        let (y, h) = grown(shape.y, shape.h);
        let shape = Rect { x, y, w, h }.meet(self.clip).meet(self.bound);
        if shape.w > 0.0 && shape.h > 0.0 {
            let target = target(self.tile);
            self.hits.on(self.layer).push(Entry { shape, target });
        }
    }
}

/// Paints a laid-out tree: each node, then the frames of its tiles and the bars of its
/// scrolls over what they hold.
pub(crate) fn paint(
    placed: &[Placed<'_>],
    display: &mut DisplayList,
    hits: &mut Hits,
    studio: &Studio<'_>,
) {
    let mut over = Vec::new();
    for item in placed {
        let at = (item.layer, item.clip, item.bound, item.tile);
        with_pen(display, hits, studio, at, |pen| {
            surface(item, pen);
            if let Content::Leaf(leaf) = &item.node.content {
                shown(leaf).paint(pen, item.rect);
            }
        });
        if let Content::Tile(tile) = &item.node.content {
            over.push((item, Over::Frame(tile.id == studio.focused)));
        }
        if let Some(scrolling) = item.scrolling {
            if let (Content::Scroll(scroll), Some(bar)) = (&item.node.content, scrolling.bar) {
                over.push((item, Over::Bar(scroll.key, scroll.along, bar)));
            }
        }
    }
    for (item, what) in over {
        let (layer, tile) = (item.layer, item.tile);
        match what {
            Over::Frame(focused) => {
                let at = (layer, item.clip, item.bound, tile);
                with_pen(display, hits, studio, at, |pen| {
                    frame(pen, item.inner, focused)
                });
            }
            Over::Bar(key, along, bar) => {
                let inside = item.clip.meet(item.inner);
                let at = (layer, inside, item.bound.meet(inside), tile);
                with_pen(display, hits, studio, at, |pen| {
                    scroll_bar(pen, key, along, &bar);
                });
            }
        }
    }
}

/// What is painted over everything a container holds.
enum Over {
    /// A tile's frame, lit where it has the focus.
    Frame(bool),
    /// A scroll's bar.
    Bar(ScrollKey, Axis, Bar),
}

/// Paints on `layer`, clipped to `clip` and pointed at within `bound`, in `tile`.
fn with_pen(
    display: &mut DisplayList,
    hits: &mut Hits,
    studio: &Studio<'_>,
    (layer, clip, bound, tile): (Layer, Rect, Rect, Option<TileId>),
    paint: impl FnOnce(&mut Pen<'_>),
) {
    display.on(layer, |display| {
        display.clipped(clip, |display| {
            let mut pen = Pen {
                display,
                hits,
                layer,
                clip,
                bound,
                tile,
                theme: studio.theme,
                metrics: studio.metrics,
            };
            paint(&mut pen);
        });
    });
}

/// A tile's frame: a hairline, or the focus rim where the tile has the focus.
fn frame(pen: &mut Pen<'_>, rect: Rect, focused: bool) {
    let theme = pen.theme;
    let border = if focused {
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
    pen.draw(Quad {
        corners: Corners::all(pen.length(Radius::Panel)),
        border: Some(border),
        ..Quad::solid(rect, Color::CLEAR)
    });
}

/// A scroll's track and its thumb, and what pressing either does.
fn scroll_bar(pen: &mut Pen<'_>, key: ScrollKey, along: Axis, bar: &Bar) {
    let theme = pen.theme;
    let pill = |rect: Rect| rect.w.min(rect.h) / 2.0;
    pen.draw(Quad {
        corners: Corners::all(pill(bar.track)),
        ..Quad::solid(bar.track, theme.surface.recessed)
    });
    pen.draw(Quad {
        corners: Corners::all(pill(bar.thumb)),
        ..Quad::solid(bar.thumb, theme.ink.muted.faded(theme.alpha.thumb))
    });
    let hit = |part: ScrollPart| move |tile| Target::Scroll(tile, ScrollHit { key, along, part });
    let (start, length) = along_of(bar.track, along);
    let (thumb, thumb_length) = along_of(bar.thumb, along);
    let before = with_along(bar.track, along, start, thumb - start);
    let after_start = thumb + thumb_length;
    let after = with_along(bar.track, along, after_start, start + length - after_start);
    for (side, toward) in [(before, Toward::Start), (after, Toward::End)] {
        if along_of(side, along).1 > 0.0 {
            pen.hit(side, hit(ScrollPart::Track(toward)));
        }
    }
    let travel = bar.travel;
    pen.hit(bar.thumb, hit(ScrollPart::Thumb { travel }));
}

/// A rectangle's start and length along an axis.
fn along_of(rect: Rect, axis: Axis) -> (f32, f32) {
    match axis {
        Axis::Across => (rect.x, rect.w),
        Axis::Down => (rect.y, rect.h),
    }
}

/// `rect` with its start and length along `axis` replaced.
fn with_along(rect: Rect, axis: Axis, start: f32, length: f32) -> Rect {
    match axis {
        Axis::Across => Rect {
            x: start,
            w: length,
            ..rect
        },
        Axis::Down => Rect {
            y: start,
            h: length,
            ..rect
        },
    }
}

/// What a container stands on: a tile's body and header, a bar, a sheet, a selection.
fn surface(item: &Placed<'_>, pen: &mut Pen<'_>) {
    let surface = pen.theme.surface;
    let rect = item.rect;
    if let (Content::Scroll(scroll), Some(scrolling)) = (&item.node.content, item.scrolling) {
        let (key, along, child) = (scroll.key, scroll.along, scrolling.child);
        pen.hit(item.inner, |tile| {
            let part = ScrollPart::Room { child };
            Target::Scroll(tile, ScrollHit { key, along, part })
        });
    }
    match (&item.node.content, item.node.tone) {
        (Content::Tile(tile), _) => {
            let rect = item.inner;
            let radius = pen.length(Radius::Panel);
            let parts = TileParts::of(rect, pen.metrics);
            let id = tile.id;
            pen.hit(parts.header, |_| Target::Chrome(ChromeHit::TileHeader(id)));
            let body = Rect {
                y: parts.body.y,
                h: rect.y + rect.h - parts.body.y,
                ..rect
            };
            pen.draw(Quad {
                corners: Corners::all(radius),
                ..Quad::solid(rect, surface.header)
            });
            pen.draw(Quad {
                corners: Corners::all(radius),
                ..Quad::solid(body, surface.canvas)
            });
        }
        (_, Tone::Plain) => {}
        (_, Tone::Selected) => pen.draw(Quad::solid(rect, surface.selection)),
        (_, Tone::Raised) => pen.draw(Quad::solid(rect, surface.header)),
        (_, Tone::Glass) => {
            let border = Border {
                color: pen.theme.border.hairline,
                width: pen.length(Stroke::Hairline),
            };
            pen.draw(Quad {
                corners: Corners::all(pen.length(Radius::Card)),
                border: Some(border),
                ..Quad::solid(rect, surface.glass)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::compose;
    use crate::display::{Fill, Layer, Quad};
    use crate::testing::{frame, quads, SCREEN};
    use crate::theme::Theme;
    use cadence_model::address::Address;
    use cadence_model::arrangement::context::ConductorParam;
    use cadence_view::frame::{Overlay, TileId};
    use cadence_view::hit::{ChromeHit, Rect, Target};
    use cadence_view::input::Point;
    use cadence_view::layout::{blank, control, label, layers, place, row, tile, Align, Space};
    use cadence_view::leaf::ControlView;

    fn dial() -> ControlView {
        ControlView {
            address: Address::Song(ConductorParam::Tempo),
            normalized: 0.0,
            text: String::new(),
            bipolar: false,
            held: false,
        }
    }

    fn tiles() -> cadence_view::layout::Node {
        let one = tile(TileId::new(0), label("Score"), control(dial()));
        let two = tile(TileId::new(1), label("Mixer"), blank());
        row(Space::None, vec![one, two])
    }

    #[test]
    fn a_tiles_frame_is_drawn_over_what_it_holds_and_lit_where_the_focus_is() {
        let scene = compose(&frame(tiles(), 1.0), SCREEN);
        let quads = quads(&scene, Layer::Base);
        let frames: Vec<(Rect, crate::display::Color)> = quads[quads.len() - 2..]
            .iter()
            .filter_map(|(quad, _)| Some((quad.rect, quad.border?.color)))
            .collect();
        let half = |x: f32| Rect {
            x,
            y: 0.0,
            w: 400.0,
            h: 600.0,
        };
        let theme = Theme::DARK;
        assert_eq!(
            frames,
            [
                (half(0.0), theme.border.focus),
                (half(400.0), theme.border.hairline)
            ]
        );
    }

    #[test]
    fn a_tiles_header_stands_raised_over_its_body() {
        let scene = compose(&frame(tiles(), 1.0), SCREEN);
        let quads = quads(&scene, Layer::Base);
        let header = quads.iter().find(|(quad, _)| {
            quad.rect
                == Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 400.0,
                    h: 600.0,
                }
        });
        // The body starts under the header, inside the rim the focus lights.
        let body = quads.iter().find(|(quad, _)| {
            quad.rect
                == Rect {
                    x: 0.0,
                    y: 27.5,
                    w: 400.0,
                    h: 572.5,
                }
        });
        assert_eq!(
            header.map(|(quad, _)| quad.fill),
            Some(Fill::Solid(Theme::DARK.surface.header))
        );
        assert_eq!(
            body.map(|(quad, _)| quad.fill),
            Some(Fill::Solid(Theme::DARK.surface.canvas))
        );
    }

    #[test]
    fn a_tiles_header_is_pointed_at_as_that_tile_inside_its_rim() {
        let scene = compose(&frame(tiles(), 1.0), SCREEN);
        let header = scene.hits.at(Point { x: 600.0, y: 10.0 });
        let rim = 1.5;
        let shape = Rect {
            x: 400.0 + rim,
            y: rim,
            w: 400.0 - 2.0 * rim,
            h: 26.0,
        };
        assert_eq!(
            header.map(|entry| (entry.shape, entry.target)),
            Some((shape, Target::Chrome(ChromeHit::TileHeader(TileId::new(1)))))
        );
        let body = scene.hits.at(Point { x: 600.0, y: 300.0 });
        assert_eq!(body.map(|entry| entry.target), None);
    }

    #[test]
    fn what_floats_is_pointed_at_before_what_lies_under_it() {
        let under = control(dial());
        let over = place(Align::Centre, Align::Centre, control(dial())).floating();
        let mut frame = frame(layers(vec![under, over]), 1.0);
        frame.focused = TileId::new(9);
        let scene = compose(&frame, SCREEN);
        let entry = scene.hits.at(Point { x: 400.0, y: 300.0 });
        let small = Rect {
            x: 382.0,
            y: 282.0,
            w: 36.0,
            h: 36.0,
        };
        assert_eq!(entry.map(|entry| entry.shape), Some(small));
    }

    #[test]
    fn an_overlay_that_dims_leaves_nothing_beneath_it_to_point_at() {
        let mut dimmed = frame(tiles(), 1.0);
        dimmed.overlays.push(Overlay {
            dims: true,
            root: place(Align::Centre, Align::Centre, label("Presets").glass()),
        });
        let scene = compose(&dimmed, SCREEN);
        assert!(scene.hits.entries().is_empty());
        let scrim = Quad::solid(SCREEN.rect(), Theme::DARK.surface.scrim);
        assert_eq!(quads(&scene, Layer::Overlay)[0].0, scrim);

        let mut clear = frame(tiles(), 1.0);
        clear.overlays.push(Overlay {
            dims: false,
            root: place(Align::Centre, Align::Centre, label("Presets").glass()),
        });
        let scene = compose(&clear, SCREEN);
        let under = scene.hits.at(Point { x: 200.0, y: 300.0 });
        assert!(matches!(
            under.map(|entry| entry.target),
            Some(Target::Control(Some(_), _))
        ));
    }
}
