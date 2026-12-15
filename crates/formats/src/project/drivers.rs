//! What moves a project's parameters as a file writes it: the modulations, and the
//! macros with what each turns.

use super::address::{slot, TargetDto};
use crate::place::{At, Placed};
use crate::text::{Id, Text};
use cadence_id::{ModulationId, NodeId};
use cadence_model::macros::{self, Binding, Macro, Macros};
use cadence_model::modulation::{self, Modulation, Modulations};
use cadence_model::store::{Fault, Why};
use serde::{Deserialize, Serialize};

/// A curve moving one target as the song plays.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModulationDto {
    id: Id<ModulationId>,
    name: Text<120>,
    target: TargetDto,
    node: Id<NodeId>,
}

/// A macro in its slot: how far it is turned, and what it turns.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MacroDto {
    slot: u8,
    name: Text<32>,
    value: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bindings: Vec<BindingDto>,
}

/// How one target follows a macro: where along its dial it is with the macro at rest,
/// and where with the macro turned all the way.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingDto {
    target: TargetDto,
    from: f32,
    to: f32,
}

pub(crate) fn write_modulations(modulations: &Modulations) -> Vec<ModulationDto> {
    let written = |modulation: &Modulation| {
        let Modulation {
            id,
            name,
            target,
            node,
        } = modulation;
        ModulationDto {
            id: Id::from(*id),
            name: Text::from(name),
            target: (*target).into(),
            node: Id::from(*node),
        }
    };
    modulations.iter().map(written).collect()
}

pub(crate) fn read_modulations(
    written: &[ModulationDto],
    at: &At<'_>,
) -> Result<Modulations, Fault> {
    let mut modulations = Modulations::default();
    at.each(written, |written, at| {
        let modulation = Modulation {
            id: written.id.read(&at.key("id"))?,
            name: written.name.read(&at.key("name"))?,
            target: written.target.read(&at.key("target"))?,
            node: written.node.read(&at.key("node"))?,
        };
        modulations.apply(modulation::Edit::Add(modulation)).at(at)
    })?;
    Ok(modulations)
}

pub(crate) fn write_macros(macros: &Macros) -> Vec<MacroDto> {
    let binding = |binding: &Binding| BindingDto {
        target: binding.target().into(),
        from: binding.from(),
        to: binding.to(),
    };
    let written = |(slot, held): (macros::MacroSlot, &Macro)| MacroDto {
        slot: slot.number(),
        name: Text::from(&held.name),
        value: held.value(),
        bindings: held.bindings().iter().map(binding).collect(),
    };
    macros.iter().map(written).collect()
}

pub(crate) fn read_macros(written: &[MacroDto], at: &At<'_>) -> Result<Macros, Fault> {
    let mut macros = Macros::default();
    at.each(written, |written, at| {
        let slot = slot(written.slot, &at.key("slot"))?;
        let held = Macro::new(written.name.read(&at.key("name"))?);
        let held = held.turned(written.value).at(&at.key("value"))?;
        macros
            .apply(macros::Edit::Add { slot, held })
            .at(&at.key("slot"))?;
        at.key("bindings").each(&written.bindings, |written, at| {
            let target = written.target.read(&at.key("target"))?;
            let bound = macros.get(slot).and_then(|held| held.binding(target));
            if bound.is_some() {
                return Err(at.fault(Why::Twice));
            }
            let binding = Binding::new(target, written.from, written.to).at(at)?;
            macros.apply(macros::Edit::Bind { slot, binding }).at(at)
        })?;
        Ok(())
    })?;
    Ok(macros)
}
