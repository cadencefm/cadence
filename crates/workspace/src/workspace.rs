//! The workspace itself: its tiles, its overlays, and the chain an event travels.

use crate::command::Command;
use crate::event::{Event, Response};
use crate::lens::{self, LensKind, Subject, Tile};
use crate::overlay::Open;
use crate::overlays::presets::PresetBrowser;
use crate::responder::Ui;
use crate::status::{Status, Unpainted};
use cadence_model::address::Address;
use cadence_playback::link::ControllerEvent;
use cadence_session::capability::{
    Adjust, Audition, Author, Conduct, Files, Meaning, Read, Rewind, Surface,
};
use cadence_session::song::document::DocumentId;
use cadence_session::Session;
use cadence_view::frame::{Appearance, Frame, Overlay, Scrolled, TileId};
use cadence_view::hit::{ChromeHit, Target};
use cadence_view::input::Phase;
use cadence_view::layout::{place, row, text, tile, Align, Space, TextSize};
use cadence_view::leaf::Label;

/// Whether the editor carries on after an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Quit,
}

/// A tile holds exactly one lens, and the lens holds its own state.
struct Pane {
    id: TileId,
    kind: LensKind,
    lens: Box<dyn Tile>,
}

impl Pane {
    fn showing(id: u32, kind: LensKind) -> Self {
        Self {
            id: TileId::new(id),
            kind,
            lens: lens::open(kind),
        }
    }
}

pub struct Workspace {
    panes: Vec<Pane>,
    focused: TileId,
    /// Open overlays, innermost last. The innermost sees every event first.
    overlays: Vec<Box<dyn Open>>,
    /// A tile in the middle of a gesture. It sees every event before the tile the
    /// event is aimed at.
    holding: Option<TileId>,
    subject: Subject,
    status: Status,
    appearance: Appearance,
    /// The song the tiles were last shown.
    document: DocumentId,
}

impl Workspace {
    pub fn new(session: &Session) -> Self {
        let panes = vec![
            Pane::showing(1, LensKind::Score),
            Pane::showing(2, LensKind::Mixer),
            Pane::showing(3, LensKind::Output),
        ];
        Self {
            focused: panes[0].id,
            panes,
            overlays: Vec::new(),
            holding: None,
            subject: Subject::default(),
            status: Status::default(),
            appearance: Appearance::default(),
            document: session.document().id(),
        }
    }

    /// Offers one event to the chain: the innermost overlay, a tile that is holding,
    /// the tile the event is aimed at, then the workspace itself. A key nobody wanted
    /// goes round again as the command it is bound to.
    pub fn offer(&mut self, event: &Event<'_>, session: &mut Session) -> Flow {
        if self.head(event, session) == Response::Consumed {
            return Flow::Continue;
        }
        if let Some(aimed) = self.aim(event) {
            if matches!(event, Event::Pointer(pointer, _) if pointer.phase == Phase::Press) {
                self.focused = aimed;
            }
            let held = self.holding == Some(aimed);
            if !held && self.tile(aimed, event, session) == Response::Consumed {
                return Flow::Continue;
            }
        }
        match (self.own(event, session), event) {
            ((Response::Consumed, flow), _) => flow,
            ((Response::Pass, _), Event::Key(key)) => match Command::on(key) {
                Some(command) => self.offer(&Event::Command(command), session),
                None => Flow::Continue,
            },
            ((Response::Pass, _), _) => Flow::Continue,
        }
    }

    /// Runs after the session's own tick: notices a new song, and lets go of a
    /// selection whose subject no longer exists.
    pub fn tick(&mut self, session: &Session) {
        let document = session.document();
        if document.id() != self.document {
            self.document = document.id();
            self.overlays.clear();
            self.holding = None;
        }
        self.subject.retain(document.project());
    }

    /// Takes in what the last layout found room for, handing each tile its own scrolls.
    /// Returns whether any lens needs the frame laid out once more to fill newly
    /// exposed items.
    pub fn fit(&mut self, scrolled: &[Scrolled]) -> bool {
        let mut refill = false;
        for pane in &mut self.panes {
            let mine: Vec<Scrolled> = scrolled
                .iter()
                .copied()
                .filter(|report| report.tile == Some(pane.id))
                .collect();
            refill |= pane.lens.fit(&mine);
        }
        refill
    }

    /// Shows these lenses, one tile each, side by side in order, each opened afresh.
    /// The first has the focus.
    pub fn lay_out(&mut self, kinds: &[LensKind]) {
        let numbers = 1..;
        let panes = numbers
            .zip(kinds)
            .map(|(id, &kind)| Pane::showing(id, kind));
        self.panes = panes.collect();
        self.holding = None;
        if let Some(first) = self.panes.first() {
            self.focused = first.id;
        }
    }

    /// Sets how large everything is drawn and in which polarity.
    pub fn appear(&mut self, appearance: Appearance) {
        self.appearance = appearance;
    }

    /// What every lens and overlay shows, inside the studio's chrome, collected in
    /// painter's order. Reading only: building a frame changes neither the session nor
    /// the workspace.
    pub fn frame(&self, session: &Session) -> Frame {
        let shown = |pane: &Pane| {
            let name = Label::new(pane.kind.label()).size(TextSize::Small).strong();
            let header = row(Space::Sm, vec![text(name)]).padded_across(Space::Md);
            tile(pane.id, header, pane.lens.view(session, &self.subject))
        };
        let overlay = |open: &dyn Open| Overlay {
            dims: true,
            root: place(
                Align::Centre,
                Align::Centre,
                open.view().glass().padded(Space::Md),
            ),
        };
        let tiles = row(Space::Tile, self.panes.iter().map(shown).collect());
        let tiles = tiles.padded(Space::Tile);
        Frame {
            appearance: self.appearance,
            root: crate::chrome::around(tiles, session, self.status.line()),
            overlays: self.overlays.iter().map(|open| overlay(&**open)).collect(),
            focused: self.focused,
        }
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn status(&self) -> Option<&str> {
        self.status.line()
    }

    /// Tells the user that the screen could not be drawn, and why.
    pub fn unpainted(&mut self, why: Unpainted) {
        self.status.unpainted(why);
    }

    /// The tile keys and commands go to.
    pub fn focused(&self) -> TileId {
        self.focused
    }

    /// The kind of lens each tile shows, in the order of the tiles.
    pub fn tiles(&self) -> impl Iterator<Item = (TileId, LensKind)> + '_ {
        self.panes.iter().map(|pane| (pane.id, pane.kind))
    }

    /// The name of each open overlay, innermost last.
    pub fn overlays(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.overlays.iter().map(|open| open.name())
    }

    /// Whether a responder is at the head of the chain.
    pub fn held(&self) -> bool {
        self.holding.is_some() || !self.overlays.is_empty()
    }

    fn head(&mut self, event: &Event<'_>, session: &mut Session) -> Response {
        if let Some(mut overlay) = self.overlays.pop() {
            let mut open = true;
            let mut ui = Ui::new(&mut self.subject, &mut self.status, &mut open);
            let response = overlay.respond(event, session, &mut ui);
            if open {
                self.overlays.push(overlay);
            }
            if response == Response::Consumed {
                return response;
            }
        }
        match self.holding {
            Some(holding) => self.tile(holding, event, session),
            None => Response::Pass,
        }
    }

    /// The tile a pointer event lands on; the focused tile for everything else.
    fn aim(&self, event: &Event<'_>) -> Option<TileId> {
        match event {
            Event::Pointer(pointer, hits) => hits.at(pointer.at)?.target.tile(),
            Event::Scroll(scroll, hits) => hits.at(scroll.at)?.target.tile(),
            Event::Pinch(pinch, hits) => hits.at(pinch.at)?.target.tile(),
            Event::Key(_) | Event::Controller(_) | Event::Command(_) | Event::Change(_) => {
                Some(self.focused)
            }
        }
    }

    fn tile(&mut self, id: TileId, event: &Event<'_>, session: &mut Session) -> Response {
        let mut holding = self.holding == Some(id);
        let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == id) else {
            return Response::Pass;
        };
        let mut ui = Ui::new(&mut self.subject, &mut self.status, &mut holding);
        let response = pane.lens.respond(event, session, &mut ui);
        if holding {
            self.holding = Some(id);
        } else if self.holding == Some(id) {
            self.holding = None;
        }
        response
    }

    /// The end of the chain: what belongs to no tile and no overlay.
    fn own(&mut self, event: &Event<'_>, session: &mut Session) -> (Response, Flow) {
        let mut flow = Flow::Continue;
        let response = match *event {
            Event::Pointer(pointer, hits) if pointer.phase == Phase::Press => {
                match hits.at(pointer.at).map(|entry| entry.target) {
                    Some(Target::Chrome(ChromeHit::Play)) => {
                        return self.own(&Event::Command(Command::PlayOrStop), session)
                    }
                    _ => Response::Pass,
                }
            }
            Event::Command(command) => {
                flow = self.run(command, session);
                Response::Consumed
            }
            Event::Change(change) => {
                if let Err(why) = session.commit(change.clone()) {
                    self.status.refuse(&why);
                }
                Response::Consumed
            }
            Event::Controller(event) => self.controller(event, session),
            Event::Key(_) | Event::Pointer(..) | Event::Scroll(..) | Event::Pinch(..) => {
                Response::Pass
            }
        };
        (response, flow)
    }

    /// A command no lens and no overlay took.
    fn run(&mut self, command: Command, session: &mut Session) -> Flow {
        match command {
            Command::PlayOrStop => {
                if session.telemetry().transport.playing {
                    session.stop();
                } else {
                    session.play();
                }
            }
            Command::Undo => match session.undo() {
                Some(_) => self.status.say("Undid one change"),
                None => self.status.say("Nothing to undo"),
            },
            Command::Redo => match session.redo() {
                Some(_) => self.status.say("Redid one change"),
                None => self.status.say("Nothing to redo"),
            },
            Command::Save => match session.save() {
                Ok(()) => self.status.say("Saved"),
                Err(why) => self.status.failed(&why),
            },
            Command::BrowsePresets => match self.subject.rack {
                Some(rack) => match PresetBrowser::open(rack, session) {
                    Ok(browser) => self.overlays.push(Box::new(browser)),
                    Err(why) => self.status.refuse(&why),
                },
                None => self.status.say("Select a rack first"),
            },
            // No lens took it: there was nothing for it to act on.
            Command::Launch | Command::Mute => self.status.say("Nothing selected"),
            Command::ZoomIn | Command::ZoomOut | Command::ZoomFit => {}
            Command::Quit => return Flow::Quit,
        }
        Flow::Continue
    }

    /// A controller message nobody ahead claimed. The session says what it means; a
    /// knob that follows focus lands on the focused lens's controls.
    fn controller(&mut self, event: &ControllerEvent, session: &mut Session) -> Response {
        let (address, normalized) = match session.meaning(event) {
            Meaning::Param {
                address,
                normalized,
            } => (address, normalized),
            Meaning::Focused { slot, normalized } => match self.controls().get(usize::from(slot)) {
                Some(&address) => (address, normalized),
                None => return Response::Pass,
            },
            Meaning::Note { note, velocity } => match self.subject.rack {
                Some(rack) => {
                    session.press(rack, note, velocity);
                    return Response::Consumed;
                }
                None => return Response::Pass,
            },
            Meaning::Unmapped => return Response::Pass,
        };
        if let Err(why) = session.set(address, normalized) {
            self.status.refuse(&why);
        }
        Response::Consumed
    }

    /// The controls a knob that follows focus addresses now.
    fn controls(&self) -> Vec<Address> {
        let mut panes = self.panes.iter();
        match panes.find(|pane| pane.id == self.focused) {
            Some(pane) => pane.lens.controls(&self.subject),
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::LaneId;
    use cadence_model::arrangement::{
        self,
        lane::{Lane, LaneName},
    };
    use cadence_playback::link;
    use cadence_sound::filter_grooves::GrooveBank;
    use cadence_testkit::{arranged, Nowhere};
    use cadence_view::layout::{Content, Node, ScrollKey};

    fn many_lanes(total: usize) -> Session {
        let base = arranged();
        let template = base.arrangement().lanes()[0].clone();
        let existing = base.arrangement().lanes().len();
        let edits = ((existing + 1)..=total).map(|number| {
            let id = LaneId::new(number as u64).expect("lane ids start at one");
            let name = LaneName::new(&format!("Lane {number}")).expect("unique lane name");
            arrangement::Edit::AddLane(Lane {
                id,
                name,
                ..template.clone()
            })
            .into()
        });
        let (near, _far) = link::open();
        Session::new(
            base.edited(edits).expect("valid arrangement"),
            GrooveBank::empty(),
            near,
            Box::new(Nowhere),
        )
    }

    fn scroll_firsts(node: &Node) -> Vec<(TileId, u32)> {
        fn walk(node: &Node, tile: Option<TileId>, out: &mut Vec<(TileId, u32)>) {
            match &node.content {
                Content::Tile(shown) => {
                    walk(&shown.header, Some(shown.id), out);
                    walk(&shown.body, Some(shown.id), out);
                }
                Content::Scroll(scroll) => {
                    if let Some(id) = tile {
                        out.push((id, scroll.first));
                    }
                    for child in &scroll.stack.children {
                        walk(child, tile, out);
                    }
                }
                Content::Row(stack) | Content::Column(stack) => {
                    for child in &stack.children {
                        walk(child, tile, out);
                    }
                }
                Content::Dock(dock) => {
                    for edge in &dock.edges {
                        walk(&edge.node, tile, out);
                    }
                    walk(&dock.centre, tile, out);
                }
                Content::Grid(grid) => {
                    for cell in &grid.cells {
                        walk(&cell.node, tile, out);
                    }
                }
                Content::Layers(children) => {
                    for child in children {
                        walk(child, tile, out);
                    }
                }
                Content::Place(placed) => walk(&placed.child, tile, out),
                Content::Leaf(_) => {}
            }
        }
        let mut out = Vec::new();
        walk(node, None, &mut out);
        out
    }

    #[test]
    fn workspace_fit_delivers_each_scroll_report_only_to_its_own_tile() {
        let session = many_lanes(16);
        let mut workspace = Workspace::new(&session);
        workspace.lay_out(&[LensKind::Score, LensKind::Score]);
        let tiles: Vec<TileId> = workspace.tiles().map(|(id, _)| id).collect();
        assert_eq!(tiles.len(), 2);

        let initial = [
            Scrolled {
                tile: Some(tiles[0]),
                key: ScrollKey(0),
                first: 2,
                whole: 4,
                total: 16,
                furthest: 12,
            },
            Scrolled {
                tile: Some(tiles[1]),
                key: ScrollKey(0),
                first: 9,
                whole: 4,
                total: 16,
                furthest: 12,
            },
        ];
        // On the first fit, every lane was built so neither tile needs refilling.
        assert!(!workspace.fit(&initial));
        let frame = workspace.frame(&session);
        assert_eq!(scroll_firsts(&frame.root), [(tiles[0], 2), (tiles[1], 9)]);

        // When only the second tile grows to expose unbuilt lanes, fit asks for a refill
        // while still delivering the first tile's updated scroll position.
        let grown = [
            Scrolled {
                tile: Some(tiles[0]),
                key: ScrollKey(0),
                first: 3,
                whole: 4,
                total: 16,
                furthest: 12,
            },
            Scrolled {
                tile: Some(tiles[1]),
                key: ScrollKey(0),
                first: 0,
                whole: 16,
                total: 16,
                furthest: 0,
            },
        ];
        assert!(workspace.fit(&grown));
        let frame = workspace.frame(&session);
        assert_eq!(scroll_firsts(&frame.root), [(tiles[0], 3), (tiles[1], 0)]);
    }
}
