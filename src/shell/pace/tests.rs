use super::*;
use cadence_scene::Viewport;
use cadence_view::input::{Key, KeyPress, Modifiers, Offset, Pinch, Point, PointerEvent, Scroll};

/// A display of 120 refreshes a second.
const REFRESH: Duration = Duration::from_nanos(8_333_333);

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn key() -> WindowEvent {
    WindowEvent::Input(Input::Key(KeyPress {
        key: Key::Char('a'),
        modifiers: Modifiers::default(),
        repeat: false,
    }))
}

fn pointer(phase: Phase, x: f32) -> WindowEvent {
    WindowEvent::Input(Input::Pointer(PointerEvent {
        phase,
        at: Point { x, y: 0.0 },
        modifiers: Modifiers::default(),
    }))
}

fn scroll(y: f32) -> WindowEvent {
    WindowEvent::Input(Input::Scroll(Scroll {
        at: Point { x: 1.0, y: 1.0 },
        by: Offset { x: 0.0, y },
        modifiers: Modifiers::default(),
    }))
}

/// What a turn would be handed, told as the phase of each pointer event and the
/// distance of each scroll.
fn taken(gate: &mut Gate) -> Vec<String> {
    let told = gate.take().map(|event| match event {
        WindowEvent::Input(Input::Pointer(pointer)) => {
            format!("{:?} {}", pointer.phase, pointer.at.x)
        }
        WindowEvent::Input(Input::Scroll(scroll)) => format!("scroll {}", scroll.by.y),
        WindowEvent::Input(Input::Pinch(pinch)) => format!("pinch {}", pinch.by),
        WindowEvent::Input(Input::Key(press)) => format!("{:?}", press.key),
        WindowEvent::Resized(viewport) => format!("{} wide", viewport.width),
        WindowEvent::Exposed => "exposed".to_owned(),
        WindowEvent::Closed => "closed".to_owned(),
        WindowEvent::Input(_) => "other".to_owned(),
    });
    told.collect()
}

#[test]
fn a_still_editor_takes_no_turn_until_something_happens_and_then_waits_for_events() {
    let start = Instant::now();
    let mut gate = Gate::new(REFRESH);
    assert!(!gate.ready(start));
    assert!(
        !gate.ready(start + Duration::from_secs(3600)),
        "an hour on, still nothing"
    );
    assert_eq!(gate.after(Turn::Still, start, start), Wait::Event);

    gate.push(key());
    assert!(gate.ready(start), "input takes a turn at once");
    taken(&mut gate);
    assert!(!gate.ready(start));

    gate.wake();
    assert!(gate.ready(start), "a control request takes a turn at once");
    taken(&mut gate);
    assert!(!gate.ready(start));
}

#[test]
fn everything_waiting_is_taken_in_one_turn_in_order_and_moves_and_scrolls_are_merged() {
    let mut gate = Gate::new(REFRESH);
    gate.push(pointer(Phase::Move, 1.0));
    gate.push(pointer(Phase::Move, 2.0));
    gate.push(pointer(Phase::Press, 2.0));
    gate.push(pointer(Phase::Move, 3.0));
    gate.push(pointer(Phase::Move, 4.0));
    gate.push(pointer(Phase::Release, 4.0));
    gate.push(scroll(10.0));
    gate.push(scroll(-4.0));
    gate.push(key());
    gate.push(scroll(1.0));
    let spread = |by| {
        WindowEvent::Input(Input::Pinch(Pinch {
            at: Point { x: 1.0, y: 1.0 },
            by,
            modifiers: Modifiers::default(),
        }))
    };
    gate.push(spread(2.0));
    gate.push(spread(1.5));
    let wide = |width| {
        WindowEvent::Resized(Viewport {
            width,
            height: 600.0,
        })
    };
    gate.push(wide(800.0));
    gate.push(wide(820.0));
    gate.push(WindowEvent::Exposed);
    gate.push(WindowEvent::Exposed);
    let expected = [
        "Move 2",
        "Press 2",
        "Move 4",
        "Release 4",
        "scroll 6",
        "Char('a')",
        "scroll 1",
        "pinch 3",
        "820 wide",
        "exposed",
    ];
    assert_eq!(taken(&mut gate), expected);
    assert_eq!(taken(&mut gate), Vec::<String>::new());
}

#[test]
fn a_moving_editor_takes_a_turn_each_refresh_and_input_waits_for_it() {
    let start = Instant::now();
    let mut gate = Gate::new(REFRESH);
    assert_eq!(
        gate.after(Turn::Moving, start, start + ms(1)),
        Wait::Until(start + REFRESH)
    );
    gate.push(key());
    gate.wake();
    assert!(!gate.ready(start + ms(1)), "input waits for the frame");
    assert!(gate.ready(start + REFRESH), "for one refresh at most");
    let mut turns = Vec::new();
    let mut now = start + REFRESH;
    for _ in 0..4 {
        taken(&mut gate);
        let Wait::Until(next) = gate.after(Turn::Moving, now, now + ms(2)) else {
            panic!("moving");
        };
        turns.push(next - start);
        assert!(!gate.ready(next - Duration::from_nanos(1)));
        now = next;
    }
    let refreshes: Vec<_> = (2..6).map(|n| REFRESH * n).collect();
    assert_eq!(
        turns, refreshes,
        "on the display's cadence, not a turn's length after"
    );
    assert_eq!(gate.after(Turn::Still, now, now), Wait::Event);
    assert!(!gate.ready(now + REFRESH * 10));
}

#[test]
fn a_turn_paced_by_vsync_proceeds_on_the_next_drain_without_skipping_a_refresh() {
    let start = Instant::now();
    let mut gate = Gate::new(REFRESH);
    gate.after(Turn::Moving, start, start + ms(1));

    // A turn starts on schedule and blocks in surface vsync slightly past one refresh:
    // it must not sleep an extra full refresh (which would halve the frame rate).
    let began = start + REFRESH;
    let ended = start + REFRESH * 2 + Duration::from_micros(200);
    assert_eq!(gate.after(Turn::Moving, began, ended), Wait::Until(ended));
    assert!(gate.ready(ended));

    // Once a subsequent turn finishes without presenting, it sleeps cleanly for the
    // rest of the refresh instead of spinning.
    let quiet_end = ended + Duration::from_micros(100);
    assert_eq!(
        gate.after(Turn::Moving, ended, quiet_end),
        Wait::Until(ended + REFRESH)
    );
    assert!(!gate.ready(quiet_end));
}

#[test]
fn a_turn_taken_early_keeps_the_cadence_and_one_that_falls_behind_is_not_made_up() {
    let start = Instant::now();
    let mut gate = Gate::new(REFRESH);
    gate.after(Turn::Moving, start, start);
    let early = gate.after(Turn::Moving, start + ms(2), start + ms(3));
    assert_eq!(
        early,
        Wait::Until(start + REFRESH),
        "a resize drew between frames"
    );

    let late_began = start + REFRESH * 4;
    let late_ended = late_began + ms(1);
    assert_eq!(
        gate.after(Turn::Moving, late_began, late_ended),
        Wait::Until(late_began + REFRESH)
    );
    assert!(!gate.ready(late_ended), "no burst to catch up");
    assert_eq!(gate.after(Turn::Quit, late_ended, late_ended), Wait::Exit);
}

#[test]
fn a_display_of_another_refresh_paces_the_turns_after_it() {
    let start = Instant::now();
    let mut gate = Gate::new(REFRESH);
    gate.after(Turn::Moving, start, start);
    gate.refresh(REFRESH * 2);
    let next = start + REFRESH;
    assert_eq!(
        gate.after(Turn::Moving, next, next + ms(1)),
        Wait::Until(next + REFRESH * 2)
    );
}

#[test]
fn a_turn_woken_slightly_past_due_stays_phase_locked_to_the_display_cadence() {
    let start = Instant::now();
    let mut gate = Gate::new(REFRESH);
    let Wait::Until(due) = gate.after(Turn::Moving, start, start) else {
        panic!("moving");
    };
    let jittered_began = due + ms(1);
    let jittered_ended = due + ms(2);
    assert_eq!(
        gate.after(Turn::Moving, jittered_began, jittered_ended),
        Wait::Until(due + REFRESH),
        "phase-locked to due + refresh, not drifted to began + refresh"
    );
}

#[test]
fn cancelling_scrolls_and_pinches_drop_and_mismatched_or_overflowing_events_do_not_merge() {
    let mut gate = Gate::new(REFRESH);
    let now = Instant::now();
    gate.push(scroll(10.0));
    gate.push(scroll(-10.0));
    assert!(!gate.ready(now), "cancelling scrolls leave nothing waiting");
    assert_eq!(taken(&mut gate), Vec::<String>::new());

    let spread = |at: Point, by: f32, modifiers: Modifiers| {
        WindowEvent::Input(Input::Pinch(Pinch { at, by, modifiers }))
    };
    let origin = Point { x: 1.0, y: 1.0 };
    let other = Point { x: 2.0, y: 1.0 };
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };

    gate.push(spread(origin, 2.0, Modifiers::default()));
    gate.push(spread(origin, 0.5, Modifiers::default()));
    assert!(!gate.ready(now), "cancelling pinches leave nothing waiting");

    // Pointer moves with different modifiers must not coalesce.
    gate.push(pointer(Phase::Move, 1.0));
    gate.push(WindowEvent::Input(Input::Pointer(PointerEvent {
        phase: Phase::Move,
        at: Point { x: 2.0, y: 0.0 },
        modifiers: shift,
    })));
    assert_eq!(gate.take().count(), 2, "moves across modifiers");

    // Scrolls with different position, different modifiers, or overflowing sum must not merge.
    let scroll_at = |at: Point, y: f32, modifiers: Modifiers| {
        WindowEvent::Input(Input::Scroll(Scroll {
            at,
            by: Offset { x: 0.0, y },
            modifiers,
        }))
    };
    gate.push(scroll_at(origin, 4.0, Modifiers::default()));
    gate.push(scroll_at(other, 5.0, Modifiers::default()));
    assert_eq!(gate.take().count(), 2, "scrolls across positions");

    gate.push(scroll_at(origin, 4.0, Modifiers::default()));
    gate.push(scroll_at(origin, 5.0, shift));
    assert_eq!(gate.take().count(), 2, "scrolls across modifiers");

    gate.push(scroll_at(origin, f32::MAX, shift));
    gate.push(scroll_at(origin, f32::MAX, shift));
    assert_eq!(gate.take().count(), 2, "scroll overflow does not merge");

    // Pinches with different position, different modifiers, overflow, or underflow must not merge.
    gate.push(spread(origin, 2.0, Modifiers::default()));
    gate.push(spread(other, 2.0, Modifiers::default()));
    assert_eq!(gate.take().count(), 2, "pinches across positions");

    gate.push(spread(origin, 2.0, Modifiers::default()));
    gate.push(spread(origin, 2.0, shift));
    assert_eq!(gate.take().count(), 2, "pinches across modifiers");

    gate.push(spread(origin, 1e25, shift));
    gate.push(spread(origin, 1e25, shift));
    assert_eq!(gate.take().count(), 2, "pinch overflow does not merge");

    gate.push(spread(origin, 1e-25, shift));
    gate.push(spread(origin, 1e-25, shift));
    assert_eq!(gate.take().count(), 2, "pinch underflow does not merge");
}
