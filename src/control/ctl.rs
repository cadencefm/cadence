//! `cadence ctl`: one thing asked of an editor from a shell, its reply printed as a
//! line of JSON.
//!
//! A gesture a person thinks of as one, a click or a drag, is sent as the events it
//! is made of. The program ends with 0 when the editor did what was asked, 1 when it
//! answered with a fault or a stale state, and 2 when the editor could not be asked
//! or the screenshot file could not be kept.

use crate::cli::{CtlRequest, Held, Midi};
use cadence_playback::link::ControllerEvent;
use cadence_view::input::{Offset, Phase, Pinch, Point, PointerEvent, Scroll};
use cadence_wire::Request;

/// How the program ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The editor did what was asked.
    Done,
    /// The editor answered with a fault, or with a stale state.
    Refused,
    /// The editor could not be asked.
    Unasked,
    /// The editor answered with a screenshot, but the file could not be written.
    Unkept,
}

impl Outcome {
    /// The status the program exits with.
    pub const fn code(self) -> u8 {
        match self {
            Self::Done => 0,
            Self::Refused => 1,
            Self::Unasked | Self::Unkept => 2,
        }
    }
}

/// The requests a command line asks, in the order they are sent.
pub fn requests(asked: &CtlRequest) -> Vec<Request> {
    let pointer = |phase, x, y, held: &Held| {
        Request::Pointer(PointerEvent {
            phase,
            at: Point { x, y },
            modifiers: held.modifiers,
        })
    };
    match asked {
        CtlRequest::State => vec![Request::State],
        CtlRequest::Keys { keys } => vec![Request::Keys(keys.0.clone())],
        CtlRequest::Pointer { phase, x, y, held } => vec![pointer(*phase, *x, *y, held)],
        CtlRequest::Click { x, y, held } => {
            vec![
                pointer(Phase::Press, *x, *y, held),
                pointer(Phase::Release, *x, *y, held),
            ]
        }
        CtlRequest::Drag {
            x,
            y,
            to,
            steps,
            held,
        } => {
            let (to_x, to_y) = match to.as_slice() {
                [to_x, to_y] => (*to_x, *to_y),
                _ => (*x, *y),
            };
            let (x0, y0) = (f64::from(*x), f64::from(*y));
            let (x1, y1) = (f64::from(to_x), f64::from(to_y));
            let mut gesture = vec![pointer(Phase::Press, *x, *y, held)];
            for step in 1..=*steps {
                let along = f64::from(step) / f64::from(*steps);
                let at = (
                    (x0 + (x1 - x0) * along) as f32,
                    (y0 + (y1 - y0) * along) as f32,
                );
                gesture.push(pointer(Phase::Move, at.0, at.1, held));
            }
            gesture.push(pointer(Phase::Release, to_x, to_y, held));
            gesture
        }
        CtlRequest::Scroll { x, y, dx, dy, held } => vec![Request::Scroll(Scroll {
            at: Point { x: *x, y: *y },
            by: Offset { x: *dx, y: *dy },
            modifiers: held.modifiers,
        })],
        CtlRequest::Pinch { x, y, by, held } => vec![Request::Pinch(Pinch {
            at: Point { x: *x, y: *y },
            by: *by,
            modifiers: held.modifiers,
        })],
        CtlRequest::Controller(midi) => vec![Request::Controller(match *midi {
            Midi::NoteOn { note, velocity } => ControllerEvent::NoteOn {
                note: note.into(),
                velocity,
            },
            Midi::NoteOff { note } => ControllerEvent::NoteOff { note: note.into() },
            Midi::Control { number, value } => ControllerEvent::Control { number, value },
        })],
        CtlRequest::Run { command } => vec![Request::Run(*command)],
        CtlRequest::Screenshot { .. } => vec![Request::Screenshot],
    }
}

/// Asks the editor of the session in `folder` what the command line asks, prints the
/// reply to the last request, or to the first that was refused, and says how it went.
/// A screenshot asked to be kept is kept through `disk`, wholly or not at all, and
/// nothing is printed.
#[cfg(unix)]
pub fn ask(disk: &cadence_store::Disk, folder: &std::path::Path, ctl: &crate::cli::Ctl) -> Outcome {
    let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
    ask_to(disk, folder, ctl, &mut out, &mut err)
}

/// As [`ask`], writing replies to `out` and diagnostics to `err`.
#[cfg(unix)]
pub fn ask_to(
    disk: &cadence_store::Disk,
    folder: &std::path::Path,
    ctl: &crate::cli::Ctl,
    out: &mut impl std::io::Write,
    err: &mut impl std::io::Write,
) -> Outcome {
    use cadence_wire::{reply, Reply};
    let mut dialed = match super::dial::Dialed::dial(folder) {
        Ok(dialed) => dialed,
        Err(why) => {
            let _ = writeln!(err, "cadence ctl: {why}");
            return Outcome::Unasked;
        }
    };
    let mut last = None;
    for request in requests(&ctl.request) {
        match dialed.ask(&request) {
            Ok(reply @ (Reply::Fault(_) | Reply::Stale(_))) => {
                let _ = writeln!(out, "{}", reply::encode(None, &reply));
                return Outcome::Refused;
            }
            Ok(reply) => last = Some(reply),
            Err(why) => {
                let _ = writeln!(err, "cadence ctl: {why}");
                return Outcome::Unasked;
            }
        }
    }
    match (&ctl.request, last) {
        (CtlRequest::Screenshot { out: Some(path) }, Some(Reply::Screenshot(screenshot))) => {
            match disk.save_png(path, &screenshot.png) {
                Ok(()) => Outcome::Done,
                Err(why) => {
                    let _ = writeln!(err, "cadence ctl: {} was not kept: {why:?}", path.display());
                    Outcome::Unkept
                }
            }
        }
        (_, Some(reply)) => {
            let _ = writeln!(out, "{}", reply::encode(None, &reply));
            Outcome::Done
        }
        (_, None) => Outcome::Unasked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{Asked, Cli};
    use clap::Parser;

    fn asked(line: &[&str]) -> Vec<Request> {
        let whole: Vec<&str> = ["cadence", "ctl"].iter().chain(line).copied().collect();
        match Cli::try_parse_from(whole).map(|cli| cli.asked) {
            Ok(Some(Asked::Ctl(ctl))) => requests(&ctl.request),
            _ => panic!("{line:?}"),
        }
    }

    fn at(request: &Request) -> Option<(Phase, f32, f32)> {
        match request {
            Request::Pointer(event) => Some((event.phase, event.at.x, event.at.y)),
            _ => None,
        }
    }

    #[test]
    fn a_click_is_a_press_and_a_release_where_it_is() {
        let sent: Vec<_> = asked(&["click", "5", "6"]).iter().filter_map(at).collect();
        assert_eq!(sent, [(Phase::Press, 5.0, 6.0), (Phase::Release, 5.0, 6.0)]);
    }

    #[test]
    fn a_drag_presses_moves_in_even_steps_and_releases_where_it_ends() {
        let sent: Vec<_> = asked(&["drag", "0", "0", "--to", "40", "-20", "--steps", "4"])
            .iter()
            .filter_map(at)
            .collect();
        let expected = [
            (Phase::Press, 0.0, 0.0),
            (Phase::Move, 10.0, -5.0),
            (Phase::Move, 20.0, -10.0),
            (Phase::Move, 30.0, -15.0),
            (Phase::Move, 40.0, -20.0),
            (Phase::Release, 40.0, -20.0),
        ];
        assert_eq!(sent, expected);
    }

    #[test]
    fn a_drag_between_extreme_finite_points_stays_finite() {
        let sent: Vec<_> = asked(&["drag", "-3e38", "0", "--to", "3e38", "0", "--steps", "4"])
            .iter()
            .filter_map(at)
            .collect();
        assert_eq!(sent.len(), 6);
        for &(phase, x, y) in &sent {
            assert!(x.is_finite() && y.is_finite(), "{phase:?}: ({x}, {y})");
        }
        assert_eq!(sent[0], (Phase::Press, -3e38, 0.0));
        assert_eq!(sent[2], (Phase::Move, 0.0, 0.0));
        assert_eq!(sent[5], (Phase::Release, 3e38, 0.0));
    }

    #[test]
    fn a_controller_message_carries_its_bytes() {
        use cadence_playback::link::U7;
        let sent = asked(&["controller", "control", "7", "127"]);
        let control = ControllerEvent::Control {
            number: U7::new(7).unwrap_or(U7::MAX),
            value: U7::MAX,
        };
        assert_eq!(sent, [Request::Controller(control)]);
    }
}
