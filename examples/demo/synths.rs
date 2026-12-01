//! Synthesized and sampled `GroupScope::{Kit, Poly}` voice rigs for **"Afterglow"**.

use anyhow::Result;
use cadence_core::dsp::{db_to_lin, env::EnvMode};
use cadence_core::graph::{
    CombineMode, GroupScope, InPort, KitZoneSpec, NodeBody, NodeId, OutPort, ParamId, ProjectGraph,
    SafeTag, WireCurve, WireId, WirePayload,
};
use cadence_core::mixer::DriveMode;
use cadence_core::rack::{
    drum_midi, DriveModule, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape, NoiseColor,
    NoiseModule, PitchTracking, ResonatorMode, ResonatorModule, SamplerModule, TriggerMode,
    VcaModule, VcoModule, Waveform,
};
use std::collections::BTreeSet;

pub const VCO_TUNE: ParamId = ParamId(1);
pub const VCO_LEVEL: ParamId = ParamId(5);
pub const SAMPLER_COARSE: ParamId = ParamId(1);
pub const ENV_ATTACK: ParamId = ParamId(1);
pub const ENV_DECAY: ParamId = ParamId(3);
pub const ENV_RELEASE: ParamId = ParamId(5);
pub const FILTER_CUTOFF: ParamId = ParamId(1);
pub const FILTER_RES: ParamId = ParamId(2);
pub const FILTER_DRIVE: ParamId = ParamId(3);
pub const DRIVE_AMOUNT: ParamId = ParamId(1);
pub const RESONATOR_BRIGHT: ParamId = ParamId(7);
pub const VCA_GAIN: ParamId = ParamId(0);

#[derive(Clone, Debug)]
pub struct EdmPadHandles {
    pub sampler: NodeId,
    pub filter: NodeId,
    pub env: Option<NodeId>,
    pub out_vca: NodeId,
}

#[derive(Clone, Debug)]
pub struct EdmKitRig {
    pub sd: EdmPadHandles,
    pub cp: EdmPadHandles,
    pub ch: EdmPadHandles,
    pub oh: EdmPadHandles,
    pub cr: EdmPadHandles,
    pub rd: EdmPadHandles,
    pub lt: EdmPadHandles,
    pub ht: EdmPadHandles,
    pub rs: EdmPadHandles,
}

impl EdmKitRig {
    pub fn pads(&self) -> [&EdmPadHandles; 9] {
        [
            &self.sd, &self.cp, &self.ch, &self.oh, &self.cr, &self.rd, &self.lt, &self.ht,
            &self.rs,
        ]
    }

    /// Connect an `Events` stream to all pad `Sampler` and `Env` entry ports of `EDM Kit`.
    pub fn wire_events(&self, g: &mut ProjectGraph, ev_node: NodeId) -> Result<()> {
        for pad in self.pads() {
            g.connect_wire(
                (ev_node, OutPort::Out),
                (pad.sampler, InPort::PitchCv),
                WirePayload::signal_default(),
            )?;
            g.connect_wire(
                (ev_node, OutPort::Out),
                (pad.sampler, InPort::TrigIn),
                WirePayload::signal_default(),
            )?;
            if let Some(env_id) = pad.env {
                g.connect_wire(
                    (ev_node, OutPort::Out),
                    (env_id, InPort::TrigIn),
                    WirePayload::signal_default(),
                )?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PolySynthRig {
    pub pitch_in: NodeId,
    pub amp_env: NodeId,
    pub filter_env: Option<NodeId>,
    pub filter: NodeId,
    pub drive: Option<NodeId>,
    pub extra_wire: Option<WireId>,
    pub out_vca: NodeId,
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
        if let Some(fe) = self.filter_env {
            g.connect_wire(
                (ev_node, OutPort::Out),
                (fe, InPort::TrigIn),
                WirePayload::signal_default(),
            )?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct AfterglowSynths {
    pub kick: PolySynthRig,
    pub edm_kit: EdmKitRig,
    pub bass: PolySynthRig,
    pub supersaw: PolySynthRig,
    pub lead: PolySynthRig,
    pub arp: PolySynthRig,
    pub bell: PolySynthRig,
    pub riser: PolySynthRig,
}

struct PadRecipe<'a> {
    name: &'a str,
    midi: u8,
    file: &'a str,
    gain_db: f32,
    choke_group: Option<u8>,
    coarse: i16,
    cutoff_hz: f32,
    gated_decay_ms: Option<f32>,
}

fn build_edm_pad(
    g: &mut ProjectGraph,
    r: PadRecipe<'_>,
    all_members: &mut BTreeSet<NodeId>,
    zones: &mut Vec<KitZoneSpec>,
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
            resonance: 0.06,
            drive: 0.04,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
        }),
    )?;
    let vca = g.insert_node(
        format!("{} VCA", r.name),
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

    let mut nodes = BTreeSet::from([smp, flt, vca]);
    let env = if let Some(decay_ms) = r.gated_decay_ms {
        let eid = g.insert_node(
            format!("{} Env", r.name),
            NodeBody::Env(EnvModule {
                mode: EnvMode::Adsr,
                attack_ms: 0.2,
                decay_ms,
                sustain: 0.0,
                release_ms: 28.0,
                trigger_mode: TriggerMode::OneShot,
                ..EnvModule::default()
            }),
        )?;
        g.connect_wire(
            (eid, OutPort::Out),
            (vca, InPort::Cv),
            WirePayload::signal_default(),
        )?;
        nodes.insert(eid);
        Some(eid)
    } else {
        None
    };

    all_members.extend(nodes.iter().copied());
    let mut kz = KitZoneSpec::single_pad(r.name, r.midi, nodes);
    kz.choke_group = r.choke_group;
    zones.push(kz);

    Ok(EdmPadHandles {
        sampler: smp,
        filter: flt,
        env,
        out_vca: vca,
    })
}

fn build_edm_kit(g: &mut ProjectGraph) -> Result<EdmKitRig> {
    let mut members = BTreeSet::new();
    let mut zones = Vec::new();

    let sd = build_edm_pad(
        g,
        PadRecipe {
            name: "SD",
            midi: drum_midi::SD,
            file: "02-sd.wav",
            gain_db: -2.0,
            choke_group: None,
            coarse: 0,
            cutoff_hz: 16_500.0,
            gated_decay_ms: None,
        },
        &mut members,
        &mut zones,
    )?;
    let cp = build_edm_pad(
        g,
        PadRecipe {
            name: "CP",
            midi: drum_midi::CP,
            file: "08-cp.wav",
            gain_db: -2.8,
            choke_group: None,
            coarse: 0,
            cutoff_hz: 18_000.0,
            gated_decay_ms: None,
        },
        &mut members,
        &mut zones,
    )?;
    let ch = build_edm_pad(
        g,
        PadRecipe {
            name: "CH",
            midi: drum_midi::CH,
            file: "07-ch.wav",
            gain_db: -4.8,
            choke_group: Some(1),
            coarse: 0,
            cutoff_hz: 14_500.0,
            gated_decay_ms: None,
        },
        &mut members,
        &mut zones,
    )?;
    let oh = build_edm_pad(
        g,
        PadRecipe {
            name: "OH",
            midi: drum_midi::OH,
            file: "11-oh.wav",
            gain_db: -4.0,
            choke_group: Some(1),
            coarse: 0,
            cutoff_hz: 16_500.0,
            gated_decay_ms: Some(310.0),
        },
        &mut members,
        &mut zones,
    )?;
    let cr = build_edm_pad(
        g,
        PadRecipe {
            name: "CR",
            midi: drum_midi::CB_OR_CR,
            file: "09-cr.wav",
            gain_db: -6.0,
            choke_group: None,
            coarse: 0,
            cutoff_hz: 16_000.0,
            gated_decay_ms: None,
        },
        &mut members,
        &mut zones,
    )?;
    let rd = build_edm_pad(
        g,
        PadRecipe {
            name: "RD",
            midi: drum_midi::CY_OR_RD,
            file: "10-rd.wav",
            gain_db: -6.5,
            choke_group: None,
            coarse: 0,
            cutoff_hz: 15_000.0,
            gated_decay_ms: None,
        },
        &mut members,
        &mut zones,
    )?;
    let lt = build_edm_pad(
        g,
        PadRecipe {
            name: "LT",
            midi: drum_midi::LT,
            file: "03-lt.wav",
            gain_db: -3.5,
            choke_group: None,
            coarse: -1,
            cutoff_hz: 9_800.0,
            gated_decay_ms: None,
        },
        &mut members,
        &mut zones,
    )?;
    let ht = build_edm_pad(
        g,
        PadRecipe {
            name: "HT",
            midi: drum_midi::HT,
            file: "05-ht.wav",
            gain_db: -3.5,
            choke_group: None,
            coarse: 1,
            cutoff_hz: 12_000.0,
            gated_decay_ms: None,
        },
        &mut members,
        &mut zones,
    )?;
    let rs = build_edm_pad(
        g,
        PadRecipe {
            name: "RS",
            midi: drum_midi::RS,
            file: "06-rs.wav",
            gain_db: -4.2,
            choke_group: None,
            coarse: 0,
            cutoff_hz: 13_500.0,
            gated_decay_ms: None,
        },
        &mut members,
        &mut zones,
    )?;

    let group = g.create_group("EDM Kit", GroupScope::Kit { zones }, members)?;
    if let Some(grp) = g.group_mut(group) {
        grp.folded = true;
    }
    let _ = g.pin_group_macro(group, Some(SafeTag::S), "SD Level", sd.out_vca, VCA_GAIN);
    let _ = g.pin_group_macro(
        group,
        Some(SafeTag::P),
        "SD Pitch",
        sd.sampler,
        SAMPLER_COARSE,
    );
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "CH Tone", ch.filter, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::O), "OH Tone", oh.filter, FILTER_CUTOFF);
    if let Some(oh_env) = oh.env {
        let _ = g.pin_group_macro(group, Some(SafeTag::D), "OH Decay", oh_env, ENV_DECAY);
    }

    Ok(EdmKitRig {
        sd,
        cp,
        ch,
        oh,
        cr,
        rd,
        lt,
        ht,
        rs,
    })
}

fn build_analog_kick(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    // Sculpted F1 (43.65 Hz) club kick.
    let vco = g.insert_node(
        "Kick Body VCO",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            level: 0.96,
            pitch_tracking: PitchTracking::Fixed,
            fixed_hz: 43.65,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_width: 0.0,
            ..VcoModule::default()
        }),
    )?;
    let p_env = g.insert_node(
        "Kick Punch Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.1,
            decay_ms: 28.0,
            sustain: 0.0,
            release_ms: 10.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let click = g.insert_node(
        "Kick Click",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 900.0,
            lowpass_hz: 7_500.0,
            level: 0.14,
        }),
    )?;
    let flt = g.insert_node(
        "Kick Tone",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 3_600.0,
            resonance: 0.08,
            drive: 0.18,
            ..FilterModule::default()
        }),
    )?;
    let amp_env = g.insert_node(
        "Kick Boom Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 0.2,
            decay_ms: 235.0,
            sustain: 0.0,
            release_ms: 40.0,
            trigger_mode: TriggerMode::OneShot,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Kick VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.86,
            bias: 0.0,
        }),
    )?;

    g.connect_wire(
        (p_env, OutPort::Out),
        (vco, InPort::PitchCv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 1.85,
            range: None,
            curve: WireCurve::Exp,
        },
    )?;
    g.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (click, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.32,
            range: None,
            curve: WireCurve::Linear,
        },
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
        "Analog Kick",
        GroupScope::Poly {
            voices: 1,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([vco, p_env, click, flt, amp_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Decay", amp_env, ENV_DECAY);
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Tone", flt, FILTER_CUTOFF);

    Ok(PolySynthRig {
        pitch_in: vco,
        amp_env,
        filter_env: Some(p_env),
        filter: flt,
        drive: None,
        extra_wire: None,
        out_vca: vca,
    })
}

fn build_sub_drive(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let sub = g.insert_node(
        "Bass Sub Sine",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            tune_semitones: -12.0,
            level: 0.72,
            unison_voices: 1,
            unison_detune_cents: 0.0,
            unison_width: 0.0,
            ..VcoModule::default()
        }),
    )?;
    let saw = g.insert_node(
        "Bass Grit Saw",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.56,
            unison_voices: 2,
            unison_detune_cents: 8.0,
            unison_width: 0.28,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Bass Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 390.0,
            resonance: 0.22,
            drive: 0.24,
            key_tracking: 0.35,
            vel_amount: 0.6,
            mix: 1.0,
        }),
    )?;
    let drv = g.insert_node(
        "Bass Saturation",
        NodeBody::Drive(DriveModule {
            mode: DriveMode::Tape,
            drive: 0.28,
            asymmetry: 0.08,
            tone_hz: 3_600.0,
            output_db: -1.0,
            mix: 0.85,
        }),
    )?;
    let amp_env = g.insert_node(
        "Bass Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 2.5,
            decay_ms: 220.0,
            sustain: 0.72,
            release_ms: 95.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Bass Pluck Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.5,
            decay_ms: 165.0,
            sustain: 0.12,
            release_ms: 80.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Bass VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.68,
            bias: 0.0,
        }),
    )?;

    for osc in [sub, saw] {
        g.connect_wire(
            (osc, OutPort::Out),
            (flt, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
    }
    g.connect_wire(
        (flt, OutPort::Out),
        (drv, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (drv, OutPort::Out),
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
        "Sub Drive",
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 24.0,
        },
        BTreeSet::from([sub, saw, flt, drv, amp_env, flt_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Grit", drv, DRIVE_AMOUNT);
    let _ = g.pin_group_macro(group, Some(SafeTag::S), "Sub Level", sub, VCO_LEVEL);

    Ok(PolySynthRig {
        pitch_in: saw,
        amp_env,
        filter_env: Some(flt_env),
        filter: flt,
        drive: Some(drv),
        extra_wire: None,
        out_vca: vca,
    })
}

fn build_supersaw(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let saw_a = g.insert_node(
        "Supersaw A",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            fine_cents: -7.0,
            level: 0.44,
            unison_voices: 5,
            unison_detune_cents: 19.0,
            unison_width: 0.88,
            ..VcoModule::default()
        }),
    )?;
    let saw_b = g.insert_node(
        "Supersaw B",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            tune_semitones: 12.0,
            fine_cents: 7.0,
            level: 0.26,
            unison_voices: 5,
            unison_detune_cents: 23.0,
            unison_width: 0.94,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Supersaw Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 2_600.0,
            resonance: 0.16,
            drive: 0.08,
            key_tracking: 0.40,
            vel_amount: 0.5,
            mix: 1.0,
        }),
    )?;
    let amp_env = g.insert_node(
        "Supersaw Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 14.0,
            decay_ms: 680.0,
            sustain: 0.78,
            release_ms: 420.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Supersaw Filter Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 18.0,
            decay_ms: 520.0,
            sustain: 0.35,
            release_ms: 360.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Supersaw VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.48,
            bias: 0.0,
        }),
    )?;

    for osc in [saw_a, saw_b] {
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
            amount: 0.75,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let group = g.create_group(
        "Supersaw",
        GroupScope::Poly {
            voices: 8,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([saw_a, saw_b, flt, amp_env, flt_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::R), "Resonance", flt, FILTER_RES);
    let _ = g.pin_group_macro(group, Some(SafeTag::A), "Attack", amp_env, ENV_ATTACK);
    let _ = g.pin_group_macro(group, Some(SafeTag::E), "Release", amp_env, ENV_RELEASE);

    Ok(PolySynthRig {
        pitch_in: saw_a,
        amp_env,
        filter_env: Some(flt_env),
        filter: flt,
        drive: None,
        extra_wire: None,
        out_vca: vca,
    })
}

fn build_anthem_lead(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let lead_saw = g.insert_node(
        "Lead Saw",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.56,
            unison_voices: 3,
            unison_detune_cents: 14.0,
            unison_width: 0.72,
            ..VcoModule::default()
        }),
    )?;
    let lead_pulse = g.insert_node(
        "Lead Octave Pulse",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Pulse,
            tune_semitones: 12.0,
            pulse_width: 0.42,
            level: 0.34,
            unison_voices: 2,
            unison_detune_cents: 9.0,
            unison_width: 0.65,
            ..VcoModule::default()
        }),
    )?;
    let pwm_lfo = g.insert_node(
        "Lead PWM LFO",
        NodeBody::Lfo(LfoModule {
            shape: LfoShape::Sine,
            rate_hz: 1.8,
            retrigger: false,
            ..LfoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Lead Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 3_400.0,
            resonance: 0.20,
            drive: 0.14,
            key_tracking: 0.45,
            vel_amount: 0.85,
            mix: 1.0,
        }),
    )?;
    let amp_env = g.insert_node(
        "Lead Amp Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 4.0,
            decay_ms: 340.0,
            sustain: 0.68,
            release_ms: 220.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Lead Bite Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 2.0,
            decay_ms: 240.0,
            sustain: 0.22,
            release_ms: 180.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Lead VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.52,
            bias: 0.0,
        }),
    )?;

    g.connect_wire(
        (pwm_lfo, OutPort::Out),
        (lead_pulse, InPort::PwCv),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.80,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    for osc in [lead_saw, lead_pulse] {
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
            amount: 0.90,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let group = g.create_group(
        "Anthem Lead",
        GroupScope::Poly {
            voices: 4,
            legato: false,
            glide_ms: 18.0,
        },
        BTreeSet::from([lead_saw, lead_pulse, pwm_lfo, flt, amp_env, flt_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Drive", flt, FILTER_DRIVE);

    Ok(PolySynthRig {
        pitch_in: lead_saw,
        amp_env,
        filter_env: Some(flt_env),
        filter: flt,
        drive: None,
        extra_wire: None,
        out_vca: vca,
    })
}

fn build_glass_arp(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let tri = g.insert_node(
        "Arp Triangle",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Triangle,
            level: 0.68,
            unison_voices: 2,
            unison_detune_cents: 6.0,
            unison_width: 0.60,
            ..VcoModule::default()
        }),
    )?;
    let oct = g.insert_node(
        "Arp Shimmer Sine",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            tune_semitones: 12.0,
            fine_cents: 4.0,
            level: 0.32,
            ..VcoModule::default()
        }),
    )?;
    let flt = g.insert_node(
        "Arp Filter",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 2_800.0,
            resonance: 0.18,
            drive: 0.05,
            key_tracking: 0.50,
            vel_amount: 0.9,
            mix: 1.0,
        }),
    )?;
    let amp_env = g.insert_node(
        "Arp Pluck Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.5,
            decay_ms: 250.0,
            sustain: 0.08,
            release_ms: 190.0,
            ..EnvModule::default()
        }),
    )?;
    let flt_env = g.insert_node(
        "Arp Snap Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 1.0,
            decay_ms: 140.0,
            sustain: 0.0,
            release_ms: 120.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Arp VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.46,
            bias: 0.0,
        }),
    )?;

    for osc in [tri, oct] {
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
            amount: 1.15,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;

    let group = g.create_group(
        "Glass Arp",
        GroupScope::Poly {
            voices: 6,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([tri, oct, flt, amp_env, flt_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Cutoff", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Decay", amp_env, ENV_DECAY);

    Ok(PolySynthRig {
        pitch_in: tri,
        amp_env,
        filter_env: Some(flt_env),
        filter: flt,
        drive: None,
        extra_wire: None,
        out_vca: vca,
    })
}

fn build_shimmer_bell(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let carrier = g.insert_node(
        "Bell Carrier",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            level: 0.68,
            ..VcoModule::default()
        }),
    )?;
    let modulator = g.insert_node(
        "Bell FM Mod",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Sine,
            tune_semitones: 19.0,
            fine_cents: 4.0,
            level: 0.55,
            ..VcoModule::default()
        }),
    )?;
    let res = g.insert_node(
        "Bell Modal Bar",
        NodeBody::Resonator(ResonatorModule {
            mode: ResonatorMode::Bar,
            pitch_tracking: PitchTracking::Chromatic,
            tune_semitones: 12.0,
            fine_cents: 0.0,
            fixed_hz: 880.0,
            structure: 0.42,
            decay_ms: 920.0,
            brightness: 0.68,
            position: 0.36,
            mix: 0.34,
        }),
    )?;
    let flt = g.insert_node(
        "Bell Silk LP",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 6_200.0,
            resonance: 0.10,
            key_tracking: 0.40,
            ..FilterModule::default()
        }),
    )?;
    let amp_env = g.insert_node(
        "Bell Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 2.0,
            decay_ms: 680.0,
            sustain: 0.0,
            release_ms: 420.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Bell VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.38,
            bias: 0.0,
        }),
    )?;

    let fm_wire = g.connect_wire(
        (modulator, OutPort::Out),
        (carrier, InPort::FmIn),
        WirePayload::Signal {
            mode: CombineMode::Add,
            amount: 0.52,
            range: None,
            curve: WireCurve::Linear,
        },
    )?;
    g.connect_wire(
        (carrier, OutPort::Out),
        (res, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (res, OutPort::Out),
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
        "Shimmer Bell",
        GroupScope::Poly {
            voices: 4,
            legato: false,
            glide_ms: 0.0,
        },
        BTreeSet::from([carrier, modulator, res, flt, amp_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::B), "Bright", res, RESONATOR_BRIGHT);
    let _ = g.pin_group_macro(group, Some(SafeTag::D), "Decay", amp_env, ENV_DECAY);

    Ok(PolySynthRig {
        pitch_in: carrier,
        amp_env,
        filter_env: None,
        filter: flt,
        drive: None,
        extra_wire: Some(fm_wire),
        out_vca: vca,
    })
}

fn build_fx_riser(g: &mut ProjectGraph) -> Result<PolySynthRig> {
    let saw = g.insert_node(
        "Riser Unison",
        NodeBody::Vco(VcoModule {
            waveform: Waveform::Saw,
            level: 0.32,
            unison_voices: 4,
            unison_detune_cents: 26.0,
            unison_width: 0.95,
            ..VcoModule::default()
        }),
    )?;
    let noise = g.insert_node(
        "Riser Air Noise",
        NodeBody::Noise(NoiseModule {
            color: NoiseColor::White,
            highpass_hz: 600.0,
            lowpass_hz: 16_000.0,
            level: 0.48,
        }),
    )?;
    let flt = g.insert_node(
        "Riser Sweep BP",
        NodeBody::Filter(FilterModule {
            mode: FilterMode::BandPass,
            cutoff_hz: 1_100.0,
            resonance: 0.34,
            drive: 0.08,
            ..FilterModule::default()
        }),
    )?;
    let amp_env = g.insert_node(
        "Riser Env",
        NodeBody::Env(EnvModule {
            mode: EnvMode::Adsr,
            attack_ms: 180.0,
            decay_ms: 900.0,
            sustain: 0.85,
            release_ms: 520.0,
            ..EnvModule::default()
        }),
    )?;
    let vca = g.insert_node(
        "Riser VCA",
        NodeBody::Vca(VcaModule {
            gain: 0.34,
            bias: 0.0,
        }),
    )?;

    g.connect_wire(
        (saw, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;
    g.connect_wire(
        (noise, OutPort::Out),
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
        "FX Sweep",
        GroupScope::Poly {
            voices: 1,
            legato: true,
            glide_ms: 90.0,
        },
        BTreeSet::from([saw, noise, flt, amp_env, vca]),
    )?;
    g.group_mut(group).unwrap().folded = true;
    let _ = g.pin_group_macro(group, Some(SafeTag::C), "Sweep Hz", flt, FILTER_CUTOFF);
    let _ = g.pin_group_macro(group, Some(SafeTag::T), "Pitch", saw, VCO_TUNE);

    Ok(PolySynthRig {
        pitch_in: saw,
        amp_env,
        filter_env: None,
        filter: flt,
        drive: None,
        extra_wire: None,
        out_vca: vca,
    })
}

pub fn build_all_synths(g: &mut ProjectGraph) -> Result<AfterglowSynths> {
    Ok(AfterglowSynths {
        kick: build_analog_kick(g)?,
        edm_kit: build_edm_kit(g)?,
        bass: build_sub_drive(g)?,
        supersaw: build_supersaw(g)?,
        lead: build_anthem_lead(g)?,
        arp: build_glass_arp(g)?,
        bell: build_shimmer_bell(g)?,
        riser: build_fx_riser(g)?,
    })
}
