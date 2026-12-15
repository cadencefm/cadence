//! What surrounds the tiles: the studio header's two rows above them, and the footer's
//! status line below. Both keep their height whatever is playing or said, so the tiles
//! never move.

use cadence_model::address::Address;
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
    let title = session.document().project().song().title.as_str();
    titled(title, session.dirty())
}

/// A song's title, marked where the song differs from what was kept.
fn titled(title: &str, changed: bool) -> Node {
    let mut shown = vec![text(Label::new(title).strong())];
    if changed {
        shown.push(text(Label::new("\u{25cf}").ink(Ink::Secondary)));
    }
    shown.push(blank());
    row(Space::Sm, shown)
}

/// The lower row: play or stop beside where the song is, its tempo, its meter and its
/// key. The key and then the meter give way first when room runs short. The tempo is
/// the one the song is written at, written as its parameter's specification writes it.
fn transport(session: &dyn Read) -> Node {
    let project = session.document().project();
    let song = project.song();
    let playing = session.telemetry().transport.playing;
    let play = Button {
        text: if playing { "\u{25a0}" } else { "\u{25b6}" }.to_owned(),
        size: TextSize::Body,
        press: ChromeHit::Play,
        on: playing,
    };
    let mut shown = vec![button(play)];
    if let Some(step) = session.playhead() {
        let at = project.parts().bar_map().format_pos(u64::from(step));
        shown.push(text(Label::new(at)));
    }
    let readout = |written: String| text(Label::new(written).ink(Ink::Secondary));
    if let Some(spec) = session.spec(Address::Song(ConductorParam::Tempo)) {
        shown.push(readout(spec.write(song.tempo.as_f32())));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_playback::link;
    use cadence_session::Session;
    use cadence_sound::filter_grooves::GrooveBank;
    use cadence_testkit::{arranged, Nowhere};
    use cadence_view::layout::{Content, Leaf};

    fn session() -> Session {
        let (near, _far) = link::open();
        Session::new(arranged(), GrooveBank::empty(), near, Box::new(Nowhere))
    }

    /// Each line of text a row shows, with the order it leaves in.
    fn labels(row: &Node) -> Vec<(&Label, Option<u8>)> {
        let Content::Row(stack) = &row.content else {
            panic!("a row");
        };
        let labels = stack
            .children
            .iter()
            .filter_map(|node| match &node.content {
                Content::Leaf(Leaf::Label(label)) => Some((label, node.shed)),
                _ => None,
            });
        labels.collect()
    }

    fn texts(row: &Node) -> Vec<String> {
        let labels = labels(row).into_iter();
        labels.map(|(label, _)| label.text.clone()).collect()
    }

    #[test]
    fn the_song_is_marked_where_it_differs_from_what_was_kept() {
        let session = session();
        let title = session
            .document()
            .project()
            .song()
            .title
            .as_str()
            .to_owned();
        assert_eq!(texts(&song(&session)), [title]);
        assert_eq!(texts(&titled("Afterglow", false)), ["Afterglow"]);
        assert_eq!(texts(&titled("Afterglow", true)), ["Afterglow", "\u{25cf}"]);
    }

    #[test]
    fn the_key_and_then_the_meter_give_way_first_and_the_tempo_reads_as_its_specification_writes_it(
    ) {
        let session = session();
        let song = session.document().project().song();
        let tempo = Address::Song(ConductorParam::Tempo);
        let spec = session.spec(tempo).expect("the tempo is a parameter");
        let written = spec.write(song.tempo.as_f32());
        let shown: Vec<(String, Option<u8>)> = labels(&transport(&session))
            .into_iter()
            .map(|(label, shed)| (label.text.clone(), shed))
            .collect();
        assert_eq!(
            shown,
            [
                (written, None),
                (song.time_signature.to_string(), Some(1)),
                (song.key.name(), Some(0)),
            ]
        );
    }

    #[test]
    fn the_status_line_is_small_secondary_text_and_empty_when_nothing_is_said() {
        let said = footer(Some("Saved"));
        let [(line, None)] = labels(&said)[..] else {
            panic!("one line that stays");
        };
        assert_eq!(
            (line.text.as_str(), line.size, line.ink),
            ("Saved", TextSize::Small, Ink::Secondary)
        );
        let quiet = footer(None);
        assert_eq!(texts(&quiet), [String::new()]);
    }
}
