//! The system reports devices to one thread of a program, and only while it runs an event loop. This
//! has a program to itself so that the test is that thread.
#![cfg(all(target_os = "macos", feature = "midi"))]

use cadence_core::midi_map::FeedbackProtocol;
use cadence_engine::midi::{
    connect_exact, connect_output_exact, MidiPortScanner, MidiPortWatch, VirtualController,
};
use core_foundation::runloop::{kCFRunLoopDefaultMode, CFRunLoop};
use std::time::{Duration, Instant};

/// Runs the event loop, as the editor's window does all along, until `done` or for too long.
fn run_until(mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if done() {
            return true;
        }
        run_events(Duration::from_millis(20));
    }
    false
}

fn run_events(time: Duration) {
    CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, time, false);
}

/// The system passes news on about four times a second.
const SETTLE: Duration = Duration::from_millis(600);

#[test]
fn a_controller_unplugged_and_straight_back_is_reconnected_and_greeted_when_it_is_ready() {
    let unique = |name| format!("cadence-test {name} {}", std::process::id());
    let (keys, pads) = (unique("keys"), unique("pads"));
    let mut scanner = MidiPortScanner::open();
    let mut controller = VirtualController::open(&keys, |_| {}).unwrap();
    let _unrelated = VirtualController::open(&pads, |_| {}).unwrap();
    let input = connect_exact(&keys).unwrap();
    let output = connect_output_exact(&keys).unwrap();
    let other = connect_exact(&pads).unwrap();
    // Its ports have just been made, which the system is still telling everyone about.
    run_events(SETTLE);

    controller.unplug().unwrap();
    controller.plug(Duration::from_secs(1)).unwrap();
    let plugged = Instant::now();
    let watch = MidiPortWatch::new(Some(&input), Some(&output));
    let noticed = run_until(|| {
        let inputs = scanner.inputs(&watch).unwrap();
        let outputs = scanner.outputs(&watch).unwrap();
        // Nothing in the list gives it away.
        assert!(inputs.names.contains(&keys) && outputs.names.contains(&keys));
        inputs.connection_lost && outputs.connection_lost
    });
    assert!(noticed, "the system never said it was away");
    let watch = MidiPortWatch::new(Some(&other), None);
    assert!(!scanner.inputs(&watch).unwrap().connection_lost);

    let input = connect_exact(&keys).unwrap();
    let mut output = connect_output_exact(&keys).unwrap();
    assert!(run_until(
        || output.has_started(FeedbackProtocol::ArturiaDaw)
    ));
    assert!(plugged.elapsed() >= Duration::from_secs(1));
    let watch = MidiPortWatch::new(Some(&input), Some(&output));
    assert!(!scanner.inputs(&watch).unwrap().connection_lost);
    assert!(!scanner.outputs(&watch).unwrap().connection_lost);
}
