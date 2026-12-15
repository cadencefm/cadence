//! The Score lens drawn: what its frame paints, and what a pointer there touches.

use cadence_playback::link;
use cadence_scene::display::{Fill, Layer, Shape};
use cadence_scene::metrics::Metrics;
use cadence_scene::text::Family;
use cadence_scene::theme::Theme;
use cadence_scene::{compose, Scene, Viewport};
use cadence_session::Session;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_testkit::{arranged, Nowhere};
use cadence_view::frame::{Appearance, ThemeName, UiScale};
use cadence_view::hit::{Rect, ScoreHit, Target, TimeAxis};
use cadence_view::input::Point;
use cadence_view::layout::{Extent, Space};
use cadence_workspace::lens::LensKind;
use cadence_workspace::Workspace;

const SCREEN: Viewport = Viewport {
    width: 1440.0,
    height: 900.0,
};

fn scale(figure: f32) -> UiScale {
    UiScale::new(figure).expect("a scale from 0.85 to 1.5")
}

/// The testkit's song of four bars in three lanes, in a workspace of one Score tile.
fn drawn(ui_scale: f32) -> Scene {
    let (near, _far) = link::open();
    let session = Session::new(arranged(), GrooveBank::empty(), near, Box::new(Nowhere));
    let mut workspace = Workspace::new(&session);
    workspace.lay_out(&[LensKind::Score]);
    workspace.appear(Appearance {
        ui_scale: scale(ui_scale),
        theme: ThemeName::CadenceDark,
    });
    compose(&workspace.frame(&session), SCREEN)
}

/// Where the second lane lies and how its timeline maps steps, as its hit says.
fn bass(scene: &Scene) -> (Rect, TimeAxis) {
    let lane = scene
        .hits
        .entries()
        .iter()
        .find_map(|entry| match entry.target {
            Target::Score(_, ScoreHit::Lane { lane, axis }) if lane.get() == 2 => {
                Some((entry.shape, axis))
            }
            _ => None,
        });
    lane.expect("the bass lane can be pointed at")
}

fn quads(scene: &Scene) -> Vec<(cadence_scene::display::Quad, Rect)> {
    let drawn = scene.display.layer(Layer::Base).iter();
    let quads = drawn.filter_map(|drawn| match &drawn.shape {
        Shape::Quad(quad) => Some((*quad, drawn.clip)),
        Shape::Stroke(_) | Shape::Text(_) => None,
    });
    quads.collect()
}

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.w <= outer.x + outer.w
        && inner.y + inner.h <= outer.y + outer.h
}

#[test]
fn an_item_is_drawn_where_its_steps_lie_inside_its_lane_and_a_click_on_it_touches_it() {
    for ui_scale in [1.0, 1.5] {
        let scene = drawn(ui_scale);
        let metrics = Metrics::new(scale(ui_scale), Family::default());
        let (lane, axis) = bass(&scene);
        let inset = metrics.length(Space::Xs);
        let line = Rect {
            x: axis.x(32.0),
            y: lane.y + inset,
            w: axis.x(64.0) - axis.x(32.0),
            h: lane.h - 2.0 * inset,
        };
        assert_eq!(lane.h, metrics.length(Extent::Lane), "at {ui_scale}");
        assert!((axis.points_per_step() * 80.0 - lane.w).abs() < 1e-3);

        let body = quads(&scene)
            .into_iter()
            .find(|(quad, _)| quad.rect == line);
        let (body, clip) = body.expect("the second line is drawn where its steps lie");
        assert_eq!(body.fill, Fill::Solid(Theme::CADENCE_DARK.clip(1, false)));
        assert!(
            inside(clip, lane) && inside(lane, clip),
            "{clip:?} {lane:?}"
        );

        let centre = Point {
            x: line.x + line.w / 2.0,
            y: line.y + line.h / 2.0,
        };
        let touched = scene.hits.at(centre).map(|entry| entry.target);
        let Some(Target::Score(Some(_), ScoreHit::Item { item, axis: seen })) = touched else {
            panic!("{touched:?}");
        };
        assert_eq!((item.get(), seen), (6, axis));
    }
}

#[test]
fn a_lanes_stripe_spans_its_items_height_and_its_name_starts_past_it_by_the_tables_gap() {
    let scene = drawn(1.0);
    let metrics = Metrics::new(scale(1.0), Family::default());
    let (lane, _) = bass(&scene);
    let inset = metrics.length(Space::Xs);
    let stripe = quads(&scene).into_iter().find(|(quad, _)| {
        let rect = quad.rect;
        quad.fill == Fill::Solid(Theme::CADENCE_DARK.lane(1))
            && rect.y == lane.y + inset
            && rect.h == lane.h - 2.0 * inset
    });
    let (stripe, _) = stripe.expect("the bass lane's stripe");
    let gutter = metrics.length(Extent::RailMost);
    assert_eq!(stripe.rect.w, metrics.length(Extent::Stripe));
    assert_eq!(lane.x - stripe.rect.x, gutter);
    let name = scene
        .display
        .layer(Layer::Base)
        .iter()
        .find_map(|drawn| match &drawn.shape {
            Shape::Text(text) if text.text == "Bass" => Some(text.at.x),
            _ => None,
        });
    let start = stripe.rect.x + metrics.length(Extent::Stripe) + metrics.length(Space::Sm);
    assert_eq!(name, Some(start));
}

#[test]
fn the_header_and_footer_keep_the_tables_heights_and_the_tiles_lie_between() {
    for ui_scale in [1.0, 1.5] {
        let scene = drawn(ui_scale);
        let metrics = Metrics::new(scale(ui_scale), Family::default());
        let header = 2.0 * metrics.length(Extent::HeaderRow);
        let footer = metrics.length(Extent::FooterRow);
        let gap = metrics.length(Space::Tile);
        let frame = quads(&scene)
            .into_iter()
            .rev()
            .find(|(quad, _)| quad.border.is_some());
        let (frame, _) = frame.expect("the Score tile's frame");
        let tile = Rect {
            x: gap,
            y: header + gap,
            w: SCREEN.width - 2.0 * gap,
            h: SCREEN.height - header - footer - 2.0 * gap,
        };
        assert_eq!(frame.rect, tile, "at {ui_scale}");
        assert_eq!(
            frame.border.map(|border| border.color),
            Some(Theme::CADENCE_DARK.border.focus)
        );
    }
}

#[test]
fn the_play_button_in_the_header_can_be_pressed() {
    let scene = drawn(1.0);
    let play = scene
        .hits
        .entries()
        .iter()
        .find_map(|entry| match entry.target {
            Target::Chrome(cadence_view::hit::ChromeHit::Play) => Some(entry.shape),
            _ => None,
        });
    let metrics = Metrics::new(scale(1.0), Family::default());
    let play = play.expect("a play button");
    assert!(play.y >= metrics.length(Extent::HeaderRow));
    assert!(play.y + play.h <= 2.0 * metrics.length(Extent::HeaderRow));
}

#[test]
fn scrolling_and_pinching_the_score_through_the_workspace_keeps_layout_and_hits_in_step() {
    use cadence_model::arrangement::{
        self,
        lane::{Lane, LaneName},
    };
    use cadence_view::input::{Modifiers, Offset, Pinch, Scroll};
    use cadence_workspace::command::Command;
    use cadence_workspace::event::Event;

    let base = arranged();
    let template = base.arrangement().lanes()[0].clone();
    let mut id = base.arrangement().lanes().last().expect("lane").id;
    let edits: Vec<_> = (4..=20u64)
        .map(|number| {
            id = id.next().expect("next lane id");
            arrangement::Edit::AddLane(Lane {
                id,
                name: LaneName::new(&format!("Lane {number}")).expect("unique lane name"),
                ..template.clone()
            })
            .into()
        })
        .collect();
    let (near, _far) = link::open();
    let mut session = Session::new(
        base.edited(edits).expect("valid arrangement"),
        GrooveBank::empty(),
        near,
        Box::new(Nowhere),
    );

    let mut workspace = Workspace::new(&session);
    workspace.lay_out(&[LensKind::Score]);
    // A compact viewport where 20 lanes overflow and the scrollbar appears.
    let compact = Viewport {
        width: 1000.0,
        height: 360.0,
    };
    let scene = compose(&workspace.frame(&session), compact);
    assert_eq!(scene.scrolled.len(), 1);
    assert_eq!(scene.scrolled[0].total, 20);
    assert!(scene.scrolled[0].whole < 20);
    workspace.fit(&scene.scrolled);

    // Scroll down by two lane heights over the bass lane.
    let (lane, axis) = bass(&scene);
    let over = Point {
        x: lane.x + lane.w / 4.0,
        y: lane.y + lane.h / 2.0,
    };
    let step_at_cursor = axis.step(over.x);
    let wheel = Scroll {
        at: over,
        by: Offset {
            x: 0.0,
            y: -2.0 * lane.h,
        },
        modifiers: Modifiers::default(),
    };
    workspace.offer(&Event::Scroll(&wheel, &scene.hits), &mut session);
    let after_scroll = compose(&workspace.frame(&session), compact);
    assert_eq!(after_scroll.scrolled[0].first, 2);

    // Pinch 2x at `over`: the step under `over.x` stays at `over.x`.
    let pinch = Pinch {
        at: over,
        by: 2.0,
        modifiers: Modifiers::default(),
    };
    workspace.offer(&Event::Pinch(&pinch, &scene.hits), &mut session);
    let after_pinch = compose(&workspace.frame(&session), compact);
    let zoomed_axis = after_pinch
        .hits
        .under(over)
        .find_map(|entry| match entry.target {
            Target::Score(_, hit) => Some(hit.axis()),
            _ => None,
        })
        .expect("timeline under cursor");
    assert!((zoomed_axis.window.steps() - 40.0).abs() < 1e-3);
    assert!((zoomed_axis.x(step_at_cursor) - over.x).abs() < 1e-2);

    // Fit restores the whole song window.
    workspace.offer(&Event::Command(Command::ZoomFit), &mut session);
    let fitted = compose(&workspace.frame(&session), compact);
    let fitted_axis = fitted
        .hits
        .under(over)
        .find_map(|entry| match entry.target {
            Target::Score(_, hit) => Some(hit.axis()),
            _ => None,
        })
        .expect("timeline under cursor");
    assert!((fitted_axis.window.steps() - 80.0).abs() < 1e-3);

    // Clicking 2 points left of the 4pt scrollbar thumb or track still lands on them via
    // their 20pt target halo, even though both span multiple stacked lanes.
    let (thumb_rect, track_rect) = {
        use cadence_view::hit::{ScrollHit, ScrollPart, Toward};
        let thumb = scene
            .hits
            .entries()
            .iter()
            .find_map(|entry| match entry.target {
                Target::Scroll(
                    _,
                    ScrollHit {
                        part: ScrollPart::Thumb { .. },
                        ..
                    },
                ) => Some(entry.shape),
                _ => None,
            })
            .expect("scrollbar thumb");
        let track = scene
            .hits
            .entries()
            .iter()
            .find_map(|entry| match entry.target {
                Target::Scroll(
                    _,
                    ScrollHit {
                        part: ScrollPart::Track(Toward::End),
                        ..
                    },
                ) => Some(entry.shape),
                _ => None,
            })
            .expect("scrollbar end track");
        (thumb, track)
    };
    let near_thumb = Point {
        x: thumb_rect.x - 2.0,
        y: thumb_rect.y + thumb_rect.h / 2.0,
    };
    assert!(matches!(
        scene.hits.at(near_thumb).map(|e| e.target),
        Some(Target::Scroll(
            _,
            cadence_view::hit::ScrollHit {
                part: cadence_view::hit::ScrollPart::Thumb { .. },
                ..
            }
        ))
    ));
    let near_track = Point {
        x: track_rect.x - 2.0,
        y: track_rect.y + track_rect.h / 2.0,
    };
    assert!(matches!(
        scene.hits.at(near_track).map(|e| e.target),
        Some(Target::Scroll(
            _,
            cadence_view::hit::ScrollHit {
                part: cadence_view::hit::ScrollPart::Track(cadence_view::hit::Toward::End),
                ..
            }
        ))
    ));

    // Growing the viewport from compact (6 whole lanes) to tall (20 lanes) makes fit
    // request one refill, after which every visible lane is built and clickable.
    let tall = Viewport {
        width: 1000.0,
        height: 900.0,
    };
    let grown_first = compose(&workspace.frame(&session), tall);
    assert!(workspace.fit(&grown_first.scrolled));
    let grown_full = compose(&workspace.frame(&session), tall);
    assert!(!workspace.fit(&grown_full.scrolled));
    let lane_hits = grown_full
        .hits
        .entries()
        .iter()
        .filter(|entry| matches!(entry.target, Target::Score(_, ScoreHit::Lane { .. })))
        .count();
    assert_eq!(lane_hits, 20);
}

#[test]
fn opening_a_larger_song_after_all_lanes_fit_builds_every_visible_lane() {
    use cadence_model::arrangement::{
        self,
        lane::{Lane, LaneName},
    };
    use cadence_view::input::{Key, KeyPress, Modifiers};
    use cadence_workspace::event::Event;

    let make_session = |total: u64| {
        let base = arranged();
        let template = base.arrangement().lanes()[0].clone();
        let mut id = base.arrangement().lanes().last().expect("lane").id;
        let edits: Vec<_> = (4..=total)
            .map(|number| {
                id = id.next().expect("next lane id");
                arrangement::Edit::AddLane(Lane {
                    id,
                    name: LaneName::new(&format!("Lane {number}")).expect("unique lane name"),
                    ..template.clone()
                })
                .into()
            })
            .collect();
        let (near, _far) = link::open();
        Session::new(
            base.edited(edits).expect("valid arrangement"),
            GrooveBank::empty(),
            near,
            Box::new(Nowhere),
        )
    };

    let small = make_session(3);
    let mut workspace = Workspace::new(&small);
    workspace.lay_out(&[LensKind::Score]);
    let tall = Viewport {
        width: 1000.0,
        height: 900.0,
    };
    let initial = compose(&workspace.frame(&small), tall);
    assert_eq!(
        (
            initial.scrolled[0].whole,
            initial.scrolled[0].total,
            initial.scrolled[0].furthest
        ),
        (3, 3, 0)
    );
    assert!(!workspace.fit(&initial.scrolled));

    // Switch to a 16-lane song and press End before the next layout: all 16 lanes are
    // still built and clickable without leaving lanes 0..10 blank.
    let mut larger = make_session(16);
    let end = KeyPress {
        key: Key::End,
        modifiers: Modifiers::default(),
        repeat: false,
    };
    workspace.offer(&Event::Key(&end), &mut larger);
    let after = compose(&workspace.frame(&larger), tall);
    let lane_hits = after
        .hits
        .entries()
        .iter()
        .filter(|entry| matches!(entry.target, Target::Score(_, ScoreHit::Lane { .. })))
        .count();
    assert_eq!(lane_hits, 16);
}
