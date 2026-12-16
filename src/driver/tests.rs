use super::*;
use cadence_model::arrangement::{
    self,
    lane::{Lane, LaneName},
};
use cadence_playback::link::{self, Meters, StereoLevel, Telemetry, Transport};
use cadence_scene::display::{Bloom, Color, Quad};
use cadence_scene::text::Family;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_testkit::{arranged, Nowhere};
use cadence_view::hit::{HitMap, ScoreHit, Target};
use cadence_workspace::lens::LensKind;
use std::collections::VecDeque;

fn session() -> Session {
    let (near, _far) = link::open();
    Session::new(arranged(), GrooveBank::empty(), near, Box::new(Nowhere))
}

fn twenty_lanes() -> Session {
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
    Session::new(
        base.edited(edits).expect("valid arrangement"),
        GrooveBank::empty(),
        near,
        Box::new(Nowhere),
    )
}

#[test]
fn resizing_taller_rebuilds_newly_exposed_lanes_in_the_same_scene() {
    let compact = Viewport {
        width: 1000.0,
        height: 360.0,
    };
    let tall = Viewport {
        width: 1000.0,
        height: 900.0,
    };
    let mut editor = Editor::new(twenty_lanes(), compact);
    editor.workspace.lay_out(&[LensKind::Score]);

    let initial_lanes = editor
        .scene()
        .hits
        .entries()
        .iter()
        .filter(|entry| matches!(entry.target, Target::Score(_, ScoreHit::Lane { .. })))
        .count();
    assert!(initial_lanes < 20);

    editor.resize(tall);
    let after_grow = editor
        .scene()
        .hits
        .entries()
        .iter()
        .filter(|entry| matches!(entry.target, Target::Score(_, ScoreHit::Lane { .. })))
        .count();
    assert_eq!(after_grow, 20);
}

fn score_editor() -> Editor {
    let mut editor = Editor::new(
        session(),
        Viewport {
            width: 1440.0,
            height: 900.0,
        },
    );
    editor.workspace.lay_out(&[LensKind::Score]);
    editor
}

const RED: Color = Color::rgb(200, 30, 30);
const BLUE: Color = Color::rgb(30, 30, 200);
const NO_BLOOM: Bloom = Bloom { reach: 0.0 };

/// A scene that paints the whole of a small screen one colour.
fn painted(color: Color) -> Scene {
    let viewport = Viewport {
        width: 64.0,
        height: 48.0,
    };
    let mut display = DisplayList::new(viewport, Family::default(), NO_BLOOM);
    display.draw(Quad::solid(viewport.rect(), color));
    Scene {
        display,
        hits: HitMap::default(),
        scrolled: Vec::new(),
    }
}

/// A screen that keeps what it is handed, and refuses what it is told to.
#[derive(Default)]
struct Glass {
    hidden: bool,
    /// What it showed, in order.
    shown: Vec<DisplayList>,
    /// How many times it was handed a display list.
    handed: usize,
    /// How many captures were asked of it.
    captures: usize,
    refusals: VecDeque<Unpainted>,
}

impl Draw for Glass {
    fn showing(&self) -> bool {
        !self.hidden
    }

    fn present(&mut self, display: &DisplayList) -> Result<(), Unpainted> {
        self.handed += 1;
        match self.refusals.pop_front() {
            Some(why) => Err(why),
            None => {
                self.shown.push(display.clone());
                Ok(())
            }
        }
    }

    fn capture(&mut self, _display: &DisplayList) -> Result<Image, Unpainted> {
        self.captures += 1;
        match self.refusals.pop_front() {
            Some(why) => Err(why),
            None => Ok(Image {
                width: 1,
                height: 1,
                rgba: vec![0, 0, 0, 255],
            }),
        }
    }
}

/// A control connection in memory that queues requests and records every reply.
#[derive(Default)]
struct Wire {
    pending: Vec<(Client, Request)>,
    replies: Vec<(Client, Reply)>,
}

impl Wire {
    fn ask(&mut self, client: u64, request: Request) {
        self.pending.push((Client(client), request));
    }
}

impl Control for Wire {
    fn requests(&mut self) -> Vec<(Client, Request)> {
        std::mem::take(&mut self.pending)
    }

    fn reply(&mut self, to: Client, reply: Reply) {
        self.replies.push((to, reply));
    }

    fn wait(&mut self, _at_most: Option<Duration>) -> Reach {
        Reach::Open
    }

    fn on_request(&mut self, _wake: Box<dyn Fn() + Send + Sync>) {}
}

#[test]
fn a_scene_is_put_on_the_screen_once_and_again_only_when_what_it_paints_changes_or_is_gone() {
    let mut workspace = Workspace::new(&session());
    let mut screen = Screen::default();
    let mut glass = Glass::default();
    let mut laid = 0;
    let mut lay_out = |screen: &mut Screen, color| {
        screen.laid_out(|| {
            laid += 1;
            painted(color)
        });
    };

    lay_out(&mut screen, RED);
    screen.present(&mut glass, &mut workspace);
    lay_out(&mut screen, BLUE);
    screen.present(&mut glass, &mut workspace);
    assert_eq!(
        glass.shown,
        [painted(RED).display],
        "nothing stale, nothing laid out"
    );

    screen.stale();
    lay_out(&mut screen, RED);
    screen.present(&mut glass, &mut workspace);
    assert_eq!(
        glass.handed, 1,
        "laid out again, it paints what the screen shows"
    );

    screen.stale();
    lay_out(&mut screen, BLUE);
    screen.present(&mut glass, &mut workspace);
    screen.present(&mut glass, &mut workspace);
    assert_eq!(glass.shown, [painted(RED).display, painted(BLUE).display]);

    screen.exposed();
    screen.present(&mut glass, &mut workspace);
    assert_eq!(glass.handed, 3, "what was on the screen is gone");
    drop(lay_out);
    assert_eq!(laid, 3);
}

#[test]
fn a_screen_that_cannot_be_seen_is_handed_nothing_until_it_can() {
    let mut workspace = Workspace::new(&session());
    let mut screen = Screen::default();
    let mut glass = Glass {
        hidden: true,
        ..Glass::default()
    };
    screen.laid_out(|| painted(RED));
    screen.present(&mut glass, &mut workspace);
    assert_eq!(glass.handed, 0);
    glass.hidden = false;
    screen.present(&mut glass, &mut workspace);
    assert_eq!(glass.shown, [painted(RED).display]);
}

/// Whether the screen lays its scene out again, when asked for it.
fn lays_out(screen: &mut Screen) -> bool {
    let mut laid = false;
    screen.laid_out(|| {
        laid = true;
        painted(RED)
    });
    laid
}

#[test]
fn a_refused_frame_is_handed_over_again_the_next_time_and_told_once_for_each_fault_in_a_row() {
    let mut session = session();
    let mut workspace = Workspace::new(&session);
    let mut screen = Screen::default();
    let mut glass = Glass {
        refusals: VecDeque::from([
            Unpainted::TimedOut,
            Unpainted::TimedOut,
            Unpainted::Unavailable,
        ]),
        ..Glass::default()
    };
    let timed_out = "The screen could not be drawn: the graphics device did not finish it in time";
    let lost = "The screen could not be drawn: the graphics device was lost and no other could be \
                opened";

    assert!(lays_out(&mut screen));
    screen.present(&mut glass, &mut workspace);
    assert_eq!(workspace.status(), Some(timed_out));
    assert!(
        lays_out(&mut screen),
        "the status line it is told in is drawn"
    );

    workspace.offer(&Event::Command(Command::Undo), &mut session);
    assert_eq!(workspace.status(), Some("Nothing to undo"));
    screen.present(&mut glass, &mut workspace);
    assert_eq!(glass.handed, 2, "tried again");
    assert_eq!(
        workspace.status(),
        Some("Nothing to undo"),
        "the same fault"
    );
    assert!(!lays_out(&mut screen), "and nothing new to draw for it");

    screen.present(&mut glass, &mut workspace);
    assert_eq!(workspace.status(), Some(lost), "another fault");
    screen.present(&mut glass, &mut workspace);
    assert_eq!(glass.shown, [painted(RED).display]);
    screen.present(&mut glass, &mut workspace);
    assert_eq!(glass.handed, 4, "the screen shows it");

    glass.refusals.push_back(Unpainted::Unavailable);
    screen.exposed();
    workspace.offer(&Event::Command(Command::Undo), &mut session);
    screen.present(&mut glass, &mut workspace);
    assert_eq!(
        workspace.status(),
        Some(lost),
        "after a frame drawn, a fault is told again"
    );
}

#[test]
fn a_turn_carries_on_after_a_refused_frame_tells_a_control_client_and_retries_next_turn() {
    let mut editor = score_editor();
    let mut glass = Glass {
        refusals: VecDeque::from([Unpainted::Refused]),
        ..Glass::default()
    };
    let mut wire = Wire::default();

    assert_eq!(
        drive(&mut editor, [], Some(&mut glass), Some(&mut wire)),
        Turn::Still
    );
    let refused = "The screen could not be drawn: the graphics device refused it";
    assert_eq!(editor.workspace.status(), Some(refused));
    assert_eq!((glass.handed, glass.shown.len()), (1, 0));

    // A control client sees the fault in the state, input is still offered, and the
    // next present succeeds.
    wire.ask(1, Request::State);
    assert_eq!(
        drive(&mut editor, [], Some(&mut glass), Some(&mut wire)),
        Turn::Still
    );
    let Some((Client(1), Reply::Told(cadence_wire::Reply::State(state)))) = wire.replies.pop()
    else {
        panic!("expected a state reply");
    };
    assert_eq!(state.status.as_deref(), Some(refused));
    assert_eq!((glass.handed, glass.shown.len()), (2, 1));

    // Another idle turn presents nothing.
    assert_eq!(
        drive(&mut editor, [], Some(&mut glass), Some(&mut wire)),
        Turn::Still
    );
    assert_eq!(glass.handed, 2);

    // Input is still offered and updates the screen.
    assert_eq!(
        drive(
            &mut editor,
            [WindowEvent::Input(Input::Command(Command::Undo))],
            Some(&mut glass),
            Some(&mut wire),
        ),
        Turn::Still
    );
    assert_eq!(editor.workspace.status(), Some("Nothing to undo"));
    assert_eq!((glass.handed, glass.shown.len()), (3, 2));
    assert_eq!(glass.shown.last(), Some(&editor.scene().display));
}

#[test]
fn expose_presents_the_cached_scene_and_hidden_screens_still_answer_screenshots() {
    let mut editor = score_editor();
    let mut glass = Glass::default();
    let mut wire = Wire::default();

    assert_eq!(
        drive(&mut editor, [], Some(&mut glass), Some(&mut wire)),
        Turn::Still
    );
    assert_eq!(glass.handed, 1);

    assert_eq!(
        drive(
            &mut editor,
            [WindowEvent::Exposed],
            Some(&mut glass),
            Some(&mut wire),
        ),
        Turn::Still
    );
    assert_eq!(glass.handed, 2, "exposed re-presents the cached scene");

    glass.hidden = true;
    wire.ask(2, Request::Screenshot);
    assert_eq!(
        drive(
            &mut editor,
            [WindowEvent::Exposed],
            Some(&mut glass),
            Some(&mut wire),
        ),
        Turn::Still
    );
    assert_eq!(glass.handed, 2, "hidden window is not presented to");
    assert_eq!(glass.captures, 1, "capture still runs when hidden");
    assert!(matches!(
        wire.replies.pop(),
        Some((Client(2), Reply::Drawn { .. }))
    ));
}

#[test]
fn closing_the_window_or_quitting_by_control_ends_the_turn() {
    let mut editor = score_editor();
    let mut glass = Glass::default();
    let mut wire = Wire::default();

    assert_eq!(
        drive(
            &mut editor,
            [WindowEvent::Closed],
            Some(&mut glass),
            Some(&mut wire),
        ),
        Turn::Quit
    );
    assert_eq!(glass.handed, 0);

    wire.ask(7, Request::Run(Command::Quit));
    assert_eq!(
        drive(&mut editor, [], Some(&mut glass), Some(&mut wire)),
        Turn::Quit
    );
    assert!(matches!(
        wire.replies.pop(),
        Some((Client(7), Reply::Told(cadence_wire::Reply::State(_))))
    ));
}

#[test]
fn what_plays_the_song_reporting_something_new_keeps_the_editor_moving_for_the_turn_after() {
    let reading = Reading::of(&session());
    let mut watch = Watch::new(reading);
    assert!(!watch.see(reading));
    assert!(!watch.settling);

    let transport = Transport {
        playing: true,
        step: 4,
    };
    let playing = Reading {
        transport,
        ..reading
    };
    assert!(watch.see(playing), "a frame reads the transport");
    assert!(watch.settling);
    assert!(!watch.see(playing));
    assert!(!watch.settling, "the report at rest");

    let changed = Reading {
        dirty: true,
        ..playing
    };
    assert!(
        watch.see(changed),
        "a frame reads whether the song is saved"
    );
    assert!(!watch.settling, "and nothing moves by itself for it");
}

#[test]
fn an_editor_on_a_song_that_is_not_playing_is_still() {
    let mut editor = score_editor();
    assert!(!editor.moving());

    // A telemetry change puts the editor in settling motion until the next steady tick.
    let playing = Reading {
        transport: Transport {
            playing: false,
            step: 1,
        },
        ..editor.watch.reading
    };
    editor.watch.see(playing);
    assert!(editor.moving());
    editor.watch.see(playing);
    assert!(!editor.moving());
}

#[test]
fn moving_follows_transport_playing_awaited_change_and_settling_telemetry() {
    use cadence_model::address::Address;
    use cadence_model::store::Unread;
    use cadence_notation::spec::Spec;
    use cadence_session::song::document::Document;
    use cadence_sound::mixer::LiveFlags;

    struct FakeRead {
        telemetry: Telemetry,
        awaiting: bool,
    }
    impl Read for FakeRead {
        fn document(&self) -> &Document {
            unreachable!()
        }
        fn path(&self) -> Option<&std::path::Path> {
            None
        }
        fn value(&self, _address: Address) -> f32 {
            unreachable!()
        }
        fn spec(&self, _address: Address) -> Option<Spec<'_>> {
            unreachable!()
        }
        fn dirty(&self) -> bool {
            false
        }
        fn telemetry(&self) -> &Telemetry {
            &self.telemetry
        }
        fn awaiting(&self) -> bool {
            self.awaiting
        }
        fn playhead(&self) -> Option<u32> {
            None
        }
        fn flags(&self) -> &LiveFlags {
            unreachable!()
        }
        fn unread(&self) -> &[Unread] {
            &[]
        }
    }

    let still = FakeRead {
        telemetry: Telemetry::default(),
        awaiting: false,
    };
    assert!(!moving_for(&still, false));
    assert!(moving_for(&still, true), "settling telemetry keeps moving");

    let awaiting = FakeRead {
        telemetry: Telemetry::default(),
        awaiting: true,
    };
    assert!(
        moving_for(&awaiting, false),
        "unconfirmed play/stop keeps moving"
    );

    let playing = FakeRead {
        telemetry: Telemetry {
            transport: Transport {
                playing: true,
                step: 0,
            },
            ..Telemetry::default()
        },
        awaiting: false,
    };
    assert!(moving_for(&playing, false), "playing song keeps moving");

    let mut active_meters = Meters::SILENT;
    active_meters.set_master(StereoLevel::new(0.4, 0.3));
    let metering = FakeRead {
        telemetry: Telemetry {
            meters: active_meters,
            ..Telemetry::default()
        },
        awaiting: false,
    };
    assert!(
        moving_for(&metering, false),
        "non-silent meters keep the editor moving until decay settles"
    );
}

#[test]
fn a_hidden_editor_skips_layout_and_resize_presents_only_when_viewport_changes() {
    let mut editor = score_editor();
    let mut glass = Glass {
        hidden: true,
        ..Glass::default()
    };

    assert_eq!(drive(&mut editor, [], Some(&mut glass), None), Turn::Still);
    assert_eq!(glass.handed, 0);
    assert!(
        editor.screen.scene.is_none(),
        "nothing is laid out while the screen cannot be seen"
    );

    glass.hidden = false;
    assert_eq!(drive(&mut editor, [], Some(&mut glass), None), Turn::Still);
    assert_eq!(glass.handed, 1);
    assert!(editor.screen.scene.is_some());

    // While hidden again, input marks the scene stale without laying it out until shown.
    glass.hidden = true;
    assert_eq!(
        drive(
            &mut editor,
            [WindowEvent::Input(Input::Command(Command::Undo))],
            Some(&mut glass),
            None,
        ),
        Turn::Still
    );
    assert_eq!(glass.handed, 1);
    assert!(editor.screen.stale, "layout deferred while hidden");

    glass.hidden = false;
    assert_eq!(drive(&mut editor, [], Some(&mut glass), None), Turn::Still);
    assert_eq!(glass.handed, 2);
    assert!(!editor.screen.stale);

    // Resizing to the same viewport does nothing; resizing to a new viewport marks stale
    // and presents at the new size.
    assert_eq!(
        drive(
            &mut editor,
            [WindowEvent::Resized(Viewport {
                width: 1440.0,
                height: 900.0,
            })],
            Some(&mut glass),
            None,
        ),
        Turn::Still
    );
    assert_eq!(glass.handed, 2, "unchanged viewport does not re-present");

    let smaller = Viewport {
        width: 1000.0,
        height: 700.0,
    };
    assert_eq!(
        drive(
            &mut editor,
            [WindowEvent::Resized(smaller)],
            Some(&mut glass),
            None,
        ),
        Turn::Still
    );
    assert_eq!(glass.handed, 3);
    assert_eq!(glass.shown.last().map(DisplayList::viewport), Some(smaller));
}

#[test]
fn lay_out_marks_screen_stale_and_presents_the_updated_tiles() {
    let mut editor = score_editor();
    let mut glass = Glass::default();

    assert_eq!(drive(&mut editor, [], Some(&mut glass), None), Turn::Still);
    assert_eq!(glass.handed, 1);

    editor.lay_out(&[LensKind::Score, LensKind::Score]);
    assert!(editor.screen.stale);
    assert_eq!(drive(&mut editor, [], Some(&mut glass), None), Turn::Still);
    assert_eq!(glass.handed, 2);
}

#[test]
fn tick_keeps_screen_clean_at_rest_and_invalidates_when_telemetry_changes() {
    let (near, mut far) = link::open();
    let session = Session::new(arranged(), GrooveBank::empty(), near, Box::new(Nowhere));
    let mut editor = Editor::new(
        session,
        Viewport {
            width: 1440.0,
            height: 900.0,
        },
    );
    editor.lay_out(&[LensKind::Score]);
    let mut glass = Glass::default();

    assert_eq!(turn(&mut editor, [], Some(&mut glass), None), Turn::Still);
    assert_eq!(glass.handed, 1);
    assert!(!editor.screen.stale);

    assert_eq!(turn(&mut editor, [], Some(&mut glass), None), Turn::Still);
    assert_eq!(glass.handed, 1, "idle tick does not re-present");
    assert!(!editor.screen.stale);

    far.telemetry.publish(Telemetry {
        transport: Transport {
            playing: false,
            step: 3,
        },
        ..Telemetry::default()
    });
    assert_eq!(editor.tick(), Flow::Continue);
    assert!(editor.screen.stale, "fresh telemetry invalidates the scene");
    assert!(editor.moving(), "settling telemetry reports moving");

    assert_eq!(editor.tick(), Flow::Continue);
    assert!(
        !editor.moving(),
        "steady stopped telemetry returns to still"
    );
}

#[test]
fn advancing_telemetry_frames_alone_keeps_editor_still_while_meter_changes_wake_and_settle() {
    let (near, mut far) = link::open();
    let project = arranged();
    let rack_id = project.mixer().racks()[0].id();
    let session = Session::new(project, GrooveBank::empty(), near, Box::new(Nowhere));
    let mut editor = Editor::new(
        session,
        Viewport {
            width: 1440.0,
            height: 900.0,
        },
    );
    editor.lay_out(&[LensKind::Score]);
    let mut glass = Glass::default();

    // Initial render settles into Still.
    assert_eq!(turn(&mut editor, [], Some(&mut glass), None), Turn::Still);
    assert_eq!(glass.handed, 1);

    // Live audio callback advancing `frames` while stopped and silent must NOT invalidate
    // the screen or wake the editor out of Turn::Still (0% idle GUI CPU).
    for callback in 1..=5_u64 {
        far.telemetry.publish(Telemetry {
            transport: Transport::default(),
            frames: callback * 512,
            meters: Meters::SILENT,
        });
        assert_eq!(
            turn(&mut editor, [], Some(&mut glass), None),
            Turn::Still,
            "silent frame tick {callback} must remain Still"
        );
        assert!(!editor.screen.stale);
        assert_eq!(glass.handed, 1, "silent frame ticks must not re-present");
        assert_eq!(editor.session.telemetry().frames, callback * 512);
    }

    // Active meters mark the screen stale and report Moving.
    let mut meters = Meters::SILENT;
    meters.set_master(StereoLevel::new(0.5, 0.4));
    meters.set_rack(rack_id, StereoLevel::new(0.5, 0.4));
    far.telemetry.publish(Telemetry {
        transport: Transport::default(),
        frames: 6 * 512,
        meters,
    });
    assert_eq!(editor.tick(), Flow::Continue);
    assert!(editor.screen.stale, "non-zero meters mark screen stale");
    assert!(editor.moving(), "active meters keep editor moving");

    // Constant non-zero meters stay Moving even without changing value so decay is seen.
    editor.screen.stale = false;
    far.telemetry.publish(Telemetry {
        transport: Transport::default(),
        frames: 7 * 512,
        meters,
    });
    assert_eq!(editor.tick(), Flow::Continue);
    assert!(!editor.screen.stale, "unchanged meter does not re-dirty");
    assert!(editor.moving(), "active meters stay moving until silent");

    // Meters dropping back to exact zero mark the screen stale for one settling turn.
    far.telemetry.publish(Telemetry {
        transport: Transport::default(),
        frames: 8 * 512,
        meters: Meters::SILENT,
    });
    assert_eq!(editor.tick(), Flow::Continue);
    assert!(
        editor.screen.stale,
        "return to zero marks screen stale to clear meter"
    );
    assert!(
        editor.moving(),
        "settling turn stays moving once after meter drop"
    );

    // Next silent frame tick settles completely back to Still.
    editor.screen.stale = false;
    far.telemetry.publish(Telemetry {
        transport: Transport::default(),
        frames: 9 * 512,
        meters: Meters::SILENT,
    });
    assert_eq!(turn(&mut editor, [], Some(&mut glass), None), Turn::Still);
    assert!(!editor.moving());
}
