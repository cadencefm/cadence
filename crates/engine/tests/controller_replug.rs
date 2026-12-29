//! The system tells a program about its devices on the thread that opens MIDI first, and only while
//! that thread runs an event loop. This has a program to itself so that the test is that thread.
#![cfg(all(target_os = "macos", feature = "midi"))]

use cadence_engine::midi::{connect_exact, connect_output_exact, MidiPortScanner, MidiPortWatch};
use core_foundation::runloop::{kCFRunLoopDefaultMode, CFRunLoop};
use coremidi::{Client, Properties};
use std::time::{Duration, Instant};

/// Runs the event loop for a while, as the editor's window does all along. The system passes news
/// on about four times a second.
fn run_events(time: Duration) {
    CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, time, false);
}
const SETTLE: Duration = Duration::from_millis(600);

#[test]
fn a_controller_unplugged_and_straight_back_has_lost_its_connections() {
    let unique = |name| format!("cadence-test {name} {}", std::process::id());
    let (keys, pads) = (unique("keys"), unique("pads"));
    let client = Client::new(&keys).unwrap();
    let source = client.virtual_source(&keys).unwrap();
    let destination = client.virtual_destination(&keys, |_| {}).unwrap();
    let unrelated = client.virtual_source(&pads).unwrap();
    let mut scanner = MidiPortScanner::default();
    let (input, output) = (
        connect_exact(&keys).unwrap(),
        connect_output_exact(&keys).unwrap(),
    );
    let other = connect_exact(&pads).unwrap();
    // Its ports have just been made, which the system is still telling everyone about.
    run_events(SETTLE);

    let offline = Properties::offline();
    for gone in [true, false] {
        source.set_property(&offline, gone).unwrap();
        destination.set_property(&offline, gone).unwrap();
    }

    let watch = MidiPortWatch::new(Some(&input), Some(&output));
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let (inputs, outputs) = (
            scanner.inputs(&watch).unwrap(),
            scanner.outputs(&watch).unwrap(),
        );
        // Nothing in the list gives it away.
        assert!(inputs.names.contains(&keys) && outputs.names.contains(&keys));
        if inputs.connection_lost && outputs.connection_lost {
            break;
        }
        assert!(Instant::now() < end, "the system never said it was away");
        run_events(Duration::from_millis(20));
    }
    let watch = MidiPortWatch::new(Some(&other), None);
    assert!(!scanner.inputs(&watch).unwrap().connection_lost);

    let again = connect_exact(&keys).unwrap();
    run_events(SETTLE);
    let watch = MidiPortWatch::new(Some(&again), None);
    assert!(!scanner.inputs(&watch).unwrap().connection_lost);
    drop(unrelated);
}
