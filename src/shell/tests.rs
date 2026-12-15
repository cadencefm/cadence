use super::*;
use crate::driver::{Client, Reach, Reply};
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
}

#[test]
fn invalid_or_extreme_densities_normalize_to_scale_one_for_renderer_viewport_and_opening() {
    assert_eq!(scale(2.0), Scale::new(2.0).unwrap_or(Scale::ONE));
    let invalid = [
        0.0,
        -0.0,
        -1.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MIN_POSITIVE / 2.0,
        f64::from(f32::MIN_POSITIVE / 2.0),
        1e300,
    ];
    let physical = PhysicalSize::new(1600, 900);
    for density in invalid {
        let normalized = scale(density);
        assert_eq!(normalized, Scale::ONE, "density {density:?}");
        assert_eq!(
            viewport_for(physical, normalized),
            Viewport {
                width: 1600.0,
                height: 900.0,
            },
            "viewport for {density:?}"
        );
        assert_eq!(
            opening_in(physical, density),
            LogicalSize::new(1440.0, 900.0 * ROOM),
            "opening for {density:?}"
        );
    }
    assert_eq!(
        viewport_for(PhysicalSize::new(2880, 1800), scale(2.0)),
        Viewport {
            width: 1440.0,
            height: 900.0,
        }
    );
}

#[test]
fn the_opening_window_fits_inside_its_display_without_falling_below_the_smallest_that_fits() {
    let large = fit_opening(LogicalSize::new(2560.0, 1440.0));
    assert_eq!(large, OPENING, "room to spare opens at the default size");
    assert_eq!(smallest_for(large), SMALLEST);

    let laptop = fit_opening(LogicalSize::new(1280.0, 800.0));
    assert_eq!(
        laptop,
        LogicalSize::new(1280.0 * ROOM, 800.0 * ROOM),
        "a laptop display keeps system bar headroom"
    );
    assert_eq!(smallest_for(laptop), SMALLEST);

    let compact = fit_opening(LogicalSize::new(800.0, 600.0));
    assert_eq!(
        compact,
        LogicalSize::new(SMALLEST.width, 600.0 * ROOM),
        "a compact display does not shrink below the smallest size that fits"
    );
    assert_eq!(smallest_for(compact), SMALLEST);

    let tiny = fit_opening(LogicalSize::new(640.0, 480.0));
    assert_eq!(
        tiny,
        LogicalSize::new(640.0, 480.0),
        "a display smaller than the minimum is never exceeded"
    );
    assert_eq!(
        smallest_for(tiny),
        LogicalSize::new(640.0, 480.0),
        "minimum size does not override a tiny display"
    );
    assert_eq!(fit_opening(LogicalSize::new(0.0, f64::NAN)), OPENING);
}

#[test]
fn a_screen_shows_only_when_it_has_area_is_not_occluded_and_is_not_minimised() {
    assert!(can_show(true, false, None));
    assert!(can_show(true, false, Some(false)));
    assert!(!can_show(false, false, None));
    assert!(!can_show(true, true, None));
    assert!(!can_show(true, false, Some(true)));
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

    fn wait(&mut self, _at_most: Option<Duration>) -> Reach {
        Reach::Open
    }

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
