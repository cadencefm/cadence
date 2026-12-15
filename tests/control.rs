//! End-to-end tests of the control connection, `cadence ctl`, `--stdio` and `cadence mcp`
//! against a live [`Editor`] over real sockets in temporary folders.

use cadence::control::{Connection, Limits, Stdio};
use cadence::driver::{Control, Draw, Editor, Reach, Unpainted};
use cadence_playback::link;
use cadence_scene::{DisplayList, Image, Viewport};
use cadence_session::Session;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_testkit::{arranged, Nowhere};
use cadence_wire::fault::Fault;
use cadence_wire::reply::{self, Answer};
use cadence_wire::{request, Id, Reply, Request};
use cadence_workspace::Flow;
use std::io::{self, Cursor, Read, Write};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

fn in_flight(count: usize) -> NonZeroUsize {
    NonZeroUsize::new(count).expect("positive in_flight")
}

const SCREEN: Viewport = Viewport {
    width: 1440.0,
    height: 900.0,
};

fn editor() -> Editor {
    let (near, _far) = link::open();
    let session = Session::new(arranged(), GrooveBank::empty(), near, Box::new(Nowhere));
    let mut editor = Editor::new(session, SCREEN);
    editor.lay_out(&[cadence_workspace::lens::LensKind::Score]);
    editor
}

/// A mock drawer that returns a scripted picture or unpainted reason.
struct MockDraw {
    answer: Arc<Mutex<Result<Image, Unpainted>>>,
}

impl MockDraw {
    fn of(answer: Result<Image, Unpainted>) -> (Self, Arc<Mutex<Result<Image, Unpainted>>>) {
        let shared = Arc::new(Mutex::new(answer));
        (
            Self {
                answer: Arc::clone(&shared),
            },
            shared,
        )
    }
}

impl Draw for MockDraw {
    fn present(&mut self, _: &DisplayList) -> Result<(), Unpainted> {
        Ok(())
    }

    fn capture(&mut self, _: &DisplayList) -> Result<Image, Unpainted> {
        self.answer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// Drives an editor's control connection until a request asks to quit or no client can
/// reach it any more.
fn serve_control(mut editor: Editor, mut draw: Option<MockDraw>, mut control: Connection) {
    loop {
        for (client, request) in control.requests() {
            let drawing: Option<&mut dyn Draw> = match &mut draw {
                Some(draw) => Some(draw),
                None => None,
            };
            let (reply, flow) = editor.handle(request, drawing);
            control.reply(client, reply);
            if flow == Flow::Quit {
                return;
            }
        }
        if control.wait(None) == Reach::Closed {
            return;
        }
    }
}

/// A shared writer so tests can read what `--stdio` wrote after the connection closes.
#[derive(Clone, Default)]
struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuffer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut inner = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn stdio_serves_requests_wakes_on_request_flushes_replies_and_closes_on_eof() {
    let input = format!(
        "{}\n{}\n",
        request::encode(Some(&Id::Number(1)), &Request::State),
        request::encode(
            Some(&Id::Number(2)),
            &Request::Keys(cadence_wire::keys::read("Cmd+z", "keys").expect("valid keys")),
        ),
    );
    let output = SharedBuffer::default();
    let stdio = Stdio {
        input: Box::new(Cursor::new(input.into_bytes())),
        output: Box::new(output.clone()),
    };
    let mut connection = Connection::open(Limits::DEFAULT, None, Some(stdio)).expect("open stdio");
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    connection.on_request(Box::new(move || {
        woken.fetch_add(1, Ordering::SeqCst);
    }));

    serve_control(editor(), None, connection);

    assert!(wakes.load(Ordering::SeqCst) >= 1, "on_request must fire");
    let bytes = output
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let lines: Vec<&[u8]> = bytes
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(lines.len(), 3, "greeting + two replies");
    assert_eq!(reply::greeted(lines[0]), Ok(()));

    let first = reply::decode(lines[1]).expect("first reply");
    assert_eq!(first.id, Some(Id::Number(1)));
    let Reply::State(before) = first.reply else {
        panic!("expected state, got {:?}", first.reply);
    };
    assert_eq!(before.status, None);

    let second = reply::decode(lines[2]).expect("second reply");
    assert_eq!(second.id, Some(Id::Number(2)));
    let Reply::State(after) = second.reply else {
        panic!("expected state, got {:?}", second.reply);
    };
    assert_eq!(after.status.as_deref(), Some("Nothing to undo"));
}

/// Yields one request line immediately, then signals `arrived` on the next `read`
/// call (after the reader thread has already delivered the first request to the inbox)
/// and blocks until `release` is set.
struct PreArrivedRead {
    first: Option<Vec<u8>>,
    state: Arc<(Mutex<(bool, bool)>, Condvar)>,
}

impl Read for PreArrivedRead {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(bytes) = self.first.take() {
            let take = bytes.len().min(buf.len());
            buf[..take].copy_from_slice(&bytes[..take]);
            return Ok(take);
        }
        let (lock, condvar) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.0 = true;
        condvar.notify_all();
        while !guard.1 {
            guard = condvar
                .wait(guard)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        Ok(0)
    }
}

#[test]
fn on_request_wakes_immediately_when_a_request_arrived_before_registration() {
    let state = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let line = format!(
        "{}\n",
        request::encode(Some(&Id::Number(1)), &Request::State)
    );
    let stdio = Stdio {
        input: Box::new(PreArrivedRead {
            first: Some(line.into_bytes()),
            state: Arc::clone(&state),
        }),
        output: Box::new(SharedBuffer::default()),
    };
    let mut connection = Connection::open(Limits::DEFAULT, None, Some(stdio)).expect("open stdio");

    // Wait until the reader thread has sent the first request into the inbox and
    // returned to read the next line.
    let (lock, condvar) = &*state;
    let mut guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    while !guard.0 {
        guard = condvar
            .wait(guard)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
    }
    drop(guard);

    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = Arc::clone(&wakes);
    connection.on_request(Box::new(move || {
        woken.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "pre-arrived request must wake immediately on registration"
    );

    // Release the reader and verify the pre-arrived request is still delivered intact.
    {
        let mut guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.1 = true;
        condvar.notify_all();
    }
    let pending = connection.requests();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].1, Request::State);
}

#[cfg(unix)]
mod unix {
    use super::*;
    use cadence::cli::{Asked, Cli};
    use cadence::control::ctl::{self, Outcome};
    use cadence::control::dial::{Dialed, Undialed};
    use cadence::control::mcp;
    use cadence_store::Disk;
    use cadence_view::hit::{ScoreHit, Target};
    use cadence_view::input::{Modifiers, Phase, Point, PointerEvent};
    use cadence_wire::fault::Unpainted as WireUnpainted;
    use cadence_wire::keys;
    use cadence_workspace::command::Command;
    use cadence_workspace::lens::LensKind;
    use clap::Parser;
    use std::fs;
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;
    use std::path::Path;
    use std::thread;
    use std::time::Instant;

    fn session_dir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).expect("chmod 0700");
        dir
    }

    fn start_socket(
        folder: &Path,
        limits: Limits,
        draw: Option<MockDraw>,
    ) -> (std::path::PathBuf, thread::JoinHandle<()>) {
        let connection = Connection::open(limits, Some(folder), None).expect("open socket");
        let socket = connection.socket().expect("socket path").to_owned();
        let handle = thread::spawn(move || serve_control(editor(), draw, connection));
        (socket, handle)
    }

    fn quit_and_join(folder: &Path, handle: thread::JoinHandle<()>) {
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut quit = false;
        while Instant::now() < deadline {
            if let Ok(mut dialed) = Dialed::dial(folder) {
                if matches!(
                    dialed.ask(&Request::Run(Command::Quit)),
                    Ok(Reply::State(_))
                ) {
                    quit = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(quit, "quit request was not accepted by editor");
        handle.join().expect("editor thread exited cleanly");
    }

    fn raw_line(reader: &mut BufReader<UnixStream>) -> Option<Vec<u8>> {
        let mut line = Vec::new();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => None,
            Ok(_) => {
                if line.last() == Some(&b'\n') {
                    line.pop();
                }
                Some(line)
            }
            Err(_) => None,
        }
    }

    fn parse_ctl(args: &[&str]) -> cadence::cli::Ctl {
        let full: Vec<&str> = ["cadence", "ctl"].iter().chain(args).copied().collect();
        match Cli::try_parse_from(full).expect("valid ctl args").asked {
            Some(Asked::Ctl(ctl)) => ctl,
            other => panic!("expected ctl, got {other:?}"),
        }
    }

    #[test]
    fn a_client_presses_a_key_bound_to_a_command_and_reads_the_state_that_shows_it() {
        let folder = session_dir();
        let (socket, handle) = start_socket(folder.path(), Limits::DEFAULT, None);

        // Socket must be owner-only (0600).
        let mode = fs::metadata(&socket)
            .expect("socket metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        let mut client = Dialed::dial(folder.path()).expect("dial");
        let Reply::State(initial) = client.ask(&Request::State).expect("state") else {
            panic!("expected state");
        };
        assert_eq!(initial.tiles[0].lens, LensKind::Score);
        assert!(initial.tiles[0].focused);
        assert_eq!(initial.viewport.width, SCREEN.width);
        assert_eq!(initial.viewport.height, SCREEN.height);
        assert_eq!(initial.status, None);
        assert!(initial.overlays.is_empty());
        assert!(!initial.held);

        // Press Cmd+z (bound to Command::Undo) -> status line reports "Nothing to undo".
        let undo = keys::read("Cmd+z", "keys").expect("Cmd+z");
        let Reply::State(after_undo) = client.ask(&Request::Keys(undo)).expect("keys") else {
            panic!("expected state");
        };
        assert_eq!(after_undo.status.as_deref(), Some("Nothing to undo"));

        // Press `a` (bound to Command::Launch) with nothing selected.
        let launch = keys::read("a", "keys").expect("a");
        let Reply::State(unselected) = client.ask(&Request::Keys(launch.clone())).expect("launch")
        else {
            panic!("expected state");
        };
        assert_eq!(unselected.status.as_deref(), Some("Nothing selected"));

        // Press pointer on the Silence item (item 8) in the Score lens: selects it,
        // opens a drag trial, and holds the head of the responder chain.
        let silence_centre = {
            let mut probe = editor();
            let entry = probe
                .scene()
                .hits
                .entries()
                .iter()
                .find(|entry| {
                    matches!(
                        entry.target,
                        Target::Score(_, ScoreHit::Item { item, .. }) if item.get() == 8
                    )
                })
                .expect("arranged song has silence item 8")
                .shape;
            Point {
                x: entry.x + entry.w / 2.0,
                y: entry.y + entry.h / 2.0,
            }
        };
        let press = PointerEvent {
            phase: Phase::Press,
            at: silence_centre,
            modifiers: Modifiers::default(),
        };
        let Reply::State(selected) = client.ask(&Request::Pointer(press)).expect("press") else {
            panic!("expected state");
        };
        assert_eq!(selected.subject.item, Some(8));
        assert_eq!(selected.song.trials, 1);
        assert!(selected.held);

        // Pressing `a` while holding reaches ScoreLens and reports the silence item
        // cannot be launched.
        let Reply::State(after_launch) = client.ask(&Request::Keys(launch)).expect("launch item")
        else {
            panic!("expected state");
        };
        assert_eq!(
            after_launch.status.as_deref(),
            Some("Nothing there to launch")
        );

        // Quitting via Cmd+q ends the loop and removes the socket.
        let quit = keys::read("Cmd+q", "keys").expect("Cmd+q");
        let _ = client.ask(&Request::Keys(quit)).expect("quit");
        drop(client);
        handle.join().expect("editor stopped");
        assert!(!socket.exists(), "socket removed on clean exit");
    }

    #[test]
    fn a_client_that_never_reads_is_dropped_without_stalling_another_client() {
        let folder = session_dir();
        let limits = Limits {
            clients: 2,
            in_flight: in_flight(4),
            write_timeout: Duration::from_millis(150),
        };
        let (socket, handle) = start_socket(folder.path(), limits, None);

        // Silent client connects and floods requests without ever reading a byte.
        // 1,000 state replies are ~300 KiB, exceeding Unix socket send buffers.
        let mut silent = UnixStream::connect(&socket).expect("connect silent");
        let _ = silent.set_write_timeout(Some(Duration::from_millis(200)));
        let burst = format!("{}\n", request::encode(None, &Request::State)).repeat(1_000);
        let _ = silent.write_all(burst.as_bytes());

        // While the silent client is stalled, a healthy client gets immediate answers.
        let mut healthy = Dialed::dial(folder.path()).expect("dial healthy");
        let started = Instant::now();
        for _ in 0..10 {
            let reply = healthy.ask(&Request::State).expect("healthy reply");
            assert!(matches!(reply, Reply::State(_)));
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "healthy client stalled: {:?}",
            started.elapsed()
        );

        // Once write_timeout elapses, the silent client is dropped and its slot is freed
        // so a second healthy client can connect while `healthy` is still open.
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut second_connected = false;
        while Instant::now() < deadline {
            if let Ok(mut second) = Dialed::dial(folder.path()) {
                if matches!(second.ask(&Request::State), Ok(Reply::State(_))) {
                    second_connected = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(30));
        }
        assert!(
            second_connected,
            "silent client was not dropped to free its slot"
        );

        drop(healthy);
        drop(silent);
        quit_and_join(folder.path(), handle);
    }

    #[test]
    fn two_clients_interleaved_each_get_their_own_replies_in_order() {
        let folder = session_dir();
        let (socket, handle) = start_socket(folder.path(), Limits::DEFAULT, None);

        let worker = |socket: std::path::PathBuf, prefix: &'static str| {
            thread::spawn(move || {
                let mut stream = UnixStream::connect(&socket).expect("connect");
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .expect("timeout");
                let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                let greeting = raw_line(&mut reader).expect("greeting");
                assert_eq!(reply::greeted(&greeting), Ok(()));

                let mut expected_ids = Vec::new();
                for step in 0..24i64 {
                    let id = if prefix == "a" {
                        Id::Text(format!("{prefix}-{step}"))
                    } else {
                        Id::Number(step)
                    };
                    let line = match step % 4 {
                        0 => request::encode(Some(&id), &Request::State),
                        1 => request::encode(Some(&id), &Request::Run(Command::Undo)),
                        2 => format!(
                            r#"{{"id":{},"request":"state","extra":1}}"#,
                            match &id {
                                Id::Number(n) => n.to_string(),
                                Id::Text(s) => format!(r#""{s}""#),
                            }
                        ),
                        _ => format!(
                            r#"{{"id":{},"request":"keys","keys":"Shift+a"}}"#,
                            match &id {
                                Id::Number(n) => n.to_string(),
                                Id::Text(s) => format!(r#""{s}""#),
                            }
                        ),
                    };
                    stream
                        .write_all(format!("{line}\n").as_bytes())
                        .expect("write");
                    expected_ids.push((step, id));
                }
                stream.flush().expect("flush");

                for (step, id) in expected_ids {
                    let line = raw_line(&mut reader).expect("reply line");
                    let Answer { id: got_id, reply } = reply::decode(&line).expect("decode reply");
                    assert_eq!(got_id, Some(id), "client {prefix} step {step}");
                    match step % 4 {
                        0 | 1 => assert!(matches!(reply, Reply::State(_))),
                        2 => assert_eq!(
                            reply,
                            Reply::Fault(Fault::UnknownField { at: "extra".into() })
                        ),
                        _ => assert_eq!(
                            reply,
                            Reply::Fault(Fault::ShiftedCharacter {
                                at: "keys[0]".into()
                            })
                        ),
                    }
                }
            })
        };

        let first = worker(socket.clone(), "a");
        let second = worker(socket, "b");
        first.join().expect("client a");
        second.join().expect("client b");
        quit_and_join(folder.path(), handle);
    }

    #[test]
    fn a_client_past_the_cap_is_greeted_refused_as_full_and_hung_up_on() {
        let folder = session_dir();
        let limits = Limits {
            clients: 2,
            in_flight: in_flight(4),
            write_timeout: Duration::from_secs(2),
        };
        let (socket, handle) = start_socket(folder.path(), limits, None);

        let first = Dialed::dial(folder.path()).expect("first");
        let second = Dialed::dial(folder.path()).expect("second");

        let third = UnixStream::connect(&socket).expect("third connect");
        third
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("timeout");
        let mut reader = BufReader::new(third);
        let greeting = raw_line(&mut reader).expect("greeting");
        assert_eq!(reply::greeted(&greeting), Ok(()));
        let refused = raw_line(&mut reader).expect("full fault");
        assert_eq!(
            reply::decode(&refused),
            Ok(Answer {
                id: None,
                reply: Reply::Fault(Fault::Full { clients: 2 }),
            })
        );
        assert_eq!(raw_line(&mut reader), None, "hung up after full fault");

        drop(first);
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut admitted = false;
        while Instant::now() < deadline {
            if let Ok(mut replacement) = Dialed::dial(folder.path()) {
                if matches!(replacement.ask(&Request::State), Ok(Reply::State(_))) {
                    admitted = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(admitted, "slot freed once first client disconnected");

        drop(second);
        quit_and_join(folder.path(), handle);
    }

    #[test]
    fn screenshots_carry_png_pixels_or_typed_faults_and_ctl_keeps_them_whole() {
        // 1. Undrawn when nothing draws, and ctl leaves existing output file intact.
        let folder = session_dir();
        let (_, handle) = start_socket(folder.path(), Limits::DEFAULT, None);
        let disk = Disk::default();
        let shot_path = folder.path().join("shot.png");
        fs::write(&shot_path, b"prior contents").expect("seed file");

        let ctl_shot = parse_ctl(&["screenshot", "--out", shot_path.to_str().expect("utf8")]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = ctl::ask_to(&disk, folder.path(), &ctl_shot, &mut out, &mut err);
        assert_eq!(outcome, Outcome::Refused);
        assert_eq!(outcome.code(), 1);
        assert_eq!(
            reply::decode(out.trim_ascii()),
            Ok(Answer {
                id: None,
                reply: Reply::Fault(Fault::Undrawn),
            })
        );
        assert_eq!(fs::read(&shot_path).expect("read"), b"prior contents");
        quit_and_join(folder.path(), handle);

        // 2. Typed Unpainted variants and real RGBA image through MockDraw + ctl.
        let folder2 = session_dir();
        let pixels = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 128,
        ];
        let image = Image {
            width: 2,
            height: 2,
            rgba: pixels.clone(),
        };
        let (draw, scripted) = MockDraw::of(Ok(image.clone()));
        let (_, handle2) = start_socket(folder2.path(), Limits::DEFAULT, Some(draw));

        let mut client = Dialed::dial(folder2.path()).expect("dial");
        for (driver_why, wire_why) in [
            (Unpainted::Unavailable, WireUnpainted::Unavailable),
            (Unpainted::OutOfMemory, WireUnpainted::OutOfMemory),
            (Unpainted::Refused, WireUnpainted::Refused),
            (Unpainted::TimedOut, WireUnpainted::TimedOut),
            (Unpainted::TooLarge, WireUnpainted::TooLarge),
        ] {
            *scripted.lock().unwrap() = Err(driver_why);
            assert_eq!(
                client.ask(&Request::Screenshot),
                Ok(Reply::Fault(Fault::Unpainted { reason: wire_why }))
            );
        }

        *scripted.lock().unwrap() = Ok(image);
        let out_path = folder2.path().join("captured.png");
        let ctl_save = parse_ctl(&["screenshot", "--out", out_path.to_str().expect("utf8")]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = ctl::ask_to(&disk, folder2.path(), &ctl_save, &mut out, &mut err);
        assert_eq!(outcome, Outcome::Done);
        assert!(out.is_empty(), "saving --out prints nothing to stdout");
        assert!(err.is_empty(), "no stderr on success");

        let saved = fs::read(&out_path).expect("saved png");
        let decoder = png::Decoder::new(Cursor::new(saved));
        let mut reader = decoder.read_info().expect("valid png");
        let mut decoded = vec![0; reader.output_buffer_size().unwrap_or(0)];
        let info = reader.next_frame(&mut decoded).expect("frame");
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(decoded, pixels);

        // ctl keys prints JSON state and exits 0.
        let ctl_keys = parse_ctl(&["keys", "Cmd+z"]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = ctl::ask_to(&disk, folder2.path(), &ctl_keys, &mut out, &mut err);
        assert_eq!(outcome, Outcome::Done);
        let Answer { reply, .. } = reply::decode(out.trim_ascii()).expect("ctl json");
        let Reply::State(state) = reply else {
            panic!("expected state, got {reply:?}");
        };
        assert_eq!(state.status.as_deref(), Some("Nothing to undo"));

        drop(client);
        quit_and_join(folder2.path(), handle2);
    }

    #[test]
    fn mcp_drives_the_editor_over_the_session_socket_in_current_and_earlier_revisions() {
        let folder = session_dir();
        let image = Image {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        let (draw, _) = MockDraw::of(Ok(image));
        let (_, handle) = start_socket(folder.path(), Limits::DEFAULT, Some(draw));

        // 1. Current revision (2026-07-28): server/discover, tools/list, keys, screenshot.
        let meta = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;
        let modern_script = format!(
            concat!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{{{meta}}}}}"#,
                "\n",
                r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{{{meta}}}}}"#,
                "\n",
                r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"keys","arguments":{{"keys":"Cmd+z"}},{meta}}}}}"#,
                "\n",
                r#"{{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{{"name":"screenshot","arguments":{{}},{meta}}}}}"#,
                "\n",
            ),
            meta = meta
        );
        let mut session = mcp::Session::new(folder.path().to_owned());
        let mut out = Vec::new();
        mcp::serve(
            &mut Cursor::new(modern_script.as_bytes()),
            &mut out,
            &mut session,
        )
        .expect("serve modern mcp");
        let text = String::from_utf8(out).expect("utf8");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].contains(r#""supportedVersions":["2026-07-28"]"#));
        assert!(lines[1].contains(r#""name":"screenshot""#));
        assert!(lines[2].contains(r#""isError":false"#));
        assert!(lines[2].contains("Nothing to undo"));
        assert!(lines[3].contains(r#""type":"image""#));
        assert!(lines[3].contains(r#""mimeType":"image/png""#));
        assert!(lines[3].contains("iVBORw0KGgo")); // Base64 PNG header

        // 2. Earlier revision (2025-11-25): initialize -> notifications/initialized -> ping -> tools/call.
        let earlier_script = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"run","arguments":{"command":"undo"}}}"#,
            "\n",
        );
        let mut session2 = mcp::Session::new(folder.path().to_owned());
        let mut out2 = Vec::new();
        mcp::serve(
            &mut Cursor::new(earlier_script.as_bytes()),
            &mut out2,
            &mut session2,
        )
        .expect("serve earlier mcp");
        let text2 = String::from_utf8(out2).expect("utf8");
        let lines2: Vec<&str> = text2.lines().collect();
        assert_eq!(lines2.len(), 3, "notification produces no reply");
        assert!(lines2[0].contains(r#""protocolVersion":"2025-11-25""#));
        assert!(lines2[1].contains(r#""id":2"#));
        assert!(lines2[2].contains(r#""isError":false"#));
        assert!(lines2[2].contains("Nothing to undo"));

        quit_and_join(folder.path(), handle);
    }

    #[test]
    fn socket_is_removed_when_unwinding_from_a_panic() {
        let folder = session_dir();
        let socket = std::panic::catch_unwind(|| {
            let connection =
                Connection::open(Limits::DEFAULT, Some(folder.path()), None).expect("open");
            let socket = connection.socket().expect("path").to_owned();
            assert!(socket.exists());
            panic!("simulated panic while socket is open: {}", socket.display());
        });
        assert!(socket.is_err());
        let expected = folder.path().join("control.sock");
        assert!(!expected.exists(), "socket must be removed on unwind");
    }

    #[test]
    fn dial_and_ctl_report_full_fault_and_too_long_socket_path() {
        let folder = session_dir();
        let limits = Limits {
            clients: 1,
            in_flight: in_flight(4),
            write_timeout: Duration::from_secs(2),
        };
        let (_, handle) = start_socket(folder.path(), limits, None);

        let held = Dialed::dial(folder.path()).expect("first client fills the cap");

        // Dialed::ask must surface Fault::Full even after the server shuts down on hang-up.
        let mut second = Dialed::dial(folder.path()).expect("dial gets greeting");
        assert_eq!(
            second.ask(&Request::State),
            Ok(Reply::Fault(Fault::Full { clients: 1 }))
        );

        // ctl::ask_to must print the JSON fault and return Outcome::Refused (exit code 1).
        let disk = Disk::default();
        let ctl_state = parse_ctl(&["state"]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = ctl::ask_to(&disk, folder.path(), &ctl_state, &mut out, &mut err);
        assert_eq!(outcome, Outcome::Refused);
        assert_eq!(outcome.code(), 1);
        assert!(
            err.is_empty(),
            "unexpected stderr: {}",
            String::from_utf8_lossy(&err)
        );
        assert_eq!(
            reply::decode(out.trim_ascii()),
            Ok(Answer {
                id: None,
                reply: Reply::Fault(Fault::Full { clients: 1 }),
            })
        );

        // Overlong socket path is refused before connect with Undialed::TooLong.
        let deep = folder.path().join("x".repeat(120));
        assert!(matches!(Dialed::dial(&deep), Err(Undialed::TooLong { .. })));

        drop(held);
        quit_and_join(folder.path(), handle);
    }

    #[test]
    fn a_reader_unwind_on_an_unimplemented_request_frees_the_client_slot() {
        let folder = session_dir();
        let limits = Limits {
            clients: 1,
            in_flight: in_flight(4),
            write_timeout: Duration::from_secs(2),
        };
        let (socket, handle) = start_socket(folder.path(), limits, None);

        // Trigger the todo!() in Request::Change on the reader thread, then close.
        let mut stream = UnixStream::connect(&socket).expect("connect");
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        let greeting = raw_line(&mut reader).expect("greeting");
        assert_eq!(reply::greeted(&greeting), Ok(()));
        stream
            .write_all(b"{\"request\":\"change\",\"expecting\":1,\"change\":{}}\n")
            .expect("write change");
        stream.flush().expect("flush");
        drop(reader);
        drop(stream);

        // The single client slot must recover cleanly so the next client succeeds.
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut recovered = false;
        while Instant::now() < deadline {
            if let Ok(mut client) = Dialed::dial(folder.path()) {
                if matches!(client.ask(&Request::State), Ok(Reply::State(_))) {
                    recovered = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(recovered, "client slot leaked after reader unwind");

        quit_and_join(folder.path(), handle);
    }

    #[test]
    fn stdio_does_not_count_toward_the_socket_client_cap() {
        let folder = session_dir();
        let release = Arc::new((Mutex::new((false, false)), Condvar::new()));
        let stdio = Stdio {
            input: Box::new(PreArrivedRead {
                first: None,
                state: Arc::clone(&release),
            }),
            output: Box::new(SharedBuffer::default()),
        };
        let limits = Limits {
            clients: 1,
            in_flight: in_flight(4),
            write_timeout: Duration::from_secs(2),
        };
        let connection =
            Connection::open(limits, Some(folder.path()), Some(stdio)).expect("open both");
        let handle = thread::spawn(move || serve_control(editor(), None, connection));

        // Even with --stdio active and clients == 1, one socket client is admitted.
        let mut first = Dialed::dial(folder.path()).expect("dial first socket client");
        assert!(matches!(first.ask(&Request::State), Ok(Reply::State(_))));

        // A second concurrent socket client exceeds clients == 1 and gets Fault::Full.
        let mut second = Dialed::dial(folder.path()).expect("dial second socket client");
        assert_eq!(
            second.ask(&Request::State),
            Ok(Reply::Fault(Fault::Full { clients: 1 }))
        );

        {
            let (lock, condvar) = &*release;
            let mut guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.1 = true;
            condvar.notify_all();
        }
        drop(first);
        quit_and_join(folder.path(), handle);
    }
}
