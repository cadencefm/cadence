use super::*;
use cadence_view::input::Key;
use std::path::Path;

fn parsed(line: &[&str]) -> Cli {
    match Cli::try_parse_from(line) {
        Ok(cli) => cli,
        Err(error) => panic!("{line:?}: {error}"),
    }
}

fn ctl(line: &[&str]) -> CtlRequest {
    let whole: Vec<&str> = ["cadence", "ctl"].iter().chain(line).copied().collect();
    match parsed(&whole).asked {
        Some(Asked::Ctl(ctl)) => ctl.request,
        asked => panic!("{line:?} asked {asked:?}"),
    }
}

#[test]
fn a_render_names_a_song_and_a_file_and_may_name_a_rate_and_a_folder() {
    let cli = parsed(&["cadence", "render", "song.json", "out.wav"]);
    let Some(Asked::Render(render)) = cli.asked else {
        panic!("a render was asked for");
    };
    assert_eq!(render.song, Path::new("song.json"));
    assert_eq!(render.out, Path::new("out.wav"));
    assert_eq!((render.rate, cli.data), (48_000, None));

    let cli = parsed(&[
        "cadence", "render", "a", "b", "--rate", "96000", "--data", "kept",
    ]);
    let Some(Asked::Render(render)) = cli.asked else {
        panic!("a render was asked for");
    };
    assert_eq!(render.rate, 96_000);
    assert_eq!(cli.data.as_deref(), Some(Path::new("kept")));
    assert!(Cli::try_parse_from(["cadence", "render", "song.json"]).is_err());
    assert!(Cli::try_parse_from(["cadence", "render", "a", "b", "--rate", "fast"]).is_err());
}

#[test]
fn with_nothing_asked_for_the_editor_opens_reachable_as_it_was_asked_to_be() {
    let edit = |line: &[&str]| parsed(line).edit().map_err(|error| error.kind());
    let folder = Some(PathBuf::from("s"));
    #[cfg(feature = "gui")]
    {
        assert_eq!(edit(&["cadence"]), Ok(Edit::Windowed(None)));
        let socket = Listen::Socket { folder: None };
        assert_eq!(
            edit(&["cadence", "--ctl"]),
            Ok(Edit::Windowed(Some(socket)))
        );
    }
    let both = Listen::Both {
        folder: folder.clone(),
    };
    let line = [
        "cadence",
        "--headless",
        "--ctl",
        "--stdio",
        "--session-dir",
        "s",
    ];
    assert_eq!(edit(&line), Ok(Edit::Headless(both)));
    let stdio = Ok(Edit::Headless(Listen::Stdio));
    assert_eq!(edit(&["cadence", "--headless", "--stdio"]), stdio);
    let socket = Listen::Socket { folder };
    let line = ["cadence", "--headless", "--ctl", "--session-dir", "s"];
    assert_eq!(edit(&line), Ok(Edit::Headless(socket)));
}

#[test]
fn an_editor_no_client_can_reach_and_no_window_shows_is_refused() {
    let refused = parsed(&["cadence", "--headless"])
        .edit()
        .map_err(|error| error.kind());
    assert_eq!(refused, Err(ErrorKind::MissingRequiredArgument));
    #[cfg(not(feature = "gui"))]
    assert!(parsed(&["cadence"]).edit().is_err());
    let unheard = Cli::try_parse_from(["cadence", "--headless", "--session-dir", "s"]);
    assert!(unheard.is_err(), "a folder is for a socket");
    assert!(Cli::try_parse_from(["cadence", "--ctl", "ctl", "state"]).is_err());
}

#[test]
fn a_control_request_is_read_from_readable_arguments() {
    assert!(matches!(ctl(&["state"]), CtlRequest::State));
    let CtlRequest::Keys { keys } = ctl(&["keys", "g f Cmd+Shift+z"]) else {
        panic!("keys");
    };
    let presses: Vec<Key> = keys.0.iter().map(|chord| chord.key).collect();
    assert_eq!(presses, [Key::Char('g'), Key::Char('f'), Key::Char('z')]);
    let CtlRequest::Pointer { phase, x, y, held } =
        ctl(&["pointer", "press", "120", "-3.5", "--modifiers", "Shift"])
    else {
        panic!("a pointer");
    };
    assert_eq!(
        (phase, x, y, held.modifiers.shift),
        (Phase::Press, 120.0, -3.5, true)
    );
    let CtlRequest::Drag { to, steps, .. } = ctl(&["drag", "1", "2", "--to", "30", "-40"]) else {
        panic!("a drag");
    };
    assert_eq!((to, steps), (vec![30.0, -40.0], 10));
    let CtlRequest::Run { command } = ctl(&["run", "undo"]) else {
        panic!("a command");
    };
    assert_eq!(command, Command::Undo);
    let CtlRequest::Controller(Midi::NoteOn { note, velocity }) =
        ctl(&["controller", "note-on", "60", "100"])
    else {
        panic!("a note");
    };
    assert_eq!((note.get(), velocity.get()), (60, 100));
    let CtlRequest::Controller(Midi::NoteOff { note }) = ctl(&["controller", "note-off", "60"])
    else {
        panic!("a note off");
    };
    assert_eq!(note.get(), 60);
    let CtlRequest::Scroll { x, y, dx, dy, .. } = ctl(&["scroll", "10", "20", "-5", "-40.5"])
    else {
        panic!("a scroll");
    };
    assert_eq!((x, y, dx, dy), (10.0, 20.0, -5.0, -40.5));
    let CtlRequest::Pinch { x, y, by, .. } = ctl(&["pinch", "10", "20", "1.25"]) else {
        panic!("a pinch");
    };
    assert_eq!((x, y, by), (10.0, 20.0, 1.25));
    let CtlRequest::Keys { keys } = ctl(&["keys", "- ="]) else {
        panic!("hyphen keys");
    };
    assert_eq!(keys.0.len(), 2);
    assert_eq!(keys.0[0].key, Key::Char('-'));
    let CtlRequest::Screenshot { out } = ctl(&["screenshot", "--out", "shot.png"]) else {
        panic!("a screenshot");
    };
    assert_eq!(out.as_deref(), Some(Path::new("shot.png")));
    let held = ctl(&["--session-dir", "s", "click", "1", "2"]);
    assert!(matches!(held, CtlRequest::Click { .. }));
    let help = Cli::try_parse_from(["cadence", "ctl", "keys", "--help"])
        .err()
        .map(|e| e.kind());
    assert_eq!(help, Some(ErrorKind::DisplayHelp));
}

#[test]
fn arguments_the_protocol_refuses_are_refused_before_anything_is_sent() {
    let refused = |line: &[&str]| {
        let whole: Vec<&str> = ["cadence", "ctl"].iter().chain(line).copied().collect();
        Cli::try_parse_from(whole)
            .err()
            .map(|error| error.to_string())
    };
    let shifted = refused(&["keys", "Shift+a"]).unwrap_or_default();
    assert!(
        shifted.contains(r#""kind":"shifted_character""#),
        "{shifted}"
    );
    assert!(refused(&["pointer", "hover", "1", "2"]).is_some());
    assert!(refused(&["pointer", "press", "inf", "2"]).is_some());
    assert!(refused(&["pointer", "press", "1", "2", "--modifiers", "Ctrl"]).is_some());
    assert!(refused(&["pinch", "1", "2", "0"]).is_some());
    assert!(refused(&["pinch", "1", "2", "-2"]).is_some());
    assert!(refused(&["controller", "note-on", "128", "1"]).is_some());
    assert!(refused(&["run", "dance"]).is_some_and(|said| said.contains("play_or_stop")));
    assert!(refused(&["drag", "1", "2"]).is_some());
}

#[test]
fn an_agent_is_served_for_a_session_named_or_the_users_own() {
    let cli = parsed(&["cadence", "mcp", "--session-dir", "s"]);
    let Some(Asked::Mcp(mcp)) = cli.asked else {
        panic!("a server was asked for");
    };
    assert_eq!(mcp.session_dir.as_deref(), Some(Path::new("s")));
    let Some(Asked::Mcp(mcp)) = parsed(&["cadence", "mcp"]).asked else {
        panic!("a server was asked for");
    };
    assert_eq!(mcp.session_dir, None);
}
