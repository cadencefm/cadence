use super::*;
use crate::{MAX_KEYS, MAX_KEY_TEXT, MAX_REQUEST_LINE};
use cadence_view::input::Key;
use std::time::{Duration, Instant};

/// A sequence of numbers that is the same on every run, so that a failure is found
/// again by running the test again.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn chance(&mut self) -> bool {
        self.next() & 1 == 0
    }

    /// A position to a sixteenth of a point, which every float writes and reads back.
    fn position(&mut self) -> f32 {
        (self.below(64_000) as f32 - 32_000.0) / 16.0
    }

    fn modifiers(&mut self) -> Modifiers {
        Modifiers {
            shift: self.chance(),
            alt: self.chance(),
            command: self.chance(),
        }
    }

    fn byte(&mut self) -> U7 {
        U7::new(self.below(128) as u8).unwrap_or(U7::MAX)
    }

    fn chord(&mut self) -> Chord {
        let characters = ['a', 'z', 'A', '?', '+', ' ', 'é', '\u{a0}'];
        let named = [Key::Enter, Key::Tab, Key::Home, Key::PageDown, Key::F(7)];
        let mut modifiers = self.modifiers();
        let key = if self.chance() {
            Key::Char(characters[self.below(characters.len() as u64) as usize])
        } else {
            named[self.below(named.len() as u64) as usize]
        };
        if matches!(key, Key::Char(_)) && !modifiers.command && !modifiers.alt {
            modifiers.shift = false;
        }
        Chord { key, modifiers }
    }

    fn id(&mut self) -> Option<Id> {
        match self.below(3) {
            0 => None,
            1 => Some(Id::Number(self.next() as i64)),
            _ => Some(Id::Text(format!("call-{}", self.below(1000)))),
        }
    }

    fn request(&mut self) -> Request {
        let phases = [Phase::Press, Phase::Move, Phase::Release, Phase::Cancel];
        let at = |dice: &mut Self| Point {
            x: dice.position(),
            y: dice.position(),
        };
        match self.below(9) {
            0 => Request::State,
            1 => Request::Screenshot,
            2 => {
                let presses = 1 + self.below(12) as usize;
                Request::Keys((0..presses).map(|_| self.chord()).collect())
            }
            3 => Request::Pointer(PointerEvent {
                phase: phases[self.below(4) as usize],
                at: at(self),
                modifiers: self.modifiers(),
            }),
            4 => Request::Scroll(Scroll {
                at: at(self),
                by: Offset {
                    x: self.position(),
                    y: self.position(),
                },
                modifiers: self.modifiers(),
            }),
            5 => Request::Pinch(Pinch {
                at: at(self),
                by: (1 + self.below(4_000)) as f32 / 1_024.0,
                modifiers: self.modifiers(),
            }),
            6 => Request::Controller(match self.below(3) {
                0 => ControllerEvent::NoteOn {
                    note: self.byte().into(),
                    velocity: self.byte(),
                },
                1 => ControllerEvent::NoteOff {
                    note: self.byte().into(),
                },
                _ => ControllerEvent::Control {
                    number: self.byte(),
                    value: self.byte(),
                },
            }),
            _ => {
                let all = Command::ALL;
                Request::Run(all[self.below(all.len() as u64) as usize])
            }
        }
    }
}

fn refused(line: &str) -> Fault {
    decode(line.as_bytes()).expect_err(line).fault
}

#[test]
fn every_request_a_client_writes_is_the_request_the_editor_reads() {
    let mut dice = Dice(0x00c0_ffee);
    for _ in 0..5_000 {
        let (id, request) = (dice.id(), dice.request());
        let line = encode(id.as_ref(), &request);
        assert!(line.len() <= MAX_REQUEST_LINE);
        assert!(!line.contains('\n'), "{line}");
        assert_eq!(decode(line.as_bytes()), Ok(Asked { id, request }), "{line}");
    }
}

#[test]
fn the_id_comes_first_then_what_is_asked_then_its_fields() {
    let press = Request::Pointer(PointerEvent {
        phase: Phase::Press,
        at: Point { x: 120.0, y: 340.5 },
        modifiers: Modifiers {
            command: true,
            shift: true,
            alt: false,
        },
    });
    assert_eq!(
        encode(Some(&Id::Number(3)), &press),
        r#"{"id":3,"request":"pointer","phase":"press","x":120.0,"y":340.5,"modifiers":"Cmd+Shift"}"#
    );
    let undo = Request::Run(Command::Undo);
    assert_eq!(
        encode(Some(&Id::Text("a".into())), &undo),
        r#"{"id":"a","request":"run","command":"undo"}"#
    );
    assert_eq!(encode(None, &Request::State), r#"{"request":"state"}"#);
}

#[test]
fn a_request_is_read_from_its_fields_in_any_order_and_whole_numbers_are_numbers() {
    let line = r#"{"y":2,"x":1,"phase":"move","request":"pointer","id":null}"#;
    let expected = Request::Pointer(PointerEvent {
        phase: Phase::Move,
        at: Point { x: 1.0, y: 2.0 },
        modifiers: Modifiers::default(),
    });
    let asked = Asked {
        id: None,
        request: expected,
    };
    assert_eq!(decode(line.as_bytes()), Ok(asked));
    let note = r#"{"request":"controller","message":"note_off","note":127}"#;
    let off = ControllerEvent::NoteOff {
        note: U7::MAX.into(),
    };
    assert_eq!(
        decode(note.as_bytes()).map(|asked| asked.request),
        Ok(Request::Controller(off))
    );
}

#[test]
fn a_fault_names_what_was_wrong_and_where() {
    let at = |at: &str| at.to_owned();
    let cases = [
        (r#"[1]"#, Fault::NotAnObject),
        (r#"{"request":"state""#, Fault::Syntax { column: 18 }),
        (r#"{"id":1}"#, Fault::MissingField { at: at("request") }),
        (
            r#"{"request":"dance"}"#,
            Fault::UnknownName { at: at("request") },
        ),
        (r#"{"request":7}"#, json::wrong("request", Expected::String)),
        (
            r#"{"request":"state","request":"state"}"#,
            Fault::RepeatedField { at: at("request") },
        ),
        (
            r#"{"id":1,"id":2,"request":"state"}"#,
            Fault::RepeatedField { at: at("id") },
        ),
        (
            r#"{"id":1.5,"request":"state"}"#,
            json::wrong("id", Expected::IntegerOrString),
        ),
        (
            r#"{"id":9223372036854775808,"request":"state"}"#,
            Fault::OutOfRange { at: at("id") },
        ),
        (
            r#"{"request":"state","verbose":true}"#,
            Fault::UnknownField { at: at("verbose") },
        ),
        (
            r#"{"request":"keys"}"#,
            Fault::MissingField { at: at("keys") },
        ),
        (
            r#"{"request":"keys","keys":"a","keys":"b"}"#,
            Fault::RepeatedField { at: at("keys") },
        ),
        (
            r#"{"request":"keys","keys":"a Hyper+b"}"#,
            Fault::UnknownKey { at: at("keys[1]") },
        ),
        (
            r#"{"request":"keys","keys":""}"#,
            Fault::NoKeys { at: at("keys") },
        ),
        (
            r#"{"request":"pointer","phase":"hover","x":0,"y":0}"#,
            Fault::UnknownName { at: at("phase") },
        ),
        (
            r#"{"request":"pointer","phase":"press","x":0}"#,
            Fault::MissingField { at: at("y") },
        ),
        (
            r#"{"request":"pointer","phase":"press","x":"0","y":0}"#,
            json::wrong("x", Expected::Number),
        ),
        (
            r#"{"request":"pointer","phase":"press","x":1e39,"y":0}"#,
            Fault::OutOfRange { at: at("x") },
        ),
        (
            r#"{"request":"pointer","phase":"press","x":0,"y":0,"modifiers":"Ctrl"}"#,
            Fault::UnknownModifier {
                at: at("modifiers"),
            },
        ),
        (
            r#"{"request":"scroll","x":0,"y":0,"dx":0,"dy":-1e400}"#,
            Fault::Syntax { column: 50 },
        ),
        (
            r#"{"request":"pinch","x":0,"y":0,"by":0}"#,
            Fault::OutOfRange { at: at("by") },
        ),
        (
            r#"{"request":"pinch","x":0,"y":0,"by":-2}"#,
            Fault::OutOfRange { at: at("by") },
        ),
        (
            r#"{"request":"controller","message":"note_on","note":128,"velocity":1}"#,
            Fault::OutOfRange { at: at("note") },
        ),
        (
            r#"{"request":"controller","message":"note_on","note":60,"velocity":1.0}"#,
            json::wrong("velocity", Expected::Integer),
        ),
        (
            r#"{"request":"controller","message":"note_off","note":60,"velocity":1}"#,
            Fault::UnknownField { at: at("velocity") },
        ),
        (
            r#"{"request":"controller","message":"control","number":-1,"value":1}"#,
            Fault::OutOfRange { at: at("number") },
        ),
        (
            r#"{"request":"controller","message":"sysex"}"#,
            Fault::UnknownName { at: at("message") },
        ),
        (
            r#"{"request":"run","command":"Undo"}"#,
            Fault::UnknownName { at: at("command") },
        ),
        (
            r#"{"request":"change"}"#,
            Fault::MissingField {
                at: at("expecting"),
            },
        ),
        (
            r#"{"request":"change","expecting":"v1","change":{}}"#,
            json::wrong("expecting", Expected::Integer),
        ),
        (
            r#"{"request":"change","expecting":-1,"change":{}}"#,
            Fault::OutOfRange {
                at: at("expecting"),
            },
        ),
    ];
    for (line, fault) in cases {
        assert_eq!(refused(line), fault, "{line}");
    }
}

#[test]
fn a_fault_carries_the_id_once_the_id_could_be_read() {
    let line = br#"{"id":"x","request":"run","command":"dance"}"#;
    assert_eq!(
        decode(line).map_err(|refused| refused.id),
        Err(Some(Id::Text("x".into())))
    );
    let line = br#"{"id":[1],"request":"state"}"#;
    assert_eq!(decode(line).map_err(|refused| refused.id), Err(None));
    let line = br#"{"id":4,"request":"state""#;
    assert_eq!(decode(line).map_err(|refused| refused.id), Err(None));
}

#[test]
fn every_length_has_a_bound() {
    let long = format!(
        r#"{{"request":"state","pad":"{}"}}"#,
        "x".repeat(MAX_REQUEST_LINE)
    );
    let limit = MAX_REQUEST_LINE;
    assert_eq!(refused(&long), Fault::LineTooLong { limit });
    let id = format!(r#"{{"id":"{}","request":"state"}}"#, "x".repeat(MAX_ID + 1));
    let limit = MAX_ID;
    assert_eq!(
        refused(&id),
        Fault::TooLong {
            at: "id".into(),
            limit
        }
    );
    let keys = format!(
        r#"{{"request":"keys","keys":"{}"}}"#,
        " ".repeat(MAX_KEY_TEXT + 1)
    );
    let limit = MAX_KEY_TEXT;
    assert_eq!(
        refused(&keys),
        Fault::TooLong {
            at: "keys".into(),
            limit
        }
    );
    let every = vec!["Cmd+Alt+Shift+Backspace"; MAX_KEYS].join(" ");
    let line = format!(
        r#"{{"id":"{}","request":"keys","keys":"{every}"}}"#,
        "x".repeat(MAX_ID)
    );
    assert!(line.len() * 5 < MAX_REQUEST_LINE, "{}", line.len());
    assert!(every.len() <= MAX_KEY_TEXT);
    assert!(decode(line.as_bytes()).is_ok());
}

#[test]
fn bytes_of_any_kind_are_answered_without_stopping() {
    let mut dice = Dice(0x5eed);
    let valid: Vec<String> = (0..64)
        .map(|_| encode(dice.id().as_ref(), &dice.request()))
        .collect();
    let alphabet = br#"{}[]",:0123456789.-+eE truefalsnul\"idrequstkyspoh"#;
    for round in 0..20_000 {
        let line: Vec<u8> = match round % 3 {
            // Bytes of every value.
            0 => (0..dice.below(200)).map(|_| dice.next() as u8).collect(),
            // Bytes that are mostly what JSON is made of.
            1 => (0..dice.below(200))
                .map(|_| alphabet[dice.below(alphabet.len() as u64) as usize])
                .collect(),
            // A request with some of its bytes changed, cut short, or repeated.
            _ => {
                let mut line = valid[dice.below(valid.len() as u64) as usize]
                    .clone()
                    .into_bytes();
                for _ in 0..1 + dice.below(4) {
                    let at = dice.below(line.len() as u64) as usize;
                    match dice.below(3) {
                        0 => line[at] = alphabet[dice.below(alphabet.len() as u64) as usize],
                        1 => line.truncate(at),
                        _ => line.extend_from_within(at..),
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                line
            }
        };
        if let Ok(Asked { request, .. }) = decode(&line) {
            let again = encode(None, &request);
            assert_eq!(
                decode(again.as_bytes()).map(|asked| asked.request),
                Ok(request)
            );
        }
    }
}

#[test]
fn a_line_is_read_in_time_in_proportion_to_its_length() {
    let fill = |unit: &str, before: &str, after: &str| {
        let room = MAX_REQUEST_LINE - before.len() - after.len();
        let body = unit.repeat(room / unit.len());
        format!("{before}{body}{after}").into_bytes()
    };
    let worst = [
        fill(r#""a":0,"#, r#"{"request":"state","#, r#""z":0}"#),
        fill(r#""id":0,"#, "{", r#""request":"state"}"#),
        fill("[", "", ""),
        fill(r#"{"a":"#, "", ""),
        fill(r#"é"#, r#"{"request":"keys","keys":""#, r#""}"#),
        fill("+", r#"{"request":"keys","keys":"Cmd"#, r#"a"}"#),
        fill("Cmd+", r#"{"request":"keys","keys":""#, r#"a"}"#),
        fill("a ", r#"{"request":"keys","keys":""#, r#""}"#),
        fill("F", r#"{"request":"keys","keys":""#, r#"1"}"#),
        fill("0", r#"{"request":"pinch","x":0,"y":0,"by":1."#, "}"),
        fill(" ", r#"{"request":"state""#, "}"),
    ];
    let started = Instant::now();
    for line in &worst {
        assert!(line.len() <= MAX_REQUEST_LINE);
        let _ = decode(line);
    }
    // A line read in time that grows with the square of its length takes minutes at
    // this length; one read in proportion takes milliseconds.
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}
