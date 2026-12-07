//! Hardware-groovebox `Split` kit and `GroupScope::Poly` voice rigs for **"Iron Circuit"** (132 BPM · A minor):
//! - Dedicated `808 Kick` (`Sampler` -> `Filter` -> `Vca`) for clean `SidechainTrig` routing
//! - `TR-808` (15 percussion pads, MIT `../../factory-samples/tr-808/*.wav`, hi-hat choke group 1)
//! - `TR-909` (10 percussion pads, MIT `../../factory-samples/tr-909/*.wav`, hi-hat choke group 1)
//! - `Acid 303` (mono legato `Saw` -> 4-pole `AcidLowPass` -> `Drive::HardClip` diode clipper)
//! - `Fold Bass` (West-Coast `Triangle` + `Sine` -> `Drive::Fold` wavefolder -> `LowPass`)
//! - `Electro Stab` (Detroit chord `Sampler` `../../examples/demo/samples/brass-pad.wav`)
//! - `Gate Pad` (wide unison `Saw` + PWM `Pulse` polyphonic pad).

use anyhow::Result;
use cadence_core::dsp::{db_to_lin, env::EnvMode};
use cadence_core::graph::{
    BusSpec, CombineMode, EventRoute, GroupKind, GroupScope, InPort, NodeBody, NodeId, OutPort,
    ParamId, ProjectGraph, SafeTag, SplitSpec, WireCurve, WireId, WirePayload,
};
use cadence_core::mixer::DriveMode;
use cadence_core::rack::{
    drum_midi, DriveModule, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape,
    SamplerModule, VcaModule, VcoModule, Waveform,
};
use std::collections::BTreeSet;

pub const SAMPLER_COARSE: ParamId = ParamId(1);
pub const ENV_DECAY: ParamId = ParamId(3);
pub const FILTER_CUTOFF: ParamId = ParamId(1);
pub const FILTER_RES: ParamId = ParamId(2);
pub const DRIVE_AMOUNT: ParamId = ParamId(1);
pub const DRIVE_TONE: ParamId = ParamId(3);
pub const VCA_GAIN: ParamId = ParamId(0);

#[derive(Clone, Debug)]
pub struct KitPadHandles {
    pub sampler: NodeId,
    pub filter: NodeId,
    pub out_vca: NodeId,
}

#[derive(Clone, Debug)]
pub struct Tr808KitRig {
    pub split: NodeId,
    pub out_bus: NodeId,
    pub cp: KitPadHandles,
    pub cb: KitPadHandles,
    pub lc: KitPadHandles,
    pub hc: KitPadHandles,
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

    pub fn wire_audio_to(&self, g: &mut ProjectGraph, dst: NodeId) -> Result<()> {
        g.connect_wire(
            (self.out_bus, OutPort::Out),
            (dst, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Tr909KitRig {
    pub split: NodeId,
    pub out_bus: NodeId,
    pub sd: KitPadHandles,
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

    pub fn wire_audio_to(&self, g: &mut ProjectGraph, dst: NodeId) -> Result<()> {
        g.connect_wire(
            (self.out_bus, OutPort::Out),
            (dst, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PolyRig {
    pub pitch_in: NodeId,
    pub amp_env: NodeId,
    pub filter_env: Option<NodeId>,
    pub filter: NodeId,
    pub drive: Option<NodeId>,
    pub extra_wire: Option<WireId>,
    pub out_vca: NodeId,
}

impl PolyRig {
    pub fn wire_events(&self, g: &mut ProjectGraph, ev_node: NodeId) -> Result<()> {
        g.connect_wire(
            (ev_node, OutPort::Out),
            (self.pitch_in, InPort::PitchCv),
            WirePayload::signal_default(),
        )?;
        g.connect_wire(
            (ev_node, OutPort::Out),
            (self.amp_env, InPort::TrigIn),
            WirePayload::signal_default(),
        )?;
        if let Some(f_env) = self.filter_env {
            g.connect_wire(
                (ev_node, OutPort::Out),
                (f_env, InPort::TrigIn),
                WirePayload::signal_default(),
            )?;
        }
        Ok(())
    }
}

pub struct IronSynths {
    pub kick_808: PolyRig,
    pub tr808: Tr808KitRig,
    pub tr909: Tr909KitRig,
    pub acid_303: PolyRig,
    pub fold_bass: PolyRig,
    pub electro_stab: PolyRig,
    pub gate_pad: PolyRig,
}

struct PadRecipe<'a> {
    name: &'a str,
    midi: u8,
    rel_path: &'a str,
    gain_db: f32,
    choke_group: Option<u8>,
    cutoff_hz: f32,
    gated_decay_ms: Option<f32>,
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
            one_shot: r.gated_decay_ms.is_none(),
            level: 1.0,
            ..SamplerModule::default()
        }),
    )?;
    let flt = g.insert_node(
        format!("{prefix} {} Filter", r.name),
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: r.cutoff_hz,
            resonance: 0.08,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let gain_lin = db_to_lin(r.gain_db).clamp(0.05, 2.0);
    let (env, vca) = if let Some(decay_ms) = r.gated_decay_ms {
        let env_id = g.insert_node(
            format!("{prefix} {} Env", r.name),
            NodeBody::Env(EnvModule {
                mode: EnvMode::Adsr,
                attack_ms: 0.5,
                decay_ms,
                sustain: 0.0,
                release_ms: 45.0,
                ..EnvModule::default()
            }),
        )?;
        let vca_id = g.insert_node(
            format!("{prefix} {} VCA", r.name),
            NodeBody::Vca(VcaModule {
                gain: gain_lin,
                bias: 0.0,
            }),
        )?;
        g.connect_wire(
            (env_id, OutPort::Out),
            (vca_id, InPort::Cv),
            WirePayload::signal_default(),
        )?;
        (Some(env_id), vca_id)
    } else {
        let vca_id = g.insert_node(
            format!("{prefix} {} VCA", r.name),
            NodeBody::Vca(VcaModule {
                gain: gain_lin,
                bias: 1.0,
            }),
        )?;
        (None, vca_id)
    };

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

    let mut zone_nodes = BTreeSet::from([smp, flt, vca]);
    if let Some(e) = env {
        zone_nodes.insert(e);
    }
    members.extend(zone_nodes.iter().copied());

    Ok(KitPadHandles {
        sampler: smp,
        filter: flt,
        out_vca: vca,
    })
}

fn build_kick_808(g: &mut ProjectGraph) -> Result<PolyRig> {
    let smp = g.insert_node(
        "808 BD Sampler",
        NodeBody::Sampler(SamplerModule {
            path: Some("../../factory-samples/tr-808/01-bd.wav".into()),
            root_midi: drum_midi::BD,
            one_shot: false,
            level: 1.0,
            ..SamplerModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "808 BD Tone",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 4_800.0,
            resonance: 0.10,
            drive: 0.16,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let env = g.insert_node(
        "808 BD Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.4,
            decay_ms: 420.0,
            sustain: 0.0,
            release_ms: 80.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "808 BD VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.86,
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
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;

    let group = g.create_group(
        "808 Kick",
        GroupScope::Poly {
            voices: 1,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([smp, flt, env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Boom Decay", env, ENV_DECAY);
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Click Tone", flt, FILTER_CUTOFF);

    Ok(PolyRig {
        pitch_in: smp,
        amp_env: env,
        filter_env: None,
        filter: flt,
        drive: None,
        extra_wire: None,
        out_vca: vca,
    })
}

fn build_tr808_kit(g: &mut ProjectGraph) -> Result<Tr808KitRig> {
    let recipes = [
        PadRecipe {
            name: "SD",
            midi: drum_midi::SD,
            rel_path: "../../factory-samples/tr-808/02-sd.wav",
            gain_db: -1.4,
            choke_group: None,
            cutoff_hz: 18_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "LT",
            midi: drum_midi::LT,
            rel_path: "../../factory-samples/tr-808/03-lt.wav",
            gain_db: -2.0,
            choke_group: None,
            cutoff_hz: 15_000.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "MT",
            midi: drum_midi::MT,
            rel_path: "../../factory-samples/tr-808/04-mt.wav",
            gain_db: -2.0,
            choke_group: None,
            cutoff_hz: 15_000.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "HT",
            midi: drum_midi::HT,
            rel_path: "../../factory-samples/tr-808/05-ht.wav",
            gain_db: -2.0,
            choke_group: None,
            cutoff_hz: 16_000.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "RS",
            midi: drum_midi::RS,
            rel_path: "../../factory-samples/tr-808/06-rs.wav",
            gain_db: -2.4,
            choke_group: None,
            cutoff_hz: 17_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "CH",
            midi: drum_midi::CH,
            rel_path: "../../factory-samples/tr-808/07-ch.wav",
            gain_db: -4.8,
            choke_group: Some(1),
            cutoff_hz: 17_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "CP",
            midi: drum_midi::CP,
            rel_path: "../../factory-samples/tr-808/08-cp.wav",
            gain_db: -2.2,
            choke_group: None,
            cutoff_hz: 14_000.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "CB",
            midi: drum_midi::CB_OR_CR,
            rel_path: "../../factory-samples/tr-808/09-cb.wav",
            gain_db: -4.2,
            choke_group: None,
            cutoff_hz: 11_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "CY",
            midi: drum_midi::CY_OR_RD,
            rel_path: "../../factory-samples/tr-808/10-cy.wav",
            gain_db: -7.5,
            choke_group: None,
            cutoff_hz: 16_000.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "OH",
            midi: drum_midi::OH,
            rel_path: "../../factory-samples/tr-808/11-oh.wav",
            gain_db: -5.4,
            choke_group: Some(1),
            cutoff_hz: 16_000.0,
            gated_decay_ms: Some(260.0),
        },
        PadRecipe {
            name: "LC",
            midi: drum_midi::LC,
            rel_path: "../../factory-samples/tr-808/12-lc.wav",
            gain_db: -1.8,
            choke_group: None,
            cutoff_hz: 11_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "MC",
            midi: drum_midi::MC,
            rel_path: "../../factory-samples/tr-808/13-mc.wav",
            gain_db: -2.0,
            choke_group: None,
            cutoff_hz: 12_000.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "HC",
            midi: drum_midi::HC,
            rel_path: "../../factory-samples/tr-808/14-hc.wav",
            gain_db: -2.2,
            choke_group: None,
            cutoff_hz: 13_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "CL",
            midi: drum_midi::CL,
            rel_path: "../../factory-samples/tr-808/15-cl.wav",
            gain_db: -3.2,
            choke_group: None,
            cutoff_hz: 16_000.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "MA",
            midi: drum_midi::MA,
            rel_path: "../../factory-samples/tr-808/16-ma.wav",
            gain_db: -4.2,
            choke_group: None,
            cutoff_hz: 18_000.0,
            gated_decay_ms: None,
        },
    ];

    let split = g.insert_node("TR-808 Split", NodeBody::Split(SplitSpec::default()))?;
    let out_bus = g.insert_node("TR-808 Bus", NodeBody::Bus(BusSpec::group()))?;
    let mut members = BTreeSet::from([split, out_bus]);
    let mut pads = Vec::with_capacity(recipes.len());
    for r in &recipes {
        pads.push(insert_kit_pad(g, "808", split, out_bus, r, &mut members)?);
    }
    let cp = pads[6].clone();
    let cb = pads[7].clone();
    let lc = pads[10].clone();
    let hc = pads[12].clone();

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
        FILTER_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::B),
        "CB Tune",
        cb.sampler,
        SAMPLER_COARSE,
    );
    let _ = g.pin_group_macro(group, Some(SafeTag::T), "CB Tone", cb.filter, FILTER_CUTOFF);
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::A),
        "LC Tune",
        lc.sampler,
        SAMPLER_COARSE,
    );

    Ok(Tr808KitRig {
        split,
        out_bus,
        cp,
        cb,
        lc,
        hc,
    })
}

fn build_tr909_kit(g: &mut ProjectGraph) -> Result<Tr909KitRig> {
    let recipes = [
        PadRecipe {
            name: "SD",
            midi: drum_midi::SD,
            rel_path: "../../factory-samples/tr-909/02-sd.wav",
            gain_db: -2.2,
            choke_group: None,
            cutoff_hz: 18_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "LT",
            midi: drum_midi::LT,
            rel_path: "../../factory-samples/tr-909/03-lt.wav",
            gain_db: -2.6,
            choke_group: None,
            cutoff_hz: 15_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "MT",
            midi: drum_midi::MT,
            rel_path: "../../factory-samples/tr-909/04-mt.wav",
            gain_db: -2.6,
            choke_group: None,
            cutoff_hz: 15_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "HT",
            midi: drum_midi::HT,
            rel_path: "../../factory-samples/tr-909/05-ht.wav",
            gain_db: -2.6,
            choke_group: None,
            cutoff_hz: 16_000.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "RS",
            midi: drum_midi::RS,
            rel_path: "../../factory-samples/tr-909/06-rs.wav",
            gain_db: -3.2,
            choke_group: None,
            cutoff_hz: 17_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "CH",
            midi: drum_midi::CH,
            rel_path: "../../factory-samples/tr-909/07-ch.wav",
            gain_db: -5.2,
            choke_group: Some(1),
            cutoff_hz: 16_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "CP",
            midi: drum_midi::CP,
            rel_path: "../../factory-samples/tr-909/08-cp.wav",
            gain_db: -2.8,
            choke_group: None,
            cutoff_hz: 15_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "CR",
            midi: drum_midi::CB_OR_CR,
            rel_path: "../../factory-samples/tr-909/09-cr.wav",
            gain_db: -6.8,
            choke_group: None,
            cutoff_hz: 16_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "RD",
            midi: drum_midi::CY_OR_RD,
            rel_path: "../../factory-samples/tr-909/10-rd.wav",
            gain_db: -6.4,
            choke_group: None,
            cutoff_hz: 16_500.0,
            gated_decay_ms: None,
        },
        PadRecipe {
            name: "OH",
            midi: drum_midi::OH,
            rel_path: "../../factory-samples/tr-909/11-oh.wav",
            gain_db: -5.6,
            choke_group: Some(1),
            cutoff_hz: 15_000.0,
            gated_decay_ms: Some(280.0),
        },
    ];

    let split = g.insert_node("TR-909 Split", NodeBody::Split(SplitSpec::default()))?;
    let out_bus = g.insert_node("TR-909 Bus", NodeBody::Bus(BusSpec::group()))?;
    let mut members = BTreeSet::from([split, out_bus]);
    let mut pads = Vec::with_capacity(recipes.len());
    for r in &recipes {
        pads.push(insert_kit_pad(g, "909", split, out_bus, r, &mut members)?);
    }
    let sd = pads[0].clone();
    let ch = pads[5].clone();
    let oh = pads[9].clone();

    let group = g.create_group("TR-909", GroupScope::Visual, members)?;
    if let Some(grp) = g.group_mut(group) {
        grp.kind = GroupKind::Kit;
        grp.folded = true;
    }
    let _ = g.pin_group_macro(group, Some(SafeTag::S), "SD Level", sd.out_vca, VCA_GAIN);
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "CH Tone", ch.filter, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::O), "OH Tone", oh.filter, FILTER_CUTOFF);

    Ok(Tr909KitRig {
        split,
        out_bus,
        sd,
        ch,
        oh,
    })
}

fn build_acid_303(g: &mut ProjectGraph) -> Result<PolyRig> {
    let vco = g.insert_node(
        "303 Saw VCO",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.72,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "303 Acid Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::AcidLowPass,
            cutoff_hz: 520.0,
            resonance: 0.68,
            drive: 0.34,
            key_tracking: 0.35,
            vel_amount: 0.92,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let diode = g.insert_node(
        "303 Diode Clip",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::HardClip,
            drive: 0.30,
            asymmetry: 0.14,
            tone_hz: 4_800.0,
            output_db: -2.0,
            mix: 0.78,
        }),
    )?;
    let amp_env = g.insert_node(
        "303 Gate Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.5,
            decay_ms: 210.0,
            sustain: 0.55,
            release_ms: 55.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "303 Accent Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.2,
            decay_ms: 170.0,
            sustain: 0.0,
            release_ms: 60.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "303 VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.44,
            bias: 0.0,
        }),
    )?;

    g.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (flt, OutPort::Out),
        (diode, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (diode, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (amp_env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    let bite_wire = g.connect_wire(
        (flt_env, OutPort::Out),
        (flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 1.05,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let group = g.create_group(
        "Acid 303",
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 42.0,
        },
        BTreeSet::from([vco, flt, diode, amp_env, flt_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::R), "Resonance", flt, FILTER_RES);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Diode", diode, DRIVE_AMOUNT);
    let _ = g.pin_group_macro(group, Some(SafeTag::E), "Env Decay", flt_env, ENV_DECAY);

    Ok(PolyRig {
        pitch_in: vco,
        amp_env,
        filter_env: Some(flt_env),
        filter: flt,
        drive: Some(diode),
        extra_wire: Some(bite_wire),
        out_vca: vca,
    })
}

fn build_fold_bass(g: &mut ProjectGraph) -> Result<PolyRig> {
    let tri = g.insert_node(
        "Fold Triangle",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Triangle,
            level: 0.72,
            ..VcoModule::default()
        }),
    )?;
    let sub = g.insert_node(
        "Fold Sub Sine",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            tune_semitones: -12.0,
            level: 0.62,
            ..VcoModule::default()
        }),
    )?;
    let fold = g.insert_node(
        "West Wavefolder",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Fold,
            drive: 0.34,
            asymmetry: 0.12,
            tone_hz: 3_800.0,
            output_db: -1.5,
            mix: 0.76,
        }),
    )?;
    let flt = g.insert_node(
        "Fold LowPass",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 520.0,
            resonance: 0.20,
            drive: 0.18,
            key_tracking: 0.35,
            vel_amount: 0.65,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let amp_env = g.insert_node(
        "Fold Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 2.0,
            decay_ms: 195.0,
            sustain: 0.64,
            release_ms: 85.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Fold Snap Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.2,
            decay_ms: 145.0,
            sustain: 0.08,
            release_ms: 75.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Fold VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.58,
            bias: 0.0,
        }),
    )?;

    for osc in [tri, sub] {
        g.connect_wire(
            (osc, OutPort::Out),
            (fold, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
    }
    g.connect_wire(
        (fold, OutPort::Out),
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
    g.connect_wire(
        (flt_env, OutPort::Out),
        (flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.85,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let group = g.create_group(
        "Fold Bass",
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 20.0,
        },
        BTreeSet::from([tri, sub, fold, flt, amp_env, flt_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::F), "Fold Drive", fold, DRIVE_AMOUNT);
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);

    Ok(PolyRig {
        pitch_in: tri,
        amp_env,
        filter_env: Some(flt_env),
        filter: flt,
        drive: Some(fold),
        extra_wire: None,
        out_vca: vca,
    })
}

fn build_electro_stab(g: &mut ProjectGraph) -> Result<PolyRig> {
    let smp = g.insert_node(
        "Stab Sampler",
        NodeBody::Sampler(SamplerModule {
            path: Some("../../examples/demo/samples/brass-pad.wav".into()),
            root_midi: 60,
            one_shot: false,
            level: 0.90,
            ..SamplerModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Stab Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 2_300.0,
            resonance: 0.28,
            drive: 0.14,
            key_tracking: 0.40,
            vel_amount: 0.75,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let amp_env = g.insert_node(
        "Stab Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 3.0,
            decay_ms: 320.0,
            sustain: 0.24,
            release_ms: 260.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Stab Pluck Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.5,
            decay_ms: 210.0,
            sustain: 0.0,
            release_ms: 190.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Stab VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.44,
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
        (amp_env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (flt_env, OutPort::Out),
        (flt, InPort::Cv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.90,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let group = g.create_group(
        "Electro Stab",
        GroupScope::Poly {
            voices: 4,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([smp, flt, amp_env, flt_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Decay", amp_env, ENV_DECAY);

    Ok(PolyRig {
        pitch_in: smp,
        amp_env,
        filter_env: Some(flt_env),
        filter: flt,
        drive: None,
        extra_wire: None,
        out_vca: vca,
    })
}

fn build_gate_pad(g: &mut ProjectGraph) -> Result<PolyRig> {
    let saw = g.insert_node(
        "Pad Unison Saw",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.42,
            unison_voices: 3,
            unison_detune_cents: 15.0,
            unison_width: 0.85,
            ..VcoModule::default()
        }),
    )?;
    let pulse = g.insert_node(
        "Pad PWM Pulse",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Pulse,
            pulse_width: 0.45,
            fine_cents: -5.0,
            level: 0.38,
            unison_voices: 2,
            unison_detune_cents: 10.0,
            unison_width: 0.75,
            ..VcoModule::default()
        }),
    )?;
    let lfo = g.insert_node(
        "Pad PWM LFO",
        NodeBody::Lfo(LfoModule {
            shape: LfoShape::Sine,
            rate_hz: 0.36,
            retrigger: false,
            ..LfoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Pad Warm Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 2_600.0,
            resonance: 0.16,
            drive: 0.08,
            key_tracking: 0.30,
            vel_amount: 0.50,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let amp_env = g.insert_node(
        "Pad Slow Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 85.0,
            decay_ms: 620.0,
            sustain: 0.78,
            release_ms: 720.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Pad VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.36,
            bias: 0.0,
        }),
    )?;

    g.connect_wire(
        (lfo, OutPort::Out),
        (pulse, InPort::PwCv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.75,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    for osc in [saw, pulse] {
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

    let group = g.create_group(
        "Gate Pad",
        GroupScope::Poly {
            voices: 6,
            legato: false,
            glide_ms: 35.0,
        },
        BTreeSet::from([saw, pulse, lfo, flt, amp_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);

    Ok(PolyRig {
        pitch_in: saw,
        amp_env,
        filter_env: None,
        filter: flt,
        drive: None,
        extra_wire: None,
        out_vca: vca,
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
