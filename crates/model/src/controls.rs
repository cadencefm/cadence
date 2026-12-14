//! The controls of a rack that notes lock as they are played, read from the song
//! without playing it.
//!
//! A control stage names a control of whatever rack plays its notes, so what it locks is
//! known only where a lane plays it. [`Parts::note_controls`] follows every node a lane
//! plays or can launch through the stages its notes pass, once with the song's settings
//! alone and once in each instance that stands a node in for another, which may put
//! other stages in the chain.

use crate::material::node::Body;
use crate::material::nodes::{Graph, MAX_DEPTH};
use crate::material::transform::Transform;
use crate::project::Parts;
use cadence_id::{LaneId, NodeId, RackId};
use cadence_sound::control::{Control, ControlResolveError, MAX_NOTE_CONTROLS};
use cadence_sound::instrument::Instrument;

/// A control stage, the lane that plays it and the rack the lane plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stage {
    pub lane: LaneId,
    pub rack: RackId,
    pub node: NodeId,
}

/// What is wrong with a control stage where a lane plays it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Its name is no control of the lane's rack, or is more than one.
    Unresolved(ControlResolveError),
    /// Another stage the same notes pass locks the same control.
    Twice(Control),
    /// It is one more than the [`MAX_NOTE_CONTROLS`] a note carries.
    TooMany,
}

/// What the control stages of a song lock, lane by lane, and which of them are at
/// fault.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteControls {
    locks: Vec<(Stage, Control)>,
    faults: Vec<(Stage, Why)>,
}

impl NoteControls {
    /// Each control a stage locks, once for each lane that plays the stage.
    pub fn locks(&self) -> &[(Stage, Control)] {
        &self.locks
    }

    /// The control a stage locks where its lane plays it. None for a stage whose name
    /// is no one control of the lane's rack, and for one no chain of the lane's reaches
    /// before another stage has locked the same control.
    pub fn control(&self, stage: Stage) -> Option<Control> {
        let mut locks = self.locks.iter();
        locks.find_map(|(locking, control)| (*locking == stage).then_some(*control))
    }

    /// Each stage at fault, once for each lane it is at fault on.
    pub fn faults(&self) -> &[(Stage, Why)] {
        &self.faults
    }

    /// Whether the notes of some lane lock this control of this rack.
    pub fn locked(&self, rack: RackId, control: Control) -> bool {
        let mut locks = self.locks.iter();
        locks.any(|(stage, locked)| stage.rack == rack && *locked == control)
    }
}

/// One lane's notes followed back from what it plays, in one scope.
struct Trace<'a, F> {
    nodes: &'a Graph,
    instrument: &'a Instrument,
    lane: LaneId,
    rack: RackId,
    replaced: F,
    /// The nodes between what the lane plays and the one being read.
    path: Vec<NodeId>,
    /// What the stages on the path lock.
    held: Vec<Control>,
    found: &'a mut NoteControls,
}

impl<F: Fn(NodeId) -> Option<NodeId>> Trace<'_, F> {
    fn follow(&mut self, read: NodeId) {
        let mut id = read;
        let mut hops = 0;
        while let Some(stand_in) = (self.replaced)(id) {
            if hops == MAX_DEPTH {
                return;
            }
            (id, hops) = (stand_in, hops + 1);
        }
        if self.path.len() >= MAX_DEPTH || self.path.contains(&id) {
            return;
        }
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let held = self.held.len();
        if let Body::Apply {
            transform: Transform::Control { target },
            bypassed: false,
            ..
        } = node.body()
        {
            self.lock(id, target);
        }
        let within = self.held.len();
        self.path.push(id);
        for input in node.body().carried() {
            // Each input is its own notes: what one locks, another does not.
            self.follow(input);
            self.held.truncate(within);
        }
        self.path.pop();
        self.held.truncate(held);
    }

    fn lock(&mut self, node: NodeId, name: &str) {
        let stage = Stage {
            lane: self.lane,
            rack: self.rack,
            node,
        };
        let fault = match self.instrument.note_control(name) {
            Err(unresolved) => Some(Why::Unresolved(unresolved)),
            Ok(control) if self.held.contains(&control) => Some(Why::Twice(control)),
            Ok(control) => {
                self.held.push(control);
                if !self.found.locks.contains(&(stage, control)) {
                    self.found.locks.push((stage, control));
                }
                (self.held.len() > MAX_NOTE_CONTROLS).then_some(Why::TooMany)
            }
        };
        let fault = fault.map(|why| (stage, why));
        if let Some(fault) = fault.filter(|fault| !self.found.faults.contains(fault)) {
            self.found.faults.push(fault);
        }
    }
}

impl Parts<'_> {
    /// What every control stage locks on the rack of each lane that plays it, and which
    /// stages are at fault there. A lane plays the nodes of its items, on every sheet,
    /// and of its launch slots.
    pub fn note_controls(&self) -> NoteControls {
        let mut found = NoteControls::default();
        // An instance that stands nothing in is played as the song alone is.
        let instances = self.arrangement.instances().iter();
        let within = instances.filter_map(|instance| self.scope_in(instance.id));
        let within = within.filter(|scope| scope.within().is_some_and(|placed| placed.stands_in()));
        let scopes: Vec<_> = std::iter::once(self.song_scope()).chain(within).collect();
        for lane in self.arrangement.lanes() {
            let Some(instrument) = self.mixer.instrument(lane.rack) else {
                continue;
            };
            let items = self.arrangement.items();
            let items = items.filter(|(_, item)| item.lane() == lane.id);
            let played = items.filter_map(|(_, item)| Some(item.play()?.node));
            let launched = lane.launch.iter().map(|launch| launch.node);
            let mut plays: Vec<NodeId> = played.chain(launched).collect();
            plays.sort_unstable();
            plays.dedup();
            for scope in &scopes {
                let mut trace = Trace {
                    nodes: self.nodes,
                    instrument,
                    lane: lane.id,
                    rack: lane.rack,
                    replaced: |node| scope.stand_in(node),
                    path: Vec::new(),
                    held: Vec::new(),
                    found: &mut found,
                };
                plays.iter().for_each(|&node| trace.follow(node));
            }
        }
        found
    }
}
