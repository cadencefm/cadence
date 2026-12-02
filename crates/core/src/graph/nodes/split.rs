//! Key/velocity/choke `Events -> Events` demuxer/router node ([`SplitSpec`]).

use super::NodeSpec;
use crate::graph::params::ParamSpec;
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Open-modular `Events -> Events` demuxer/router (`NodeBody::Split`).
///
/// Incoming `InPort::Events` streams merge and fan out across outgoing `SmartWire`s carrying
/// [`crate::graph::WirePayload::Events`] ([`crate::graph::EventRoute`]) payloads that filter
/// by MIDI key range and velocity window, optionally apply transpose/root overrides, and
/// establish a shared choke scope (`choke_scope_id = split_node_id`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitSpec {}

impl NodeSpec for SplitSpec {
    fn kind_label(&self) -> &'static str {
        "Split"
    }

    fn param_specs(&self) -> &'static [ParamSpec] {
        &[]
    }

    fn read_native_param(&self, _id: u16) -> Option<f32> {
        None
    }

    fn write_denorm_param(&mut self, _id: u16, _denorm: f32) -> bool {
        false
    }

    fn validate_spec(&self) -> Result<()> {
        Ok(())
    }
}
