//! Painting a laid-out frame: every node in the rectangle it was given, on its layer,
//! clipped as what holds it is, and what a pointer there would touch.
//!
//! A container paints its surface: a tile's frame and header, a raised bar, a glass
//! sheet, a selection. A surface over the tiles, on a layer of its own, is pointed at
//! as a surface, so a pointer on it reaches nothing beneath. A tile's header is pointed
//! at as the tile's own, under whatever its header holds. A leaf is painted by its own
//! painter ([`crate::leaf`]), and nothing it paints is pointed at outside the rooms
//! around it. Each painter reads only the theme and the table of lengths, and says what
//! it shows can be pointed at where it shows it, so that what is seen is what is pointed
//! at.

use crate::display::{Border, Color, Corners, DisplayList, Layer, Quad, Shape};
use crate::layout::{at_least, Bar, Placed, TileParts};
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

    /// Says what a pointer at `shape` touches: the shape where it is drawn, and around
    /// a shape smaller than a pointer's target, the target's room about its centre
    /// where nothing drawn is. Nothing outside what shows, or outside the rooms around
    /// it, is pointed at.
    pub fn hit(&mut self, shape: Rect, target: impl FnOnce(Option<TileId>) -> Target) {
        let within = self.clip.meet(self.bound);
        let shape = shape.meet(within);
        if shape.w > 0.0 && shape.h > 0.0 {
            let halo = at_least(shape, self.length(Length::Target)).meet(within);
            let target = target(self.tile);
            let entry = Entry {
                shape,
                halo,
                target,
            };
            self.hits.on(self.layer).push(entry);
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
        ..Quad::solid(bar.thumb, theme.thumb())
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
    let toned = !matches!(item.node.tone, Tone::Plain);
    if toned && item.layer != Layer::Base {
        pen.hit(rect, Target::Surface);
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
                h: (rect.y + rect.h - parts.body.y).max(0.0),
                ..rect
            };
            if body.h > 0.0 {
                let header = Rect {
                    h: (parts.body.y - rect.y).min(rect.h).max(0.0),
                    ..rect
                };
                pen.draw(Quad {
                    corners: Corners::top(radius),
                    ..Quad::solid(header, surface.header)
                });
                pen.draw(Quad {
                    corners: Corners::bottom(radius),
                    ..Quad::solid(body, surface.canvas)
                });
            } else {
                pen.draw(Quad {
                    corners: Corners::all(radius),
                    ..Quad::solid(rect, surface.header)
                });
            }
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
    use crate::display::{Border, Corners, Fill, Layer, Quad};
    use crate::testing::{frame, quads, SCREEN};
    use crate::theme::Theme;
    use cadence_model::address::Address;
    use cadence_model::arrangement::context::ConductorParam;
    use cadence_view::frame::{Overlay, TileId};
    use cadence_view::hit::{ChromeHit, Rect, Target};
    use cadence_view::input::Point;
    use cadence_view::layout::{
        blank, column, control, label, layers, place, row, scroll, tile, Align, Axis, Extent,
        ScrollKey, Space,
    };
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
        let theme = Theme::CADENCE_DARK;
        assert_eq!(
            frames,
            [
                (half(0.0), theme.border.focus),
                (half(400.0), theme.border.hairline)
            ]
        );
    }

    #[test]
    fn a_tiles_header_stands_raised_over_its_body_and_meets_it_square() {
        let scene = compose(&frame(tiles(), 1.0), SCREEN);
        let quads = quads(&scene, Layer::Base);
        // The header covers its own height including the top rim, rounded only on top.
        let header = quads.iter().find(|(quad, _)| {
            quad.rect
                == Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 400.0,
                    h: 27.5,
                }
        });
        // The body starts under the header, square where it meets it and rounded below.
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
            header.map(|(quad, _)| (quad.fill, quad.corners)),
            Some((
                Fill::Solid(Theme::CADENCE_DARK.surface.header),
                Corners::top(6.0)
            ))
        );
        assert_eq!(
            body.map(|(quad, _)| (quad.fill, quad.corners)),
            Some((
                Fill::Solid(Theme::CADENCE_DARK.surface.canvas),
                Corners::bottom(6.0)
            ))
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
        let over = place(
            Align::Centre,
            Align::Centre,
            control(ControlView {
                normalized: 0.75,
                ..dial()
            }),
        )
        .floating();
        let under = control(dial());
        // Even painted earlier in the tree, the floating dial lies above the base one.
        let mut frame = frame(layers(vec![over, under]), 1.0);
        frame.focused = TileId::new(9);
        let scene = compose(&frame, SCREEN);
        let entry = scene.hits.at(Point { x: 400.0, y: 300.0 });
        let ring = Rect {
            x: 385.0,
            y: 285.0,
            w: 30.0,
            h: 30.0,
        };
        assert_eq!(entry.map(|entry| entry.shape), Some(ring));
        match entry.map(|entry| entry.target) {
            Some(Target::Control(None, hit)) => assert_eq!(hit.normalized, 0.75),
            other => panic!("expected floating control, got {other:?}"),
        }
    }

    #[test]
    fn an_overlay_that_dims_leaves_nothing_beneath_it_to_point_at() {
        let mut dimmed = frame(tiles(), 1.0);
        dimmed.overlays.push(Overlay {
            dims: true,
            root: place(Align::Centre, Align::Centre, label("Presets").glass()),
        });
        let scene = compose(&dimmed, SCREEN);
        let targets: Vec<Target> = scene.hits.entries().iter().map(|e| e.target).collect();
        assert_eq!(targets, [Target::Surface(None)]);
        let scrim = Quad::solid(SCREEN.rect(), Theme::CADENCE_DARK.surface.scrim);
        assert_eq!(quads(&scene, Layer::Overlay)[0].0, scrim);
        assert_eq!(scene.hits.at(Point { x: 200.0, y: 300.0 }), None);
    }

    #[test]
    fn a_sheet_that_does_not_dim_stops_the_pointer_where_it_is_drawn_and_nowhere_else() {
        let sheet = label("Presets").glass().padded(Space::Md);
        let mut clear = frame(tiles(), 1.0);
        clear.overlays.push(Overlay {
            dims: false,
            root: place(Align::Centre, Align::Centre, sheet),
        });
        let scene = compose(&clear, SCREEN);
        let glass = Theme::CADENCE_DARK.surface.glass;
        let drawn = quads(&scene, Layer::Overlay).into_iter();
        let sheet = drawn
            .map(|(quad, _)| quad)
            .find(|quad| quad.fill == Fill::Solid(glass));
        let sheet = sheet.expect("a glass sheet on the overlay layer");
        let hairline = Border {
            color: Theme::CADENCE_DARK.border.hairline,
            width: 1.0,
        };
        assert_eq!(sheet.border, Some(hairline));
        let sheet = sheet.rect;
        // In its padding, over the dial of the tile beneath it.
        let padding = Point {
            x: sheet.x + 1.0,
            y: sheet.y + sheet.h / 2.0,
        };
        assert!(padding.x < 400.0);
        let on = scene.hits.at(padding).map(|entry| entry.target);
        assert_eq!(on, Some(Target::Surface(None)));
        let beside = scene.hits.at(Point { x: 200.0, y: 300.0 });
        assert!(matches!(
            beside.map(|entry| entry.target),
            Some(Target::Control(Some(_), _))
        ));
    }

    #[test]
    fn an_overlay_lies_over_what_floats_in_a_tile_and_one_that_dims_leaves_it_nothing() {
        let root = || {
            let floating = place(Align::Centre, Align::Centre, control(dial())).floating();
            layers(vec![tiles(), floating])
        };
        let middle = Point { x: 400.0, y: 300.0 };

        let mut clear = frame(root(), 1.0);
        clear.overlays.push(Overlay {
            dims: false,
            root: place(Align::Centre, Align::Centre, label("Presets").glass()),
        });
        let scene = compose(&clear, SCREEN);
        let on = scene.hits.at(middle).map(|entry| entry.target);
        assert_eq!(on, Some(Target::Surface(None)));

        let mut dimmed = frame(root(), 1.0);
        dimmed.overlays.push(Overlay {
            dims: true,
            root: blank(),
        });
        let scene = compose(&dimmed, SCREEN);
        assert_eq!(scene.hits.at(middle), None);
    }

    #[test]
    fn what_is_selected_lies_on_the_selections_surface() {
        let root = row(Space::None, vec![label("Bass").selected(true), blank()]);
        let scene = compose(&frame(root, 1.0), SCREEN);
        let selection = Theme::CADENCE_DARK.surface.selection;
        let quads = quads(&scene, Layer::Base);
        let selected = quads
            .iter()
            .find(|(quad, _)| quad.fill == Fill::Solid(selection));
        assert!(selected.is_some_and(|(quad, _)| quad.rect.x == 0.0 && quad.rect.h == 600.0));
    }

    #[test]
    fn a_scroll_shows_and_is_pointed_at_nowhere_outside_its_room() {
        // Each row is a meter's breadth high, so the dial on it lies over a target's
        // height, centred, and the first one reaches above the scroll.
        let rows = (0..3).map(|_| row(Space::None, vec![control(dial())]).fixed(Extent::Meter));
        let lanes = scroll(ScrollKey(0), Axis::Down, 0, Space::None, rows.collect());
        let root = column(
            Space::None,
            vec![label("Head").fixed(Extent::Row), lanes.fill(1)],
        );
        let scene = compose(&frame(root, 1.0), SCREEN);
        let top = 20.0;
        let dials = quads(&scene, Layer::Base).into_iter();
        let caps =
            dials.filter(|(quad, _)| quad.fill == Fill::Solid(Theme::CADENCE_DARK.surface.control));
        let mut seen = 0;
        for (quad, clip) in caps {
            let shown = quad.rect.meet(clip);
            assert!(quad.rect.y < top || seen > 0, "{quad:?}");
            assert!(shown.h <= 0.0 || shown.y >= top, "{shown:?}");
            seen += 1;
        }
        assert_eq!(seen, 3);
        for entry in scene.hits.entries() {
            assert!(entry.shape.y >= top && entry.halo.y >= top, "{entry:?}");
        }
    }

    #[test]
    fn a_shape_clipped_wholly_outside_its_room_is_never_pointed_at_even_by_its_halo() {
        // An item ending a quarter step left of the window lies wholly outside its
        // lane's room, even though a target halo around it would reach inside.
        let view = cadence_view::score::LaneView {
            lane: cadence_id::LaneId::FIRST,
            hue: cadence_view::leaf::Hue(0),
            window: cadence_view::score::Window::new(16.0, 64.0).expect("a window"),
            items: vec![cadence_view::score::ItemView {
                item: cadence_id::ItemId::FIRST,
                from: 15,
                until: 16,
                name: "Off".to_owned(),
                selected: false,
                silence: false,
            }],
        };
        let root = column(
            Space::None,
            vec![cadence_view::layout::lane(view).fixed(Extent::Lane)],
        );
        let scene = compose(&frame(root, 1.0), SCREEN);
        let items = scene
            .hits
            .entries()
            .iter()
            .filter(|entry| {
                matches!(
                    entry.target,
                    Target::Score(_, cadence_view::hit::ScoreHit::Item { .. })
                )
            })
            .count();
        assert_eq!(items, 0);
    }
}
