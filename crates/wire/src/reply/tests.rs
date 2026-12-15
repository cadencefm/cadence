use super::*;
use crate::fault::Unpainted;
use crate::MAX_REPLY_LINE;
use cadence_playback::link;
use cadence_session::Session;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_testkit::{arranged, Nowhere};

fn session() -> Session {
    let (near, _far) = link::open();
    Session::new(arranged(), GrooveBank::empty(), near, Box::new(Nowhere))
}

const SCREEN: Size = Size {
    width: 1440.0,
    height: 900.0,
};

#[test]
fn a_new_session_is_told_as_its_song_its_tiles_and_nothing_else() {
    let session = session();
    let mut workspace = Workspace::new(&session);
    workspace.lay_out(&[LensKind::Score, LensKind::Mixer]);
    let told = state(&session, &workspace, SCREEN);
    let line = encode(Some(&Id::Number(1)), &Reply::State(told));
    let version = session.document().version().get();
    assert_eq!(
        line,
        format!(
            concat!(
                r#"{{"id":1,"state":{{"song":{{"path":null,"revision":0,"version":{},"dirty":false,"#,
                r#""undo":0,"redo":0,"trials":0}},"transport":{{"playing":false,"playhead":null}},"#,
                r#""viewport":{{"width":1440.0,"height":900.0}},"#,
                r#""tiles":[{{"tile":1,"lens":"score","focused":true}},{{"tile":2,"lens":"mixer","focused":false}}],"#,
                r#""subject":{{"item":null,"rack":null}},"overlays":[],"held":false,"status":null}}}}"#
            ),
            version
        )
    );
}

fn every_reply() -> Vec<Reply> {
    let session = session();
    let workspace = Workspace::new(&session);
    let told = state(&session, &workspace, SCREEN);
    let mut busy = told.clone();
    busy.song.path = Some("/songs/a \"b\" é.cadence".into());
    busy.transport = Transport {
        playing: true,
        playhead: Some(96),
    };
    busy.subject = Subject {
        item: Some(7),
        rack: Some(u64::MAX),
    };
    busy.overlays = vec!["presets".into()];
    busy.held = true;
    busy.status = Some("Nothing to undo".into());
    let png: Vec<u8> = (0..=255).collect();
    let screenshot = Screenshot {
        width: 2880,
        height: 1800,
        points: SCREEN,
        png,
    };
    let at = || "keys[3]".to_owned();
    vec![
        Reply::State(told.clone()),
        Reply::State(busy),
        Reply::Stale(told),
        Reply::Screenshot(screenshot),
        Reply::Fault(Fault::ShiftedCharacter { at: at() }),
        Reply::Fault(Fault::WrongType {
            at: at(),
            expected: crate::fault::Expected::IntegerOrString,
        }),
        Reply::Fault(Fault::Undrawn),
        Reply::Fault(Fault::Unpainted {
            reason: Unpainted::Unavailable,
        }),
        Reply::Fault(Fault::Unpainted {
            reason: Unpainted::OutOfMemory,
        }),
        Reply::Fault(Fault::Unpainted {
            reason: Unpainted::Refused,
        }),
        Reply::Fault(Fault::Unpainted {
            reason: Unpainted::TimedOut,
        }),
        Reply::Fault(Fault::Unpainted {
            reason: Unpainted::TooLarge,
        }),
        Reply::Fault(Fault::ScreenshotTooLarge {
            bytes: 40 << 20,
            limit: crate::MAX_SCREENSHOT_BYTES,
        }),
        Reply::Fault(Fault::Unencoded),
        Reply::Fault(Fault::Full { clients: 8 }),
        Reply::Fault(Fault::Syntax { column: 3 }),
    ]
}

#[test]
fn every_reply_the_editor_writes_is_the_reply_a_client_reads() {
    let ids = [None, Some(Id::Number(-4)), Some(Id::Text("é".into()))];
    for reply in every_reply() {
        for id in &ids {
            let line = encode(id.as_ref(), &reply);
            assert!(!line.contains('\n'), "{line}");
            let answer = Answer {
                id: id.clone(),
                reply: reply.clone(),
            };
            assert_eq!(decode(line.as_bytes()), Ok(answer), "{line}");
        }
    }
}

#[test]
fn a_fault_says_its_kind_then_where() {
    let fault = Reply::Fault(Fault::UnknownKey {
        at: "keys[1]".into(),
    });
    assert_eq!(
        encode(Some(&Id::Text("k".into())), &fault),
        r#"{"id":"k","fault":{"kind":"unknown_key","at":"keys[1]"}}"#
    );
    let fault = Reply::Fault(Fault::LineTooLong { limit: 65536 });
    assert_eq!(
        encode(None, &fault),
        r#"{"fault":{"kind":"line_too_long","limit":65536}}"#
    );
}

#[test]
fn why_a_frame_was_not_painted_is_one_name_for_each_reason() {
    let named = |reason: Unpainted| match reason {
        Unpainted::Unavailable => "unavailable",
        Unpainted::OutOfMemory => "out_of_memory",
        Unpainted::Refused => "refused",
        Unpainted::TimedOut => "timed_out",
        Unpainted::TooLarge => "too_large",
    };
    for reason in Unpainted::ALL {
        let reply = Reply::Fault(Fault::Unpainted { reason });
        let line = encode(None, &reply);
        let expected = format!(
            r#"{{"fault":{{"kind":"unpainted","reason":"{}"}}}}"#,
            named(reason)
        );
        assert_eq!(line, expected);
        assert_eq!(decode(line.as_bytes()), Ok(Answer { id: None, reply }));
    }
    let unknown = br#"{"fault":{"kind":"unpainted","reason":"the adapter said no"}}"#;
    assert_eq!(decode(unknown), Err(Unheard::Malformed));
}

#[test]
fn a_screenshot_carries_its_png_in_base64_and_the_largest_fits_a_reply_line() {
    let screenshot = |png: Vec<u8>| {
        Reply::Screenshot(Screenshot {
            width: 2,
            height: 1,
            points: Size {
                width: 1.0,
                height: 0.5,
            },
            png,
        })
    };
    assert_eq!(
        encode(None, &screenshot(b"PNG!".to_vec())),
        r#"{"screenshot":{"width":2,"height":1,"points":{"width":1.0,"height":0.5},"png":"UE5HIQ=="}}"#
    );
    let largest = encode(None, &screenshot(vec![0; crate::MAX_SCREENSHOT_BYTES]));
    assert!(largest.len() <= MAX_REPLY_LINE, "{}", largest.len());
    let oversized = encode(None, &screenshot(vec![0; crate::MAX_SCREENSHOT_BYTES + 1]));
    assert!(oversized.len() <= MAX_REPLY_LINE);
    assert_eq!(decode(oversized.as_bytes()), Err(Unheard::Malformed));
}

#[test]
fn a_line_that_is_not_a_reply_is_not_heard_as_one() {
    let lines: [&[u8]; 11] = [
        b"",
        b"[]",
        br#"{"state":{}}"#,
        br#"{"fault":{"kind":"dance"}}"#,
        br#"{"fault":{"kind":"undrawn","extra":1}}"#,
        br#"{"id":1,"id":2,"fault":{"kind":"undrawn"}}"#,
        br#"{"fault":{"kind":"undrawn","kind":"undrawn"}}"#,
        br#"{"id":1.5,"fault":{"kind":"undrawn"}}"#,
        br#"{"fault":{"kind":"undrawn"},"stale":{}}"#,
        br#"{"screenshot":{"width":1,"height":1,"points":{"width":1e39,"height":1.0},"png":"UE5HIQ=="}}"#,
        br#"{"screenshot":{"width":1,"height":1,"points":{"width":1.0,"height":1.0},"png":"UE5HIQ==","extra":true}}"#,
    ];
    for line in lines {
        assert_eq!(
            decode(line),
            Err(Unheard::Malformed),
            "{}",
            String::from_utf8_lossy(line)
        );
    }
}

#[test]
fn the_greeting_names_the_protocol_and_its_version() {
    assert_eq!(greeting(), r#"{"protocol":"cadence","version":1}"#);
    assert_eq!(greeted(greeting().as_bytes()), Ok(()));
    let later = br#"{"protocol":"cadence","version":2}"#;
    let version = Unheard::Version {
        protocol: "cadence".into(),
        version: 2,
    };
    assert_eq!(greeted(later), Err(version));
    assert_eq!(greeted(br#"{"jsonrpc":"2.0"}"#), Err(Unheard::Malformed));
    assert_eq!(
        greeted(br#"{"protocol":"cadence","version":1,"extra":true}"#),
        Err(Unheard::Malformed)
    );
    assert_eq!(
        greeted(br#"{"protocol":"cadence","version":1,"version":1}"#),
        Err(Unheard::Malformed)
    );
}
