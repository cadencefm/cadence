//! `cadence-midi-log` recording through the system's own MIDI ports.
use cadence::midi_script::Step;
use cadence_engine::midi::{MidiMessage, VirtualController};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

const KEY: MidiMessage = MidiMessage::NoteOn {
    channel: 0,
    note: 60,
    velocity: 96,
};
const RELEASE: MidiMessage = MidiMessage::NoteOff {
    channel: 0,
    note: 60,
};

/// Connecting reads the name of every port, which fails if one closes meanwhile.
fn take_turns() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Other tests and programs share the system's port names.
fn unique(name: &str) -> String {
    format!("cadence-test {name} {}", std::process::id())
}

fn controller(name: &str) -> (String, VirtualController) {
    let name = unique(name);
    let controller = VirtualController::open(&name, |_| {}).unwrap();
    (name, controller)
}

/// Starts `command` and returns once its first line, which begins with `ready`, is out.
fn start(command: &mut Command, ready: &str) -> Child {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut output = BufReader::new(child.stdout.as_mut().unwrap());
    output.read_line(&mut line).unwrap();
    assert!(line.starts_with(ready), "{line}");
    child
}

/// Returns once the recorder is listening.
fn record(port: &str, file: &Path) -> Child {
    let mut recorder = Command::new(env!("CARGO_BIN_EXE_cadence-midi-log"));
    start(recorder.arg(file).args(["--midi-in", port]), "RECORDING")
}

fn press_enter(mut recorder: Child) -> Output {
    recorder.stdin.as_mut().unwrap().write_all(b"\n").unwrap();
    recorder.wait_with_output().unwrap()
}

/// Waits for a recording to end without anyone stopping it.
fn ends_by_itself(mut recorder: Child) -> Output {
    // Waiting for a child closes its input, which would stop the recording.
    let _enter = recorder.stdin.take();
    recorder.wait_with_output().unwrap()
}

fn text(output: &[u8]) -> &str {
    std::str::from_utf8(output).unwrap()
}

/// What a recording holds, and when.
fn saved(file: &Path) -> Vec<(Duration, MidiMessage)> {
    let text = std::fs::read_to_string(file).unwrap();
    text.lines()
        .map(|line| match line.parse().unwrap() {
            Step::Send {
                at: Some(at),
                message,
            } => (at, message),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_recording_outlasts_other_ports_and_is_saved_when_its_own_closes() {
    let _turn = take_turns();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("idea.txt");
    let (name, mut keys) = controller("recorded");
    let (_, unrelated) = controller("unrelated");
    let mut recorder = record(&name, &file);

    keys.send(KEY).unwrap();
    drop(unrelated);
    // Long enough for the recorder to have looked for its port again.
    sleep(Duration::from_millis(1_500));
    assert!(recorder.try_wait().unwrap().is_none());
    keys.send(RELEASE).unwrap();
    drop(keys);

    let output = ends_by_itself(recorder);
    assert!(!output.status.success());
    let (summary, problem) = (text(&output.stdout), text(&output.stderr));
    assert!(summary.starts_with("SAVED"), "{summary}");
    assert!(summary.trim_end().ends_with("messages: 2"), "{summary}");
    assert!(problem.contains("disconnected"), "{problem}");
    let commands: Vec<_> = saved(&file).into_iter().map(|(_, sent)| sent).collect();
    assert_eq!(commands, [KEY, RELEASE]);
}

const HOLD: Duration = Duration::from_millis(800);

/// Checks that the one key in `file` stayed down. A busy system may deliver it late, which
/// shortens the time it appears to be held.
fn assert_held(file: &Path, pressed: Instant) {
    let saved = saved(file);
    let &[(down, KEY), (up, RELEASE)] = saved.as_slice() else {
        panic!("{saved:?}");
    };
    let held = up - down;
    assert!((HOLD / 2..=pressed.elapsed()).contains(&held), "{held:?}");
}

#[test]
fn a_key_held_until_the_recording_stops_keeps_its_length() {
    let _turn = take_turns();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("idea.txt");
    let (name, mut keys) = controller("held");
    let recorder = record(&name, &file);
    // The key's length counts from its press, not from the start of the recording.
    sleep(HOLD);
    let pressed = Instant::now();
    keys.send(KEY).unwrap();
    sleep(HOLD);
    let output = press_enter(recorder);
    assert!(output.status.success(), "{output:?}");
    assert_held(&file, pressed);
}

#[test]
fn a_key_held_when_the_controller_is_unplugged_keeps_its_length() {
    let _turn = take_turns();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("idea.txt");
    let name = unique("unplugged");
    // A controller in a process of its own can go away without releasing its keys.
    let mut controller = start(
        Command::new(env!("CARGO_BIN_EXE_cadence-midi")).args(["--name", &name]),
        "READY",
    );
    let recorder = record(&name, &file);
    let pressed = Instant::now();
    let keys = controller.stdin.as_mut().unwrap();
    keys.write_all(b"on 1 60 96\n").unwrap();
    sleep(HOLD);
    controller.kill().unwrap();
    controller.wait().unwrap();
    let output = ends_by_itself(recorder);
    assert!(text(&output.stderr).contains("disconnected"), "{output:?}");
    assert_held(&file, pressed);
}

#[test]
fn a_recording_of_nothing_leaves_its_name_free_for_the_next_one() {
    let _turn = take_turns();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("idea.txt");
    let (name, mut keys) = controller("silent");

    let output = press_enter(record(&name, &file));
    assert!(output.status.success(), "{output:?}");
    let said = text(&output.stdout);
    assert!(said.starts_with("Nothing was played"), "{said}");
    assert!(!file.exists());

    for replaced in [true, false] {
        let recorder = record(&name, &file);
        if replaced {
            std::fs::remove_file(&file).unwrap();
        }
        std::fs::write(&file, "another take").unwrap();
        assert!(press_enter(recorder).status.success());
        assert_eq!(std::fs::read(&file).unwrap(), b"another take");
        std::fs::remove_file(&file).unwrap();
    }

    let recorder = record(&name, &file);
    keys.send(KEY).unwrap();
    keys.send(RELEASE).unwrap();
    // Delivery runs on a thread of the system's own.
    sleep(Duration::from_millis(100));
    let output = press_enter(recorder);
    assert!(text(&output.stdout).starts_with("SAVED"), "{output:?}");
    assert_eq!(saved(&file).len(), 2);

    let file = dir.path().join("unplugged.txt");
    let recorder = record(&name, &file);
    drop(keys);
    let output = ends_by_itself(recorder);
    assert!(!output.status.success());
    let (said, problem) = (text(&output.stdout), text(&output.stderr));
    assert!(said.starts_with("Nothing was played"), "{said}");
    assert!(problem.contains("disconnected"), "{problem}");
    assert!(!file.exists());
}
