//! Binding semantics shared by cable hover and atomic drop commands.
use super::*;
use cadence_core::mixer::RackModTarget;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingSource {
    Macro(u8),
    Values(Id),
    RackMod { rack: RackRef, id: u16 },
    VoiceMod { rack: Id, zone: u16, module: u16 },
}

/// A projected control exposes only the connections supported by its owner.
/// Rebuild this description at drop time in case the document has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingTarget {
    address: ParamRef,
    rack: Option<RackRef>,
    port: Option<InPort>,
    has_curve: bool,
}

impl BindingTarget {
    pub fn accepts(self, source: BindingSource) -> bool {
        let address = self.address;
        if !address.is_automatable() {
            return false;
        }
        match source {
            BindingSource::Macro(_) => cadence_core::macros::MacroBinding::accepts(address),
            BindingSource::Values(node) => {
                !self.has_curve && !matches!(address,ParamRef::Node{node:target,..} if target==node)
            }
            BindingSource::RackMod { rack, .. } => self.rack == Some(rack),
            BindingSource::VoiceMod { rack, zone, module } => {
                self.port.is_some()
                    && matches!(address,ParamRef::Module{rack:r,zone:z,module:m,..} if r==rack && z==zone && m!=module)
            }
        }
    }
}

impl App {
    fn control_port(&self, address: ParamRef) -> Option<InPort> {
        let ParamRef::Module {
            rack,
            zone,
            module,
            param,
        } = address
        else {
            return None;
        };
        let kind = &self.voice_patch(rack)?.zone(zone)?.module(module)?.kind;
        // A filter's Drive knob and the Drive processor share the same
        // parameter key. Only the latter has a drive CV input.
        let port = match (kind.tag(), param) {
            (_, ModuleParam::Tune | ModuleParam::Fine) => InPort::PitchCv,
            (_, ModuleParam::PulseWidth) => InPort::PwCv,
            (ModuleKindTag::Filter, ModuleParam::Cutoff)
            | (ModuleKindTag::Vca, ModuleParam::VcaGain)
            | (ModuleKindTag::Drive, ModuleParam::Drive)
            | (ModuleKindTag::Resonator, ModuleParam::Brightness)
            | (ModuleKindTag::Out, ModuleParam::GainDb) => InPort::Cv,
            _ => return None,
        };
        kind.accepts_in_port(port).then_some(port)
    }

    pub(crate) fn binding_target(&self, address: ParamRef) -> BindingTarget {
        BindingTarget {
            address,
            rack: self.rack_mod_target(address).map(|(rack, _)| rack),
            port: self.control_port(address),
            has_curve: self.project().driver(address).is_some(),
        }
    }

    pub(crate) fn rack_mod_target(&self, address: ParamRef) -> Option<(RackRef, RackModTarget)> {
        match address {
            ParamRef::Out { rack, param } => Some((rack, RackModTarget::Out { param })),
            ParamRef::Send { rack, target } => Some((rack, RackModTarget::Send { target })),
            ParamRef::Effect { device, param } => Some((
                self.effect(device)?.0,
                RackModTarget::Effect { device, param },
            )),
            _ => None,
        }
    }

    pub(super) fn bind_control(
        &mut self,
        source: BindingSource,
        address: ParamRef,
    ) -> Result<Outcome> {
        let target = self.binding_target(address);
        ensure!(
            target.accepts(source),
            "This output cannot drive the selected parameter"
        );
        self.project().validate_address(address)?;
        match source {
            BindingSource::Macro(index) => {
                ensure!(
                    usize::from(index) < MAX_PROJECT_MACROS,
                    "Macro index out of range"
                );
                let outcome = self.apply(Action::BindMacro {
                    index,
                    target: address,
                    min: 0.0,
                    max: 1.0,
                })?;
                self.editor.workspace.focus_macro(
                    self.playback.project(),
                    usize::from(index),
                    None,
                );
                Ok(outcome)
            }
            BindingSource::Values(node) => {
                let p = self.project();
                ensure!(
                    p.node_type(node)? == NodeType::Values(ValueUnit::Normalized),
                    "Choose normalized Values"
                );
                let name = crate::unique_name_in(
                    &self.param_label(address),
                    p.modulations.iter().map(|m| m.name.as_str()),
                );
                self.apply(Action::AddModulation {
                    name,
                    target: address,
                    node,
                })
            }
            BindingSource::RackMod { rack, id } => {
                let (_, target) = self
                    .rack_mod_target(address)
                    .context("Missing rack parameter")?;
                self.apply(Action::RackAddModLink {
                    rack,
                    from_mod: id,
                    target,
                    amount: 0.5,
                })
            }
            BindingSource::VoiceMod { rack, zone, module } => {
                let ParamRef::Module { module: dest, .. } = address else {
                    bail!("Select a voice module control")
                };
                let patch = self
                    .voice_patch(rack)
                    .and_then(|p| p.zone(zone))
                    .context("Voice zone missing")?;
                let src = patch.module(module).context("Modulation source missing")?;
                ensure!(
                    matches!(src.kind.tag(), ModuleKindTag::Lfo | ModuleKindTag::Env),
                    "Choose an LFO or envelope"
                );
                let to = patch.module(dest).context("Destination module missing")?;
                let port = target.port.context("This parameter has no CV input")?;
                ensure!(
                    !patch.cables.iter().any(|c| c.from_module == module
                        && c.to_module == dest
                        && c.to_port == port),
                    "These ports are already connected"
                );
                self.apply(Action::RackConnectCable {
                    rack,
                    zone,
                    from_module: module,
                    to_module: dest,
                    to_port: port,
                    amount: cable_default_amount(to.kind.tag(), port),
                })
            }
        }
    }
}
