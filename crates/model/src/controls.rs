//! The controls of a rack that notes lock as they are played, read from the song
//! without playing it.
//!
//! A control stage names a control of whatever rack plays its notes, so what it locks is
//! known only where a lane plays it. [`Parts::note_controls`] follows every node a lane
//! plays or can launch through the stages its notes pass, once with the song's settings
//! alone and once in each instance that stands a node in for another, which may put
//! other stages in the chain.

use crate::arrangement::Limit;
use crate::material::node::Body;
use crate::material::nodes::{Graph, Readings, MAX_DEPTH};
use crate::material::replacements::Replacements;
use crate::material::transform::Transform;
use crate::project::Parts;
use cadence_id::{LaneId, NodeId, RackId};
use cadence_sound::control::{Control, ControlResolveError, MAX_NOTE_CONTROLS};
use cadence_sound::instrument::Instrument;
use std::collections::HashSet;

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

/// Has one more control stage hold a control of the rack that plays its notes, after
/// the stages nearer whoever plays them have held theirs. A control held already stays
/// the nearer stage's, and no more are held than a note carries.
pub fn hold(held: &mut Vec<Control>, control: Control) -> Result<(), Why> {
    if held.contains(&control) {
        return Err(Why::Twice(control));
    }
    if held.len() >= MAX_NOTE_CONTROLS {
        return Err(Why::TooMany);
    }
    held.push(control);
    Ok(())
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
        let id = (self.replaced)(read).unwrap_or(read);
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
        let named = self.instrument.note_control(name);
        let named = named.map_err(Why::Unresolved);
        let held = named.and_then(|control| {
            hold(&mut self.held, control)?;
            Ok(control)
        });
        match held.map(|control| (stage, control)) {
            Ok(lock) if self.found.locks.contains(&lock) => {}
            Ok(lock) => self.found.locks.push(lock),
            Err(why) if self.found.faults.contains(&(stage, why.clone())) => {}
            Err(why) => self.found.faults.push((stage, why)),
        }
    }
}

impl Parts<'_> {
    /// What every control stage locks on the rack of each lane that plays it, and which
    /// stages are at fault there. A lane plays the nodes of its items, on every sheet,
    /// and of its launch slots.
    pub fn note_controls(&self) -> NoteControls {
        let mut found = NoteControls::default();
        // An instance that stands nothing in is played as the song alone is, and one
        // with no stand-ins of its own as its section is, which is followed once for all
        // of them. Stand-ins that come round to themselves, which no project holds, read
        // nothing. A project followed what each reads within the readings it may spend
        // when it was made whole, so following it again spends no more.
        let mut readings = Readings::new(Limit::Readings.most());
        let mut scopes = vec![Replacements::default()];
        let mut sections = HashSet::new();
        for instance in self.arrangement.instances() {
            let Some(placed) = self.arrangement.placed(instance.id) else {
                continue;
            };
            let shared = &placed.section.settings.stand_ins;
            let read = match instance.settings.stand_ins.is_empty() {
                false => placed.replacements(&mut readings),
                true if shared.is_empty() || !sections.insert(placed.section.id) => continue,
                true => shared.replacements(&mut readings),
            };
            scopes.extend(read.ok());
        }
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
                    replaced: |node| scope.get(node),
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
