use crate::common::{self, cadence};
use cadence_app::{Action, App};
use cadence_core::domain::Velocity;
use cadence_core::material::{Launchable, NodeBody, Override, PhaseMode, Project, TransformOp};
use cadence_core::mixer::LiveFlags;
use cadence_core::store::Destination;
use cadence_core::store::SessionDir;
use cadence_core::take::{Take, TakeChange};
use cadence_engine::audio::{render_schedule_pcm, RenderReport};
use cadence_formats::project::{load_document, load_project, save_document, SessionRecovery};
use cadence_formats::take::{load_take, save_take};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};
use tempfile::tempdir;

#[path = "../../examples/afterglow/build.rs"]
mod afterglow;
#[path = "../../examples/glass-cathedral/build.rs"]
mod glass_cathedral;
#[path = "../../examples/iron-circuit/build.rs"]
mod iron_circuit;

fn save(project: &Project, path: &Path) {
    let lib = cadence_core::sampler::SampleLibrary::from_roots_only(&[], Some(path));
    common::app_with_os_io(project.clone(), path.to_path_buf(), lib)
        .save_project(&cadence_app::Approved::unused(path))
        .unwrap();
}

/// Run checked-in scripts from a private working directory. Relative take
/// paths, settings, and newly created projects all stay under the test root.
fn example_command(directory: &Path) -> Command {
    let mut command = cadence(directory);
    command
        .env("CADENCE_CONFIG_PATH", directory.join("example-config.json"))
        .args(["--silent", "--sample-roots-only", "--preset-dir"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("presets"));
    command
}

fn write_script(path: &Path, requests: &[Value]) {
    let mut script = fs::File::create(path).unwrap();
    for request in requests {
        serde_json::to_writer(&mut script, request).unwrap();
        writeln!(script).unwrap();
    }
}

fn responses(output: &Output) -> Vec<Value> {
    String::from_utf8(output.stdout.clone())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn stdio(directory: &Path, input: Vec<u8>) -> Output {
    stdio_with(directory, &[], input)
}

fn stdio_with(directory: &Path, args: &[&str], input: Vec<u8>) -> Output {
    let mut command = cadence(directory);
    command.args(["--stdio", "--silent"]).args(args);
    feed(&mut command, input)
}

fn feed(command: &mut Command, input: Vec<u8>) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    // Read responses while feeding large requests so neither pipe can deadlock.
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    output
}

#[test]
fn a_take_or_recovered_work_does_without_the_song_that_opens_at_launch() {
    let work = InterruptedSong::with_tempos(&[151.0]);
    let root = work.dir.path();
    let program = root.join("Bare.app/Contents/MacOS/cadence");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_cadence"), &program).unwrap();
    let mut app = App::new_in_memory(Project::demo(), "song.json".into()).unwrap();
    app.apply(Action::SetTakeArmed { armed: true }).unwrap();
    app.apply(Action::Play { playing: true }).unwrap();
    app.advance(4);
    app.apply(Action::Stop).unwrap();
    save_take(
        &Destination::unused(root.join("jam.take.jsonl")),
        &app.current_take().unwrap(),
    )
    .unwrap();
    let run = |args: &str| {
        common::cadence_at(&program, root)
            .args(["--silent", "--sample-roots-only"])
            .args(args.split(' '))
            .output()
            .unwrap()
    };
    assert_success(&run("--take jam.take.jsonl --render jam.wav"));
    assert_success(&run("--session-dir session --recover --check"));

    // Without either, there is nothing to check or write.
    for args in [
        "--check",
        "--render song.wav",
        "--take jam.take.jsonl --render other.wav --check",
        "--take jam.take.jsonl --render other.wav --output other.json",
    ] {
        let output = run(args);
        assert!(!output.status.success(), "{args}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("material-sketch"), "{args}: {said}");
    }
    assert!(!root.join("other.json").exists() && !root.join("song.wav").exists());
}

#[test]
fn unsupported_project_is_rejected_before_replacing_the_session() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("phrase.json");
    let incompatible = cadence_core::material::VERSION + 1;
    let bytes = serde_json::to_vec(&json!({"unrecognized": [], "version": incompatible})).unwrap();
    fs::write(&path, &bytes).unwrap();
    let reason = Project::validate_version(incompatible)
        .unwrap_err()
        .to_string();
    let check = example_command(dir.path())
        .arg("--project")
        .arg(&path)
        .arg("--check")
        .output()
        .unwrap();
    assert!(!check.status.success());
    assert!(String::from_utf8_lossy(&check.stderr).contains(&reason));

    let script = dir.path().join("session.jsonl");
    write_script(
        &script,
        &[
            json!({"action":{"op":"set_tempo","bpm":123.0}}),
            json!({"action":{"op":"get_state"}}),
            json!({"action":{"op":"load","path":path}}),
            json!({"action":{"op":"get_state"}}),
        ],
    );
    let output = example_command(dir.path())
        .arg("--script")
        .arg(&script)
        .output()
        .unwrap();
    let rows = responses(&output);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["ok"], true);
    assert_eq!(rows[1]["dirty"], true);
    assert_eq!(rows[2]["ok"], false);
    assert!(
        rows[2]["error"].as_str().unwrap().contains(&reason),
        "{}",
        rows[2]
    );
    assert_eq!(rows[3]["ok"], true);
    for key in ["project", "revision", "dirty"] {
        assert_eq!(rows[1][key], rows[3][key], "{key}");
    }
    assert_eq!(fs::read(path).unwrap(), bytes);
}

/// A saved song whose session folder holds what interrupted sessions left behind.
struct InterruptedSong {
    dir: tempfile::TempDir,
    song: std::path::PathBuf,
    session: SessionDir,
}

impl InterruptedSong {
    /// Each tempo is the unsaved work of one interrupted session, oldest first.
    fn with_tempos(tempos: &[f64]) -> Self {
        let dir = tempdir().unwrap();
        let song = dir.path().join("song.json");
        save(&Project::demo(), &song);
        let session = SessionDir::at(dir.path().join("session"));
        for &bpm in tempos {
            let mut project = Project::demo();
            project.bpm = cadence_core::domain::Bpm::new(bpm).unwrap();
            SessionRecovery::open(session.acquire_lock().unwrap())
                .unwrap()
                .start(&project, &LiveFlags::default())
                .unwrap();
        }
        Self { dir, song, session }
    }

    /// Leave a snapshot written by a build with a later project version.
    fn add_unreadable(&self) -> std::path::PathBuf {
        let path = self.session.next_recovery_path().unwrap();
        fs::create_dir_all(self.session.root()).unwrap();
        fs::write(&path, r#"{"version":9999}"#).unwrap();
        path
    }

    fn run(&self, extra: &[&str], actions: &[Value]) -> Output {
        let mut args = vec!["--project", "song.json", "--session-dir", "session"];
        args.extend(extra);
        let input = actions
            .iter()
            .chain([&json!({"op":"get_state"})])
            .flat_map(|action| format!("{}\n", json!({"action":action})).into_bytes())
            .collect();
        stdio_with(self.dir.path(), &args, input)
    }

    /// The state after `actions`, or the state at launch without any.
    fn launch(&self, extra: &[&str], actions: &[Value]) -> Value {
        let output = self.run(extra, actions);
        assert_success(&output);
        responses(&output).pop().unwrap()
    }
}

fn status(state: &Value) -> &str {
    state["status"].as_str().unwrap()
}

#[test]
fn recovery_notice_holds_until_recovered_work_is_saved() {
    let work = InterruptedSong::with_tempos(&[151.0]);

    let state = work.launch(&[], &[]);
    assert!(status(&state).contains("--recover"), "{}", status(&state));
    assert_eq!(state["dirty"], false);

    let state = work.launch(&["--recover"], &[]);
    assert_eq!(state["project"]["bpm"], 151.0);
    assert_eq!(state["dirty"], true);
    assert!(status(&work.launch(&[], &[])).contains("--recover"));

    let state = work.launch(&["--recover"], &[json!({"op":"undo"})]);
    assert_eq!(state["dirty"], false);
    assert!(status(&work.launch(&[], &[])).contains("--recover"));

    work.launch(&["--recover"], &[json!({"op":"save","path":work.song})]);
    assert_eq!(load_project(&work.song).unwrap().bpm.as_f64(), 151.0);
    let state = work.launch(&[], &[]);
    assert!(!status(&state).contains("--recover"), "{}", status(&state));
}

#[test]
fn a_script_that_saves_recovered_work_ends_its_notice() {
    let work = InterruptedSong::with_tempos(&[151.0]);
    let script = work.dir.path().join("save.jsonl");
    let save = json!({"action":{"op":"save","path":work.song}});
    write_script(&script, &[save]);
    let output = example_command(work.dir.path())
        .args(["--project", "song.json", "--session-dir", "session"])
        .args(["--recover", "--script", "save.jsonl"])
        .output();
    assert_success(&output.unwrap());
    assert_eq!(load_project(&work.song).unwrap().bpm.as_f64(), 151.0);
    let state = work.launch(&[], &[]);
    assert!(!status(&state).contains("--recover"), "{}", status(&state));
}

#[test]
fn recovered_status_tells_what_each_way_of_keeping_the_work_does() {
    let work = InterruptedSong::with_tempos(&[151.0]);
    let saved = fs::read(&work.song).unwrap();
    let state = work.launch(&["--recover"], &[]);
    for promise in [
        "Save replaces the saved song",
        "Save As keeps both",
        "Undo reverts",
    ] {
        assert!(status(&state).contains(promise), "{}", status(&state));
    }

    // Something else that went wrong at launch comes first, but doesn't take its place.
    let settings = work.dir.path().join("settings.json");
    fs::write(&settings, r#"{"midi_profile":"studio_keys"}"#).unwrap();
    let mut command = cadence(work.dir.path());
    command
        .env("CADENCE_CONFIG_PATH", settings)
        .args(["--stdio", "--silent", "--recover"])
        .args(["--project", "song.json", "--session-dir", "session"]);
    let ask = format!("{}\n", json!({"action":{"op":"get_state"}}));
    let output = feed(&mut command, ask.into_bytes());
    assert_success(&output);
    let state = responses(&output).pop().unwrap();
    for said in ["studio_keys", "Save replaces the saved song"] {
        assert!(status(&state).contains(said), "{}", status(&state));
    }

    let beside = work.dir.path().join("recovered.json");
    let state = work.launch(&["--recover"], &[json!({"op":"save","path":beside})]);
    assert_eq!(state["dirty"], false);
    assert_eq!(load_project(&beside).unwrap().bpm.as_f64(), 151.0);
    assert_eq!(fs::read(&work.song).unwrap(), saved);
}

#[test]
fn recovery_brings_back_the_newest_snapshot_it_can_read_and_names_the_one_it_skips() {
    let work = InterruptedSong::with_tempos(&[163.0, 151.0]);
    let skipped = work.add_unreadable();
    let bytes = fs::read(&skipped).unwrap();
    let name = skipped.file_name().unwrap().to_str().unwrap();

    let state = work.launch(&[], &[]);
    assert!(status(&state).contains("--recover"), "{}", status(&state));
    assert!(status(&state).contains("3 crash-recovery snapshots found"));
    assert!(status(&state).contains(name), "{}", status(&state));

    let output = work.run(&["--recover"], &[]);
    assert_success(&output);
    let state = responses(&output).pop().unwrap();
    assert_eq!(state["project"]["bpm"], 151.0);
    assert!(status(&state).contains(name), "{}", status(&state));
    assert!(status(&state).contains("1 earlier snapshot remains"));
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(log.contains("Unsupported project version 9999"), "{log}");
    assert_eq!(fs::read(&skipped).unwrap(), bytes);
}

#[test]
fn recovery_counts_the_interrupted_sessions_still_waiting() {
    let work = InterruptedSong::with_tempos(&[163.0, 151.0, 157.0]);
    let state = work.launch(&[], &[]);
    assert!(status(&state).contains("3 crash-recovery snapshots found"));

    for (bpm, remaining) in [
        (157.0, Some("2 earlier snapshots remain")),
        (151.0, Some("1 earlier snapshot remains")),
        (163.0, None),
    ] {
        let state = work.launch(&["--recover"], &[]);
        assert_eq!(state["project"]["bpm"], bpm);
        let told = status(&state).split(" · ").find(|s| s.contains("earlier"));
        assert_eq!(told, remaining, "{}", status(&state));
        let kept = work.dir.path().join(format!("kept-{bpm}.json"));
        work.launch(&["--recover"], &[json!({"op":"save","path":kept})]);
        assert_eq!(load_project(&kept).unwrap().bpm.as_f64(), bpm);
    }
}

#[test]
fn unreadable_snapshots_are_reported_instead_of_promised() {
    let work = InterruptedSong::with_tempos(&[]);
    work.add_unreadable();
    let newest = work.add_unreadable();
    let shown = newest.strip_prefix(work.dir.path()).unwrap();
    let names_the_newest = |text: &str| {
        assert!(text.contains(shown.to_str().unwrap()), "{text}");
        assert!(text.contains("Unsupported project version 9999"), "{text}");
    };

    let state = work.launch(&[], &[]);
    names_the_newest(status(&state));
    assert!(!status(&state).contains("--recover"), "{}", status(&state));

    let output = work.run(&["--recover"], &[]);
    assert!(!output.status.success());
    names_the_newest(&String::from_utf8_lossy(&output.stderr));
    assert!(newest.is_file());
}

#[test]
fn script_conflicts_and_invalid_edits_preserve_the_last_valid_revision() {
    let directory = tempdir().unwrap();
    let script = directory.path().join("requests.jsonl");
    let saved = directory.path().join("recovered.json");
    write_script(
        &script,
        &[
            json!({"id":"tempo","expected_revision":0,"action":{"op":"edit","edit":{"op":"set_tempo","bpm":128.0}}}),
            json!({"id":"stale","expected_revision":0,"action":{"op":"edit","edit":{"op":"set_tempo","bpm":100.0}}}),
            json!({"id":"invalid","expected_revision":1,"action":{"op":"edit","edit":{"op":"set_bars","bars":0}}}),
            json!({"id":"state","expected_revision":1,"action":{"op":"get_state"}}),
            json!({"id":"save","expected_revision":1,"action":{"op":"save","path":saved}}),
        ],
    );
    let output = cadence(directory.path())
        .arg("--script")
        .arg(&script)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let lines = responses(&output);
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0]["revision"], 1);
    assert_eq!(lines[1]["id"], "stale");
    assert_eq!(lines[1]["ok"], false);
    assert!(lines[1]["error"]
        .as_str()
        .unwrap()
        .contains("Revision conflict"));
    assert_eq!(lines[2]["id"], "invalid");
    assert_eq!(lines[2]["ok"], false);
    assert_eq!(lines[2]["revision"], 1);
    assert_eq!(lines[3]["ok"], true);
    assert_eq!(lines[3]["revision"], 1);
    assert_eq!(lines[3]["active_bpm"], 128.0);
    assert_eq!(lines[4]["ok"], true);

    let mut expected = Project::demo();
    expected.bpm = cadence_core::domain::Bpm::new(128.0).unwrap();
    let mut saved_expected = Project::demo();
    saved_expected.bpm = cadence_core::domain::Bpm::new(128.0).unwrap();
    assert_eq!(load_project(&saved).unwrap(), saved_expected);
    assert_eq!(
        cadence_formats::project::parse_document_json(
            &serde_json::to_vec(&lines[3]["project"]).unwrap()
        )
        .unwrap()
        .0,
        expected
    );
}

#[test]
fn script_save_load_and_output_round_trip_the_edited_score() {
    let directory = tempdir().unwrap();
    let original = directory.path().join("demo.json");
    let checkpoint = directory.path().join("checkpoint.json");
    let final_score = directory.path().join("final.json");
    let script = directory.path().join("requests.jsonl");
    save(&Project::demo(), &original);
    write_script(
        &script,
        &[
            json!({"action":{"op":"edit","edit":{"op":"set_tempo","bpm":132.0}}}),
            json!({"action":{"op":"edit","edit":{"op":"rename_project","title":"Retained relationships"}}}),
            json!({"action":{"op":"save","path":checkpoint}}),
            json!({"action":{"op":"edit","edit":{"op":"set_tempo","bpm":99.0}}}),
            json!({"action":{"op":"load","path":checkpoint}}),
            json!({"expected_revision":3,"keys":["y"]}),
            json!({"expected_revision":4,"action":{"op":"get_state"}}),
        ],
    );
    let output = cadence(directory.path())
        .arg("--project")
        .arg(&original)
        .arg("--script")
        .arg(&script)
        .arg("--output")
        .arg(&final_score)
        .output()
        .unwrap();
    assert_success(&output);
    let lines = responses(&output);
    assert_eq!(lines.len(), 7);
    assert!(lines.iter().all(|line| line["ok"] == true));
    assert_eq!(lines[4]["mode"], "CONFIRM");
    assert_eq!(lines[4]["revision"], 3);
    assert_eq!(lines[4]["bpm"], 99.0);
    assert_eq!(lines[6]["revision"], 4);
    let mut expected = Project::demo();
    expected.bpm = cadence_core::domain::Bpm::new(132.0).unwrap();
    expected.title = cadence_core::domain::SongName::parse("Retained relationships").unwrap();
    assert_eq!(load_project(&checkpoint).unwrap(), expected);
    assert_eq!(load_project(&final_score).unwrap(), expected);
    assert_eq!(load_project(&original).unwrap(), Project::demo());
}

#[test]
fn pending_load_cannot_save_the_current_song_over_the_destination() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("source.json");
    let destination = dir.path().join("destination.json");
    let script = dir.path().join("session.jsonl");
    save(&Project::demo(), &source);
    save(&Project::empty(), &destination);
    let bytes =
        || cadence_core::store::read_bounded(&destination, cadence_app::MAX_PROJECT_BYTES).unwrap();
    let before = bytes();
    for mode in ["--script", "--key-script"] {
        for edit_first in [false, true] {
            let mut requests = vec![
                json!({"action":{"op":"set_tempo","bpm":131.0}}),
                json!({"action":{"op":"load","path":destination}}),
            ];
            if edit_first {
                requests.push(json!({"action":{"op":"set_tempo","bpm":142.0}}));
            }
            requests.push(json!({"action":{"op":"save","path":destination}}));
            requests.push(json!({"action":{"op":"get_state"}}));
            write_script(&script, &requests);
            let output = example_command(dir.path())
                .arg("--project")
                .arg(&source)
                .arg(mode)
                .arg(&script)
                .output()
                .unwrap();
            assert!(!output.status.success());
            assert_eq!(bytes(), before);
            if mode == "--script" {
                let rows = responses(&output);
                assert_eq!(rows[1]["mode"], "CONFIRM");
                for row in &rows[2..rows.len() - 1] {
                    assert_eq!(row["ok"], false);
                    assert!(row["error"]
                        .as_str()
                        .unwrap()
                        .contains("pending project replacement"));
                }
                let state = rows.last().unwrap();
                assert_eq!(state["ok"], true);
                assert_eq!(state["bpm"], 131.0);
                assert_eq!(state["revision"], 1);
            } else {
                assert!(
                    String::from_utf8_lossy(&output.stderr).contains("pending project replacement")
                );
            }
        }
    }
}

#[test]
fn batch_output_waits_for_the_project_choice() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    let target = dir.path().join("result.json");
    let tempo = json!({"action":{"op":"set_tempo","bpm":129.0}});
    let new = json!({"action":{"op":"new","title":"Next"}});
    let run = |mode| {
        example_command(dir.path())
            .arg(mode)
            .arg(&path)
            .arg("--output")
            .arg(&target)
            .output()
            .unwrap()
    };
    for mode in ["--script", "--key-script"] {
        write_script(&path, &[tempo.clone(), new.clone()]);
        let pending = run(mode);
        assert!(!pending.status.success());
        assert!(String::from_utf8_lossy(&pending.stderr).contains("awaits confirmation"));
        assert!(!target.exists());
    }
    write_script(
        &path,
        &[
            new.clone(),
            tempo.clone(),
            new.clone(),
            json!({"keys":["Enter"]}),
        ],
    );
    let save_as = run("--key-script");
    assert!(!save_as.status.success());
    assert!(String::from_utf8_lossy(&save_as.stderr).contains("awaits confirmation"));
    assert!(!target.exists());
    write_script(&path, &[tempo, new, json!({"keys":["y"]})]);
    assert_success(&run("--key-script"));
    assert_eq!(load_project(&target).unwrap().title.as_str(), "Next");
}

#[test]
fn a_script_that_ends_on_a_question_has_not_done_its_work() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    let taken = dir.path().join("taken.json");
    fs::write(&taken, "somebody else's song").unwrap();
    let mut steps =
        vec![json!({"keys":["Ctrl+Shift+s","Down","e","Ctrl+u",{"text":taken},"Enter","Enter"]})];
    for mode in ["--script", "--key-script"] {
        write_script(&path, &steps);
        let run = example_command(dir.path())
            .arg(mode)
            .arg(&path)
            .output()
            .unwrap();
        assert!(!run.status.success(), "{mode}");
        assert!(String::from_utf8_lossy(&run.stderr).contains("question unanswered"));
        assert_eq!(fs::read(&taken).unwrap(), b"somebody else's song");
    }
    steps.push(json!({"keys":["y"]}));
    write_script(&path, &steps);
    let run = example_command(dir.path())
        .arg("--key-script")
        .arg(&path)
        .output()
        .unwrap();
    assert_success(&run);
    load_project(&taken).unwrap();
}

#[test]
fn stdio_play_and_pause_report_live_transport_without_changing_the_score() {
    use std::{
        io::{BufRead, BufReader},
        sync::mpsc,
        time::{Duration, Instant},
    };
    struct EngineProcess(std::process::Child);
    impl Drop for EngineProcess {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let directory = tempdir().unwrap();
    let mut child = EngineProcess(
        cadence(directory.path())
            .args(["--stdio", "--silent"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut input = child.0.stdin.take().unwrap();
    let output = child.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            let response: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if tx.send(response).is_err() {
                break;
            }
        }
    });
    let mut request = |action: Value| {
        serde_json::to_writer(&mut input, &json!({"id":"transport-check","action":action}))
            .unwrap();
        writeln!(input).unwrap();
        input.flush().unwrap();
        let response = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("engine response deadline");
        assert_eq!(response["id"], "transport-check");
        assert_eq!(response["ok"], true);
        assert_eq!(response["revision"], 0);
        assert_eq!(
            cadence_formats::project::parse_document_json(
                &serde_json::to_vec(&response["project"]).unwrap()
            )
            .unwrap()
            .0,
            Project::demo()
        );
        response
    };
    for playing in [true, false] {
        let accepted = request(json!({"op":"play","playing":playing}));
        assert!(accepted.get("audio_error").is_none());
        // Transport is ordered at the audio boundary. Acceptance may precede
        // observation; wait for the actual snapshot rather than assuming an
        // immediate write to the engine's playing flag.
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let response = request(json!({"op":"get_state"}));
            if response["transport"]["playing"] == playing
                && response["transport"]["pending"] == false
            {
                assert!(response["transport"]["absolute_step"].is_u64());
                assert_eq!(
                    response["transport"]["active_bpm"],
                    Project::demo().bpm.as_f64()
                );
                break;
            }
            assert!(
                Instant::now() < deadline,
                "transport adoption deadline: {response}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            request(json!({"op":"get_state"}))["transport"]["playing"],
            playing
        );
    }
    drop(input);
    assert!(child.0.wait().unwrap().success());
    reader.join().unwrap();
}

#[test]
fn stdio_recovers_after_oversized_and_invalid_lines_and_accepts_eof() {
    let directory = tempdir().unwrap();
    let mut input =
        serde_json::to_vec(&json!({"id":"at-limit","action":{"op":"get_state"}})).unwrap();
    input.resize(65_536, b' ');
    input.push(b'\n');
    input.extend(std::iter::repeat_n(b' ', 2 * 1024 * 1024));
    input.extend_from_slice(b"\n\xff\n \t\r\n");
    input.extend_from_slice(
        &serde_json::to_vec(&json!({"id":"after","action":{"op":"get_state"}})).unwrap(),
    );
    let output = stdio(directory.path(), input);
    assert_eq!(output.status.code(), Some(1));
    let lines = responses(&output);
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["id"], "at-limit");
    assert_eq!(lines[0]["ok"], true);
    assert_eq!(lines[1]["ok"], false);
    assert_eq!(lines[1]["error"], "JSONL request exceeds 64 KiB");
    assert_eq!(lines[2]["ok"], false);
    assert_eq!(lines[3]["id"], "after");
    assert_eq!(lines[3]["ok"], true);
    assert_eq!(lines[3]["revision"], 0);
    assert_eq!(lines[3]["transport"]["playing"], false);

    // A final oversized line must still report its error without an LF terminator.
    let output = stdio(directory.path(), vec![b' '; 65_537]);
    assert_eq!(output.status.code(), Some(1));
    let lines = responses(&output);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["error"], "JSONL request exceeds 64 KiB");
}

#[test]
fn launching_without_a_song_opens_material_sketch() {
    let directory = tempdir().unwrap();
    let output = cadence(directory.path()).arg("--check").output().unwrap();
    assert_success(&output);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["title"], "Material Sketch");
    assert_eq!(report["ready"], true);
}

#[test]
fn conflicting_modes_are_rejected_before_any_file_is_written() {
    let directory = tempdir().unwrap();
    let output = cadence(directory.path())
        .args(["--stdio", "--output", "ignored.json", "--check"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot be used with"));
    assert!(!directory.path().join("ignored.json").exists());
}

#[test]
fn key_scripts_build_real_material_and_reject_failed_expectations() {
    let directory = tempdir().unwrap();
    let script = directory.path().join("keys.jsonl");
    let score = directory.path().join("score.json");
    write_script(
        &script,
        &[
            json!({
                "label": "Create a five-step motif with Phrase Bloom",
                "keys": ["Ctrl+n", {"text": "nMotif"}, "Enter", "5", "Enter", "c", "1", "a", "r", "d", "r", "w", "Esc"],
                "expect": {"nodes": 1, "voice_racks": 0, "/nodes/0/body/events/4/degree": 8}
            }),
            json!({
                "label": "Add independent 64-step harmony and retained Follow transform",
                "actions": [
                    {
                        "op": "create_node",
                        "name": "Harmony",
                        "body": {
                            "type": "values",
                            "unit": "degrees",
                            "period": 64,
                            "mode": "hold",
                            "points": [
                                {"step": 0, "value": 0.0},
                                {"step": 24, "value": -2.0},
                                {"step": 32, "value": 2.0},
                                {"step": 56, "value": -1.0}
                            ]
                        }
                    },
                    {
                        "op": "create_node",
                        "name": "Moving",
                        "body": {
                            "type": "apply",
                            "op": {"op": "follow"},
                            "main": 1,
                            "side": [2]
                        }
                    }
                ],
                "expect": {"nodes": 3}
            }),
            json!({
                "label": "Create a synth Voice Rack, lane, and placement on the song",
                "actions": [
                    {"op": "create_rack", "name": "Lead", "role": "voice", "sound": {"preset": "reese"}},
                    {"op": "create_lane", "name": "Sequence", "rack": 4},
                    {"op": "place_node", "lane": 5, "node": 3, "start_step": 0, "length_steps": 64, "phase": "song"}
                ],
                "expect": {"racks": 1, "voice_racks": 1, "lanes": 1, "placements": 1, "ready": true}
            }),
        ],
    );
    let output = example_command(directory.path())
        .arg("--empty")
        .arg("--key-script")
        .arg(&script)
        .arg("--output")
        .arg(&score)
        .output()
        .unwrap();
    assert_success(&output);
    let project = load_project(&score).unwrap();
    assert_eq!(project.node_period(project.nodes[2].id).unwrap(), 320);
    assert_eq!(project.voice_rack_count(), 1);
    assert_eq!(project.racks.len(), 1);
    assert_eq!(project.lanes.len(), 1);
    assert_eq!(
        project.compile().unwrap().bars() * 16,
        project.bars.get() * 16
    );
    write_script(
        &script,
        &[json!({
            "keys": ["Ctrl+n", {"text": "nA"}, "Enter", "1", "Enter"],
            "expect": {"nodes": 99}
        })],
    );
    let output = example_command(directory.path())
        .arg("--empty")
        .arg("--key-script")
        .arg(&script)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("expected nodes=99"));
}

#[test]
fn unknown_actions_and_fields_do_not_mutate_state() {
    let directory = tempdir().unwrap();
    let script = directory.path().join("invalid.jsonl");
    write_script(
        &script,
        &[
            json!({"action":{"op":"unknown_operation","track":0}}),
            json!({"action":{"op":"create_lane","name":"Nope","unexpected":true}}),
            json!({"action":{"op":"get_state"}}),
        ],
    );
    let output = cadence(directory.path())
        .arg("--empty")
        .arg("--script")
        .arg(&script)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let lines = responses(&output);
    assert_eq!(lines[0]["ok"], false);
    assert_eq!(lines[1]["ok"], false);
    assert_eq!(lines[2]["revision"], 0);
    assert_eq!(lines[2]["project"]["lanes"], json!([]));
}

#[test]
fn shipped_material_sessions_render_audible_notes_and_keep_the_selected_sample() {
    let directory = tempdir().unwrap();
    let root = directory.path();
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/material-lab");
    let catalog = root.join("catalog");
    common::write_sine_wav(
        &catalog.join("reese-bass.wav"),
        1,
        24_000,
        4_800,
        110.0,
        0.7,
    );
    common::write_decay_wav(&catalog.join("brass-pad.wav"), 1, 24_000, 4_800, 330.0, 0.6);

    for name in ["authoring", "sounds"] {
        let output = root.join(format!("{name}.json"));
        let wav = root.join(format!("{name}.wav"));
        let result = example_command(root)
            .args(["--empty", "--sample-dir"])
            .arg(&catalog)
            .arg("--key-script")
            .arg(scripts.join(format!("{name}.keys.jsonl")))
            .arg("--output")
            .arg(&output)
            .output()
            .unwrap();
        assert_success(&result);
        let project = load_project(&output).unwrap();
        assert_eq!(project.voice_rack_count(), 1);
        assert_eq!(project.lanes.len(), 1);
        assert_eq!(project.lanes[0].placements.len(), 1);
        if name == "sounds" {
            let voice = project.voice_racks().next().unwrap().voice_patch().unwrap();
            let (_, _, _, sampler) = voice.sampler_modules().next().unwrap();
            let sample = Path::new(sampler.path.as_ref().unwrap());
            assert!(
                sample.ends_with("reese-bass.wav"),
                "unexpected sample {sample:?}"
            );
        } else {
            let NodeBody::Values { points, .. } = &project.nodes[3].body else {
                panic!("Sweep must be a control curve")
            };
            assert_eq!((points[0].value, points[1].value), (0.3, 0.8));
        }

        let reopened = example_command(root)
            .arg("--project")
            .arg(&output)
            .arg("--sample-dir")
            .arg(&catalog)
            .args(["--check", "--render"])
            .arg(wav.as_path())
            .args(["--bars", "1", "--sample-rate", "24000"])
            .output()
            .unwrap();
        assert_success(&reopened);
        let summary = &responses(&reopened)[0];
        assert_eq!(summary["valid"], true);
        assert_eq!(summary["ready"], true);
        assert_eq!(summary["nodes"], project.nodes.len());
        assert_eq!(summary["racks"], 1);
        assert_eq!(summary["voice_racks"], 1);
        assert_eq!(summary["lanes"], 1);
        assert!(summary.get("patterns").is_none());
        assert!(summary.get("parts").is_none());
        let mut reader = hound::WavReader::open(wav).unwrap();
        assert!(
            reader.samples::<i32>().any(|sample| sample.unwrap() != 0),
            "{name} rendered silence"
        );
    }
}

#[test]
fn shipped_agent_session_routes_the_derived_phrase_to_a_reverb_return() {
    use cadence_core::mixer::EffectKindTag;
    let directory = tempdir().unwrap();
    let root = directory.path();
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agent-session");
    let session = root.join("lead.json");
    let mix = root.join("mix.json");
    for (name, destination) in [("session", &session), ("mixer", &mix)] {
        let mut command = example_command(root);
        if name == "session" {
            command.arg("--empty");
        } else {
            command.arg("--project").arg(&session);
        }
        let output = command
            .arg("--script")
            .arg(scripts.join(format!("{name}.jsonl")))
            .arg("--output")
            .arg(destination)
            .arg("--check")
            .output()
            .unwrap();
        assert_success(&output);
        assert_eq!(responses(&output).last().unwrap()["ready"], true);
    }
    let project = load_project(&mix).unwrap();
    let lane = &project.lanes[0];
    let node = project.node(lane.placements[0].node).unwrap();
    assert!(matches!(
        &node.body,
        NodeBody::Apply {
            op: TransformOp::Follow,
            ..
        }
    ));
    let send = &project.rack(lane.rack).unwrap().out.sends[0];
    assert_eq!(send.amount, 0.2);
    let room = project.rack(send.target).unwrap();
    assert!(room.role().is_return());
    assert_eq!(room.chain[0].kind.tag(), EffectKindTag::Reverb);
}

#[test]
fn empty_project_resolves_relative_samples_at_its_save_origin() {
    let directory = tempdir().unwrap();
    let samples = directory.path().join("samples");
    common::write_decay_wav(&samples.join("local.wav"), 1, 24_000, 1_200, 880.0, 0.7);
    let script = directory.path().join("relative.jsonl");
    write_script(
        &script,
        &[json!({
            "action": {
                "op": "create_rack",
                "name": "Hat",
                "role": "voice",
                "sound": {"sampler": {"path": "./samples/local.wav"}}
            },
            "expect": {"ready": true}
        })],
    );
    let result = cadence(directory.path())
        .args(["--empty", "--sample-roots-only", "--key-script"])
        .arg(&script)
        .arg("--check")
        .output()
        .unwrap();
    assert_success(&result);
    assert_eq!(responses(&result).last().unwrap()["ready"], true);
}

#[test]
fn shipped_score_navigation_and_undo_restore_both_song_and_live_flags() {
    let temp = tempdir().unwrap();
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/material-lab");
    let source = temp.path().join("project.json");
    fs::copy(scripts.join("project.json"), &source).unwrap();
    let original = load_document(&source).unwrap();
    for name in ["performance", "deck", "transport"] {
        let output = temp.path().join(format!("{name}.json"));
        let replay = example_command(temp.path())
            .arg("--project")
            .arg(&source)
            .arg("--key-script")
            .arg(scripts.join(format!("{name}.keys.jsonl")))
            .arg("--output")
            .arg(&output)
            .arg("--check")
            .output()
            .unwrap();
        assert_success(&replay);
        assert_eq!(responses(&replay).last().unwrap()["ready"], true);
        assert_eq!(
            load_document(&output).unwrap(),
            original,
            "{name} changed the song or live flags"
        );
    }
}

#[test]
fn shipped_fivefold_performance_replays_the_same_musical_changes_on_the_same_steps() {
    let temp = tempdir().unwrap();
    let example = Path::new("examples/fivefold-live");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(example);
    let destination = temp.path().join(example);
    fs::create_dir_all(destination.join("samples")).unwrap();
    fs::create_dir_all(destination.join("takes")).unwrap();
    for asset in ["project.json", "samples/clap.wav"] {
        fs::copy(source.join(asset), destination.join(asset)).unwrap();
    }
    let setup = destination.join("setup.json");
    for (name, project) in [
        ("setup", destination.join("project.json")),
        ("perform", setup.clone()),
    ] {
        let mut command = example_command(temp.path());
        if name == "setup" {
            command.arg("--output").arg(&setup);
        }
        let replay = command
            .arg("--project")
            .arg(project)
            .arg("--key-script")
            .arg(source.join(format!("{name}.keys.jsonl")))
            .arg("--check")
            .output()
            .unwrap();
        assert_success(&replay);
        assert_eq!(responses(&replay).last().unwrap()["ready"], true);
    }
    assert_eq!(
        load_document(&setup).unwrap(),
        load_document(&source.join("project.json")).unwrap()
    );
    check_performance(&source, &destination, "set.take.jsonl");
}

#[test]
fn meridian_launch_and_release_match_the_arrangement_space_score() {
    let temp = tempdir().unwrap();
    let example = Path::new("examples/meridian");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(example);
    let destination = temp.path().join(example);
    fs::create_dir_all(destination.join("takes")).unwrap();
    let output = example_command(temp.path())
        .arg("--project")
        .arg(source.join("project.json"))
        .arg("--key-script")
        .arg(source.join("perform.keys.jsonl"))
        .arg("--check")
        .output()
        .unwrap();
    assert_success(&output);
    check_performance(&source, &destination, "lead.take.jsonl");
    let take = load_take(&source.join("takes/lead.take.jsonl")).unwrap();
    let review = take.review().unwrap();
    assert_eq!(review.selection(11, 13).unwrap(), 160..208);
    assert_eq!(review.selection(14, 14).unwrap(), 208..224);
    let project = &take.header.project;
    let lane = |name| project.lanes.iter().find(|l| l.name == name).unwrap().id;
    let pickup = project.trace_step(lane("Lead"), 120, &[]).unwrap();
    assert_eq!(pickup.key_root_midi, 65);
    assert_eq!(project.tempo_at(120, &[]), 124.0);
    assert_eq!(project.tempo_at(128, &[]), 128.0);
    let hats = project.trace_step(lane("Hats"), 208, &[]).unwrap();
    assert!(matches!(
        hats.resolution,
        cadence_core::material::StepResolution::ExplicitSilence { .. }
    ));
}

fn check_performance(source: &Path, destination: &Path, journal: &str) {
    let read = |dir: &Path| load_take(&dir.join("takes").join(journal)).unwrap();
    let actual = read(destination);
    let expected = read(source);
    assert_eq!(
        expected.header.project.as_ref(),
        &load_project(&source.join("project.json")).unwrap()
    );
    assert_same_performance(&actual, &expected);
}

// Compare the musical state and when changes landed. Descriptive labels and
// storage locations are independent of what played.
fn assert_same_performance(actual: &Take, expected: &Take) {
    assert_eq!(actual.header.active, expected.header.active);
    assert_eq!(actual.header.segment, expected.header.segment);
    assert_eq!(actual.header.project, expected.header.project);
    assert_eq!(actual.header.flags, expected.header.flags);
    assert_eq!(
        (actual.header.start_step, actual.end_step),
        (expected.header.start_step, expected.end_step)
    );
    assert_eq!(actual.events.len(), expected.events.len());
    for (actual, expected) in actual.events.iter().zip(&expected.events) {
        assert_eq!((actual.at, &actual.change), (expected.at, &expected.change));
    }
}

#[test]
fn independent_timed_sessions_preserve_the_active_launch_and_render_identically() {
    fn perform() -> ((Project, LiveFlags), Take) {
        let dir = tempdir().unwrap();
        let input = dir.path().join("input.json");
        let output = dir.path().join("authored.json");
        let script = dir.path().join("perform.keys.jsonl");
        save_document(
            &Destination::unused(&input),
            &Project::demo(),
            &LiveFlags::default(),
        )
        .unwrap();
        write_script(
            &script,
            &[
                json!({"actions":[
                    {"op":"edit","edit":{"op":"set_tempo","bpm":120.0}},
                    {"op":"play","playing":true}
                ],"advance":"3 steps"}),
                json!({"action":{
                    "op":"launch","lane":1,
                    "entry":{"node":1,"phase":"restart","offset_steps":1},
                    "at":{"at":"now"}
                },"advance":"4 steps"}),
                json!({"action":{"op":"set_take_armed","armed":true},"advance":"3 steps"}),
                json!({"action":{"op":"release","lane":1,"at":{"at":"bar"}},"advance":"16 steps"}),
                json!({"actions":[
                    {"op":"set_take_armed","armed":false},
                    {"op":"stop"},
                    {"op":"save_take","path":"lead.take.jsonl"}
                ]}),
            ],
        );
        let run = example_command(dir.path())
            .arg("--project")
            .arg(input)
            .arg("--key-script")
            .arg(script)
            .arg("--output")
            .arg(&output)
            .arg("--check")
            .output()
            .unwrap();
        assert_success(&run);
        let authored = load_document(&output).unwrap();
        let take = load_take(&dir.path().join("lead.take.jsonl")).unwrap();
        (authored, take)
    }

    fn render(take: &Take) -> (RenderReport, Vec<[i16; 2]>) {
        let scores = take.compile(0).unwrap();
        let schedule: Vec<_> = scores.iter().map(|(at, score)| (*at, score)).collect();
        let (start, steps) = take.render_step_span(0).unwrap();
        render_schedule_pcm(&schedule, start, steps, Vec::new(), 24_000).unwrap()
    }

    let (authored, mut first) = perform();
    let (rebuilt, second) = perform();
    assert_eq!(authored, rebuilt);
    assert_eq!(
        authored.0.bpm,
        cadence_core::domain::Bpm::new(120.0).unwrap()
    );
    assert_same_performance(&first, &second);
    assert_eq!((first.header.start_step, first.end_step), (7, 26));
    assert_eq!(
        first.header.active,
        [Override {
            lane: 1,
            anchor: 3,
            entry: Launchable {
                node: 1,
                phase: PhaseMode::Restart,
                offset_steps: 1
            },
        }]
    );
    assert_eq!(first.events.len(), 1);
    assert_eq!(first.events[0].at, 16);
    assert_eq!(first.events[0].change, TakeChange::Release { lane: 1 });
    let (report, pcm) = render(&first);
    let (second_report, second_pcm) = render(&second);
    assert_eq!(report, second_report);
    assert!(
        pcm == second_pcm,
        "replaying the same performance changed PCM"
    );
    first.header.active.clear();
    assert!(
        pcm != render(&first).1,
        "the initial launch must be audible"
    );
}

#[test]
fn stdio_idle_loop_lands_pending_launch_without_additional_stdin() {
    use std::io::{BufRead, BufReader};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    struct EngineGuard(std::process::Child);
    impl Drop for EngineGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let directory = tempdir().unwrap();
    // Use a fast tempo (300 BPM -> 1 bar = 800 ms) so a pending bar-quantized launch
    // lands rapidly while stdin is completely idle.
    let mut child = EngineGuard(
        cadence(directory.path())
            .args(["--stdio", "--silent"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut input = child.0.stdin.take().unwrap();
    let output = child.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            let response: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if tx.send(response).is_err() {
                break;
            }
        }
    });
    let mut send = |action: Value| -> Value {
        serde_json::to_writer(&mut input, &json!({"action": action})).unwrap();
        writeln!(input).unwrap();
        input.flush().unwrap();
        let response = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("stdio response");
        assert_eq!(response["ok"], true, "unexpected error: {response}");
        response
    };

    send(json!({"op":"edit","edit":{"op":"set_tempo","bpm":300.0}}));
    send(json!({"op":"play","playing":true}));
    // Wait until playback has started (next_step > 0) so a bar-quantized launch is pending.
    let start_deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let state = send(json!({"op":"get_state"}));
        if state["transport"]["playing"] == true
            && state["transport"]["next_step"].as_u64().unwrap_or(0) >= 2
        {
            break;
        }
        assert!(
            Instant::now() < start_deadline,
            "engine never started: {state}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let queued = send(json!({
        "op": "launch",
        "lane": 1,
        "entry": {"node": 1, "phase": "song", "offset_steps": 0}
    }));
    assert_eq!(
        queued["live"]["pending"].as_array().map(Vec::len),
        Some(1),
        "launch should be pending on the next bar: {queued}"
    );

    // Stay completely idle on stdin across the bar boundary at 300 BPM (remaining <=700 ms
    // from step >= 2 to step 16) so the stdio idle tick loop lands the launch by itself.
    std::thread::sleep(Duration::from_millis(850));

    let after = send(json!({"op":"get_state"}));
    assert_eq!(
        after["live"]["pending"].as_array().map(Vec::len),
        Some(0),
        "idle stdio loop must have landed the pending launch: {after}"
    );
    assert_eq!(
        after["live"]["active"].as_array().map(Vec::len),
        Some(1),
        "launched override must be active after idle wait: {after}"
    );

    drop(input);
    assert!(child.0.wait().unwrap().success());
    reader.join().unwrap();
}

#[cfg(feature = "rbs")]
#[test]
fn cli_imports_rebirth_rbs_checks_saves_and_renders_wav() {
    let dir = tempdir().unwrap();
    let rbs_path = dir.path().join("acid_fixture.rbs");
    let json_path = dir.path().join("acid_fixture.json");
    let wav_path = dir.path().join("acid_fixture.wav");

    let rbs = crate::common::minimal_rbs_bytes("CLI Acid Test", 136_000);
    fs::write(&rbs_path, &rbs).unwrap();

    let output = cadence(dir.path())
        .arg("--import")
        .arg(&rbs_path)
        .arg("--check")
        .arg("--output")
        .arg(&json_path)
        .arg("--render")
        .arg(&wav_path)
        .args(["--bars", "2", "--sample-rate", "24000"])
        .output()
        .unwrap();
    assert_success(&output);
    let summary: Value = serde_json::from_str(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(summary["valid"], true);
    assert_eq!(summary["ready"], true);
    assert_eq!(summary["bars"], 2);
    assert_eq!(summary["racks"], 7);
    assert_eq!(summary["voice_racks"], 4);
    assert!(summary["nodes"].as_u64().unwrap() > 0);
    assert!(summary["lanes"].as_u64().unwrap() > 0);
    assert!(summary.get("patterns").is_none());
    assert!(summary.get("parts").is_none());

    // Converted JSON must reopen cleanly and rendered WAV must be non-empty audio.
    let reopened = load_project(&json_path).unwrap();
    assert_eq!(reopened.voice_rack_count(), 4);
    let mut reader = hound::WavReader::open(&wav_path).unwrap();
    let peak = reader
        .samples::<i32>()
        .map(|s| s.unwrap().unsigned_abs())
        .max()
        .unwrap_or(0);
    assert!(
        peak > 256_000,
        "rendered RBS WAV must be clearly audible (peak={peak})"
    );
}

#[test]
fn cli_empty_honors_user_config_default_bpm_and_root_midi() {
    use cadence_core::{config::UserConfig, material::Project};

    let dir = tempdir().unwrap();
    let cfg_home = dir.path().join("xdg");
    let cfg_path = cfg_home.join("cadence").join("config.json");
    let custom_cfg = UserConfig {
        default_bpm: 118.0,
        default_root_midi: 65, // F4
        ..UserConfig::default()
    };
    cadence_formats::config::save_user_config_to(&cfg_path, &custom_cfg).unwrap();
    let empty_proj = Project::empty_with_config(&custom_cfg);
    assert_eq!(empty_proj.bpm.as_f64(), 118.0);
    assert_eq!(empty_proj.root_midi, 65);

    let out_json = dir.path().join("cli-empty.json");
    let output = cadence(dir.path())
        .env("XDG_CONFIG_HOME", &cfg_home)
        .args(["--empty", "--check", "--output"])
        .arg(&out_json)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "cadence --empty failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let loaded = load_project(&out_json).unwrap();
    assert_eq!(loaded.bpm.as_f64(), 118.0);
    assert_eq!(loaded.root_midi, 65);
}

#[test]
fn cli_renders_take_stems_and_atomic_render_report() {
    use cadence_core::mixer::LiveFlags;
    use cadence_core::take::TakeJournal;

    let dir = tempdir().unwrap();
    let project = Project::demo();
    let project_path = dir.path().join("song.json");
    save(&project, &project_path);

    // 1. `--render` + `--render-report` into a nested non-existent directory writes atomically.
    let wav_path = dir.path().join("exports/mix.wav");
    let report_path = dir.path().join("reports/nested/mix-report.json");
    let render_out = cadence(dir.path())
        .arg("--project")
        .arg(&project_path)
        .arg("--render")
        .arg(&wav_path)
        .arg("--render-report")
        .arg(&report_path)
        .args(["--bars", "1", "--sample-rate", "8000", "--check"])
        .output()
        .unwrap();
    assert_success(&render_out);
    let check_summary: Value = serde_json::from_slice(&render_out.stdout).unwrap();
    assert_eq!(check_summary["valid"], true);
    let mut mix_wav = hound::WavReader::open(&wav_path).unwrap();
    assert_eq!(mix_wav.spec().sample_rate, 8_000);
    assert_eq!(mix_wav.spec().channels, 2);
    assert_eq!(mix_wav.spec().bits_per_sample, 24);
    assert!(mix_wav.samples::<i32>().any(|s| s.unwrap() != 0));
    let report_raw = fs::read(&report_path).unwrap();
    assert!(
        report_raw.ends_with(b"\n"),
        "atomic render report should end with newline"
    );
    let report_json: Value = serde_json::from_slice(&report_raw).unwrap();
    assert_eq!(report_json["bars"], 1);
    assert_eq!(report_json["sample_rate"], 8_000);
    assert!(report_json["frames"].as_u64().unwrap() > 0);
    assert!(report_json["racks"].is_array());

    // 2. `--render --take` + `--render-report` renders a recorded take journal cleanly.
    let take_path = dir.path().join("live.take.jsonl");
    let seg = cadence_core::timeline::Segment::new(0, 0, None, project.end);
    let sink = cadence_formats::take::open_disk_journal_sink(take_path.clone()).unwrap();
    let mut journal = TakeJournal::open_with_sink(
        Some(take_path.clone()),
        Some(sink),
        &project,
        &LiveFlags::default(),
        &[],
        0,
        Some(seg),
    )
    .unwrap();
    journal.advance_to(16);
    journal.record_flags(16, LiveFlags::default(), "mark");
    journal.seal(32).unwrap().unwrap();

    let take_wav = dir.path().join("exports/take.wav");
    let take_report = dir.path().join("reports/take-report.json");
    let take_out = cadence(dir.path())
        .arg("--project")
        .arg(&project_path)
        .arg("--render")
        .arg(&take_wav)
        .arg("--take")
        .arg(&take_path)
        .args(["--take-tail-bars", "1", "--sample-rate", "8000"])
        .args(["--bit-depth", "16"])
        .arg("--render-report")
        .arg(&take_report)
        .output()
        .unwrap();
    assert_success(&take_out);
    assert!(take_wav.is_file());
    let take_report_json: Value = serde_json::from_slice(&fs::read(&take_report).unwrap()).unwrap();
    assert_eq!(take_report_json["bars"], 3);
    assert_eq!(take_report_json["sample_rate"], 8_000);
    let mut take_reader = hound::WavReader::open(&take_wav).unwrap();
    assert_eq!(take_reader.spec().bits_per_sample, 16);
    assert!(take_reader.samples::<i16>().any(|s| s.unwrap() != 0));

    // 3. `--stems` exports `00-Master.wav` plus isolated per-channel stereo WAV stems.
    let stems_dir = dir.path().join("stems-out");
    let stems_out = cadence(dir.path())
        .arg("--project")
        .arg(&project_path)
        .arg("--stems")
        .arg(&stems_dir)
        .args(["--bars", "1", "--sample-rate", "8000"])
        .args(["--bit-depth", "32"])
        .output()
        .unwrap();
    assert_success(&stems_out);
    let master_wav = stems_dir.join("00-Master.wav");
    assert!(master_wav.is_file());
    let wav_files: Vec<_> = fs::read_dir(&stems_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "wav"))
        .collect();
    assert!(
        wav_files.len() >= 2,
        "expected Master plus at least one Audio channel stem, got {wav_files:?}"
    );
    let mut master_reader = hound::WavReader::open(&master_wav).unwrap();
    assert_eq!(master_reader.spec().channels, 2);
    assert_eq!(master_reader.spec().sample_rate, 8_000);
    assert!(master_reader.samples::<f32>().any(|s| s.unwrap() != 0.0));
}

#[test]
fn cli_ctl_reports_clean_errors_for_missing_socket_and_conflicting_session_flags() {
    let dir = tempdir().unwrap();

    // Missing Unix socket path exits non-zero with a clean connection error.
    let missing_sock = dir.path().join("missing.sock");
    let missing = cadence(dir.path())
        .args(["ctl", "--sock"])
        .arg(&missing_sock)
        .args(["state", "--compact"])
        .output()
        .unwrap();
    assert!(!missing.status.success());
    let stderr = String::from_utf8_lossy(&missing.stderr);
    assert!(
        stderr.contains("Connecting to Cadence control socket")
            || stderr.contains("only supported on Unix"),
        "expected clean ctl socket error, got: {stderr}"
    );

    // Combining top-level session flags with `cadence ctl` is rejected cleanly.
    let conflict = cadence(dir.path())
        .args(["--empty", "ctl", "--sock"])
        .arg(&missing_sock)
        .args(["state", "--compact"])
        .output()
        .unwrap();
    assert!(!conflict.status.success());
    let conflict_stderr = String::from_utf8_lossy(&conflict.stderr);
    assert!(
        conflict_stderr.contains("Top-level session flags cannot be combined"),
        "expected conflict error, got: {conflict_stderr}"
    );
}

#[test]
fn cli_preserves_corrupt_user_config_and_warns_on_stderr() {
    let dir = tempdir().unwrap();
    let corrupt_cfg = dir.path().join("corrupt-config.json");
    let raw_corrupt = b"{ not valid json !!! }";
    fs::write(&corrupt_cfg, raw_corrupt).unwrap();

    let out = cadence(dir.path())
        .env("CADENCE_CONFIG_PATH", &corrupt_cfg)
        .args(["--empty", "--check"])
        .output()
        .unwrap();
    assert_success(&out);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("could not be loaded") && stderr.contains("without overwriting"),
        "expected corrupt config warning on stderr, got: {stderr}"
    );
    assert_eq!(
        fs::read(&corrupt_cfg).unwrap(),
        raw_corrupt,
        "corrupt config.json must remain untouched on disk"
    );
}

#[test]
fn script_builds_section_driven_song_with_conductor_context_and_shared_kit() {
    let temp = tempdir().unwrap();
    common::write_decay_wav(
        &temp.path().join("samples/drum.wav"),
        1,
        24_000,
        1_200,
        180.0,
        0.75,
    );
    let script = temp.path().join("build.jsonl");
    let output = temp.path().join("song.json");
    write_script(
        &script,
        &[
            json!({"action": {"op": "set_title", "title": "Shared Context"}}),
            json!({"action": {"op": "set_tempo", "bpm": 124.0}}),
            json!({"action": {"op": "set_bars", "bars": 16}}),
            json!({"action": {"op": "set_end_rule", "rule": "loop"}}),
            // Node 1: Song harmony
            json!({
                "action": {
                    "op": "create_node",
                    "name": "SongHarmony",
                    "body": {
                        "type": "values",
                        "unit": "degrees",
                        "period": 64,
                        "mode": "hold",
                        "points": [
                            {"step": 0, "value": 0.0},
                            {"step": 32, "value": -2.0}
                        ]
                    }
                }
            }),
            // Node 2: Chorus harmony
            json!({
                "action": {
                    "op": "create_node",
                    "name": "ChorusHarmony",
                    "body": {
                        "type": "values",
                        "unit": "degrees",
                        "period": 64,
                        "mode": "hold",
                        "points": [
                            {"step": 0, "value": 2.0},
                            {"step": 32, "value": 4.0}
                        ]
                    }
                }
            }),
            json!({"action": {"op": "set_song_harmony", "node": 1}}),
            json!({"action": {"op": "set_song_feel", "amount": 0.16}}),
            // Node 3: Kick pattern (MIDI 36)
            json!({
                "action": {
                    "op": "create_node",
                    "name": "KickNotes",
                    "body": {
                        "type": "notes",
                        "length_steps": 16,
                        "events": [
                            {"step": 0, "midi": 36, "velocity": 0.95},
                            {"step": 8, "midi": 36, "velocity": 0.9}
                        ]
                    }
                }
            }),
            // Node 4: Snare pattern (MIDI 38)
            json!({
                "action": {
                    "op": "create_node",
                    "name": "SnareNotes",
                    "body": {
                        "type": "notes",
                        "length_steps": 16,
                        "events": [
                            {"step": 4, "midi": 38, "velocity": 0.85},
                            {"step": 12, "midi": 38, "velocity": 0.85}
                        ]
                    }
                }
            }),
            // Node 5: Hat pattern (MIDI 42)
            json!({
                "action": {
                    "op": "create_node",
                    "name": "HatNotes",
                    "body": {
                        "type": "notes",
                        "length_steps": 16,
                        "events": [
                            {"step": 2, "midi": 42, "velocity": 0.6},
                            {"step": 6, "midi": 42, "velocity": 0.6},
                            {"step": 10, "midi": 42, "velocity": 0.6},
                            {"step": 14, "midi": 42, "velocity": 0.6}
                        ]
                    }
                }
            }),
            // Node 6: Melodic riff (scale degrees inheriting song/section harmony)
            json!({
                "action": {
                    "op": "create_node",
                    "name": "Riff",
                    "body": {
                        "type": "notes",
                        "length_steps": 16,
                        "events": [
                            {"step": 0, "degree": 1, "velocity": 0.85},
                            {"step": 6, "degree": 3, "velocity": 0.78},
                            {"step": 10, "degree": 5, "velocity": 0.82}
                        ]
                    }
                }
            }),
            // Shared Kit Voice Rack (id 7) with synthetic WAV + Synth Voice Rack (id 8)
            json!({"action": {"op": "create_rack", "name": "Drums", "role": "voice", "sound": {"template": "kit"}}}),
            json!({"action": {"op": "zone_set_sample", "rack": 7, "path": "./samples/drum.wav"}}),
            json!({"action": {"op": "create_rack", "name": "Synth", "role": "voice", "sound": {"template": "synth"}}}),
            // Three lanes sharing the Drums kit + one melodic lane (lanes 9..=12)
            json!({"action": {"op": "create_lane", "name": "Kick", "rack": 7}}),
            json!({"action": {"op": "create_lane", "name": "Snare", "rack": 7}}),
            json!({"action": {"op": "create_lane", "name": "Hat", "rack": 7}}),
            json!({"action": {"op": "create_lane", "name": "Lead", "rack": 8}}),
            // Author bars 1..5 (Verse) and 5..9 (Chorus) on the song, then capture into Sections.
            json!({"action": {"op": "place_node", "lane": 9, "node": 3, "start_step": 0, "length_steps": 64}}),
            json!({"action": {"op": "place_node", "lane": 10, "node": 4, "start_step": 0, "length_steps": 64}}),
            json!({"action": {"op": "place_node", "lane": 11, "node": 5, "start_step": 0, "length_steps": 64}}),
            json!({"action": {"op": "place_node", "lane": 12, "node": 6, "start_step": 0, "length_steps": 64}}),
            json!({"action": {"op": "place_node", "lane": 9, "node": 3, "start_step": 64, "length_steps": 64}}),
            json!({"action": {"op": "place_node", "lane": 10, "node": 4, "start_step": 64, "length_steps": 64}}),
            json!({"action": {"op": "place_node", "lane": 11, "node": 5, "start_step": 64, "length_steps": 64}}),
            json!({"action": {"op": "place_node", "lane": 12, "node": 6, "start_step": 64, "length_steps": 64}}),
            // Verse section (id 21, instance 22); capture allocates item IDs 23..=26.
            json!({"action": {"op": "create_section", "name": "Verse", "start_step": 0, "length_steps": 64}}),
            json!({"action": {"op": "capture_section", "section": 21, "at_step": 0}}),
            // Chorus section (id 27, instance 28); capture allocates item IDs 29..=32.
            json!({"action": {"op": "create_section", "name": "Chorus", "start_step": 64, "length_steps": 64}}),
            json!({"action": {"op": "capture_section", "section": 27, "at_step": 64}}),
            json!({"action": {"op": "set_section_key", "section": 27, "key": {"root_midi": 65, "scale": [0, 2, 4, 5, 7, 9, 11]}}}),
            json!({"action": {"op": "set_section_harmony", "section": 27, "harmony": 2}}),
            json!({"action": {"op": "set_section_tempo", "section": 27, "bpm": 132.0}}),
            // Repeat Verse at bar 9 (step 128) and Chorus at bar 13 (step 192).
            json!({"action": {"op": "place_section", "section": 21, "start_step": 128}}),
            json!({"action": {"op": "place_section", "section": 27, "start_step": 192}}),
        ],
    );

    let result = cadence(temp.path())
        .args(["--empty", "--sample-roots-only", "--script"])
        .arg(&script)
        .args(["--check", "--output"])
        .arg(&output)
        .output()
        .unwrap();
    assert_success(&result);
    let check_summary = responses(&result).pop().unwrap();
    assert_eq!(check_summary["valid"], true);
    assert_eq!(check_summary["ready"], true);
    assert_eq!(check_summary["nodes"], 6);
    assert_eq!(check_summary["racks"], 2);
    assert_eq!(check_summary["voice_racks"], 2);
    assert_eq!(check_summary["lanes"], 4);
    assert_eq!(check_summary["sections"], 2);
    assert_eq!(check_summary["instances"], 4);
    assert_eq!(check_summary["bars"], 16);
    assert_eq!(check_summary["arrangement_steps"], 256);
    assert!(check_summary.get("patterns").is_none());
    assert!(check_summary.get("parts").is_none());

    let built = load_project(&output).unwrap();
    assert!(built.harmony.is_some() && built.feel.is_some());
    let chorus = built.sections.iter().find(|s| s.name == "Chorus").unwrap();
    assert!(chorus.conductor.key.is_some());
    assert_eq!(chorus.conductor.harmony, Some(2));
    assert_eq!(chorus.conductor.tempo, Some(132.0));

    let kit = built
        .voice_racks()
        .find(|r| r.voice_patch().is_some_and(|p| p.is_kit()))
        .unwrap();
    assert_eq!(
        built
            .lanes
            .iter()
            .filter(|lane| built.lane_plays(lane, kit.id))
            .count(),
        3
    );
    assert!(built.nodes.iter().all(|n| !matches!(
        n.body,
        NodeBody::Apply {
            op: TransformOp::Follow | TransformOp::Swing { .. },
            ..
        }
    )));

    // Verse and Chorus are each defined once and placed twice; sections own all the music.
    assert_eq!(
        built
            .form()
            .iter()
            .map(|(instance, section)| (section.name.as_str(), instance.start_step / 16 + 1))
            .collect::<Vec<_>>(),
        [("Verse", 1), ("Chorus", 5), ("Verse", 9), ("Chorus", 13)]
    );
    assert!(built.lanes.iter().all(|lane| lane.placements.is_empty()));
    assert!(built.sections.iter().all(|s| s.items.len() == 4));

    // The second half of the song compiles note-for-note identically to the first half.
    let score = built.compile().unwrap();
    for step in 0..128u64 {
        let notes = |at: u64| -> Vec<(u8, u8, u32)> {
            score
                .step_events(at)
                .iter()
                .map(|e| (e.rack_idx, e.midi, e.offset.to_bits()))
                .collect()
        };
        assert_eq!(notes(step + 128), notes(step), "step {step}");
    }

    // Key-script cueing into Chorus reports Chorus's effective `active_bpm` alongside song `bpm`.
    let tempo_script = temp.path().join("tempo-check.keys.jsonl");
    write_script(
        &tempo_script,
        &[
            json!({
                "label": "Verse bar 1 runs at song BPM",
                "action": {"op": "cue_bar", "bar": 1},
                "expect": {"bpm": 124.0, "active_bpm": 124.0, "sections": 2, "instances": 4}
            }),
            json!({
                "label": "Chorus bar 5 runs at section tempo override",
                "action": {"op": "cue_bar", "bar": 5},
                "expect": {"bpm": 124.0, "active_bpm": 132.0}
            }),
        ],
    );
    let tempo_out = cadence(temp.path())
        .arg("--project")
        .arg(&output)
        .args(["--sample-roots-only", "--key-script"])
        .arg(&tempo_script)
        .output()
        .unwrap();
    assert_success(&tempo_out);
}

#[test]
fn script_rebuilds_deterministically_and_matches_saved_document() {
    let temp = tempdir().unwrap();
    let script = temp.path().join("build.jsonl");
    write_script(
        &script,
        &[
            json!({"action": {"op": "set_title", "title": "Deterministic Sketch"}}),
            json!({"action": {"op": "set_tempo", "bpm": 136.0}}),
            json!({"action": {"op": "set_bars", "bars": 8}}),
            json!({
                "action": {
                    "op": "create_node",
                    "name": "Motif",
                    "body": {
                        "type": "notes",
                        "length_steps": 5,
                        "events": [
                            {"step": 0, "degree": 1, "velocity": 0.8},
                            {"step": 1, "degree": 3, "velocity": 0.78},
                            {"step": 2, "degree": 5, "velocity": 0.82},
                            {"step": 3, "degree": 8, "velocity": 0.85},
                            {"step": 4, "degree": 7, "velocity": 0.76}
                        ]
                    }
                }
            }),
            json!({
                "action": {
                    "op": "create_node",
                    "name": "Contour",
                    "body": {
                        "type": "values",
                        "unit": "degrees",
                        "period": 32,
                        "mode": "hold",
                        "points": [
                            {"step": 0, "value": 0.0},
                            {"step": 16, "value": -2.0}
                        ]
                    }
                }
            }),
            json!({
                "action": {
                    "op": "create_node",
                    "name": "LeadLine",
                    "body": {
                        "type": "apply",
                        "op": {"op": "follow"},
                        "main": 1,
                        "side": [2]
                    }
                }
            }),
            json!({
                "action": {
                    "op": "create_node",
                    "name": "Sweep",
                    "body": {
                        "type": "values",
                        "unit": "normalized",
                        "period": 64,
                        "mode": "ramp",
                        "points": [
                            {"step": 0, "value": 0.25},
                            {"step": 32, "value": 0.85}
                        ]
                    }
                }
            }),
            json!({"action": {"op": "create_rack", "name": "Lead", "role": "voice", "sound": {"template": "synth"}}}),
            json!({"action": {"op": "create_lane", "name": "Lead", "rack": 5}}),
            json!({"action": {"op": "place_node", "lane": 6, "node": 3, "start_step": 0, "length_steps": 128}}),
            json!({
                "action": {
                    "op": "add_modulation",
                    "name": "Filter Sweep",
                    "target": {"kind": "rack", "rack": 5, "param": "cutoff"},
                    "node": 4
                }
            }),
        ],
    );

    let first = temp.path().join("first.json");
    let second = temp.path().join("second.json");
    for dest in [&first, &second] {
        let result = cadence(temp.path())
            .args(["--empty", "--sample-roots-only", "--script"])
            .arg(&script)
            .args(["--check", "--output"])
            .arg(dest)
            .output()
            .unwrap();
        assert_success(&result);
    }

    let rebuilt = load_project(&first).unwrap();
    assert_eq!(rebuilt, load_project(&second).unwrap());

    let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&first));
    let app = common::app_with_os_io(rebuilt.clone(), first, lib);
    let comparison = temp.path().join("resaved.json");
    app.save_project(&cadence_app::Approved::unused(&comparison))
        .unwrap();
    assert_eq!(rebuilt, load_project(&comparison).unwrap());
    assert!(!temp.path().join("samples").exists());
}

#[test]
fn cli_check_reports_control_warnings_in_json_and_stderr_while_staying_valid() {
    use cadence_core::material::{Lane, Node, Placement, ValuePoint, ValueUnit};
    use cadence_core::mixer::Rack;
    use cadence_core::music::NoteEvent;
    use cadence_core::params::ValueMode;
    use cadence_core::rack::{FilterModule, ModuleKind, RackModule, RackPatch};

    let dir = tempdir().unwrap();

    // 1. Clean demo project reports an empty `control_warnings` array and zero warnings on stderr.
    let clean_path = dir.path().join("clean.json");
    save(&Project::demo(), &clean_path);
    let clean_out = cadence(dir.path())
        .arg("--project")
        .arg(&clean_path)
        .args(["--sample-roots-only", "--check"])
        .output()
        .unwrap();
    assert_success(&clean_out);
    let clean_summary: Value = serde_json::from_slice(&clean_out.stdout).unwrap();
    assert_eq!(clean_summary["valid"], true);
    assert_eq!(clean_summary["control_warnings"], json!([]));
    assert!(
        !String::from_utf8_lossy(&clean_out.stderr).contains("cadence: warning:"),
        "clean project should emit no stderr warnings, got: {}",
        String::from_utf8_lossy(&clean_out.stderr)
    );

    // 2. Project with both an unresolved and an ambiguous `TransformOp::Control` target
    // stays `valid: true` (exit 0) while surfacing both diagnostics in JSON and stderr.
    let mut proj = Project::empty();
    proj.bars = cadence_core::domain::BarCount::new(1).unwrap();
    let mut rack = RackPatch::default_synth();
    rack.panel_pins.clear();
    let next_mod_id = rack.zones[0]
        .modules
        .iter()
        .map(|m| m.id)
        .max()
        .unwrap_or(0)
        + 1;
    rack.zones[0].modules.push(RackModule::new(
        next_mod_id,
        "Filter B",
        ModuleKind::Filter(FilterModule::default()),
    ));
    proj.racks.push(Rack::voice(1, "DualFilter", rack));
    proj.nodes.push(Node::named(
        1,
        "Riff",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 1).with_velocity(Velocity::new(0.85).unwrap())],
        },
    ));
    proj.nodes.push(Node::named(
        2,
        "Curve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.65,
            }],
        },
    ));
    proj.nodes.push(Node::named(
        3,
        "UnresolvedCtrl",
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "nonexistent_param".into(),
            },
            bypassed: false,
            main: 1,
            side: vec![2],
        },
    ));
    proj.nodes.push(Node::named(
        4,
        "AmbiguousCtrl",
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "drive".into(),
            },
            bypassed: false,
            main: 3,
            side: vec![2],
        },
    ));
    let mut lane = Lane::new(1, "LeadLane", 1);
    lane.placements.push(Placement::new(10, 4, 0, 16));
    proj.lanes.push(lane);

    let warned_path = dir.path().join("warned.json");
    save(&proj, &warned_path);
    let warned_out = cadence(dir.path())
        .arg("--project")
        .arg(&warned_path)
        .args(["--sample-roots-only", "--check"])
        .output()
        .unwrap();
    assert_success(&warned_out);

    let summary: Value = serde_json::from_slice(&warned_out.stdout).unwrap();
    assert_eq!(summary["valid"], true);
    assert_eq!(summary["ready"], true);
    let warning_objs = summary["control_warnings"]
        .as_array()
        .expect("control_warnings array");
    assert_eq!(
        warning_objs.len(),
        2,
        "expected 2 warnings, got: {warning_objs:?}"
    );
    assert!(
        warning_objs.iter().any(|w| {
            w["kind"] == "unresolved"
                && w["target"] == "nonexistent_param"
                && w["lane_id"] == 1
                && w["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("does not match"))
        }),
        "expected structured unresolved control warning, got: {warning_objs:?}"
    );
    assert!(
        warning_objs.iter().any(|w| {
            w["kind"] == "ambiguous"
                && w["target"] == "drive"
                && w["matches"].as_array().is_some_and(|m| m.len() >= 2)
                && w["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("ambiguous"))
        }),
        "expected structured ambiguous control warning, got: {warning_objs:?}"
    );

    let stderr = String::from_utf8_lossy(&warned_out.stderr);
    for w in warning_objs {
        let msg = w["message"].as_str().expect("warning message string");
        assert!(
            stderr.contains(msg),
            "expected stderr to include warning `{msg}`, got: {stderr}"
        );
    }
}

// Each recipe writes into the private session. Only the failure message
// supplies the command to replace a checked-in score after review.
fn check_example_recipe(root: &Path, dir: &Path, slug: &str) {
    let source = root.join("examples").join(slug);
    let staged = dir.join(format!("{slug}.json"));
    let (recipe, command) = if source.join("build.jsonl").is_file() {
        let replay = example_command(dir)
            .arg("--empty")
            .arg("--sample-dir")
            .arg(root.join("factory-samples"))
            .arg("--script")
            .arg(source.join("build.jsonl"))
            .arg("--output")
            .arg(&staged)
            .arg("--check")
            .output()
            .unwrap();
        assert_success(&replay);
        let command = format!(
            "cargo run --release --locked --no-default-features -- --silent --sample-roots-only \
             --preset-dir presets --sample-dir factory-samples --empty \
             --script examples/{slug}/build.jsonl --output examples/{slug}/project.json --check"
        );
        ("build.jsonl", command)
    } else {
        let build = match slug {
            "afterglow" => afterglow::build,
            "glass-cathedral" => glass_cathedral::build,
            "iron-circuit" => iron_circuit::build,
            // These scores are authored directly. Meridian's performance
            // and Fivefold's setup and performance have separate replay tests.
            "material-sketch" | "meridian" | "midnight-pulse" | "fivefold-live" => return,
            _ => panic!("Declare the authoring source of examples/{slug}/project.json"),
        };
        let rebuilt = build().unwrap_or_else(|e| panic!("examples/{slug}/build.rs: {e:#}"));
        save_document(
            &Destination::unused(&staged),
            &rebuilt,
            &LiveFlags::default(),
        )
        .unwrap();
        let command = format!(
            "cargo run --release --locked --no-default-features --example build-{slug} -- --write"
        );
        ("build.rs", command)
    };
    let rebuilt = load_document(&staged).unwrap();
    let committed = load_document(&source.join("project.json")).unwrap_or_else(|e| {
        panic!("{e:#}. Regenerate from examples/{slug}/{recipe} with {command}")
    });
    assert!(
        rebuilt == committed,
        "examples/{slug}/project.json differs from examples/{slug}/{recipe}. Review and regenerate with {command}"
    );
}

#[test]
fn canonical_examples_pass_check_without_control_warnings_and_match_build_scripts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let examples_dir = root.join("examples");
    let temp = tempdir().unwrap();

    let mut entries: Vec<_> = fs::read_dir(&examples_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            ["project.json", "build.rs", "build.jsonl"]
                .iter()
                .any(|name| p.join(name).is_file())
        })
        .collect();
    entries.sort();
    assert!(!entries.is_empty(), "expected canonical examples");

    for ex_dir in entries {
        let slug = ex_dir.file_name().unwrap().to_string_lossy();
        let proj_path = ex_dir.join("project.json");
        check_example_recipe(root, temp.path(), &slug);
        let mut cmd = example_command(temp.path());
        cmd.arg("--project")
            .arg(&proj_path)
            .arg("--sample-dir")
            .arg(root.join("factory-samples"));
        let local_samples = ex_dir.join("samples");
        if local_samples.is_dir() {
            cmd.arg("--sample-dir").arg(local_samples);
        }
        let check_out = cmd.arg("--check").output().unwrap();
        assert_success(&check_out);
        let summary: Value = serde_json::from_slice(&check_out.stdout).unwrap();
        assert_eq!(summary["valid"], true, "{slug} must be valid");
        assert_eq!(summary["ready"], true, "{slug} must be ready");
        assert_eq!(
            summary["control_warnings"],
            json!([]),
            "{slug} must have zero control_warnings"
        );
    }
}

#[test]
fn launch_quick_save_only_replaces_the_open_native_project() {
    let dir = tempdir().unwrap();
    let native = dir.path().join("cadence-project.json");
    let original = Project::empty();
    save(&original, &native);
    let script = dir.path().join("save-on-quit.jsonl");
    write_script(
        &script,
        &[
            json!({"action":{"op":"set_tempo","bpm":137.0}}),
            json!({"keys":["Ctrl+q","Enter"]}),
            json!({"keys":["Esc"]}),
        ],
    );
    for args in [vec![], vec!["--empty"]] {
        let output = cadence(dir.path())
            .args(args)
            .args(["--sample-roots-only", "--script"])
            .arg(&script)
            .output()
            .unwrap();
        assert_success(&output);
        let replies = responses(&output);
        assert_eq!(replies[1]["quit"], false);
        assert_eq!(replies[1]["mode"], "FILES");
        assert_eq!(replies[2]["bpm"], 137.0);
        assert_eq!(load_project(&native).unwrap(), original);
    }
    let output = cadence(dir.path())
        .args(["--sample-roots-only", "--project"])
        .arg(&native)
        .arg("--script")
        .arg(&script)
        .output()
        .unwrap();
    assert_success(&output);
    let replies = responses(&output);
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[1]["quit"], true);
    assert_eq!(load_project(&native).unwrap().bpm.as_f64(), 137.0);
}
