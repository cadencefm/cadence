use super::*;
use crate::driver::{Client, Reply};
use cadence_wire::Request;
use std::sync::{Arc, Mutex};

#[test]
fn each_fault_of_the_renderer_is_passed_on_as_the_fact_the_user_is_told() {
    let faults = [
        (
            Fault::Unavailable(Unavailable::NoAdapter("gone".into())),
            Unpainted::Unavailable,
        ),
        (Fault::OutOfMemory, Unpainted::OutOfMemory),
        (Fault::Refused("a bad pipeline".into()), Unpainted::Refused),
        (Fault::Timeout, Unpainted::TimedOut),
        (
            Fault::TooLarge(Size {
                width: 20_000,
                height: 900,
            }),
            Unpainted::TooLarge,
        ),
    ];
    for (fault, told) in faults {
        assert_eq!(unpainted(&fault), told, "{fault}");
    }
}

#[test]
fn a_display_that_does_not_say_its_refresh_shows_a_frame_a_sixtieth_of_a_second() {
    assert_eq!(refresh(None), FRAME);
    assert_eq!(scale(2.0), Scale::new(2.0).unwrap_or(Scale::ONE));
    assert_eq!(scale(1e300), Scale::ONE);
}

#[test]
fn the_opening_window_fits_inside_its_display_without_falling_below_the_smallest_that_fits() {
    assert_eq!(
        fit_opening(LogicalSize::new(2560.0, 1440.0)),
        OPENING,
        "room to spare opens at the default size"
    );
    assert_eq!(
        fit_opening(LogicalSize::new(1280.0, 800.0)),
        LogicalSize::new(1280.0 * ROOM, 800.0 * ROOM),
        "a laptop display keeps system bar headroom"
    );
    assert_eq!(
        fit_opening(LogicalSize::new(800.0, 600.0)),
        LogicalSize::new(SMALLEST.width, 600.0 * ROOM),
        "a compact display does not shrink below the smallest size that fits"
    );
    assert_eq!(
        fit_opening(LogicalSize::new(640.0, 480.0)),
        LogicalSize::new(640.0, 480.0),
        "a display smaller than the minimum is never exceeded"
    );
    assert_eq!(fit_opening(LogicalSize::new(0.0, f64::NAN)), OPENING);
}

/// A fake control connection that invokes its registered wake callback when a request
/// arrives from another thread.
struct NotifyingControl {
    wake: Option<Box<dyn Fn() + Send + Sync>>,
}

impl NotifyingControl {
    fn new() -> Self {
        Self { wake: None }
    }

    fn arrive(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }
}

impl Control for NotifyingControl {
    fn requests(&mut self) -> Vec<(Client, Request)> {
        Vec::new()
    }

    fn reply(&mut self, _to: Client, _reply: Reply) {}

    fn wait(&mut self, _at_most: Option<Duration>) {}

    fn on_request(&mut self, wake: Box<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }
}

#[test]
fn a_control_request_wakes_a_still_gate_from_another_thread() {
    let gate = Arc::new(Mutex::new(Gate::new(FRAME)));
    let mut control = NotifyingControl::new();
    let wake_gate = Arc::clone(&gate);
    control.on_request(Box::new(move || {
        wake_gate.lock().unwrap().wake();
    }));

    let now = Instant::now();
    assert!(!gate.lock().unwrap().ready(now));
    std::thread::scope(|scope| {
        scope.spawn(|| control.arrive());
    });
    assert!(gate.lock().unwrap().ready(now));
}
