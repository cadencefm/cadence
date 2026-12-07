//! Acid TB-303 `GroupScope::Poly` sub-graph builder and `SubgraphPresetCatalog` resolver.

use super::calibration::{push_notice_once, RBS_303_DRIVE, RBS_303_VOICE_GAIN_DB};
use super::controls::{
    ENV_PARAM_DECAY, FILTER_PARAM_CUTOFF, FILTER_PARAM_RESONANCE, FILTER_PARAM_VEL_MOD,
    TB303_CONTROLS, VCO_PARAM_TUNE, VCO_PARAM_WAVEFORM,
};
use crate::presets::SubgraphPresetCatalog;
use anyhow::Result;
use cadence_core::dsp::{db_to_lin, env::EnvMode};
use cadence_core::graph::{
    CombineMode, GroupId, GroupKind, GroupScope, InPort, NodeBody, NodeId, OutPort, ParamTarget,
    ProjectGraph, SafeTag, SubgraphPreset, WireCurve, WireId, WirePayload,
};
use cadence_core::rack::{
    EnvModule, FilterMode, FilterModule, PitchTracking, TriggerMode, VcaModule, VcoModule, Waveform,
};
use std::collections::BTreeSet;

/// Resolved handles into an instantiated TB-303 `GroupScope::Poly` sub-graph.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tb303Rig {
    pub group_id: GroupId,
    pub vco_id: NodeId,
    pub filter_id: NodeId,
    pub amp_env_id: NodeId,
    pub filter_env_id: NodeId,
    pub vca_id: NodeId,
    pub env_to_filter_wire: WireId,
}

impl Tb303Rig {
    #[inline]
    pub(super) fn entry_ports(&self) -> [(NodeId, InPort); 3] {
        [
            (self.vco_id, InPort::PitchCv),
            (self.amp_env_id, InPort::TrigIn),
            (self.filter_env_id, InPort::TrigIn),
        ]
    }

    #[inline]
    pub(super) fn exit_port(&self) -> (NodeId, OutPort) {
        (self.vca_id, OutPort::Out)
    }
}

fn try_insert_303_preset(
    graph: &mut ProjectGraph,
    name: &str,
    preset: &SubgraphPreset,
) -> Option<Tb303Rig> {
    // Verify topology on `preset.graph` before mutating `graph`.
    let vco_old = preset
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Vco(_)).then_some(id))?;
    let flt_old = preset
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Filter(_)).then_some(id))?;
    let vca_old = preset
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| matches!(n.body, NodeBody::Vca(_)).then_some(id))?;
    let (flt_env_old, env_wire_old) = preset.graph.wires().iter().find_map(|(&wid, w)| {
        if w.to == (flt_old, InPort::Cv)
            && matches!(
                preset.graph.node(w.from.0).map(|n| &n.body),
                Some(NodeBody::Env(_))
            )
        {
            Some((w.from.0, wid))
        } else {
            None
        }
    })?;
    let amp_env_old = preset
        .graph
        .wires()
        .values()
        .find_map(|w| {
            (w.to == (vca_old, InPort::Cv)
                && matches!(
                    preset.graph.node(w.from.0).map(|n| &n.body),
                    Some(NodeBody::Env(_))
                ))
            .then_some(w.from.0)
        })
        .unwrap_or(flt_env_old);

    let ins = graph.insert_preset(preset).ok()?;
    let members: BTreeSet<NodeId> = ins.node_map.values().copied().collect();
    let mono_scope = GroupScope::Poly {
        voices: 1,
        legato: true,
        glide_ms: 60.0,
    };

    let group_id = if let Some(&gid) = ins.group_map.values().next() {
        if let Some(g) = graph.group_mut(gid) {
            g.name = name.into();
            g.scope = mono_scope;
            g.kind = GroupKind::Voice;
            g.folded = true;
        }
        gid
    } else {
        let gid = graph.create_group(name, mono_scope, members).ok()?;
        if let Some(g) = graph.group_mut(gid) {
            g.folded = true;
        }
        gid
    };

    Some(Tb303Rig {
        group_id,
        vco_id: ins.node_map[&vco_old],
        filter_id: ins.node_map[&flt_old],
        amp_env_id: ins.node_map[&amp_env_old],
        filter_env_id: ins.node_map[&flt_env_old],
        vca_id: ins.node_map[&vca_old],
        env_to_filter_wire: ins.wire_map[&env_wire_old],
    })
}

fn build_synthesized_303(graph: &mut ProjectGraph, name: &str) -> Result<Tb303Rig> {
    let vco_id = graph.insert_node(
        format!("{name} VCO"),
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            tune_semitones: 0.0,
            fine_cents: 0.0,
            pulse_width: 0.50,
            phase_deg: 0.0,
            level: 1.0,
            pitch_tracking: PitchTracking::Chromatic,
            fixed_hz: 440.0,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_width: 0.0,
        }),
    )?;
    let filter_id = graph.insert_node(
        format!("{name} Filter"),
        NodeBody::Filter(FilterModule {
            mode: FilterMode::AcidLowPass,
            cutoff_hz: 440.0,
            resonance: 0.74,
            drive: RBS_303_DRIVE,
            key_tracking: 0.25,
            vel_amount: 2.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca_id = graph.insert_node(
        format!("{name} VCA"),
        NodeBody::Vca(VcaModule {
            gain: db_to_lin(RBS_303_VOICE_GAIN_DB).clamp(0.0, 2.0),
            bias: 0.0,
        }),
    )?;
    let amp_env_id = graph.insert_node(
        format!("{name} Amp Env"),
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.2,
            hold_ms: 0.0,
            decay_ms: 280.0,
            sustain: 0.58,
            release_ms: 55.0,
            trigger_mode: TriggerMode::Gate,
            delay_ms: 0.0,
            bursts: 1,
            burst_spacing_ms: 10.0,
        }),
    )?;
    let filter_env_id = graph.insert_node(
        format!("{name} Filter Env"),
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.5,
            hold_ms: 0.0,
            decay_ms: 210.0,
            sustain: 0.0,
            release_ms: 90.0,
            trigger_mode: TriggerMode::Gate,
            delay_ms: 0.0,
            bursts: 1,
            burst_spacing_ms: 10.0,
        }),
    )?;

    graph.connect_wire(
        (vco_id, OutPort::Out),
        (filter_id, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    graph.connect_wire(
        (filter_id, OutPort::Out),
        (vca_id, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    graph.connect_wire(
        (amp_env_id, OutPort::Out),
        (vca_id, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    let env_to_filter_wire = graph.connect_wire(
        (filter_env_id, OutPort::Out),
        (filter_id, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 1.0,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let group_id = graph.create_group(
        name,
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 60.0,
        },
        BTreeSet::from([vco_id, filter_id, vca_id, amp_env_id, filter_env_id]),
    )?;
    if let Some(g) = graph.group_mut(group_id) {
        g.folded = true;
    }

    Ok(Tb303Rig {
        group_id,
        vco_id,
        filter_id,
        amp_env_id,
        filter_env_id,
        vca_id,
        env_to_filter_wire,
    })
}

/// Build or instantiate a calibrated Acid TB-303 `GroupScope::Poly` sub-graph.
pub(super) fn build_tb303_subgraph(
    graph: &mut ProjectGraph,
    name: &str,
    params: &[u8; 9],
    vintage: bool,
    catalog: &SubgraphPresetCatalog,
    notices: &mut Vec<String>,
) -> Result<Tb303Rig> {
    let rig = match catalog
        .find("acid-303")
        .and_then(|entry| try_insert_303_preset(graph, name, &entry.preset))
    {
        Some(rig) => rig,
        None => {
            push_notice_once(
                notices,
                "Preset 'acid-303' missing; using synthesized Acid 303 Poly sub-graph".into(),
            );
            build_synthesized_303(graph, name)?
        }
    };

    // Enforce authentic Acid 303 oscillator, filter drive, and source headroom on preset or fallback.
    if let Some(NodeBody::Vco(vco)) = graph.node_mut(rig.vco_id).map(|n| &mut n.body) {
        vco.level = 1.0;
        vco.pulse_width = 0.50;
    }
    if let Some(NodeBody::Filter(flt)) = graph.node_mut(rig.filter_id).map(|n| &mut n.body) {
        flt.mode = FilterMode::AcidLowPass;
        flt.drive = RBS_303_DRIVE;
    }
    if let Some(NodeBody::Vca(vca)) = graph.node_mut(rig.vca_id).map(|n| &mut n.body) {
        vca.gain = db_to_lin(RBS_303_VOICE_GAIN_DB).clamp(0.0, 2.0);
    }

    // Apply all 7 static panel knobs (including official Vintage shorter filter decay).
    for spec in TB303_CONTROLS {
        let raw = params[usize::from(spec.ctrl)];
        let norm = spec.normalized(raw, vintage);
        match spec.resolve_target(&rig) {
            ParamTarget::Node { node, param } => {
                if let Some(n) = graph.node_mut(node) {
                    let _ = n.body.write_param_norm(param, norm);
                }
            }
            ParamTarget::Wire { wire, param } => {
                if let Some(w) = graph.wire_mut(wire) {
                    let _ = w.write_param_norm(param, norm);
                }
            }
        }
    }

    // Populate curated 303 macro pins onto the folded Poly group if none were supplied by a preset.
    let needs_pins = graph
        .group(rig.group_id)
        .is_some_and(|g| g.macro_pins.is_empty());
    if needs_pins {
        let pins = [
            (
                Some(SafeTag::C),
                "Cutoff",
                rig.filter_id,
                FILTER_PARAM_CUTOFF,
            ),
            (
                Some(SafeTag::R),
                "Resonance",
                rig.filter_id,
                FILTER_PARAM_RESONANCE,
            ),
            (
                Some(SafeTag::D),
                "Decay",
                rig.filter_env_id,
                ENV_PARAM_DECAY,
            ),
            (
                Some(SafeTag::A),
                "Accent",
                rig.filter_id,
                FILTER_PARAM_VEL_MOD,
            ),
            (Some(SafeTag::T), "Tune", rig.vco_id, VCO_PARAM_TUNE),
            (Some(SafeTag::W), "Waveform", rig.vco_id, VCO_PARAM_WAVEFORM),
        ];
        for (tag, label, nid, pid) in pins {
            let _ = graph.pin_group_macro(rig.group_id, tag, label, nid, pid);
        }
    }

    Ok(rig)
}
