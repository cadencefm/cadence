//! Changes to an instrument, as values.
//!
//! Each names one operation of the instrument, of one of its zones or of that zone's
//! graph, with what the operation is given. Whoever holds an edit can keep it, send it
//! or make it later; [`Instrument::apply`] makes it, and is refused exactly when the
//! operation it names would be.

use super::cable::Cable;
use super::graph::{self, Graph};
use super::modules::{Module, ModuleKind};
use super::range::{ChokeGroup, KeyRange, VelocityRange};
use super::zone::Zone;
use super::{Instrument, KitName, PanelPin, PartName, Refused};
use crate::control::{Control, InstrumentParam};
use cadence_id::{CableId, ModuleId, ZoneId};

/// One change to a zone's graph.
#[derive(Clone, Debug, PartialEq)]
pub enum GraphEdit {
    /// Adds a module after the others.
    AddModule(Module),
    /// Takes a module out, and with it every cable that ran from it or into it.
    RemoveModule(ModuleId),
    RenameModule {
        module: ModuleId,
        name: PartName,
    },
    /// Has the signal pass a module by, or go through it again.
    Bypass {
        module: ModuleId,
        bypassed: bool,
    },
    /// Gives a module other settings of the kind it is. This is how a sampler is given
    /// a sample, cropped, looped and sliced.
    Settings {
        module: ModuleId,
        settings: ModuleKind,
    },
    /// Adds a cable after the others.
    Connect(Cable),
    /// Takes a cable out.
    Disconnect(CableId),
}

impl Graph {
    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, edit: GraphEdit) -> Result<(), graph::Refused> {
        match edit {
            GraphEdit::AddModule(module) => self.add_module(module),
            GraphEdit::RemoveModule(module) => self.remove_module(module).map(drop),
            GraphEdit::RenameModule { module, name } => self.rename_module(module, name),
            GraphEdit::Bypass { module, bypassed } => self.set_bypass(module, bypassed),
            GraphEdit::Settings { module, settings } => {
                self.set_settings(module, settings).map(drop)
            }
            GraphEdit::Connect(cable) => self.add_cable(cable),
            GraphEdit::Disconnect(cable) => self.remove_cable(cable).map(drop),
        }
    }
}

/// One change to a zone. What a zone's parameters hold, its root and how it turns notes
/// into voices among them, is set through the instrument's addresses.
#[derive(Clone, Debug, PartialEq)]
pub enum ZoneEdit {
    Rename(PartName),
    /// Has the zone answer to these keys.
    Keys(KeyRange),
    /// Has the zone answer to these velocities.
    Velocities(VelocityRange),
    /// Puts the zone in a choke group, or in none.
    Choke(Option<ChokeGroup>),
    Mute(bool),
    Solo(bool),
    /// Changes what sounds.
    Graph(GraphEdit),
}

impl Zone {
    /// Makes one change, or refuses it and stays as it was. Only a change to the graph
    /// can be refused.
    pub fn apply(&mut self, edit: ZoneEdit) -> Result<(), graph::Refused> {
        match edit {
            ZoneEdit::Rename(name) => self.set_name(name),
            ZoneEdit::Keys(keys) => self.set_keys(keys),
            ZoneEdit::Velocities(velocities) => self.set_velocities(velocities),
            ZoneEdit::Choke(group) => self.set_choke_group(group),
            ZoneEdit::Mute(muted) => self.set_muted(muted),
            ZoneEdit::Solo(solo) => self.set_solo(solo),
            ZoneEdit::Graph(edit) => return self.graph_mut().apply(edit),
        }
        Ok(())
    }
}

/// One change to an instrument.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Calls the kit something, or has the instrument be no kit by name.
    KitName(Option<KitName>),
    /// Adds a zone at a place in the order, or after the others.
    AddZone {
        id: ZoneId,
        zone: Zone,
        at: Option<usize>,
    },
    /// Takes a zone out, and its pins off the panel. The last zone stays.
    RemoveZone(ZoneId),
    /// Moves a zone to another place in the order.
    MoveZone { zone: ZoneId, to: usize },
    /// Changes one zone. The pins on what the change takes away come off the panel.
    Zone { zone: ZoneId, edit: ZoneEdit },
    /// Puts a pin on the panel at a place, or after the others. A control that is
    /// pinned already is moved, and takes the new label.
    Pin { pin: PanelPin, at: Option<usize> },
    /// Takes the pin on a control off the panel.
    Unpin(Control),
    /// Sets the parameter at an address to a value its specification accepts.
    Set { param: InstrumentParam, value: f32 },
}

impl Instrument {
    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Refused> {
        match edit {
            Edit::KitName(name) => self.set_kit_name(name),
            Edit::AddZone { id, zone, at } => {
                self.insert_zone(at.unwrap_or(self.zones().len()), id, zone)?;
            }
            Edit::RemoveZone(zone) => drop(self.remove_zone(zone)?),
            Edit::MoveZone { zone, to } => self.move_zone(zone, to)?,
            Edit::Zone { zone, edit } => self
                .change_zone(zone, |held| held.apply(edit))
                .ok_or(Refused::NoZone(zone))?
                .map_err(|why| Refused::Graph { zone, why })?,
            Edit::Pin { pin, at } => self.pin(pin, at)?,
            Edit::Unpin(control) => drop(self.unpin(control)?),
            Edit::Set { param, value } => self
                .set_param(param, value)
                .map_err(|why| Refused::Param { param, why })?,
        }
        Ok(())
    }
}
