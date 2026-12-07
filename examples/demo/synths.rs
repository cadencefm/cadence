//! Synthesized and sampled voice rigs and `Split` drum kit for **"Afterglow"**.

use anyhow::Result;
use cadence_core::dsp::{db_to_lin, env::EnvMode};
use cadence_core::graph::{
    BusSpec, CombineMode, EventRoute, GroupKind, GroupOutputStage, GroupScope, InPort, NodeBody,
    NodeId, OutPort, ParamId, ProjectGraph, SafeTag, SplitSpec, WireCurve, WireId, WirePayload,
};
use cadence_core::rack::{
    drum_midi, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape, NoiseColor, NoiseModule,
    PitchTracking, SamplerModule, TriggerMode, VcaModule, VcoModule, Waveform,
};
use std::collections::BTreeSet;
use std::f32::consts::{FRAC_PI_4, SQRT_2};

pub const VCO_TUNE: ParamId = VcoModule::PARAM_TUNE;
pub const VCO_LEVEL: ParamId = VcoModule::PARAM_LEVEL;
pub const SAMPLER_COARSE: ParamId = SamplerModule::PARAM_COARSE;
pub const ENV_ATTACK: ParamId = EnvModule::PARAM_ATTACK;
pub const ENV_DECAY: ParamId = EnvModule::PARAM_DECAY;
pub const ENV_RELEASE: ParamId = EnvModule::PARAM_RELEASE;
pub const FILTER_CUTOFF: ParamId = FilterModule::PARAM_CUTOFF;
pub const FILTER_RES: ParamId = FilterModule::PARAM_RESONANCE;
pub const FILTER_DRIVE: ParamId = FilterModule::PARAM_DRIVE;
pub const NOISE_LEVEL: ParamId = NoiseModule::PARAM_LEVEL;
pub const VCA_GAIN: ParamId = VcaModule::PARAM_GAIN;

const F1_HZ: f32 = 43.653_53; // Exact MIDI 29 (F1) tonic kick frequency

#[derive(Clone, Debug)]
pub struct EdmPadHandles {
    pub sampler: NodeId,
    pub filter: NodeId,
    pub pan_bus: Option<NodeId>,
}

#[derive(Clone, Debug)]
pub struct EdmKitRig {
    pub split: NodeId,
    pub out_bus: NodeId,
    pub master_filter: NodeId,
    pub sd: EdmPadHandles,
    pub ch: EdmPadHandles,
    pub oh: EdmPadHandles,
    pub rs: EdmPadHandles,
}

impl EdmKitRig {
    /// Connect an `Events` stream to the `Split` router input of `EDM Kit`.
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
pub struct PolySynthRig {
    pub pitch_in: NodeId,
    pub pitch_in_b: Option<NodeId>,
    pub amp_env: NodeId,
    pub filter: NodeId,
    pub extra_wire: Option<WireId>,
    pub out_node: NodeId,
}

impl PolySynthRig {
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
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct AfterglowSynths {
    pub kick: PolySynthRig,
    pub edm_kit: EdmKitRig,
    pub perc: PolySynthRig,
    pub bass: PolySynthRig,
    pub supersaw: PolySynthRig,
    pub lead: PolySynthRig,
    pub arp: PolySynthRig,
    pub bell: PolySynthRig,
    pub fx_sweep: PolySynthRig,
}

fn wire_sig(
    g: &mut ProjectGraph,
    src: NodeId,
    dst: NodeId,
    port: InPort,
    amount: f32,
) -> Result<WireId> {
    g.connect_wire(
        (src, OutPort::Out),
        (dst, port),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount,
            range: None,
            curve: WireCurve::Linear,
        },
    )
}

/// Compensation scaling equal-power stereo balance (`pan_stereo_balance`) back to
/// constant-power mono voice panning (`pan_mono_equal_power`) when `OutNode` runs at `pan = 0`.
#[inline]
fn equal_power_pan_comp(pan: f32) -> f32 {
    SQRT_2 * ((1.0 + pan.abs().clamp(0.0, 1.0)) * FRAC_PI_4).sin()
}

struct PadRecipe<'a> {
    name: &'a str,
    midi: u8,
    file: &'a str,
    gain_db: f32,
    pan: f32,
    choke_group: Option<u8>,
    coarse: i16,
    cutoff_hz: f32,
    gated_decay_ms: Option<f32>,
}

fn build_edm_pad(
    g: &mut ProjectGraph,
    split: NodeId,
    kit_bus: NodeId,
    r: PadRecipe<'_>,
    all_members: &mut BTreeSet<NodeId>,
) -> Result<EdmPadHandles> {
    let smp = g.insert_node(
        format!("{} Sampler", r.name),
        NodeBody::Sampler(SamplerModule {
            path: Some(format!("../../factory-samples/edm-kit/{}", r.file)),
            root_midi: r.midi,
            coarse_semitones: r.coarse,
            one_shot: true,
            level: 1.0,
            ..SamplerModule::default()
        }),
    )?;
    let flt = g.insert_node(
        format!("{} Filter", r.name),
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: r.cutoff_hz,
            resonance: 0.04,
            drive: 0.0,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node(
        format!("{} VCA", r.name),
        NodeBody::Vca(VcaModule {
            gain: db_to_lin(r.gain_db).clamp(0.0, 2.0),
            bias: 0.0,
        }),
    )?;
    wire_sig(g, smp, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, flt, vca, InPort::AudioIn, 1.0)?;

    let mut route = EventRoute::single_pad(r.midi);
    route.choke_group = r.choke_group;
    g.connect_wire(
        (split, OutPort::Out),
        (smp, InPort::Events),
        WirePayload::Events(route),
    )?;

    let mut nodes = BTreeSet::from([smp, flt, vca]);
    if let Some(decay_ms) = r.gated_decay_ms {
        let eid = g.insert_node(
            format!("{} Env", r.name),
            NodeBody::Env(EnvModule {
                mode: EnvMode::Adsr,
                attack_ms: 0.1,
                decay_ms,
                sustain: 0.0,
                release_ms: 30.0,
                trigger_mode: TriggerMode::OneShot,
                ..EnvModule::default()
            }),
        )?;
        wire_sig(g, eid, vca, InPort::Cv, 1.0)?;
        nodes.insert(eid);
    }

    let pan_bus = if r.pan.abs() > 1e-4 {
        let mut spec = BusSpec::group();
        spec.pan = r.pan;
        spec.gain = equal_power_pan_comp(r.pan);
        let pb = g.insert_node(format!("{} Pan", r.name), NodeBody::Bus(spec))?;
        wire_sig(g, vca, pb, InPort::AudioIn, 1.0)?;
        wire_sig(g, pb, kit_bus, InPort::AudioIn, 1.0)?;
        nodes.insert(pb);
        Some(pb)
    } else {
        wire_sig(g, vca, kit_bus, InPort::AudioIn, 1.0)?;
        None
    };

    all_members.extend(nodes.iter().copied());

    Ok(EdmPadHandles {
        sampler: smp,
        filter: flt,
        pan_bus,
    })
}

fn build_edm_kit(g: &mut ProjectGraph) -> Result<EdmKitRig> {
    let split = g.insert_node("EDM Kit Split", NodeBody::Split(SplitSpec::default()))?;
    let mut kit_bus_spec = BusSpec::group();
    kit_bus_spec.gain = 0.72;
    let out_bus = g.insert_node("EDM Kit Bus", NodeBody::Bus(kit_bus_spec))?;
    let master_filter = g.insert_node(
        "EDM Kit Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 16_500.0,
            resonance: 0.04,
            drive: 0.0,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    g.attach_bus_insert(out_bus, master_filter, None)?;
    let mut members = BTreeSet::from([split, out_bus, master_filter]);

    let sd = build_edm_pad(
        g,
        split,
        out_bus,
        PadRecipe {
            name: "SD",
            midi: drum_midi::SD,
            file: "02-sd.wav",
            gain_db: -2.0,
            pan: 0.0,
            choke_group: None,
            coarse: 0,
            cutoff_hz: 16_500.0,
            gated_decay_ms: None,
        },
        &mut members,
    )?;
    let _cp = build_edm_pad(
        g,
        split,
        out_bus,
        PadRecipe {
            name: "CP",
            midi: drum_midi::CP,
            file: "08-cp.wav",
            gain_db: -2.5,
            pan: 0.0,
            choke_group: None,
            coarse: 0,
            cutoff_hz: 18_500.0,
            gated_decay_ms: None,
        },
        &mut members,
    )?;
    let ch = build_edm_pad(
        g,
        split,
        out_bus,
        PadRecipe {
            name: "CH",
            midi: drum_midi::CH,
            file: "07-ch.wav",
            gain_db: -4.5,
            pan: 0.26,
            choke_group: Some(1),
            coarse: 0,
            cutoff_hz: 15_500.0,
            gated_decay_ms: None,
        },
        &mut members,
    )?;
    let oh = build_edm_pad(
        g,
        split,
        out_bus,
        PadRecipe {
            name: "OH",
            midi: drum_midi::OH,
            file: "11-oh.wav",
            gain_db: -3.5,
            pan: 0.32,
            choke_group: Some(1),
            coarse: 0,
            cutoff_hz: 17_500.0,
            gated_decay_ms: Some(320.0),
        },
        &mut members,
    )?;
    let _cr = build_edm_pad(
        g,
        split,
        out_bus,
        PadRecipe {
            name: "CR",
            midi: drum_midi::CB_OR_CR,
            file: "09-cr.wav",
            gain_db: -5.5,
            pan: -0.28,
            choke_group: None,
            coarse: 0,
            cutoff_hz: 16_500.0,
            gated_decay_ms: None,
        },
        &mut members,
    )?;
    let _rd = build_edm_pad(
        g,
        split,
        out_bus,
        PadRecipe {
            name: "RD",
            midi: drum_midi::CY_OR_RD,
            file: "10-rd.wav",
            gain_db: -6.0,
            pan: 0.36,
            choke_group: None,
            coarse: 0,
            cutoff_hz: 15_000.0,
            gated_decay_ms: None,
        },
        &mut members,
    )?;
    let _lt = build_edm_pad(
        g,
        split,
        out_bus,
        PadRecipe {
            name: "LT",
            midi: drum_midi::LT,
            file: "03-lt.wav",
            gain_db: -3.5,
            pan: -0.38,
            choke_group: None,
            coarse: -1,
            cutoff_hz: 9_500.0,
            gated_decay_ms: None,
        },
        &mut members,
    )?;
    let _ht = build_edm_pad(
        g,
        split,
        out_bus,
        PadRecipe {
            name: "HT",
            midi: drum_midi::HT,
            file: "05-ht.wav",
            gain_db: -3.5,
            pan: 0.34,
            choke_group: None,
            coarse: 1,
            cutoff_hz: 12_000.0,
            gated_decay_ms: None,
        },
        &mut members,
    )?;
    let rs = build_edm_pad(
        g,
        split,
        out_bus,
        PadRecipe {
            name: "RS",
            midi: drum_midi::RS,
            file: "06-rs.wav",
            gain_db: -6.0,
            pan: -0.30,
            choke_group: None,
            coarse: 0,
            cutoff_hz: 13_500.0,
            gated_decay_ms: None,
        },
        &mut members,
    )?;

    let group = g.create_group("EDM Kit", GroupScope::Visual, members)?;
    if let Some(grp) = g.group_mut(group) {
        grp.kind = GroupKind::Kit;
        grp.folded = true;
    }
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::P),
        "SD Pitch",
        sd.sampler,
        SAMPLER_COARSE,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::S),
        "SD Cutoff",
        sd.filter,
        FILTER_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::C),
        "CH Cutoff",
        ch.filter,
        FILTER_CUTOFF,
    );
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::O),
        "OH Cutoff",
        oh.filter,
        FILTER_CUTOFF,
    );
    if let Some(rs_pan) = rs.pan_bus {
        let _ = g.pin_group_macro(
            group,
            Some(SafeTag::R),
            "RS Pan",
            rs_pan,
            BusSpec::PARAM_PAN,
        );
    }

    Ok(EdmKitRig {
        split,
        out_bus,
        master_filter,
        sd,
        ch,
        oh,
        rs,
    })
}

/// Sculpted F1 Analog Kick (pure sine body + crisp transient click, fixed at 43.65 Hz).
fn build_club_kick(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let body_vco = g.insert_node(
        "Kick Body VCO",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            level: 1.0,
            pitch_tracking: PitchTracking::Fixed,
            fixed_hz: F1_HZ,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_width: 0.0,
            ..VcoModule::default()
        }),
    )?;
    let pitch_env = g.insert_node(
        "Kick Pitch Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::HoldDecay,
            attack_ms: 0.1,
            decay_ms: 27.0,
            sustain: 0.0,
            release_ms: 20.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Kick Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 7_800.0,
            resonance: 0.05,
            drive: 0.34,
            ..FilterModule::default()
        }),
    )?;
    let body_vca = g.insert_node("Kick Body VCA", NodeBody::Vca(VcaModule::default()))?;
    let amp_env = g.insert_node(
        "Kick Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.15,
            decay_ms: 235.0,
            sustain: 0.0,
            release_ms: 32.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let click_noise = g.insert_node(
        "Kick Click Noise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 2_600.0,
            lowpass_hz: 7_800.0,
            level: 0.16,
        }),
    )?;
    let click_vca = g.insert_node("Kick Click VCA", NodeBody::Vca(VcaModule::default()))?;
    let click_env = g.insert_node(
        "Kick Click Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 3.2,
            sustain: 0.0,
            release_ms: 5.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let sum_vca = g.insert_node("Kick Out VCA", NodeBody::Vca(VcaModule::default()))?;

    // 31.0 semitone pitch sweep (`PitchCv` cable default = 12.0 st)
    wire_sig(g, pitch_env, body_vco, InPort::PitchCv, 31.0 / 12.0)?;
    wire_sig(g, body_vco, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, flt, body_vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, amp_env, body_vca, InPort::Cv, 1.0)?;
    wire_sig(g, body_vca, sum_vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, click_noise, click_vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, click_env, click_vca, InPort::Cv, 1.0)?;
    wire_sig(g, click_vca, sum_vca, InPort::AudioIn, 1.0)?;

    let group = g.create_group(
        "Kick",
        GroupScope::Poly {
            voices: 4,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([
            body_vco,
            pitch_env,
            flt,
            body_vca,
            amp_env,
            click_noise,
            click_vca,
            click_env,
            sum_vca,
        ]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.88,
            pan: 0.0,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(group, Some(SafeTag::P), "Pitch Dec", pitch_env, ENV_DECAY);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Body Dec", amp_env, ENV_DECAY);
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Click", click_noise, NOISE_LEVEL);
    let _ = g.pin_group_macro(group, Some(SafeTag::R), "Drive", flt, FILTER_DRIVE);

    Ok(PolySynthRig {
        pitch_in: body_vco,
        pitch_in_b: None,
        amp_env,
        filter: flt,
        extra_wire: None,
        out_node: sum_vca,
    })
}

/// Snappy FM triangle/sine + transient noise percussion voice (`Tech Perc`).
fn build_tech_perc(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let vco_a = g.insert_node(
        "Perc VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Triangle,
            level: 0.72,
            ..VcoModule::default()
        }),
    )?;
    let vco_b = g.insert_node(
        "Perc VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            tune_semitones: 12.0,
            level: 1.0,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Perc Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 3_600.0,
            resonance: 0.28,
            drive: 0.16,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node("Perc VCA", NodeBody::Vca(VcaModule::default()))?;
    let amp_env = g.insert_node(
        "Perc Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 78.0,
            sustain: 0.0,
            release_ms: 30.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let pitch_env = g.insert_node(
        "Perc Pitch Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::HoldDecay,
            attack_ms: 0.1,
            decay_ms: 18.0,
            sustain: 0.0,
            release_ms: 20.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let noise = g.insert_node(
        "Perc Noise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 3_000.0,
            lowpass_hz: 3_600.0,
            level: 0.14,
        }),
    )?;
    let noise_vca = g.insert_node("Perc Noise VCA", NodeBody::Vca(VcaModule::default()))?;
    let noise_env = g.insert_node(
        "Perc Noise Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 10.0,
            sustain: 0.0,
            release_ms: 5.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let sum_vca = g.insert_node("Perc Out VCA", NodeBody::Vca(VcaModule::default()))?;

    wire_sig(g, vco_a, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, vco_b, flt, InPort::AudioIn, 0.30)?;
    // 0.14 FM depth (`FmIn` cable default = 0.35)
    wire_sig(g, vco_b, vco_a, InPort::FmIn, 0.14 / 0.35)?;
    wire_sig(g, flt, vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, amp_env, vca, InPort::Cv, 1.0)?;
    wire_sig(g, vca, sum_vca, InPort::AudioIn, 1.0)?;
    // 14.0 semitone pitch snap (`PitchCv` cable default = 12.0 st)
    wire_sig(g, pitch_env, vco_a, InPort::PitchCv, 14.0 / 12.0)?;
    wire_sig(g, pitch_env, vco_b, InPort::PitchCv, 14.0 / 12.0)?;
    wire_sig(g, noise, noise_vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, noise_env, noise_vca, InPort::Cv, 1.0)?;
    wire_sig(g, noise_vca, sum_vca, InPort::AudioIn, 1.0)?;

    let group = g.create_group(
        "Perc",
        GroupScope::Poly {
            voices: 6,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([
            vco_a, vco_b, flt, vca, amp_env, pitch_env, noise, noise_vca, noise_env, sum_vca,
        ]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.80,
            pan: -0.30,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::R), "Res", flt, FILTER_RES);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Decay", amp_env, ENV_DECAY);

    Ok(PolySynthRig {
        pitch_in: vco_a,
        pitch_in_b: None,
        amp_env,
        filter: flt,
        extra_wire: None,
        out_node: sum_vca,
    })
}

/// Mono legato Saw + Pulse + -12 st pure Sine sub bass (`Sub Drive`).
fn build_sub_drive(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let vco_a = g.insert_node(
        "Bass VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            fine_cents: -4.0,
            level: 0.62,
            ..VcoModule::default()
        }),
    )?;
    let vco_b = g.insert_node(
        "Bass VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Pulse,
            fine_cents: 4.0,
            pulse_width: 0.40,
            level: 0.32,
            ..VcoModule::default()
        }),
    )?;
    let sub = g.insert_node(
        "Bass Sub",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            tune_semitones: -12.0,
            level: 0.62,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Bass Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 740.0,
            resonance: 0.20,
            drive: 0.35,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node("Bass VCA", NodeBody::Vca(VcaModule::default()))?;
    let amp_env = g.insert_node(
        "Bass Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.2,
            decay_ms: 210.0,
            sustain: 0.80,
            release_ms: 68.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Bass Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.8,
            decay_ms: 140.0,
            sustain: 0.20,
            release_ms: 150.0,
            ..EnvModule::default()
        }),
    )?;

    for osc in [vco_a, vco_b, sub] {
        wire_sig(g, osc, flt, InPort::AudioIn, 1.0)?;
    }
    wire_sig(g, flt, vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, amp_env, vca, InPort::Cv, 1.0)?;
    // 1.9 octaves filter envelope (`Filter.Cv` cable default = 2.0 oct)
    wire_sig(g, flt_env, flt, InPort::Cv, 1.9 / 2.0)?;

    let group = g.create_group(
        "Bass",
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 16.0,
        },
        BTreeSet::from([vco_a, vco_b, sub, flt, vca, amp_env, flt_env]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
    }
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::R), "Res", flt, FILTER_RES);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Drive", flt, FILTER_DRIVE);
    let _ = g.pin_group_macro(group, Some(SafeTag::S), "Sub Level", sub, VCO_LEVEL);

    Ok(PolySynthRig {
        pitch_in: vco_a,
        pitch_in_b: None,
        amp_env,
        filter: flt,
        extra_wire: None,
        out_node: vca,
    })
}

/// Dual 5-voice wide Supersaw pad & drop stab stack (`Chords`).
fn build_supersaw(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let vco_a = g.insert_node(
        "Supersaw VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            fine_cents: -5.0,
            level: 0.42,
            unison_voices: 5,
            unison_detune_cents: 16.0,
            unison_width: 1.0,
            ..VcoModule::default()
        }),
    )?;
    let vco_b = g.insert_node(
        "Supersaw VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            fine_cents: 5.0,
            level: 0.40,
            unison_voices: 5,
            unison_detune_cents: 16.0,
            unison_width: 1.0,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Supersaw Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 3_000.0,
            resonance: 0.14,
            drive: 0.16,
            key_tracking: 0.30,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Supersaw VCA",
        NodeBody::Vca(VcaModule {
            gain: db_to_lin(-12.0),
            bias: 0.0,
        }),
    )?;
    let amp_env = g.insert_node(
        "Supersaw Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 4.0,
            decay_ms: 460.0,
            sustain: 0.80,
            release_ms: 280.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Supersaw Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 6.0,
            decay_ms: 220.0,
            sustain: 0.48,
            release_ms: 320.0,
            ..EnvModule::default()
        }),
    )?;
    let lfo = g.insert_node(
        "Supersaw LFO",
        NodeBody::Lfo(LfoModule {
            shape: LfoShape::Sine,
            rate_hz: 0.32,
            retrigger: false,
            ..LfoModule::default()
        }),
    )?;

    wire_sig(g, vco_a, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, vco_b, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, flt, vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, amp_env, vca, InPort::Cv, 1.0)?;
    // 1.65 octaves filter envelope + 0.08 octave gentle LFO shimmer (`Filter.Cv` default = 2.0 oct)
    wire_sig(g, flt_env, flt, InPort::Cv, 1.65 / 2.0)?;
    wire_sig(g, lfo, flt, InPort::Cv, 0.08 / 2.0)?;

    let group = g.create_group(
        "Chords",
        GroupScope::Poly {
            voices: 8,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([vco_a, vco_b, flt, vca, amp_env, flt_env, lfo]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.72,
            pan: 0.0,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::R), "Res", flt, FILTER_RES);
    let _ = g.pin_group_macro(group, Some(SafeTag::A), "Attack", amp_env, ENV_ATTACK);
    let _ = g.pin_group_macro(group, Some(SafeTag::E), "Release", amp_env, ENV_RELEASE);

    Ok(PolySynthRig {
        pitch_in: vco_a,
        pitch_in_b: None,
        amp_env,
        filter: flt,
        extra_wire: None,
        out_node: vca,
    })
}

/// Octave-stacked 5-voice `Anthem Lead` with crisp breath-transient noise chiff & vibrato.
fn build_anthem_lead(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let vco_a = g.insert_node(
        "Lead VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            fine_cents: -4.0,
            level: 0.56,
            unison_voices: 5,
            unison_detune_cents: 15.0,
            unison_width: 0.88,
            ..VcoModule::default()
        }),
    )?;
    let vco_b = g.insert_node(
        "Lead VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            tune_semitones: 12.0,
            fine_cents: 4.0,
            pulse_width: 0.38,
            level: 0.36,
            unison_voices: 5,
            unison_detune_cents: 15.0,
            unison_width: 0.88,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Lead Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 4_200.0,
            resonance: 0.15,
            drive: 0.12,
            key_tracking: 0.45,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node("Lead VCA", NodeBody::Vca(VcaModule::default()))?;
    let amp_env = g.insert_node(
        "Lead Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.5,
            decay_ms: 280.0,
            sustain: 0.58,
            release_ms: 250.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Lead Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.0,
            decay_ms: 145.0,
            sustain: 0.32,
            release_ms: 150.0,
            ..EnvModule::default()
        }),
    )?;
    let noise = g.insert_node(
        "Lead Noise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 5_500.0,
            lowpass_hz: (4_200.0 * 2.0_f32.powf(1.85)).clamp(20.0, 20_000.0),
            level: 0.055,
        }),
    )?;
    let noise_vca = g.insert_node("Lead Noise VCA", NodeBody::Vca(VcaModule::default()))?;
    let noise_env = g.insert_node(
        "Lead Noise Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 22.0,
            sustain: 0.0,
            release_ms: 5.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let lfo = g.insert_node(
        "Lead Vibrato LFO",
        NodeBody::Lfo(LfoModule {
            shape: LfoShape::Sine,
            rate_hz: 5.4,
            ..LfoModule::default()
        }),
    )?;
    let sum_vca = g.insert_node(
        "Lead Out VCA",
        NodeBody::Vca(VcaModule {
            gain: db_to_lin(-5.5),
            bias: 0.0,
        }),
    )?;

    wire_sig(g, vco_a, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, vco_b, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, flt, vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, amp_env, vca, InPort::Cv, 1.0)?;
    wire_sig(g, vca, sum_vca, InPort::AudioIn, 1.0)?;
    // 1.85 octaves filter envelope (`Filter.Cv` cable default = 2.0 oct)
    wire_sig(g, flt_env, flt, InPort::Cv, 1.85 / 2.0)?;
    wire_sig(g, noise, noise_vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, noise_env, noise_vca, InPort::Cv, 1.0)?;
    wire_sig(g, noise_vca, sum_vca, InPort::AudioIn, 1.0)?;
    // 0.05 semitone vibrato (`PitchCv` cable default = 12.0 st)
    wire_sig(g, lfo, vco_a, InPort::PitchCv, 0.05 / 12.0)?;
    wire_sig(g, lfo, vco_b, InPort::PitchCv, 0.05 / 12.0)?;

    let group = g.create_group(
        "Lead",
        GroupScope::Poly {
            voices: 6,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([
            vco_a, vco_b, flt, vca, amp_env, flt_env, noise, noise_vca, noise_env, lfo, sum_vca,
        ]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.80,
            pan: 0.0,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::R), "Res", flt, FILTER_RES);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Decay", amp_env, ENV_DECAY);
    let _ = g.pin_group_macro(group, Some(SafeTag::E), "Release", amp_env, ENV_RELEASE);

    Ok(PolySynthRig {
        pitch_in: vco_a,
        pitch_in_b: None,
        amp_env,
        filter: flt,
        extra_wire: None,
        out_node: sum_vca,
    })
}

/// Crystalline FM triangle/saw pluck (`Glass Arp`), panned left (`-0.36`).
fn build_glass_arp(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let vco_a = g.insert_node(
        "Arp VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Triangle,
            level: 0.64,
            ..VcoModule::default()
        }),
    )?;
    let vco_b = g.insert_node(
        "Arp VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            tune_semitones: 12.0,
            fine_cents: 4.0,
            level: 1.0,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Arp Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 1_900.0,
            resonance: 0.24,
            drive: 0.05,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node("Arp VCA", NodeBody::Vca(VcaModule::default()))?;
    let amp_env = g.insert_node(
        "Arp Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.6,
            decay_ms: 210.0,
            sustain: 0.04,
            release_ms: 110.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Arp Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.5,
            decay_ms: 115.0,
            sustain: 0.0,
            release_ms: 150.0,
            ..EnvModule::default()
        }),
    )?;
    let noise = g.insert_node(
        "Arp Noise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 5_800.0,
            lowpass_hz: (1_900.0 * 2.0_f32.powf(2.4)).clamp(20.0, 20_000.0),
            level: 0.04,
        }),
    )?;
    let noise_vca = g.insert_node("Arp Noise VCA", NodeBody::Vca(VcaModule::default()))?;
    let noise_env = g.insert_node(
        "Arp Noise Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 8.0,
            sustain: 0.0,
            release_ms: 5.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let sum_vca = g.insert_node("Arp Out VCA", NodeBody::Vca(VcaModule::default()))?;

    wire_sig(g, vco_a, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, vco_b, flt, InPort::AudioIn, 0.34)?;
    // 0.10 FM depth (`FmIn` cable default = 0.35)
    wire_sig(g, vco_b, vco_a, InPort::FmIn, 0.10 / 0.35)?;
    wire_sig(g, flt, vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, amp_env, vca, InPort::Cv, 1.0)?;
    wire_sig(g, vca, sum_vca, InPort::AudioIn, 1.0)?;
    // 2.4 octaves filter envelope (`Filter.Cv` cable default = 2.0 oct)
    wire_sig(g, flt_env, flt, InPort::Cv, 2.4 / 2.0)?;
    wire_sig(g, noise, noise_vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, noise_env, noise_vca, InPort::Cv, 1.0)?;
    wire_sig(g, noise_vca, sum_vca, InPort::AudioIn, 1.0)?;

    let group = g.create_group(
        "Arp",
        GroupScope::Poly {
            voices: 6,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([
            vco_a, vco_b, flt, vca, amp_env, flt_env, noise, noise_vca, noise_env, sum_vca,
        ]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.82,
            pan: -0.36,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::R), "Res", flt, FILTER_RES);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Decay", amp_env, ENV_DECAY);

    Ok(PolySynthRig {
        pitch_in: vco_a,
        pitch_in_b: None,
        amp_env,
        filter: flt,
        extra_wire: None,
        out_node: sum_vca,
    })
}

/// Crystalline FM sine bell with shimmer click (`Shimmer Bell`), panned right (`+0.38`).
fn build_shimmer_bell(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let vco_a = g.insert_node(
        "Bell VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            level: 0.72,
            ..VcoModule::default()
        }),
    )?;
    let vco_b = g.insert_node(
        "Bell VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            tune_semitones: 12.0,
            fine_cents: 4.0,
            level: 1.0,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Bell Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 5_600.0,
            resonance: 0.12,
            drive: 0.05,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node("Bell VCA", NodeBody::Vca(VcaModule::default()))?;
    let amp_env = g.insert_node(
        "Bell Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.0,
            decay_ms: 420.0,
            sustain: 0.06,
            release_ms: 480.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Bell Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 2.0,
            decay_ms: 220.0,
            sustain: 0.0,
            release_ms: 150.0,
            ..EnvModule::default()
        }),
    )?;
    let noise = g.insert_node(
        "Bell Noise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 6_800.0,
            lowpass_hz: (5_600.0 * 2.0_f32.powf(1.4)).clamp(20.0, 20_000.0),
            level: 0.03,
        }),
    )?;
    let noise_vca = g.insert_node("Bell Noise VCA", NodeBody::Vca(VcaModule::default()))?;
    let noise_env = g.insert_node(
        "Bell Noise Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 8.0,
            sustain: 0.0,
            release_ms: 5.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let sum_vca = g.insert_node(
        "Bell Out VCA",
        NodeBody::Vca(VcaModule {
            gain: db_to_lin(-2.0),
            bias: 0.0,
        }),
    )?;

    wire_sig(g, vco_a, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, vco_b, flt, InPort::AudioIn, 0.26)?;
    // 0.26 FM depth (`FmIn` cable default = 0.35), modulated by `M5 Space Air`
    let fm_wire = wire_sig(g, vco_b, vco_a, InPort::FmIn, 0.26 / 0.35)?;
    wire_sig(g, flt, vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, amp_env, vca, InPort::Cv, 1.0)?;
    wire_sig(g, vca, sum_vca, InPort::AudioIn, 1.0)?;
    // 1.4 octaves filter envelope (`Filter.Cv` cable default = 2.0 oct)
    wire_sig(g, flt_env, flt, InPort::Cv, 1.4 / 2.0)?;
    wire_sig(g, noise, noise_vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, noise_env, noise_vca, InPort::Cv, 1.0)?;
    wire_sig(g, noise_vca, sum_vca, InPort::AudioIn, 1.0)?;

    let group = g.create_group(
        "Bell",
        GroupScope::Poly {
            voices: 6,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([
            vco_a, vco_b, flt, vca, amp_env, flt_env, noise, noise_vca, noise_env, sum_vca,
        ]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
        grp.output = GroupOutputStage {
            gain: 0.84,
            pan: 0.38,
            ..GroupOutputStage::default()
        };
    }
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Decay", amp_env, ENV_DECAY);
    let _ = g.pin_group_macro(group, Some(SafeTag::E), "Release", amp_env, ENV_RELEASE);

    Ok(PolySynthRig {
        pitch_in: vco_a,
        pitch_in_b: None,
        amp_env,
        filter: flt,
        extra_wire: Some(fm_wire),
        out_node: sum_vca,
    })
}

/// Mono legato wide noise + fifth-detuned dual 3-voice unison saw riser & downlifter (`FX Sweep`).
fn build_fx_sweep(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let vco_a = g.insert_node(
        "Sweep VCO A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            fine_cents: -8.0,
            level: 0.22,
            unison_voices: 3,
            unison_detune_cents: 18.0,
            unison_width: 1.0,
            ..VcoModule::default()
        }),
    )?;
    let vco_b = g.insert_node(
        "Sweep VCO B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            tune_semitones: 7.0, // Perfect-fifth harmonic lift
            fine_cents: 8.0,
            level: 0.15,
            unison_voices: 3,
            unison_detune_cents: 18.0,
            unison_width: 1.0,
            ..VcoModule::default()
        }),
    )?;
    let noise = g.insert_node(
        "Sweep Noise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 240.0,
            lowpass_hz: 20_000.0,
            level: 0.92,
        }),
    )?;
    let flt = g.insert_node(
        "Sweep Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 300.0,
            resonance: 0.42,
            drive: 0.12,
            ..FilterModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Sweep VCA",
        NodeBody::Vca(VcaModule {
            gain: db_to_lin(-3.0),
            bias: 0.0,
        }),
    )?;
    let amp_env = g.insert_node(
        "Sweep Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 45.0,
            decay_ms: 200.0,
            sustain: 1.0,
            release_ms: 360.0,
            ..EnvModule::default()
        }),
    )?;

    wire_sig(g, vco_a, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, vco_b, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, noise, flt, InPort::AudioIn, 1.0)?;
    wire_sig(g, flt, vca, InPort::AudioIn, 1.0)?;
    wire_sig(g, amp_env, vca, InPort::Cv, 1.0)?;

    let group = g.create_group(
        "FX Sweep",
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 0.0,
        },
        BTreeSet::from([vco_a, vco_b, noise, flt, vca, amp_env]),
    )?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
    }
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::R), "Res", flt, FILTER_RES);
    let _ = g.pin_group_macro(group, Some(SafeTag::T), "Pitch", vco_a, VCO_TUNE);
    let _ = g.pin_group_macro(group, Some(SafeTag::N), "Noise", noise, NOISE_LEVEL);

    Ok(PolySynthRig {
        pitch_in: vco_a,
        pitch_in_b: Some(vco_b),
        amp_env,
        filter: flt,
        extra_wire: None,
        out_node: vca,
    })
}

pub fn build_all_synths(g: &mut ProjectGraph) -> Result<AfterglowSynths> {
    Ok(AfterglowSynths {
        kick: build_club_kick(g)?,
        edm_kit: build_edm_kit(g)?,
        perc: build_tech_perc(g)?,
        bass: build_sub_drive(g)?,
        supersaw: build_supersaw(g)?,
        lead: build_anthem_lead(g)?,
        arp: build_glass_arp(g)?,
        bell: build_shimmer_bell(g)?,
        fx_sweep: build_fx_sweep(g)?,
    })
}
