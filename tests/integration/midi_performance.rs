//! `cadence-midi-log` recording through the system's own MIDI ports.
use cadence_engine::midi::{MidiMessage, VirtualController};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

const KEY: MidiMessage = MidiMessage::NoteOn {
    channel: 0,
    note: 60,
    velocity: 96,
};
const RELEASE: MidiMessage = MidiMessage::NoteOff {
    channel: 0,
    note: 60,
};

/// Other tests and programs share the system's port names.
fn controller(name: &str) -> (String, VirtualController) {
    let name = format!("cadence-test {name} {}", std::process::id());
    let controller = VirtualController::open(&name, |_| {}).unwrap();
    (name, controller)
}

/// Returns once the recorder is listening.
fn record(port: &str, file: &Path) -> Child {
    let mut recorder = Command::new(env!("CARGO_BIN_EXE_cadence-midi-log"))
        .arg(file)
        .args(["--midi-in", port])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut output = BufReader::new(recorder.stdout.as_mut().unwrap());
    output.read_line(&mut line).unwrap();
    assert!(line.starts_with("RECORDING"), "{line}");
    recorder
}

#[test]
fn a_recording_outlasts_other_ports_and_is_saved_when_its_own_closes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("idea.txt");
    let (name, mut keys) = controller("recorded");
    let (_, unrelated) = controller("unrelated");
    let mut recorder = record(&name, &file);
    // Waiting for a child closes its input, which would stop the recording by itself.
    let _enter = recorder.stdin.take();

    keys.send(KEY).unwrap();
    drop(unrelated);
    // Long enough for the recorder to have looked for its port again.
    sleep(Duration::from_millis(1_500));
    assert!(recorder.try_wait().unwrap().is_none());
    keys.send(RELEASE).unwrap();
    drop(keys);

    assert!(!recorder.wait().unwrap().success());
    let (mut summary, mut problem) = (String::new(), String::new());
    recorder
        .stdout
        .unwrap()
        .read_to_string(&mut summary)
        .unwrap();
    recorder
        .stderr
        .unwrap()
        .read_to_string(&mut problem)
        .unwrap();
    assert!(summary.starts_with("SAVED"), "{summary}");
    assert!(summary.trim_end().ends_with("messages: 2"), "{summary}");
    assert!(problem.contains("disconnected"), "{problem}");
    let saved = std::fs::read_to_string(&file).unwrap();
    let commands: Vec<_> = saved
        .lines()
        .filter_map(|line| line.splitn(3, ' ').nth(2))
        .collect();
    assert_eq!(commands, ["on 1 60 96", "off 1 60"]);
}
