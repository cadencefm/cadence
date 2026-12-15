//! What surrounds the tiles: the studio header's two rows above them, and the footer's
//! status line below. Both keep their height whatever is playing or said, so the tiles
//! never move.

use cadence_model::arrangement::context::ConductorParam;
use cadence_session::capability::Read;
use cadence_view::hit::ChromeHit;
use cadence_view::layout::{
    blank, button, dock, docked, row, text, Edge, Extent, Node, Space, TextSize,
};
use cadence_view::leaf::{Button, Ink, Label};

/// The tiles inside the studio's chrome.
pub(crate) fn around(tiles: Node, session: &dyn Read, status: Option<&str>) -> Node {
    let edges = vec![
        docked(Edge::Top, bar(song(session), Extent::HeaderRow)),
        docked(Edge::Top, bar(transport(session), Extent::HeaderRow)),
        docked(Edge::Bottom, bar(footer(status), Extent::FooterRow)),
    ];
    dock(edges, tiles)
}

/// One of the raised bars along the top and bottom of the screen.
fn bar(row: Node, height: Extent) -> Node {
    row.raised().padded_across(Space::Lg).fixed(height)
}

/// The upper row: the song's title, and whether it has changed since it was kept.
fn song(session: &dyn Read) -> Node {
    let song = session.document().project().song();
    let mut shown = vec![text(Label::new(song.title.as_str()).strong())];
    if session.dirty() {
        shown.push(text(Label::new("\u{25cf}").ink(Ink::Secondary)));
    }
    shown.push(blank());
    row(Space::Sm, shown)
}

/// The lower row: play or stop beside where the song is, its tempo, its meter and its
/// key. The key and then the meter give way first when room runs short.
fn transport(session: &dyn Read) -> Node {
    let project = session.document().project();
    let song = project.song();
    let playing = session.telemetry().transport.playing;
    let play = Button {
        text: if playing { "\u{25a0}" } else { "\u{25b6}" }.to_owned(),
        press: ChromeHit::Play,
        on: playing,
    };
    let mut shown = vec![button(play)];
    if let Some(step) = session.playhead() {
        let at = project.parts().bar_map().format_pos(u64::from(step));
        shown.push(text(Label::new(at)));
    }
    let readout = |written: String| text(Label::new(written).ink(Ink::Secondary));
    let tempo = ConductorParam::Tempo.spec().write(song.tempo.as_f32());
    shown.push(readout(tempo));
    shown.push(readout(song.time_signature.to_string()).shed(1));
    shown.push(readout(song.key.name()).shed(0));
    shown.push(blank());
    row(Space::Lg, shown)
}

/// The footer: the one line of feedback.
fn footer(status: Option<&str>) -> Node {
    let line = Label::new(status.unwrap_or_default());
    let line = line.size(TextSize::Small).ink(Ink::Secondary);
    row(Space::None, vec![text(line).fill(1)])
}
