//! Hardware-groovebox `Split` kit and `GroupScope::Poly` voice rigs for **"Iron Circuit"**
//! (132 BPM · A natural minor):
//! - Dedicated `808 Kick` (`Sampler` one-shot) routed into `808 Kit` bus for clean `SidechainTrig`
//!   ducking on `Synths` without false triggers from percussion pads
//! - `TR-808` (15 percussion pads, MIT `../../factory-samples/tr-808/*.wav`, hi-hat choke group 1)
//! - `TR-909` (10 percussion pads, MIT `../../factory-samples/tr-909/*.wav`, hi-hat choke group 1)
//! - `Acid 303` (mono legato `Saw` -> 4-pole nonlinear `AcidLowPass` with `vel_amount = 2.35` accents)
//! - `Fold Bass` (West-Coast mono legato `Triangle` + `Sine` -> `LowPass` -> `Drive::Fold` insert)
//! - `Electro Stab` (Detroit chord `Sampler` `../../examples/demo/samples/brass-pad.wav`)
//! - `Gate Pad` (wide 2-voice unison `Saw` + PWM `Pulse` polyphonic pad, `-11.0 dB` zone trim).

use anyhow::Result;
use cadence_core::dsp::{db_to_lin, env::EnvMode};
use cadence_core::graph::{
    BusSpec, CombineMode, EventRoute, GroupKind, GroupOutputStage, GroupScope, InPort, NodeBody,
    NodeId, OutPort, ProjectGraph, SafeTag, SplitSpec, WireCurve, WireId, WirePayload,
};
use cadence_core::rack::{
    drum_midi, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape, SamplerModule,
    TriggerMode, VcaModule, VcoModule, Waveform,
};
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub struct KitPadHandles {
    pub sampler: NodeId,
    pub filter: NodeId,
}

#[derive(Clone, Debug)]
pub struct Tr808KitRig {
    pub split: NodeId,
    pub out_bus: NodeId,
    pub cp: KitPadHandles,
    pub cb: KitPadHandles,
    pub lc: KitPadHandles,
    pub mc: KitPadHandles,
}

impl Tr808KitRig {
    pub fn wire_events(&self, g: &mut ProjectGraph, ev_node: NodeId) -> Result<()> {
        g.connect_wire(
            (ev_node, OutPort::Out),
            (self.split, InPort::Events),
            WirePayload::events_default(),
        )?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Tr909KitRig {
    pub split: NodeId,
    pub out_bus: NodeId,
    pub ch: KitPadHandles,
    pub oh: KitPadHandles,
}

impl Tr909KitRig {
    pub fn wire_events(&self, g: &mut ProjectGraph, ev_node: NodeId) -> Result<()> {
        g.connect_wire(
            (ev_node, OutPort::Out),
            (self.split, InPort::Events),
            WirePayload::events_default(),
        )?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct VoiceRig {
    pub event_in: NodeId,
    pub filter: Option<NodeId>,
    pub env_mod_wire: Option<WireId>,
    pub out_node: NodeId,
}

impl VoiceRig {
    pub fn wire_events(&self, g: &mut ProjectGraph, ev_node: NodeId) -> Result<()> {
        g.connect_wire(
            (ev_node, OutPort::Out),
            (self.event_in, InPort::Events),
            WirePayload::events_default(),
        )?;
        Ok(())
    }
}

pub struct IronSynths {
    pub kick_808: VoiceRig,
    pub tr808: Tr808KitRig,
    pub tr909: Tr909KitRig,
    pub acid_303: VoiceRig,
    pub fold_bass: VoiceRig,
    pub electro_stab: VoiceRig,
    pub gate_pad: VoiceRig,
}

struct PadRecipe<'a> {
    name: &'a str,
    midi: u8,
    rel_path: &'a str,
    gain_db: f32,
    choke_group: Option<u8>,
    cutoff_hz: f32,
}

fn insert_kit_pad(
    g: &mut ProjectGraph,
    prefix: &str,
    split: NodeId,
    kit_bus: NodeId,
    r: &PadRecipe<'_>,
    members: &mut BTreeSet<NodeId>,
) -> Result<KitPadHandles> {
    let smp = g.insert_node(
        format!("{prefix} {} Sampler", r.name),
        NodeBody::Sampler(SamplerModule {
            path: Some(r.rel_path.into()),
            root_midi: r.midi,
            one_shot: true,
            level: 1.0,
            ..SamplerModule::default()
        }),
    )?;
    let flt = g.insert_node(
        format!("{prefix} {} Filter", r.name),
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: r.cutoff_hz,
            resonance: 0.0,
            drive: 0.0,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node(
        format!("{prefix} {} VCA", r.name),
        NodeBody::Vca(VcaModule {
            gain: db_to_lin(r.gain_db).clamp(0.0, 2.0),
            bias: 0.0,
        }),
    )?;

    g.connect_wire(
        (smp, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;

    let mut route = EventRoute::single_pad(r.midi);
    route.choke_group = r.choke_group;
    g.connect_wire(
        (split, OutPort::Out),
        (smp, InPort::Events),
        WirePayload::Events(route),
    )?;

    members.extend([smp, flt, vca]);
    Ok(KitPadHandles {
        sampler: smp,
        filter: flt,
    })
}

fn build_kick_808(g: &mut ProjectGraph) -> Result<VoiceRig> {
    let smp = g.insert_node(
        "808 BD Sampler",
        NodeBody::Sampler(SamplerModule {
            path: Some("../../factory-samples/tr-808/01-bd.wav".into()),
            root_midi: drum_midi::BD,
            one_shot: true,
            level: 1.0,
            ..SamplerModule::default()
        }),
    )?;

    let group = g.create_group(
        "808 Kick",
        GroupScope::Poly {
            voices: 4,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([smp]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
    }
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::R),
        "Root",
        smp,
        SamplerModule::PARAM_ROOT_MIDI,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::T),
        "Coarse",
        smp,
        SamplerModule::PARAM_COARSE,
    );

    Ok(VoiceRig {
        event_in: smp,
        filter: None,
        env_mod_wire: None,
        out_node: smp,
    })
}

fn build_tr808_kit(g: &mut ProjectGraph) -> Result<Tr808KitRig> {
    let base = "../../factory-samples/tr-808";
    let recipes = [
        PadRecipe {
            name: "SD",
            midi: drum_midi::SD,
            rel_path: &format!("{base}/02-sd.wav"),
            gain_db: -0.2,
            choke_group: None,
            cutoff_hz: 20_000.0,
        },
        PadRecipe {
            name: "LT",
            midi: drum_midi::LT,
            rel_path: &format!("{base}/03-lt.wav"),
            gain_db: 0.0,
            choke_group: None,
            cutoff_hz: 16_000.0,
        },
        PadRecipe {
            name: "MT",
            midi: drum_midi::MT,
            rel_path: &format!("{base}/04-mt.wav"),
            gain_db: 0.0,
            choke_group: None,
            cutoff_hz: 16_000.0,
        },
        PadRecipe {
            name: "HT",
            midi: drum_midi::HT,
            rel_path: &format!("{base}/05-ht.wav"),
            gain_db: 0.0,
            choke_group: None,
            cutoff_hz: 16_000.0,
        },
        PadRecipe {
            name: "RS",
            midi: drum_midi::RS,
            rel_path: &format!("{base}/06-rs.wav"),
            gain_db: 0.4,
            choke_group: None,
            cutoff_hz: 18_000.0,
        },
        PadRecipe {
            name: "CH",
            midi: drum_midi::CH,
            rel_path: &format!("{base}/07-ch.wav"),
            gain_db: -3.4,
            choke_group: Some(1),
            cutoff_hz: 18_000.0,
        },
        PadRecipe {
            name: "CP",
            midi: drum_midi::CP,
            rel_path: &format!("{base}/08-cp.wav"),
            gain_db: -0.5,
            choke_group: None,
            cutoff_hz: 14_000.0,
        },
        PadRecipe {
            name: "CB",
            midi: drum_midi::CB_OR_CR,
            rel_path: &format!("{base}/09-cb.wav"),
            gain_db: -2.4,
            choke_group: None,
            cutoff_hz: 12_000.0,
        },
        PadRecipe {
            name: "CY",
            midi: drum_midi::CY_OR_RD,
            rel_path: &format!("{base}/10-cy.wav"),
            gain_db: -6.5,
            choke_group: None,
            cutoff_hz: 16_000.0,
        },
        PadRecipe {
            name: "OH",
            midi: drum_midi::OH,
            rel_path: &format!("{base}/11-oh.wav"),
            gain_db: -4.2,
            choke_group: Some(1),
            cutoff_hz: 16_000.0,
        },
        PadRecipe {
            name: "LC",
            midi: drum_midi::LC,
            rel_path: &format!("{base}/12-lc.wav"),
            gain_db: 1.0,
            choke_group: None,
            cutoff_hz: 12_000.0,
        },
        PadRecipe {
            name: "MC",
            midi: drum_midi::MC,
            rel_path: &format!("{base}/13-mc.wav"),
            gain_db: 0.8,
            choke_group: None,
            cutoff_hz: 12_000.0,
        },
        PadRecipe {
            name: "HC",
            midi: drum_midi::HC,
            rel_path: &format!("{base}/14-hc.wav"),
            gain_db: 0.8,
            choke_group: None,
            cutoff_hz: 14_000.0,
        },
        PadRecipe {
            name: "CL",
            midi: drum_midi::CL,
            rel_path: &format!("{base}/15-cl.wav"),
            gain_db: -0.2,
            choke_group: None,
            cutoff_hz: 16_000.0,
        },
        PadRecipe {
            name: "MA",
            midi: drum_midi::MA,
            rel_path: &format!("{base}/16-ma.wav"),
            gain_db: -1.8,
            choke_group: None,
            cutoff_hz: 18_000.0,
        },
    ];

    let split = g.insert_node("TR-808 Split", NodeBody::Split(SplitSpec::default()))?;
    let mut bus_spec = BusSpec::group();
    bus_spec.gain = 0.78;
    bus_spec.pan = 0.0;
    let out_bus = g.insert_node("808 Kit", NodeBody::Bus(bus_spec))?;
    let mut members = BTreeSet::from([split, out_bus]);
    let mut pads = Vec::with_capacity(recipes.len());
    for r in &recipes {
        pads.push(insert_kit_pad(g, "808", split, out_bus, r, &mut members)?);
    }
    let cp = pads[6].clone();
    let cb = pads[7].clone();
    let lc = pads[10].clone();
    let mc = pads[11].clone();

    let group = g.create_group("TR-808", GroupScope::Visual, members)?;
    if let Some(grp) = g.group_mut(group) {
        grp.kind = GroupKind::Kit;
        grp.folded = true;
    }
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::C),
        "CP Cutoff",
        cp.filter,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::B),
        "CB Tune",
        cb.sampler,
        SamplerModule::PARAM_COARSE,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::T),
        "CB Cutoff",
        cb.filter,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::M),
        "MC Cutoff",
        mc.filter,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::F),
        "LC Fine",
        lc.sampler,
        SamplerModule::PARAM_FINE,
    );

    Ok(Tr808KitRig {
        split,
        out_bus,
        cp,
        cb,
        lc,
        mc,
    })
}

fn build_tr909_kit(g: &mut ProjectGraph) -> Result<Tr909KitRig> {
    let base = "../../factory-samples/tr-909";
    let recipes = [
        PadRecipe {
            name: "SD",
            midi: drum_midi::SD,
            rel_path: &format!("{base}/02-sd.wav"),
            gain_db: 0.5,
            choke_group: None,
            cutoff_hz: 18_000.0,
        },
        PadRecipe {
            name: "LT",
            midi: drum_midi::LT,
            rel_path: &format!("{base}/03-lt.wav"),
            gain_db: 1.2,
            choke_group: None,
            cutoff_hz: 16_000.0,
        },
        PadRecipe {
            name: "MT",
            midi: drum_midi::MT,
            rel_path: &format!("{base}/04-mt.wav"),
            gain_db: 1.2,
            choke_group: None,
            cutoff_hz: 16_000.0,
        },
        PadRecipe {
            name: "HT",
            midi: drum_midi::HT,
            rel_path: &format!("{base}/05-ht.wav"),
            gain_db: 1.2,
            choke_group: None,
            cutoff_hz: 16_000.0,
        },
        PadRecipe {
            name: "RS",
            midi: drum_midi::RS,
            rel_path: &format!("{base}/06-rs.wav"),
            gain_db: 1.8,
            choke_group: None,
            cutoff_hz: 18_000.0,
        },
        PadRecipe {
            name: "CH",
            midi: drum_midi::CH,
            rel_path: &format!("{base}/07-ch.wav"),
            gain_db: -3.2,
            choke_group: Some(1),
            cutoff_hz: 16_500.0,
        },
        PadRecipe {
            name: "CP",
            midi: drum_midi::CP,
            rel_path: &format!("{base}/08-cp.wav"),
            gain_db: -0.8,
            choke_group: None,
            cutoff_hz: 15_000.0,
        },
        PadRecipe {
            name: "CR",
            midi: drum_midi::CB_OR_CR,
            rel_path: &format!("{base}/09-cr.wav"),
            gain_db: -5.4,
            choke_group: None,
            cutoff_hz: 16_000.0,
        },
        PadRecipe {
            name: "RD",
            midi: drum_midi::CY_OR_RD,
            rel_path: &format!("{base}/10-rd.wav"),
            gain_db: -3.4,
            choke_group: None,
            cutoff_hz: 17_000.0,
        },
        PadRecipe {
            name: "OH",
            midi: drum_midi::OH,
            rel_path: &format!("{base}/11-oh.wav"),
            gain_db: -2.2,
            choke_group: Some(1),
            cutoff_hz: 15_500.0,
        },
    ];

    let split = g.insert_node("TR-909 Split", NodeBody::Split(SplitSpec::default()))?;
    let mut bus_spec = BusSpec::group();
    bus_spec.gain = 0.62;
    bus_spec.pan = 0.04;
    let out_bus = g.insert_node("909 Kit", NodeBody::Bus(bus_spec))?;
    let mut members = BTreeSet::from([split, out_bus]);
    let mut pads = Vec::with_capacity(recipes.len());
    for r in &recipes {
        pads.push(insert_kit_pad(g, "909", split, out_bus, r, &mut members)?);
    }
    let ch = pads[5].clone();
    let oh = pads[9].clone();

    let group = g.create_group("TR-909", GroupScope::Visual, members)?;
    if let Some(grp) = g.group_mut(group) {
        grp.kind = GroupKind::Kit;
        grp.folded = true;
    }
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::C),
        "CH Cutoff",
        ch.filter,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::O),
        "OH Cutoff",
        oh.filter,
        FilterModule::PARAM_CUTOFF,
    );

    Ok(Tr909KitRig {
        split,
        out_bus,
        ch,
        oh,
    })
}

fn build_acid_303(g: &mut ProjectGraph) -> Result<VoiceRig> {
    let vco = g.insert_node(
        "303 VCO",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.92,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Acid Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::AcidLowPass,
            cutoff_hz: 420.0,
            resonance: 0.72,
            drive: 0.32,
            key_tracking: 0.28,
            vel_amount: 2.35,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node("303 VCA", NodeBody::Vca(VcaModule::default()))?;
    let amp_env = g.insert_node(
        "303 Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.0,
            decay_ms: 260.0,
            sustain: 0.56,
            release_ms: 52.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "303 Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.2,
            decay_ms: 215.0,
            sustain: 0.0,
            release_ms: 85.0,
            ..EnvModule::default()
        }),
    )?;

    g.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (amp_env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    let env_mod_wire = g.connect_wire(
        (flt_env, OutPort::Out),
        (flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 2.75 / 2.0, // Scales via cable_default_amount(Filter, Cv)=2.0 -> 2.75 oct
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let group = g.create_group(
        "Acid 303",
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 56.0,
        },
        BTreeSet::from([vco, flt, vca, amp_env, flt_env]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.56,
            pan: 0.0,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::C),
        "Cutoff",
        flt,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::R),
        "Res",
        flt,
        FilterModule::PARAM_RESONANCE,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::D),
        "Decay",
        flt_env,
        EnvModule::PARAM_DECAY,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::A),
        "Accent",
        flt,
        FilterModule::PARAM_VEL_AMOUNT,
    );

    Ok(VoiceRig {
        event_in: vco,
        filter: Some(flt),
        env_mod_wire: Some(env_mod_wire),
        out_node: vca,
    })
}

fn build_fold_bass(g: &mut ProjectGraph) -> Result<VoiceRig> {
    let vco_a = g.insert_node(
        "Fold VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Triangle,
            level: 0.88,
            ..VcoModule::default()
        }),
    )?;
    let vco_b = g.insert_node(
        "Fold VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            fine_cents: 3.0,
            level: 0.44,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Fold Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 680.0,
            resonance: 0.22,
            drive: 0.16,
            key_tracking: 0.18,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node("Fold VCA", NodeBody::Vca(VcaModule::default()))?;
    let amp_env = g.insert_node(
        "Fold Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.2,
            decay_ms: 220.0,
            sustain: 0.72,
            release_ms: 68.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Fold Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.8,
            decay_ms: 135.0,
            sustain: 0.16,
            release_ms: 150.0,
            ..EnvModule::default()
        }),
    )?;

    for osc in [vco_a, vco_b] {
        g.connect_wire(
            (osc, OutPort::Out),
            (flt, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
    }
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (amp_env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (flt_env, OutPort::Out),
        (flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 1.9 / 2.0, // Scales to 1.9 oct
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let group = g.create_group(
        "Fold Bass",
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 22.0,
        },
        BTreeSet::from([vco_a, vco_b, flt, vca, amp_env, flt_env]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.50,
            pan: 0.0,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::C),
        "Cutoff",
        flt,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::R),
        "Res",
        flt,
        FilterModule::PARAM_RESONANCE,
    );

    Ok(VoiceRig {
        event_in: vco_a,
        filter: Some(flt),
        env_mod_wire: None,
        out_node: vca,
    })
}

fn build_electro_stab(g: &mut ProjectGraph) -> Result<VoiceRig> {
    let smp = g.insert_node(
        "Stab Sampler",
        NodeBody::Sampler(SamplerModule {
            path: Some("../../examples/demo/samples/brass-pad.wav".into()),
            root_midi: 60,
            one_shot: false,
            level: 1.0,
            ..SamplerModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Stab Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 3_600.0,
            resonance: 0.24,
            drive: 0.0,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node("Stab VCA", NodeBody::Vca(VcaModule::default()))?;
    let amp_env = g.insert_node(
        "Stab Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.5,
            decay_ms: 235.0,
            sustain: 0.22,
            release_ms: 145.0,
            trigger_mode: TriggerMode::Gate,
            ..EnvModule::default()
        }),
    )?;

    g.connect_wire(
        (smp, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (amp_env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;

    let group = g.create_group(
        "Electro Stab",
        GroupScope::Poly {
            voices: 8,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([smp, flt, vca, amp_env]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
    }
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::C),
        "Cutoff",
        flt,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::D),
        "Decay",
        amp_env,
        EnvModule::PARAM_DECAY,
    );

    Ok(VoiceRig {
        event_in: smp,
        filter: Some(flt),
        env_mod_wire: None,
        out_node: vca,
    })
}

fn build_gate_pad(g: &mut ProjectGraph) -> Result<VoiceRig> {
    let vco_a = g.insert_node(
        "Pad VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            fine_cents: -9.0,
            level: 0.48,
            unison_voices: 2,
            unison_detune_cents: 11.0,
            unison_width: 0.86,
            ..VcoModule::default()
        }),
    )?;
    let vco_b = g.insert_node(
        "Pad VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Pulse,
            fine_cents: 9.0,
            pulse_width: 0.38,
            level: 0.42,
            unison_voices: 2,
            unison_detune_cents: 11.0,
            unison_width: 0.86,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Pad Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 5_600.0,
            resonance: 0.14,
            drive: 0.08,
            key_tracking: 0.28,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Pad VCA",
        NodeBody::Vca(VcaModule {
            gain: db_to_lin(-11.0), // Exact -11.0 dB zone trim
            bias: 0.0,
        }),
    )?;
    let amp_env = g.insert_node(
        "Pad Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 28.0,
            decay_ms: 520.0,
            sustain: 0.86,
            release_ms: 280.0,
            ..EnvModule::default()
        }),
    )?;
    let lfo = g.insert_node(
        "Pad LFO",
        NodeBody::Lfo(LfoModule {
            shape: LfoShape::Sine,
            rate_hz: 0.28,
            retrigger: false,
            ..LfoModule::default()
        }),
    )?;

    for osc in [vco_a, vco_b] {
        g.connect_wire(
            (osc, OutPort::Out),
            (flt, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
    }
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (amp_env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (lfo, OutPort::Out),
        (flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.12 / 2.0, // Scales to 0.12 oct
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (lfo, OutPort::Out),
        (vco_b, InPort::PwCv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.18 / 0.20, // Scales via cable_default_amount(_, PwCv)=0.20 -> 0.18 PW
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let group = g.create_group(
        "Gate Pad",
        GroupScope::Poly {
            voices: 16,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([vco_a, vco_b, flt, vca, amp_env, lfo]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
    }
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::C),
        "Cutoff",
        flt,
        FilterModule::PARAM_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::R),
        "Res",
        flt,
        FilterModule::PARAM_RESONANCE,
    );

    Ok(VoiceRig {
        event_in: vco_a,
        filter: Some(flt),
        env_mod_wire: None,
        out_node: vca,
    })
}

pub fn build_all_synths(g: &mut ProjectGraph) -> Result<IronSynths> {
    Ok(IronSynths {
        kick_808: build_kick_808(g)?,
        tr808: build_tr808_kit(g)?,
        tr909: build_tr909_kit(g)?,
        acid_303: build_acid_303(g)?,
        fold_bass: build_fold_bass(g)?,
        electro_stab: build_electro_stab(g)?,
        gate_pad: build_gate_pad(g)?,
    })
}
