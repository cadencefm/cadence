//! How a change to a parameter reaches what is playing: at once, at the next compile, or only by an edit.

/// Dispatch and persistence class of a [`ParamRef`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AddressClass {
    /// Sound-only parameter (rack, mixer, effect): heard at once without score recompilation.
    Sound,
    /// Score-level parameter (node transform parameter, lane voice slot, conductor tempo/feel):
    /// alters evaluated events and recompiles on the edit boundary.
    Score,
    /// Structural parameter (changes voice topology, node period, or node type): edit-only.
    Structural,
}

impl ParamRef {
    /// Static dispatch class of this address without inspecting macro bindings.
    /// For `ParamRef::Macro`, call `Project::address_class` so macros bound to
    /// score addresses classify as `AddressClass::Score`.
    #[inline]
    pub fn static_class(self) -> AddressClass {
        match self {
            Self::Rack { .. } | Self::Zone { .. } | Self::Module { .. } | Self::Cable { .. } => {
                if self.is_automatable() {
                    AddressClass::Sound
                } else {
                    AddressClass::Structural
                }
            }
            Self::Out { .. }
            | Self::Send { .. }
            | Self::Effect { .. }
            | Self::RackMod { .. }
            | Self::RackModLink { .. }
            | Self::Macro { .. } => AddressClass::Sound,
            Self::Node { .. }
            | Self::Lane { .. }
            | Self::Placement { .. }
            | Self::Song { .. }
            | Self::Section { .. } => AddressClass::Score,
        }
    }
}

impl Project {
    /// Effective dispatch class of `address` in this project.
    /// A `ParamRef::Macro` classifies as `Score` if any of its bindings targets a
    /// `Score` address, and `Sound` otherwise.
    pub fn address_class(&self, address: ParamRef) -> AddressClass {
        if let ParamRef::Macro { index } = address {
            if let Some(mac) = self.macro_control(index) {
                if mac
                    .bindings
                    .iter()
                    .any(|b| b.target.static_class() == AddressClass::Score)
                {
                    return AddressClass::Score;
                }
            }
            return AddressClass::Sound;
        }
        address.static_class()
    }
}
